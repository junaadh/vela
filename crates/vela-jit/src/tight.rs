//! The second compiler: code for calls of a function that is hot, which keeps the values in
//! registers and takes for granted what was seen ([vela_vm::tier::Guesses]). Made at run time only.
//!
//! It has one way in, a call (or the start, with the frame as the interpreter made it). A value is
//! stored in the frame where something reads it: before a call or a step of wide code's, and where
//! the code leaves. A guess that does not hold leaves to the interpreter at an instruction, with the
//! frame in order, and wide code goes on from its next entry.
//!
//! What each slot is held as at the start of each block is found by writing the code until nothing
//! more comes in than it was written for.

use crate::functions::Whole;
use crate::kinds::Kinds;
use crate::lower::{Lower, Side, conditions, offset};
use crate::stubs::{Called, Record, Stub, code, entered};
use crate::typed::NO_OBJECT;
use crate::webs::Webs;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::types::{F64, I8, I32, I64};
use cranelift_codegen::ir::{Block, BlockArg, Function, InstBuilder, MemFlagsData, TrapCode, Value};
use cranelift_codegen::isa::TargetIsa;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable as Var};
use std::collections::{BTreeMap, HashMap};
use std::mem::offset_of;
use vela_vm::ElementKind;
use vela_vm::tier::orders::{EQUAL, GREATER, LESS, LOOSE, STRICT};
use vela_vm::tier::{Of, Arith, Bitwise, Callee, Context, Straight, Found, Guess, Guesses, Hint, Inline, Kind, Like, Op, Operand, Region, Step, Variable, Way, bits, moved, layout, layout_of_calls as calls, leaves, left, ways};

/// The passes after which a function is given up: each widens what some slot is held as.
const PASSES: usize = 24;

/// What a slot's register is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Form {
    Int,
    Float,
    Bool,
    Boxed,
}

/// What else is known of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fact {
    None,
    Number,
    /// An object with this structure, until something may change an object.
    Shape(u32),
    /// This value.
    Is(u64),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Slot {
    form: Form,
    fact: Fact,
    /// Of an int: the least and the most it can be here.
    range: Range,
    /// The frame does not have what the register has.
    dirty: bool,
}

/// What a slot that nothing reads is held as.
const DEAD: Slot = Slot { form: Form::Int, fact: Fact::None, range: NONE, dirty: false };

const UNKNOWN: Slot = Slot { form: Form::Boxed, fact: Fact::None, range: FULL, dirty: false };

/// The least and the most a whole number in a register can be.
type Range = (i32, i32);
const FULL: Range = (i32::MIN, i32::MAX);
/// Of none: what joins with any other to that other.
const NONE: Range = (i32::MAX, i32::MIN);

/// What `x op y` can be for `x` and `y` of these ranges, exactly.
fn results(op: Arith, x: Range, y: Range) -> (i64, i64) {
    let [a, b, c, d] = [x.0, x.1, y.0, y.1].map(i64::from);
    match op {
        Arith::Add | Arith::Step => (a + c, b + d),
        Arith::Sub => (a - d, b - c),
        _ => {
            let all = [a * c, a * d, b * c, b * d];
            (all.into_iter().fold(i64::MAX, i64::min), all.into_iter().fold(i64::MIN, i64::max))
        }
    }
}

/// Of an int32 that passed its check.
fn checked(exact: (i64, i64)) -> Range {
    let clamp = |n: i64| n.clamp(i32::MIN.into(), i32::MAX.into()) as i32;
    (clamp(exact.0), clamp(exact.1))
}

fn of_bits(op: Bitwise, x: Range, y: Range) -> Range {
    let by = (y.0 == y.1).then_some(y.0 & 31);
    match (op, by) {
        // The bits of one that has no sign bit are all that may be left.
        (Bitwise::And, _) if x.0 >= 0 || y.0 >= 0 => (0, if x.0 >= 0 && y.0 >= 0 { x.1.min(y.1) } else if x.0 >= 0 { x.1 } else { y.1 }),
        (Bitwise::Shr, Some(by)) => (x.0 >> by, x.1 >> by),
        (Bitwise::UShr, Some(by)) if x.0 >= 0 => (x.0 >> by, x.1 >> by),
        (Bitwise::UShr, Some(by)) if by > 0 => (0, (u32::MAX >> by) as i32),
        _ => FULL,
    }
}

fn of_kind(kind: ElementKind) -> Range {
    match kind {
        ElementKind::Int8 => (i8::MIN.into(), i8::MAX.into()),
        ElementKind::Uint8 | ElementKind::Uint8Clamped => (0, u8::MAX.into()),
        ElementKind::Int16 => (i16::MIN.into(), i16::MAX.into()),
        ElementKind::Uint16 => (0, u16::MAX.into()),
        _ => FULL,
    }
}

/// What `x` and `y` can be where `x` is in one of `orders` to `y`.
fn narrowed(orders: u8, x: Range, y: Range) -> (Range, Range) {
    let (mut x, mut y) = (x, y);
    match orders {
        LESS => (x.1, y.0) = (x.1.min(y.1.saturating_sub(1)), y.0.max(x.0.saturating_add(1))),
        GREATER => (x.0, y.1) = (x.0.max(y.0.saturating_add(1)), y.1.min(x.1.saturating_sub(1))),
        _ if orders == LESS | EQUAL => (x.1, y.0) = (x.1.min(y.1), y.0.max(x.0)),
        _ if orders == GREATER | EQUAL => (x.0, y.1) = (x.0.max(y.0), y.1.min(x.1)),
        EQUAL => {
            let both = (x.0.max(y.0), x.1.min(y.1));
            (x, y) = (both, both);
        }
        _ => {}
    }
    (x, y)
}

/// A range that grew at the start of a block goes as far as it is likely to, so that a loop's
/// counter is not followed one round after the other.
fn widen(now: &mut Range, was: Range) {
    if was == NONE {
        return;
    }
    if now.0 < was.0 {
        now.0 = if now.0 >= 0 { 0 } else { i32::MIN };
    }
    if now.1 > was.1 {
        now.1 = if now.1 < i32::MAX { i32::MAX - 1 } else { i32::MAX };
    }
}

impl Slot {
    fn number(self) -> bool {
        matches!(self.form, Form::Int | Form::Float) || self.fact == Fact::Number
    }

    fn join(self, other: Self) -> Self {
        let form = match (self.form, other.form) {
            (a, b) if a == b => a,
            // A number is the same value in both its forms, as a sum that starts at 0 has them.
            (Form::Int, Form::Float) | (Form::Float, Form::Int) => Form::Float,
            _ => Form::Boxed,
        };
        let fact = match (self.fact, other.fact) {
            _ if form != Form::Boxed => Fact::None,
            _ if self.number() && other.number() => Fact::Number,
            (a, b) if a == b => a,
            _ => Fact::None,
        };
        let range = match form {
            Form::Int => (self.range.0.min(other.range.0), self.range.1.max(other.range.1)),
            _ => FULL,
        };
        Self { form, fact, range, dirty: self.dirty || other.dirty }
    }
}

type State = Vec<Slot>;

/// Widens `into` by `from`.
fn join(into: &mut Option<State>, from: &State) {
    match into {
        Some(into) => into.iter_mut().zip(from).for_each(|(a, &b)| *a = a.join(b)),
        None => *into = Some(from.clone()),
    }
}

/// Whether a step calls nothing that runs JavaScript or writes an object, after which a typed
/// array is where it was and as long.
fn keeps_views(op: Op, guess: &Guess) -> bool {
    match op {
        Op::Const { .. }
        | Op::Move { .. }
        | Op::Read { .. }
        | Op::Write { .. }
        | Op::Load { .. }
        | Op::Store { .. }
        | Op::This { .. }
        | Op::Callee { .. }
        | Op::Arith { .. }
        | Op::Bitwise { .. }
        | Op::Negate { .. }
        | Op::Number { .. }
        | Op::Order { .. }
        | Op::JumpOrder { .. }
        | Op::Truthy { .. }
        | Op::Jump { .. }
        | Op::JumpTruthy { .. }
        | Op::JumpIs { .. }
        | Op::JumpNumber { .. }
        | Op::JumpTest { .. }
        | Op::Return { .. }
        | Op::ReturnIs { .. } => true,
        // An own or inherited data property, and a function of `Math`, run nothing.
        Op::Property { .. } | Op::SetProperty { .. } => guess.found.is_some(),
        Op::Call { .. } => guess.like.is_some(),
        _ => false,
    }
}

/// The registers of [Lower] while it writes this code.
pub(crate) struct Regs {
    /// Of each slot, one for each [Form].
    vars: Vec<[Var; 4]>,
    slots: State,
    /// Of each slot of a function put in its caller that has a captured variable's cell: which.
    cells: Vec<Option<u32>>,
    /// Whether slots are in the registers: off where wide code's own steps are written.
    pub(crate) on: bool,
    /// The module's variables that a loop of a running function keeps in registers, as slots
    /// after the frame's, by their place in [Region::globals]: their home is their cell.
    globals: Vec<u32>,
    frame: u16,
    /// Where the code leaves: the block that stores what is dirty, where it goes then with what,
    /// and that.
    leaves: Vec<(Block, Block, Option<(u64, Value)>, Vec<(u16, Side)>)>,
    /// Inside a function put in its caller that has changed nothing yet: where all that cannot go
    /// on goes, which is to the call, undone.
    pub(crate) undo: Option<Block>,
    /// The functions put in others whose code is being written, outermost first, and the calls
    /// made on the way, which are not spent yet.
    levels: Vec<Level>,
    spent: Option<Var>,
    /// How many of these have their records on the stack here: a call from inside them puts all
    /// there, and they stay until their functions are done, for the next one.
    written: usize,
    /// How many there were so far.
    placed: u32,
    /// Whether a call from inside the outermost was written already, which takes steps.
    called: bool,
    /// Inside one: which slots are read later, where the code leaves.
    kept: Vec<bool>,
    /// The ways out from inside them.
    insides: Vec<Inside>,
}

/// A call that is done where it stands, as its record has it.
#[derive(Clone, Copy)]
struct Level {
    /// Which one of this code's it is.
    number: u32,
    /// Where the function's instructions begin, and its closure's identity.
    entry: u32,
    identity: u64,
    /// Its first slot and how many it has.
    base: u16,
    slots: u32,
    this: Value,
    /// Where the caller goes on, in its instructions, and the slot that gets the value.
    ret: i32,
    dst: u16,
}

/// What a function put in its caller takes at most, with all that is put in it.
struct Most {
    /// Records, with one for a call that stays.
    depth: u32,
    /// Slots from its first on, with the frame of what it calls.
    slots: u32,
    /// Steps that are spent before any call that stays; and for those of the runtime's done here.
    steps: u32,
    stays: bool,
}

impl Most {
    fn of(inline: &Inline) -> Self {
        let stays = |(step, guess): (&Step, &Guess)| matches!(step.op, Op::Call { .. }) && guess.inline.is_none() && guess.like.is_none();
        let others = inline.steps.iter().zip(&inline.guesses.steps).filter(|(step, guess)| matches!(step.op, Op::Call { .. }) && guess.inline.is_none());
        let mut most = Self { depth: 0, slots: 0, steps: 1 + others.count() as u32, stays: inline.steps.iter().zip(&inline.guesses.steps).any(stays) };
        // What looks for the code itself looks for room too.
        most.depth = most.stays.into();
        most.slots = inline.guesses.directs.iter().map(|direct| direct.frame).max().unwrap_or(0);
        for inner in &inline.guesses.inlines {
            let inner = Self::of(inner);
            most.depth = most.depth.max(inner.depth);
            most.slots = most.slots.max(inner.slots);
            most.steps += inner.steps;
            most.stays |= inner.stays;
        }
        Self { depth: most.depth + 1, slots: most.slots + inline.slots, ..most }
    }
}

/// Leaves in the innermost of `levels`, given how and where, and the calls that are not spent yet.
/// One for all that leave with the same records on the stack.
struct Inside {
    block: Block,
    levels: Vec<Level>,
    written: usize,
}

