//! A region as Cranelift's IR.
//!
//! The region's variables ([Webs]) are the function's, each held as what it is ([Kinds]). One whose
//! value from before the loop counts is read from the frame at the start and stored back where the
//! region leaves. Any other is written before it is read, and goes to the frame as it is written:
//! where the region leaves before that, the frame still has what it had. In between nothing else
//! looks at the frame: what little the code asks the runtime (`typed`) only looks at the heap.

use crate::kinds::Kinds;
use crate::webs::Webs;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::types::{F64, I8, I32, I64};
use cranelift_codegen::ir::{AbiParam, Block, BlockArg, Function, InstBuilder, MemFlagsData, Signature, Type, Value};
use cranelift_codegen::isa::TargetIsa;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable as Var};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::mem::offset_of;
use crate::functions::Whole;
use crate::typed::Cached;
use cranelift_codegen::ir::SigRef;
use vela_vm::tier::orders::{EQUAL, GREATER, LESS, LOOSE, STRICT};
use vela_vm::tier::{Arith, Bitwise, Context, Kind, Op, Operand, Variable, bits, layout, leaves, refuels};

/// From here on ToInt32 of a number is not a conversion to `i64`, cut.
const EXACT_I64: f64 = 9_223_372_036_854_775_808.0;

pub(crate) fn lower(webs: &Webs, kinds: &Kinds, isa: &dyn TargetIsa, func: &mut Function, context: &mut FunctionBuilderContext) {
    let region = &webs.region;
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
    let globals_at = read(&mut b, pointer, offset_of!(Context, globals));
    let sites = read(&mut b, pointer, offset_of!(Context, sites));
    let sites_at = read(&mut b, pointer, offset_of!(Context, site_numbers));
    let fields = [
        offset_of!(Context, cells),
        offset_of!(Context, cell_count),
        offset_of!(Context, arrays),
        offset_of!(Context, objects),
        offset_of!(Context, values),
        offset_of!(Context, inherited),
    ];
    let fields = fields.into_iter().map(|at| (at, read(&mut b, I64, at))).collect();
    let steps = b.declare_var(I64);
    b.def_var(steps, left);

    let used: BTreeSet<u16> = region.steps.iter().flat_map(|step| step.op.sources().chain(step.op.dst())).collect();
    let slots = used.into_iter().map(|slot| (slot, b.declare_var(if kinds.is_wide(slot) { I64 } else { held(kinds.get(slot)) }))).collect();
    let blocks: HashMap<i32, Block> = region.labels.iter().map(|&(place, _)| (place, b.create_block())).collect();
    let starts: HashMap<u32, Block> = region.labels.iter().map(|&(place, at)| (at, blocks[&place])).collect();
    // Before anything is written it leaves by a way of its own, which stores nothing.
    let refused = b.create_block();
    b.set_cold_block(refused);
    let written = region.steps.iter().filter_map(|step| step.op.dst()).filter(|slot| webs.given.contains(slot)).collect();
    let looks = b.import_signature(crate::stubs::asked(isa));
    let mut lower = Lower {
        at: 0,
        cached: BTreeMap::new(),
        looks: Some(looks),
        rounds: rounds(isa),
        system: isa.default_call_conv(),
        b,
        webs,
        kinds,
        given,
        frame,
        fields,
        slots,
        written,
        steps,
        whole: None,
        tight: None,
        globals: Vec::new(),
        sites: Vec::new(),
        blocks,
        exits: BTreeMap::new(),
        backward: BTreeMap::new(),
    };
    for &slot in &webs.given {
        lower.take(slot, refused);
    }
    // Where the module's variables are does not change while the code runs.
    for at in 0..region.globals.len() {
        let cell = lower.b.ins().uload32(MemFlagsData::trusted(), globals_at, at as i32 * 4);
        let place = lower.cell(cell, refused);
        lower.globals.push(place);
    }
    for at in 0..region.sites.len() {
        let site = lower.b.ins().uload32(MemFlagsData::trusted(), sites_at, at as i32 * 4);
        let offset = lower.b.ins().imul_imm_u(site, layout::SITE as i64);
        let place = lower.b.ins().iadd(sites, offset);
        lower.sites.push(place);
    }
    lower.keep_seen();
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
        lower.at = at;
        lower.step(step.from, step.leave, step.op);
        open = !step.op.ends();
    }
    lower.finish(isa);
}

/// Whether the processor rounds floats to whole ones by an instruction: code calls nothing. Code
/// is made for the kind of processor that this one is.
pub(crate) fn rounds(isa: &dyn TargetIsa) -> bool {
    !cfg!(target_arch = "x86_64") || isa.isa_flags().iter().any(|flag| flag.name == "has_sse41" && flag.as_bool() == Some(true))
}

