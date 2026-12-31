//! Hot loops as machine code: what the interpreter hands to a compiler, and how it runs what
//! comes back (docs/ledger.md section 13).
//!
//! Every program starts in the interpreter. Where a backward jump finds its steps spent
//! ([Vm::refuel](crate::Vm)), the loop it goes to is one the time goes into: nothing is counted
//! on the fast paths. A loop that is met often enough becomes a [Region], which a [Compiler]
//! makes code of, at once or ahead of time. The instruction at the loop's start is then
//! `Insn::Loop`, which runs that code.
//!
//! Compiled code works on the interpreter's own frame and leaves at an instruction, with the
//! frame as the interpreter would have it there: whatever it has no fast way for, it leaves
//! before that instruction did anything, and the interpreter does it.
//!
//! A region says nothing of where it is: its places count from the loop's start and its
//! constants are values. So the same loop is the same region in every program and run, and
//! code made of it ahead of time is found by the region itself.

use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use crate::load::{Insn, order, target};
use crate::table::Table;
use crate::value::Val;
use crate::{FastMap, Program, Vm};
use vela_ir::Type;

/// How a value's bits say what it is.
pub mod bits {
    use crate::value::{self, Val};

    /// A number in its integer form has this in its top 17 bits, and an `i32` in the low 32.
    pub const INT_TOP: u64 = value::INT_TOP;
    pub const INT_SHIFT: i64 = 47;
    /// Any other number is its own bits, which are at most this.
    pub const NUM_MAX: u64 = value::NUM_MAX;
    pub const UNDEFINED: u64 = Val::UNDEFINED.raw_bits();
    pub const NULL: u64 = Val::NULL.raw_bits();
    pub const FALSE: u64 = Val::FALSE.raw_bits();
    /// One more than `FALSE`.
    pub const TRUE: u64 = Val::TRUE.raw_bits();
    /// A variable before its declaration ran.
    pub const UNINIT: u64 = Val::UNINIT.raw_bits();
    /// A captured variable's cell has this in its top 16 bits, and its number in the low 32.
    pub const CELL_TOP: u64 = value::TAG_CELL;
    pub const CELL_SHIFT: i64 = 48;

    const _: () = assert!(TRUE == FALSE + 1);
}