impl Lower<'_> {
    fn regs(&mut self) -> &mut Regs {
        self.tight.as_mut().expect("the code of the second compiler")
    }

    fn slot(&mut self, slot: u16) -> Slot {
        self.regs().slots[usize::from(slot)]
    }

    /// What the register of `slot` has.
    pub(crate) fn register(&mut self, slot: u16) -> Side {
        let regs = self.tight.as_ref().expect("the code of the second compiler");
        let form = regs.slots[usize::from(slot)].form;
        let value = self.b.use_var(regs.vars[usize::from(slot)][form as usize]);
        match form {
            Form::Int => Side::Int(value),
            Form::Float => Side::Float(value),
            Form::Bool => Side::Bool(value),
            Form::Boxed => Side::Boxed(value),
        }
    }

    /// Puts `side` in the register of `slot`, which the frame then does not have.
    pub(crate) fn define(&mut self, slot: u16, side: Side) {
        let (form, value) = match side {
            Side::Int(value) => (Form::Int, value),
            Side::Float(value) => (Form::Float, value),
            Side::Wide(whole) => (Form::Float, self.b.ins().fcvt_from_sint(F64, whole)),
            Side::Bool(value) => (Form::Bool, value),
            Side::Boxed(value) => (Form::Boxed, value),
        };
        let var = self.regs().vars[usize::from(slot)][form as usize];
        self.b.def_var(var, value);
        self.regs().slots[usize::from(slot)] = Slot { form, fact: Fact::None, range: FULL, dirty: true };
    }

    /// Says what the int that `slot` now has can be.
    fn ranged(&mut self, slot: u16, range: Range) {
        let slot = &mut self.regs().slots[usize::from(slot)];
        if slot.form == Form::Int {
            slot.range = range;
        }
    }

    /// What the int of an operand can be.
    fn range_of(&mut self, operand: Operand) -> Range {
        match operand {
            Operand::Int(int) => (int, int),
            Operand::Slot(slot) => {
                let slot = self.slot(slot);
                if slot.form == Form::Int { slot.range } else { FULL }
            }
        }
    }

    /// Where the value of `slot` is outside the registers.
    fn home(&mut self, slot: u16) -> (Value, i32) {
        let regs = self.regs();
        match regs.globals.get(usize::from(slot.wrapping_sub(regs.frame))) {
            Some(&global) if slot >= regs.frame => {
                // There is a cell, as its place in the code says.
                let never = self.b.create_block();
                let place = self.variable(Variable::Global(global), never);
                let on = self.b.current_block().expect("code is being written");
                self.b.switch_to_block(never);
                self.b.ins().trap(TrapCode::user(2).expect("not 0"));
                self.b.switch_to_block(on);
                (place, 0)
            }
            _ => (self.frame, offset(slot)),
        }
    }

    /// The register of the module's variable that is kept in one.
    fn registered(&mut self, variable: Variable) -> Option<u16> {
        let Variable::Global(global) = variable else { return None };
        let regs = self.tight.as_ref()?;
        regs.globals.iter().position(|&kept| kept == global).map(|at| regs.frame + at as u16)
    }

    /// Reads `slot` from its home, which then has what the register has.
    fn reload(&mut self, slot: u16) {
        let (base, at) = self.home(slot);
        let value = self.b.ins().load(I64, MemFlagsData::trusted(), base, at);
        self.define(slot, Side::Boxed(value));
        self.regs().slots[usize::from(slot)].dirty = false;
    }

    /// The cell that `slot` of a function put in its caller has for as long as the code is right.
    pub(crate) fn cell_in(&self, slot: u16) -> Option<u32> {
        self.tight.as_ref().filter(|regs| regs.on)?.cells[usize::from(slot)]
    }

    /// Whether all that cannot go on leaves inside a function put in its caller.
    pub(crate) fn is_inside(&self) -> bool {
        self.tight.as_ref().is_some_and(|regs| regs.on && regs.undo.is_none() && !regs.levels.is_empty())
    }

    /// Where the code leaves inside the functions whose code is being written, to go on at
    /// instruction `place` of the innermost: their slots are where calls have them already, as
    /// theirs in the frame, and only the records are missing.
    pub(crate) fn inside(&mut self, place: i32, why: u64) -> Block {
        let spent = self.regs().spent.expect("inside a call");
        let spent = self.b.use_var(spent);
        let (levels, written) = (self.regs().levels.clone(), self.regs().written);
        let innermost = *levels.last().expect("inside a call");
        let same = |inside: &&Inside| inside.written == written && inside.levels.iter().map(|level| level.number).eq(levels.iter().map(|level| level.number));
        let block = match self.regs().insides.iter().find(same) {
            Some(inside) => inside.block,
            None => {
                let block = self.b.create_block();
                self.b.set_cold_block(block);
                self.b.append_block_param(block, I64);
                self.b.append_block_param(block, I64);
                self.regs().insides.push(Inside { block, levels, written });
                block
            }
        };
        let gives = why << 32 | u64::from(innermost.entry.wrapping_add_signed(place));
        self.leaves_with(block, Some((gives, spent)))
    }

    fn write_inside(&mut self, inside: Inside) {
        let Inside { block, levels, written } = inside;
        self.b.switch_to_block(block);
        let &[gives, spent] = self.b.block_params(block) else { unreachable!("it has two") };
        let given = self.given;
        self.write_records(&levels, written);
        self.spend(spent);
        // Whose guess it was, if one did not hold.
        let (start, none) = (self.instruction(1), self.bits(0));
        let why = self.b.ins().ushr_imm_u(gives, 32);
        let guessed = self.b.ins().icmp_imm_u(IntCC::Equal, why, left::GUESSED as i64);
        let start = self.b.ins().select(guessed, start, none);
        self.store(start, given, offset_of!(Context, guesser));
        self.leave_level(*levels.last().expect("inside a call"), gives);
    }

    /// Leaves in the frame of `level`, whose record is the last.
    fn leave_level(&mut self, level: Level, gives: Value) {
        let this = self.field_of_context(offset_of!(Context, this));
        self.store(level.this, this, 0);
        let frame = self.frame_of(level);
        let slots = self.bits(u64::from(level.slots));
        self.leave_frame(frame, slots, gives);
    }

    fn frame_of(&mut self, level: Level) -> Value {
        self.b.ins().iadd_imm_s(self.frame, i64::from(level.base) * 8)
    }

    /// Goes on when what is called on a `this` is no construction (see [Callee::On]).
    fn constructs_not(&mut self, other: Block) {
        let constructing = self.field_of_context(offset_of!(Context, constructing));
        let plain = self.b.ins().icmp_imm_u(IntCC::Equal, constructing, 0);
        self.go_on_if(plain, other);
    }

    /// Takes the steps of calls that were done in their places.
    fn spend(&mut self, spent: Value) {
        let given = self.given;
        let steps = self.load(given, offset_of!(Context, steps));
        let steps = self.b.ins().isub(steps, spent);
        self.store(steps, given, offset_of!(Context, steps));
    }

    /// Takes the records of `count` calls off the stack.
    fn drop_records(&mut self, count: usize) {
        if count != 0 {
            let given = self.given;
            let depth = self.load(given, offset_of!(Context, depth));
            let depth = self.b.ins().iadd_imm_s(depth, -(count as i64));
            self.store(depth, given, offset_of!(Context, depth));
        }
    }

    /// Puts the records of `levels` on the stack, which has the first `written`. The depth was
    /// looked at when each was come to.
    fn write_records(&mut self, levels: &[Level], written: usize) {
        if written == levels.len() {
            return;
        }
        let given = self.given;
        let frames = self.field_of_context(offset_of!(Context, frames));
        let regs = self.field_of_context(offset_of!(Context, regs));
        let bottom = self.b.ins().isub(self.frame, regs);
        let bottom = self.b.ins().ushr_imm_u(bottom, 3);
        let depth = self.load(given, offset_of!(Context, depth));
        // Of the caller of each.
        let mut caller: Option<Level> = None;
        for (number, &level) in levels.iter().enumerate() {
            let Some(above) = number.checked_sub(written) else {
                caller = Some(level);
                continue;
            };
            let at = self.b.ins().iadd_imm_s(depth, above as i64);
            let record = self.item(frames, at, calls::FRAME);
            let identity = self.bits(level.identity);
            self.store(identity, record, calls::FRAME_CLOSURE);
            let undefined = self.bits(bits::UNDEFINED);
            self.store(undefined, record, calls::FRAME_REALM);
            let back = match caller {
                None => self.instruction(level.ret),
                Some(caller) => self.bits(u64::from(caller.entry.wrapping_add_signed(level.ret))),
            };
            self.store_low(back, record, calls::FRAME_RETURN);
            let below = caller.map_or(0, |caller| caller.base);
            let base = self.b.ins().iadd_imm_s(bottom, i64::from(below));
            self.store_low(base, record, calls::FRAME_BASE);
            let top = self.b.ins().iadd_imm_s(bottom, i64::from(level.base));
            self.store_low(top, record, calls::FRAME_TOP);
            let dst = self.bits(u64::from(level.dst - below));
            self.store_low(dst, record, calls::FRAME_DST);
            caller = Some(level);
        }
        let depth = self.b.ins().iadd_imm_s(depth, (levels.len() - written) as i64);
        self.store(depth, given, offset_of!(Context, depth));
    }

    /// A block that stores what the frame does not have and goes to `to`.
    pub(crate) fn leaves_storing(&mut self, to: Block) -> Block {
        self.leaves_with(to, None)
    }

    fn leaves_with(&mut self, to: Block, with: Option<(u64, Value)>) -> Block {
        let regs = self.regs();
        let reads = |at: usize| with.is_none() || regs.kept.get(at).is_none_or(|&read| read);
        let dirty: Vec<u16> = regs.slots.iter().enumerate().filter(|&(at, slot)| slot.dirty && reads(at)).map(|(at, _)| at as u16).collect();
        let dirty = dirty.into_iter().map(|slot| (slot, self.register(slot))).collect();
        let block = self.b.create_block();
        if with.is_some() {
            self.b.set_cold_block(block);
        }
        self.regs().leaves.push((block, to, with, dirty));
        block
    }

    /// Where the code leaves when a guess does not hold, to go on at instruction `place`.
    fn missed(&mut self, place: i32) -> Block {
        self.leaves_as(place, left::GUESSED)
    }

    fn operand(&mut self, operand: Operand) -> (Side, Slot) {
        match operand {
            Operand::Slot(slot) => (self.register(slot), self.slot(slot)),
            Operand::Int(int) => (Side::Int(self.b.ins().iconst(I32, i64::from(int))), Slot { form: Form::Int, ..UNKNOWN }),
        }
    }

    /// The `i32` of an operand that is one, as far as is known; leaves when it is not. Its slot
    /// is held as one from here on.
    fn guess_int(&mut self, operand: Operand, miss: Block) -> Value {
        let (side, _) = self.operand(operand);
        let int = self.int(side, miss);
        if let (Operand::Slot(slot), Side::Boxed(_)) = (operand, side) {
            let dirty = self.slot(slot).dirty;
            self.define(slot, Side::Int(int));
            self.regs().slots[usize::from(slot)].dirty = dirty;
        }
        int
    }

    /// Has `slot`, which holds a value, be what `hint` says from here on; leaves when it is not.
    fn expect(&mut self, slot: u16, hint: Hint, miss: Block) {
        let side = self.register(slot);
        let was = self.slot(slot);
        let Side::Boxed(value) = side else { return };
        match hint {
            Hint::Int => {
                let int = self.int(side, miss);
                self.define(slot, Side::Int(int));
            }
            Hint::Bool => {
                let holds = self.open(value, Kind::Bool, miss);
                self.define(slot, holds);
            }
            // Held as a float: a number is the same value in both forms.
            Hint::Number => {
                let number = self.float(side, miss);
                self.define(slot, Side::Float(number));
            }
        }
        self.regs().slots[usize::from(slot)].dirty = was.dirty;
    }

    fn same_world(&mut self, world: u64, miss: Block) {
        let now = self.load(self.given, offset_of!(Context, world));
        let same = self.b.ins().icmp_imm_u(IntCC::Equal, now, world as i64);
        self.go_on_if(same, miss);
    }

    /// Reads `slot` from the frame to hold it as `wanted` says; leaves when it is not that.
    fn take_as(&mut self, slot: u16, wanted: Slot, miss: Block) {
        self.reload(slot);
        match wanted.form {
            Form::Int => {
                self.expect(slot, Hint::Int, miss);
                let Side::Int(int) = self.register(slot) else { unreachable!("it was made one") };
                if wanted.range != FULL {
                    let (least, most) = wanted.range;
                    let low = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, int, i64::from(least));
                    self.go_on_if(low, miss);
                    let high = self.b.ins().icmp_imm_s(IntCC::SignedLessThanOrEqual, int, i64::from(most));
                    self.go_on_if(high, miss);
                    self.ranged(slot, wanted.range);
                }
            }
            Form::Float => self.expect(slot, Hint::Number, miss),
            Form::Bool => self.expect(slot, Hint::Bool, miss),
            Form::Boxed => match wanted.fact {
                Fact::None => {}
                Fact::Number => {
                    let side = self.register(slot);
                    let value = self.boxed(side);
                    let (int, float) = (self.is_int(value), self.is_float(value));
                    let number = self.b.ins().bor(int, float);
                    self.go_on_if(number, miss);
                }
                Fact::Shape(shape) => drop(self.known_object(slot, shape, miss)),
                Fact::Is(bits) => {
                    let side = self.register(slot);
                    let value = self.boxed(side);
                    let same = self.is(value, bits);
                    self.go_on_if(same, miss);
                }
            },
        }
        self.regs().slots[usize::from(slot)].fact = wanted.fact;
    }

    /// One more slot, for a function put in its caller; the frame does not have it.
    fn add_slot(&mut self) {
        let vars = [I32, F64, I8, I64].map(|ty| self.b.declare_var(ty));
        self.regs().vars.push(vars);
        self.regs().slots.push(UNKNOWN);
        self.regs().cells.push(None);
    }

    /// Takes the slots from `base` away.
    fn drop_slots(&mut self, base: u16) {
        self.regs().vars.truncate(usize::from(base));
        self.regs().slots.truncate(usize::from(base));
        self.regs().cells.truncate(usize::from(base));
    }

    /// Has each register be what `to` says, which is the same, a float of an int, or boxed.
    fn convert(&mut self, to: &[Slot]) {
        for (slot, to) in to.iter().enumerate() {
            let slot = slot as u16;
            let has = self.slot(slot);
            // Only a dead one is held as an int where something else comes in.
            if has.form == to.form || to.form == Form::Int {
                continue;
            }
            let side = match (self.register(slot), to.form) {
                (Side::Int(int), Form::Float) => Side::Float(self.b.ins().fcvt_from_sint(F64, int)),
                (side, _) => {
                    debug_assert!(to.form == Form::Boxed);
                    Side::Boxed(self.boxed(side))
                }
            };
            self.define(slot, side);
            self.regs().slots[usize::from(slot)].dirty = has.dirty;
        }
    }

    /// Nothing is known of any typed array any more.
    fn forget_views(&mut self) {
        for cached in self.cached.values().copied().collect::<Vec<_>>() {
            self.forget(cached, NO_OBJECT);
        }
    }

    /// Nothing is known of any object's structure any more.
    fn forget_shapes(&mut self) {
        for slot in &mut self.regs().slots {
            if matches!(slot.fact, Fact::Shape(_)) {
                slot.fact = Fact::None;
            }
        }
    }

    /// The record of the object in `slot`, which has structure `shape`; leaves when it does not.
    fn known_object(&mut self, slot: u16, shape: u32, miss: Block) -> Value {
        let side = self.register(slot);
        let value = self.boxed(side);
        if self.slot(slot).fact == Fact::Shape(shape) {
            return self.record_at(value, offset_of!(Context, objects), layout::OBJECT);
        }
        let record = self.record_of(value, true, miss);
        let has = self.field(record, layout::OBJECT_SHAPE);
        let same = self.b.ins().icmp_imm_u(IntCC::Equal, has, i64::from(shape));
        self.go_on_if(same, miss);
        if self.slot(slot).form == Form::Boxed {
            self.regs().slots[usize::from(slot)].fact = Fact::Shape(shape);
        }
        record
    }

    /// Where property slot `at` of the object with record `record` is.
    fn property_at(&mut self, record: Value, at: u32) -> Value {
        let start = self.field(record, layout::OBJECT_START);
        let at = self.b.ins().iconst(I64, i64::from(at));
        self.value_at(start, at)
    }

    /// The property that `found` is, of the object in `object`.
    fn read_known(&mut self, object: u16, found: Found, miss: Block) -> Value {
        let record = self.known_object(object, found.shape, miss);
        if found.holder == layout::OWN {
            let place = self.property_at(record, found.slot);
            return self.load(place, 0);
        }
        let chains = self.field_of_context(offset_of!(Context, chains));
        let chain = self.b.ins().iadd_imm_s(chains, (found.chain as usize * calls::CHAIN) as i64);
        let now = self.field(chain, calls::CHAIN_COUNT);
        let same = self.b.ins().icmp_imm_u(IntCC::Equal, now, i64::from(found.count));
        self.go_on_if(same, miss);
        if found.holder == layout::ABSENT {
            return self.bits(bits::UNDEFINED);
        }
        let objects = self.field_of_context(offset_of!(Context, objects));
        let holder = self.b.ins().iadd_imm_s(objects, (found.holder as usize * layout::OBJECT) as i64);
        let place = self.property_at(holder, found.slot);
        self.load(place, 0)
    }
}

