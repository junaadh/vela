//! A region as Cranelift's IR.
//!
//! The frame's slots are the function's variables, each held as what it is ([Kinds]). A slot whose
//! value from before the loop counts is read from the frame at the start and stored back where the
//! region leaves. Any other is written before it is read, and goes to the frame as it is written:
//! where the region leaves before that, the frame still has what it had. In between nothing else
//! looks at the frame, as the code calls nothing.

use crate::kinds::Kinds;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::types::{F64, I8, I32, I64};
use cranelift_codegen::ir::{AbiParam, Block, BlockArg, Function, InstBuilder, MemFlagsData, Signature, Type, Value};
use cranelift_codegen::isa::TargetIsa;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable as Var};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::mem::offset_of;
use vela_vm::tier::orders::{EQUAL, GREATER, LESS};
use vela_vm::tier::{Arith, Bitwise, Context, Kind, Op, Operand, Region, Variable, bits, leaves, refuels};

/// From here on ToInt32 of a number is not a conversion to `i64`, cut.
const EXACT_I64: f64 = 9_223_372_036_854_775_808.0;

pub(crate) fn lower(region: &Region, kinds: &Kinds, isa: &dyn TargetIsa, func: &mut Function, context: &mut FunctionBuilderContext) {
    let pointer = isa.pointer_type();
    let mut signature = Signature::new(isa.default_call_conv());
    signature.params.push(AbiParam::new(pointer));
    signature.returns.push(AbiParam::new(I64));
    func.signature = signature;

    let mut b = FunctionBuilder::new(func, context);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let given = b.block_params(entry)[0];
    let read = |b: &mut FunctionBuilder, ty, at: usize| b.ins().load(ty, MemFlagsData::trusted(), given, at as i32);
    let frame = read(&mut b, pointer, offset_of!(Context, frame));
    let left = read(&mut b, I64, offset_of!(Context, steps));
    let cells = read(&mut b, pointer, offset_of!(Context, cells));
    let cell_count = read(&mut b, I64, offset_of!(Context, cell_count));
    let globals_at = read(&mut b, pointer, offset_of!(Context, globals));
    let steps = b.declare_var(I64);
    b.def_var(steps, left);

    let used: BTreeSet<u16> = region.steps.iter().flat_map(|step| step.op.sources().chain(step.op.dst())).collect();
    let slots = used.into_iter().map(|slot| (slot, b.declare_var(held(kinds.get(slot))))).collect();
    let blocks: HashMap<i32, Block> = region.labels.iter().map(|&(place, _)| (place, b.create_block())).collect();
    let starts: HashMap<u32, Block> = region.labels.iter().map(|&(place, at)| (at, blocks[&place])).collect();
    // Before anything is written it leaves by a way of its own, which stores nothing.
    let refused = b.create_block();
    b.set_cold_block(refused);
    let written = region.steps.iter().filter_map(|step| step.op.dst()).filter(|slot| kinds.given.contains(slot)).collect();
    let mut lower = Lower {
        b,
        kinds,
        given,
        frame,
        cells,
        cell_count,
        slots,
        written,
        steps,
        globals: Vec::new(),
        blocks,
        exits: BTreeMap::new(),
        backward: BTreeMap::new(),
    };
    for &slot in &kinds.given {
        lower.take(slot, refused);
    }
    // Where the module's variables are does not change while the code runs.
    for at in 0..region.globals.len() {
        let cell = lower.b.ins().uload32(MemFlagsData::trusted(), globals_at, at as i32 * 4);
        let place = lower.cell(cell, refused);
        lower.globals.push(place);
    }
    let start = lower.blocks[&0];
    lower.b.ins().jump(start, &[]);
    lower.b.switch_to_block(refused);
    let gives = lower.bits(leaves(0));
    lower.b.ins().return_(&[gives]);

    let mut open = false;
    for (at, step) in region.steps.iter().enumerate() {
        if let Some(&block) = starts.get(&(at as u32)) {
            if open {
                lower.b.ins().jump(block, &[]);
            }
            lower.b.switch_to_block(block);
        }
        lower.step(step.from, step.leave, step.op);
        open = step.op.targets().next().is_none();
    }
    lower.finish(isa);
}