/// How two numbers are ordered, a bit each: none is set when one is NaN.
pub mod orders {
    pub const LESS: u8 = super::order::LESS as u8;
    pub const EQUAL: u8 = super::order::EQUAL as u8;
    pub const GREATER: u8 = super::order::GREATER as u8;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Operand {
    Slot(u16),
    Int(i32),
}

/// A variable that is not in the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variable {
    /// A captured one, whose cell the slot holds.
    Captured(u16),
    /// The module's, by its place in [Region::globals].
    Global(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Arith {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Bitwise {
    And,
    Or,
    Xor,
    Shl,
    Shr,
    UShr,
}

/// What a step does with the frame's slots. An operand it has no fast way for (for all but
/// `Move` and `JumpNumber`, one that is no number) has the code leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    /// `dst` is the value with these bits.
    Const { dst: u16, bits: u64 },
    Move { dst: u16, src: u16 },
    /// `Move`, which leaves when `src` is uninitialized.
    Read { dst: u16, src: u16 },
    /// `Move`, which leaves unless `dst` is initialized, or with `first` when it is.
    Write { first: bool, dst: u16, src: u16 },
    /// `Read` and `Write` of a variable that is not in the frame.
    Load { dst: u16, from: Variable },
    Store { first: bool, to: Variable, src: u16 },
    Arith { op: Arith, dst: u16, a: Operand, b: Operand },
    Bitwise { op: Bitwise, dst: u16, a: Operand, b: Operand },
    Negate { dst: u16, src: u16 },
    /// `+src`.
    Number { dst: u16, src: u16 },
    /// Whether `a` and `b` are in one of these `orders`.
    Order { orders: u8, dst: u16, a: Operand, b: Operand },
    /// Whether `src` is true, or with `not` false. It may be a boolean, `undefined` or `null`.
    Truthy { not: bool, dst: u16, src: u16 },
    Jump { to: i32 },
    JumpOrder { orders: u8, a: Operand, b: Operand, yes: i32, no: i32 },
    JumpTruthy { src: u16, yes: i32, no: i32 },
    /// On whether `src` is a number.
    JumpNumber { src: u16, yes: i32, no: i32 },
}

impl Op {
    fn ends(&self) -> bool {
        matches!(self, Op::Jump { .. } | Op::JumpOrder { .. } | Op::JumpTruthy { .. } | Op::JumpNumber { .. })
    }

    /// Where it may jump to.
    pub fn targets(&self) -> impl Iterator<Item = i32> + use<> {
        let (first, second) = match *self {
            Op::Jump { to } => (Some(to), None),
            Op::JumpOrder { yes, no, .. } | Op::JumpTruthy { yes, no, .. } | Op::JumpNumber { yes, no, .. } => (Some(yes), Some(no)),
            _ => (None, None),
        };
        first.into_iter().chain(second)
    }

    /// The slot it writes.
    pub fn dst(&self) -> Option<u16> {
        match *self {
            Op::Const { dst, .. }
            | Op::Move { dst, .. }
            | Op::Read { dst, .. }
            | Op::Write { dst, .. }
            | Op::Load { dst, .. }
            | Op::Arith { dst, .. }
            | Op::Bitwise { dst, .. }
            | Op::Negate { dst, .. }
            | Op::Number { dst, .. }
            | Op::Order { dst, .. }
            | Op::Truthy { dst, .. } => Some(dst),
            Op::Store { .. } | Op::Jump { .. } | Op::JumpOrder { .. } | Op::JumpTruthy { .. } | Op::JumpNumber { .. } => None,
        }
    }

    /// The slots it reads.
    pub fn sources(&self) -> impl Iterator<Item = u16> + use<> {
        let slot = |operand| match operand {
            Operand::Slot(slot) => Some(slot),
            Operand::Int(_) => None,
        };
        let cell = |variable| match variable {
            Variable::Captured(slot) => Some(slot),
            Variable::Global(_) => None,
        };
        let (a, b) = match *self {
            Op::Const { .. } | Op::Jump { .. } => (None, None),
            Op::Move { src, .. }
            | Op::Read { src, .. }
            | Op::Negate { src, .. }
            | Op::Number { src, .. }
            | Op::Truthy { src, .. }
            | Op::JumpTruthy { src, .. }
            | Op::JumpNumber { src, .. } => (Some(src), None),
            Op::Write { dst, src, .. } => (Some(src), Some(dst)),
            Op::Load { from, .. } => (cell(from), None),
            Op::Store { to, src, .. } => (Some(src), cell(to)),
            Op::Arith { a, b, .. } | Op::Bitwise { a, b, .. } | Op::Order { a, b, .. } | Op::JumpOrder { a, b, .. } => (slot(a), slot(b)),
        };
        a.into_iter().chain(b)
    }

    /// It as numbers, no two alike.
    fn words(&self) -> [u64; 6] {
        let operand = |operand| match operand {
            Operand::Slot(slot) => u64::from(slot),
            Operand::Int(int) => 1 << 32 | u64::from(int as u32),
        };
        let variable = |variable| match variable {
            Variable::Captured(slot) => u64::from(slot),
            Variable::Global(global) => 1 << 32 | u64::from(global),
        };
        let place = |place: i32| u64::from(place as u32);
        match *self {
            Op::Const { dst, bits } => [0, dst.into(), bits, 0, 0, 0],
            Op::Move { dst, src } => [1, dst.into(), src.into(), 0, 0, 0],
            Op::Read { dst, src } => [2, dst.into(), src.into(), 0, 0, 0],
            Op::Write { first, dst, src } => [3, dst.into(), src.into(), first.into(), 0, 0],
            Op::Arith { op, dst, a, b } => [4, dst.into(), operand(a), operand(b), op as u64, 0],
            Op::Bitwise { op, dst, a, b } => [5, dst.into(), operand(a), operand(b), op as u64, 0],
            Op::Negate { dst, src } => [6, dst.into(), src.into(), 0, 0, 0],
            Op::Number { dst, src } => [7, dst.into(), src.into(), 0, 0, 0],
            Op::Order { orders, dst, a, b } => [8, dst.into(), operand(a), operand(b), orders.into(), 0],
            Op::Truthy { not, dst, src } => [9, dst.into(), src.into(), not.into(), 0, 0],
            Op::Jump { to } => [10, place(to), 0, 0, 0, 0],
            Op::JumpOrder { orders, a, b, yes, no } => [11, operand(a), operand(b), orders.into(), place(yes), place(no)],
            Op::JumpTruthy { src, yes, no } => [12, src.into(), place(yes), place(no), 0, 0],
            Op::JumpNumber { src, yes, no } => [13, src.into(), place(yes), place(no), 0, 0],
            Op::Load { dst, from } => [14, dst.into(), variable(from), 0, 0, 0],
            Op::Store { first, to, src } => [15, variable(to), src.into(), first.into(), 0, 0],
        }
    }
}

/// An instruction, or a part of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Step {
    /// The instruction. A jump from it to a place that is not after it spends a step.
    pub from: i32,
    /// Where the interpreter goes on when the code leaves here.
    pub leave: i32,
    pub op: Op,
}

/// A loop: all the instructions on a way from its start back to it that compiled code can do.
/// Places are counted from its start, which is 0.
#[derive(Clone, Debug)]
pub struct Region {
    /// The last is a jump.
    pub steps: Vec<Step>,
    /// Where in `steps` each place is that a jump goes to. One that is not here is outside.
    pub labels: Vec<(i32, u32)>,
    /// How many of the frame's slots it uses, from the first.
    pub slots: u32,
    /// The cells of the module's variables it uses. Where they are is the program's affair, so
    /// the code gets them when it runs, and [Region::key] does not have them.
    pub globals: Vec<u32>,
}

/// What a value is, as far as code can be made for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A number in its integer form.
    Int,
    /// Any other number.
    Float,
    Bool,
    Other,
}