pub(crate) fn offset(slot: u16) -> i32 {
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
pub(crate) enum Side {
    Int(Value),
    Float(Value),
    /// A whole number that a float has exactly, in 64 bits (see [Kinds::is_wide]).
    Wide(Value),
    /// 0 or 1.
    Bool(Value),
    /// A value's bits.
    Boxed(Value),
}

pub(crate) struct Lower<'a> {
    pub(crate) b: FunctionBuilder<'a>,
    pub(crate) webs: &'a Webs,
    pub(crate) kinds: &'a Kinds,
    /// The [Context].
    pub(crate) given: Value,
    pub(crate) frame: Value,
    /// What a loop reads of the context at its start, by where it is there.
    pub(crate) fields: BTreeMap<usize, Value>,
    pub(crate) slots: BTreeMap<u16, Var>,
    /// The slots to store where it leaves.
    pub(crate) written: BTreeSet<u16>,
    pub(crate) steps: Var,
    /// For a function, whose values are in the frame at all times.
    pub(crate) whole: Option<Whole<'a>>,
    /// For the second compiler, where the values are in registers.
    pub(crate) tight: Option<crate::tight::Regs>,
    /// Where each of the region's globals and property sites is.
    pub(crate) globals: Vec<Value>,
    pub(crate) sites: Vec<Value>,
    pub(crate) blocks: HashMap<i32, Block>,
    /// Where the function returns, by what it returns.
    pub(crate) exits: BTreeMap<u64, Block>,
    /// The jumps, by where they are and go to, that spend a step.
    pub(crate) backward: BTreeMap<(i32, i32), Block>,
    /// In a loop, the step being written, what those that keep it saw last (see `typed`), and the
    /// signature of the helpers they ask.
    pub(crate) at: usize,
    pub(crate) cached: BTreeMap<usize, Cached>,
    pub(crate) looks: Option<SigRef>,
    /// See [rounds].
    pub(crate) rounds: bool,
    /// See [Whole::system].
    pub(crate) system: cranelift_codegen::isa::CallConv,
}

impl<'a> Lower<'a> {
    /// For code that keeps its values in the frame.
    pub(crate) fn whole_function(mut b: FunctionBuilder<'a>, webs: &'a Webs, kinds: &'a Kinds, given: Value, frame: Value, whole: Whole<'a>, blocks: HashMap<i32, Block>) -> Self {
        let steps = b.declare_var(I64);
        Self {
            at: 0,
            cached: BTreeMap::new(),
            looks: None,
            rounds: whole.rounds,
            system: whole.system,
            b,
            webs,
            kinds,
            given,
            frame,
            fields: BTreeMap::new(),
            slots: BTreeMap::new(),
            written: BTreeSet::new(),
            steps,
            whole: Some(whole),
            tight: None,
            globals: Vec::new(),
            sites: Vec::new(),
            blocks,
            exits: BTreeMap::new(),
            backward: BTreeMap::new(),
        }
    }
}