/// The places a step may go to beside the next step.
fn goes_to(from: i32, op: Op) -> Vec<i32> {
    match op {
        Op::Call { callee, .. } => match callee {
            Callee::Getter { .. } => vec![from + 1],
            _ => vec![from + callee.takes()],
        },
        Op::New { .. } => vec![from + 2, from + 3],
        _ => op.targets().collect(),
    }
}

/// The slots a step reads, when the step names all of them; `None` for others, which may read
/// any.
fn reads(op: Op, lists: &[u16]) -> Option<Vec<u16>> {
    let mut all: Vec<u16> = op.sources().collect();
    match op {
        Op::Call { callee, args, count, .. } => {
            all.extend(&lists[args as usize..args as usize + usize::from(count)]);
            match callee {
                Callee::Getter { object, .. } | Callee::Method { object, .. } => all.push(object),
                Callee::On { callee, this, .. } | Callee::Super { class: callee, this } => all.extend([callee, this]),
                Callee::Slot(at) => all.push(at),
                Callee::Known(_) => {}
            }
        }
        Op::Const { .. }
        | Op::Given { .. }
        | Op::Free { .. }
        | Op::Property { .. }
        | Op::Move { .. }
        | Op::Read { .. }
        | Op::Write { .. }
        | Op::Load { .. }
        | Op::Store { .. }
        | Op::Arith { .. }
        | Op::Bitwise { .. }
        | Op::Negate { .. }
        | Op::Number { .. }
        | Op::Element { .. }
        | Op::SetElement { .. }
        | Op::ArrayLength { .. }
        | Op::Length { .. }
        | Op::SetProperty { .. }
        | Op::Order { .. }
        | Op::JumpOrder { .. }
        | Op::Truthy { .. }
        | Op::Jump { .. }
        | Op::JumpTruthy { .. }
        | Op::Return { .. }
        | Op::ReturnIs { .. } => {}
        _ => return None,
    }
    Some(all)
}

/// Whether all that reads what step `at` writes to `slot` takes it for an int32 (a bitwise
/// operator, which has no use for the sign of a zero), on every way on, in this code and where
/// the interpreter would go on from it.
fn only_bits(steps: &[Step], lists: &[u16], labels: &[(i32, u32)], at: usize, slot: u16) -> bool {
    let place = |to: i32| labels.iter().find(|&&(place, _)| place == to).map(|&(_, step)| step as usize);
    let mut seen = vec![false; steps.len()];
    let mut ahead = vec![at + 1];
    while let Some(at) = ahead.pop() {
        let Some(step) = steps.get(at) else { return false };
        if std::mem::replace(&mut seen[at], true) {
            continue;
        }
        let op = step.op;
        let from = step.from;
        if !matches!(op, Op::Bitwise { .. }) && reads(op, lists).is_none_or(|read| read.contains(&slot)) {
            return false;
        }
        if op.dst() == Some(slot) {
            continue;
        }
        for to in goes_to(from, op) {
            let Some(to) = place(to) else { return false };
            ahead.push(to);
        }
        if !op.ends() {
            ahead.push(at + 1);
        }
    }
    true
}

/// Of each step of a function put in its caller, which of its slots may be read from there on. Where
/// the interpreter goes on in one, that is at the start of an instruction.
fn live_inside(inline: &Inline) -> Vec<Vec<bool>> {
    let places: HashMap<i32, usize> = inline.labels.iter().map(|&(place, at)| (place, at as usize)).collect();
    let mut live: Vec<Vec<bool>> = vec![Vec::new(); inline.steps.len() + 1];
    // It jumps only forward.
    for (at, step) in inline.steps.iter().enumerate().rev() {
        let op = step.op;
        let mut here = vec![false; inline.slots as usize];
        let after = goes_to(step.from, op).into_iter().map(|to| places.get(&to).copied()).chain((!op.ends()).then_some(Some(at + 1)));
        for next in after {
            match next.and_then(|next| live.get(next)) {
                Some(next) => here.iter_mut().zip(next).for_each(|(a, &b)| *a |= b),
                None => here.fill(true),
            }
        }
        if let Some(dst) = op.dst() {
            here[usize::from(dst)] = false;
        }
        for slot in reads(op, &inline.lists).unwrap_or_else(|| op.sources().collect()) {
            here[usize::from(slot)] = true;
        }
        live[at] = here;
    }
    live
}

/// Of each label, which slots may be read from there on before they are written: by this code, or
/// by the interpreter where this leaves. The others need no form there, so a temporary of a
/// loop's body is not boxed for having had nothing when the loop began.
fn live(region: &Region, slots: usize, params: usize) -> BTreeMap<i32, Vec<bool>> {
    let places: HashMap<i32, usize> = region.labels.iter().map(|&(place, at)| (place, at as usize)).collect();
    let mut live: Vec<Vec<bool>> = vec![vec![false; slots]; region.steps.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for (at, step) in region.steps.iter().enumerate().rev() {
            let op = step.op;
            let mut here = vec![false; slots];
            let mut from = |next: Option<&Vec<bool>>| match next {
                Some(next) => here.iter_mut().zip(next).for_each(|(a, &b)| *a |= b),
                // Somewhere this code does not go.
                None => here.fill(true),
            };
            for to in goes_to(step.from, op) {
                from(places.get(&to).and_then(|&at| live.get(at)));
            }
            if !op.ends() {
                from(live.get(at + 1));
            }
            if let Some(written) = op.dst().and_then(|dst| here.get_mut(usize::from(dst))) {
                *written = false;
            }
            match reads(op, &region.lists) {
                Some(read) => read.iter().filter(|&&slot| usize::from(slot) < slots).for_each(|&slot| here[usize::from(slot)] = true),
                None => here.fill(true),
            }
            here[..params.min(slots)].fill(true);
            if here != live[at] {
                live[at] = here;
                changed = true;
            }
        }
    }
    region.labels.iter().filter_map(|&(place, at)| Some((place, live.get(at as usize)?.clone()))).collect()
}

/// The slots a call finds what it calls in, and on what.
fn called_by(callee: Callee) -> [Option<u16>; 2] {
    match callee {
        Callee::Slot(slot) => [Some(slot), None],
        Callee::On { callee, this, .. } => [Some(callee), Some(this)],
        Callee::Method { object, .. } => [Some(object), None],
        _ => [None; 2],
    }
}

/// The module's variables that the loop of `region` keeps in registers, by their place in
/// [Region::globals]: all it uses, when none of its steps calls what may see them but wide code's,
/// which has them in their cells first. A call, a return and a variable's first value are left as
/// they are.
fn kept(region: &Region, guesses: &Guesses) -> Vec<u32> {
    if guesses.over.is_none() {
        return Vec::new();
    }
    let mut all = Vec::new();
    for (step, guess) in region.steps.iter().zip(&guesses.steps).filter(|(step, _)| region.written(step.from)) {
        let plain = match step.op {
            Op::Const { .. }
            | Op::Move { .. }
            | Op::Read { .. }
            | Op::Write { .. }
            | Op::Arith { .. }
            | Op::Bitwise { .. }
            | Op::Negate { .. }
            | Op::Number { .. }
            | Op::Order { .. }
            | Op::Truthy { .. }
            | Op::Jump { .. }
            | Op::JumpOrder { .. }
            | Op::JumpTruthy { .. }
            | Op::JumpIs { .. }
            | Op::JumpNumber { .. }
            | Op::Leave => true,
            Op::Element { .. } | Op::SetElement { .. } | Op::ArrayLength { .. } | Op::Length { .. } => guess.typed.is_some() || guess.plain,
            Op::Property { .. } | Op::SetProperty { .. } => guess.found.is_some(),
            Op::Call { .. } => guess.typed.is_some() || guess.like.is_some(),
            Op::Load { from: variable, .. } => {
                if let Variable::Global(global) = variable {
                    all.push(global);
                }
                true
            }
            Op::Store { first, to, .. } => {
                if let Variable::Global(global) = to {
                    all.push(global);
                }
                !first
            }
            _ => false,
        };
        if !plain {
            return Vec::new();
        }
    }
    all.sort_unstable();
    all.dedup();
    all
}

/// A value that is known.
fn constant(lower: &mut Lower, bits: u64) -> Side {
    match Kind::of(bits) {
        Kind::Int => Side::Int(lower.b.ins().iconst(I32, i64::from(bits as u32 as i32))),
        Kind::Float => Side::Float(lower.b.ins().f64const(f64::from_bits(bits))),
        Kind::Bool => Side::Bool(lower.b.ins().iconst(I8, i64::from(bits == bits::TRUE))),
        Kind::Other => Side::Boxed(lower.bits(bits)),
    }
}

/// Whether there is code for it here at all.
fn can(op: Op) -> bool {
    !matches!(op, Op::TryEnter { .. } | Op::TryExit { .. } | Op::StepInto { .. } | Op::Yield { .. } | Op::Cross { .. } | Op::Switch { .. } | Op::SwitchText { .. } | Op::Mode { .. })
}

pub(crate) fn lower(region: &Region, guesses: &Guesses, isa: &dyn TargetIsa, func: &mut Function) -> Option<()> {
    if region.function.is_none() || !region.steps.iter().filter(|step| region.written(step.from)).all(|step| can(step.op)) {
        return None;
    }
    let mut assumed = BTreeMap::new();
    // No way leads to a loop that is compiled by itself but those that a running function comes
    // in by: what its first block begins with is what the frame had.
    if let (Some(hints), Some((head, _)), Some(function)) = (&guesses.over, region.only, region.function) {
        let live = live(region, function.slots as usize, function.params as usize);
        let state = (0..function.slots as usize + kept(region, guesses).len()).map(|slot| {
            if live.get(&head).is_some_and(|live| live.get(slot) == Some(&false)) {
                return DEAD;
            }
            // Of one kept in a register, the hints have that of its cell after the slots'.
            let hint = match slot.checked_sub(function.slots as usize) {
                Some(at) => hints.get(function.slots as usize + kept(region, guesses)[at] as usize),
                None => hints.get(slot),
            };
            let form = match hint.copied().flatten() {
                Some(Hint::Int) => Form::Int,
                Some(Hint::Number) => Form::Float,
                Some(Hint::Bool) => Form::Bool,
                None => Form::Boxed,
            };
            Slot { form, fact: Fact::None, range: FULL, dirty: false }
        });
        assumed.insert(head, state.collect::<State>());
    }
    for _ in 0..PASSES {
        func.clear();
        let mut context = FunctionBuilderContext::new();
        if pass(region, guesses, isa, func, &mut context, &mut assumed)? {
            return Some(());
        }
    }
    None
}

/// A way from one block to another, which is written when both are.
struct Edge {
    block: Block,
    slots: State,
    to: i32,
    /// A jump that spends a step.
    back: bool,
}

struct Pass<'a> {
    /// What is being written: the function, or one put in it; with what is guessed of each step.
    steps: &'a [Step],
    /// Where its jumps go, by place.
    labels: &'a [(i32, u32)],
    lists: &'a [u16],
    notes: &'a [Guess],
    inlines: &'a [Inline],
    directs: &'a [Straight],
    /// [Guesses::constructs].
    constructs: bool,
    body: Option<Body>,
    edges: Vec<Edge>,
    /// [live].
    live: BTreeMap<i32, Vec<bool>>,
    /// What comes into each block.
    found: BTreeMap<i32, Option<State>>,
    this: Var,
    callee: Var,
}

/// Of a function being written where it is called.
struct Body {
    /// Its first slot, and what it is called on.
    base: u16,
    this: Value,
    /// Where it returns, each with the value and how many records are on the stack there.
    returns: Vec<(Block, Value, usize)>,
    /// The ways to places further on, by the place, likewise.
    pending: BTreeMap<i32, Vec<(Block, State, usize)>>,
    /// How deep it is, and the calls made so far on the way here, which are not spent yet.
    level: u32,
    spent: Var,
    /// [live_inside]; and of the slots around it, which are read once it is done.
    live: Vec<Vec<bool>>,
    around: Vec<bool>,
}