impl Kind {
    pub fn of(bits: u64) -> Self {
        match bits {
            bits::FALSE | bits::TRUE => Self::Bool,
            _ if bits >> bits::INT_SHIFT == bits::INT_TOP => Self::Int,
            _ if bits <= bits::NUM_MAX => Self::Float,
            _ => Self::Other,
        }
    }
}

/// What is known of a loop that is hot.
pub struct Seen {
    /// What each of the region's slots had, from the first, when it was about to go round again.
    pub slots: Vec<Kind>,
    /// Code was made for it before, and left too often: what that took for granted was wrong.
    pub again: bool,
}

/// The most instructions of a region.
const MOST: usize = 2000;

impl Region {
    /// It as bytes: regions with the same ones are the same code.
    pub fn key(&self) -> Vec<u8> {
        let mut key = Vec::with_capacity(self.steps.len() * 56);
        for step in &self.steps {
            key.extend_from_slice(&step.from.to_le_bytes());
            key.extend_from_slice(&step.leave.to_le_bytes());
            key.extend(step.op.words().into_iter().flat_map(u64::to_le_bytes));
        }
        key
    }

    /// The loop that starts at `start`, if there is one that code can go round in.
    fn of(program: &Program, start: usize) -> Option<Self> {
        let mut found: BTreeMap<usize, Vec<Step>> = BTreeMap::new();
        let mut before: FastMap<usize, Vec<usize>> = FastMap::default();
        let mut next = vec![start];
        while let Some(pc) = next.pop() {
            if found.contains_key(&pc) {
                continue;
            }
            let Some(steps) = steps(program, pc, start, &mut Vec::new()) else { continue };
            for to in after(&steps, pc, start) {
                before.entry(to).or_default().push(pc);
                next.push(to);
            }
            found.insert(pc, steps);
            if found.len() > MOST {
                return None;
            }
        }
        // Only what leads back to the start.
        let mut kept = BTreeSet::new();
        let mut next = before.get(&start)?.clone();
        while let Some(pc) = next.pop() {
            if kept.insert(pc) {
                next.extend(before.get(&pc).into_iter().flatten());
            }
        }
        Self::laid_out(program, &kept, start)
    }