fn offset(slot: u16) -> i32 {
    i32::from(slot) * 8
}

/// The type a slot is held in.
fn held(kind: Kind) -> Type {
    match kind {
        Kind::Int => I32,
        Kind::Float => F64,
        Kind::Bool => I8,
        Kind::Other => I64,
    }
}

/// A value, as what it is known to be.
#[derive(Clone, Copy)]
enum Side {
    Int(Value),
    Float(Value),
    /// 0 or 1.
    Bool(Value),
    /// A value's bits.
    Boxed(Value),
}

struct Lower<'a> {
    b: FunctionBuilder<'a>,
    kinds: &'a Kinds,
    /// The [Context].
    given: Value,
    frame: Value,
    cells: Value,
    cell_count: Value,
    slots: BTreeMap<u16, Var>,
    /// The slots to store where it leaves.
    written: BTreeSet<u16>,
    steps: Var,
    /// Where each of the region's globals is.
    globals: Vec<Value>,
    blocks: HashMap<i32, Block>,
    /// Where the function returns, by what it returns.
    exits: BTreeMap<u64, Block>,
    /// The jumps, by where they are and go to, that spend a step.
    backward: BTreeMap<(i32, i32), Block>,
}

impl Lower<'_> {
    /// Reads slot `slot` from the frame; goes on elsewhere when it is not what it is held as.
    fn take(&mut self, slot: u16, refused: Block) {
        let value = self.b.ins().load(I64, MemFlagsData::trusted(), self.frame, offset(slot));
        let value = match self.kinds.get(slot) {
            Kind::Int => self.int(Side::Boxed(value), refused),
            Kind::Float => self.float(Side::Boxed(value), refused),
            Kind::Bool => {
                let no = self.bits(bits::FALSE);
                let from = self.b.ins().isub(value, no);
                let is_bool = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, from, 1);
                self.go_on_if(is_bool, refused);
                self.b.ins().ireduce(I8, from)
            }
            Kind::Other => value,
        };
        self.b.def_var(self.slots[&slot], value);
    }

    fn get(&mut self, slot: u16) -> Side {
        let value = self.b.use_var(self.slots[&slot]);
        match self.kinds.get(slot) {
            Kind::Int => Side::Int(value),
            Kind::Float => Side::Float(value),
            Kind::Bool => Side::Bool(value),
            Kind::Other => Side::Boxed(value),
        }
    }

    /// Writes `side`, of a kind that the slot's covers.
    fn set(&mut self, slot: u16, side: Side) {
        let value = match (self.kinds.get(slot), side) {
            (Kind::Int, Side::Int(value)) | (Kind::Float, Side::Float(value)) | (Kind::Bool, Side::Bool(value)) => value,
            (Kind::Float, Side::Int(value)) => self.b.ins().fcvt_from_sint(F64, value),
            (Kind::Other, side) => self.boxed(side),
            (kind, _) => unreachable!("a step writes what `kinds::result` says: r{slot} is {kind:?}"),
        };
        self.b.def_var(self.slots[&slot], value);
        if !self.kinds.given.contains(&slot) {
            let value = match side {
                // As it is, not by way of another register.
                Side::Float(value) => value,
                side => self.boxed(side),
            };
            self.b.ins().store(MemFlagsData::trusted(), value, self.frame, offset(slot));
        }
    }

    fn side(&mut self, operand: Operand) -> Side {
        match operand {
            Operand::Slot(slot) => self.get(slot),
            Operand::Int(int) => Side::Int(self.b.ins().iconst(I32, i64::from(int))),
        }
    }

    /// An operand of arithmetic, where a boolean is as good as any other value.
    fn numeric(&mut self, operand: Operand) -> Side {
        match self.side(operand) {
            side @ Side::Bool(_) => Side::Boxed(self.boxed(side)),
            side => side,
        }
    }

    fn boxed(&mut self, side: Side) -> Value {
        match side {
            Side::Int(int) => {
                let low = self.b.ins().uextend(I64, int);
                let top = self.bits(bits::INT_TOP << bits::INT_SHIFT);
                self.b.ins().bor(low, top)
            }
            Side::Float(number) => self.b.ins().bitcast(I64, MemFlagsData::new(), number),
            Side::Bool(holds) => {
                let one = self.b.ins().uextend(I64, holds);
                let no = self.bits(bits::FALSE);
                self.b.ins().iadd(no, one)
            }
            Side::Boxed(value) => value,
        }
    }

    /// A number for the interpreter, which is faster with the integer form.
    fn compact(&mut self, number: Value) -> Value {
        let float = self.boxed(Side::Float(number));
        let whole = self.b.ins().fcvt_to_sint_sat(I32, number);
        let back = self.b.ins().fcvt_from_sint(F64, whole);
        let back = self.boxed(Side::Float(back));
        // By bits: `-0` and NaN are not what comes back.
        let same = self.b.ins().icmp(IntCC::Equal, back, float);
        let int = self.boxed(Side::Int(whole));
        self.b.ins().select(same, int, float)
    }

    fn bits(&mut self, bits: u64) -> Value {
        self.b.ins().iconst(I64, bits as i64)
    }

    fn is(&mut self, value: Value, bits: u64) -> Value {
        let bits = self.bits(bits);
        self.b.ins().icmp(IntCC::Equal, value, bits)
    }

    /// A new block, which code goes on in when `condition` holds; else at `other`.
    fn go_on_if(&mut self, condition: Value, other: Block) {
        let next = self.b.create_block();
        self.b.ins().brif(condition, next, &[], other, &[]);
        self.b.switch_to_block(next);
    }

    /// Where cell number `cell` is; goes on elsewhere when there is none.
    fn cell(&mut self, cell: Value, other: Block) -> Value {
        let is_one = self.b.ins().icmp(IntCC::UnsignedLessThan, cell, self.cell_count);
        self.go_on_if(is_one, other);
        let offset = self.b.ins().ishl_imm_u(cell, 3);
        self.b.ins().iadd(self.cells, offset)
    }

    fn variable(&mut self, variable: Variable, leave: Block) -> Value {
        match variable {
            Variable::Global(at) => self.globals[at as usize],
            Variable::Captured(slot) => {
                let value = self.get(slot);
                let value = self.boxed(value);
                let top = self.b.ins().ushr_imm_u(value, bits::CELL_SHIFT);
                let is_cell = self.b.ins().icmp_imm_u(IntCC::Equal, top, bits::CELL_TOP as i64);
                self.go_on_if(is_cell, leave);
                let low = self.b.ins().ireduce(I32, value);
                let cell = self.b.ins().uextend(I64, low);
                self.cell(cell, leave)
            }
        }
    }

    /// Goes on when a variable whose value is `side` has one, or with `not` when it has none yet.
    fn initialized(&mut self, side: Side, not: bool, leave: Block) {
        // All others are values.
        if let (Side::Boxed(_), _) | (_, true) = (side, not) {
            let value = self.boxed(side);
            let unset = self.is(value, bits::UNINIT);
            let next = self.b.create_block();
            let (when_unset, when_set) = if not { (next, leave) } else { (leave, next) };
            self.b.ins().brif(unset, when_unset, &[], when_set, &[]);
            self.b.switch_to_block(next);
        }
    }

    fn exit(&mut self, gives: u64) -> Block {
        let b = &mut self.b;
        *self.exits.entry(gives).or_insert_with(|| {
            let block = b.create_block();
            b.set_cold_block(block);
            block
        })
    }

    /// Where a jump at `from` to `to` goes.
    fn target(&mut self, from: i32, to: i32) -> Block {
        if to <= from {
            let b = &mut self.b;
            return *self.backward.entry((from, to)).or_insert_with(|| b.create_block());
        }
        match self.blocks.get(&to) {
            Some(&block) => block,
            None => self.exit(leaves(to)),
        }
    }

    fn is_int(&mut self, value: Value) -> Value {
        let top = self.b.ins().ushr_imm_u(value, bits::INT_SHIFT);
        self.b.ins().icmp_imm_u(IntCC::Equal, top, bits::INT_TOP as i64)
    }

    fn is_float(&mut self, value: Value) -> Value {
        let most = self.bits(bits::NUM_MAX);
        self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, value, most)
    }

    /// The `i32` of an operand; goes on elsewhere when it is not in that form.
    fn int(&mut self, side: Side, other: Block) -> Value {
        match side {
            Side::Int(int) => int,
            side => {
                let value = self.boxed(side);
                let is_int = self.is_int(value);
                self.go_on_if(is_int, other);
                self.b.ins().ireduce(I32, value)
            }
        }
    }

    /// What `int` gives of the `i32` that `side` is, or `float` of any other number; leaves when
    /// it is none.
    fn number(&mut self, side: Side, gives: Type, leave: Block, int: impl FnOnce(&mut Self, Value) -> Value, float: impl FnOnce(&mut Self, Value) -> Value) -> Value {
        let value = match side {
            Side::Int(low) => return int(self, low),
            Side::Float(number) => return float(self, number),
            side => self.boxed(side),
        };
        let (ints, others, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let result = self.b.append_block_param(done, gives);
        let is_int = self.is_int(value);
        self.b.ins().brif(is_int, ints, &[], others, &[]);
        self.b.switch_to_block(ints);
        let low = self.b.ins().ireduce(I32, value);
        let given = int(self, low);
        self.b.ins().jump(done, &[BlockArg::Value(given)]);
        self.b.switch_to_block(others);
        let is_float = self.is_float(value);
        self.go_on_if(is_float, leave);
        let number = self.b.ins().bitcast(F64, MemFlagsData::new(), value);
        let given = float(self, number);
        self.b.ins().jump(done, &[BlockArg::Value(given)]);
        self.b.switch_to_block(done);
        result
    }

    /// The operand as an `f64`; leaves when it is no number.
    fn float(&mut self, side: Side, leave: Block) -> Value {
        self.number(side, F64, leave, |this, low| this.b.ins().fcvt_from_sint(F64, low), |_, number| number)
    }

    /// ToInt32 of the operand; leaves when it is no number, or one too large to be just cut.
    fn to_int32(&mut self, side: Side, leave: Block) -> Value {
        self.number(side, I32, leave, |_, low| low, |this, number| {
            let size = this.b.ins().fabs(number);
            let most = this.b.ins().f64const(EXACT_I64);
            // Not for NaN.
            let exact = this.b.ins().fcmp(FloatCC::LessThan, size, most);
            this.go_on_if(exact, leave);
            let whole = this.b.ins().fcvt_to_sint_sat(I64, number);
            this.b.ins().ireduce(I32, whole)
        })
    }

    /// The `i32` that an operand is, in whichever form; leaves for all others, `-0` too.
    fn whole(&mut self, side: Side, leave: Block) -> Value {
        self.number(side, I32, leave, |_, low| low, |this, number| {
            let whole = this.b.ins().fcvt_to_sint_sat(I32, number);
            let back = this.b.ins().fcvt_from_sint(F64, whole);
            let (back, value) = (this.boxed(Side::Float(back)), this.boxed(Side::Float(number)));
            let same = this.b.ins().icmp(IntCC::Equal, back, value);
            this.go_on_if(same, leave);
            whole
        })
    }

    /// `a op c`, for a slot of kind `wanted`.
    fn arith(&mut self, op: Arith, a: Operand, c: Operand, wanted: Kind, leave: Block) -> Side {
        let (a, c) = (self.numeric(a), self.numeric(c));
        if op == Arith::Rem {
            let (x, y) = (self.whole(a, leave), self.whole(c, leave));
            return Side::Int(self.rest(x, y, leave));
        }
        let floats = matches!((a, c), (Side::Float(_), _) | (_, Side::Float(_)));
        match wanted {
            Kind::Int => {
                let (x, y) = (self.int(a, leave), self.int(c, leave));
                return Side::Int(self.int_arith(op, x, y, leave));
            }
            Kind::Other if op != Arith::Div && !floats => {}
            _ => return Side::Float(self.float_arith(op, a, c, leave)),
        }
        let (others, done) = (self.b.create_block(), self.b.create_block());
        let result = self.b.append_block_param(done, I64);
        let (x, y) = (self.int(a, others), self.int(c, others));
        let int = self.int_arith(op, x, y, others);
        let value = self.boxed(Side::Int(int));
        self.b.ins().jump(done, &[BlockArg::Value(value)]);
        self.b.switch_to_block(others);
        let number = self.float_arith(op, a, c, leave);
        let value = self.boxed(Side::Float(number));
        self.b.ins().jump(done, &[BlockArg::Value(value)]);
        self.b.switch_to_block(done);
        Side::Boxed(result)
    }

    fn float_arith(&mut self, op: Arith, a: Side, c: Side, leave: Block) -> Value {
        let (x, y) = (self.float(a, leave), self.float(c, leave));
        match op {
            Arith::Add => self.b.ins().fadd(x, y),
            Arith::Sub => self.b.ins().fsub(x, y),
            Arith::Mul => self.b.ins().fmul(x, y),
            Arith::Div => self.b.ins().fdiv(x, y),
            Arith::Rem => unreachable!("`arith` does that with whole numbers"),
        }
    }

    /// `x % y` for `y` from 1 up, as most are; leaves for others, and when it is `-0`.
    fn rest(&mut self, x: Value, y: Value, leave: Block) -> Value {
        let divides = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThan, y, 0);
        self.go_on_if(divides, leave);
        let rest = self.b.ins().srem(x, y);
        let sure = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, x, 0);
        let some = self.b.ins().icmp_imm_s(IntCC::NotEqual, rest, 0);
        let fits = self.b.ins().bor(sure, some);
        self.go_on_if(fits, leave);
        rest
    }

    /// `x op y` when that is an `i32`: goes on at `other` on overflow and for `-0`.
    fn int_arith(&mut self, op: Arith, x: Value, y: Value, other: Block) -> Value {
        // Exact in 64 bits.
        let (wide_x, wide_y) = (self.b.ins().sextend(I64, x), self.b.ins().sextend(I64, y));
        let wide = match op {
            Arith::Add => self.b.ins().iadd(wide_x, wide_y),
            Arith::Sub => self.b.ins().isub(wide_x, wide_y),
            _ => self.b.ins().imul(wide_x, wide_y),
        };
        let low = self.b.ins().ireduce(I32, wide);
        let back = self.b.ins().sextend(I64, low);
        let mut fits = self.b.ins().icmp(IntCC::Equal, back, wide);
        if op == Arith::Mul {
            let some = self.b.ins().icmp_imm_s(IntCC::NotEqual, low, 0);
            let signs = self.b.ins().bor(x, y);
            let sure = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, signs, 0);
            let zero = self.b.ins().bor(some, sure);
            fits = self.b.ins().band(fits, zero);
        }
        self.go_on_if(fits, other);
        low
    }

    fn bitwise(&mut self, op: Bitwise, a: Operand, c: Operand, wanted: Kind, leave: Block) -> Side {
        let (a, c) = (self.numeric(a), self.numeric(c));
        let (x, y) = (self.to_int32(a, leave), self.to_int32(c, leave));
        // A shift by more than 31 is one by its low five bits, here as in JavaScript.
        let value = match op {
            Bitwise::And => self.b.ins().band(x, y),
            Bitwise::Or => self.b.ins().bor(x, y),
            Bitwise::Xor => self.b.ins().bxor(x, y),
            Bitwise::Shl => self.b.ins().ishl(x, y),
            Bitwise::Shr => self.b.ins().sshr(x, y),
            Bitwise::UShr => self.b.ins().ushr(x, y),
        };
        if op != Bitwise::UShr {
            return Side::Int(value);
        }
        // From 2^31 up it is no `i32`.
        let fits = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, value, 0);
        if wanted == Kind::Int {
            self.go_on_if(fits, leave);
            return Side::Int(value);
        }
        let number = self.b.ins().fcvt_from_uint(F64, value);
        if wanted == Kind::Float {
            return Side::Float(number);
        }
        let (int, float) = (self.boxed(Side::Int(value)), self.boxed(Side::Float(number)));
        Side::Boxed(self.b.ins().select(fits, int, float))
    }

    /// Goes to `yes` when `a` and `c` are in one of `orders`, else to `no`.
    fn order(&mut self, orders: u8, a: Operand, c: Operand, leave: Block, yes: Block, no: Block) {
        let (a, c) = (self.numeric(a), self.numeric(c));
        let (ints, reals) = conditions(orders);
        if !matches!((a, c), (Side::Float(_), _) | (_, Side::Float(_))) {
            let others = self.b.create_block();
            let (x, y) = (self.int(a, others), self.int(c, others));
            let holds = self.b.ins().icmp(ints, x, y);
            self.b.ins().brif(holds, yes, &[], no, &[]);
            self.b.switch_to_block(others);
        }
        let (x, y) = (self.float(a, leave), self.float(c, leave));
        let holds = self.b.ins().fcmp(reals, x, y);
        self.b.ins().brif(holds, yes, &[], no, &[]);
    }

    /// Goes to `yes` when `side` is true, else to `no`.
    fn truthy(&mut self, side: Side, leave: Block, yes: Block, no: Block) {
        if let Side::Boxed(value) = side {
            let is_true = self.is(value, bits::TRUE);
            let next = self.b.create_block();
            self.b.ins().brif(is_true, yes, &[], next, &[]);
            self.b.switch_to_block(next);
            for constant in [bits::FALSE, bits::UNDEFINED, bits::NULL] {
                let is_it = self.is(value, constant);
                let next = self.b.create_block();
                self.b.ins().brif(is_it, no, &[], next, &[]);
                self.b.switch_to_block(next);
            }
        }
        let holds = match side {
            Side::Bool(holds) => holds,
            side => self.number(side, I8, leave, |this, low| this.b.ins().icmp_imm_s(IntCC::NotEqual, low, 0), |this, number| {
                let zero = this.b.ins().f64const(0.0);
                // Neither 0 nor NaN.
                this.b.ins().fcmp(FloatCC::OrderedNotEqual, number, zero)
            }),
        };
        self.b.ins().brif(holds, yes, &[], no, &[]);
    }

    /// A boolean in `dst` for a test that goes one of two ways.
    fn decide(&mut self, dst: u16, not: bool, test: impl FnOnce(&mut Self, Block, Block)) {
        let (yes, no, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let result = self.b.append_block_param(done, I8);
        test(self, yes, no);
        for (block, holds) in [(yes, !not), (no, not)] {
            self.b.switch_to_block(block);
            let holds = self.b.ins().iconst(I8, i64::from(holds));
            self.b.ins().jump(done, &[BlockArg::Value(holds)]);
        }
        self.b.switch_to_block(done);
        self.set(dst, Side::Bool(result));
    }

    fn step(&mut self, from: i32, leave: i32, op: Op) {
        let leave = self.exit(leaves(leave));
        match op {
            Op::Const { dst, bits } => {
                let side = match Kind::of(bits) {
                    Kind::Int => Side::Int(self.b.ins().iconst(I32, i64::from(bits as u32 as i32))),
                    Kind::Float => Side::Float(self.b.ins().f64const(f64::from_bits(bits))),
                    Kind::Bool => Side::Bool(self.b.ins().iconst(I8, i64::from(bits == bits::TRUE))),
                    Kind::Other => Side::Boxed(self.bits(bits)),
                };
                self.set(dst, side);
            }
            Op::Move { dst, src } => {
                let value = self.get(src);
                self.set(dst, value);
            }
            Op::Read { dst, src } => {
                let value = self.get(src);
                self.initialized(value, false, leave);
                self.set(dst, value);
            }
            Op::Write { first, dst, src } => {
                let old = self.get(dst);
                self.initialized(old, first, leave);
                let value = self.get(src);
                self.set(dst, value);
            }
            Op::Load { dst, from } => {
                let at = self.variable(from, leave);
                let value = Side::Boxed(self.b.ins().load(I64, MemFlagsData::trusted(), at, 0));
                self.initialized(value, false, leave);
                self.set(dst, value);
            }
            Op::Store { first, to, src } => {
                let at = self.variable(to, leave);
                let old = Side::Boxed(self.b.ins().load(I64, MemFlagsData::trusted(), at, 0));
                self.initialized(old, first, leave);
                let value = self.get(src);
                let value = self.boxed(value);
                self.b.ins().store(MemFlagsData::trusted(), value, at, 0);
            }
            Op::Arith { op, dst, a, b } => {
                let value = self.arith(op, a, b, self.kinds.get(dst), leave);
                self.set(dst, value);
            }
            Op::Bitwise { op, dst, a, b } => {
                let value = self.bitwise(op, a, b, self.kinds.get(dst), leave);
                self.set(dst, value);
            }
            Op::Negate { dst, src } => {
                let number = self.numeric(Operand::Slot(src));
                let number = self.float(number, leave);
                let value = self.b.ins().fneg(number);
                self.set(dst, Side::Float(value));
            }
            Op::Number { dst, src } => {
                let value = match self.numeric(Operand::Slot(src)) {
                    Side::Boxed(value) => Side::Float(self.float(Side::Boxed(value), leave)),
                    side => side,
                };
                self.set(dst, value);
            }
            Op::Order { orders, dst, a, b } => self.decide(dst, false, |this, yes, no| this.order(orders, a, b, leave, yes, no)),
            Op::Truthy { not, dst, src } => {
                let value = self.get(src);
                self.decide(dst, not, |this, yes, no| this.truthy(value, leave, yes, no));
            }
            Op::Jump { to } => {
                let to = self.target(from, to);
                self.b.ins().jump(to, &[]);
            }
            Op::JumpOrder { orders, a, b, yes, no } => {
                let (yes, no) = (self.target(from, yes), self.target(from, no));
                self.order(orders, a, b, leave, yes, no);
            }
            Op::JumpTruthy { src, yes, no } => {
                let (yes, no) = (self.target(from, yes), self.target(from, no));
                let value = self.get(src);
                self.truthy(value, leave, yes, no);
            }
            Op::JumpNumber { src, yes, no } => {
                let (yes, no) = (self.target(from, yes), self.target(from, no));
                match self.get(src) {
                    Side::Int(_) | Side::Float(_) => self.b.ins().jump(yes, &[]),
                    Side::Bool(_) => self.b.ins().jump(no, &[]),
                    Side::Boxed(value) => {
                        let (is_int, is_float) = (self.is_int(value), self.is_float(value));
                        let is_number = self.b.ins().bor(is_int, is_float);
                        self.b.ins().brif(is_number, yes, &[], no, &[])
                    }
                };
            }
        }
    }

    fn finish(mut self, isa: &dyn TargetIsa) {
        for ((from, to), block) in std::mem::take(&mut self.backward) {
            self.b.switch_to_block(block);
            let left = self.b.use_var(self.steps);
            let empty = self.exit(refuels(to, from));
            self.go_on_if(left, empty);
            let left = self.b.ins().iadd_imm_s(left, -1);
            self.b.def_var(self.steps, left);
            let to = match self.blocks.get(&to) {
                Some(&block) => block,
                None => self.exit(leaves(to)),
            };
            self.b.ins().jump(to, &[]);
        }
        for (gives, block) in std::mem::take(&mut self.exits) {
            self.b.switch_to_block(block);
            for slot in self.written.clone() {
                let value = match self.get(slot) {
                    Side::Float(number) => self.compact(number),
                    side => self.boxed(side),
                };
                self.b.ins().store(MemFlagsData::trusted(), value, self.frame, offset(slot));
            }
            let left = self.b.use_var(self.steps);
            self.b.ins().store(MemFlagsData::trusted(), left, self.given, offset_of!(Context, steps) as i32);
            let gives = self.bits(gives);
            self.b.ins().return_(&[gives]);
        }
        self.b.seal_all_blocks();
        self.b.finalize(isa.frontend_config());
    }
}

/// The conditions that hold in `orders`, for integers and for floats, where none does with NaN.
fn conditions(orders: u8) -> (IntCC, FloatCC) {
    const UP_TO: u8 = LESS | EQUAL;
    const FROM: u8 = GREATER | EQUAL;
    match orders {
        LESS => (IntCC::SignedLessThan, FloatCC::LessThan),
        UP_TO => (IntCC::SignedLessThanOrEqual, FloatCC::LessThanOrEqual),
        GREATER => (IntCC::SignedGreaterThan, FloatCC::GreaterThan),
        FROM => (IntCC::SignedGreaterThanOrEqual, FloatCC::GreaterThanOrEqual),
        EQUAL => (IntCC::Equal, FloatCC::Equal),
        _ => (IntCC::NotEqual, FloatCC::OrderedNotEqual),
    }
}