/// Writes the code for `assumed` at the start of each block. False, with `assumed` wider, when
/// more than that comes in.
fn pass(region: &Region, guesses: &Guesses, isa: &dyn TargetIsa, func: &mut Function, context: &mut FunctionBuilderContext, assumed: &mut BTreeMap<i32, State>) -> Option<bool> {
    let function = region.function?;
    let (webs, kinds) = (Webs::none(region), Kinds::none());
    func.signature = code();
    let mut b = FunctionBuilder::new(func, context);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let &[given, frame, at, constants, way, callee, this] = b.block_params(entry) else { return None };
    let whole = Whole::new(region, function, constants, isa, &mut b);
    let blocks: HashMap<i32, Block> = region.labels.iter().filter(|&&(place, _)| region.written(place)).map(|&(place, _)| (place, b.create_block())).collect();
    let globals = kept(region, guesses);
    let all = function.slots as usize + globals.len();
    let vars: Vec<[Var; 4]> = (0..all).map(|_| [I32, F64, I8, I64].map(|ty| b.declare_var(ty))).collect();
    // Along every way each register has something.
    let (int, float, byte, word) = (b.ins().iconst(I32, 0), b.ins().f64const(0.0), b.ins().iconst(I8, 0), b.ins().iconst(I64, 0));
    for all in &vars {
        for (&var, value) in all.iter().zip([int, float, byte, word]) {
            b.def_var(var, value);
        }
    }
    let (this_var, callee_var) = (b.declare_var(I64), b.declare_var(I64));
    let mut lower = Lower::whole_function(b, &webs, &kinds, given, frame, whole, blocks);
    lower.tight = Some(Regs { vars, slots: vec![UNKNOWN; all], globals, frame: function.slots as u16, cells: vec![None; all], on: false, leaves: Vec::new(), undo: None, levels: Vec::new(), spent: None, written: 0, placed: 0, called: false, kept: Vec::new(), insides: Vec::new() });
    let mut pass = Pass { steps: &region.steps, labels: &region.labels, lists: &region.lists, notes: &guesses.steps, inlines: &guesses.inlines, directs: &guesses.directs, constructs: false, body: None, edges: Vec::new(), found: BTreeMap::new(), live: live(region, function.slots as usize, function.params as usize), this: this_var, callee: callee_var };

    // The two ways in.
    let (called, started, body) = (lower.b.create_block(), lower.b.create_block(), lower.b.create_block());
    let start = lower.own().start;
    lower.b.def_var(start, at);
    lower.b.ins().brif(way, started, &[], called, &[]);
    lower.b.switch_to_block(started);
    for (var, field) in [(this_var, offset_of!(Context, this)), (callee_var, offset_of!(Context, callee))] {
        let place = lower.field_of_context(field);
        let value = lower.load(place, 0);
        lower.b.def_var(var, value);
    }
    // Whether the closure is one that the values of variables built in are for. Only a call says which it is.
    let ours = lower.b.declare_var(I8);
    let of_cells = |lower: &mut Lower, cells: &[(u16, u64)]| {
        let mut same = lower.b.ins().iconst(I8, 1);
        for &(slot, cell) in cells {
            let has = lower.b.ins().load(I64, MemFlagsData::trusted(), frame, offset(slot));
            let one = lower.is(has, cell);
            same = lower.b.ins().band(same, one);
        }
        lower.b.def_var(ours, same);
    };
    if let Some(of) = &guesses.closure {
        of_cells(&mut lower, &of.cells);
    }
    lower.b.ins().jump(body, &[]);
    lower.b.switch_to_block(called);
    lower.open_frame();
    lower.b.def_var(this_var, this);
    lower.b.def_var(callee_var, callee);
    // Where the interpreter reads them, for a function that does.
    let reads = |op: fn(&Op) -> bool| region.steps.iter().any(|step| op(&step.op));
    if reads(|op| matches!(op, Op::This { .. })) {
        let place = lower.field_of_context(offset_of!(Context, this));
        lower.store(this, place, 0);
    }
    if reads(|op| matches!(op, Op::Callee { .. })) {
        let place = lower.field_of_context(offset_of!(Context, callee));
        lower.store(callee, place, 0);
    }
    match &guesses.closure {
        Some(Of { callee: Some(one), .. }) => {
            let same = lower.is(callee, *one);
            lower.b.def_var(ours, same);
        }
        Some(of) => of_cells(&mut lower, &of.cells),
        None => {}
    }
    lower.b.ins().jump(body, &[]);
    lower.b.switch_to_block(body);

    lower.regs().on = true;
    // What the steps on typed arrays saw last.
    lower.looks = Some(lower.b.import_signature(crate::stubs::asked(isa)));
    for (at, guess) in guesses.steps.iter().enumerate() {
        if guess.typed.is_some() {
            let cached = lower.new_cached(NO_OBJECT);
            lower.cached.insert(at, cached);
        }
    }
    // A function that runs comes in at a loop's head, with the frame as it is by then.
    let all = if guesses.over.is_some() { region.heads() } else { Vec::new() };
    let heads: Vec<(i32, Block)> = all.iter().map(|&(_, place)| (place, lower.b.create_block())).collect();
    let mut ways = cranelift_frontend::Switch::new();
    for (&(number, _), &(_, block)) in all.iter().zip(&heads) {
        ways.set_entry(u128::from(ways::ENTRIES) + number as u128, block);
    }
    let first = lower.b.create_block();
    ways.emit(&mut lower.b, way, first);
    lower.b.switch_to_block(first);
    // The structures it knows are those of one heap.
    let miss = lower.missed(0);
    match guesses.over {
        // Of one loop: a call does not come here.
        Some(_) => {
            lower.b.ins().jump(miss, &[]);
        }
        None => {
            lower.same_world(guesses.world, miss);
            if guesses.closure.is_some() {
                let ours = lower.b.use_var(ours);
                lower.go_on_if(ours, miss);
            }
            // Those that no step reads cost nothing.
            for slot in 0..function.slots as u16 {
                lower.reload(slot);
            }
            for (slot, &hint) in guesses.params.iter().enumerate().take(function.slots as usize) {
                if let Some(hint) = hint {
                    let miss = lower.missed(0);
                    lower.expect(slot as u16, hint, miss);
                }
            }
            let to = pass.edge(&mut lower, 0, false);
            lower.b.ins().jump(to, &[]);
        }
    }

    let mut used: BTreeMap<i32, State> = BTreeMap::new();
    let starts: HashMap<u32, i32> = region.labels.iter().filter(|&&(place, _)| region.written(place)).map(|&(place, at)| (at, place)).collect();
    // Whether the step before goes on to this one.
    let mut open = false;
    for (at, step) in region.steps.iter().enumerate() {
        if !region.written(step.from) {
            // On after the loop.
            if std::mem::take(&mut open) {
                let out = lower.leaves_as(step.from, left::PLANNED);
                lower.b.ins().jump(out, &[]);
            }
            continue;
        }
        if let Some(&place) = starts.get(&(at as u32)) {
            if open {
                let to = pass.edge(&mut lower, place, false);
                lower.b.ins().jump(to, &[]);
            }
            lower.b.switch_to_block(lower.blocks[&place]);
            let mut state = assumed.get(&place).cloned();
            if let Some(Some(found)) = pass.found.get(&place) {
                join(&mut state, found);
            }
            open = state.is_some();
            match state {
                Some(state) => {
                    used.insert(place, state.clone());
                    lower.regs().slots = state;
                }
                None => {
                    lower.b.ins().trap(TrapCode::user(1).expect("not 0"));
                }
            }
        } else if !open {
            continue;
        }
        if open {
            pass.step(&mut lower, at);
            open = !step.op.ends();
        }
    }

    let mut stable = true;
    for (place, found) in &pass.found {
        let Some(found) = found else { continue };
        let mut all = used.get(place).cloned();
        join(&mut all, found);
        if all.as_ref() != used.get(place) {
            stable = false;
        }
        if let Some(all) = all {
            let mut state = assumed.remove(place);
            join(&mut state, &all);
            let mut state = state.expect("it was joined");
            if let Some(was) = used.get(place) {
                state.iter_mut().zip(was).for_each(|(now, was)| widen(&mut now.range, was.range));
            }
            assumed.insert(*place, state);
        }
    }
    if !stable {
        return Some(false);
    }

    // The ways in at loops: only what the code there holds its slots as, looked at once. Nothing
    // that was found out on the way there is taken for granted.
    let state_len = lower.regs().slots.len();
    for (place, block) in heads {
        lower.b.switch_to_block(block);
        lower.regs().slots = vec![UNKNOWN; state_len];
        let back = lower.b.ins().iadd_imm_s(at, -i64::from(place));
        let start = lower.own().start;
        lower.b.def_var(start, back);
        let miss = lower.missed(place);
        let (Some(state), Some(live)) = (used.get(&place), pass.live.get(&place)) else {
            lower.b.ins().jump(miss, &[]);
            continue;
        };
        lower.same_world(guesses.world, miss);
        if guesses.closure.is_some() {
            let ours = lower.b.use_var(ours);
            lower.go_on_if(ours, miss);
        }
        for (slot, &wanted) in state.iter().enumerate().filter(|&(slot, _)| live.get(slot) != Some(&false)) {
            lower.take_as(slot as u16, wanted, miss);
            if slot >= function.slots as usize {
                // Before its declaration, which the interpreter throws for.
                let side = lower.register(slot as u16);
                if let Side::Boxed(value) = side {
                    let unset = lower.is(value, bits::UNINIT);
                    let next = lower.b.create_block();
                    lower.b.ins().brif(unset, miss, &[], next, &[]);
                    lower.b.switch_to_block(next);
                }
            }
        }
        lower.b.ins().jump(lower.blocks[&place], &[]);
    }

    // The ways between blocks, now that what each is held as is known.
    for edge in std::mem::take(&mut pass.edges) {
        lower.b.switch_to_block(edge.block);
        lower.regs().slots = edge.slots;
        let to = &used[&edge.to];
        if edge.back {
            let out = lower.leaves_as(edge.to, left::PLANNED);
            let (more, spend) = (lower.b.create_block(), lower.b.create_block());
            lower.b.set_cold_block(more);
            let steps = lower.load(given, offset_of!(Context, steps));
            lower.b.ins().brif(steps, spend, &[], more, &[]);
            // New ones, without leaving: there is no way back into a loop of this code.
            lower.b.switch_to_block(more);
            let (none, at) = (lower.bits(0), lower.instruction(edge.to));
            let got = lower.ask(Stub::Refuel, none, at, lower.frame);
            let again = lower.b.create_block();
            lower.b.ins().brif(got, again, &[], out, &[]);
            lower.b.switch_to_block(again);
            // One is spent already, which the way on takes.
            let left = lower.load(given, offset_of!(Context, steps));
            let left = lower.b.ins().iadd_imm_s(left, 1);
            lower.store(left, given, offset_of!(Context, steps));
            lower.b.ins().jump(spend, &[]);
            lower.b.switch_to_block(spend);
            let steps = lower.load(given, offset_of!(Context, steps));
            let steps = lower.b.ins().iadd_imm_s(steps, -1);
            lower.store(steps, given, offset_of!(Context, steps));
        }
        lower.convert(to);
        lower.b.ins().jump(lower.blocks[&edge.to], &[]);
    }
    for (block, to, with, dirty) in std::mem::take(&mut lower.regs().leaves) {
        lower.b.switch_to_block(block);
        for (slot, side) in dirty {
            let value = lower.stored(side);
            let (base, at) = lower.home(slot);
            lower.b.ins().store(MemFlagsData::trusted(), value, base, at);
        }
        let with = with.map(|(gives, spent)| [BlockArg::Value(lower.bits(gives)), BlockArg::Value(spent)]);
        lower.b.ins().jump(to, with.as_ref().map_or(&[][..], |with| &with[..]));
    }
    for inside in std::mem::take(&mut lower.regs().insides) {
        lower.write_inside(inside);
    }
    lower.regs().on = false;
    lower.ways_out();
    lower.b.seal_all_blocks();
    lower.b.finalize(isa.frontend_config());
    Some(true)
}