    /// The region of the instructions at `kept`.
    fn laid_out(program: &Program, kept: &BTreeSet<usize>, start: usize) -> Option<Self> {
        let mut all: Vec<Step> = Vec::new();
        let mut places = BTreeMap::new();
        let mut globals = Vec::new();
        for &pc in kept {
            let from = place(pc, start);
            places.insert(from, all.len() as u32);
            all.extend(steps(program, pc, start, &mut globals)?);
            if !all.last()?.op.ends() && !kept.contains(&(pc + 1)) {
                all.push(Step { from, leave: from + 1, op: Op::Jump { to: from + 1 } });
            }
        }
        let steps = all;
        let mut targets: BTreeSet<i32> = steps.iter().flat_map(|step| step.op.targets()).collect();
        targets.insert(0);
        let labels = targets.into_iter().filter_map(|to| Some((to, *places.get(&to)?))).collect();
        let slots = steps.iter().flat_map(|step| step.op.sources().chain(step.op.dst())).max().map_or(0, |slot| u32::from(slot) + 1);
        Some(Self { steps, labels, slots, globals })
    }
}

/// `pc` as a place: code is much shorter than an `i32` counts.
fn place(pc: usize, start: usize) -> i32 {
    (pc as isize - start as isize) as i32
}

/// The instructions that may run after the one at `pc`, whose steps are `steps`.
fn after(steps: &[Step], pc: usize, start: usize) -> Vec<usize> {
    let mut all: Vec<usize> = steps.iter().flat_map(|step| step.op.targets()).map(|to| start.wrapping_add_signed(to as isize)).collect();
    if steps.last().is_some_and(|step| !step.op.ends()) {
        all.push(pc + 1);
    }
    all
}