impl Lower<'_> {
    /// A field of the context that does not change while the code runs.
    pub(crate) fn field_of_context(&mut self, at: usize) -> Value {
        let Some(&value) = self.fields.get(&at) else {
            // The values may move, in what the code calls.
            let flags = match at == offset_of!(Context, values) || at == offset_of!(Context, chains) {
                true => MemFlagsData::trusted(),
                false => MemFlagsData::trusted().with_readonly(true).with_can_move(true),
            };
            return self.b.ins().load(I64, flags, self.given, at as i32);
        };
        value
    }

    /// Reads slot `slot` from the frame; goes on elsewhere when it is not what it is held as.
    pub(crate) fn take(&mut self, slot: u16, refused: Block) {
        let value = self.b.ins().load(I64, MemFlagsData::trusted(), self.frame, offset(slot));
        let (Side::Int(value) | Side::Float(value) | Side::Wide(value) | Side::Bool(value) | Side::Boxed(value)) = self.open(value, self.kinds.get(slot), refused);
        self.b.def_var(self.slots[&slot], value);
    }

    /// The value with these bits as one of kind `kind`; goes on elsewhere when it is not.
    pub(crate) fn open(&mut self, value: Value, kind: Kind, other: Block) -> Side {
        match kind {
            Kind::Int => Side::Int(self.int(Side::Boxed(value), other)),
            Kind::Float => Side::Float(self.float(Side::Boxed(value), other)),
            Kind::Bool => {
                let no = self.bits(bits::FALSE);
                let from = self.b.ins().isub(value, no);
                let is_bool = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, from, 1);
                self.go_on_if(is_bool, other);
                Side::Bool(self.b.ins().ireduce(I8, from))
            }
            Kind::Other => Side::Boxed(value),
        }
    }

    /// A `u32` of a record or a site.
    pub(crate) fn field(&mut self, record: Value, at: usize) -> Value {
        self.b.ins().uload32(MemFlagsData::trusted(), record, at as i32)
    }

    /// The record of what `slot` holds: an array's, or with `object` an object's. Leaves when it
    /// is something else.
    pub(crate) fn record(&mut self, slot: u16, object: bool, leave: Block) -> Value {
        let value = self.get(slot);
        let value = self.boxed(value);
        self.record_of(value, object, leave)
    }

    pub(crate) fn record_of(&mut self, value: Value, object: bool, leave: Block) -> Value {
        let (top, records, size) = match object {
            false => (bits::ARRAY_TOP, offset_of!(Context, arrays), layout::ARRAY),
            true => (bits::OBJECT_TOP, offset_of!(Context, objects), layout::OBJECT),
        };
        let has = self.b.ins().ushr_imm_u(value, bits::OBJECT_SHIFT);
        let is_one = self.b.ins().icmp_imm_u(IntCC::Equal, has, top as i64);
        self.go_on_if(is_one, leave);
        self.record_at(value, records, size)
    }

    /// The record of `value`, which is known to have one of `size` bytes among those that the
    /// context has at `records`.
    pub(crate) fn record_at(&mut self, value: Value, records: usize, size: usize) -> Value {
        let records = self.field_of_context(records);
        let low = self.b.ins().ireduce(I32, value);
        let number = self.b.ins().uextend(I64, low);
        let offset = self.b.ins().imul_imm_u(number, size as i64);
        self.b.ins().iadd(records, offset)
    }

    /// Where value `at` of a record that starts at `start` is.
    pub(crate) fn value_at(&mut self, start: Value, at: Value) -> Value {
        let place = self.b.ins().iadd(start, at);
        let offset = self.b.ins().ishl_imm_u(place, 3);
        let values = self.field_of_context(offset_of!(Context, values));
        self.b.ins().iadd(values, offset)
    }

    /// An array index, in 64 bits: a negative number is one no array has.
    pub(crate) fn index(&mut self, key: u16, leave: Block) -> Value {
        let key = self.numeric(Operand::Slot(key));
        let index = self.whole(key, leave);
        self.b.ins().uextend(I64, index)
    }

    /// Writes to `dst` what is at `place`; leaves when it is not of the slot's kind, or `never`.
    pub(crate) fn read(&mut self, dst: u16, place: Value, never: u64, leave: Block) {
        let value = self.b.ins().load(I64, MemFlagsData::trusted(), place, 0);
        let kind = self.kinds.get(dst);
        // No other kind has it.
        if kind == Kind::Other {
            let is_it = self.is(value, never);
            let next = self.b.create_block();
            self.b.ins().brif(is_it, leave, &[], next, &[]);
            self.b.switch_to_block(next);
        }
        let value = self.open(value, kind, leave);
        self.set(dst, value);
    }

    pub(crate) fn set_element(&mut self, array: u16, key: u16, src: u16, leave: Block) {
        let record = self.record(array, false, leave);
        let index = self.index(key, leave);
        let flags = self.b.ins().uload16(I64, MemFlagsData::trusted(), record, layout::ARRAY_FLAGS as i32);
        let plain = self.b.ins().icmp_imm_u(IntCC::Equal, flags, 0);
        self.go_on_if(plain, leave);
        let len = self.field(record, layout::ARRAY_LEN);
        let (more, store) = (self.b.create_block(), self.b.create_block());
        let has = self.b.ins().icmp(IntCC::UnsignedLessThan, index, len);
        self.b.ins().brif(has, store, &[], more, &[]);
        self.b.switch_to_block(more);
        let next = self.b.ins().icmp(IntCC::Equal, index, len);
        self.go_on_if(next, leave);
        let capacity = self.field(record, layout::ARRAY_CAPACITY);
        let room = self.b.ins().icmp(IntCC::UnsignedLessThan, index, capacity);
        self.go_on_if(room, leave);
        let inherited = self.field_of_context(offset_of!(Context, inherited));
        let own = self.b.ins().icmp_imm_u(IntCC::Equal, inherited, 0);
        self.go_on_if(own, leave);
        let len = self.b.ins().iadd_imm_s(len, 1);
        self.b.ins().istore32(MemFlagsData::trusted(), len, record, layout::ARRAY_LEN as i32);
        self.b.ins().jump(store, &[]);
        self.b.switch_to_block(store);
        let start = self.field(record, layout::ARRAY_START);
        let place = self.value_at(start, index);
        self.write(place, src);
    }

    /// What to store for `side`: a number as it is, not by way of another register.
    pub(crate) fn stored(&mut self, side: Side) -> Value {
        match side {
            Side::Float(number) => number,
            Side::Wide(whole) => self.b.ins().fcvt_from_sint(F64, whole),
            side => self.boxed(side),
        }
    }

    pub(crate) fn write(&mut self, place: Value, src: u16) {
        let value = self.get(src);
        let value = self.stored(value);
        self.b.ins().store(MemFlagsData::trusted(), value, place, 0);
    }

    /// Where the object in `slot` has the property that `site` found last, when it has the same
    /// structure as that one; leaves otherwise. To write it, when it stays with that.
    pub(crate) fn property(&mut self, slot: u16, site: u32, write: bool, leave: Block) -> Value {
        let site = self.site(site);
        let record = self.record(slot, true, leave);
        let shape = self.field(record, layout::OBJECT_SHAPE);
        let known = self.field(site, layout::SITE_SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, shape, known);
        self.go_on_if(same, leave);
        let at = self.field(site, layout::SITE_SLOT);
        if write {
            let next = self.field(site, layout::SITE_NEXT);
            let stays = self.b.ins().icmp(IntCC::Equal, next, shape);
            self.go_on_if(stays, leave);
            let capacity = self.field(record, layout::OBJECT_CAPACITY);
            let has = self.b.ins().icmp(IntCC::UnsignedLessThan, at, capacity);
            self.go_on_if(has, leave);
        } else {
            let holder = self.field(site, layout::SITE_HOLDER);
            let own = self.b.ins().icmp_imm_u(IntCC::Equal, holder, i64::from(layout::OWN));
            self.go_on_if(own, leave);
        }
        let start = self.field(record, layout::OBJECT_START);
        self.value_at(start, at)
    }

    pub(crate) fn get(&mut self, slot: u16) -> Side {
        if self.tight.as_ref().is_some_and(|regs| regs.on) {
            return self.register(slot);
        }
        if self.whole.is_some() {
            return self.known(slot);
        }
        let value = self.b.use_var(self.slots[&slot]);
        match self.kinds.get(slot) {
            _ if self.kinds.is_wide(slot) => Side::Wide(value),
            Kind::Int => Side::Int(value),
            Kind::Float => Side::Float(value),
            Kind::Bool => Side::Bool(value),
            Kind::Other => Side::Boxed(value),
        }
    }

    /// Writes `side`, of a kind that the slot's covers.
    pub(crate) fn set(&mut self, slot: u16, side: Side) {
        if self.tight.as_ref().is_some_and(|regs| regs.on) {
            // Boxed, as one variable whatever way it is written from.
            let value = self.boxed(side);
            return self.define(slot, Side::Boxed(value));
        }
        if self.whole.is_some() {
            return self.keep(slot, side);
        }
        let value = match (self.kinds.get(slot), side) {
            (_, Side::Wide(value)) => value,
            (Kind::Int, Side::Int(value)) | (Kind::Float, Side::Float(value)) | (Kind::Bool, Side::Bool(value)) => value,
            (Kind::Float, Side::Int(value)) => self.b.ins().fcvt_from_sint(F64, value),
            (Kind::Other, side) => self.boxed(side),
            (kind, _) => unreachable!("a step writes what `kinds::result` says: r{slot} is {kind:?}"),
        };
        self.b.def_var(self.slots[&slot], value);
        if !self.webs.given.contains(&slot) {
            let value = self.stored(side);
            self.b.ins().store(MemFlagsData::trusted(), value, self.frame, offset(self.webs.home(slot)));
        }
    }

    pub(crate) fn side(&mut self, operand: Operand) -> Side {
        match operand {
            Operand::Slot(slot) => self.get(slot),
            Operand::Int(int) => Side::Int(self.b.ins().iconst(I32, i64::from(int))),
        }
    }

    /// An operand of arithmetic, where a boolean is as good as any other value.
    pub(crate) fn numeric(&mut self, operand: Operand) -> Side {
        match self.side(operand) {
            side @ Side::Bool(_) => Side::Boxed(self.boxed(side)),
            side => side,
        }
    }

    pub(crate) fn boxed(&mut self, side: Side) -> Value {
        match side {
            Side::Int(int) => {
                let low = self.b.ins().uextend(I64, int);
                let top = self.bits(bits::INT_TOP << bits::INT_SHIFT);
                self.b.ins().bor(low, top)
            }
            Side::Float(number) => self.b.ins().bitcast(I64, MemFlagsData::new(), number),
            Side::Wide(whole) => {
                let number = self.b.ins().fcvt_from_sint(F64, whole);
                self.boxed(Side::Float(number))
            }
            Side::Bool(holds) => {
                let one = self.b.ins().uextend(I64, holds);
                let no = self.bits(bits::FALSE);
                self.b.ins().iadd(no, one)
            }
            Side::Boxed(value) => value,
        }
    }

    /// A number for the interpreter, which is faster with the integer form.
    pub(crate) fn compact(&mut self, number: Value) -> Value {
        let float = self.boxed(Side::Float(number));
        let whole = self.b.ins().fcvt_to_sint_sat(I32, number);
        let back = self.b.ins().fcvt_from_sint(F64, whole);
        let back = self.boxed(Side::Float(back));
        // By bits: `-0` and NaN are not what comes back.
        let same = self.b.ins().icmp(IntCC::Equal, back, float);
        let int = self.boxed(Side::Int(whole));
        self.b.ins().select(same, int, float)
    }

    pub(crate) fn bits(&mut self, bits: u64) -> Value {
        self.b.ins().iconst(I64, bits as i64)
    }

    pub(crate) fn is(&mut self, value: Value, bits: u64) -> Value {
        let bits = self.bits(bits);
        self.b.ins().icmp(IntCC::Equal, value, bits)
    }

    /// A new block, which code goes on in when `condition` holds; else at `other`.
    pub(crate) fn go_on_if(&mut self, condition: Value, other: Block) {
        let next = self.b.create_block();
        self.b.ins().brif(condition, next, &[], other, &[]);
        self.b.switch_to_block(next);
    }

    /// Where cell number `cell` is; goes on elsewhere when there is none.
    pub(crate) fn cell(&mut self, cell: Value, other: Block) -> Value {
        let count = self.field_of_context(offset_of!(Context, cell_count));
        let is_one = self.b.ins().icmp(IntCC::UnsignedLessThan, cell, count);
        self.go_on_if(is_one, other);
        let offset = self.b.ins().ishl_imm_u(cell, 3);
        let cells = self.field_of_context(offset_of!(Context, cells));
        self.b.ins().iadd(cells, offset)
    }

    pub(crate) fn variable(&mut self, variable: Variable, leave: Block) -> Value {
        match variable {
            Variable::Global(at) => match self.whole {
                None => self.globals[at as usize],
                Some(_) => {
                    let cell = self.constant(1 + self.webs.region.sites.len() + at as usize);
                    self.cell(cell, leave)
                }
            },
            Variable::Captured(slot) => {
                if let Some(cell) = self.cell_in(slot) {
                    let cells = self.field_of_context(offset_of!(Context, cells));
                    return self.b.ins().iadd_imm_s(cells, i64::from(cell) * 8);
                }
                let value = self.get(slot);
                let value = self.boxed(value);
                if self.is_capture(slot) {
                    let low = self.b.ins().ireduce(I32, value);
                    let cell = self.b.ins().uextend(I64, low);
                    let cells = self.field_of_context(offset_of!(Context, cells));
                    return self.item(cells, cell, 8);
                }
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
    pub(crate) fn initialized(&mut self, side: Side, not: bool, leave: Block) {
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

    pub(crate) fn exit(&mut self, gives: u64) -> Block {
        if let Some(undo) = self.tight.as_ref().and_then(|regs| regs.undo) {
            return undo;
        }
        if self.is_inside() {
            return self.inside(gives as u32 as i32, vela_vm::tier::left::GUESSED);
        }
        let block = match self.exits.get(&gives) {
            Some(&block) => block,
            None => {
                let block = self.b.create_block();
                self.cold(block);
                self.exits.insert(gives, block);
                block
            }
        };
        match self.tight.as_ref().is_some_and(|regs| regs.on) {
            true => self.leaves_storing(block),
            false => block,
        }
    }

    /// Where a jump at `from` to `to` goes.
    pub(crate) fn target(&mut self, from: i32, to: i32) -> Block {
        if to <= from {
            let b = &mut self.b;
            return *self.backward.entry((from, to)).or_insert_with(|| b.create_block());
        }
        match self.blocks.get(&to) {
            Some(&block) => block,
            None => self.exit(leaves(to)),
        }
    }

    pub(crate) fn is_int(&mut self, value: Value) -> Value {
        let top = self.b.ins().ushr_imm_u(value, bits::INT_SHIFT);
        self.b.ins().icmp_imm_u(IntCC::Equal, top, bits::INT_TOP as i64)
    }

    pub(crate) fn is_float(&mut self, value: Value) -> Value {
        let most = self.bits(bits::NUM_MAX);
        self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, value, most)
    }

    /// The `i32` of an operand; goes on elsewhere when it is not in that form.
    pub(crate) fn int(&mut self, side: Side, other: Block) -> Value {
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
    pub(crate) fn number(&mut self, side: Side, gives: Type, leave: Block, int: impl FnOnce(&mut Self, Value) -> Value, float: impl FnOnce(&mut Self, Value) -> Value) -> Value {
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
    pub(crate) fn float(&mut self, side: Side, leave: Block) -> Value {
        self.number(side, F64, leave, |this, low| this.b.ins().fcvt_from_sint(F64, low), |_, number| number)
    }

    /// [Self::float], where it is mostly a float: that way comes first.
    pub(crate) fn real(&mut self, side: Side, other: Block) -> Value {
        let value = match side {
            Side::Int(low) => return self.b.ins().fcvt_from_sint(F64, low),
            Side::Float(number) => return number,
            side => self.boxed(side),
        };
        let (ints, done) = (self.b.create_block(), self.b.create_block());
        let result = self.b.append_block_param(done, F64);
        let number = self.b.ins().bitcast(F64, MemFlagsData::new(), value);
        let is_float = self.is_float(value);
        self.b.ins().brif(is_float, done, &[BlockArg::Value(number)], ints, &[]);
        self.b.switch_to_block(ints);
        let is_int = self.is_int(value);
        self.go_on_if(is_int, other);
        let low = self.b.ins().ireduce(I32, value);
        let number = self.b.ins().fcvt_from_sint(F64, low);
        self.b.ins().jump(done, &[BlockArg::Value(number)]);
        self.b.switch_to_block(done);
        result
    }

    /// ToInt32 of the operand; leaves when it is no number, or one too large to be just cut.
    pub(crate) fn to_int32(&mut self, side: Side, leave: Block) -> Value {
        if let Side::Wide(whole) = side {
            return self.b.ins().ireduce(I32, whole);
        }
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
    pub(crate) fn whole(&mut self, side: Side, leave: Block) -> Value {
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
    pub(crate) fn arith(&mut self, op: Arith, a: Operand, c: Operand, wanted: Kind, leave: Block) -> Side {
        let (a, c) = (self.numeric(a), self.numeric(c));
        if op == Arith::Rem {
            let (x, y) = (self.whole(a, leave), self.whole(c, leave));
            return Side::Int(self.rest(x, y, leave));
        }
        let floats = matches!((a, c), (Side::Float(_), _) | (_, Side::Float(_)));
        match wanted {
            Kind::Int if op != Arith::Pow => {
                let (x, y) = (self.int(a, leave), self.int(c, leave));
                return Side::Int(self.int_arith(op, x, y, leave));
            }
            Kind::Other if !matches!(op, Arith::Div | Arith::Pow) && !floats => {}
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

    /// The sum or difference of whole numbers, exactly.
    pub(crate) fn sum(&mut self, op: Arith, a: Operand, c: Operand) -> Side {
        let [x, y] = [a, c].map(|operand| match self.side(operand) {
            Side::Wide(whole) => whole,
            Side::Int(int) => self.b.ins().sextend(I64, int),
            _ => unreachable!("`Kinds` makes a sum wide when both sides are whole numbers"),
        });
        Side::Wide(if op == Arith::Sub { self.b.ins().isub(x, y) } else { self.b.ins().iadd(x, y) })
    }

    pub(crate) fn float_arith(&mut self, op: Arith, a: Side, c: Side, leave: Block) -> Value {
        let (x, y) = (self.float(a, leave), self.float(c, leave));
        match op {
            Arith::Add | Arith::Step => self.b.ins().fadd(x, y),
            Arith::Sub => self.b.ins().fsub(x, y),
            Arith::Mul => self.b.ins().fmul(x, y),
            Arith::Div => self.b.ins().fdiv(x, y),
            Arith::Rem => unreachable!("`arith` does that with whole numbers"),
            Arith::Pow => self.power(x, y),
        }
    }

    /// `x ** y`: a square here, which is what the runtime gives for one, and the rest by it.
    fn power(&mut self, x: Value, y: Value) -> Value {
        let (square, other, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let result = self.b.append_block_param(done, F64);
        let two = self.b.ins().f64const(2.0);
        let is_two = self.b.ins().fcmp(FloatCC::Equal, y, two);
        self.b.ins().brif(is_two, square, &[], other, &[]);
        self.b.switch_to_block(square);
        let value = self.b.ins().fmul(x, x);
        self.b.ins().jump(done, &[BlockArg::Value(value)]);
        self.b.switch_to_block(other);
        let value = self.math_called(vela_vm::tier::MATH_POW, x, y);
        self.b.ins().jump(done, &[BlockArg::Value(value)]);
        self.b.switch_to_block(done);
        result
    }

    /// `x % y` for `y` from 1 up, as most are; leaves for others, and when it is `-0`.
    pub(crate) fn rest(&mut self, x: Value, y: Value, leave: Block) -> Value {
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
    pub(crate) fn int_arith(&mut self, op: Arith, x: Value, y: Value, other: Block) -> Value {
        self.int_arith_checked(op, x, y, true, true, other)
    }

    /// [Self::int_arith], without what is known to hold: `over` and `minus` say what may not.
    pub(crate) fn int_arith_checked(&mut self, op: Arith, x: Value, y: Value, over: bool, minus: bool, other: Block) -> Value {
        if !over && !(minus && op == Arith::Mul) {
            return match op {
                Arith::Add | Arith::Step => self.b.ins().iadd(x, y),
                Arith::Sub => self.b.ins().isub(x, y),
                _ => self.b.ins().imul(x, y),
            };
        }
        let (low, overflows) = match op {
            Arith::Add | Arith::Step => self.b.ins().sadd_overflow(x, y),
            Arith::Sub => self.b.ins().ssub_overflow(x, y),
            _ => self.b.ins().smul_overflow(x, y),
        };
        if over {
            let next = self.b.create_block();
            self.b.ins().brif(overflows, other, &[], next, &[]);
            self.b.switch_to_block(next);
        }
        if op == Arith::Mul && minus {
            // A product of 0 with a negative side is `-0`.
            let signs = self.b.ins().bor(x, y);
            let none = self.b.ins().iconst(I32, 0);
            let of_zero = self.b.ins().select(low, none, signs);
            let sure = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, of_zero, 0);
            self.go_on_if(sure, other);
        }
        low
    }

    pub(crate) fn bitwise(&mut self, op: Bitwise, a: Operand, c: Operand, wanted: Kind, leave: Block) -> Side {
        let (a, c) = (self.numeric(a), self.numeric(c));
        let (x, y) = (self.to_int32(a, leave), self.to_int32(c, leave));
        self.bits_of(op, x, y, wanted, leave)
    }

    pub(crate) fn bits_of(&mut self, op: Bitwise, x: Value, y: Value, wanted: Kind, leave: Block) -> Side {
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
    pub(crate) fn order(&mut self, orders: u8, a: Operand, c: Operand, leave: Block, yes: Block, no: Block) {
        let equal = orders & (STRICT | LOOSE);
        let orders = orders & !(STRICT | LOOSE);
        let (a, c) = (self.numeric(a), self.numeric(c));
        if self.whole.is_some() {
            return self.order_of_values(orders, equal, a, c, leave, yes, no);
        }
        let (ints, reals) = conditions(orders);
        if !matches!((a, c), (Side::Float(_), _) | (_, Side::Float(_))) {
            let others = self.b.create_block();
            let (x, y) = (self.int(a, others), self.int(c, others));
            let holds = self.b.ins().icmp(ints, x, y);
            self.b.ins().brif(holds, yes, &[], no, &[]);
            self.b.switch_to_block(others);
        }
        if let (Side::Boxed(x), Side::Boxed(y)) = (a, c) {
            let others = self.b.create_block();
            self.order_of_short(orders, x, y, others, yes, no);
            self.b.switch_to_block(others);
        }
        let (x, y) = (self.float(a, leave), self.float(c, leave));
        let holds = self.b.ins().fcmp(reals, x, y);
        self.b.ins().brif(holds, yes, &[], no, &[]);
    }

    /// Goes to `yes` when `side` is true, else to `no`.
    pub(crate) fn truthy(&mut self, side: Side, leave: Block, yes: Block, no: Block) {
        if let (Side::Boxed(value), Some(_)) = (side, &self.whole) {
            return self.truthy_value(value, yes, no);
        }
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
    pub(crate) fn decide(&mut self, dst: u16, not: bool, test: impl FnOnce(&mut Self, Block, Block)) {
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

    pub(crate) fn step(&mut self, from: i32, at: i32, op: Op) {
        let leave = self.exit(leaves(at));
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
                self.read(dst, at, bits::UNINIT, leave);
            }
            Op::Element { dst, array, key } if self.whole.is_some() => self.element(dst, array, key, leave),
            Op::Element { dst, array, key } if let Some(kind) = self.kinds.typed(self.at) => self.typed_element(dst, array, key, kind, leave),
            Op::Element { dst, array, key } => {
                let value = self.get(array);
                let value = self.boxed(value);
                let (other, done) = (self.b.create_block(), self.b.create_block());
                let record = self.record_of(value, false, other);
                let index = self.index(key, leave);
                let len = self.field(record, layout::ARRAY_LEN);
                let has = self.b.ins().icmp(IntCC::UnsignedLessThan, index, len);
                self.go_on_if(has, leave);
                let start = self.field(record, layout::ARRAY_START);
                let place = self.value_at(start, index);
                self.read(dst, place, bits::HOLE, leave);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(other);
                self.loop_char(dst, value, key, leave);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
            }
            Op::UnitAt { point, dst, text, at } if self.whole.is_none() => self.loop_unit_at(point, dst, text, at, leave),
            Op::SetElement { array, key, src } if self.whole.is_some() => self.put_element(array, key, src, leave),
            Op::SetElement { array, key, src } if let Some(kind) = self.kinds.typed(self.at) => self.typed_set_element(array, key, src, kind, leave),
            Op::SetElement { array, key, src } => self.set_element(array, key, src, leave),
            Op::Within { array, key, end, .. } if let Some(kind) = self.kinds.typed(self.at) => {
                let end = self.target(from, end);
                self.typed_within(array, key, end, kind, leave);
            }
            Op::Within { array, key, end, other } => {
                let end = self.target(from, end);
                let other = other.map_or(leave, |other| self.target(from, other));
                let record = self.record(array, false, other);
                let index = self.index(key, leave);
                let len = self.field(record, layout::ARRAY_LEN);
                let past = self.b.create_block();
                let has = self.b.ins().icmp(IntCC::UnsignedLessThan, index, len);
                self.go_on_if(has, past);
                let on = self.b.current_block().expect("code is being written");
                self.b.switch_to_block(past);
                // A sparse array has more elsewhere, and a negative key is no index.
                let flags = self.b.ins().uload16(I64, MemFlagsData::trusted(), record, layout::ARRAY_FLAGS as i32);
                let sparse = self.b.ins().band_imm_u(flags, i64::from(layout::SPARSE));
                let whole = self.b.ins().icmp_imm_u(IntCC::Equal, sparse, 0);
                self.go_on_if(whole, leave);
                let place = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, index, i64::from(i32::MAX));
                self.b.ins().brif(place, end, &[], leave, &[]);
                self.b.switch_to_block(on);
            }
            Op::ArrayLength { dst, array } if self.whole.is_some() => self.length(dst, array, None, leave),
            Op::ArrayLength { dst, array } if self.kinds.typed(self.at).is_some() => self.typed_array_length(dst, array, leave),
            Op::ArrayLength { dst, array } => {
                let value = self.get(array);
                let value = self.boxed(value);
                let (other, done) = (self.b.create_block(), self.b.create_block());
                let record = self.record_of(value, false, other);
                let len = self.field(record, layout::ARRAY_LEN);
                // None: it may be sparse. More than an `i32` has: no fast way.
                let less = self.b.ins().iadd_imm_s(len, -1);
                let usual = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, less, i64::from(i32::MAX));
                self.go_on_if(usual, leave);
                let len = self.b.ins().ireduce(I32, len);
                self.set(dst, Side::Int(len));
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(other);
                self.loop_text_length(dst, value, leave);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
            }
            Op::Property { dst, object, site } if self.whole.is_some() => {
                let object = self.get(object);
                let object = self.boxed(object);
                let value = self.find(object, site, crate::stubs::Stub::Property, leave);
                self.set(dst, Side::Boxed(value));
            }
            Op::SetProperty { object, site, src } if self.whole.is_some() => self.put(object, site, src, crate::stubs::Stub::Write, leave),
            Op::Property { dst, object, site } => self.loop_property(dst, object, site, leave),
            Op::SetProperty { object, site, src } => {
                let place = self.property(object, site, true, leave);
                self.write(place, src);
                self.forget_globals();
            }
            Op::Free { dst, site } if self.whole.is_none() => self.global(dst, site, leave),
            Op::Math { like, dst, callee, a, b, c } => self.math(like, dst, callee, [a, b], c, leave),
            Op::Store { first, to, src } => {
                let at = self.variable(to, leave);
                let old = Side::Boxed(self.b.ins().load(I64, MemFlagsData::trusted(), at, 0));
                self.initialized(old, first, leave);
                let value = self.get(src);
                let value = self.boxed(value);
                self.b.ins().store(MemFlagsData::trusted(), value, at, 0);
            }
            Op::Arith { op, dst, a, b } if self.whole.is_some() => self.arith_of_values(from, dst, op, a, b, leave),
            Op::Bitwise { op, dst, a, b } if self.whole.is_some() => self.bitwise_of_values(from, dst, op, a, b, leave),
            Op::Arith { op, dst, a, b } => {
                let value = match self.kinds.is_wide(dst) {
                    true => self.sum(op, a, b),
                    false => self.arith(op, a, b, self.kinds.get(dst), leave),
                };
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
            Op::JumpIs { src, one, other, yes, no } => {
                let (yes, no) = (self.target(from, yes), self.target(from, no));
                match self.get(src) {
                    Side::Int(_) | Side::Float(_) => {
                        self.b.ins().jump(no, &[]);
                    }
                    side => {
                        let value = self.boxed(side);
                        let mut holds = self.is(value, one);
                        if other != one {
                            let is_other = self.is(value, other);
                            holds = self.b.ins().bor(holds, is_other);
                        }
                        self.b.ins().brif(holds, yes, &[], no, &[]);
                    }
                }
            }
            Op::JumpNumber { src, yes, no } => {
                let (yes, no) = (self.target(from, yes), self.target(from, no));
                match self.get(src) {
                    Side::Int(_) | Side::Float(_) | Side::Wide(_) => self.b.ins().jump(yes, &[]),
                    Side::Bool(_) => self.b.ins().jump(no, &[]),
                    Side::Boxed(value) => {
                        let (is_int, is_float) = (self.is_int(value), self.is_float(value));
                        let is_number = self.b.ins().bor(is_int, is_float);
                        self.b.ins().brif(is_number, yes, &[], no, &[])
                    }
                };
            }
            Op::JumpTest { .. }
            | Op::Switch { .. }
            | Op::UnitAt { .. }
            | Op::This { .. }
            | Op::Callee { .. }
            | Op::Call { .. }
            | Op::Return { .. }
            | Op::ReturnIs { .. }
            | Op::Make { .. }
            | Op::Given { .. }
            | Op::Length { .. }
            | Op::Free { .. }
            | Op::New { .. }
            | Op::Constructed { .. }
            | Op::SuperProperty { .. }
            | Op::PlainArray { .. }
            | Op::Ask { .. }
            | Op::DefineProperty { .. }
            | Op::SwitchText { .. }
            | Op::TryEnter { .. }
            | Op::TryExit { .. }
            | Op::Mode { .. }
            | Op::Cross { .. }
            | Op::StepInto { .. }
            | Op::Yield { .. }
            | Op::Runtime { .. }
            | Op::Throw
            | Op::Leave => self.step_of_function(from, op),
        }
    }

    pub(crate) fn finish(mut self, isa: &dyn TargetIsa) {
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
pub(crate) fn conditions(orders: u8) -> (IntCC, FloatCC) {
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