impl Pass<'_> {
    /// A block that goes on to `to` with what the registers have now.
    fn edge(&mut self, lower: &mut Lower, to: i32, back: bool) -> Block {
        let slots = lower.regs().slots.clone();
        let mut into = slots.clone();
        if let Some(live) = self.live.get(&to) {
            // One that nothing reads is the same from every way.
            into.iter_mut().zip(live).filter(|(_, live)| !**live).for_each(|(slot, _)| *slot = DEAD);
        }
        join(self.found.entry(to).or_default(), &into);
        let block = lower.b.create_block();
        self.edges.push(Edge { block, slots, to, back });
        block
    }

    /// Whether the function of a call is this one in every run of the code.
    fn is_surely(&self, lower: &mut Lower, callee: Callee, value: u64) -> bool {
        match callee {
            Callee::Known(at) => lower.own().region.values.get(at as usize) == Some(&value),
            Callee::Slot(slot) | Callee::On { callee: slot, .. } => lower.slot(slot).fact == Fact::Is(value),
            _ => false,
        }
    }

    /// The step that the instruction at `place` begins with.
    fn place(&self, place: i32) -> Option<usize> {
        self.labels.iter().find(|&&(label, _)| label == place).map(|&(_, at)| at as usize)
    }

    /// What is read of all slots where step `at` of a function put in its caller leaves: at its
    /// instruction's start, or at the next.
    fn reads_from(&self, at: usize) -> Vec<bool> {
        let Some(body) = &self.body else { return Vec::new() };
        let step = self.steps[at];
        let first = (0..at).rev().take_while(|&before| self.steps[before].from >= step.leave).last().unwrap_or(at);
        let mut all = vec![false; body.live[at].len()];
        let next = goes_to(step.from, step.op).into_iter().map(|to| self.place(to)).chain([Some(at + 1)]);
        for at in (first..=at).map(Some).chain(next) {
            match at.and_then(|at| body.live.get(at)).filter(|live| !live.is_empty()) {
                Some(live) => all.iter_mut().zip(live).for_each(|(all, &live)| *all |= live),
                // Behind the last step there is nothing.
                None if at == Some(self.steps.len()) => {}
                None => all.fill(true),
            }
        }
        body.around.iter().copied().chain(all).collect()
    }

    /// The variables that step `at` keeps what it saw in. One of a function put in its caller
    /// looks every time.
    fn typed_cache(&mut self, lower: &mut Lower, at: usize) {
        lower.at = at;
        if self.body.is_some() {
            // Past those of the outermost function's steps.
            lower.at = usize::MAX - at;
            let cached = lower.new_cached(NO_OBJECT);
            lower.cached.insert(lower.at, cached);
        }
    }

    /// Where the step at `from` goes when it jumps to `to`.
    fn target(&mut self, lower: &mut Lower, from: i32, to: i32) -> Block {
        if let Some(body) = &mut self.body {
            let block = lower.b.create_block();
            body.pending.entry(to).or_default().push((block, lower.regs().slots.clone(), lower.regs().written));
            return block;
        }
        match lower.blocks.contains_key(&to) {
            true => self.edge(lower, to, to <= from),
            false => lower.leaves_as(to, left::PLANNED),
        }
    }

    fn step(&mut self, lower: &mut Lower, at: usize) {
        let step = self.steps[at];
        let (from, mut op) = (step.from, step.op);
        let guess = self.notes[at];
        lower.regs().kept = self.reads_from(at);
        if let Some(body) = &self.body {
            op = moved(op, body.base).expect("one that may be put in its caller");
            let this = body.this;
            let value = match op {
                Op::Return { src } => {
                    let side = lower.register(src);
                    lower.boxed(side)
                }
                Op::ReturnIs { bits } => lower.bits(bits),
                Op::This { dst } => return lower.define(dst, Side::Boxed(this)),
                _ => this,
            };
            if matches!(op, Op::Return { .. } | Op::ReturnIs { .. }) {
                let (block, written) = (lower.b.create_block(), lower.regs().written);
                lower.b.ins().jump(block, &[]);
                if let Some(body) = &mut self.body {
                    body.returns.push((block, value, written));
                }
                return;
            }
        }
        // Whether the instruction is this step alone, so that what it gave can be looked at and
        // the interpreter go on after it.
        let alone = self.steps.get(at + 1).is_none_or(|next| next.from != from) && (at == 0 || self.steps[at - 1].from != from);
        // Those of typed arrays, which are done here, and forgotten by what may change them.
        match (op, guess.typed) {
            (Op::Element { dst, array, key }, Some(kind)) => {
                let miss = lower.missed(step.leave);
                self.typed_cache(lower, at);
                lower.typed_element(dst, array, key, kind, miss);
                return lower.ranged(dst, of_kind(kind));
            }
            (Op::SetElement { array, key, src }, Some(kind)) => {
                let miss = lower.missed(step.leave);
                self.typed_cache(lower, at);
                lower.typed_set_element(array, key, src, kind, miss);
                if self.body.is_some() {
                    lower.regs().undo = None;
                }
                return;
            }
            // Those of arrays, where the example had one: none is a call. What is more than the
            // usual leaves, and is done as anything is when that happens often.
            (Op::Element { dst, array, key }, None) if guess.plain => {
                let miss = lower.missed(step.leave);
                let record = lower.record(array, false, miss);
                let index = lower.index(key, miss);
                let len = lower.field(record, layout::ARRAY_LEN);
                let has = lower.b.ins().icmp(IntCC::UnsignedLessThan, index, len);
                lower.go_on_if(has, miss);
                let start = lower.field(record, layout::ARRAY_START);
                let place = lower.value_at(start, index);
                lower.read(dst, place, bits::HOLE, miss);
                return self.result(lower, from, dst, guess, alone);
            }
            (Op::SetElement { array, key, src }, None) if guess.plain => {
                let miss = lower.missed(step.leave);
                lower.set_element(array, key, src, miss);
                if self.body.is_some() {
                    lower.regs().undo = None;
                }
                return;
            }
            (Op::Length { dst, object: array, .. } | Op::ArrayLength { dst, array }, None) if guess.plain => {
                let miss = lower.missed(step.leave);
                let record = lower.record(array, false, miss);
                let len = lower.field(record, layout::ARRAY_LEN);
                // None: it may be sparse. More than an `i32` has: no `i32`.
                let less = lower.b.ins().iadd_imm_s(len, -1);
                let usual = lower.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, less, i64::from(i32::MAX));
                lower.go_on_if(usual, miss);
                let len = lower.b.ins().ireduce(I32, len);
                return lower.define(dst, Side::Int(len));
            }
            (Op::ArrayLength { dst, array: object } | Op::Length { dst, object, .. }, Some(_)) => {
                let miss = lower.missed(step.leave);
                self.typed_cache(lower, at);
                lower.typed_array_length(dst, object, miss);
                return lower.ranged(dst, (0, i32::MAX));
            }
            (Op::Call { dst, callee: Callee::Getter { object, .. }, .. }, Some(_)) => {
                let miss = lower.missed(step.leave);
                self.typed_cache(lower, at);
                lower.typed_array_length(dst, object, miss);
                lower.ranged(dst, (0, i32::MAX));
                let to = self.target(lower, from, from + 1);
                lower.b.ins().jump(to, &[]);
                return;
            }
            _ => {}
        }
        if !keeps_views(op, &guess) {
            lower.forget_views();
        }
        match op {
            Op::Const { dst, bits } => {
                let side = constant(lower, bits);
                lower.define(dst, side);
                lower.ranged(dst, (bits as u32 as i32, bits as u32 as i32));
            }
            Op::Move { dst, src } => self.moves(lower, dst, src),
            Op::Read { dst, src } => {
                let leave = lower.exit(leaves(step.leave));
                let side = lower.register(src);
                lower.initialized(side, false, leave);
                self.moves(lower, dst, src);
            }
            Op::Write { first, dst, src } => {
                let leave = lower.exit(leaves(step.leave));
                let old = lower.register(dst);
                lower.initialized(old, first, leave);
                self.moves(lower, dst, src);
            }
            // One that is in a register: that it has a value was looked at on the way in.
            Op::Load { dst, from } if let Some(global) = lower.registered(from) => self.moves(lower, dst, global),
            Op::Store { first: false, to, src } if let Some(global) = lower.registered(to) => self.moves(lower, global, src),
            Op::Load { dst, .. } if let Some(bits) = guess.constant => {
                let side = constant(lower, bits);
                lower.define(dst, side);
                lower.ranged(dst, (bits as u32 as i32, bits as u32 as i32));
                let slot = &mut lower.regs().slots[usize::from(dst)];
                if slot.form == Form::Boxed {
                    slot.fact = Fact::Is(bits);
                }
            }
            Op::Load { dst, from: variable } => {
                let leave = lower.exit(leaves(step.leave));
                let place = lower.variable(variable, leave);
                let value = lower.load(place, 0);
                let unset = lower.is(value, bits::UNINIT);
                let next = lower.b.create_block();
                lower.b.ins().brif(unset, leave, &[], next, &[]);
                lower.b.switch_to_block(next);
                lower.define(dst, Side::Boxed(value));
                self.result(lower, from, dst, guess, alone);
            }
            Op::Store { .. } => lower.step(from, step.leave, op),
            Op::This { dst } | Op::Callee { dst } => {
                let var = if matches!(op, Op::This { .. }) { self.this } else { self.callee };
                let value = lower.b.use_var(var);
                lower.define(dst, Side::Boxed(value));
            }
            Op::Return { src } => {
                let side = lower.register(src);
                let value = lower.stored(side);
                let value = match side {
                    Side::Float(_) => lower.boxed(side),
                    _ => value,
                };
                lower.gives_back(value);
            }
            Op::ReturnIs { bits } => {
                let value = lower.bits(bits);
                lower.gives_back(value);
            }
            Op::Jump { to } => {
                let to = self.target(lower, from, to);
                lower.b.ins().jump(to, &[]);
            }
            Op::JumpOrder { orders, a, b, yes, no } => {
                let leave = lower.exit(leaves(step.leave));
                let miss = lower.missed(step.leave);
                let sides = (a, b);
                let (a, b) = self.ready(lower, orders, a, b, guess, miss);
                // Of two ints, each way on knows more.
                let known = (a.1.form == Form::Int && b.1.form == Form::Int && orders & (STRICT | LOOSE) == 0).then(|| (lower.range_of(sides.0), lower.range_of(sides.1)));
                let way = |lower: &mut Lower, pass: &mut Self, to: i32, orders: u8| {
                    let saved = lower.regs().slots.clone();
                    if let Some((x, y)) = known {
                        let (x, y) = narrowed(orders, x, y);
                        for (operand, range) in [(sides.0, x), (sides.1, y)] {
                            // None of a way that is never gone.
                            if let Operand::Slot(slot) = operand && range.0 <= range.1 {
                                lower.ranged(slot, range);
                            }
                        }
                    }
                    let to = pass.target(lower, from, to);
                    lower.regs().slots = saved;
                    to
                };
                let orders_only = orders & !(STRICT | LOOSE);
                let (yes, no) = (way(lower, self, yes, orders_only), way(lower, self, no, (LESS | EQUAL | GREATER) & !orders_only));
                order(lower, orders, a, b, leave, yes, no);
            }
            Op::Order { orders, dst, a, b } => {
                let leave = lower.exit(leaves(step.leave));
                let miss = lower.missed(step.leave);
                let (a, b) = self.ready(lower, orders, a, b, guess, miss);
                decide(lower, dst, false, |lower, yes, no| order(lower, orders, a, b, leave, yes, no));
            }
            Op::Truthy { not, dst, src } => {
                let side = lower.register(src);
                decide(lower, dst, not, |lower, yes, no| truthy(lower, side, yes, no));
            }
            Op::JumpTruthy { src, yes, no } => {
                let side = lower.register(src);
                let (yes, no) = (self.target(lower, from, yes), self.target(lower, from, no));
                truthy(lower, side, yes, no);
            }
            Op::JumpIs { src, one, other, yes, no } => {
                let side = lower.register(src);
                let (yes, no) = (self.target(lower, from, yes), self.target(lower, from, no));
                let value = lower.boxed(side);
                let mut holds = lower.is(value, one);
                if other != one {
                    let is_other = lower.is(value, other);
                    holds = lower.b.ins().bor(holds, is_other);
                }
                lower.b.ins().brif(holds, yes, &[], no, &[]);
            }
            Op::JumpNumber { src, yes, no } => {
                let slot = lower.slot(src);
                let side = lower.register(src);
                let (yes, no) = (self.target(lower, from, yes), self.target(lower, from, no));
                if slot.number() {
                    lower.b.ins().jump(yes, &[]);
                } else {
                    let value = lower.boxed(side);
                    let (int, float) = (lower.is_int(value), lower.is_float(value));
                    let number = lower.b.ins().bor(int, float);
                    lower.b.ins().brif(number, yes, &[], no, &[]);
                }
            }
            Op::JumpTest { src, test, yes, no } => {
                let side = lower.register(src);
                let value = lower.boxed(side);
                let (yes, no) = (self.target(lower, from, yes), self.target(lower, from, no));
                lower.type_test(value, test, yes, no);
            }
            Op::Arith { op: arithmetic, dst, a, b } => {
                if !self.arith(lower, at, arithmetic, dst, a, b) {
                    self.wide(lower, at);
                }
            }
            Op::Bitwise { op: bitwise, dst, a, b } => {
                if !self.bitwise(lower, at, bitwise, dst, a, b) {
                    self.wide(lower, at);
                }
            }
            Op::Negate { dst, src } | Op::Number { dst, src } => {
                let slot = lower.slot(src);
                if !slot.number() && guess.operands.is_none() {
                    return self.wide(lower, at);
                }
                let miss = lower.missed(step.leave);
                let side = lower.register(src);
                let negate = matches!(op, Op::Negate { .. });
                match side {
                    // `-0` and `i32::MIN` negated are floats, which nothing here could tell
                    // from what wrapping gives.
                    Side::Int(low) if negate && self.body.is_none() && only_bits(self.steps, self.lists, self.labels, at, dst) => {
                        let value = lower.b.ins().ineg(low);
                        lower.define(dst, Side::Int(value));
                    }
                    Side::Bool(_) => self.wide(lower, at),
                    Side::Int(_) if !negate => lower.define(dst, side),
                    _ => {
                        let number = lower.float(side, miss);
                        let number = if negate { lower.b.ins().fneg(number) } else { number };
                        lower.define(dst, Side::Float(number));
                    }
                }
            }
            Op::Property { dst, object, site } => {
                match guess.found {
                    Some(found) => {
                        let miss = lower.missed(step.leave);
                        let value = lower.read_known(object, found, miss);
                        lower.define(dst, Side::Boxed(value));
                    }
                    None => {
                        let leave = lower.exit(leaves(step.leave));
                        let side = lower.register(object);
                        let value = lower.boxed(side);
                        let value = lower.find(value, site, Stub::Property, leave);
                        lower.define(dst, Side::Boxed(value));
                    }
                }
                self.result(lower, from, dst, guess, alone);
            }
            Op::SetProperty { object, src, .. } => match guess.found {
                Some(found) => {
                    let miss = lower.missed(step.leave);
                    let side = lower.register(src);
                    let value = lower.boxed(side);
                    let record = lower.known_object(object, found.shape, miss);
                    let capacity = lower.field(record, layout::OBJECT_CAPACITY);
                    let has = lower.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThan, capacity, i64::from(found.slot));
                    lower.go_on_if(has, miss);
                    let place = lower.property_at(record, found.slot);
                    lower.store(value, place, 0);
                }
                None => {
                    lower.step(from, step.leave, op);
                    lower.forget_shapes();
                }
            },
            Op::Element { dst, .. } | Op::ArrayLength { dst, .. } => {
                lower.step(from, step.leave, op);
                self.result(lower, from, dst, guess, alone);
            }
            Op::Length { dst, object, site } => {
                let leave = lower.exit(leaves(step.leave));
                lower.length(dst, object, Some(site), leave);
                self.result(lower, from, dst, guess, alone);
            }
            Op::SetElement { .. } => {
                lower.step(from, step.leave, op);
                lower.forget_shapes();
            }
            Op::Within { end, other, .. } => {
                let to: Vec<(i32, Block)> = [Some(end), other].into_iter().flatten().map(|to| (to, self.target(lower, from, to))).collect();
                let was: Vec<_> = to.iter().map(|&(place, to)| (place, lower.blocks.insert(place, to))).collect();
                lower.step(from, step.leave, op);
                for (place, was) in was {
                    if let Some(was) = was {
                        lower.blocks.insert(place, was);
                    }
                }
            }
            Op::Call { .. } if guess.inline.is_some() => self.call_inline(lower, at, op, guess.inline.unwrap_or(0) as usize),
            Op::Call { .. } if guess.like.is_some() => self.call_math(lower, at, op),
            Op::Call { .. } if guess.direct.is_some() && self.body.is_none() => self.call_direct(lower, at, op, self.directs[guess.direct.unwrap_or(0) as usize]),
            Op::Call { spread: false, .. } if self.body.is_some() => self.call_inside(lower, at, op),
            _ => self.wide(lower, at),
        }
        // From here on a function put in its caller cannot be done again.
        if self.body.is_some() && matches!(op, Op::Store { .. } | Op::SetProperty { .. } | Op::SetElement { .. }) {
            lower.regs().undo = None;
        }
    }

    /// A call of a function that is done here. Where it cannot go on before it has changed
    /// anything the code leaves before the call, and after that inside the function.
    fn call_inline(&mut self, lower: &mut Lower, at: usize, op: Op, which: usize) {
        let (step, guess) = (self.steps[at], self.notes[at]);
        let Op::Call { dst, callee, args, count, .. } = op else { return };
        let inline: &Inline = &self.inlines[which];
        let level = self.body.as_ref().map_or(0, |body| body.level);
        let miss = lower.missed(step.leave);
        let (value, this) = match (callee, inline.method) {
            (Callee::Method { object, .. }, Some(found)) => {
                let value = lower.read_known(object, found, miss);
                let side = lower.register(object);
                (value, lower.boxed(side))
            }
            (Callee::Slot(slot), _) => {
                let side = lower.register(slot);
                (lower.boxed(side), lower.bits(bits::UNDEFINED))
            }
            (Callee::Known(at), _) => (lower.given_value(at), lower.bits(bits::UNDEFINED)),
            (Callee::On { callee, this, .. }, _) => {
                lower.constructs_not(miss);
                let side = lower.register(callee);
                let value = lower.boxed(side);
                let side = lower.register(this);
                let this = lower.boxed(side);
                // What is no object is another one in a function that is not strict.
                if inline.steps.iter().any(|step| matches!(step.op, Op::This { .. })) {
                    lower.record_of(this, true, miss);
                }
                (value, this)
            }
            _ => {
                lower.b.ins().jump(miss, &[]);
                let dead = lower.b.create_block();
                lower.b.switch_to_block(dead);
                let nothing = lower.bits(bits::UNDEFINED);
                (nothing, nothing)
            }
        };
        if !self.is_surely(lower, callee, inline.callee) {
            let same = lower.is(value, inline.callee);
            lower.go_on_if(same, miss);
        }
        // The slots of the arguments, which are the caller's own.
        let up = self.body.as_ref().map_or(0, |body| body.base);
        let args: Vec<u16> = self.lists[args as usize..args as usize + usize::from(count)].iter().map(|&slot| slot + up).collect();
        let outer = self.body.take();
        // Where it leaves for want of steps, depth or room, which is nothing guessed wrongly: at
        // this call, with all before it done.
        let (spent, later) = match &outer {
            Some(body) => (body.spent, lower.inside(step.leave, left::PLANNED)),
            None => {
                let spent = lower.b.declare_var(I64);
                let none = lower.b.ins().iconst(I64, 0);
                lower.b.def_var(spent, none);
                lower.regs().spent = Some(spent);
                (spent, lower.leaves_as(step.leave, left::PLANNED))
            }
        };
        // Where the call would be the interpreter's: no step left for it, no depth or no room. The
        // outermost looks for all in it at once.
        let context = lower.given;
        let base = lower.regs().slots.len() as u16;
        let most = Most::of(inline);
        if level == 0 {
            lower.regs().called = false;
            let depth = lower.load(context, offset_of!(Context, depth));
            let depth = lower.b.ins().iadd_imm_s(depth, i64::from(most.depth));
            let deepest = lower.field_of_context(offset_of!(Context, deepest));
            let room = lower.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, depth, deepest);
            lower.go_on_if(room, later);
            let end = lower.b.ins().iadd_imm_s(lower.frame, i64::from(u32::from(base) + most.slots) * 8);
            let last = lower.field_of_context(offset_of!(Context, last_top));
            let room = lower.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, end, last);
            lower.go_on_if(room, later);
            if most.stays {
                let here = lower.b.ins().get_stack_pointer(I64);
                let lowest = lower.field_of_context(offset_of!(Context, lowest));
                let room = lower.b.ins().icmp(IntCC::UnsignedGreaterThan, here, lowest);
                lower.go_on_if(room, later);
            }
        }
        let made = lower.b.use_var(spent);
        // What was called from inside took others.
        if level == 0 || lower.regs().called {
            let steps = lower.load(context, offset_of!(Context, steps));
            let least = lower.b.ins().iadd_imm_s(made, i64::from(most.steps));
            let left = lower.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, steps, least);
            lower.go_on_if(left, later);
        }
        let made = lower.b.ins().iadd_imm_s(made, 1);
        lower.b.def_var(spent, made);

        let saved = lower.regs().slots.clone();
        let undefined = lower.bits(bits::UNDEFINED);
        let captured = inline.params..inline.params + inline.captures.len() as u32;
        for slot in 0..inline.slots {
            lower.add_slot();
            let here = base + slot as u16;
            match args.get(slot as usize).filter(|_| slot < inline.params) {
                Some(&from) => self.moves(lower, here, from),
                None if captured.contains(&slot) => {
                    let cell = inline.captures[(slot - inline.params) as usize];
                    lower.regs().cells[usize::from(here)] = Some(cell as u32);
                    let cell = lower.bits(cell);
                    lower.define(here, Side::Boxed(cell));
                }
                None if (inline.params..inline.params + inline.cleared).contains(&slot) => {
                    let unset = lower.bits(bits::UNINIT);
                    lower.define(here, Side::Boxed(unset));
                }
                None => {
                    lower.define(here, Side::Boxed(undefined));
                    // A call leaves what was there in those that are no parameters.
                    lower.regs().slots[usize::from(here)].dirty = slot < inline.params;
                }
            }
        }
        let done = lower.b.create_block();
        let result = lower.b.append_block_param(done, I64);
        // What is read of the slots around it once it is done.
        let next = step.from + callee.takes();
        let mut around = outer.as_ref().map(|body| body.around.clone()).unwrap_or_default();
        let after = match &outer {
            Some(body) => self.place(next).map(|at| &body.live[at]),
            None => self.live.get(&next),
        };
        match after {
            Some(live) => around.extend(live),
            None => around.resize(usize::from(base), true),
        }
        // A stack trace names a method by what it was called on, which it finds in the caller's frame.
        for slot in called_by(callee).into_iter().flatten() {
            around[usize::from(slot)] = true;
        }
        let callers = (self.steps, self.labels, self.lists, self.notes, self.inlines, self.directs, self.constructs);
        (self.steps, self.labels, self.lists, self.notes, self.inlines, self.directs, self.constructs) = (&inline.steps, &inline.labels, &inline.lists, &inline.guesses.steps, &inline.guesses.inlines, &inline.guesses.directs, inline.guesses.constructs);
        self.body = Some(Body { base, this, returns: Vec::new(), pending: BTreeMap::new(), level: level + 1, spent, live: live_inside(inline), around });
        lower.regs().placed += 1;
        let number = lower.regs().placed;
        let record = Level { number, entry: inline.entry, identity: inline.identity, base, slots: inline.slots, this, ret: next, dst };
        lower.regs().levels.push(record);
        let was = lower.regs().undo.replace(miss);
        let kept = std::mem::take(&mut lower.regs().kept);
        self.body_of(lower, inline);
        lower.regs().kept = kept;
        // One that changed something has changed it for its caller too.
        let changed = lower.regs().undo.is_none();
        lower.regs().undo = was.filter(|_| !changed);
        lower.regs().levels.pop();
        (self.steps, self.labels, self.lists, self.notes, self.inlines, self.directs, self.constructs) = callers;
        // The same records from every way, and not its own any more.
        let returns = std::mem::replace(&mut self.body, outer).map(|body| body.returns).unwrap_or_default();
        let written = returns.iter().map(|&(.., written)| written).fold(level as usize, usize::min);
        for (block, value, has) in returns {
            lower.b.switch_to_block(block);
            lower.drop_records(has - written);
            lower.b.ins().jump(done, &[BlockArg::Value(value)]);
        }
        lower.regs().written = written;

        lower.b.switch_to_block(done);
        lower.regs().slots = saved;
        // What was known before it is of the objects as they were then.
        if changed {
            lower.forget_shapes();
        }
        lower.drop_slots(base);
        lower.define(dst, Side::Boxed(result));
        // Done: the calls are spent.
        if level == 0 {
            let made = lower.b.use_var(spent);
            lower.spend(made);
        }
        // What it gave is looked at with the call done: it may have changed things.
        if let Some(hint) = guess.result {
            let miss = lower.missed(step.from + callee.takes());
            lower.expect(dst, hint, miss);
        }
        let to = self.target(lower, step.from, step.from + callee.takes());
        lower.b.ins().jump(to, &[]);
    }

    /// A call that goes to the code of the function the example called, with the record a call
    /// makes: none of what [Stub::Enter] looks up is looked up. For any other callee, and where
    /// there is no code, step, depth or room, the call is made as wide code makes it.
    fn call_direct(&mut self, lower: &mut Lower, at: usize, op: Op, direct: Straight) {
        let step = self.steps[at];
        let Op::Call { dst, callee, args, count, spread: false } = op else { return self.wide(lower, at) };
        if !matches!(callee, Callee::Known(_) | Callee::Slot(_) | Callee::On { .. }) && !matches!((callee, direct.method), (Callee::Method { .. }, Some(_))) {
            return self.wide(lower, at);
        }
        let guess = self.notes[at];
        let saved = lower.regs().slots.clone();
        let slow = lower.b.create_block();
        lower.b.set_cold_block(slow);
        let (value, this) = match (callee, direct.method) {
            (Callee::Method { object, .. }, Some(found)) => {
                let value = lower.read_known(object, found, slow);
                let side = lower.register(object);
                (value, lower.boxed(side))
            }
            (Callee::Slot(slot), _) => {
                let side = lower.register(slot);
                (lower.boxed(side), lower.bits(bits::UNDEFINED))
            }
            (Callee::Known(at), _) => (lower.given_value(at), lower.bits(bits::UNDEFINED)),
            (Callee::On { callee, this, .. }, _) => {
                lower.constructs_not(slow);
                let (callee, this) = (lower.register(callee), lower.register(this));
                (lower.boxed(callee), lower.boxed(this))
            }
            _ => unreachable!("looked at above"),
        };
        if !self.is_surely(lower, callee, direct.callee) {
            let same = lower.is(value, direct.callee);
            lower.go_on_if(same, slow);
        }
        // Nothing is done but that the frame has all, until it is sure that the call is made here.
        let given = lower.given;
        let depth = lower.load(given, offset_of!(Context, depth));
        let deepest = lower.field_of_context(offset_of!(Context, deepest));
        let room = lower.b.ins().icmp(IntCC::UnsignedLessThan, depth, deepest);
        lower.go_on_if(room, slow);
        let here = lower.b.ins().get_stack_pointer(I64);
        let lowest = lower.field_of_context(offset_of!(Context, lowest));
        let room = lower.b.ins().icmp(IntCC::UnsignedGreaterThan, here, lowest);
        lower.go_on_if(room, slow);
        let slots = u32::from(lower.regs().slots.len() as u16);
        let end = lower.b.ins().iadd_imm_s(lower.frame, i64::from(slots + direct.frame) * 8);
        let last = lower.field_of_context(offset_of!(Context, last_top));
        let room = lower.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, end, last);
        lower.go_on_if(room, slow);

        self.store_dirty(lower);
        let args = self.lists[args as usize..args as usize + usize::from(count)].to_vec();
        self.store_above(lower, &args);
        let back = lower.instruction(step.from + callee.takes());
        let call = Record { frame: lower.frame, identity: lower.bits(direct.identity), back, slots: lower.bits(u64::from(slots)), dst: lower.bits(u64::from(dst)) };
        let result = self.goes_straight(lower, direct, call, slots as usize, count, value, this, slow);
        lower.store(result, lower.frame, usize::from(dst) * 8);
        lower.forget_shapes();
        // The function may have resized or detached what they are of.
        lower.forget_views();
        lower.define(dst, Side::Boxed(result));
        lower.regs().slots[usize::from(dst)].dirty = false;
        if let Some(hint) = guess.result {
            let miss = lower.leaves_as(step.from + 1, left::GUESSED);
            lower.expect(dst, hint, miss);
        }
        let to = self.target(lower, step.from, step.from + callee.takes());
        lower.b.ins().jump(to, &[]);

        lower.b.switch_to_block(slow);
        lower.regs().slots = saved;
        self.wide(lower, at);
    }

    /// A call that stays one in a function put in its caller. The records of all around it are on the
    /// stack before it and their frames have what is read later, so what is called may leave for
    /// good, and the interpreter goes on from those alone.
    ///
    /// No other step needs the records. What they ask of the runtime runs no JavaScript, looks at no
    /// stack and collects nothing ([vela_vm::tier::Helper]): what would is refused, and then the code
    /// leaves with the records written. Those that do more are none that `moved` has a way for.
    fn call_inside(&mut self, lower: &mut Lower, at: usize, op: Op) {
        let (step, guess) = (self.steps[at], self.notes[at]);
        let (Op::Call { dst, callee, args, count, .. }, Some(body)) = (op, &self.body) else { return self.wide(lower, at) };
        let (base, around, spent) = (body.base, body.around.clone(), body.spent);
        let next = step.from + callee.takes();
        let mut read = around;
        match self.place(next) {
            Some(at) => read.extend(&body.live[at]),
            None => read.resize(lower.regs().slots.len(), true),
        }
        let args: Vec<u16> = self.lists[args as usize..args as usize + usize::from(count)].iter().map(|&slot| slot + base).collect();
        // The interpreter may have to make the call itself.
        args.iter().copied().chain(called_by(callee).into_iter().flatten()).for_each(|slot| read[usize::from(slot)] = true);

        let done = lower.b.create_block();
        let result = lower.b.append_block_param(done, I64);
        let (before, was) = (lower.regs().written, lower.regs().slots.clone());
        let quick = self.unit_or_push(lower, callee, &args, spent, done);

        let levels = lower.regs().levels.clone();
        let level = *levels.last().expect("inside a call");
        let (frame, slots) = (lower.frame_of(level), level.slots);
        for slot in 0..lower.regs().slots.len() as u16 {
            if read[usize::from(slot)] && lower.slot(slot).dirty {
                let side = lower.register(slot);
                let value = lower.stored(side);
                lower.b.ins().store(MemFlagsData::trusted(), value, lower.frame, offset(slot));
                lower.regs().slots[usize::from(slot)].dirty = false;
            }
        }
        let above = lower.regs().slots.len();
        self.store_above(lower, &args);
        let made = lower.b.use_var(spent);
        lower.spend(made);
        let none = lower.b.ins().iconst(I64, 0);
        lower.b.def_var(spent, none);
        let written = std::mem::replace(&mut lower.regs().written, levels.len());
        lower.write_records(&levels, written);
        // From here on it cannot be done again, as what is called may change anything.
        lower.regs().undo = None;
        lower.regs().called = true;

        // Where the quick way joins, as many as that has.
        let off = if quick { levels.len() - before } else { 0 };
        let guessed = guess.direct.map(|at| self.directs[at as usize]);
        let leave = lower.inside(step.leave, left::PLANNED);
        let this = match callee {
            Callee::Method { object: this, .. } | Callee::On { this, .. } => {
                let side = lower.register(this);
                lower.boxed(side)
            }
            _ => lower.bits(bits::UNDEFINED),
        };
        if matches!(callee, Callee::On { .. }) {
            lower.constructs_not(leave);
            if self.constructs {
                lower.b.ins().jump(leave, &[]);
                let dead = lower.b.create_block();
                lower.b.switch_to_block(dead);
            }
        }
        let value = match (callee, guessed.and_then(|direct| direct.method)) {
            (Callee::Method { object, .. }, Some(found)) => {
                let miss = lower.missed(step.leave);
                lower.read_known(object, found, miss)
            }
            (Callee::Method { site, .. }, None) => lower.find(this, site, Stub::Method, leave),
            (Callee::Slot(slot) | Callee::On { callee: slot, .. }, _) => {
                let side = lower.register(slot);
                lower.boxed(side)
            }
            (Callee::Known(at), _) => lower.given_value(at),
            _ => lower.bits(bits::UNDEFINED),
        };
        if let Some(direct) = guessed {
            // Another function: after a few of those the code is made again without the guess.
            if !self.is_surely(lower, callee, direct.callee) {
                let miss = lower.missed(step.leave);
                let same = lower.is(value, direct.callee);
                lower.go_on_if(same, miss);
            }
            let back = lower.bits(u64::from(level.entry.wrapping_add_signed(next)));
            let call = Record { frame, identity: lower.bits(direct.identity), back, slots: lower.bits(u64::from(slots)), dst: lower.bits(u64::from(dst - base)) };
            let value = self.goes_straight(lower, direct, call, above, count, value, this, leave);
            lower.drop_records(off);
            lower.b.ins().jump(done, &[BlockArg::Value(value)]);
        } else {
            let call = Called { dst: dst - base, count, slots: slots as u16, runtimes: true };
            self.enter_inside(lower, level, (step.leave, next), call, value, this, (off, done));
        }

        lower.b.switch_to_block(done);
        if quick {
            (lower.regs().written, lower.regs().slots) = (before, was);
        }
        lower.forget_shapes();
        lower.forget_views();
        lower.define(dst, Side::Boxed(result));
        if let Some(hint) = guess.result {
            let miss = lower.missed(next);
            lower.expect(dst, hint, miss);
        }
        let to = self.target(lower, step.from, next);
        lower.b.ins().jump(to, &[]);
    }

    /// Calls any other function from the frame of `level`, as wide code does, for the instruction at
    /// `place`: goes to `done` with what it gives, and `off` records fewer on the stack.
    #[allow(clippy::too_many_arguments)]
    fn enter_inside(&mut self, lower: &mut Lower, level: Level, (place, next): (i32, i32), call: Called, callee: Value, this: Value, (off, done): (usize, Block)) {
        let given = lower.given;
        let frame = lower.frame_of(level);
        let back = lower.bits(u64::from(level.entry.wrapping_add_signed(next)));
        let word = lower.bits(call.word());
        let enter = lower.stub_code(Stub::Enter);
        let signature = lower.own().enters;
        let found = lower.b.ins().call_indirect(signature, enter, &[given, frame, back, callee, this, word]);
        let &[code, constants, entry, callee, this] = lower.b.inst_results(found) else { unreachable!("it gives five") };
        let (goes, stays) = (lower.b.create_block(), lower.b.create_block());
        lower.b.ins().brif(code, goes, &[], stays, &[]);
        lower.b.switch_to_block(goes);
        let top = lower.b.ins().iadd_imm_s(frame, i64::from(call.slots) * 8);
        let value = self.called(lower, code, [top, entry, constants, callee, this]);
        lower.drop_records(off);
        lower.b.ins().jump(done, &[BlockArg::Value(value)]);

        // It entered nothing: what is done is in its slot.
        lower.b.switch_to_block(stays);
        let (is_done, other) = (lower.b.create_block(), lower.b.create_block());
        let holds = lower.b.ins().icmp_imm_u(IntCC::Equal, constants, entered::DONE as i64);
        lower.b.ins().brif(holds, is_done, &[], other, &[]);
        lower.b.switch_to_block(is_done);
        let value = lower.load(frame, usize::from(call.dst) * 8);
        lower.drop_records(off);
        lower.b.ins().jump(done, &[BlockArg::Value(value)]);
        lower.b.switch_to_block(other);
        lower.b.set_cold_block(other);
        let (left, leaves) = (lower.b.create_block(), lower.b.create_block());
        let holds = lower.b.ins().icmp_imm_u(IntCC::Equal, constants, entered::LEFT as i64);
        lower.b.ins().brif(holds, left, &[], leaves, &[]);
        lower.b.switch_to_block(left);
        lower.returns(entry, entry);
        lower.b.switch_to_block(leaves);
        let [planned, failed, due] = [(left::PLANNED, place), (left::FAILED, place), (left::DUE, next)].map(|(why, place)| lower.bits(why << 32 | u64::from(level.entry.wrapping_add_signed(place))));
        let holds = lower.b.ins().icmp_imm_u(IntCC::Equal, constants, entered::FAILED as i64);
        let gives = lower.b.ins().select(holds, failed, planned);
        let holds = lower.b.ins().icmp_imm_u(IntCC::Equal, constants, entered::DUE as i64);
        let gives = lower.b.ins().select(holds, due, gives);
        lower.leave_level(level, gives);
    }

    /// A unit of a string, and `push`, which need no record: goes to `done` with what they give, and
    /// on where it is another function or takes more. Whether there is code for it.
    fn unit_or_push(&mut self, lower: &mut Lower, callee: Callee, args: &[u16], spent: Var, done: Block) -> bool {
        let (Callee::Method { like: Some(like), .. } | Callee::On { like: Some(like), .. }, &[first, ..]) = (callee, args) else { return false };
        let push = like == Like::Push && matches!(callee, Callee::Method { .. });
        if !(like.of_string() || push) || !like.takes(args.len() as u32) {
            return false;
        }
        let given = lower.given;
        let other = lower.b.create_block();
        let (value, on) = match callee {
            Callee::Method { object, site, .. } => {
                let side = lower.register(object);
                let on = lower.boxed(side);
                (lower.find(on, site, Stub::Method, other), on)
            }
            Callee::On { callee, this, .. } => {
                lower.constructs_not(other);
                let (callee, this) = (lower.register(callee), lower.register(this));
                (lower.boxed(callee), lower.boxed(this))
            }
            _ => return false,
        };
        let likes = lower.field_of_context(offset_of!(Context, likes));
        let original = lower.load(likes, like.code() * 8);
        let same = lower.b.ins().icmp(IntCC::Equal, value, original);
        lower.go_on_if(same, other);
        // It spends a step, as any call does.
        let steps = lower.load(given, offset_of!(Context, steps));
        let made = lower.b.use_var(spent);
        let left = lower.b.ins().icmp(IntCC::UnsignedGreaterThan, steps, made);
        lower.go_on_if(left, other);
        let side = lower.register(first);
        let first = lower.boxed(side);
        let value = match like {
            Like::Push => lower.ask(Stub::Push, on, first, first),
            _ => {
                let point = lower.b.ins().iconst(I64, i64::from(like == Like::CodePointAt));
                lower.ask(Stub::Unit, on, first, point)
            }
        };
        let none = lower.is(value, bits::HOLE);
        let next = lower.b.create_block();
        lower.b.ins().brif(none, other, &[], next, &[]);
        lower.b.switch_to_block(next);
        let again = lower.b.ins().iadd_imm_s(made, 1);
        lower.b.def_var(spent, again);
        lower.b.ins().jump(done, &[BlockArg::Value(value)]);
        lower.b.switch_to_block(other);
        true
    }

    /// Goes to the code of `direct`, with the frame it is called from in
    /// `call` and the arguments in slot `above` of this code's and on: what it gives. To `slow`, with
    /// nothing done, where there is no code or step: depth and room were looked for.
    #[allow(clippy::too_many_arguments)]
    fn goes_straight(&mut self, lower: &mut Lower, direct: Straight, call: Record, above: usize, count: u16, callee: Value, this: Value, slow: Block) -> Value {
        let given = lower.given;
        let steps = lower.load(given, offset_of!(Context, steps));
        lower.go_on_if(steps, slow);
        let depth = lower.load(given, offset_of!(Context, depth));
        let top = lower.b.ins().iadd_imm_s(lower.frame, above as i64 * 8);
        let all = lower.field_of_context(offset_of!(Context, ways));
        let way = lower.b.ins().iadd_imm_u(all, i64::from(direct.entry) * size_of::<Way>() as i64);
        let code = lower.load(way, offset_of!(Way, code));
        lower.go_on_if(code, slow);
        let steps = lower.b.ins().iadd_imm_s(steps, -1);
        lower.store(steps, given, offset_of!(Context, steps));
        lower.makes_record(depth, call);
        let called_with = lower.bits(u64::from(direct.captures) << 32 | u64::from(count));
        lower.store(called_with, given, offset_of!(Context, called_with));
        let constants = lower.load(way, offset_of!(Way, constants));
        let entry = lower.bits(u64::from(direct.entry));
        self.called(lower, code, [top, entry, constants, callee, this])
    }

    /// Calls `code`, whose record is the last, and takes that away: what it gives. Where it leaves, so
    /// does this.
    fn called(&mut self, lower: &mut Lower, code: Value, [top, entry, constants, callee, this]: [Value; 5]) -> Value {
        let given = lower.given;
        let called = lower.bits(ways::CALL);
        let signature = lower.own().codes;
        let call = lower.b.ins().call_indirect(signature, code, &[given, top, entry, constants, called, callee, this]);
        let &[how, result] = lower.b.inst_results(call) else { unreachable!("it gives two") };
        let (left, back) = (lower.b.create_block(), lower.b.create_block());
        lower.b.set_cold_block(left);
        lower.b.ins().brif(how, left, &[], back, &[]);
        lower.b.switch_to_block(left);
        lower.returns(how, how);
        lower.b.switch_to_block(back);
        lower.drop_records(1);
        result
    }

    /// Puts what is in `args` above all slots, as the arguments of a call.
    fn store_above(&mut self, lower: &mut Lower, args: &[u16]) {
        let above = lower.regs().slots.len();
        for (number, &slot) in args.iter().enumerate() {
            let side = lower.register(slot);
            let value = lower.stored(side);
            lower.b.ins().store(MemFlagsData::trusted(), value, lower.frame, offset((above + number) as u16));
        }
    }

    /// Puts in the frame what differs there.
    fn store_dirty(&mut self, lower: &mut Lower) {
        for slot in 0..lower.regs().slots.len() as u16 {
            if lower.slot(slot).dirty {
                let side = lower.register(slot);
                let value = lower.stored(side);
                let (base, at) = lower.home(slot);
                lower.b.ins().store(MemFlagsData::trusted(), value, base, at);
            }
            lower.regs().slots[usize::from(slot)].dirty = false;
        }
    }

    /// A call of a function of `Math`, done in registers while it is the one the language began
    /// with. Nothing is forgotten by it: it runs no code of the program's.
    fn call_math(&mut self, lower: &mut Lower, at: usize, op: Op) {
        let (step, guess) = (self.steps[at], self.notes[at]);
        let (Op::Call { dst, callee, args, count, .. }, Some(like)) = (op, guess.like) else { return };
        let miss = lower.missed(step.leave);
        let value = match (callee, guess.found) {
            (Callee::Method { object, .. }, Some(found)) => lower.read_known(object, found, miss),
            (Callee::Slot(slot), _) => {
                let side = lower.register(slot);
                lower.boxed(side)
            }
            (Callee::Known(at), _) => lower.given_value(at),
            _ => return self.wide(lower, at),
        };
        let likes = lower.field_of_context(offset_of!(Context, likes));
        let original = lower.load(likes, like.code() * 8);
        let same = lower.b.ins().icmp(IntCC::Equal, value, original);
        lower.go_on_if(same, miss);
        // The call spends a step, as any does: in a function put in its caller with the calls
        // that led there.
        let later = lower.exit(leaves(step.leave));
        let context = lower.given;
        let spent = self.body.as_ref().map(|body| body.spent);
        let steps = lower.load(context, offset_of!(Context, steps));
        let made = match spent {
            Some(spent) => lower.b.use_var(spent),
            None => lower.b.ins().iconst(I64, 0),
        };
        let left = lower.b.ins().icmp(IntCC::UnsignedGreaterThan, steps, made);
        lower.go_on_if(left, later);
        let up = self.body.as_ref().map_or(0, |body| body.base);
        let first = self.lists[args as usize] + up;
        let second = if count == 2 { self.lists[args as usize + 1] + up } else { first };
        let (first, second) = (lower.register(first), lower.register(second));
        let result = match lower.built_in_of(like, first, second, miss) {
            // Mostly an index, or a count.
            Side::Float(number) if like.whole_result() => Side::Boxed(lower.compact(number)),
            side => side,
        };
        match spent {
            Some(spent) => {
                let made = lower.b.ins().iadd_imm_s(made, 1);
                lower.b.def_var(spent, made);
            }
            None => {
                let steps = lower.b.ins().iadd_imm_s(steps, -1);
                lower.store(steps, context, offset_of!(Context, steps));
            }
        }
        lower.define(dst, result);
        let to = self.target(lower, step.from, step.from + callee.takes());
        lower.b.ins().jump(to, &[]);
    }

    /// The steps of the function put in its caller, which jump only forward.
    fn body_of(&mut self, lower: &mut Lower, inline: &Inline) {
        let starts: HashMap<u32, i32> = inline.labels.iter().map(|&(place, at)| (at, place)).collect();
        let mut open = true;
        for at in 0..inline.steps.len() {
            if let Some(&place) = starts.get(&(at as u32)) {
                let mut ways = self.body.as_mut().and_then(|body| body.pending.remove(&place)).unwrap_or_default();
                if !ways.is_empty() {
                    if open {
                        let block = lower.b.create_block();
                        lower.b.ins().jump(block, &[]);
                        ways.push((block, lower.regs().slots.clone(), lower.regs().written));
                    }
                    let mut all = None;
                    ways.iter().for_each(|(_, state, _)| join(&mut all, state));
                    let all = all.expect("there is a way");
                    let written = ways.iter().map(|&(.., written)| written).min().unwrap_or(0);
                    let to = lower.b.create_block();
                    for (block, state, has) in ways {
                        lower.b.switch_to_block(block);
                        lower.regs().slots = state;
                        lower.convert(&all);
                        lower.drop_records(has - written);
                        lower.b.ins().jump(to, &[]);
                    }
                    lower.b.switch_to_block(to);
                    lower.regs().slots = all;
                    lower.regs().written = written;
                    open = true;
                }
            }
            if open {
                self.step(lower, at);
                open = !inline.steps[at].op.ends();
            }
        }
    }

    fn moves(&mut self, lower: &mut Lower, dst: u16, src: u16) {
        let (side, slot) = (lower.register(src), lower.slot(src));
        lower.define(dst, side);
        lower.regs().slots[usize::from(dst)].fact = slot.fact;
        lower.ranged(dst, slot.range);
    }

    /// Looks at what a step that is a whole instruction gave, where something was guessed of it.
    fn result(&mut self, lower: &mut Lower, from: i32, dst: u16, guess: Guess, alone: bool) {
        if let Some(hint) = guess.result.filter(|_| alone) {
            let miss = lower.missed(from + 1);
            lower.expect(dst, hint, miss);
        }
    }

    /// A step as wide code does it, which works on the frame: that is put in order before, and
    /// what the step writes is read back after.
    fn wide(&mut self, lower: &mut Lower, at: usize) {
        // Wide code works on the caller's frame, not on that of a function put in it.
        if self.body.is_some() {
            let out = lower.missed(self.steps[at].leave);
            lower.b.ins().jump(out, &[]);
            let dead = lower.b.create_block();
            lower.b.switch_to_block(dead);
            return;
        }
        let step = self.steps[at];
        let (from, op) = (step.from, step.op);
        let guess = self.notes[at];
        let mut writes: Vec<u16> = match op {
            Op::Call { dst, .. } => vec![dst],
            Op::New { dst, result, made, .. } => vec![dst, result, made],
            op => op.dst().into_iter().collect(),
        };
        // What runs may read and write the module's variables, whose homes have them by now.
        let regs = lower.tight.as_ref().expect("the code of the second compiler");
        writes.extend((0..regs.globals.len()).map(|at| regs.frame + at as u16));
        // All of them: what the instruction reads is not all in the step.
        self.store_dirty(lower);
        lower.forget_shapes();
        lower.forget_views();
        lower.regs().on = false;
        lower.own().known.clear();
        let places: Vec<i32> = if op.ends() { goes_to(from, op) } else { Vec::new() };
        let after: Vec<(i32, Block, Option<Block>)> = places
            .iter()
            .map(|&place| {
                let block = lower.b.create_block();
                (place, block, lower.blocks.insert(place, block))
            })
            .collect();
        lower.step(from, step.leave, op);
        // A guess about what a call gives is looked at where it returns: the frame has all.
        let miss = guess.result.map(|_| lower.leaves_as(from + 1, left::GUESSED));
        lower.regs().on = true;
        let state = lower.regs().slots.clone();
        if !op.ends() {
            for &slot in &writes {
                lower.reload(slot);
            }
            return;
        }
        for (place, block, was) in after {
            match was {
                Some(was) => lower.blocks.insert(place, was),
                None => lower.blocks.remove(&place),
            };
            lower.b.switch_to_block(block);
            lower.regs().slots = state.clone();
            for &slot in &writes {
                lower.reload(slot);
            }
            if let (Some(hint), Some(miss), Op::Call { dst, callee: Callee::Known(_) | Callee::Slot(_) | Callee::On { .. } | Callee::Method { .. }, .. }) = (guess.result, miss, op) {
                lower.expect(dst, hint, miss);
            }
            let to = self.target(lower, from, place);
            lower.b.ins().jump(to, &[]);
        }
    }

    /// Arithmetic on registers; false where it is not sure to be of numbers.
    fn arith(&mut self, lower: &mut Lower, at: usize, op: Arith, dst: u16, a: Operand, b: Operand) -> bool {
        let step = self.steps[at];
        let guess = self.notes[at];
        let (x, y) = (lower.operand(a).1, lower.operand(b).1);
        let fits = |slot: Slot| slot.number() || (slot.form == Form::Boxed && slot.fact == Fact::None && guess.operands.is_some());
        let int = |slot: Slot| slot.form == Form::Int || (slot.form == Form::Boxed && !matches!(slot.fact, Fact::Shape(_)) && guess.operands == Some(Hint::Int));
        let ints = guess.ints && !matches!(op, Arith::Div | Arith::Pow) && int(x) && int(y);
        if !ints && (op == Arith::Rem || !(fits(x) && fits(y))) {
            return false;
        }
        let miss = lower.missed(step.leave);
        if ints {
            let x = lower.guess_int(a, miss);
            let y = lower.guess_int(b, miss);
            let (left, right) = (lower.range_of(a), lower.range_of(b));
            // A sum that only bit operators read wraps as they would have it.
            let wraps = matches!(op, Arith::Add | Arith::Step | Arith::Sub) && self.body.is_none() && only_bits(self.steps, self.lists, self.labels, at, dst);
            let (value, range) = match op {
                _ if wraps => (lower.int_arith_checked(op, x, y, false, false, miss), FULL),
                Arith::Rem => (lower.rest(x, y, miss), FULL),
                _ => {
                    let exact = results(op, left, right);
                    let over = exact.0 < i64::from(i32::MIN) || exact.1 > i64::from(i32::MAX);
                    // `-0` is a product of 0 with a negative side.
                    let zero = |x: Range, y: Range| x.0 <= 0 && x.1 >= 0 && y.0 < 0;
                    let minus = op == Arith::Mul && (zero(left, right) || zero(right, left));
                    (lower.int_arith_checked(op, x, y, over, minus, miss), checked(exact))
                }
            };
            lower.define(dst, Side::Int(value));
            lower.ranged(dst, range);
        } else {
            let (x, y) = (lower.operand(a).0, lower.operand(b).0);
            let value = lower.float_arith(op, x, y, miss);
            lower.define(dst, Side::Float(value));
        }
        true
    }

    fn bitwise(&mut self, lower: &mut Lower, at: usize, op: Bitwise, dst: u16, a: Operand, b: Operand) -> bool {
        let step = self.steps[at];
        let guess = self.notes[at];
        let (x, y) = (lower.operand(a).1, lower.operand(b).1);
        let fits = |slot: Slot| slot.number() || (slot.form == Form::Boxed && slot.fact == Fact::None && guess.operands.is_some());
        if !(fits(x) && fits(y)) {
            return false;
        }
        let miss = lower.missed(step.leave);
        let low = |lower: &mut Lower, operand: Operand| {
            let (side, slot) = lower.operand(operand);
            match slot.form != Form::Int && guess.operands == Some(Hint::Int) && slot.fact != Fact::Number {
                true if slot.form == Form::Boxed => lower.guess_int(operand, miss),
                _ => lower.to_int32(side, miss),
            }
        };
        let (x, y) = (low(lower, a), low(lower, b));
        let wanted = if guess.ints { Kind::Int } else { Kind::Other };
        let range = of_bits(op, lower.range_of(a), lower.range_of(b));
        let value = lower.bits_of(op, x, y, wanted, miss);
        lower.define(dst, value);
        lower.ranged(dst, range);
        true
    }

    /// The operands of a comparison, guarded where they are guessed to be numbers.
    fn ready(&mut self, lower: &mut Lower, orders: u8, a: Operand, b: Operand, guess: Guess, miss: Block) -> ((Side, Slot), (Side, Slot)) {
        let (x, y) = (lower.operand(a).1, lower.operand(b).1);
        let may = |slot: Slot| slot.form == Form::Int || (slot.form == Form::Boxed && !matches!(slot.fact, Fact::Shape(_)));
        if orders & (STRICT | LOOSE) == 0 && guess.operands == Some(Hint::Int) && guess.ints && may(x) && may(y) {
            lower.guess_int(a, miss);
            lower.guess_int(b, miss);
        }
        (lower.operand(a), lower.operand(b))
    }
}