/// The instruction at `pc` as steps of the region from `start`; `None` for one that compiled
/// code leaves to the interpreter. The module's variables it uses are added to `globals`.
fn steps(program: &Program, pc: usize, start: usize, globals: &mut Vec<u32>) -> Option<Vec<Step>> {
    use Operand::{Int, Slot};
    use orders::{EQUAL, GREATER, LESS};
    let from = place(pc, start);
    let to = |offset: i16| place(target(pc, offset.into()), start);
    let on = from + 1;
    let arith = |op, dst, a, b| Op::Arith { op, dst, a: Slot(a), b };
    let bitwise = |op, dst, a, b| Op::Bitwise { op, dst, a: Slot(a), b: Slot(b) };
    let order = |orders, dst, a, b| Op::Order { orders, dst, a: Slot(a), b: Slot(b) };
    let unless = |orders, a, b, target| Op::JumpOrder { orders, a: Slot(a), b: Slot(b), yes: on, no: to(target) };
    let mut global = |cell| {
        let known = globals.iter().position(|&known| known == cell);
        Variable::Global(known.unwrap_or_else(|| {
            globals.push(cell);
            globals.len() - 1
        }) as u32)
    };
    // A test and a jump that are one with it stand after it as they are.
    let op = match program.insn(pc)?.plain() {
        Insn::Undef { dst } => Op::Const { dst, bits: bits::UNDEFINED },
        Insn::Null { dst } => Op::Const { dst, bits: bits::NULL },
        Insn::Bool { dst, value } => Op::Const { dst, bits: Val::bool(value).raw_bits() },
        Insn::Num { dst, value } => Op::Const { dst, bits: Val::num(*program.nums.get(value as usize)?).raw_bits() },
        Insn::Int { dst, value } => Op::Const { dst, bits: Val::int(value).raw_bits() },
        Insn::Clear { slot } => Op::Const { dst: slot, bits: bits::UNINIT },
        Insn::Move { dst, src } => Op::Move { dst, src },
        Insn::GetLocal { dst, slot } => Op::Read { dst, src: slot },
        Insn::SetLocal { slot, src } => Op::Write { first: false, dst: slot, src },
        Insn::InitLocal { slot, src } => Op::Write { first: true, dst: slot, src },
        Insn::GetCell { dst, slot } => Op::Load { dst, from: Variable::Captured(slot) },
        Insn::SetCell { slot, src } => Op::Store { first: false, to: Variable::Captured(slot), src },
        Insn::InitCell { slot, src } => Op::Store { first: true, to: Variable::Captured(slot), src },
        Insn::GetGlobal { dst, cell } => Op::Load { dst, from: global(cell) },
        Insn::SetGlobal { src, cell } => Op::Store { first: false, to: global(cell), src },
        Insn::InitGlobal { src, cell } => Op::Store { first: true, to: global(cell), src },
        Insn::Add { dst, a, b } | Insn::AddNum { dst, a, b } => arith(Arith::Add, dst, a, Slot(b)),
        Insn::Sub { dst, a, b } | Insn::SubNum { dst, a, b } => arith(Arith::Sub, dst, a, Slot(b)),
        Insn::Mul { dst, a, b } | Insn::MulNum { dst, a, b } => arith(Arith::Mul, dst, a, Slot(b)),
        Insn::Div { dst, a, b } | Insn::DivNum { dst, a, b } => arith(Arith::Div, dst, a, Slot(b)),
        Insn::Rem { dst, a, b } | Insn::RemNum { dst, a, b } => arith(Arith::Rem, dst, a, Slot(b)),
        Insn::AddImm { dst, a, imm, .. } => arith(Arith::Add, dst, a, Int(imm.into())),
        Insn::SubImm { dst, a, imm, .. } => arith(Arith::Sub, dst, a, Int(imm.into())),
        Insn::MulImm { dst, a, imm, .. } => arith(Arith::Mul, dst, a, Int(imm.into())),
        Insn::RemImm { dst, a, imm, .. } => arith(Arith::Rem, dst, a, Int(imm.into())),
        Insn::Inc { dst, src } => arith(Arith::Add, dst, src, Int(1)),
        Insn::Dec { dst, src } => arith(Arith::Sub, dst, src, Int(1)),
        Insn::Neg { dst, src } | Insn::NegNum { dst, src } => Op::Negate { dst, src },
        Insn::ToNumber { dst, src } | Insn::ToNumeric { dst, src } => Op::Number { dst, src },
        Insn::BitAnd { dst, a, b } => bitwise(Bitwise::And, dst, a, b),
        Insn::BitOr { dst, a, b } => bitwise(Bitwise::Or, dst, a, b),
        Insn::BitXor { dst, a, b } => bitwise(Bitwise::Xor, dst, a, b),
        Insn::Shl { dst, a, b } => bitwise(Bitwise::Shl, dst, a, b),
        Insn::Shr { dst, a, b } => bitwise(Bitwise::Shr, dst, a, b),
        Insn::UShr { dst, a, b } => bitwise(Bitwise::UShr, dst, a, b),
        Insn::BitNot { dst, src } => Op::Bitwise { op: Bitwise::Xor, dst, a: Slot(src), b: Int(-1) },
        Insn::Less { dst, a, b } | Insn::LessNum { dst, a, b } => order(LESS, dst, a, b),
        Insn::LessEq { dst, a, b } | Insn::LessEqNum { dst, a, b } => order(LESS | EQUAL, dst, a, b),
        Insn::Greater { dst, a, b } => order(GREATER, dst, a, b),
        Insn::GreaterEq { dst, a, b } => order(GREATER | EQUAL, dst, a, b),
        Insn::StrictEq { dst, a, b } | Insn::LooseEq { dst, a, b } => order(EQUAL, dst, a, b),
        Insn::StrictEqImm { dst, a, imm } => Op::Order { orders: EQUAL, dst, a: Slot(a), b: Int(imm.into()) },
        Insn::Truthy { dst, src } => Op::Truthy { not: false, dst, src },
        Insn::Not { dst, src } => Op::Truthy { not: true, dst, src },
        Insn::Jump { target } => Op::Jump { to: place(target as usize, start) },
        Insn::Branch { cond, on_true, on_false } => Op::JumpTruthy { src: cond, yes: to(on_true), no: to(on_false) },
        Insn::JumpIfNotLess { a, b, target } | Insn::JumpIfNotLessNum { a, b, target } => unless(LESS, a, b, target),
        Insn::JumpIfNotGreater { a, b, target } => unless(GREATER, a, b, target),
        Insn::JumpIfNotStrictEq { a, b, target } => unless(EQUAL, a, b, target),
        Insn::JumpIfStrictEq { a, b, target } => Op::JumpOrder { orders: EQUAL, a: Slot(a), b: Slot(b), yes: to(target), no: on },
        Insn::JumpIfNotIs { value, test, target } => {
            Op::JumpOrder { orders: EQUAL, a: Slot(value), b: Int(crate::immediate::number(test)?), yes: on, no: to(target) }
        }
        Insn::JumpIfIs { value, test, target } => {
            Op::JumpOrder { orders: EQUAL, a: Slot(value), b: Int(crate::immediate::number(test)?), yes: to(target), no: on }
        }
        Insn::JumpIfOrder { test, a, imm, target } => {
            let (yes, no) = if test & order::FAILS == 0 { (to(target), on) } else { (on, to(target)) };
            let orders = test as u8 & (LESS | EQUAL | GREATER);
            Op::JumpOrder { orders, a: Slot(a), b: Int(order::constant(test, imm)), yes, no }
        }
        Insn::GuardOne { ty: Type::Number, val, on_match, on_other } => Op::JumpNumber { src: val, yes: to(on_match), no: to(on_other) },
        Insn::GuardOne { ty: Type::Value, on_match, .. } => Op::Jump { to: to(on_match) },
        Insn::AddLoop { step, reg, limit, body } | Insn::IncLoop { step, reg, limit, body } => {
            let latch = Op::JumpOrder { orders: LESS, a: Slot(reg), b: Slot(limit), yes: to(body), no: from + 2 };
            return Some(vec![
                Step { from, leave: from, op: arith(Arith::Add, reg, reg, Int(step.into())) },
                // The step is made: the `Jump` after this goes to the test.
                Step { from, leave: on, op: latch },
            ]);
        }
        _ => return None,
    };
    Some(vec![Step { from, leave: from, op }])
}

/// What compiled code works on.
#[repr(C)]
pub struct Context {
    /// The frame's slots: [Region::slots] of them at least.
    pub frame: *mut u64,
    /// The steps left, which it takes from.
    pub steps: u64,
    /// The cells of captured variables, the module's first, and how many there are.
    pub cells: *mut u64,
    pub cell_count: u64,
    /// The region's [Region::globals].
    pub globals: *const u32,
}

/// Compiled code. It gives what [leaves] or [refuels] made.
///
/// The C calling convention, which code generators and every platform have; the handlers' own
/// is not stable.
pub type Entry = unsafe extern "C" fn(*mut Context) -> u64;

/// Not a place: the code left at an instruction.
const AT: i32 = i32::MIN;

/// What compiled code gives when the interpreter goes on at `to`.
pub fn leaves(to: i32) -> u64 {
    refuels(to, AT)
}

/// What it gives when the jump at `from` to `to` found no step left.
pub fn refuels(to: i32, from: i32) -> u64 {
    u64::from(from as u32) << 32 | u64::from(to as u32)
}

/// How compiled code left, in instructions.
pub(crate) enum Left {
    At(usize),
    NoSteps { from: usize, to: usize },
}

/// A region's code.
pub struct Native {
    entry: Entry,
    /// What keeps it in memory.
    _code: Box<dyn Any + Send>,
}

impl Native {
    /// # Safety
    ///
    /// `entry` is code for the region it is given for, as [Step] and [Op] say what that does. It
    /// touches what [Context] has and nothing else, and stays while `code` does.
    pub unsafe fn new(entry: Entry, code: Box<dyn Any + Send>) -> Self {
        Self { entry, _code: code }
    }
}

/// Makes regions into code.
pub trait Compiler {
    /// `None` when it cannot: the interpreter goes on with the loop, and does not ask again.
    fn compile(&mut self, region: &Region, seen: &Seen) -> Option<Native>;
}