/// Goes to `yes` when `a` and `b` are in one of `orders`, else to `no`.
fn order(lower: &mut Lower, orders: u8, a: (Side, Slot), b: (Side, Slot), leave: Block, yes: Block, no: Block) {
    let equal = orders & (STRICT | LOOSE);
    let orders = orders & !(STRICT | LOOSE);
    let (ints, reals) = conditions(orders);
    match (a.0, b.0) {
        (Side::Int(x), Side::Int(y)) => {
            let holds = lower.b.ins().icmp(ints, x, y);
            lower.b.ins().brif(holds, yes, &[], no, &[]);
        }
        _ if a.1.number() && b.1.number() => {
            let (x, y) = (lower.float(a.0, leave), lower.float(b.0, leave));
            let holds = lower.b.ins().fcmp(reals, x, y);
            lower.b.ins().brif(holds, yes, &[], no, &[]);
        }
        (x, y) => {
            let mut numeric = |side| match side {
                Side::Bool(_) => Side::Boxed(lower.boxed(side)),
                side => side,
            };
            let (x, y) = (numeric(x), numeric(y));
            lower.order_of_values(orders, equal, x, y, leave, yes, no);
        }
    }
}

fn truthy(lower: &mut Lower, side: Side, yes: Block, no: Block) {
    let holds = match side {
        Side::Bool(holds) => holds,
        Side::Int(low) => lower.b.ins().icmp_imm_s(IntCC::NotEqual, low, 0),
        Side::Float(number) | Side::Wide(number) => {
            let zero = lower.b.ins().f64const(0.0);
            lower.b.ins().fcmp(FloatCC::OrderedNotEqual, number, zero)
        }
        Side::Boxed(value) => return lower.truthy_value(value, yes, no),
    };
    lower.b.ins().brif(holds, yes, &[], no, &[]);
}

/// A boolean in `dst` for a test that goes one of two ways.
fn decide(lower: &mut Lower, dst: u16, not: bool, test: impl FnOnce(&mut Lower, Block, Block)) {
    let (yes, no, done) = (lower.b.create_block(), lower.b.create_block(), lower.b.create_block());
    let result = lower.b.append_block_param(done, I8);
    test(lower, yes, no);
    for (block, holds) in [(yes, !not), (no, not)] {
        lower.b.switch_to_block(block);
        let holds = lower.b.ins().iconst(I8, i64::from(holds));
        lower.b.ins().jump(done, &[BlockArg::Value(holds)]);
    }
    lower.b.switch_to_block(done);
    lower.define(dst, Side::Bool(result));
}