/// When loops are compiled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum When {
    /// Once they are hot.
    #[default]
    Hot,
    /// Within a few times round, and their code leaves as soon again: for tests, which then pass
    /// through every way in and out.
    Always,
}

/// The compiler of a [Vm], and when it is asked.
pub(crate) struct Tier {
    pub compiler: Box<dyn Compiler>,
    pub when: When,
    /// The steps that were left when a loop was last looked at.
    seen: u64,
}

impl Tier {
    pub(crate) fn new(compiler: Box<dyn Compiler>, when: When) -> Self {
        Self { compiler, when, seen: 0 }
    }
}

/// The steps that make a loop hot: about a millisecond of a small one.
const HOT: u64 = 100_000;
/// The heat of a loop that is not to be compiled, or that was.
const DECLINED: u64 = u64::MAX;
/// How often code is entered before it is asked whether it is worth it, and how many times
/// round the loop it must then have gone at each entry.
const TRIAL: u32 = 64;
const WORTH: u64 = 8;
/// The most loops of a program with code.
const LOOPS: usize = 1 << 14;

/// A loop with code.
struct Installed {
    native: Native,
    /// The instruction that `Insn::Loop` stands for.
    original: Insn,
    slots: usize,
    globals: Box<[u32]>,
    entered: Cell<u32>,
    rounds: Cell<u64>,
    /// Never given up, whatever it is worth.
    stays: bool,
    /// [Seen::again].
    again: bool,
}

/// How hot a loop is.
#[derive(Default)]
struct Heat {
    steps: u64,
    /// Whether it had code that was given up.
    again: bool,
}

/// The loops of a program that have code, and how hot others are.
#[derive(Default)]
pub(crate) struct Natives {
    installed: OnceCell<Option<Table<Installed>>>,
    heat: RefCell<FastMap<u32, Heat>>,
}

impl Natives {
    /// Runs the code of loop `at`, which starts at `pc`; `None` when it cannot.
    #[inline]
    pub(crate) fn enter(&self, code: &[Cell<Insn>], at: u32, pc: usize, frame: &mut [Val], cells: &mut [Val], steps: &mut u64) -> Option<Left> {
        let installed = self.installed.get()?.as_ref()?.get(at as usize)?;
        if frame.len() < installed.slots {
            return None;
        }
        let mut context = Context {
            frame: frame.as_mut_ptr().cast(),
            steps: *steps,
            cells: cells.as_mut_ptr().cast(),
            cell_count: cells.len() as u64,
            globals: installed.globals.as_ptr(),
        };
        // SAFETY: `Native::new`'s contract. The frame has the slots, a `Val` is a `u64`, and
        // frame and cells are borrowed for the call. Every value the code writes is a `Val`: one
        // it read, a number, or a constant of the region.
        let left = unsafe { (installed.native.entry)(&mut context) };
        installed.rounds.set(installed.rounds.get() + (*steps - context.steps));
        *steps = context.steps;
        installed.entered.set(installed.entered.get() + 1);
        if installed.entered.get() == TRIAL {
            if installed.rounds.get() < u64::from(TRIAL) * WORTH && !installed.stays {
                code[pc].set(installed.original);
                // Once more, knowing that; then no more.
                let steps = if installed.again { DECLINED } else { 0 };
                self.heat.borrow_mut().insert(pc as u32, Heat { steps, again: true });
            }
            installed.entered.set(0);
            installed.rounds.set(0);
        }
        let (to, from) = (left as u32 as i32, (left >> 32) as u32 as i32);
        let to = pc.wrapping_add_signed(to as isize);
        Some(match from {
            AT => Left::At(to),
            from => Left::NoSteps { from: pc.wrapping_add_signed(from as isize), to },
        })
    }

    fn original(&self, at: u32) -> Option<Insn> {
        Some(self.installed.get()?.as_ref()?.get(at as usize)?.original)
    }

    /// Adds `more` to the heat of the loop at `pc`: when it is to be compiled now, whether that
    /// is again.
    fn heats(&self, pc: usize, more: u64, enough: u64) -> Option<bool> {
        let mut heat = self.heat.borrow_mut();
        let heat = heat.entry(pc as u32).or_default();
        if heat.steps == DECLINED {
            return None;
        }
        heat.steps = heat.steps.saturating_add(more).min(DECLINED - 1);
        if heat.steps < enough {
            return None;
        }
        // Asked once, unless the code is given up.
        heat.steps = DECLINED;
        Some(heat.again)
    }
}

impl Program {
    /// The instruction at `pc`, also where a loop's code took its place.
    #[inline]
    pub(crate) fn insn(&self, pc: usize) -> Option<Insn> {
        self.real(self.code.get(pc)?.get())
    }

    /// [Program::insn] of a `pc` that is in the code.
    pub(crate) fn known(&self, pc: usize) -> Insn {
        self.insn(pc).expect("a loop's number is one it was given")
    }

    /// The instruction `insn` stands for.
    #[inline(always)]
    pub(crate) fn real(&self, insn: Insn) -> Option<Insn> {
        match insn {
            Insn::Loop { at } => self.natives.original(at),
            insn => Some(insn),
        }
    }

    /// How many of its loops have been given machine code.
    pub fn native_loops(&self) -> usize {
        self.natives.installed.get().and_then(Option::as_ref).map_or(0, |installed| installed.len())
    }

    /// The loops of the program's code that can be compiled, for doing so ahead of time. What of
    /// it was not read or lowered yet is not looked at.
    pub fn regions(&self) -> Vec<Region> {
        let mut starts = BTreeSet::new();
        for pc in 0..self.filled.get() {
            // The `Jump` a latch falls back on: the loop goes round by the latch.
            if pc > 0 && matches!(self.insn(pc - 1), Some(Insn::AddLoop { .. } | Insn::IncLoop { .. })) {
                continue;
            }
            let Some(steps) = steps(self, pc, pc, &mut Vec::new()) else { continue };
            starts.extend(steps.iter().flat_map(|step| step.op.targets()).filter(|&to| to <= 0).map(|to| pc.wrapping_add_signed(to as isize)));
        }
        starts.into_iter().filter_map(|start| Region::of(self, start)).collect()
    }
}

impl Vm {
    /// Has `compiler` make code of loops, or with `None` leaves all to the interpreter. Loops
    /// that have code already keep it.
    pub fn set_compiler(&mut self, compiler: Option<Box<dyn Compiler>>, when: When) {
        self.tier = compiler.map(|compiler| Tier::new(compiler, when));
    }

    /// A backward jump to `pc` has just taken more steps, of which `steps` are left: the loop
    /// there may be hot. `frame`: where the frame is in the registers.
    #[cold]
    #[inline(never)]
    pub(crate) fn warm(&mut self, program: &Program, pc: usize, frame: std::ops::Range<usize>, steps: u64) {
        let Some(tier) = &mut self.tier else { return };
        // All that was spent since, by whatever ran: a loop is met here as often as it is run.
        let left = self.heap.steps.saturating_add(steps);
        let spent = tier.seen.saturating_sub(left);
        tier.seen = left;
        let always = tier.when == When::Always;
        if matches!(program.code.get(pc).map(Cell::get), Some(Insn::Loop { .. }) | None) {
            return;
        }
        let Some(again) = program.natives.heats(pc, spent, if always { 0 } else { HOT }) else { return };
        let Some(installed) = program.natives.installed.get_or_init(|| Table::with_room(LOOPS)) else { return };
        let (Some(region), Some(original)) = (Region::of(program, pc), program.insn(pc)) else { return };
        let slots = region.slots as usize;
        let Some(values) = self.regs.get(frame).and_then(|frame| frame.get(..slots)) else { return };
        if installed.room() == 0 {
            return;
        }
        let seen = Seen { slots: values.iter().map(|value| Kind::of(value.raw_bits())).collect(), again };
        let Some(native) = tier.compiler.compile(&region, &seen) else { return };
        let at = installed.len() as u32;
        let globals = region.globals.into();
        installed.push_all(vec![Installed { native, original, slots, globals, entered: Cell::new(0), rounds: Cell::new(0), stays: always, again }]);
        program.code[pc].set(Insn::Loop { at });
    }
}
