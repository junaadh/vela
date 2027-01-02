//! Lowers verified IR into flat bytecode.
//!
//! Every IR register and every local slot gets a dense index in the function's frame:
//! `[entry params][locals][other registers][move temp]`. Block arguments become
//! sequentialized moves on the edge, so the interpreter never sees block parameters.
//! Locals that no closure captures stay in the frame; only captured locals use cells.
//!
//! A few peepholes remove instructions from typed code:
//! - constants every round of a loop reads are made once, before it, unless an instruction
//!   holds them (see [preheaders]);
//! - a read of a local known to be initialized, whose value is consumed before the next
//!   write to the local, uses the local's slot directly;
//! - an operation whose only use is the write to such a local right after it writes the
//!   local itself;
//! - a comparison, `!` or truth test that only feeds a branch is part of the branch;
//! - a `switch` on literals is one lookup (see `switch`).

use crate::{FastMap as HashMap, FastSet as HashSet};
use std::collections::hash_map::Entry;
use std::sync::Arc;
use vela_ir::{
    UnaryOp,
    Block, Case, Function, Instruction, Loc, Module, NumericOp, Op, Reg, Shown, Target, Terminator, Type,
};

use crate::cache::Chain;
use crate::heap::plans::{Does, NO_SOURCES, Source, Sources};
use crate::{Fault, RunError, atoms::AtomTable, heap::FnName, immediate, room, switch, value::{MAX_SHORT, Units}};
use crate::snapshot::{Reader, Writer, flags, insns, word};
use crate::value::{ARRAY_STRING, ATOM_NAMES, EMPTY, OBJECT_STRING, Str, TYPE_NAME_IDS, TYPE_NAMES};

/// `NewObjectProto` for an object no `new` asked for (a class's prototype).
pub(crate) const NO_CALLEE: u16 = u16::MAX;

insns! {
/// One bytecode instruction, 8 bytes: a tag byte, then operands at fixed offsets.
///
/// - Slots are frame-relative register numbers, `u16`: a frame has at most 65,536.
/// - Constants that don't fit live in `Program`'s pools: `nums` for numbers, `strs` for
///   strings, both indexed by `u32`.
/// - `Jump` holds an absolute pc (`u32`): it is every loop's back edge, and an offset
///   would put an add on the path to the next instruction. Branches and guards have no
///   room for one: they hold `i16` offsets from their own pc, and a function too large
///   for those fails to load.
/// - Variable-length operand lists live in `Program::operands`, referenced by a `u32`
///   start index. Calls and closures put what they call first: `[func, len, items...]`
///   (`Call`, `Closure`), `[callee, len, args...]` (`CallValue`), `[import, len,
///   args...]` (`HostCall`).
#[repr(u8)]
#[derive(Clone, Copy, Debug)]
pub(crate) enum Insn {
    /// Code not read yet from the embedded bytecode (see [Lazy]): running it reads the
    /// code of the function holding it over it, and runs that instead. Tag 0, so zeroed
    /// memory is code not read yet, and a base's code takes pages only as it is read.
    Undecoded {},
    Undef { dst: u16 },
    Null { dst: u16 },
    Bool { dst: u16, value: bool },
    /// `value` indexes `Program::nums`.
    Num { dst: u16, value: u32 },
    /// A number that is an `i32`, in its integer form.
    Int { dst: u16, value: i32 },
    /// `Int` that is the key of the `GetIndex` right after it: does both for an array's element.
    IntIndex { dst: u16, value: i32 },
    /// `Int` of `imm`, which the comparison after it compares `a` with and the `Branch`
    /// after that asks about: does all three when `a` is a number. `test`: which orders of
    /// `a` and `imm` pass (see [order]). Else just the `Int`, and those run as they are.
    IntTest { test: i8, dst: u16, a: u16, imm: i16 },
    /// The same before a `JumpIfNotLess` or its like.
    IntJump { test: i8, dst: u16, a: u16, imm: i16 },
    /// `dst = a + imm`, `-`, `*` and `%` as their generic forms: the right operand is a
    /// constant that only they read, so it takes no instruction and no register. `typed`:
    /// folded from the number-only form, whose operands are numbers (for the counters).
    AddImm { typed: bool, dst: u16, a: u16, imm: i16 },
    SubImm { typed: bool, dst: u16, a: u16, imm: i16 },
    MulImm { typed: bool, dst: u16, a: u16, imm: i16 },
    RemImm { typed: bool, dst: u16, a: u16, imm: i16 },
    /// A loop's latch, as Lua's `FORLOOP`: `reg += step`, then back to `body` (an offset)
    /// while `reg < limit`; else past the `Jump` after it, to the loop's exit. It stands
    /// where the latch's `add` was, before that `Jump` to the loop's `jnl` test: anything
    /// but numbers does the `add` alone and goes on to the `Jump`, and the test as it was.
    AddLoop { step: i8, reg: u16, limit: u16, body: i16 },
    /// `AddLoop` for a latch `inc reg, reg` (`i++`): `step` is 1, and anything but
    /// numbers increments as `inc` does (`ToNumeric`, so BigInts and `"5"` too).
    IncLoop { step: i8, reg: u16, limit: u16, body: i16 },
    /// `dst = a === imm`: no slow path, as `===` never converts.
    StrictEqImm { dst: u16, a: u16, imm: i16 },
    /// `text.charCodeAt(at)`, or `codePointAt` with `point`, where that is the built-in method
    /// and there is a unit; else `undefined`, and the guard after it leads to the call.
    UnitAt { point: bool, dst: u16, text: u16, at: u16 },
    /// `value` indexes `Program::strs`.
    Str { dst: u16, value: u32 },
    /// A string that fits here, zeros after it.
    ShortStr { units: [u8; MAX_SHORT], dst: u16 },
    Fn { dst: u16, func: u32 },
    Move { dst: u16, src: u16 },
    Add { dst: u16, a: u16, b: u16 },
    AddNum { dst: u16, a: u16, b: u16 },
    AddStr { dst: u16, a: u16, b: u16 },
    SubNum { dst: u16, a: u16, b: u16 },
    MulNum { dst: u16, a: u16, b: u16 },
    DivNum { dst: u16, a: u16, b: u16 },
    LessNum { dst: u16, a: u16, b: u16 },
    NegNum { dst: u16, src: u16 },
    Sub { dst: u16, a: u16, b: u16 },
    Mul { dst: u16, a: u16, b: u16 },
    Div { dst: u16, a: u16, b: u16 },
    Less { dst: u16, a: u16, b: u16 },
    /// `a > b`: `b < a`, but an object operand converts `a` first.
    Greater { dst: u16, a: u16, b: u16 },
    Neg { dst: u16, src: u16 },
    Truthy { dst: u16, src: u16 },
    LessEq { dst: u16, a: u16, b: u16 },
    /// `a >= b`: `b <= a`, converting `a` first.
    GreaterEq { dst: u16, a: u16, b: u16 },
    LessEqNum { dst: u16, a: u16, b: u16 },
    Rem { dst: u16, a: u16, b: u16 },
    RemNum { dst: u16, a: u16, b: u16 },
    StrictEq { dst: u16, a: u16, b: u16 },
    LooseEq { dst: u16, a: u16, b: u16 },
    Not { dst: u16, src: u16 },
    /// `typeof src`: one of the `TYPE_NAMES` string constants.
    TypeOf { dst: u16, src: u16 },
    Pow { dst: u16, a: u16, b: u16 },
    BitAnd { dst: u16, a: u16, b: u16 },
    BitOr { dst: u16, a: u16, b: u16 },
    BitXor { dst: u16, a: u16, b: u16 },
    Shl { dst: u16, a: u16, b: u16 },
    Shr { dst: u16, a: u16, b: u16 },
    UShr { dst: u16, a: u16, b: u16 },
    BitNot { dst: u16, src: u16 },
    /// `+src`.
    ToNumber { dst: u16, src: u16 },
    /// ToNumeric: a number or a BigInt.
    ToNumeric { dst: u16, src: u16 },
    /// `src + 1` and `src - 1` on a number or BigInt, in its type.
    Inc { dst: u16, src: u16 },
    Dec { dst: u16, src: u16 },
    /// `value` indexes `Program::bigints`.
    BigInt { dst: u16, value: u32 },
    /// Declares an uncaptured local: resets it to the TDZ marker.
    Clear { slot: u16 },
    InitLocal { slot: u16, src: u16 },
    SetLocal { slot: u16, src: u16 },
    GetLocal { dst: u16, slot: u16 },
    /// Declares a captured local: a fresh cell for this binding instance.
    NewCell { slot: u16 },
    InitCell { slot: u16, src: u16 },
    SetCell { slot: u16, src: u16 },
    GetCell { dst: u16, slot: u16 },
    /// A `GetCell` with another right after it, which stays as it is, as with `GetPropGet`
    /// (see `fused_cells`).
    GetCellGet { dst: u16, slot: u16 },
    /// The same with an `Inc` of `dst` after it and a `SetCell` that puts it back: `x++`.
    GetCellInc { dst: u16, slot: u16 },
    /// Module globals are the first `Program::globals` cells of the heap.
    InitGlobal { src: u16, cell: u32 },
    SetGlobal { src: u16, cell: u32 },
    GetGlobal { dst: u16, cell: u32 },
    /// A `GetGlobal` with a `GetIndex` under it right after, which stays as it is, as with
    /// `GetPropGet`: the handler does both when the global is a symbol (see `fused_globals`).
    GetGlobalIndex { dst: u16, cell: u32 },
    /// The same with a `GetProp` of it.
    GetGlobalProp { dst: u16, cell: u32 },
    /// `caps`: `[func, len, slots...]`, each slot holding a cell the closure captures.
    Closure { dst: u16, caps: u32 },
    /// `args`: `[func, len, slots...]`.
    Call { dst: u16, args: u32 },
    /// `args`: `[callee slot, len, slots...]`.
    CallValue { dst: u16, args: u32 },
    /// `args`: `[import, len, slots...]`.
    HostCall { dst: u16, args: u32 },
    Jump { target: u32 },
    Branch { cond: u16, on_true: i16, on_false: i16 },
    /// Fused `js_less` + `branch`: jumps when `a < b` is false, falls through otherwise.
    JumpIfNotLess { a: u16, b: u16, target: i16 },
    /// Fused `js_greater` + `branch`: jumps when `a > b` is false.
    JumpIfNotGreater { a: u16, b: u16, target: i16 },
    /// Fused `number_less` + `branch`.
    JumpIfNotLessNum { a: u16, b: u16, target: i16 },
    /// Fused `strict_eq` + `branch`: jumps when `a === b` is false.
    JumpIfNotStrictEq { a: u16, b: u16, target: i16 },
    /// The same for the other layout: jumps when `a === b` is true.
    JumpIfStrictEq { a: u16, b: u16, target: i16 },
    /// Jumps when `value` is not what `test` (see `immediate`) says: a fused comparison
    /// with a constant, or of `typeof`.
    JumpIfNotIs { value: u16, test: u16, target: i16 },
    /// The same for the other layout: jumps when it is.
    JumpIfIs { value: u16, test: u16, target: i16 },
    /// Jumps on how the number `a` compares with a constant, `imm`: `test` has the orders that
    /// jump, or with `order::FAILS` those that do not; with `order::PAGES` the constant is
    /// `imm * 256`.
    JumpIfOrder { test: i8, a: u16, imm: i16, target: i16 },
    /// To where `table` (see `switch`) says for the value of `src`.
    Switch { src: u16, table: u32 },
    /// A type guard on one value. A guard on several values is a chain of these, each
    /// falling through to the next on a match.
    GuardOne { ty: Type, val: u16, on_match: i16, on_other: i16 },
    Return { src: u16 },
    /// `return` of a constant.
    ReturnIs { value: Plain },
    /// Pushes a `try` handler: a `throw` until the matching `TryExit` stores the value in
    /// `slot` of this frame and continues at pc `target`. `passes`: which throws it on.
    TryEnter { passes: bool, slot: u16, target: u32 },
    /// Pops `count` `try` handlers.
    TryExit { count: u16 },
    Throw { src: u16 },
    /// `{}`.
    NewObject { dst: u16 },
    /// `sites[site].obj`'s property `sites[site].atom`.
    GetProp { dst: u16, site: u32 },
    /// A `GetProp` with another right after it, which stays as it is: the handler does both
    /// when both are own properties where their caches say, and only this one otherwise (see
    /// `fused_gets`). To everything but the handlers it is a `GetProp` ([Insn::plain]).
    GetPropGet { dst: u16, site: u32 },
    /// The same with a `Branch` on `dst` after it.
    GetPropBranch { dst: u16, site: u32 },
    /// Sets `sites[site].obj`'s property `sites[site].atom` to `src`.
    SetProp { src: u16, site: u32 },
    /// Defines `sites[site].obj`'s property `sites[site].atom` as `src`, a data property
    /// with every attribute (an object literal's).
    DefineProp { src: u16, site: u32 },
    GetIndex { dst: u16, obj: u16, key: u16 },
    SetIndex { obj: u16, key: u16, src: u16 },
    /// `obj.#x`, `obj.#x = src` and a private field added to `obj`; `key` holds the
    /// private name's symbol. See `Heap::private_ic`.
    PrivateGet { dst: u16, obj: u16, key: u16 },
    PrivateSet { obj: u16, key: u16, src: u16 },
    PrivateAdd { obj: u16, key: u16, src: u16 },
    /// Whether `for...in` still visits the current key. `args`: `[obj, key, deletions]`.
    ForInStill { dst: u16, args: u32 },
    /// A `for...of` over a `Set`'s or `Map`'s store: where it goes on after the next entry
    /// from `at`, or `undefined`.
    WalkNext { dst: u16, store: u16, at: u16 },
    /// What that entry gives it. `args`: `[store, next, pair]` (see `Heap::walked_item`).
    WalkItem { dst: u16, args: u32 },
    /// What `for...of` over `src` calls by itself for an iterator (see `Heap::iterator_method`).
    IteratorMethod { dst: u16, src: u16 },
    /// The object of a call of generator function `callee`.
    NewGenerator { dst: u16, callee: u16 },
    /// Before `for...of`'s `const r = next.call(iterator); if (r.done) break; r.value`: does
    /// all of it for a generator, which then makes no `r`.
    StepNext { iterator: u16, next: u16 },
    /// Fails when `result`, what an iterator's `next` gave, is no object.
    StepResult { result: u16 },
    /// `{ value: src, done: true }`.
    LastResult { dst: u16, src: u16 },
    /// `key in obj`.
    HasProp { dst: u16, key: u16, obj: u16 },
    /// Whether a `with`'s object is asked for the site's name.
    WithHas { dst: u16, site: u32 },
    /// `items`: `[len, slots...]`.
    NewArray { dst: u16, items: u32 },
    /// `args`: `[site, len, slots...]`; the site names the object and the method.
    CallMethod { dst: u16, args: u32 },
    /// A name nothing declares. `args`: `[site, callee, len, slots...]`: the global object's
    /// property by the site's cache, else what `callee` returns for the arguments.
    GetFree { dst: u16, args: u32 },
    /// Writes the last argument there.
    SetFree { dst: u16, args: u32 },
    IterLen { dst: u16, src: u16 },
    /// A pass of a `for...of` over an array, `key` counting: the element there goes to `dst`,
    /// `key` moves on, and it goes on three instructions later. The next instruction leaves
    /// the loop, when `key` is past the end. The one after does the pass in steps, for
    /// everything else.
    ArrayNext { dst: u16, obj: u16, key: u16 },
    /// `stores`: at a function's entry, how many instructions store parameters and new values
    /// into `dst` before `return undefined`, when that is all the function does (see
    /// `initializer`); `NO_INIT` otherwise. They start after `skip` others, which only make
    /// an object of `this`. A fused `new` runs such a constructor without a frame.
    This { stores: i8, dst: u16, skip: u16 },
    /// The function being called (see `Op::Callee`).
    Callee { dst: u16 },
    /// Suspends the running generator, handing over `src`; `dst` gets the value sent
    /// when it resumes.
    Suspend { dst: u16, src: u16 },
    /// Plain `yield src` in a sync generator: drains into the active sink array if armed,
    /// else wraps `src` in `{ value, done: false }` and suspends.
    Yield { dst: u16, src: u16 },
    /// How the last `Suspend` was resumed (`Op::ResumeMode`).
    ResumeMode { dst: u16 },
    /// `args`: `[generator, value, mode]` slots.
    Resume { dst: u16, args: u32 },
    Stack { dst: u16 },
    /// `args`: `[native, len, slots...]`, `native` indexing `native::NATIVES`.
    Native { dst: u16, args: u32 },
    /// A `Native` that asks whether a value is read by index (`arrayIterates`, `arraySpreads`,
    /// `readsByIndex`), with the `Branch` on it when that comes right after.
    ArrayIs { dst: u16, args: u32 },
    /// `args`: `[step, len, slots...]`, `step` an [vela_ir::AsyncOp].
    AsyncStep { dst: u16, args: u32 },
    /// `callee`: the function `new` calls, checked first; `NO_CALLEE` for none.
    /// `fused`: `callee` given, and the next two instructions are its `CallThis` on `dst`
    /// and the `ConstructResult` of that call (see `fused_news`): a constructor that only
    /// stores its parameters may then run without a frame.
    NewObjectProto { fused: bool, dst: u16, proto: u16, callee: u16 },
    MakeClass { dst: u16, ctor: u16 },
    /// `args`: `[callee slot, this slot, len, slots...]`.
    CallThis { dst: u16, args: u32 },
    ConstructResult { dst: u16, value: u16, obj: u16 },
    InstanceOf { dst: u16, value: u16, class: u16 },
    /// `args`: `[target slot, src slot, count, atoms...]`.
    CopyProps { dst: u16, args: u32 },
    ArrayPush { dst: u16, array: u16, value: u16 },
    ArrayExtend { dst: u16, array: u16, src: u16 },
    /// `args`: `[callee slot, this slot, array slot, 0]`: the trailing empty argument
    /// list is what `enter` binds before the array's elements are copied in.
    CallSpread { dst: u16, args: u32 },
    /// The next call is `super(...)`'s.
    ArmSuper {},
    /// `[callee, this, given]`: passes on the arguments the function was called with (see
    /// `FuncInfo::forwarding`).
    CallForward { dst: u16, args: u32 },
    /// `args`: `[site, array slot, 0]`.
    CallMethodSpread { dst: u16, args: u32 },
    /// `args`: `[len, slots...]`.
    Intrinsics { dst: u16, args: u32 },
    /// Where `array.forEach(f)` and its kin ([crate::heap::direct::Each], by `kind`) go on
    /// when `f` returns: its result taken, `f` entered for the next element, or the loop's
    /// frame returns. Only in a program's trampoline (see `Program::each_pc`).
    EachNext { kind: u16 },
    /// Finishes `new Promise(executor)`: pops its catch handler on normal return, or
    /// rejects the promise with the caught error if still unsettled.
    PromiseDone { caught: bool },
    /// Stands for the instruction at a loop's start once the loop has machine code: runs that
    /// (see [crate::tier]). Only a running program has it; [crate::Program::insn] gives what it
    /// stands for.
    Loop { at: u32 },
}
}

impl Insn {
    /// The instruction without what the one after it adds: what it does by itself.
    #[inline(always)]
    pub(crate) fn plain(self) -> Insn {
        match self {
            Insn::GetPropGet { dst, site } | Insn::GetPropBranch { dst, site } => Insn::GetProp { dst, site },
            Insn::GetCellGet { dst, slot } | Insn::GetCellInc { dst, slot } => Insn::GetCell { dst, slot },
            Insn::GetGlobalIndex { dst, cell } | Insn::GetGlobalProp { dst, cell } => Insn::GetGlobal { dst, cell },
            Insn::IntIndex { dst, value } => Insn::Int { dst, value },
            Insn::ArrayIs { dst, args } => Insn::Native { dst, args },
            Insn::IntTest { dst, imm, .. } | Insn::IntJump { dst, imm, .. } => Insn::Int { dst, value: imm.into() },
            other => other,
        }
    }

    /// The operator, destination and operands of `**`, a bitwise operator, or `~` (whose
    /// `b` is unused).
    #[inline(always)]
    pub(crate) fn numeric(self) -> Option<(NumericOp, u16, u16, u16)> {
        Some(match self {
            Insn::Pow { dst, a, b } => (NumericOp::Pow, dst, a, b),
            Insn::BitAnd { dst, a, b } => (NumericOp::BitAnd, dst, a, b),
            Insn::BitOr { dst, a, b } => (NumericOp::BitOr, dst, a, b),
            Insn::BitXor { dst, a, b } => (NumericOp::BitXor, dst, a, b),
            Insn::Shl { dst, a, b } => (NumericOp::Shl, dst, a, b),
            Insn::Shr { dst, a, b } => (NumericOp::Shr, dst, a, b),
            Insn::UShr { dst, a, b } => (NumericOp::UShr, dst, a, b),
            // `~a` is `a ^ -1`; the slow paths use that, with `a` twice.
            Insn::BitNot { dst, src } => (NumericOp::BitXor, dst, src, src),
            _ => return None,
        })
    }
}

/// The pc `offset` instructions from `pc`. A target before the start of the code wraps
/// to a huge pc, which the interpreters reject like any other pc past the end.
#[inline(always)]
pub(crate) fn target(pc: usize, offset: i32) -> usize {
    pc.wrapping_add_signed(offset as isize)
}

impl Insn {
    /// The variant's number : the first byte of the instruction
    #[inline(always)]
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) const fn tag(&self) -> u8 {
        // SAFETY: `#[repr(u8)]` puts the discriminant in the first byte of every `Insn`
        unsafe { *(self as *const Insn as *const u8) }
    }

    /// The register this instruction writes, if any. `InitCell` and `SetCell` write
    /// the cell on the heap, not the register that holds it.
    pub(crate) fn dst(&self) -> Option<u16> {
        use Insn::*;
        match *self {
            Undef { dst }
            | Null { dst }
            | Bool { dst, .. }
            | Num { dst, .. }
            | Int { dst, .. }
            | IntTest { dst, .. }
            | IntIndex { dst, .. }
            | IntJump { dst, .. }
            | AddImm { dst, .. }
            | UnitAt { dst, .. }
            | SubImm { dst, .. }
            | MulImm { dst, .. }
            | RemImm { dst, .. }
            | StrictEqImm { dst, .. }
            | AddLoop { reg: dst, .. }
            | IncLoop { reg: dst, .. }
            | Str { dst, .. }
            | ShortStr { dst, .. }
            | Fn { dst, .. }
            | Move { dst, .. }
            | Add { dst, .. }
            | AddNum { dst, .. }
            | AddStr { dst, .. }
            | SubNum { dst, .. }
            | MulNum { dst, .. }
            | DivNum { dst, .. }
            | LessNum { dst, .. }
            | NegNum { dst, .. }
            | Sub { dst, .. }
            | Mul { dst, .. }
            | Div { dst, .. }
            | Less { dst, .. }
            | Greater { dst, .. }
            | Neg { dst, .. }
            | Truthy { dst, .. }
            | LessEq { dst, .. }
            | GreaterEq { dst, .. }
            | LessEqNum { dst, .. }
            | Rem { dst, .. }
            | RemNum { dst, .. }
            | StrictEq { dst, .. }
            | LooseEq { dst, .. }
            | Not { dst, .. }
            | TypeOf { dst, .. }
            | Pow { dst, .. }
            | BitAnd { dst, .. }
            | BitOr { dst, .. }
            | BitXor { dst, .. }
            | Shl { dst, .. }
            | Shr { dst, .. }
            | UShr { dst, .. }
            | BitNot { dst, .. }
            | ToNumber { dst, .. }
            | ToNumeric { dst, .. }
            | Inc { dst, .. }
            | Dec { dst, .. }
            | BigInt { dst, .. }
            | GetLocal { dst, .. }
            | GetCell { dst, .. }
            | GetCellGet { dst, .. }
            | GetCellInc { dst, .. }
            | GetGlobal { dst, .. }
            | GetGlobalIndex { dst, .. }
            | GetGlobalProp { dst, .. }
            | Closure { dst, .. }
            | Call { dst, .. }
            | CallValue { dst, .. }
            | HostCall { dst, .. }
            | NewObject { dst }
            | GetProp { dst, .. }
            | GetPropGet { dst, .. }
            | GetPropBranch { dst, .. }
            | GetIndex { dst, .. }
            | PrivateGet { dst, .. }
            | ForInStill { dst, .. }
            | WalkNext { dst, .. }
            | IteratorMethod { dst, .. }
            | WalkItem { dst, .. }
            | NewGenerator { dst, .. }
            | LastResult { dst, .. }
            | HasProp { dst, .. }
            | WithHas { dst, .. }
            | NewArray { dst, .. }
            | CallMethod { dst, .. }
            | GetFree { dst, .. }
            | SetFree { dst, .. }
            | IterLen { dst, .. }
            | ArrayNext { dst, .. }
            | This { dst, .. }
            | Callee { dst }
            | Suspend { dst, .. }
            | Yield { dst, .. }
            | ResumeMode { dst }
            | Resume { dst, .. }
            | Stack { dst }
            | Native { dst, .. }
            | ArrayIs { dst, .. }
            | AsyncStep { dst, .. }
            | NewObjectProto { dst, .. }
            | MakeClass { dst, .. }
            | CallThis { dst, .. }
            | ConstructResult { dst, .. }
            | InstanceOf { dst, .. }
            | CopyProps { dst, .. }
            | ArrayPush { dst, .. }
            | ArrayExtend { dst, .. }
            | CallSpread { dst, .. }
            | CallForward { dst, .. }
            | CallMethodSpread { dst, .. }
            | Intrinsics { dst, .. } => Some(dst),
            Clear { slot } | NewCell { slot } | InitLocal { slot, .. } | SetLocal { slot, .. } => {
                Some(slot)
            }
            InitCell { .. }
            | SetCell { .. }
            | InitGlobal { .. }
            | SetGlobal { .. }
            | Jump { .. }
            | Branch { .. }
            | JumpIfNotLess { .. }
            | JumpIfNotGreater { .. }
            | JumpIfNotLessNum { .. }
            | JumpIfNotStrictEq { .. }
            | JumpIfStrictEq { .. }
            | JumpIfNotIs { .. }
            | JumpIfIs { .. }
            | JumpIfOrder { .. }
            | Switch { .. }
            | GuardOne { .. }
            | Return { .. }
            | ReturnIs { .. }
            | TryEnter { .. }
            | TryExit { .. }
            | ArmSuper {}
            | Throw { .. }
            | SetProp { .. }
            | DefineProp { .. }
            | SetIndex { .. }
            | PrivateSet { .. }
            | PrivateAdd { .. }
            | Undecoded {}
            | EachNext { .. }
            | StepNext { .. }
            | StepResult { .. }
            | PromiseDone { .. }
            | Loop { .. } => None,
        }
    }
}

// The point of the encoding (ledger §12): 8 bytes, half a 16-byte `Val`.
const _: () = assert!(std::mem::size_of::<Insn>() == 8);

/// A constant without data of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Plain {
    Undefined,
    Null,
    False,
    True,
}

impl Plain {
    fn of(op: &Op) -> Option<Self> {
        Some(match op {
            Op::Undefined => Self::Undefined,
            Op::Null => Self::Null,
            Op::ConstBoolean(false) => Self::False,
            Op::ConstBoolean(true) => Self::True,
            _ => return None,
        })
    }

    #[inline(always)]
    pub(crate) fn val(self) -> crate::value::Val {
        use crate::value::Val;
        match self {
            Self::Undefined => Val::UNDEFINED,
            Self::Null => Val::NULL,
            Self::False => Val::bool(false),
            Self::True => Val::TRUE,
        }
    }
}

/// A named property access: the object's register, the interned name, and the inline
/// cache. The program's copy has an empty cache; each call works on a copy in the `Vm`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Site {
    pub new_prototype: bool,
    pub obj: u16,
    pub atom: u32,
    pub ic: crate::heap::Ic,
}

/// 32 bytes, as a call reads it by index and half a cache line holds it.
#[derive(Clone, Copy)]
pub(crate) struct FuncInfo {
    pub entry: u32,
    pub locals: u32,
    /// Slots after the parameters a call clears: the locals, and all of a frame that can be
    /// suspended, which would keep what earlier calls left there as long as it waits.
    pub cleared: u32,
    pub captures: u32,
    pub params: u32,
    /// The last parameter collects the remaining arguments into an array.
    pub rest: bool,
    /// Or says how many arguments there are, and no array is made.
    pub counting: bool,
    /// Total frame slots, including the move temp.
    pub frame: u32,
    /// It reads its callee (`Insn::Callee`): calls set `Vm::callee` for it.
    pub callee: bool,
    /// The captured cell that holds a derived constructor's parent ([Self::parent_cell]),
    /// or [Self::NO_PARENT].
    parent: u16,
    /// How many of the captured variables, from the first, nothing writes ([vela_ir::Function::fixed]).
    pub fixed: u16,
    /// A default constructor that only calls its parent. The arguments wait where its frame
    /// ends, which is where the parent's go, and its parameter says how many: no array of
    /// them is made.
    pub forwarding: bool,
}

const _: () = assert!(size_of::<FuncInfo>() == 32);

impl FuncInfo {
    const NO_PARENT: u16 = u16::MAX;

    fn parent(function: &Function) -> u16 {
        function.parent_cell.map_or(Self::NO_PARENT, |cell| cell as u16)
    }

    /// Only as many as can be said: of the rest it is not known.
    fn fixed(function: &Function) -> u16 {
        function.fixed.min(u16::MAX.into()) as u16
    }

    /// The captured cell that holds a derived constructor's parent, when it captured one.
    pub(crate) fn parent_cell(&self) -> Option<u32> {
        (self.parent != Self::NO_PARENT).then_some(self.parent.into())
    }

    /// Has a call clear all the function's variables.
    pub(crate) fn clear_variables(&mut self) {
        self.cleared = self.cleared.max(self.locals);
    }

    /// The `entry` of a function whose code comes when it is first called (see
    /// [crate::late]).
    pub(crate) const LATER: u32 = u32::MAX;

    /// One left for later. Its `callee` has calls take the path that looks for that.
    fn later(function: &Function) -> Self {
        Self { entry: Self::LATER, locals: 0, cleared: 0, captures: function.captures, params: 0, rest: false, counting: false, frame: 0, callee: true, parent: Self::parent(function), fixed: Self::fixed(function), forwarding: function.forwarding }
    }
}

#[derive(Clone)]
pub(crate) struct Lowered {
    pub code: Vec<Insn>,
    pub operands: Vec<u32>,
    /// Number constants, indexed by `Insn::Num`.
    pub nums: Vec<f64>,
    /// BigInt literals.
    pub bigints: Vec<num_bigint::BigInt>,
    /// String constants (ranges of `pool`), indexed by `Insn::Str`: `""` first
    /// ([`EMPTY`]), then `TYPE_NAMES` ([`TYPE_NAME_IDS`]).
    pub strs: Vec<Str>,
    /// Those added since `fresh` or `get`, by their units.
    pub str_ids: crate::FastMap<Box<[u16]>, u32>,
    pub funcs: Vec<FuncInfo>,
    /// Per function: what JavaScript sees of it as a value.
    pub meta: Vec<crate::heap::FnMeta>,
    pub names: crate::names::Names,
    pub pool: Vec<u16>,
    pub imports: Vec<(String, String)>,
    /// How many module globals the code uses.
    pub globals: u32,
    /// Interned property names: `ATOM_NAMES` first, then every name the code uses.
    pub atoms: AtomTable,
    /// Named property accesses, indexed by `Insn::GetProp` and `Insn::SetProp`.
    pub sites: Vec<Site>,
    /// How many of them are the base's (see `Program::prelude_sites`).
    pub prelude_sites: usize,
    pub debug: DebugInfo,
    /// For a base read from bytes: the code and debug tables still to read. Its
    /// functions' code is [Insn::Undecoded] until they first run, and `debug` holds only
    /// what was lowered onto it.
    pub lazy: Option<Lazy>,
}

/// Instructions a program lowered onto a base read from bytes has room for without moving
/// the base's code (which would make all its pages used).
///
/// WebAssembly takes all of what is set aside: a little, and a large program moves the code.
const CODE_ROOM: usize = if cfg!(target_family = "wasm") { 1 << 14 } else { 1 << 22 };

/// Entries a table of a base read from bytes has room for, for a small program.
const ROOM: usize = 1 << 12;

/// Stands for the length of a source text that the reader has: which one and its length follow.
const KNOWN_TEXT: u32 = u32::MAX;

/// What a base read from bytes ([crate::Base::from_bytes]) reads only when it is needed:
/// a function's code when the function first runs, the debug tables when a trace or an
/// error's position needs them. Most of the prelude never runs in a given program.
#[derive(Clone)]
pub(crate) struct Lazy {
    /// The functions' code, as [Lowered::put] wrote it.
    pub code: &'static [u8],
    /// Per function of the base: where its code starts in `code`.
    pub code_at: Box<[u32]>,
    /// How many instructions and functions are the base's.
    pub code_len: u32,
    pub functions: u32,
    /// Its debug tables, as [Lowered::put] wrote them.
    pub debug: &'static [u8],
}

impl Lazy {
    /// Function `func`'s code: `count` instructions, each given to `put`.
    pub(crate) fn read_code(&self, func: usize, count: usize, mut put: impl FnMut(Insn)) -> Option<()> {
        let start = *self.code_at.get(func)? as usize;
        let mut input = Reader { input: self.code.get(start..)? };
        for _ in 0..count {
            match Insn::get(&mut input)? {
                // Never written: only a read base makes them.
                Insn::Undecoded {} => return None,
                insn => put(insn),
            }
        }
        Some(())
    }

    /// The base's debug tables.
    pub(crate) fn read_debug(&self) -> Option<DebugInfo> {
        let input = &mut Reader { input: self.debug };
        let locs = Locs::read(input)?;
        let starts = input.u32s(0)?;
        let mut debug = DebugInfo { locs, starts, ..DebugInfo::default() };
        input.list(|input| {
            let label = input.string()?.into();
            let file = input.string()?;
            let shown = match input.u16()? {
                n if n == Shown::Place as u16 => Shown::Place,
                n if n == Shown::Eval as u16 => Shown::Eval,
                n if n == Shown::BuiltIn as u16 => Shown::BuiltIn,
                n if n == Shown::Native as u16 => Shown::Native,
                n if n == Shown::Next as u16 => Shown::Next,
                _ => Shown::Helper,
            };
            debug.label(label, &file, shown);
            Some(())
        })?;
        debug.names = input.list(|input| Some(input.string()?.into()))?;
        Some(debug)
    }

    /// Debug tables for the base that say nothing (its own did not read): the right size,
    /// so what was lowered after it still finds its own.
    pub(crate) fn blank_debug(&self, funcs: &[std::cell::Cell<FuncInfo>]) -> DebugInfo {
        let functions = self.functions as usize;
        DebugInfo {
            locs: Locs { len: self.code_len, ..Locs::default() },
            starts: funcs.iter().take(functions).map(|info| info.get().entry).collect(),
            labels: vec![(Box::from(""), Arc::from(""), Shown::Helper); functions],
            names: vec![Box::default(); functions],
            globals: Vec::new(),
            derived: Vec::new(),
        }
    }
}

/// Where bytecode came from, for stack traces. Never read while code runs normally.
#[derive(Clone, Default)]
pub(crate) struct DebugInfo {
    pub locs: Locs,
    /// Per function, in code order: where its code starts.
    pub starts: Vec<u32>,
    /// Per function: the name traces show, its file (empty for the library's), and what
    /// traces show of it.
    pub labels: Vec<(Box<str>, Arc<str>, Shown)>,
    /// Per function: its local slots' source names (empty when unnamed), a `NUL` after each.
    pub names: Vec<Box<str>>,
    /// The globals functions read: where the function starts, the global, its name there.
    /// In code order.
    pub globals: Vec<(u32, u32, Box<str>)>,
    /// Where a function starts and the frame slot of its `this`, when `super()` sets it.
    /// In code order.
    pub derived: Vec<(u32, u32)>,
}

/// The source location of each instruction. Neighbours mostly share one: a run. One run
/// in `SPAN` is a mark, and the others take a few bytes each, for how far they are from
/// the run before.
#[derive(Clone, Default)]
pub(crate) struct Locs {
    marks: Vec<Mark>,
    /// The runs after each mark: see [Locs::push].
    runs: Writer,
    /// The last run's first instruction and location, and how many runs after a mark it is.
    last: (u32, Loc),
    since: u32,
    /// How many instructions there are.
    len: u32,
}

#[derive(Clone, Copy)]
struct Mark {
    /// The run's first instruction, and the location from there.
    start: u32,
    loc: Loc,
    /// Where in `Locs::runs` the runs after it are.
    at: u32,
}

impl Locs {
    const SPAN: u32 = 64;

    /// The next instruction's location.
    fn push(&mut self, loc: Loc) {
        // Near zero, whichever way it went, is a small number.
        let moved = |from: u32, to: u32| {
            let by = to.wrapping_sub(from) as i32;
            (by << 1 ^ by >> 31) as u32
        };
        let (start, from) = self.last;
        if self.marks.is_empty() || self.since + 1 == Self::SPAN && from != loc {
            self.marks.push(Mark { start: self.len, loc, at: self.runs.out.len() as u32 });
            (self.last, self.since) = ((self.len, loc), 0);
        } else if from != loc {
            self.runs.short(self.len - start);
            self.runs.short(moved(from.line, loc.line));
            self.runs.short(moved(from.column, loc.column));
            self.runs.short(loc.len);
            (self.last, self.since) = ((self.len, loc), self.since + 1);
        }
        self.len += 1;
    }

    /// The run after the one at `start` with location `from`.
    fn next(input: &mut Reader<'_>, start: u32, from: Loc) -> Option<(u32, Loc)> {
        let moved = |from: u32, by: u32| from.wrapping_add(by >> 1 ^ (by & 1).wrapping_neg());
        let start = start.wrapping_add(input.short()?);
        let line = moved(from.line, input.short()?);
        let column = moved(from.column, input.short()?);
        Some((start, Loc { line, column, len: input.short()? }))
    }

    fn get(&self, pc: usize) -> Loc {
        let after = self.marks.partition_point(|mark| mark.start as usize <= pc);
        let Some(&mark) = after.checked_sub(1).filter(|_| pc < self.len as usize).and_then(|at| self.marks.get(at)) else {
            return Loc::default();
        };
        let end = self.marks.get(after).map_or(self.runs.out.len(), |next| next.at as usize);
        let mut input = Reader { input: self.runs.out.get(mark.at as usize..end).unwrap_or_default() };
        let mut run = (mark.start, mark.loc);
        while let Some(next) = Self::next(&mut input, run.0, run.1)
            && next.0 as usize <= pc
        {
            run = next;
        }
        run.1
    }

    fn append(&mut self, after: &Locs) {
        let at = self.runs.out.len() as u32;
        let moved = |mark: &Mark| Mark { start: self.len + mark.start, at: at + mark.at, ..*mark };
        self.marks.extend(after.marks.iter().map(moved));
        self.runs.out.extend_from_slice(&after.runs.out);
        if !after.marks.is_empty() {
            (self.last, self.since) = ((self.len + after.last.0, after.last.1), after.since);
        }
        self.len += after.len;
    }

    fn write(&self, out: &mut Writer) {
        let run = |out: &mut Writer, start: u32, loc: Loc| {
            [start, loc.line, loc.column, loc.len].into_iter().for_each(|n| out.u32(n));
        };
        out.len(self.marks.len());
        for mark in &self.marks {
            run(out, mark.start, mark.loc);
            out.u32(mark.at);
        }
        out.len(self.runs.out.len());
        out.out.extend_from_slice(&self.runs.out);
        run(out, self.last.0, self.last.1);
        out.u32(self.since);
        out.u32(self.len);
    }

    /// Reads what [Self::write] wrote.
    fn read(input: &mut Reader<'_>) -> Option<Self> {
        let run = |input: &mut Reader<'_>| {
            Some((input.u32()?, Loc { line: input.u32()?, column: input.u32()?, len: input.u32()? }))
        };
        let marks = input.list(|input| {
            let (start, loc) = run(input)?;
            Some(Mark { start, loc, at: input.u32()? })
        })?;
        let len = input.len()?;
        let runs = Writer { out: input.bytes(len)?.to_vec() };
        Some(Self { marks, runs, last: run(input)?, since: input.u32()?, len: input.u32()? })
    }
}

/// One line of a stack trace, with V8's structured CallSite parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackFrame {
    /// Composed head (`Object.run`, `new K`, `async B.go`, `<anonymous>`), for diagnostics.
    pub function: String,
    pub file: String,
    pub line: u32,
    pub column: u32,
    /// Characters the code covers on its line.
    pub len: u32,
    pub type_name: Option<String>,
    pub function_name: Option<String>,
    pub method_name: Option<String>,
    pub is_constructor: bool,
    pub is_async: bool,
    pub is_toplevel: bool,
    pub is_eval: bool,
}

/// Whether `name` ends with `method` (at the start or after `.`).
fn ends_with_method(name: &str, method: &str) -> bool {
    name == method
        || (name.len() > method.len()
            && name.ends_with(method)
            && name.as_bytes()[name.len() - method.len() - 1] == b'.')
}

/// Whether V8 writes the receiver before `name`: only where the two read as a property access,
/// and not when `name` says what the receiver is.
fn takes_receiver(name: &str, receiver: &str) -> bool {
    let mut chars = name.chars();
    name != receiver
        && chars.next().is_some_and(|first| matches!(first, '$' | '_') || unicode_id_start::is_id_start(first))
        && chars.all(|next| matches!(next, '$' | '\u{200c}' | '\u{200d}') || unicode_id_start::is_id_continue(next))
}

impl StackFrame {
    /// The file of a built-in's frame, as V8 writes it.
    pub(crate) const NO_FILE: &str = "<anonymous>";

    /// Composes the head before ` (place)` from structured parts (V8 `SerializeJSStackFrame`).
    pub(crate) fn format_head(
        type_name: Option<&str>,
        function_name: Option<&str>,
        method_name: Option<&str>,
        is_constructor: bool,
        is_async: bool,
        is_toplevel: bool,
    ) -> String {
        let function_name = function_name.filter(|&name| !name.is_empty() && name != "<module>");
        let method_name = method_name.filter(|name| !name.is_empty());
        let mut out = String::new();
        if is_async {
            out.push_str("async ");
        }
        if !is_toplevel && !is_constructor {
            if let Some(f) = function_name {
                if let Some(ty) = type_name.filter(|ty| takes_receiver(f, ty)) {
                    out.push_str(ty);
                    out.push('.');
                }
                out.push_str(f);
                if let Some(m) = method_name
                    && !ends_with_method(f, m)
                {
                    out.push_str(" [as ");
                    out.push_str(m);
                    out.push(']');
                }
            } else if let Some(ty) = type_name {
                out.push_str(ty);
                out.push('.');
                out.push_str(method_name.unwrap_or("<anonymous>"));
            } else if let Some(m) = method_name {
                out.push_str(m);
            }
        } else if is_constructor {
            out.push_str("new ");
            out.push_str(function_name.unwrap_or("<anonymous>"));
        } else if let Some(f) = function_name {
            out.push_str(f);
        }
        out
    }

    /// Formats one frame as V8 writes it after `at ` (`SerializeJSStackFrame`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn format_parts(
        type_name: Option<&str>,
        function_name: Option<&str>,
        method_name: Option<&str>,
        file: &str,
        line: u32,
        column: u32,
        is_constructor: bool,
        is_async: bool,
        is_toplevel: bool,
    ) -> String {
        let mut out = Self::format_head(
            type_name,
            function_name,
            method_name,
            is_constructor,
            is_async,
            is_toplevel,
        );
        let has_head = if is_async { out.len() > "async ".len() } else { !out.is_empty() };
        if line > 0 {
            if has_head {
                out.push_str(" (");
                out.push_str(file);
                out.push(':');
                out.push_str(&line.to_string());
                out.push(':');
                out.push_str(&column.to_string());
                out.push(')');
            } else {
                out.push_str(file);
                out.push(':');
                out.push_str(&line.to_string());
                out.push(':');
                out.push_str(&column.to_string());
            }
        } else if !file.is_empty() {
            if has_head {
                out.push_str(" (");
                out.push_str(file);
                out.push(')');
            } else {
                out.push_str(file);
            }
        } else if !has_head {
            out.push_str("<anonymous>");
        }
        out
    }

    /// Builds a `StackFrame` from structured parts, deriving `function` from them.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_parts(
        type_name: Option<String>,
        function_name: Option<String>,
        method_name: Option<String>,
        file: String,
        line: u32,
        column: u32,
        len: u32,
        is_constructor: bool,
        is_async: bool,
        is_toplevel: bool,
        is_eval: bool,
    ) -> Self {
        let head = Self::format_head(
            type_name.as_deref(),
            function_name.as_deref(),
            method_name.as_deref(),
            is_constructor,
            is_async,
            is_toplevel,
        );
        let function = if head.is_empty() && function_name.as_deref() == Some("<module>") {
            "<module>".to_string()
        } else if head.is_empty() {
            "<anonymous>".to_string()
        } else if is_async && head == "async " {
            "async <anonymous>".to_string()
        } else {
            head
        };
        Self {
            function,
            file,
            line,
            column,
            len,
            type_name,
            function_name,
            method_name,
            is_constructor,
            is_async,
            is_toplevel,
            is_eval,
        }
    }

    /// The frame as V8 writes it after `at `, with `file` for its file.
    pub fn describe(&self, file: &str) -> String {
        Self::format_parts(
            self.type_name.as_deref(),
            self.function_name.as_deref(),
            self.method_name.as_deref(),
            file,
            self.line,
            self.column,
            self.is_constructor,
            self.is_async,
            self.is_toplevel,
        )
    }

    /// The frames of a `stack` string as `describe` writes them, after its message;
    /// lines that are not frames end them.
    pub fn parse_stack(stack: &str) -> Vec<StackFrame> {
        let mut frames = Vec::new();
        for line in stack.lines().skip_while(|line| !line.starts_with("    at ")) {
            let Some(text) = line.strip_prefix("    at ") else { break };
            let (head, place) = match text.strip_suffix(')').and_then(|text| text.rsplit_once(" (")) {
                Some((head, place)) => (Some(head), place),
                None => match text.strip_prefix("async ") {
                    Some(place) => (Some("async "), place),
                    None => (None, text),
                },
            };
            let (file, line_no, column) = match place.rsplit_once(':').and_then(|(rest, column)| {
                let (file, line) = rest.rsplit_once(':')?;
                Some((file, line.parse::<u32>().ok()?, column.parse::<u32>().ok()?))
            }) {
                Some((file, line, column)) => (file.to_string(), line, column),
                None => (place.to_string(), 0, 0),
            };
            let (is_async, rest) = match head {
                Some(h) => match h.strip_prefix("async ") {
                    Some(r) => (true, r),
                    None => (false, h),
                },
                None => (false, ""),
            };
            let (is_constructor, function_name, is_toplevel) = if let Some(ctor) = rest.strip_prefix("new ") {
                let name = (!ctor.is_empty() && ctor != "<anonymous>").then(|| ctor.to_string());
                (true, name, false)
            } else if rest.is_empty() || rest == "<anonymous>" || rest == "<module>" {
                (false, None, true)
            } else {
                (false, Some(rest.to_string()), true)
            };
            frames.push(StackFrame::from_parts(
                None,
                function_name,
                None,
                file,
                line_no,
                column,
                0,
                is_constructor,
                is_async,
                is_toplevel,
                false,
            ));
        }
        frames
    }
}

impl DebugInfo {
    /// `self` with `after`'s tables, for the code and functions that follow its own.
    pub(crate) fn append(&mut self, after: &DebugInfo) {
        self.locs.append(&after.locs);
        self.starts.extend_from_slice(&after.starts);
        self.labels.extend(after.labels.iter().cloned());
        self.names.extend(after.names.iter().cloned());
        self.globals.extend(after.globals.iter().cloned());
        self.derived.extend_from_slice(&after.derived);
    }

    /// The next function's label and file. Neighbours share the file's name.
    fn label(&mut self, label: Box<str>, file: &str, shown: Shown) {
        let file = match self.labels.last() {
            Some((_, last, _)) if **last == *file => last.clone(),
            _ => file.into(),
        };
        let shown = if file.is_empty() && matches!(shown, Shown::Place | Shown::Eval) { Shown::Helper } else { shown };
        self.labels.push((label, file, shown));
    }

    /// Adds what traces need of `function`, whose code starts at `entry`.
    /// `slots`: where each of its locals is.
    fn function(&mut self, function: &Function, entry: u32, slots: &[u32]) {
        self.starts.push(entry);
        self.globals.extend(function.global_names.iter().map(|(slot, name)| (entry, *slot, name.as_str().into())));
        self.label(label(function), &function.file, function.shown);
        // By frame slot: the parameters, which no instruction names, are first.
        // Each is the variable it starts, if it has one.
        self.derived.extend(function.derived_this.map(|slot| (entry, slots[slot as usize])));
        let entry = &function.blocks[0];
        let named = |param: Reg| {
            let slot = entry.instructions.iter().find_map(|instruction| match instruction.op {
                Op::LocalInit(slot, value) if value == param => Some(slot),
                _ => None,
            });
            slot.and_then(|slot| function.names.get(slot as usize)).map_or("", String::as_str)
        };
        let params = entry.params.iter().flat_map(|&(param, _)| [named(param), "\0"]);
        let mut locals = vec![""; slots.len()];
        for (name, slot) in function.names.iter().zip(slots) {
            // One in its parameter's slot has its name there already.
            if let Some(at) = (*slot as usize).checked_sub(entry.params.len()) {
                locals[at] = name.as_str();
            }
        }
        self.names.push(params.chain(locals.into_iter().flat_map(|name| [name, "\0"])).collect::<String>().into());
    }

    /// Gives back what growing the tables left over: they are whole.
    pub(crate) fn shrink(&mut self) {
        self.locs.marks.shrink_to_fit();
        self.locs.runs.out.shrink_to_fit();
        self.starts.shrink_to_fit();
        self.labels.shrink_to_fit();
        self.names.shrink_to_fit();
    }

    /// The source name of local `slot` in the function holding `pc`.
    pub(crate) fn local_name(&self, pc: usize, slot: u16) -> Option<&str> {
        let func = self.starts.partition_point(|&start| start as usize <= pc);
        let name = self.names.get(func.checked_sub(1)?)?.split('\0').nth(slot as usize)?;
        (!name.is_empty()).then_some(name)
    }

    /// Whether local `slot` of the function holding `pc` is a `this` that `super()` sets.
    pub(crate) fn derived_this(&self, pc: usize, slot: u16) -> bool {
        let func = self.starts.partition_point(|&start| start as usize <= pc);
        let start = func.checked_sub(1).map(|func| self.starts[func]);
        start.is_some_and(|start| self.derived.binary_search(&(start, slot.into())).is_ok())
    }

    /// The name of global `cell` in the function at `pc`.
    pub(crate) fn global_name(&self, pc: usize, cell: u32) -> Option<&str> {
        let func = self.starts.partition_point(|&start| start as usize <= pc);
        let start = *self.starts.get(func.checked_sub(1)?)?;
        let first = self.globals.partition_point(|&(entry, ..)| entry < start);
        let read = self.globals[first..].iter().take_while(|&&(entry, ..)| entry == start);
        read.into_iter().find(|&&(_, global, _)| global == cell).map(|(.., name)| &**name)
    }

    /// What traces show of the function at `pc`, and the frame for the code there: `None`
    /// for what has none.
    pub(crate) fn frame(&self, pc: usize) -> Option<(Shown, Option<StackFrame>)> {
        let func = self.starts.partition_point(|&start| start as usize <= pc);
        let (function, file, shown) = self.labels.get(func.checked_sub(1)?)?;
        let (file, loc) = match shown {
            Shown::Place | Shown::Eval => (&**file, self.locs.get(pc)),
            Shown::BuiltIn | Shown::Next => (StackFrame::NO_FILE, Loc::default()),
            Shown::Helper | Shown::Native => return Some((*shown, None)),
        };
        let label = function.as_ref();
        // Running a module's imports is no code of the module.
        if *shown == Shown::Place && loc.line == 0 && label == "<module>" {
            return Some((Shown::Helper, None));
        }
        let (is_constructor, fn_name, is_toplevel) = if let Some(rest) = label.strip_prefix("new ") {
            let name = (!rest.is_empty() && rest != "<anonymous>").then(|| rest.to_string());
            (true, name, false)
        } else if label.is_empty() || label == "<anonymous>" {
            (false, None, true)
        } else {
            (false, Some(label.to_string()), true)
        };
        // In eval code what has no name is called that.
        let fn_name = fn_name.or_else(|| (*shown == Shown::Eval).then(|| "eval".to_string()));
        let frame = StackFrame::from_parts(
            None,
            fn_name,
            None,
            file.to_string(),
            loc.line,
            loc.column,
            loc.len,
            is_constructor,
            false,
            is_toplevel,
            *shown == Shown::Eval,
        );
        Some((*shown, Some(frame)))
    }
}

/// Where the `eval` was called whose code traces call `file`, when it has no name of its own.
pub(crate) fn eval_origin(file: &str) -> Option<&str> {
    file.strip_suffix(", <anonymous>").filter(|origin| origin.starts_with("eval at "))
}

/// What traces call a function: its display name, or its IR name without the module.
fn label(function: &Function) -> Box<str> {
    if !function.display.is_empty() {
        return function.display.as_str().into();
    }
    let name = function.name.as_str();
    name.split_once(':').map_or(name, |(_, rest)| rest).into()
}

impl Lowered {
    /// The interned id of property name `name`.
    fn atom(&mut self, name: &[u16]) -> u32 {
        self.atoms.intern(name)
    }

    fn site(&mut self, obj: u16, name: &[u16]) -> u32 {
        let atom = self.atom(name);
        self.atom_site(obj, atom, false)
    }

    fn atom_site(&mut self, obj: u16, atom: u32, new_prototype: bool) -> u32 {
        self.sites.push(Site {
            new_prototype,
            obj,
            atom,
            ic: crate::heap::Ic::EMPTY,
        });
        (self.sites.len() - 1) as u32
    }
}

impl Lowered {
    /// Writes it as snapshot bytes. Inline caches are written empty. Of a source text that is
    /// among `known`, only which one it is.
    pub(crate) fn put(&self, out: &mut Writer, known: &[&vela_ir::Packed]) {
        assert!(self.lazy.is_none(), "a base read from bytes is written after it is read whole");
        // The code, then where each function's starts in it: read one function at a time.
        assert!(
            self.funcs.first().is_none_or(|info| info.entry == 0)
                && self.funcs.windows(2).all(|pair| pair[0].entry <= pair[1].entry),
            "functions are lowered in order"
        );
        let mut code = Writer::default();
        let mut code_at = Vec::with_capacity(self.funcs.len());
        for (pc, insn) in self.code.iter().enumerate() {
            while code_at.len() < self.funcs.len() && self.funcs[code_at.len()].entry as usize == pc {
                code_at.push(code.out.len() as u32);
            }
            insn.put(&mut code);
        }
        while code_at.len() < self.funcs.len() {
            code_at.push(code.out.len() as u32);
        }
        out.len(self.code.len());
        out.len(code.out.len());
        out.out.extend_from_slice(&code.out);
        out.u32s(&code_at);
        out.u32s(&self.operands);
        out.len(self.nums.len());
        for &num in &self.nums {
            out.f64(num);
        }
        out.len(self.bigints.len());
        for bigint in &self.bigints {
            out.str(&bigint.to_str_radix(16));
        }
        out.len(self.strs.len());
        for s in &self.strs {
            out.u32(s.start);
            out.u32(s.len);
        }
        out.len(self.funcs.len());
        for f in &self.funcs {
            for value in [f.entry, f.locals, f.cleared, f.captures, f.params, f.frame] {
                out.u32(value);
            }
            out.u32(u32::from(f.fixed) << 16 | u32::from(f.parent));
            out.u8(flags(&[f.rest, f.callee, f.forwarding, f.counting]));
        }
        // Sources: each distinct text once.
        let mut texts: Vec<&vela_ir::FileText> = Vec::new();
        for meta in &self.meta {
            if let Some(source) = &meta.source
                && !texts.iter().any(|text| text.same(&source.text))
            {
                texts.push(&source.text);
            }
        }
        let known: HashMap<&[u8], usize> = known.iter().enumerate().map(|(at, text)| (text.as_bytes(), at)).collect();
        out.len(texts.len());
        for text in &texts {
            let text = text.as_bytes();
            if let Some(&at) = known.get(text) {
                out.u32(KNOWN_TEXT);
                out.len(at);
                out.len(text.len());
            } else {
                out.len(text.len());
                out.out.extend_from_slice(text);
            }
        }
        // The functions' names go in the pool.
        let mut pool = self.pool.clone();
        let mut places: HashMap<&[u16], Str> = HashMap::default();
        out.len(self.meta.len());
        for meta in &self.meta {
            let place = match &meta.name {
                FnName::Pool(place) => *place,
                FnName::Own(name) => *places.entry(name).or_insert_with(|| {
                    let start = pool.len() as u32;
                    pool.extend_from_slice(name);
                    Str { start, len: name.len() as u32 }
                }),
            };
            let source = meta.source.as_ref().map_or([0; 3], |source| {
                let text = texts.iter().position(|text| text.same(&source.text)).expect("every source text is written");
                [text as u32 + 1, source.start, source.end]
            });
            for value in [place.start, place.len, meta.length].into_iter().chain(source) {
                out.u32(value);
            }
            out.u8(flags(&[meta.constructible, meta.fresh, meta.generator, meta.is_async, meta.realm_bound, meta.sloppy]));
        }
        self.names.put(out);
        out.units(&pool);
        out.len(self.imports.len());
        for (module, export) in &self.imports {
            out.str(module);
            out.str(export);
        }
        out.u32(self.globals);
        self.atoms.put(out);
        out.len(self.sites.len());
        for site in &self.sites {
            out.u32(site.atom);
            out.u16(site.obj);
            out.bool(site.new_prototype);
        }
        // The debug tables, a section of their own: read when first needed.
        let debug = &self.debug;
        let mut tables = Writer::default();
        debug.locs.write(&mut tables);
        tables.u32s(&debug.starts);
        tables.len(debug.labels.len());
        for (label, file, shown) in &debug.labels {
            tables.str(label);
            tables.str(file);
            tables.u16(*shown as u16);
        }
        tables.len(debug.names.len());
        for names in &debug.names {
            tables.str(names);
        }
        out.len(tables.out.len());
        out.out.extend_from_slice(&tables.out);
    }

    /// Reads what [Self::put] wrote, given the same `known`.
    pub(crate) fn get(input: &mut Reader<'static>, known: &[&'static vela_ir::Packed]) -> Option<Self> {
        let code_len = input.len()?;
        let code_size = input.len()?;
        let code_bytes = input.bytes(code_size)?;
        let code_at = input.u32s(0)?;
        // With room for the program lowered onto it and for what is loaded later, so that the
        // tables are not copied then.
        let operands = input.u32s(ROOM + room::OPERANDS)?;
        let nums = input.records(ROOM + room::NUMS, |&bits| f64::from_bits(u64::from_le_bytes(bits)))?;
        let bigints = input.list(|input| num_bigint::BigInt::parse_bytes(input.string()?.as_bytes(), 16))?;
        let strs = input.records::<8, _>(ROOM, |str| Str { start: word(str, 0), len: word(str, 4) })?;
        let funcs = input.records::<29, _>(ROOM + room::FUNCS, |func| FuncInfo {
            entry: word(func, 0),
            locals: word(func, 4),
            cleared: word(func, 8),
            captures: word(func, 12),
            params: word(func, 16),
            frame: word(func, 20),
            parent: word(func, 24) as u16,
            fixed: (word(func, 24) >> 16) as u16,
            rest: func[28] & 1 != 0,
            callee: func[28] & 2 != 0,
            forwarding: func[28] & 4 != 0,
            counting: func[28] & 8 != 0,
        })?;
        // Borrowed: read as text only where a function's source is asked for.
        let texts: Vec<vela_ir::FileText> = input.list(|input| {
            match input.u32()? {
                KNOWN_TEXT => {
                    let text: &&vela_ir::Packed = known.get(input.len()?)?;
                    (text.size() == input.len()?).then_some(vela_ir::FileText::Packed(*text))
                }
                len => input.bytes(len as usize).map(vela_ir::FileText::Built),
            }
        })?;
        let meta = input.records::<25, _>(ROOM, |meta| crate::heap::FnMeta {
            name: FnName::Pool(Str { start: word(meta, 0), len: word(meta, 4) }),
            length: word(meta, 8),
            constructible: meta[24] & 1 != 0,
            fresh: meta[24] & 2 != 0,
            generator: meta[24] & 4 != 0,
            is_async: meta[24] & 8 != 0,
            realm_bound: meta[24] & 16 != 0,
            sloppy: meta[24] & 32 != 0,
            source: (word(meta, 12) as usize).checked_sub(1).and_then(|text| {
                let text = texts.get(text)?.clone();
                Some(vela_ir::SourceText { text, start: word(meta, 16), end: word(meta, 20) })
            }),
        })?;
        let names = crate::names::Names::get_from(input)?;
        let pool = input.units()?;
        let imports = input.list(|input| Some((input.string()?, input.string()?)))?;
        let globals = input.u32()?;
        let atoms = AtomTable::read(input)?;
        let sites = input.records::<7, _>(ROOM, |site| Site {
            atom: word(site, 0),
            obj: u16::from_le_bytes([site[4], site[5]]),
            new_prototype: site[6] != 0,
            ic: crate::heap::Ic::EMPTY,
        })?;
        let debug_size = input.len()?;
        let debug_bytes = input.bytes(debug_size)?;
        // Each function's code is read when it first runs: until then, `Undecoded`.
        let in_order = funcs.first().is_none_or(|info| info.entry == 0)
            && funcs.windows(2).all(|pair| pair[0].entry <= pair[1].entry)
            && funcs.last().is_none_or(|info| info.entry as usize <= code_len);
        if !in_order || code_at.len() != funcs.len() || (funcs.is_empty() && code_len > 0) {
            return None;
        }
        // Zeroed, with room for the program lowered onto it: pages it never writes stay
        // unused.
        let code = crate::table::blank_code_vec(code_len, code_len + CODE_ROOM)?;
        let lazy = Lazy {
            code: code_bytes,
            code_at: code_at.into(),
            code_len: u32::try_from(code_len).ok()?,
            functions: u32::try_from(funcs.len()).ok()?,
            debug: debug_bytes,
        };
        Some(Lowered {
            code,
            operands,
            nums,
            bigints,
            strs,
            str_ids: Default::default(),
            funcs,
            meta,
            names,
            pool,
            imports,
            globals,
            atoms,
            prelude_sites: sites.len(),
            sites,
            debug: DebugInfo::default(),
            lazy: Some(lazy),
        })
    }

    /// Everything read: the code of every function, and the debug tables.
    pub(crate) fn read_whole(&mut self) -> Option<()> {
        let Some(lazy) = self.lazy.take() else { return Some(()) };
        for func in 0..lazy.functions as usize {
            let start = self.funcs[func].entry as usize;
            let end = self.funcs.get(func + 1).map_or(lazy.code_len as usize, |next| next.entry as usize);
            let mut pc = start;
            lazy.read_code(func, end - start, |insn| {
                self.code[pc] = insn;
                pc += 1;
            })?;
        }
        let mut debug = lazy.read_debug()?;
        debug.append(&self.debug);
        self.debug = debug;
        Some(())
    }
}

pub(crate) fn lower(module: &Module) -> Result<Lowered, RunError> {
    lower_onto(Lowered::fresh(), module, module.functions.len())
}

impl Lowered {
    /// Nothing lowered yet: the atoms and strings every program has.
    pub(crate) fn fresh() -> Self {
        // An `eval` starts from them each time.
        static START: std::sync::LazyLock<(AtomTable, Vec<Str>, Vec<u16>)> = std::sync::LazyLock::new(Lowered::start);
        let (atoms, strs, pool) = &*START;
        Lowered {
            code: Vec::new(),
            operands: Vec::new(),
            nums: Vec::new(),
            bigints: Vec::new(),
            strs: strs.clone(),
            str_ids: Default::default(),
            funcs: Vec::new(),
            meta: Vec::new(),
            names: Default::default(),
            pool: pool.clone(),
            imports: Vec::new(),
            globals: 0,
            atoms: atoms.clone(),
            sites: Vec::new(),
            prelude_sites: 0,
            debug: DebugInfo::default(),
            lazy: None,
        }
    }

    fn start() -> (AtomTable, Vec<Str>, Vec<u16>) {
        let (mut atoms, mut strs, mut pool) = (AtomTable::default(), Vec::new(), Vec::new());
        for name in ATOM_NAMES {
            let units: Vec<u16> = name.encode_utf16().collect();
            atoms.intern(&units);
        }
        strs.push(Str { start: 0, len: 0 });
        debug_assert_eq!(strs.len() as u32, EMPTY + 1);
        debug_assert_eq!(strs.len() as u32, TYPE_NAME_IDS);
        for name in TYPE_NAMES {
            strs.push(Str {
                start: pool.len() as u32,
                len: name.len() as u32,
            });
            pool.extend(name.encode_utf16());
        }
        debug_assert_eq!(strs.len() as u32, OBJECT_STRING);
        for text in ["[object Object]", "default", "[object Array]"] {
            strs.push(Str {
                start: pool.len() as u32,
                len: text.len() as u32,
            });
            pool.extend(text.encode_utf16());
        }
        debug_assert_eq!(strs.len() as u32, ARRAY_STRING + 1);
        (atoms, strs, pool)
    }
}

/// Lowers `module`'s functions after those `out` holds (the prelude's, lowered once),
/// which its code may call and name: one program of both. Those after the first `count` are
/// left for later.
pub(crate) fn lower_onto(mut out: Lowered, module: &Module, count: usize) -> Result<Lowered, RunError> {
    let first = out.funcs.len() as u32;
    out.names.reserve(module.functions.len());
    for (i, function) in module.functions.iter().enumerate() {
        out.names.insert(&function.name, first + i as u32);
    }
    out.funcs.reserve(module.functions.len());
    out.meta.extend(module.functions.iter().map(|function| crate::heap::FnMeta {
        name: FnName::Own(function.js_name.encode_utf16().collect()),
        length: function.length,
        constructible: function.constructible,
        fresh: function.fresh,
        generator: function.generator,
        is_async: function.is_async,
        source: function.source.clone(),
        realm_bound: function.realm_bound,
        sloppy: function.sloppy,
    }));
    let mut import_ids: HashMap<(String, String), u32> =
        out.imports.iter().enumerate().map(|(i, import)| (import.clone(), i as u32)).collect();
    let (now, later) = module.functions.split_at(count);
    for function in now {
        let (info, slots) = FunctionLowering::new(function, &mut out, &mut import_ids, &[], Known::default(), 0)?.run()?;
        out.debug.function(function, info.entry, &slots);
        out.funcs.push(info);
    }
    out.funcs.extend(later.iter().map(FuncInfo::later));
    // Constant ids and pool ranges are `u32`.
    if out.strs.len() > u32::MAX as usize || out.pool.len() > u32::MAX as usize {
        return Err(RunError::Fault(Fault::StringPoolTooLarge));
    }
    Ok(out)
}

/// Lowers functions compiled at runtime (by `eval`, `Function` or `require`), which call
/// and name each other by their ids in `names`, as they do the functions in `known`. The first
/// has id `first`. One without blocks stays a stub.
pub(crate) fn lower_dynamic(
    functions: &[Function],
    names: &[&crate::names::Names],
    known: Known<'_>,
    first: u32,
) -> Result<Lowered, RunError> {
    let mut out = Lowered::fresh();
    out.funcs.reserve(functions.len());
    out.meta.extend(functions.iter().map(|function| crate::heap::FnMeta {
        name: FnName::Own(function.js_name.encode_utf16().collect()),
        length: function.length,
        constructible: function.constructible,
        fresh: function.fresh,
        generator: function.generator,
        is_async: function.is_async,
        source: function.source.clone(),
        realm_bound: function.realm_bound,
        sloppy: function.sloppy,
    }));
    let mut import_ids: HashMap<(String, String), u32> = HashMap::default();
    for function in functions {
        if function.blocks.is_empty() {
            out.funcs.push(FuncInfo::later(function));
            continue;
        }
        let (info, slots) = FunctionLowering::new(function, &mut out, &mut import_ids, names, known, first)?.run()?;
        out.debug.function(function, info.entry, &slots);
        out.funcs.push(info);
    }
    if out.strs.len() > u32::MAX as usize || out.pool.len() > u32::MAX as usize {
        return Err(RunError::Fault(Fault::StringPoolTooLarge));
    }
    Ok(out)
}

/// How far a file's tables are from the start of those it is added to.
pub(crate) struct Shift {
    pub code: u32,
    pub operands: u32,
    pub nums: u32,
    pub strs: u32,
    pub bigints: u32,
}

impl Shift {
    /// Moves what `code` and `funcs` point at by that much. Branches, guards and switches
    /// are relative; functions, globals, sites and imports have ids of their own.
    pub(crate) fn apply(&self, code: &mut [Insn], funcs: &mut [FuncInfo], operands: &mut [u32]) {
        for info in funcs {
            if info.entry != FuncInfo::LATER {
                info.entry += self.code;
            }
        }
        for insn in code {
            use Insn::*;
            match insn {
                Num { value, .. } => *value += self.nums,
                Str { value, .. } => *value += self.strs,
                BigInt { value, .. } => *value += self.bigints,
                Jump { target } | TryEnter { target, .. } => *target += self.code,
                Switch { table: at, .. } => {
                    let table = &mut operands[*at as usize..];
                    let strings: Vec<usize> = switch::string_slots(table).collect();
                    for slot in strings {
                        table[slot + 1] += self.strs;
                    }
                    *at += self.operands;
                }
                Closure { caps: at, .. }
                | NewArray { items: at, .. }
                | Call { args: at, .. }
                | CallValue { args: at, .. }
                | HostCall { args: at, .. }
                | CallMethod { args: at, .. }
                | GetFree { args: at, .. }
                | SetFree { args: at, .. }
                | Resume { args: at, .. }
                | Native { args: at, .. }
                | ArrayIs { args: at, .. }
                | ForInStill { args: at, .. }
                | WalkItem { args: at, .. }
                | AsyncStep { args: at, .. }
                | CallThis { args: at, .. }
                | CopyProps { args: at, .. }
                | CallSpread { args: at, .. }
                | CallForward { args: at, .. }
                | CallMethodSpread { args: at, .. }
                | Intrinsics { args: at, .. } => *at += self.operands,
                // Named, so that a new instruction with a `u32` is a choice made here.
                Fn { func: _, .. }
                | Undecoded {}
                | EachNext { kind: _ }
                | PromiseDone { caught: _ }
                | InitGlobal { cell: _, .. }
                | SetGlobal { cell: _, .. }
                | GetGlobal { cell: _, .. }
                | GetGlobalIndex { cell: _, .. }
                | GetGlobalProp { cell: _, .. }
                | GetProp { site: _, .. }
                | GetPropGet { site: _, .. }
                | GetPropBranch { site: _, .. }
                | WithHas { site: _, .. }
                | SetProp { site: _, .. }
                | DefineProp { site: _, .. } => {}
                Undef { .. } | Null { .. } | Bool { .. } | ShortStr { .. } | Move { .. } | Add { .. } | AddNum { .. } | AddStr { .. }
                | SubNum { .. } | MulNum { .. } | DivNum { .. } | LessNum { .. } | NegNum { .. } | Sub { .. }
                | Mul { .. } | Div { .. } | Less { .. } | Greater { .. } | Neg { .. } | Truthy { .. }
                | LessEq { .. } | GreaterEq { .. } | LessEqNum { .. } | Rem { .. } | RemNum { .. }
                | StrictEq { .. } | LooseEq { .. } | Not { .. } | TypeOf { .. } | Pow { .. } | BitAnd { .. }
                | BitOr { .. } | BitXor { .. } | Shl { .. } | Shr { .. } | UShr { .. } | BitNot { .. }
                | ToNumber { .. } | ToNumeric { .. } | Inc { .. } | Dec { .. } | Clear { .. }
                | InitLocal { .. } | SetLocal { .. } | GetLocal { .. } | NewCell { .. } | InitCell { .. }
                | SetCell { .. } | GetCell { .. } | GetCellGet { .. } | GetCellInc { .. } | Branch { .. } | JumpIfNotLess { .. }
                | JumpIfNotGreater { .. } | JumpIfNotLessNum { .. } | JumpIfNotStrictEq { .. }
                | JumpIfStrictEq { .. } | JumpIfNotIs { .. } | JumpIfIs { .. } | JumpIfOrder { .. } | GuardOne { .. } | Return { .. } | ReturnIs { .. }
                | TryExit { .. } | ArmSuper {} | Throw { .. } | NewObject { .. } | GetIndex { .. } | SetIndex { .. }
                | PrivateGet { .. } | PrivateSet { .. } | PrivateAdd { .. } | HasProp { .. } | IterLen { .. } | ArrayNext { .. } | This { .. } | Callee { .. } | Suspend { .. } | Yield { .. }
                | ResumeMode { .. } | Stack { .. } | NewObjectProto { .. } | MakeClass { .. }
                | ConstructResult { .. } | InstanceOf { .. } | ArrayPush { .. } | ArrayExtend { .. } | Int { .. } | IntIndex { .. } | IntTest { .. } | IntJump { .. }
                | WalkNext { .. } | IteratorMethod { .. } | NewGenerator { .. } | LastResult { .. } | StepNext { .. } | StepResult { .. } | AddImm { .. } | SubImm { .. } | MulImm { .. } | RemImm { .. } | StrictEqImm { .. } | UnitAt { .. } | AddLoop { .. } | IncLoop { .. } | Loop { .. } => {}
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Field {
    Jump,
    /// `TryEnter`'s handler.
    Catch,
    True,
    False,
    /// The offset at this place in `Lowered::operands`.
    Operand(usize),
}

/// The functions of the main program, and of what was loaded at runtime from id `base` on.
#[derive(Clone, Copy, Default)]
pub(crate) struct Known<'a> {
    pub main: &'a [crate::heap::FnMeta],
    pub loaded: &'a [crate::heap::FnMeta],
    pub base: u32,
}

impl<'a> Known<'a> {
    fn get(self, func: u32) -> Option<&'a crate::heap::FnMeta> {
        self.main.get(func as usize).or_else(|| self.loaded.get(func.checked_sub(self.base)? as usize))
    }
}

struct FunctionLowering<'a> {
    function: &'a Function,
    out: &'a mut Lowered,
    import_ids: &'a mut HashMap<(String, String), u32>,
    names: &'a [&'a crate::names::Names],
    /// The functions loaded before `out`'s.
    known: Known<'a>,
    /// The function id `out.meta` starts at.
    first: u32,
    /// Per register: its slot.
    slots: Vec<u32>,
    /// Per local: its slot. A local that only a parameter initializes lives in the
    /// parameter's slot (see `param_locals`); the others from `first_local` on.
    local_slots: Vec<u32>,
    temp: u32,
    captured: Vec<bool>,
    /// Per register: how often it is read.
    uses: Vec<u32>,
    /// Per register: a block parameter that no block reads as one (see `dead_params`).
    dead: Vec<bool>,
    /// Per instruction, at its block's place in `starts` and on.
    fates: Vec<Fate>,
    starts: Vec<usize>,
    /// Constants a loop reads, by block and instruction, with the block that makes them.
    hoist: Vec<(usize, usize, usize)>,
    /// Per block: how its branch is decided.
    tests: Vec<Option<Test>>,
    /// Per block id: its place in the function.
    block_index: Vec<u32>,
    block_pc: Vec<u32>,
    /// A constant `block` did not emit, its register and value: the next instruction, an
    /// operator, holds it as an immediate operand.
    imm: Option<(Reg, i16)>,
    /// A `to.numeric` `block` did not emit, its register and operand: the next instruction,
    /// an `inc` or `dec`, converts that operand itself.
    numeric: Option<(Reg, Reg)>,
    fixups: Vec<(usize, Field, usize)>,
    /// The first of each two blocks an [Insn::ArrayNext] stands for: they come last.
    late: Vec<usize>,
    /// Per register: the constant it always is, when that is all it is made for: a `return`.
    returned: Vec<Option<Plain>>,
    /// How many locals a call clears: the cells it brings, and those something may read
    /// before they are set.
    cleared: u32,
    /// Whether the code may be longer than a branch reaches: each goes to a `jump` beside it,
    /// which reaches anywhere.
    far: bool,
    /// The location instructions emitted now came from.
    loc: Loc,
}

impl<'a> FunctionLowering<'a> {
    fn new(
        function: &'a Function,
        out: &'a mut Lowered,
        import_ids: &'a mut HashMap<(String, String), u32>,
        names: &'a [&'a crate::names::Names],
        known: Known<'a>,
        first: u32,
    ) -> Result<Self, RunError> {
        let (reg_count, block_count) = numbers(function)?;
        // Escape analysis: a local needs a cell only if a closure can observe it.
        let mut captured = vec![false; function.locals as usize];
        for flag in captured.iter_mut().take(function.captures as usize) {
            *flag = true;
        }
        let mut uses = vec![0u32; reg_count];
        let mut count = |reg: &Reg| uses[reg.0 as usize] += 1;
        // Per register: how many blocks have it as a parameter.
        let mut params = vec![0u32; reg_count];
        for block in &function.blocks {
            for &(reg, _) in &block.params {
                params[reg.0 as usize] += 1;
            }
            for instruction in &block.instructions {
                if let Op::Closure { captures, .. } = &instruction.op {
                    for &slot in captures {
                        captured[slot as usize] = true;
                    }
                }
                operands(&instruction.op, |reg| count(&reg));
            }
            reads(&block.terminator, |reg| count(&reg));
        }
        // A parameter no block reads as one is not one: no edge writes its slot.
        let dead = dead_params(function, reg_count);
        for (count, _) in params.iter_mut().zip(&dead).filter(|(_, dead)| **dead) {
            *count = 0;
        }

        let mut block_index = vec![NONE; block_count];
        for (i, block) in function.blocks.iter().enumerate() {
            block_index[block.id.0 as usize] = i as u32;
        }
        // Linear positions across blocks: params at block_start[bi], instructions at
        // starts[bi] + ii, terminator at block_end[bi].
        let mut block_start = Vec::with_capacity(function.blocks.len());
        let mut starts = Vec::with_capacity(function.blocks.len());
        let mut block_end = Vec::with_capacity(function.blocks.len());
        let mut pos = 1usize; // 0 is reserved for hoisted instructions at entry
        for block in &function.blocks {
            block_start.push(pos);
            starts.push(pos + 1);
            pos += 1 + block.instructions.len();
            block_end.push(pos);
            pos += 1;
        }

        let plan = plan(function, &uses, &params, &captured, &block_index, &starts, pos);

        // Dense slots: entry params first, where every call leaves its arguments whatever
        // it calls, then the locals.
        let first_local = function.blocks[0].params.len() as u32;
        let local_slots = param_locals(function, &uses, &captured, &plan.fates, &starts, first_local, &plan.unset);
        let cleared = function.captures + plan.unset.iter().skip(function.captures as usize).filter(|&&unset| unset).count() as u32;
        // One block has nothing to join, and [plan] has seen to its locals.
        let joined = if function.blocks.len() > 1 { &function.blocks[..] } else { &[] };
        let writes = if joined.is_empty() { Vec::new() } else { local_writes(function, &captured, &plan, &block_start) };
        let mut slots = plan.alias;
        for slot in slots.iter_mut().filter(|slot| **slot != NONE) {
            *slot = local_slots[*slot as usize];
        }
        for (i, &(reg, _)) in function.blocks[0].params.iter().enumerate() {
            slots[reg.0 as usize] = i as u32;
        }
        let mut next = first_local + function.locals;

        // Resolve coalesce chains to their root register so coalesced params share one
        // live interval and one register slot.
        let coalesced = |reg: u32| plan.coalesce[reg as usize];
        let mut root_of = vec![NONE; reg_count];
        for param in (0..reg_count as u32).filter(|&reg| coalesced(reg) != NONE) {
            let (mut root, mut steps) = (param, 0);
            while coalesced(root) != NONE {
                root = coalesced(root);
                steps += 1;
                // A cycle, between blocks nothing reaches.
                if steps > reg_count {
                    root = param;
                    break;
                }
            }
            root_of[param as usize] = root;
        }
        let canon = |reg: Reg| match root_of[reg.0 as usize] {
            NONE => reg.0 as usize,
            root => root as usize,
        };

        // Per register: the first and last position that touches it. Empty, first after
        // last, for one nothing does.
        let mut intervals = vec![(usize::MAX, 0usize); reg_count];
        let mut touch = |reg: Reg, at: usize| {
            let (s, e) = &mut intervals[canon(reg)];
            *s = (*s).min(at);
            *e = (*e).max(at);
        };
        for &(before, bi, ii) in &plan.hoist {
            touch(function.blocks[bi].instructions[ii].dst, if before == ENTRY { 0 } else { block_end[before] });
        }
        let mut back_edges: Vec<(usize, usize)> = Vec::new();
        for (bi, block) in function.blocks.iter().enumerate() {
            let bstart = block_start[bi];
            let bend = block_end[bi];
            for &(reg, _) in block.params.iter().filter(|(reg, _)| !dead[reg.0 as usize]) {
                touch(reg, bstart);
            }
            for (ii, instruction) in block.instructions.iter().enumerate() {
                let at = bstart + 1 + ii;
                touch(instruction.dst, at);
                operands(&instruction.op, |reg| touch(reg, at));
            }
            reads(&block.terminator, |reg| touch(reg, bend));
            for target in block.terminator.targets() {
                let dest = block_index[target.block.0 as usize] as usize;
                if dest <= bi {
                    back_edges.push((dest, bi));
                }
            }
        }
        // Extend any interval that is live across a loop header to the end of the loop.
        // Only intervals that span at least one loop header can be affected.
        if !back_edges.is_empty() {
            let min_header = back_edges.iter().map(|&(h, _)| block_start[h]).min().unwrap_or(usize::MAX);
            let max_latch = back_edges.iter().map(|&(_, l)| block_end[l]).max().unwrap_or(0);
            let candidates: Vec<usize> = intervals
                .iter()
                .enumerate()
                .filter(|&(_, &(s, e))| s <= e && s <= max_latch && e >= min_header)
                .map(|(reg, _)| reg)
                .collect();
            if !candidates.is_empty() {
                back_edges.sort_unstable();
                back_edges.dedup();
                // Headers ascend, and so do their positions: one pass from the first header
                // in the interval to the last, as it grows, reaches every loop it spans.
                for &reg in &candidates {
                    let (s, e) = &mut intervals[reg];
                    let first = back_edges.partition_point(|&(header, _)| block_start[header] < *s);
                    for &(header, latch) in &back_edges[first..] {
                        if block_start[header] > *e {
                            break;
                        }
                        *e = (*e).max(block_end[latch]);
                    }
                }
            }
        }

        // A register that a local is read into, or that arrives and is written to a local first
        // of all, is that local's slot when nothing else writes that while the register lives.
        let alone = |local: u32, (start, end): (usize, usize), but: usize| {
            let from = writes.partition_point(|&write| write < (local, start));
            writes[from..].iter().take_while(|&&(written, at)| written == local && at <= end).all(|&(_, at)| at == but)
        };
        let sources = &plan.sources;
        for (bi, block) in joined.iter().enumerate() {
            let mut first = true;
            for (ii, instruction) in block.instructions.iter().enumerate() {
                let fate = plan.fates[starts[bi] + ii];
                let (reg, local, but) = match instruction.op {
                    Op::LocalGet(local) if fate == Fate::Unchecked => (instruction.dst, local, NONE as usize),
                    Op::TypedGet(local, _) if fate != Fate::Skip => (instruction.dst, local, NONE as usize),
                    Op::LocalInit(local, src) | Op::LocalSet(local, src) if first && fate == Fate::Unchecked => (src, local, starts[bi] + ii),
                    Op::TypedSet(local, src) if first && fate == Fate::Emit => (src, local, starts[bi] + ii),
                    _ => {
                        first &= fate == Fate::Skip;
                        continue;
                    }
                };
                let at = reg.0 as usize;
                let set = but != NONE as usize;
                // The only one that arrives: another could come from the local.
                let made = match set {
                    true => block.params.len() == 1 && block.params[0].0 == reg && sources[at] != NONE,
                    false => sources[at] == NONE,
                };
                let whole = made && canon(reg) == at && slots[at] == NONE && !captured[local as usize];
                if whole && intervals[at].0 <= intervals[at].1 && alone(local, intervals[at], but) {
                    slots[at] = local_slots[local as usize];
                }
                first &= !set;
            }
        }

        // An arm whose last act is to make what such a local gets makes it there, and one that
        // only passes it on gets it there. From the last block: arms are in arms.
        for (bi, block) in joined.iter().enumerate().rev() {
            let Terminator::Jump(target) = &block.terminator else { continue };
            let ([arg], [(param, _)]) = (&target.args[..], &function.blocks[block_index[target.block.0 as usize] as usize].params[..]) else {
                continue;
            };
            let last = (0..block.instructions.len()).rev().find(|&i| plan.fates[starts[bi] + i] != Fate::Skip);
            let (slot, at) = (slots[param.0 as usize], arg.0 as usize);
            if slot == NONE || slots[at] != NONE || uses[at] != 1 || canon(*arg) != at {
                continue;
            }
            let Some(last) = last else {
                if bi != ENTRY && params[at] == 1 && sources[at] != NONE && matches!(block.params[..], [(only, _)] if only == *arg) {
                    slots[at] = slot;
                }
                continue;
            };
            let Instruction { dst, op, .. } = &block.instructions[last];
            if dst != arg || params[at] != 0 {
                continue;
            }
            let mut reads = false;
            operands(op, |reg| reads |= slots[canon(reg)] == slot);
            if foldable(op).is_some_and(|fold| fold == Fold::Shared || !reads) {
                slots[at] = slot;
            }
        }

        let regs = || 0..reg_count as u32;
        let mut shared = Shared { first: regs().collect(), next: vec![NONE; reg_count] };
        for target in joined.iter().flat_map(|block| block.terminator.targets()) {
            for (&arg, &(param, _)) in target.args.iter().zip(&function.blocks[block_index[target.block.0 as usize] as usize].params) {
                let (from, to) = (canon(arg), canon(param));
                let free = |reg: usize| slots[reg] == NONE && intervals[reg].0 <= intervals[reg].1;
                if from != to && !dead[param.0 as usize] && free(from) && free(to) {
                    shared.join(from, to, &intervals);
                }
            }
        }
        for reg in 0..reg_count {
            let first = shared.first[reg] as usize;
            if first != reg {
                let (start, end) = intervals[reg];
                intervals[first] = (intervals[first].0.min(start), intervals[first].1.max(end));
            }
        }

        // Linear-scan register allocation over live intervals.
        let mut to_alloc: Vec<(usize, usize, usize)> = intervals
            .into_iter()
            .enumerate()
            .filter(|&(reg, (s, e))| s <= e && slots[reg] == NONE && shared.first[reg] as usize == reg)
            .map(|(reg, (s, e))| (s, e, reg))
            .collect();
        to_alloc.sort_unstable();
        let mut active: std::collections::BinaryHeap<std::cmp::Reverse<(usize, u32)>> =
            std::collections::BinaryHeap::new();
        let mut free_slots: Vec<u32> = Vec::new();
        for (s, e, reg) in to_alloc {
            while let Some(&std::cmp::Reverse((end, slot))) = active.peek() {
                if end < s {
                    active.pop();
                    free_slots.push(slot);
                } else {
                    break;
                }
            }
            let slot = if let Some(slot) = free_slots.pop() {
                slot
            } else {
                let slot = next;
                next += 1;
                slot
            };
            slots[reg] = slot;
            active.push(std::cmp::Reverse((e, slot)));
        }
        for reg in 0..reg_count {
            let first = shared.first[reg] as usize;
            if first != reg {
                slots[reg] = slots[first];
            }
        }
        // Propagate assigned slots to all coalesced registers.
        for (param, &root) in root_of.iter().enumerate().filter(|&(_, &root)| root != NONE) {
            let root = root as usize;
            if slots[root] == NONE {
                slots[root] = next;
                next += 1;
            }
            slots[param] = slots[root];
        }
        let temp = next;
        // At most: two instructions for each of the IR's, and an edge's moves and its jump.
        let edges = |block: &Block| block.terminator.targets().map(|target| target.args.len() + 2).sum::<usize>();
        let most: usize = function.blocks.iter().map(|block| 2 * block.instructions.len() + edges(block) + 4).sum();
        let far = most > i16::MAX as usize;
        Ok(Self {
            function,
            out,
            import_ids,
            names,
            known,
            first,
            slots,
            local_slots,
            temp,
            captured,
            uses,
            dead,
            fates: plan.fates,
            starts,
            hoist: plan.hoist,
            tests: plan.tests,
            block_index,
            block_pc: vec![0; function.blocks.len()],
            imm: None,
            numeric: None,
            fixups: Vec::new(),
            late: Vec::new(),
            returned: plan.returned,
            cleared,
            far,
            loc: Loc::default(),
        })
    }

    /// For a sole rest parameter the argument count is exactly its length.
    /// Only replace reads if the array cannot be observed, captured or changed.
    fn rest_lengths(&mut self) -> Option<()> {
        let f = self.function;
        let [(arg, _)] = f.blocks[ENTRY].params[..] else { return None };
        if !f.rest || f.counting || f.forwarding || self.uses[arg.0 as usize] != 1 {
            return None;
        }
        // param_locals only lends the argument slot to an uncaptured local
        // declared once and initialized from that argument.
        let local = self.local_slots.iter().position(|&slot| slot == 0)? as u32;
        let mut lengths = Vec::new();
        for (bi, block) in f.blocks.iter().enumerate() {
            for (i, ins) in block.instructions.iter().enumerate() {
                match ins.op {
                    Op::LocalInit(slot, src) if slot == local => {
                        if src != arg || self.uses[ins.dst.0 as usize] != 0 {
                            return None;
                        }
                    }
                    Op::LocalSet(slot, _) | Op::TypedSet(slot, _) | Op::TypedGet(slot, _) if slot == local => return None,
                    Op::LocalGet(slot) if slot == local => {
                        let Op::GetProp(obj, name) = &block.instructions.get(i + 1)?.op else { return None };
                        let at = self.starts[bi] + i + 1;
                        if *obj != ins.dst || self.uses[obj.0 as usize] != 1 || self.fates[at] != Fate::Emit
                            || self.out.atoms.find(name) != Some(crate::value::LENGTH)
                        {
                            return None;
                        }
                        lengths.push(at);
                    }
                    _ => {}
                }
            }
        }
        for at in lengths {
            self.fates[at] = Fate::RestLength;
        }
        Some(())
    }

    /// The function's frame, and the slot of each of its locals.
    fn run(mut self) -> Result<(FuncInfo, Vec<u32>), RunError> {
        // Slots are `u16` in the instruction encoding.
        if self.temp > u32::from(u16::MAX) {
            return Err(RunError::Fault(Fault::TooManyRegisters));
        }
        let entry = self.out.code.len() as u32;
        let counting = self.function.counting || self.rest_lengths().is_some();
        self.hoisted(ENTRY)?;
        let mut index = 0;
        while let Some(block) = self.function.blocks.get(index) {
            self.block_pc[index] = self.out.code.len() as u32;
            if self.array_pass(index) {
                index += 2;
                continue;
            }
            self.block(index, block)?;
            index += 1;
        }
        for first in std::mem::take(&mut self.late) {
            // The jump after `ArrayNext` that leads here.
            let steps = self.block_pc[first] as usize + 2;
            let here = self.out.code.len();
            patch(self.out, steps, Field::Jump, here)?;
            self.block(first, &self.function.blocks[first])?;
            self.block_pc[first + 1] = self.out.code.len() as u32;
            self.block(first + 1, &self.function.blocks[first + 1])?;
            let next = first + 2;
            let jump = self.emit(Insn::Jump { target: 0 });
            self.fixups.push((jump, Field::Jump, next));
        }
        for &(pc, field, block) in &self.fixups {
            let target = self.block_pc[self.through(block)] as usize;
            patch(self.out, pc, field, target)?;
        }
        latches(&mut self.out.code, entry as usize);
        fused_news(&mut self.out.code, &self.out.operands, entry as usize);
        fused_gets(&mut self.out.code, entry as usize);
        fused_cells(&mut self.out.code, entry as usize);
        fused_globals(&mut self.out.code, &self.out.sites, entry as usize);
        fused_tests(&mut self.out.code, entry as usize);
        initializer(self.out, entry as usize, self.function.blocks[0].params.len());
        let info = FuncInfo {
            entry,
            locals: self.function.locals,
            cleared: if self.function.generator || self.function.is_async { self.temp + 1 - self.function.blocks[0].params.len() as u32 } else { self.cleared },
            captures: self.function.captures,
            params: self.function.blocks[0].params.len() as u32,
            rest: self.function.rest,
            counting,
            parent: FuncInfo::parent(self.function),
            fixed: FuncInfo::fixed(self.function),
            forwarding: self.function.forwarding,
            frame: self.temp + 1,
            callee: self
                .function
                .blocks
                .iter()
                .flat_map(|block| &block.instructions)
                .any(|instruction| matches!(instruction.op, Op::Callee)),
        };
        Ok((info, self.local_slots))
    }

    /// Where going to block `index` leads: past blocks that only jump on.
    fn through(&self, mut index: usize) -> usize {
        // As many steps as it takes, but not round a loop of them.
        for _ in 0..8 {
            let Terminator::Jump(target) = &self.function.blocks[index].terminator else { break };
            // A constant this block returns is made by no instruction.
            let returns = self.return_of(target).is_some_and(|reg| self.plain(reg).is_some());
            if !self.silent(index) || returns || !self.pending(target).is_empty() {
                break;
            }
            index = self.index_of(target.block);
        }
        index
    }

    /// Emits [Insn::ArrayNext] for blocks `index` and the next, when they are the test and
    /// the element read of a `for...of` over an array, as the front end lowers it. They come
    /// after everything else, for what `ArrayNext` leaves to them.
    fn array_pass(&mut self, index: usize) -> bool {
        let [test, read, body, ..] = &self.function.blocks[index..] else { return false };
        let [Instruction { op: Op::LocalGet(array), .. }, len, Instruction { op: Op::TypedGet(count, _), .. }, less] = &test.instructions[..] else {
            return false;
        };
        let (Op::IterLen(_), Op::NumberLess(..)) = (&len.op, &less.op) else { return false };
        let [
            Instruction { op: Op::LocalGet(from), .. },
            Instruction { op: Op::TypedGet(at, _), .. },
            Instruction { op: Op::GetIndex(..), dst: element, loc },
            Instruction { op: Op::TypedGet(old, _), .. },
            Instruction { op: Op::ConstNumber(1.0), .. },
            Instruction { op: Op::NumberAdd(..), .. },
            Instruction { op: Op::TypedSet(new, _), .. },
        ] = &read.instructions[..]
        else {
            return false;
        };
        let (Terminator::Branch { on_true, on_false, .. }, Terminator::Jump(to)) = (&test.terminator, &read.terminator) else {
            return false;
        };
        let locals = [array, from].iter().all(|&local| local == array) && [count, at, old, new].iter().all(|&local| local == count);
        let edges = self.index_of(on_true.block) == index + 1 && self.index_of(to.block) == index + 2 && to.args[..] == [*element];
        let [(param, _)] = body.params[..] else { return false };
        let plain = |local: &u32| !self.captured[*local as usize];
        if !locals
            || !edges
            || !plain(array)
            || !plain(count)
            || self.fates[self.starts[index]] != Fate::Unchecked
            || !self.pending(on_true).is_empty()
            || !self.pending(on_false).is_empty()
        {
            return false;
        }
        let dst = match self.dead[param.0 as usize] {
            true => self.temp as u16,
            false => self.slot(param),
        };
        self.loc = *loc;
        self.emit(Insn::ArrayNext { dst, obj: self.local(*array), key: self.local(*count) });
        let exit = self.emit(Insn::Jump { target: 0 });
        self.fixups.push((exit, Field::Jump, self.index_of(on_false.block)));
        self.emit(Insn::Jump { target: 0 });
        self.late.push(index);
        true
    }

    /// The constant `reg` is, when that is made only to be returned.
    fn plain(&self, reg: Reg) -> Option<Plain> {
        self.returned[reg.0 as usize]
    }

    /// `return reg`.
    fn returns(&mut self, reg: Reg) {
        let insn = match self.plain(reg) {
            Some(value) => Insn::ReturnIs { value },
            None => Insn::Return { src: self.slot(reg) },
        };
        self.emit(insn);
    }

    /// What going to `target` returns, when that is all its block does.
    fn return_of(&self, target: &Target) -> Option<Reg> {
        let index = self.index_of(target.block);
        let block = &self.function.blocks[index];
        let Terminator::Return(reg) = block.terminator else { return None };
        let at = block.params.iter().position(|&(param, _)| param == reg)?;
        (self.silent(index)).then(|| target.args[at])
    }

    /// Whether block `index` does nothing before its terminator.
    fn silent(&self, index: usize) -> bool {
        let block = &self.function.blocks[index];
        let made = self.tests[index].map_or(block.instructions.len(), |test| test.from);
        block.instructions[..made].iter().zip(&self.fates[self.starts[index]..]).all(|(instruction, fate)| match (fate, &instruction.op) {
            (Fate::Skip, _) => true,
            // Read where it is.
            (Fate::Unchecked, Op::LocalGet(local)) | (_, Op::TypedGet(local, _)) => self.slot(instruction.dst) == self.local(*local),
            _ => false,
        }) && self.hoist.binary_search_by_key(&index, |&(before, ..)| before).is_err()
    }

    /// Where an edge to `target` leads once `cond` is known to be `truth`: past blocks that
    /// only ask that again, as `if (a && b)` after `if (a)` does.
    fn decided<'t>(&'t self, mut target: &'t Target, cond: u16, truth: bool) -> &'t Target {
        // As many steps as it takes, but not round a loop of them.
        for _ in 0..8 {
            let index = self.index_of(target.block);
            let block = &self.function.blocks[index];
            let (Terminator::Branch { on_true, on_false, .. }, Some(Test { by: By::Truth(asked), negated, .. })) = (&block.terminator, self.tests[index])
            else {
                break;
            };
            // What it asks about, as the edge's argument.
            let value = block.params.iter().position(|&(param, _)| param == asked).and_then(|at| target.args.get(at)).copied();
            if self.slot(value.unwrap_or(asked)) != cond || !self.silent(index) {
                break;
            }
            // Skipping the block skips its edge's moves: only a value nothing else reads.
            let pending = self.pending(target);
            if !pending.is_empty() && !(pending.len() == 1 && pending[0].0 == self.slot(asked) && value.is_some() && self.uses[asked.0 as usize] == 1) {
                break;
            }
            target = if truth != negated { on_true } else { on_false };
        }
        target
    }

    /// Emits the constants made at the end of block `before`, or at [ENTRY].
    fn hoisted(&mut self, before: usize) -> Result<(), RunError> {
        let from = self.hoist.partition_point(|&(at, ..)| at < before);
        let to = self.hoist.partition_point(|&(at, ..)| at <= before);
        for i in from..to {
            let (_, block, index) = self.hoist[i];
            self.instruction(&self.function.blocks[block].instructions[index])?;
        }
        Ok(())
    }

    fn index_of(&self, block: vela_ir::BlockId) -> usize {
        self.block_index[block.0 as usize] as usize
    }

    /// `reg`'s slot. In range for `u16`: `run` checked the frame size first.
    fn slot(&self, reg: Reg) -> u16 {
        self.slots[reg.0 as usize] as u16
    }

    /// Local `local`'s slot: in range as `slot`'s are.
    fn local(&self, local: u32) -> u16 {
        self.local_slots[local as usize] as u16
    }

    fn emit(&mut self, insn: Insn) -> usize {
        self.out.code.push(insn);
        self.out.debug.locs.push(self.loc);
        self.out.code.len() - 1
    }

    fn list(&mut self, items: impl IntoIterator<Item = u32>) -> u32 {
        let start = self.out.operands.len();
        self.out.operands.push(0);
        self.out.operands.extend(items);
        self.out.operands[start] = (self.out.operands.len() - start - 1) as u32;
        start as u32
    }

    /// `[head, len, items...]`: an operand list led by what a call or closure calls.
    fn headed_list(&mut self, head: u32, items: impl IntoIterator<Item = u32>) -> u32 {
        let start = self.out.operands.len() as u32;
        self.out.operands.push(head);
        self.list(items);
        start
    }

    fn func(&self, name: &str) -> Result<u32, RunError> {
        self.out
            .names
            .get(name)
            .or_else(|| self.names.iter().find_map(|names| names.get(name)))
            .ok_or_else(|| RunError::UnknownFunction(name.into()))
    }

    /// A small integer constant that only `next`, a `+ - * % ===`, reads, as its right
    /// operand: that operator holds it, so it needs no instruction of its own.
    fn immediate(&self, instruction: &Instruction, next: Option<&Instruction>, fate: Option<&Fate>) -> Option<i16> {
        let Op::ConstNumber(value) = instruction.op else { return None };
        let imm = crate::value::Val::num_compact(value).as_int().and_then(|int| i16::try_from(int).ok())?;
        let next = next.filter(|_| fate == Some(&Fate::Emit) && self.uses[instruction.dst.0 as usize] == 1)?;
        let (Op::JsAdd(_, b) | Op::NumberAdd(_, b) | Op::JsSub(_, b) | Op::NumberSub(_, b) | Op::JsMul(_, b)
        | Op::NumberMul(_, b) | Op::JsRem(_, b) | Op::NumberRem(_, b) | Op::StrictEq(_, b)) = next.op
        else {
            return None;
        };
        (b == instruction.dst).then_some(imm)
    }

    fn block(&mut self, index: usize, block: &Block) -> Result<(), RunError> {
        let test = self.tests[index];
        let emitted = test.map_or(block.instructions.len(), |test| test.from);
        for (i, instruction) in block.instructions[..emitted].iter().enumerate() {
            let fate = self.fates[self.starts[index] + i];
            if fate != Fate::Skip
                && let Some(imm) = self.immediate(instruction, block.instructions[..emitted].get(i + 1), self.fates.get(self.starts[index] + i + 1))
            {
                self.imm = Some((instruction.dst, imm));
                continue;
            }
            // `i++` as a statement: `inc` converts as `to.numeric` does, so the `to.numeric`
            // only `inc` reads is not needed.
            if fate != Fate::Skip
                && let Op::JsUnary(UnaryOp::ToNumeric, src) = instruction.op
                && self.uses[instruction.dst.0 as usize] == 1
                && self.fates.get(self.starts[index] + i + 1) == Some(&Fate::Emit)
                && let Some(Op::JsUnary(UnaryOp::Inc | UnaryOp::Dec, operand)) = block.instructions[..emitted].get(i + 1).map(|next| &next.op)
                && *operand == instruction.dst
            {
                self.numeric = Some((instruction.dst, src));
                continue;
            }
            match (fate, &instruction.op) {
                (Fate::Skip, _) => {}
                (Fate::RestLength, Op::GetProp(src, _)) => {
                    self.loc = instruction.loc;
                    self.emit(Insn::Move { dst: self.slot(instruction.dst), src: self.slot(*src) });
                }
                (Fate::Unchecked, Op::LocalInit(slot, src) | Op::LocalSet(slot, src)) => {
                    self.instruction(&Instruction { op: Op::TypedSet(*slot, *src), ..instruction.clone() })?;
                }
                (Fate::Unchecked, Op::LocalGet(slot)) => {
                    self.instruction(&Instruction { op: Op::TypedGet(*slot, Type::Value), ..instruction.clone() })?;
                }
                _ => self.instruction(instruction)?,
            }
        }

        if index != ENTRY {
            self.hoisted(index)?;
        }
        self.loc = block.loc;
        match &block.terminator {
            Terminator::Return(reg) => self.returns(*reg),
            Terminator::Throw(reg) => {
                let src = self.slot(*reg);
                self.emit(Insn::Throw { src });
            }
            Terminator::Jump(target) if let Some(reg) = self.return_of(target) => self.returns(reg),
            Terminator::Jump(target) => {
                let dest = self.index_of(target.block);
                let moved = self.moves(target);
                if moved || dest != index + 1 {
                    let pc = self.emit(Insn::Jump { target: 0 });
                    self.fixups.push((pc, Field::Jump, dest));
                }
            }
            Terminator::Branch { on_true, on_false, .. } => {
                let test = test.expect("a branch has a test");
                let (on_true, on_false) = match test.negated {
                    false => (on_true, on_false),
                    true => (on_false, on_true),
                };
                // One edge falls through and the other jumps: the true one falls, unless the
                // false one's block is next and the comparison has an inverse.
                let next = |target: &Target| self.index_of(target.block) == index + 1 && self.pending(target).is_empty();
                let inverse = next(on_false) && !next(on_true);
                let target = 0;
                if let By::Compare = test.by {
                    // The operands' methods are called from the comparison.
                    self.loc = block.instructions[test.from].loc;
                }
                let (insn, inverse) = match test.by {
                    By::Is(value, test) if inverse => (Insn::JumpIfIs { value: self.slot(value), test, target }, true),
                    By::Is(value, test) => (Insn::JumpIfNotIs { value: self.slot(value), test, target }, false),
                    By::Order(value, test, imm) => {
                        let test = if inverse { test } else { test | order::FAILS };
                        (Insn::JumpIfOrder { test, a: self.slot(value), imm, target }, inverse)
                    }
                    By::Compare => match block.instructions[test.from].op {
                        Op::NumberLess(a, b) => (Insn::JumpIfNotLessNum { a: self.slot(a), b: self.slot(b), target }, false),
                        Op::JsLess(a, b) => (Insn::JumpIfNotLess { a: self.slot(a), b: self.slot(b), target }, false),
                        Op::JsGreater(a, b) => (Insn::JumpIfNotGreater { a: self.slot(a), b: self.slot(b), target }, false),
                        Op::StrictEq(a, b) if inverse => (Insn::JumpIfStrictEq { a: self.slot(a), b: self.slot(b), target }, true),
                        Op::StrictEq(a, b) => (Insn::JumpIfNotStrictEq { a: self.slot(a), b: self.slot(b), target }, false),
                        _ => unreachable!("only comparisons are fused"),
                    },
                    By::Truth(condition) => {
                        let cond = self.slot(condition);
                        let (on_true, on_false) = (self.decided(on_true, cond, true).clone(), self.decided(on_false, cond, false).clone());
                        let pc = self.emit(Insn::Branch { cond, on_true: 0, on_false: 0 });
                        self.edge(&[pc], Field::True, &on_true)?;
                        return self.edge(&[pc], Field::False, &on_false);
                    }
                };
                let (falls, jumps) = if inverse { (on_false, on_true) } else { (on_true, on_false) };
                let pc = self.emit(insn);
                // What falls through cannot where the other edge needs a move stub.
                let stub = self.far || !self.pending(jumps).is_empty();
                let dest = self.index_of(falls.block);
                let moved = self.moves(falls);
                if moved || stub || dest != index + 1 {
                    let jump = self.emit(Insn::Jump { target: 0 });
                    self.fixups.push((jump, Field::Jump, dest));
                }
                self.edge(&[pc], Field::False, jumps)?;
            }
            Terminator::Switch { value, cases, default } => {
                let src = self.slot(*value);
                let table = self.out.operands.len();
                let edges = self.switch_table(cases);
                let pc = self.emit(Insn::Switch { src, table: table as u32 });
                for (at, target) in edges {
                    self.edge(&[pc], Field::Operand(at), target)?;
                }
                self.edge(&[pc], Field::Operand(table + switch::DEFAULT), default)?;
            }
            Terminator::Guard {
                ty,
                values,
                on_match,
                on_other,
            } => {
                // One `GuardOne` per value. A match falls through to the next guard (offset
                // 1); the last one's match and every one's mismatch are the block's edges.
                let mut guards = Vec::with_capacity(values.len());
                for reg in values {
                    let val = self.slot(*reg);
                    guards.push(self.emit(Insn::GuardOne {
                        ty: *ty,
                        val,
                        on_match: 1,
                        on_other: 0,
                    }));
                }
                let last = *guards.last().expect("a guard has at least one value");
                self.edge(&[last], Field::True, on_match)?;
                self.edge(&guards, Field::False, on_other)?;
            }
        }
        Ok(())
    }

    /// Adds string constant `units`.
    fn string(&mut self, units: &[u16]) -> u32 {
        if let Some(id) = crate::immediate::shared_string(units).or_else(|| self.out.str_ids.get(units).copied()) {
            return id;
        }
        let start = self.out.pool.len() as u32;
        self.out.pool.extend_from_slice(units);
        self.out.strs.push(Str { start, len: units.len() as u32 });
        let id = (self.out.strs.len() - 1) as u32;
        self.out.str_ids.insert(units.into(), id);
        id
    }

    /// Adds the table of a switch with `cases` (see `switch`), offsets left to fill in:
    /// returns where those are, and what each should lead to.
    fn switch_table<'t>(&mut self, cases: &'t [(Case, Target)]) -> Vec<(usize, &'t Target)> {
        let start = self.out.operands.len();
        // Each slot's two words and what it leads to. Of equal cases the first counts.
        let (mut strings, mut numbers) = (Vec::new(), Vec::new());
        let (mut texts, mut keys) = (HashSet::default(), HashSet::default());
        for (case, target) in cases {
            match case {
                Case::String(units) if texts.insert(units) => {
                    let hash = switch::hash_units(&Units::Two(units));
                    strings.push((hash, [hash, self.string(units)], target));
                }
                Case::Number(number) if !number.is_nan() && keys.insert(switch::number_key(*number)) => {
                    let key = switch::number_key(*number);
                    numbers.push((switch::hash_number(key), [key.0, key.1], target));
                }
                // A repeated case, or `NaN`, which equals nothing.
                _ => {}
            }
        }
        let size = |count: usize| if count == 0 { 0 } else { (count * 2).next_power_of_two() };
        let sizes = [size(strings.len()), size(numbers.len())];
        let empty = EMPTY_CASE as u32;
        self.out.operands.extend([sizes[0] as u32, sizes[1] as u32, empty]);
        self.out.operands.resize(start + switch::HEAD + (sizes[0] + sizes[1]) * switch::SLOT, empty);
        let mut edges = Vec::with_capacity(strings.len() + numbers.len());
        let mut first = start + switch::HEAD;
        for (slots, size) in [(strings, sizes[0]), (numbers, sizes[1])] {
            let mut taken = vec![false; size];
            for (hash, words, target) in slots {
                let mut slot = hash as usize & (size - 1);
                while taken[slot] {
                    slot = (slot + 1) & (size - 1);
                }
                taken[slot] = true;
                let at = first + slot * switch::SLOT;
                self.out.operands[at..at + 2].copy_from_slice(&words);
                edges.push((at + switch::OFFSET, target));
            }
            first += size * switch::SLOT;
        }
        edges
    }

    fn instruction(&mut self, instruction: &Instruction) -> Result<(), RunError> {
        self.loc = instruction.loc;
        if let Op::GlobalGet(cell) | Op::GlobalInit(cell, _) | Op::GlobalSet(cell, _) =
            instruction.op
        {
            self.out.globals = self.out.globals.max(cell + 1);
        }
        let dst = self.slot(instruction.dst);
        let used = self.uses[instruction.dst.0 as usize] > 0;
        if let Op::JsAdd(a, b) | Op::NumberAdd(a, b) | Op::JsSub(a, b) | Op::NumberSub(a, b) | Op::JsMul(a, b)
        | Op::NumberMul(a, b) | Op::JsRem(a, b) | Op::NumberRem(a, b) | Op::StrictEq(a, b) = instruction.op
            && let Some((_, imm)) = self.imm.take().filter(|&(reg, _)| reg == b)
        {
            let a = self.slots[a.0 as usize] as u16;
            let typed = matches!(instruction.op, Op::NumberAdd(..) | Op::NumberSub(..) | Op::NumberMul(..) | Op::NumberRem(..));
            self.emit(match instruction.op {
                Op::JsAdd(..) | Op::NumberAdd(..) => Insn::AddImm { typed, dst, a, imm },
                Op::JsSub(..) | Op::NumberSub(..) => Insn::SubImm { typed, dst, a, imm },
                Op::JsMul(..) | Op::NumberMul(..) => Insn::MulImm { typed, dst, a, imm },
                Op::StrictEq(..) => Insn::StrictEqImm { dst, a, imm },
                _ => Insn::RemImm { typed, dst, a, imm },
            });
            return Ok(());
        }
        let r = |reg: &Reg| self.slots[reg.0 as usize] as u16;
        let insn = match &instruction.op {
            Op::ConstNumber(value) if let Some(int) = crate::value::Val::num_compact(*value).as_int() => Insn::Int { dst, value: int },
            Op::ConstNumber(value) => {
                // The VM's values need canonical NaNs; IR can carry any.
                self.out.nums.push(if value.is_nan() { f64::NAN } else { *value });
                Insn::Num {
                    dst,
                    value: (self.out.nums.len() - 1) as u32,
                }
            }
            Op::ConstString(units) => match short_units(units) {
                Some(units) => Insn::ShortStr { units, dst },
                None => Insn::Str { dst, value: self.string(units) },
            },
            Op::Undefined => Insn::Undef { dst },
            Op::Null => Insn::Null { dst },
            Op::ConstBoolean(value) => Insn::Bool { dst, value: *value },
            Op::ToValue(src) => Insn::Move { dst, src: r(src) },
            Op::JsAdd(a, b) => Insn::Add {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::NumberAdd(a, b) => Insn::AddNum {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::NumberSub(a, b) => Insn::SubNum {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::NumberMul(a, b) => Insn::MulNum {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::NumberDiv(a, b) => Insn::DivNum {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::NumberLess(a, b) => Insn::LessNum {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::NumberNeg(src) => Insn::NegNum { dst, src: r(src) },
            Op::StringAdd(a, b) => Insn::AddStr {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::JsSub(a, b) => Insn::Sub {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::JsMul(a, b) => Insn::Mul {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::JsDiv(a, b) => Insn::Div {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::JsLess(a, b) => Insn::Less {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::JsGreater(a, b) => Insn::Greater {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::Truthy(src) => Insn::Truthy { dst, src: r(src) },
            // Rare outside a branch, which tests it itself: over the `false` when it is one.
            Op::Primitive(src) => {
                let value = r(src);
                self.emit(Insn::Bool { dst, value: true });
                self.emit(Insn::JumpIfIs { value, test: immediate::PRIMITIVE, target: 2 });
                Insn::Bool { dst, value: false }
            }
            Op::PlainPart(src) => {
                let value = r(src);
                self.emit(Insn::Bool { dst, value: true });
                self.emit(Insn::JumpIfIs { value, test: immediate::PLAIN_PART, target: 2 });
                Insn::Bool { dst, value: false }
            }
            Op::Not(src) => Insn::Not { dst, src: r(src) },
            Op::TypeOf(src) => Insn::TypeOf { dst, src: r(src) },
            Op::JsBitNot(src) => Insn::BitNot { dst, src: r(src) },
            Op::JsUnary(op, src) => {
                let src = match self.numeric.take() {
                    Some((converted, operand)) if converted == *src => r(&operand),
                    _ => r(src),
                };
                match op {
                    UnaryOp::ToNumber => Insn::ToNumber { dst, src },
                    UnaryOp::ToNumeric => Insn::ToNumeric { dst, src },
                    UnaryOp::Inc => Insn::Inc { dst, src },
                    UnaryOp::Dec => Insn::Dec { dst, src },
                }
            }
            Op::ConstBigInt(digits) => {
                let value = digits.parse().map_err(|_| RunError::Fault(Fault::BigIntLiteral))?;
                self.out.bigints.push(value);
                Insn::BigInt {
                    dst,
                    value: (self.out.bigints.len() - 1) as u32,
                }
            }
            Op::JsNumeric(op, a, b) => {
                let (a, b) = (r(a), r(b));
                match op {
                    NumericOp::Pow => Insn::Pow { dst, a, b },
                    NumericOp::BitAnd => Insn::BitAnd { dst, a, b },
                    NumericOp::BitOr => Insn::BitOr { dst, a, b },
                    NumericOp::BitXor => Insn::BitXor { dst, a, b },
                    NumericOp::Shl => Insn::Shl { dst, a, b },
                    NumericOp::Shr => Insn::Shr { dst, a, b },
                    NumericOp::UShr => Insn::UShr { dst, a, b },
                }
            }
            Op::JsLessEq(a, b) => Insn::LessEq {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::JsGreaterEq(a, b) => Insn::GreaterEq {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::NumberLessEq(a, b) => Insn::LessEqNum {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::JsRem(a, b) => Insn::Rem {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::NumberRem(a, b) => Insn::RemNum {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::StrictEq(a, b) => Insn::StrictEq {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::LooseEq(a, b) => Insn::LooseEq {
                dst,
                a: r(a),
                b: r(b),
            },
            Op::JsNeg(src) => Insn::Neg { dst, src: r(src) },
            Op::TryEnter(handler, passes) => {
                let index = self.index_of(*handler);
                let (param, _) = self.function.blocks[index].params[0];
                let slot = self.slot(param);
                let pc = self.emit(Insn::TryEnter { passes: *passes, slot, target: 0 });
                self.fixups.push((pc, Field::Catch, index));
                return Ok(());
            }
            Op::ArmSuper => Insn::ArmSuper {},
            Op::TryExit(count) => Insn::TryExit {
                count: u16::try_from(*count)
                    .map_err(|_| RunError::Fault(Fault::TooManyTries))?,
            },
            Op::LocalDeclare(slot) => {
                let captured = self.captured[*slot as usize];
                let slot = self.local(*slot);
                self.emit(if captured {
                    Insn::NewCell { slot }
                } else {
                    Insn::Clear { slot }
                });
                if used {
                    self.emit(Insn::Undef { dst });
                }
                return Ok(());
            }
            Op::LocalInit(slot, src) | Op::LocalSet(slot, src) => {
                let captured = self.captured[*slot as usize];
                let (slot, src) = (self.local(*slot), r(src));
                let init = matches!(instruction.op, Op::LocalInit(..));
                self.emit(match (captured, init) {
                    (true, true) => Insn::InitCell { slot, src },
                    (true, false) => Insn::SetCell { slot, src },
                    (false, true) => Insn::InitLocal { slot, src },
                    (false, false) => Insn::SetLocal { slot, src },
                });
                if used {
                    self.emit(Insn::Move { dst, src });
                }
                return Ok(());
            }
            Op::GlobalGet(cell) => Insn::GetGlobal { dst, cell: *cell },
            Op::GlobalInit(cell, src) | Op::GlobalSet(cell, src) => {
                let src = r(src);
                match instruction.op {
                    Op::GlobalInit(..) => Insn::InitGlobal { src, cell: *cell },
                    _ => Insn::SetGlobal { src, cell: *cell },
                }
            }
            Op::LocalGet(slot) => {
                let captured = self.captured[*slot as usize];
                let slot = self.local(*slot);
                if captured {
                    Insn::GetCell { dst, slot }
                } else {
                    Insn::GetLocal { dst, slot }
                }
            }
            // An aliased read has its register mapped onto the local: nothing to emit.
            Op::TypedGet(slot, _)
                if !used || dst == self.local(*slot) =>
            {
                return Ok(());
            }
            Op::TypedGet(slot, _) => Insn::Move {
                dst,
                src: self.local(*slot),
            },
            Op::TypedSet(slot, src) => {
                let (slot, src) = (self.local(*slot), r(src));
                if slot != src {
                    self.emit(Insn::Move { dst: slot, src });
                }
                if used {
                    self.emit(Insn::Move { dst, src });
                }
                return Ok(());
            }
            Op::Closure { function, captures } => {
                let func = self.func(function)?;
                // A function value made fresh each time needs an allocation even without
                // captures.
                let meta = match func.checked_sub(self.first) {
                    Some(at) => self.out.meta.get(at as usize),
                    None => self.known.get(func),
                };
                let fresh = meta.ok_or_else(|| RunError::UnknownFunction(function.as_str().into()))?.fresh;
                if captures.is_empty() && !fresh {
                    Insn::Fn { dst, func }
                } else {
                    let caps = self.headed_list(func, captures.iter().map(|&local| u32::from(self.local(local))).collect::<Vec<_>>());
                    Insn::Closure { dst, caps }
                }
            }
            Op::Call { function, args } => {
                let func = self.func(function)?;
                let args = args.iter().map(|a| u32::from(r(a))).collect::<Vec<_>>();
                let args = self.headed_list(func, args);
                Insn::Call { dst, args }
            }
            Op::CallValue { callee, args } => {
                let callee = u32::from(r(callee));
                let args = args.iter().map(|a| u32::from(r(a))).collect::<Vec<_>>();
                let args = self.headed_list(callee, args);
                Insn::CallValue { dst, args }
            }
            Op::FreeGet { name, callee, args } | Op::FreeSet { name, callee, args } => {
                let site = self.out.site(0, name);
                let at = self.out.operands.len() as u32;
                self.out.operands.push(site);
                self.headed_list(u32::from(r(callee)), args.iter().map(|a| u32::from(r(a))).collect::<Vec<_>>());
                match instruction.op {
                    Op::FreeGet { .. } => Insn::GetFree { dst, args: at },
                    _ => Insn::SetFree { dst, args: at },
                }
            }
            Op::HostCall {
                module,
                export,
                args,
            } => {
                let args = args.iter().map(|a| u32::from(r(a))).collect::<Vec<_>>();
                let key = (module.clone(), export.clone());
                let next = self.out.imports.len() as u32;
                let import = *self.import_ids.entry(key.clone()).or_insert_with(|| {
                    self.out.imports.push(key);
                    next
                });
                let args = self.headed_list(import, args);
                Insn::HostCall { dst, args }
            }
            Op::NewObject => Insn::NewObject { dst },
            Op::NewPrototype(object) => {
                let site = self.out.atom_site(r(object), crate::value::PROTOTYPE, true);
                Insn::GetProp { dst, site }
            }
            Op::GetProp(object, name) => {
                let obj = r(object);
                let site = self.out.site(obj, name);
                Insn::GetProp { dst, site }
            }
            Op::WithHas(object, name) => {
                let obj = r(object);
                let site = self.out.site(obj, name);
                Insn::WithHas { dst, site }
            }
            Op::DefineProp(object, name, value) => {
                let (obj, src) = (r(object), r(value));
                let site = self.out.site(obj, name);
                self.emit(Insn::DefineProp { src, site });
                if used {
                    self.emit(Insn::Move { dst, src });
                }
                return Ok(());
            }
            Op::SetProp(object, name, value) => {
                let (obj, src) = (r(object), r(value));
                let site = self.out.site(obj, name);
                self.emit(Insn::SetProp { src, site });
                if used {
                    self.emit(Insn::Move { dst, src });
                }
                return Ok(());
            }
            Op::GetIndex(object, key) => Insn::GetIndex {
                dst,
                obj: r(object),
                key: r(key),
            },
            Op::SetIndex(object, key, value) => {
                let (obj, key, src) = (r(object), r(key), r(value));
                self.emit(Insn::SetIndex { obj, key, src });
                if used {
                    self.emit(Insn::Move { dst, src });
                }
                return Ok(());
            }
            Op::HasProp(key, object) => Insn::HasProp {
                dst,
                key: r(key),
                obj: r(object),
            },
            Op::NewArray(items) => {
                let start = self.out.operands.len() as u32;
                self.list(items.iter().map(|item| u32::from(r(item))).collect::<Vec<_>>());
                Insn::NewArray { dst, items: start }
            }
            Op::CallMethod { object, name, args } => {
                let site = self.out.site(r(object), name);
                let args = args.iter().map(|a| u32::from(r(a))).collect::<Vec<_>>();
                let args = self.headed_list(site, args);
                Insn::CallMethod { dst, args }
            }
            Op::IterLen(iterable) => Insn::IterLen {
                dst,
                src: r(iterable),
            },
            Op::This => Insn::This { stores: NO_INIT, dst, skip: 0 },
            Op::Callee => Insn::Callee { dst },
            Op::ResumeMode => Insn::ResumeMode { dst },
            Op::Suspend(value) => Insn::Suspend { dst, src: r(value) },
            Op::Yield(value) => Insn::Yield { dst, src: r(value) },
            Op::Resume(generator, value, mode) => {
                let start = self.out.operands.len() as u32;
                self.out.operands.extend([generator, value, mode].map(|reg| u32::from(r(reg))));
                Insn::Resume { dst, args: start }
            }
            Op::Stack => Insn::Stack { dst },
            Op::AsyncStep { step, args } => {
                let slots: Vec<u32> = args.iter().map(|arg| u32::from(r(arg))).collect();
                let start = self.out.operands.len() as u32;
                self.out.operands.push(*step as u32);
                self.list(slots);
                Insn::AsyncStep { dst, args: start }
            }
            Op::Native { name, args } => {
                let native = crate::native::lookup(name)
                    .ok_or(Fault::UnknownNative)?;
                // Private fields have instructions of their own.
                match (native, &args[..]) {
                    (crate::native::id::UNIT_AT | crate::native::id::POINT_AT, [text, at]) => {
                        let point = native == crate::native::id::POINT_AT;
                        self.emit(Insn::UnitAt { point, dst, text: r(text), at: r(at) });
                        return Ok(());
                    }
                    (crate::native::id::PRIVATE_GET, [object, key]) => {
                        self.emit(Insn::PrivateGet { dst, obj: r(object), key: r(key) });
                        return Ok(());
                    }
                    (crate::native::id::PRIVATE_SET, [object, key, value]) => {
                        let (obj, key, src) = (r(object), r(key), r(value));
                        self.emit(Insn::PrivateSet { obj, key, src });
                        if used {
                            self.emit(Insn::Move { dst, src });
                        }
                        return Ok(());
                    }
                    (crate::native::id::PRIVATE_ADD, [object, key, value]) => {
                        let (obj, key, src) = (r(object), r(key), r(value));
                        self.emit(Insn::PrivateAdd { obj, key, src });
                        if used {
                            self.emit(Insn::Undef { dst });
                        }
                        return Ok(());
                    }
                    // ArrayPush leaves the array, appendElement leaves undefined.
                    (crate::native::id::APPEND_ELEMENT, [array, value]) if !used => {
                        self.emit(Insn::ArrayPush { dst, array: r(array), value: r(value) });
                        return Ok(());
                    }
                    (crate::native::id::NEW_GENERATOR, [callee]) => {
                        self.emit(Insn::NewGenerator { dst, callee: r(callee) });
                        return Ok(());
                    }
                    (crate::native::id::STEP_NEXT, [iterator, next]) => {
                        self.emit(Insn::StepNext { iterator: r(iterator), next: r(next) });
                        return Ok(());
                    }
                    (crate::native::id::STEP_RESULT, [result]) => {
                        self.emit(Insn::StepResult { result: r(result) });
                        return Ok(());
                    }
                    (crate::native::id::LAST_RESULT, [value]) => {
                        self.emit(Insn::LastResult { dst, src: r(value) });
                        return Ok(());
                    }
                    (crate::native::id::ITERATOR_METHOD, [value]) => {
                        self.emit(Insn::IteratorMethod { dst, src: r(value) });
                        return Ok(());
                    }
                    (crate::native::id::WALK_NEXT, [store, at]) => {
                        self.emit(Insn::WalkNext { dst, store: r(store), at: r(at) });
                        return Ok(());
                    }
                    (crate::native::id::WALKED_ITEM, [store, next, pair @ ..]) => {
                        let start = self.out.operands.len() as u32;
                        // Without a pair: the position, which is no array.
                        let pair = pair.first().unwrap_or(next);
                        self.out.operands.extend([store, next, pair].map(|reg| u32::from(r(reg))));
                        self.emit(Insn::WalkItem { dst, args: start });
                        return Ok(());
                    }
                    (crate::native::id::FOR_IN_STILL, [object, key, deletions]) => {
                        let start = self.out.operands.len() as u32;
                        self.out.operands.extend([object, key, deletions].map(|reg| u32::from(r(reg))));
                        self.emit(Insn::ForInStill { dst, args: start });
                        return Ok(());
                    }
                    _ => {}
                }
                let slots: Vec<u32> = args.iter().map(|arg| u32::from(r(arg))).collect();
                let start = self.out.operands.len() as u32;
                self.out.operands.push(native);
                self.list(slots);
                match native {
                    crate::native::id::ARRAY_SPREADS | crate::native::id::ARRAY_ITERATES | crate::native::id::READS_BY_INDEX => Insn::ArrayIs { dst, args: start },
                    _ => Insn::Native { dst, args: start },
                }
            }
            Op::NewInstance(callee, proto) => Insn::NewObjectProto {
                fused: false,
                dst,
                proto: r(proto),
                callee: r(callee),
            },
            Op::NewObjectProto(proto) => Insn::NewObjectProto {
                fused: false,
                dst,
                callee: NO_CALLEE,
                proto: r(proto),
            },
            Op::MakeClass(ctor) => Insn::MakeClass { dst, ctor: r(ctor) },
            Op::CallThis { callee, this, args } => {
                let start = self.out.operands.len() as u32;
                self.out.operands.push(u32::from(r(callee)));
                let args = args.iter().map(|a| u32::from(r(a))).collect::<Vec<_>>();
                self.headed_list(u32::from(r(this)), args);
                Insn::CallThis { dst, args: start }
            }
            Op::ConstructResult(value, object) => Insn::ConstructResult {
                dst,
                value: r(value),
                obj: r(object),
            },
            Op::CopyProps {
                target,
                src,
                excluded,
            } => {
                let start = self.out.operands.len() as u32;
                self.out.operands.push(u32::from(r(target)));
                let atoms = excluded.iter().map(|name| self.out.atom(name)).collect::<Vec<_>>();
                self.headed_list(u32::from(r(src)), atoms);
                Insn::CopyProps { dst, args: start }
            }
            Op::ArrayPush(array, value) => Insn::ArrayPush {
                dst,
                array: r(array),
                value: r(value),
            },
            Op::ArrayExtend(array, src) => Insn::ArrayExtend {
                dst,
                array: r(array),
                src: r(src),
            },
            Op::CallSpread { callee, this, args, lead } => {
                let start = self.out.operands.len() as u32;
                self.out.operands.extend([
                    u32::from(r(callee)),
                    u32::from(r(this)),
                    u32::from(r(args)),
                    lead.len() as u32,
                ]);
                self.out.operands.extend(lead.iter().map(|reg| u32::from(r(reg))));
                Insn::CallSpread { dst, args: start }
            }
            Op::CallForward { callee, this, given } => {
                let start = self.out.operands.len() as u32;
                self.out.operands.extend([callee, this, given].map(|reg| u32::from(r(reg))));
                Insn::CallForward { dst, args: start }
            }
            Op::Intrinsics(classes) => {
                let slots = classes.iter().map(|class| u32::from(r(class))).collect::<Vec<_>>();
                Insn::Intrinsics {
                    dst,
                    args: self.list(slots),
                }
            }
            Op::CallMethodSpread { object, name, args } => {
                let site = self.out.site(r(object), name);
                let start = self.out.operands.len() as u32;
                self.out.operands.extend([site, u32::from(r(args)), 0]);
                Insn::CallMethodSpread { dst, args: start }
            }
            Op::InstanceOf(value, class) => Insn::InstanceOf {
                dst,
                value: r(value),
                class: r(class),
            },
        };
        self.emit(insn);
        Ok(())
    }

    /// Points the `field` edge of each instruction in `pcs` at `target`'s block, or at
    /// one stub, shared by all of them, that performs the edge's moves.
    fn edge(&mut self, pcs: &[usize], field: Field, target: &Target) -> Result<(), RunError> {
        let dest = self.index_of(target.block);
        let stub = self.out.code.len();
        if self.moves(target) || self.far && !matches!(field, Field::Operand(_)) {
            for &pc in pcs {
                patch(self.out, pc, field, stub)?;
            }
            let jump = self.emit(Insn::Jump { target: 0 });
            self.fixups.push((jump, Field::Jump, dest));
        } else {
            for &pc in pcs {
                self.fixups.push((pc, field, dest));
            }
        }
        Ok(())
    }

    /// The (destination, source) slot pairs an edge must copy.
    fn pending(&self, target: &Target) -> Vec<(u16, u16)> {
        let dest = &self.function.blocks[self.index_of(target.block)];
        target
            .args
            .iter()
            .zip(&dest.params)
            .filter(|(_, (param, _))| !self.dead[param.0 as usize])
            .map(|(arg, (param, _))| (self.slot(*param), self.slot(*arg)))
            .filter(|(dst, src)| dst != src)
            .collect()
    }

    /// Emits the parallel move from edge arguments to block parameters. Returns whether
    /// any instruction was emitted.
    fn moves(&mut self, target: &Target) -> bool {
        let mut pending = self.pending(target);
        let emitted = !pending.is_empty();
        while !pending.is_empty() {
            // A move is safe when no other pending move still reads its destination.
            let ready = pending
                .iter()
                .position(|&(dst, _)| !pending.iter().any(|&(_, src)| src == dst));
            match ready {
                Some(i) => {
                    let (dst, src) = pending.swap_remove(i);
                    self.emit(Insn::Move { dst, src });
                }
                None => {
                    // Every destination is still needed: a cycle. Park one in the temp.
                    let (dst, _) = pending[0];
                    let temp = self.temp as u16;
                    self.emit(Insn::Move { dst: temp, src: dst });
                    for (_, src) in pending.iter_mut() {
                        if *src == dst {
                            *src = temp;
                        }
                    }
                }
            }
        }
        emitted
    }
}

/// Turns each loop latch `add.imm i, i, k` (or `inc i, i`) + `jump` to the loop's `jnl i, n` into
/// `Insn::AddLoop`, when the loop's exit is the instruction after the `jump`. The `jump`
/// stays, for `AddLoop` to fall back on and for whatever else jumps there.
fn latches(code: &mut [Insn], entry: usize) {
    for at in entry + 1..code.len() {
        let Insn::Jump { target } = code[at] else { continue };
        let test = target as usize;
        if test < entry || test >= at - 1 {
            continue;
        }
        let (Insn::JumpIfNotLessNum { a, b, target: exit } | Insn::JumpIfNotLess { a, b, target: exit }) = code[test] else {
            continue;
        };
        let (add, dst, from, imm) = match code[at - 1] {
            Insn::AddImm { dst, a, imm, .. } => (true, dst, a, imm),
            Insn::Inc { dst, src } => (false, dst, src, 1),
            _ => continue,
        };
        if target_of(test, exit) != at + 1 || dst != a || from != a || a == b {
            continue;
        }
        let (Ok(step), Ok(body)) = (i8::try_from(imm), i16::try_from(test as isize + 1 - (at - 1) as isize)) else {
            continue;
        };
        code[at - 1] = match add {
            true => Insn::AddLoop { reg: a, limit: b, step, body },
            false => Insn::IncLoop { reg: a, limit: b, step, body },
        };
    }
}

/// Marks each `new` whose object goes straight to its constructor's `CallThis` and whose
/// result straight to `ConstructResult`, as the front end lowers `new F(...)`: the
/// threaded interpreter may then do the three at once.
fn fused_news(code: &mut [Insn], operands: &[u32], entry: usize) {
    for at in entry..code.len().saturating_sub(2) {
        let Insn::NewObjectProto { dst: object, proto, callee, .. } = code[at] else { continue };
        if callee == NO_CALLEE {
            continue;
        }
        let Insn::CallThis { dst: result, args } = code[at + 1] else { continue };
        let Insn::ConstructResult { value, obj, .. } = code[at + 2] else { continue };
        let call = operands.get(args as usize..args as usize + 2);
        if call == Some(&[u32::from(callee), u32::from(object)]) && value == result && obj == object {
            code[at] = Insn::NewObjectProto { fused: true, dst: object, proto, callee };
        }
    }
}

/// Marks each `GetProp` with another, or a `Branch` on what it got, right after it.
fn fused_gets(code: &mut [Insn], entry: usize) {
    for at in entry..code.len().saturating_sub(1) {
        let Insn::GetProp { dst, site } = code[at] else { continue };
        match code[at + 1] {
            Insn::GetProp { .. } => code[at] = Insn::GetPropGet { dst, site },
            Insn::Branch { cond, .. } if cond == dst => code[at] = Insn::GetPropBranch { dst, site },
            _ => {}
        }
    }
}

/// Marks each `GetCell` with another right after it, or with what adds one to the same cell.
fn fused_cells(code: &mut [Insn], entry: usize) {
    for at in entry..code.len().saturating_sub(1) {
        let Insn::GetCell { dst, slot } = code[at] else { continue };
        match code[at + 1] {
            Insn::GetCell { .. } => code[at] = Insn::GetCellGet { dst, slot },
            Insn::Inc { dst: more, src } if src == dst => {
                if let Some(&Insn::SetCell { slot: back, src }) = code.get(at + 2)
                    && back == slot
                    && src == more
                {
                    code[at] = Insn::GetCellInc { dst, slot };
                }
            }
            _ => {}
        }
    }
}

/// Marks each `GetGlobal` whose value is the key of a `GetIndex` right after it
/// (`state[kState]`), or the object of a `GetProp`.
fn fused_globals(code: &mut [Insn], sites: &[Site], entry: usize) {
    for at in entry..code.len().saturating_sub(1) {
        let Insn::GetGlobal { dst, cell } = code[at] else { continue };
        match code[at + 1].plain() {
            Insn::GetIndex { key, obj, .. } if key == dst && obj != dst => code[at] = Insn::GetGlobalIndex { dst, cell },
            Insn::GetProp { site, .. } if sites.get(site as usize).is_some_and(|site| site.obj == dst) => {
                code[at] = Insn::GetGlobalProp { dst, cell };
            }
            _ => {}
        }
    }
}

/// How two numbers are ordered, a bit each: none is set when one is NaN.
pub(crate) mod order {
    pub(crate) const LESS: i8 = 1;
    pub(crate) const EQUAL: i8 = 2;
    pub(crate) const GREATER: i8 = 4;
    /// In `Insn::JumpIfOrder`: it jumps when none of the others hold, so on NaN too.
    pub(crate) const FAILS: i8 = 8;
    /// In `Insn::JumpIfOrder`: the constant is that many times 256.
    pub(crate) const PAGES: i8 = 16;

    /// The orders of `b` and `a` for those of `a` and `b`.
    pub(crate) fn turned(passes: i8) -> i8 {
        passes & EQUAL | (passes & LESS) << 2 | (passes & GREATER) >> 2
    }

    /// The constant of a `JumpIfOrder`.
    #[inline(always)]
    pub(crate) fn constant(test: i8, imm: i16) -> i32 {
        i32::from(imm) << if test & PAGES == 0 { 0 } else { 8 }
    }

    /// `value` as the constant of a `JumpIfOrder`: `PAGES` or nothing, and `imm`.
    pub(crate) fn held(value: f64) -> Option<(i8, i16)> {
        let int = crate::value::Val::num_compact(value).as_int()?;
        match i16::try_from(int) {
            Ok(imm) => Some((0, imm)),
            Err(_) => i16::try_from(int >> 8).ok().filter(|_| int & 0xff == 0).map(|imm| (PAGES, imm)),
        }
    }

    /// Whether a `JumpIfOrder` on `a` and its constant jumps.
    #[inline(always)]
    pub(crate) fn jumps<T: PartialOrd>(test: i8, a: T, b: T) -> bool {
        (test & of(a, b) != 0) != (test & FAILS != 0)
    }

    #[inline(always)]
    pub(crate) fn of<T: PartialOrd>(a: T, b: T) -> i8 {
        i8::from(a < b) * LESS | i8::from(a == b) * EQUAL | i8::from(a > b) * GREATER
    }
}

/// Marks each small `Int` that is only there to be compared with, right before the comparison
/// and the jump that depends on it: `ch >= 65` is then one step. So is `list[0]`.
fn fused_tests(code: &mut [Insn], entry: usize) {
    use order::{EQUAL, GREATER, LESS};
    for at in entry..code.len().saturating_sub(1) {
        let Insn::Int { dst, value } = code[at] else { continue };
        if let Insn::GetIndex { key, obj, .. } = code[at + 1]
            && key == dst
            && obj != dst
        {
            code[at] = Insn::IntIndex { dst, value };
            continue;
        }
        let Ok(imm) = i16::try_from(value) else { continue };
        let (passes, result, a, b) = match code[at + 1] {
            Insn::Less { dst, a, b } | Insn::LessNum { dst, a, b } => (LESS, Some(dst), a, b),
            Insn::LessEq { dst, a, b } | Insn::LessEqNum { dst, a, b } => (LESS | EQUAL, Some(dst), a, b),
            Insn::Greater { dst, a, b } => (GREATER, Some(dst), a, b),
            Insn::GreaterEq { dst, a, b } => (GREATER | EQUAL, Some(dst), a, b),
            Insn::JumpIfNotLess { a, b, .. } | Insn::JumpIfNotLessNum { a, b, .. } => (LESS, None, a, b),
            Insn::JumpIfNotGreater { a, b, .. } => (GREATER, None, a, b),
            _ => continue,
        };
        let (a, test) = match (a == dst, b == dst) {
            (false, true) => (a, passes),
            // `65 <= ch`: the other way round.
            (true, false) => (b, order::turned(passes)),
            _ => continue,
        };
        code[at] = match (result, code.get(at + 2)) {
            (None, _) => Insn::IntJump { test, dst, a, imm },
            (Some(result), Some(Insn::Branch { cond, .. })) if *cond == result => Insn::IntTest { test, dst, a, imm },
            _ => continue,
        };
    }
}

/// `This::stores` of a function that is no initializer.
pub(crate) const NO_INIT: i8 = -1;

/// A call of the function at `entry` when that is `this.a = p; this.b = 0; this.c = []; ...`: its
/// stores into `object`, or none when it does nothing, with `argument` for its parameters. See
/// [initializer].
#[inline(always)]
pub(crate) fn stores(program: &crate::Program, heap: &mut crate::heap::Heap, sites: &[Site], entry: u32, object: crate::Val, argument: impl Fn(usize) -> Option<crate::Val>) -> Option<()> {
    // `this`, the stores, then `return undefined` (see [initializer]). A function
    // left for later has no code there.
    let entry = entry as usize;
    let Insn::This { stores, skip, .. } = program.code.get(entry)?.get() else {
        return None;
    };
    let stores = usize::try_from(stores).ok()?;
    let start = entry + 1 + usize::from(skip);
    let body = program.code.get(start..start + stores)?;
    // A loop, not an iterator with a closure: LLVM leaves the closure a call.
    let mut body = body.iter();
    while let Some(insn) = body.next() {
        let mut insn = insn.get();
        let mut made = None;
        // The usual one, a parameter's, first.
        if !matches!(insn, Insn::SetProp { .. } | Insn::DefineProp { .. }) {
            made = Some(match insn {
                Insn::Int { value, .. } => crate::Val::int(value),
                Insn::Num { value, .. } => crate::Val::num(*program.nums.get(value as usize)?),
                Insn::Str { value, .. } => program.string_constant(value)?,
                Insn::ShortStr { units, .. } => crate::Val::short(crate::value::Short::from_padded(units)),
                Insn::Bool { value, .. } => crate::Val::bool(value),
                Insn::Null { .. } => crate::Val::NULL,
                Insn::Undef { .. } => crate::Val::UNDEFINED,
                Insn::NewObject { .. } => heap.try_new_object()?,
                Insn::NewArray { .. } => heap.try_new_array(0)?.0,
                _ => return None,
            });
            insn = body.next()?.get();
        }
        let (Insn::SetProp { src, site } | Insn::DefineProp { src, site }) = insn else { return None };
        let value = match made {
            Some(made) => made,
            None => argument(usize::from(src))?,
        };
        heap.set_cached(object, sites.get(site as usize)?.ic, value)?;
    }
    Some(())
}

/// Whether the function at `entry` is one [stores] does.
pub(crate) fn only_stores(program: &crate::Program, entry: u32) -> bool {
    matches!(program.code.get(entry as usize).map(|insn| insn.get()), Some(Insn::This { stores, .. }) if stores >= 0)
}

/// What [stores] did to an object that had structure `from`, as one step for the next one, when
/// every store of it added a field.
pub(crate) fn plan_of(program: &crate::Program, sites: &[Site], entry: u32, func: u32, from: u32) -> Option<(Does, Sources)> {
    let entry = entry as usize;
    let Insn::This { stores, skip, .. } = program.code.get(entry)?.get() else {
        return None;
    };
    let start = entry + 1 + usize::from(skip);
    let mut body = program.code.get(start..start + usize::try_from(stores).ok()?)?.iter();
    let (mut shape, mut chain, mut first, mut len) = (from, Chain::ALWAYS, 0, 0);
    let mut sources = NO_SOURCES;
    while let Some(insn) = body.next() {
        let mut insn = insn.get();
        let made = match insn {
            Insn::Int { value, .. } => Some(Source::Value(crate::Val::int(value))),
            Insn::Num { value, .. } => Some(Source::Value(crate::Val::num(*program.nums.get(value as usize)?))),
            Insn::Str { value, .. } => Some(Source::Value(program.string_constant(value)?)),
            Insn::ShortStr { units, .. } => Some(Source::Value(crate::Val::short(crate::value::Short::from_padded(units)))),
            Insn::Bool { value, .. } => Some(Source::Value(crate::Val::bool(value))),
            Insn::Null { .. } => Some(Source::Value(crate::Val::NULL)),
            Insn::Undef { .. } => Some(Source::Value(crate::Val::UNDEFINED)),
            Insn::NewObject { .. } => Some(Source::Object),
            Insn::NewArray { .. } => Some(Source::Array),
            _ => None,
        };
        if made.is_some() {
            insn = body.next()?.get();
        }
        let (Insn::SetProp { src, site } | Insn::DefineProp { src, site }) = insn else { return None };
        let ic = sites.get(site as usize)?.ic;
        let value = made.unwrap_or(Source::Argument(src));
        if ic.shape != shape {
            return None;
        }
        // A second store of a field it added: only the last value shows.
        if ic.next == shape {
            *sources.get_mut(..len)?.get_mut(ic.slot.checked_sub(first)? as usize)? = value;
            continue;
        }
        if len == 0 {
            (first, chain) = (ic.slot, ic.chain);
        }
        if ic.slot != first + len as u32 || ic.chain != chain {
            return None;
        }
        *sources.get_mut(len)? = value;
        (shape, len) = (ic.next, len + 1);
    }
    Some((Does::Store { func, shape, chain, at: first, len: u8::try_from(len).ok()? }, sources))
}

/// Counts, in `This::stores`, the instructions of a function that is `this.a = p; this.b = 0;
/// this.c = []; ...; return undefined` for parameters, constants, `{}` and `[]`: a constructor
/// a fused `new` may run without a frame. A value that is not a parameter is made right
/// before the `SetProp` or `DefineProp` that stores it.
fn initializer(out: &mut Lowered, entry: usize, params: usize) {
    let Some(&Insn::This { dst: this, .. }) = out.code.get(entry) else { return };
    let mut start = entry + 1;
    if let Some(&Insn::JumpIfNotIs { value, test: immediate::PRIMITIVE, target }) = out.code.get(start)
        && value == this
    {
        start = target_of(start, target);
    }
    let mut end = start;
    let mut made = None;
    loop {
        let Some(&insn) = out.code.get(end) else { return };
        made = match insn {
            Insn::SetProp { src, site } | Insn::DefineProp { src, site }
                if out.sites.get(site as usize).is_some_and(|s| s.obj == this) =>
            {
                if made.map_or(usize::from(src) >= params, |made| made != src) {
                    return;
                }
                None
            }
            Insn::ReturnIs { value: Plain::Undefined } if made.is_none() => break,
            _ if made.is_some() => return,
            Insn::NewArray { dst, items } if out.operands.get(items as usize) == Some(&0) => Some(dst),
            Insn::Int { dst, .. }
            | Insn::Num { dst, .. }
            | Insn::Str { dst, .. }
            | Insn::ShortStr { dst, .. }
            | Insn::Bool { dst, .. }
            | Insn::Null { dst }
            | Insn::Undef { dst }
            | Insn::NewObject { dst } => Some(dst),
            _ => return,
        };
        end += 1;
    }
    if let (Ok(stores), Ok(skip)) = (i8::try_from(end - start), u16::try_from(start - entry - 1)) {
        out.code[entry] = Insn::This { stores, dst: this, skip };
    }
}

fn target_of(pc: usize, offset: i16) -> usize {
    target(pc, offset.into())
}

/// `units` as `Insn::ShortStr` has them, if it can.
fn short_units(units: &[u16]) -> Option<[u8; MAX_SHORT]> {
    let mut short = [0; MAX_SHORT];
    if units.is_empty() || units.len() > MAX_SHORT || units.iter().any(|&unit| unit == 0 || unit > 0xff) {
        return None;
    }
    crate::value::narrow(units, &mut short);
    Some(short)
}

/// The offset of a `Switch` slot without a case: no instruction is that far.
pub(crate) const EMPTY_CASE: i32 = i32::MIN;

/// Points `field` of the instruction at `pc` at `target`: as the pc itself in `Jump`, as
/// an offset from `pc` everywhere else.
fn patch(out: &mut Lowered, pc: usize, field: Field, target: usize) -> Result<(), RunError> {
    let offset = target as isize - pc as isize;
    if let Field::Operand(at) = field {
        let offset = i32::try_from(offset).map_err(|_| RunError::Fault(Fault::JumpTooFar))?;
        out.operands[at] = offset as u32;
        return Ok(());
    }
    let insn = &mut out.code[pc];
    let short = || {
        i16::try_from(offset)
            .map_err(|_| RunError::Fault(Fault::BranchTooFar))
    };
    match (insn, field) {
        (Insn::TryEnter { target: to, .. }, Field::Catch) | (Insn::Jump { target: to }, Field::Jump) => {
            *to = u32::try_from(target)
                .map_err(|_| RunError::Fault(Fault::JumpTooFar))?
        }
        (Insn::Branch { on_true: to, .. }, Field::True)
        | (Insn::GuardOne { on_match: to, .. }, Field::True)
        | (Insn::Branch { on_false: to, .. }, Field::False)
        | (Insn::GuardOne { on_other: to, .. }, Field::False)
        | (Insn::JumpIfNotLess { target: to, .. }, Field::False)
        | (Insn::JumpIfNotGreater { target: to, .. }, Field::False)
        | (Insn::JumpIfNotLessNum { target: to, .. }, Field::False)
        | (Insn::JumpIfNotStrictEq { target: to, .. }, Field::False)
        | (Insn::JumpIfStrictEq { target: to, .. }, Field::False)
        | (Insn::JumpIfNotIs { target: to, .. }, Field::False)
        | (Insn::JumpIfIs { target: to, .. }, Field::False)
        | (Insn::JumpIfOrder { target: to, .. }, Field::False) => *to = short()?,
        _ => unreachable!("fixup does not match instruction"),
    }
    Ok(())
}

/// Calls `each` with every register `op` reads, in order. Lowering asks several times per
/// instruction, so it makes no list.
fn operands(op: &Op, mut each: impl FnMut(Reg)) {
    match op {
        Op::ToValue(a)
        | Op::Truthy(a)
        | Op::Primitive(a)
        | Op::PlainPart(a)
        | Op::JsNeg(a)
        | Op::NumberNeg(a)
        | Op::Not(a)
        | Op::TypeOf(a)
        | Op::JsBitNot(a)
        | Op::JsUnary(_, a) => each(*a),
        Op::LocalInit(_, a)
        | Op::LocalSet(_, a)
        | Op::TypedSet(_, a)
        | Op::GlobalInit(_, a)
        | Op::GlobalSet(_, a) => each(*a),
        Op::JsAdd(a, b)
        | Op::NumberAdd(a, b)
        | Op::NumberSub(a, b)
        | Op::NumberMul(a, b)
        | Op::NumberDiv(a, b)
        | Op::NumberLess(a, b)
        | Op::StringAdd(a, b)
        | Op::JsSub(a, b)
        | Op::JsMul(a, b)
        | Op::JsDiv(a, b)
        | Op::JsLess(a, b)
        | Op::JsGreater(a, b)
        | Op::JsLessEq(a, b)
        | Op::JsGreaterEq(a, b)
        | Op::NumberLessEq(a, b)
        | Op::JsRem(a, b)
        | Op::NumberRem(a, b)
        | Op::StrictEq(a, b)
        | Op::LooseEq(a, b)
        | Op::JsNumeric(_, a, b)
        | Op::GetIndex(a, b)
        | Op::HasProp(a, b)
        | Op::SetProp(a, _, b)
        | Op::DefineProp(a, _, b) => [*a, *b].into_iter().for_each(each),
        Op::GetProp(a, _)
        | Op::WithHas(a, _)
        | Op::NewPrototype(a)
        | Op::IterLen(a)
        | Op::NewObjectProto(a)
        | Op::MakeClass(a)
        | Op::Suspend(a)
        | Op::Yield(a) => each(*a),
        Op::Resume(a, b, c) => [*a, *b, *c].into_iter().for_each(each),
        Op::ConstructResult(a, b)
        | Op::NewInstance(a, b)
        | Op::InstanceOf(a, b)
        | Op::ArrayPush(a, b)
        | Op::ArrayExtend(a, b)
        | Op::CopyProps {
            target: a, src: b, ..
        } => [*a, *b].into_iter().for_each(each),
        Op::CallSpread { callee, this, args, lead } => {
            [*callee, *this, *args].into_iter().chain(lead.iter().copied()).for_each(each)
        }
        Op::CallForward { callee, this, given } => {
            [*callee, *this, *given].into_iter().for_each(each)
        }
        Op::CallMethodSpread { object, args, .. } => [*object, *args].into_iter().for_each(each),
        Op::Intrinsics(regs) | Op::NewArray(regs) => regs.iter().copied().for_each(each),
        Op::Native { args, .. } | Op::AsyncStep { args, .. } | Op::Call { args, .. } | Op::HostCall { args, .. } => args.iter().copied().for_each(each),
        Op::CallThis { callee, this, args } => [*callee, *this].into_iter().chain(args.iter().copied()).for_each(each),
        Op::CallMethod { object, args, .. } => std::iter::once(*object).chain(args.iter().copied()).for_each(each),
        Op::SetIndex(a, b, c) => [*a, *b, *c].into_iter().for_each(each),
        Op::CallValue { callee, args } | Op::FreeGet { callee, args, .. } | Op::FreeSet { callee, args, .. } => std::iter::once(*callee).chain(args.iter().copied()).for_each(each),
        Op::ConstNumber(_)
        | Op::ConstBigInt(_)
        | Op::ConstString(_)
        | Op::Undefined
        | Op::Null
        | Op::ConstBoolean(_)
        | Op::LocalDeclare(_)
        | Op::LocalGet(_)
        | Op::GlobalGet(_)
        | Op::TypedGet(..)
        | Op::Closure { .. }
        | Op::TryEnter(..)
        | Op::TryExit(_)
        | Op::ArmSuper
        | Op::This
        | Op::Callee
        | Op::ResumeMode
        | Op::Stack
        | Op::NewObject => {}
    }
}

/// No slot, register or block, where a table has one or none.
const NONE: u32 = u32::MAX;

/// Register and block numbers are indexes into tables. The compiler numbers them from 0;
/// IR written by hand may not, and this is the most memory it can ask for.
const MAX_NUMBER: u32 = 1 << 24;

/// How long tables indexed by `function`'s registers, and by its blocks, are.
/// Per register: whether it is a block parameter in name only. The IR passes values on
/// under their own registers where a guard can resume the generic copy (`then ^16 %49
/// %50`, `jump ^9 %18 %19`); a block that never reads one needs neither the move nor
/// the slot. Such a register is defined by one instruction, is not a parameter of that
/// instruction's block, and is read only after it, in that block.
fn dead_params(function: &Function, reg_count: usize) -> Vec<bool> {
    // Per register: the (block, instruction) defining it; [NONE] for none, or for more
    // than one.
    let mut def = vec![(NONE, 0usize); reg_count];
    let mut defs = vec![0u8; reg_count];
    let mut param = vec![false; reg_count];
    for (bi, block) in function.blocks.iter().enumerate() {
        for &(reg, _) in &block.params {
            param[reg.0 as usize] = true;
        }
        for (ii, instruction) in block.instructions.iter().enumerate() {
            let at = instruction.dst.0 as usize;
            def[at] = (bi as u32, ii);
            defs[at] = defs[at].saturating_add(1);
        }
    }
    let mut dead: Vec<bool> = (0..reg_count).map(|reg| param[reg] && defs[reg] == 1).collect();
    for (bi, block) in function.blocks.iter().enumerate() {
        let bi = bi as u32;
        for &(reg, _) in &block.params {
            if def[reg.0 as usize].0 == bi {
                dead[reg.0 as usize] = false;
            }
        }
        for (ii, instruction) in block.instructions.iter().enumerate() {
            operands(&instruction.op, |reg| {
                let (block, at) = def[reg.0 as usize];
                if block != bi || at >= ii {
                    dead[reg.0 as usize] = false;
                }
            });
        }
        reads(&block.terminator, |reg| {
            if def[reg.0 as usize].0 != bi {
                dead[reg.0 as usize] = false;
            }
        });
    }
    dead
}

fn numbers(function: &Function) -> Result<(usize, usize), RunError> {
    let (mut regs, mut blocks) = (0, 0);
    let mut reg = |reg: Reg| regs = regs.max(reg.0);
    for block in &function.blocks {
        blocks = blocks.max(block.id.0);
        block.params.iter().for_each(|&(param, _)| reg(param));
        block.instructions.iter().for_each(|instruction| reg(instruction.dst));
    }
    // What is read is defined (`verify`), so these are all.
    if regs >= MAX_NUMBER || blocks >= MAX_NUMBER {
        return Err(RunError::Fault(Fault::RegisterNumbers));
    }
    Ok((regs as usize + 1, blocks as usize + 1))
}

/// What becomes of an instruction, by its position in the function.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    Emit,
    /// The rest parameter already holds the length.
    RestLength,
    /// Emits nothing in place: hoisted or folded.
    Skip,
    /// Reads or writes a local known to be initialized, or initializes one whose
    /// declaration was skipped: no TDZ check.
    Unchecked,
}

/// How a block's branch is decided. The instructions that only compute its condition are
/// part of it.
#[derive(Clone, Copy)]
struct Test {
    /// The first of those instructions, or how many the block has.
    from: usize,
    by: By,
    /// The edges change places.
    negated: bool,
}

#[derive(Clone, Copy)]
enum By {
    /// Whether the register's value is truthy.
    Truth(Reg),
    /// The comparison at `from`.
    Compare,
    /// Whether the register's value passes a test (see `immediate`), which is the
    /// comparison at `from`.
    Is(Reg, u16),
    /// How the register's number compares with a constant (see `Insn::JumpIfOrder`), which
    /// is the comparison at `from`.
    Order(Reg, i8, i16),
}

impl Test {
    /// `once`: whether a register is read once and is no block parameter.
    fn new(block: &Block, condition: Reg, once: impl Fn(Reg) -> bool) -> Test {
        let mut test = Test { from: block.instructions.len(), by: By::Truth(condition), negated: false };
        while let By::Truth(condition) = test.by
            && let Some(last) = test.from.checked_sub(1)
            && block.instructions[last].dst == condition
            && once(condition)
        {
            test.by = match block.instructions[last].op {
                Op::Truthy(value) => By::Truth(value),
                Op::Primitive(value) => By::Is(value, immediate::PRIMITIVE),
                Op::PlainPart(value) => By::Is(value, immediate::PLAIN_PART),
                Op::Not(value) => {
                    test.negated = !test.negated;
                    By::Truth(value)
                }
                Op::NumberLess(..) | Op::JsLess(..) | Op::JsGreater(..) | Op::StrictEq(..) => By::Compare,
                // Only with a constant, which the next loop finds.
                Op::LooseEq(a, b) if [a, b].into_iter().any(|reg| Self::constant(block, last, reg, true).is_some()) => By::Compare,
                Op::NumberLessEq(a, b) if [a, b].into_iter().any(|reg| Self::bound(block, last, reg).is_some()) => By::Compare,
                _ => break,
            };
            test.from = last;
        }
        test
    }

    /// The instruction that makes `reg` a constant `x === reg` can test for, before the one
    /// at `from`, and the test.
    fn constant(block: &Block, from: usize, reg: Reg, loose: bool) -> Option<(usize, u16)> {
        let at = block.instructions[..from].iter().rposition(|instruction| instruction.dst == reg)?;
        Some((at, immediate::of_constant(&block.instructions[at].op, loose)?))
    }

    /// The instruction that makes `reg` a constant `Insn::JumpIfOrder` can hold, before the one
    /// at `from`, and how it holds it.
    fn bound(block: &Block, from: usize, reg: Reg) -> Option<(usize, (i8, i16))> {
        let at = block.instructions[..from].iter().rposition(|instruction| instruction.dst == reg)?;
        let Op::ConstNumber(value) = block.instructions[at].op else { return None };
        Some((at, order::held(value)?))
    }

    /// Makes a comparison with a constant, or of `typeof`, part of the branch. Returns the
    /// instructions that only made its operands. `header`: a loop goes back to the block, whose
    /// `i < n` its latch then makes too, with `n` in a register (see [latches]).
    fn immediate(&mut self, block: &Block, header: bool, once: impl Fn(Reg) -> bool) -> [Option<usize>; 2] {
        let By::Compare = self.by else { return [None; 2] };
        let (a, b, loose) = match block.instructions[self.from].op {
            Op::StrictEq(a, b) => (a, b, false),
            Op::LooseEq(a, b) => (a, b, true),
            Op::NumberLess(a, b) | Op::NumberLessEq(a, b) => {
                let less = matches!(block.instructions[self.from].op, Op::NumberLess(..));
                let passes = if less { order::LESS } else { order::LESS | order::EQUAL };
                for (value, other, passes) in [(a, b, passes), (b, a, order::turned(passes))] {
                    if !(less && header && value == a)
                        && let Some((at, (pages, imm))) = Self::bound(block, self.from, other)
                    {
                        self.by = By::Order(value, passes | pages, imm);
                        return [once(other).then_some(at), None];
                    }
                }
                return [None; 2];
            }
            _ => return [None; 2],
        };
        for (value, other) in [(a, b), (b, a)] {
            if let Some((at, test)) = Self::constant(block, self.from, other, loose) {
                self.by = By::Is(value, test);
                return [once(other).then_some(at), None];
            }
        }
        // `typeof x === "name"`, either way round. With only the constant after it, `typeof`
        // reads what the branch would.
        for (kind, name) in [(a, b), (b, a)] {
            let made = |reg| block.instructions[..self.from].iter().rposition(|instruction| instruction.dst == reg);
            if let (Some(kind_at), Some(name_at)) = (made(kind), made(name))
                && kind_at.max(name_at) + 1 == self.from
                && (kind_at + 1 == self.from || name_at == kind_at + 1)
                && let (Op::TypeOf(value), Op::ConstString(units)) = (&block.instructions[kind_at].op, &block.instructions[name_at].op)
                && let Some(test) = immediate::of_type(units)
                && once(kind)
            {
                self.by = By::Is(*value, test);
                return [Some(kind_at), once(name).then_some(name_at)];
            }
        }
        [None; 2]
    }
}

/// Each local's slot. A parameter whose value only initializes a local, as every
/// function's `function f(x)` does, lends the local its slot: the copy at entry goes.
/// Only where nothing can tell: the local is not captured, is declared once, its
/// declaration emits nothing, and either the parameter is read nowhere else or the
/// local is never written again. No edge may lead back to the entry, whose arguments
/// would land in the parameters' slots.
fn param_locals(function: &Function, uses: &[u32], captured: &[bool], fates: &[Fate], starts: &[usize], first_local: u32, unset: &[bool]) -> Vec<u32> {
    // The cells a call puts there first, then the locals it has to clear.
    let mut slots: Vec<u32> = (0..function.locals).collect();
    let mut order = slots.clone();
    order.sort_by_key(|&local| if local < function.captures { 0 } else { 2 - u32::from(unset[local as usize]) });
    for (slot, local) in order.into_iter().enumerate() {
        slots[local as usize] = first_local + slot as u32;
    }
    let entry = &function.blocks[0];
    let reentered = function.blocks.iter().any(|block| block.terminator.targets().any(|target| target.block == entry.id));
    if reentered || entry.params.is_empty() {
        return slots;
    }
    let (mut writes, mut declares) = (vec![0u32; slots.len()], vec![0u32; slots.len()]);
    for instruction in function.blocks.iter().flat_map(|block| &block.instructions) {
        match instruction.op {
            Op::LocalInit(local, _) | Op::LocalSet(local, _) | Op::TypedSet(local, _) => writes[local as usize] += 1,
            Op::LocalDeclare(local) => declares[local as usize] += 1,
            _ => {}
        }
    }
    let mut lent = vec![false; entry.params.len()];
    // Declared and not written yet, by a declaration that emits nothing.
    let mut silent = vec![false; slots.len()];
    for (i, instruction) in entry.instructions.iter().enumerate() {
        match instruction.op {
            Op::LocalDeclare(local) => silent[local as usize] = fates[starts[0] + i] == Fate::Skip,
            Op::LocalInit(local, src) | Op::TypedSet(local, src) => {
                let local = local as usize;
                let Some(param) = entry.params.iter().position(|&(reg, _)| reg == src) else {
                    silent[local] = false;
                    continue;
                };
                if captured[local] || declares[local] != 1 || !silent[local] || lent[param] {
                    continue;
                }
                if uses[src.0 as usize] == 1 || writes[local] == 1 {
                    slots[local] = param as u32;
                    lent[param] = true;
                }
                silent[local] = false;
            }
            Op::LocalSet(local, _) => silent[local as usize] = false,
            _ => {}
        }
    }
    slots
}

struct Plan {
    /// Per register: the slot of the local it lives in, instead of its own, or [NONE].
    alias: Vec<u32>,
    fates: Vec<Fate>,
    hoist: Vec<(usize, usize, usize)>,
    tests: Vec<Option<Test>>,
    /// Per register: for a block parameter that shares the slot of its only incoming
    /// argument, that argument; for a constant made before, that one; else [NONE].
    coalesce: Vec<u32>,
    /// See [sources].
    sources: Vec<u32>,
    returned: Vec<Option<Plain>>,
    /// Per local: whether something may read it before anything sets or declares it.
    unset: Vec<bool>,
}

/// Chooses the peepholes. Every one is local to a block and leaves alone any register that
/// is also a block parameter, since an edge may write a parameter's slot.
fn plan(
    function: &Function,
    uses: &[u32],
    params: &[u32],
    captured: &[bool],
    index: &[u32],
    starts: &[usize],
    positions: usize,
) -> Plan {
    let mut plan = Plan {
        alias: vec![NONE; uses.len()],
        fates: vec![Fate::Emit; positions],
        hoist: Vec::new(),
        tests: vec![None; function.blocks.len()],
        coalesce: vec![NONE; uses.len()],
        sources: Vec::new(),
        returned: vec![None; uses.len()],
        unset: Vec::new(),
    };
    let used = |reg: Reg| uses[reg.0 as usize] > 0;
    let param = |reg: Reg| params[reg.0 as usize] > 0;
    let once = |reg: Reg| uses[reg.0 as usize] == 1 && !param(reg);
    // A constant the next instruction will hold as an immediate (see `immediate`): it costs
    // nothing in the loop, so it stays there.
    let held = |constant: &Instruction, next: Option<&Instruction>| {
        let Op::ConstNumber(value) = constant.op else { return false };
        let small = crate::value::Val::num_compact(value).as_int().is_some_and(|int| i16::try_from(int).is_ok());
        small
            && once(constant.dst)
            && matches!(next.map(|next| &next.op), Some(Op::JsAdd(_, b) | Op::NumberAdd(_, b) | Op::JsSub(_, b) | Op::NumberSub(_, b)
                | Op::JsMul(_, b) | Op::NumberMul(_, b) | Op::JsRem(_, b) | Op::NumberRem(_, b) | Op::StrictEq(_, b)) if *b == constant.dst)
    };
    // A constant only the block's last comparison reads, as [fused_tests] wants it.
    let tested = |block: &Block, i: usize, header: bool| {
        let [constant, next] = &block.instructions[i..] else { return false };
        let (Op::ConstNumber(value), Terminator::Branch { condition, .. }) = (&constant.op, &block.terminator) else { return false };
        let reads = match next.op {
            Op::JsLess(a, b) => a == constant.dst || b == constant.dst && !header,
            Op::JsLessEq(a, b) | Op::JsGreater(a, b) | Op::JsGreaterEq(a, b) => a == constant.dst || b == constant.dst,
            _ => false,
        };
        reads && once(constant.dst) && *condition == next.dst && matches!(order::held(*value), Some((0, _)))
    };
    let index_of = |target: &Target| index[target.block.0 as usize] as usize;
    let mut initialized = Initialized::new(function, captured, index_of, true);
    plan.unset = dead_stores(function, captured, index, starts, &mut initialized, &mut plan.fates, |reg| used(reg) || param(reg), once);
    // Blocks are laid out in source order, so a backward edge leads to a loop's first.
    let mut header = vec![false; function.blocks.len()];
    for (from, block) in function.blocks.iter().enumerate() {
        for to in block.terminator.targets().map(index_of).filter(|&to| to <= from) {
            header[to] = true;
        }
    }
    // A constant made only to be returned, here or by a block that does nothing else.
    for (from, block) in function.blocks.iter().enumerate() {
        let reg = match &block.terminator {
            Terminator::Return(reg) => *reg,
            Terminator::Jump(target) => {
                let to = &function.blocks[index_of(target)];
                let Terminator::Return(returned) = to.terminator else { continue };
                let Some(at) = to.params.iter().position(|&(param, _)| param == returned) else { continue };
                if !to.instructions.is_empty() {
                    continue;
                }
                target.args[at]
            }
            _ => continue,
        };
        if let Some(at) = block.instructions.iter().rposition(|instruction| instruction.dst == reg)
            && once(reg)
            && let Some(value) = Plain::of(&block.instructions[at].op)
        {
            plan.returned[reg.0 as usize] = Some(value);
            plan.fates[starts[from] + at] = Fate::Skip;
        }
    }
    let preheaders = preheaders(function, index);
    let mut constants = Vec::new();
    // Per register of the block at hand: the last instruction that reads it, the terminator
    // counting as one past the last, or the one that makes it.
    let mut last_use = vec![0usize; uses.len()];
    // Per local, while a block is read backwards: the first instruction whose reads come too
    // late for its value.
    let mut next_write = vec![usize::MAX; function.locals as usize];
    // Per local, while a block is read backwards: the next instruction that touches it.
    let mut next_touch = vec![NONE; function.locals as usize];
    for (index, block) in function.blocks.iter().enumerate() {
        let instructions = &block.instructions;
        // What each declaration's local is touched by next, the last declaration first.
        let mut declared = Vec::new();
        for (i, instruction) in instructions.iter().enumerate().rev() {
            if let Op::LocalDeclare(slot) = instruction.op {
                declared.push(next_touch[slot as usize]);
            }
            touches(&instruction.op, |slot| next_touch[slot as usize] = i as u32);
        }
        for instruction in instructions {
            touches(&instruction.op, |slot| next_touch[slot as usize] = NONE);
        }
        if let Terminator::Branch { condition, .. } = block.terminator {
            let mut test = Test::new(block, condition, once);
            for folded in test.immediate(block, header[index], once).into_iter().flatten() {
                plan.fates[starts[index] + folded] = Fate::Skip;
            }
            plan.tests[index] = Some(test);
        }

        // Where each local is written, as (instruction index, slot, the first instruction
        // whose reads come too late).
        let mut writes = Vec::new();
        initialized.enter(index);
        for (i, instruction) in instructions.iter().enumerate() {
            let fate = &mut plan.fates[starts[index] + i];
            match instruction.op {
                // Nothing touches the local between: the TDZ marker would never be
                // observed. A captured local keeps its declaration, which makes the
                // binding's fresh cell.
                Op::LocalDeclare(slot) if !used(instruction.dst) => {
                    let next = declared.pop().filter(|&at| at != NONE).map(|at| at as usize);
                    match next.map(|at| (at, &instructions[at].op)) {
                        Some((_, Op::TypedSet(..))) => *fate = Fate::Skip,
                        // The initialization becomes a plain store.
                        Some((at, Op::LocalInit(..))) if !captured[slot as usize] => {
                            *fate = Fate::Skip;
                            let init = &mut plan.fates[starts[index] + at];
                            if *init == Fate::Emit {
                                *init = Fate::Unchecked;
                            }
                        }
                        _ => {}
                    }
                }
                Op::LocalDeclare(_) => drop(declared.pop()),
                Op::LocalGet(slot) | Op::LocalSet(slot, _) if *fate == Fate::Emit && initialized.has(slot) => *fate = Fate::Unchecked,
                _ => {}
            }
            initialized.step(&instruction.op);
            let unchecked = plan.fates[starts[index] + i] == Fate::Unchecked;
            match instruction.op {
                Op::TypedSet(slot, src) | Op::LocalInit(slot, src) | Op::LocalSet(slot, src)
                    if (unchecked || matches!(instruction.op, Op::TypedSet(..)))
                        && let Some(at) = producer(instructions, &plan.fates[starts[index]..], i, slot)
                        && instructions[at].dst == src
                        && once(src)
                        && !used(instruction.dst)
                        && let Some(fold) = foldable(&instructions[at].op) =>
                {
                    // The producer writes the local itself, an instruction or two earlier.
                    plan.alias[src.0 as usize] = slot;
                    plan.fates[starts[index] + i] = Fate::Skip;
                    writes.push((at, slot, if fold == Fold::Shared { i } else { at }));
                }
                Op::TypedSet(slot, _)
                | Op::LocalDeclare(slot)
                | Op::LocalInit(slot, _)
                | Op::LocalSet(slot, _) => writes.push((i, slot, i + 1)),
                _ => {}
            }
        }

        for (i, instruction) in instructions.iter().enumerate() {
            operands(&instruction.op, |reg| last_use[reg.0 as usize] = i);
            last_use[instruction.dst.0 as usize] = i;
        }
        reads(&block.terminator, |reg| last_use[reg.0 as usize] = instructions.len());
        // A local is read where it is, if nothing writes it before the last use.
        writes.sort_by_key(|&(at, ..)| at);
        let mut after = writes.iter().rev().peekable();
        for (i, instruction) in instructions.iter().enumerate().rev() {
            while let Some(&(_, slot, late)) = after.next_if(|&&(at, ..)| at > i) {
                let next = &mut next_write[slot as usize];
                *next = late.min(*next);
            }
            let slot = match instruction.op {
                Op::TypedGet(slot, _) => slot,
                Op::LocalGet(slot) if plan.fates[starts[index] + i] == Fate::Unchecked => slot,
                _ => continue,
            };
            let reg = instruction.dst;
            if !param(reg) && used(reg) && last_use[reg.0 as usize] < next_write[slot as usize] {
                plan.alias[reg.0 as usize] = slot;
            }
        }
        for &(_, slot, _) in &writes {
            next_write[slot as usize] = usize::MAX;
        }

        for (i, instruction) in instructions.iter().enumerate() {
            let reg = instruction.dst;
            match instruction.op {
                _ if let Some(before) = preheaders[index]
                        && let Some(constant) = Constant::of(&instruction.op)
                        && plan.fates[starts[index] + i] == Fate::Emit
                        && !param(reg)
                        && used(reg)
                        && plan.alias[reg.0 as usize] == NONE
                        && !held(instruction, instructions.get(i + 1))
                        && !tested(block, i, header[index]) =>
                {
                    constants.push((before, constant, index, i));
                }
                _ => {}
            }
        }
    }

    // Each constant is made once at a place, whoever reads it.
    let mut some: HashMap<usize, HashSet<&Constant>> = HashMap::default();
    for (before, constant, ..) in &constants {
        if let Before::Some { header, .. } = before {
            some.entry(*header).or_default().insert(constant);
        }
    }
    let mut made: HashMap<(usize, &Constant), Reg> = HashMap::default();
    for (before, constant, block, i) in &constants {
        let place = match *before {
            Before::Always(place) => place,
            Before::Some { header, place } if some[&header].len() <= FEW => place,
            Before::Some { .. } => continue,
        };
        let reg = function.blocks[*block].instructions[*i].dst;
        plan.fates[starts[*block] + i] = Fate::Skip;
        match made.entry((place, constant)) {
            Entry::Occupied(first) => plan.coalesce[reg.0 as usize] = first.get().0,
            Entry::Vacant(first) => {
                first.insert(reg);
                plan.hoist.push((place, *block, *i));
            }
        }
    }

    // A value that arrives only to initialize a local arrives in it.
    for (index, block) in function.blocks.iter().enumerate().skip(1) {
        let from = starts[index];
        for (i, instruction) in block.instructions.iter().enumerate() {
            let fate = plan.fates[from + i];
            let (local, src) = match instruction.op {
                Op::LocalInit(local, src) | Op::LocalSet(local, src) if fate == Fate::Unchecked => (local, src),
                Op::TypedSet(local, src) if fate == Fate::Emit => (local, src),
                _ if fate == Fate::Skip => continue,
                _ => break,
            };
            let at = src.0 as usize;
            let arrives = block.params.iter().any(|&(param, _)| param == src);
            if !arrives || captured[local as usize] || uses[at] != 1 || params[at] != 1 || used(instruction.dst) || plan.alias[at] != NONE {
                break;
            }
            // Another parameter may come from the local, or live in it already.
            if block.params.len() == 1 {
                plan.alias[at] = local;
                plan.fates[from + i] = Fate::Skip;
            }
            break;
        }
    }

    plan.hoist.sort_by_key(|&(before, ..)| before);

    // A parameter that every edge gives the same register, or itself, is that register: the
    // edges then need no moves. This is what makes a guard's refined values free.
    if function.blocks.len() > 1 {
        plan.sources = sources(function, index);
    }
    for (at, &source) in plan.sources.iter().enumerate() {
        if source < MANY && plan.alias[source as usize] == NONE && plan.alias[at] == NONE {
            plan.coalesce[at] = source;
        }
    }
    plan
}

/// More than one register, in [sources].
const MANY: u32 = NONE - 1;

/// Per register: what the edges that make it as a block parameter give it, [MANY] when that
/// differs or something else makes it too, or [NONE] when no edge does. An edge that passes a
/// parameter on under its own name makes nothing.
fn sources(function: &Function, block_index: &[u32]) -> Vec<u32> {
    let mut sources = vec![NONE; numbers(function).map_or(0, |(regs, _)| regs)];
    let block = |id: vela_ir::BlockId| &function.blocks[block_index[id.0 as usize] as usize];
    let arrives = |target: &Target, sources: &mut [u32]| {
        for (arg, (param, _)) in target.args.iter().zip(&block(target.block).params).filter(|(arg, (param, _))| *arg != param) {
            let source = &mut sources[param.0 as usize];
            *source = if *source == NONE || *source == arg.0 { arg.0 } else { MANY };
        }
    };
    function.blocks.iter().flat_map(|block| block.terminator.targets()).for_each(|target| arrives(target, &mut sources));
    // A call gives those of the entry, and what is thrown those of a handler.
    let mut given: Vec<&Block> = function.blocks.first().into_iter().collect();
    for instruction in function.blocks.iter().flat_map(|block| &block.instructions) {
        if let Op::TryEnter(handler, _) = instruction.op {
            given.push(block(handler));
        }
        let source = &mut sources[instruction.dst.0 as usize];
        if *source != NONE {
            *source = MANY;
        }
    }
    for (param, _) in given.iter().flat_map(|block| &block.params) {
        sources[param.0 as usize] = MANY;
    }
    sources
}

/// Where each local not captured is written: `(local, position)`, in order.
fn local_writes(function: &Function, captured: &[bool], plan: &Plan, block_start: &[usize]) -> Vec<(u32, usize)> {
    let alias = &plan.alias;
    let mut writes = Vec::new();
    for (block, &start) in function.blocks.iter().zip(block_start) {
        writes.extend(block.params.iter().map(|(param, _)| (alias[param.0 as usize], start)));
        for (i, instruction) in block.instructions.iter().enumerate() {
            let at = start + 1 + i;
            if plan.fates[at] == Fate::Skip {
                continue;
            }
            match instruction.op {
                Op::LocalGet(_) | Op::TypedGet(..) => {}
                Op::LocalDeclare(local) | Op::LocalInit(local, _) | Op::LocalSet(local, _) | Op::TypedSet(local, _) => writes.push((local, at)),
                _ => writes.push((alias[instruction.dst.0 as usize], at)),
            }
        }
    }
    writes.retain(|&(local, _)| local != NONE && !captured[local as usize]);
    writes.sort_unstable();
    writes
}

/// Registers that share a slot since they are never live at once, and so save the moves of the
/// edges from one to the other: the arms of `a ? b : c` make their value where it is read.
struct Shared {
    /// Per register: the first of those it shares with, and the next; itself and [NONE] alone.
    first: Vec<u32>,
    next: Vec<u32>,
}

impl Shared {
    /// The most that share one slot: what each edge asks is quick.
    const MOST: usize = 16;

    fn members(&self, reg: usize) -> impl Iterator<Item = usize> {
        std::iter::successors(Some(self.first[reg]), |&reg| Some(self.next[reg as usize]).filter(|&next| next != NONE)).map(|reg| reg as usize)
    }

    /// Has `a` and `b` share, unless some of theirs are live at once.
    fn join(&mut self, a: usize, b: usize, intervals: &[(usize, usize)]) {
        if self.first[a] == self.first[b] || self.members(a).chain(self.members(b)).nth(Self::MOST).is_some() {
            return;
        }
        let apart = |a: usize, b: usize| intervals[a].1 < intervals[b].0 || intervals[b].1 < intervals[a].0;
        if !self.members(a).all(|a| self.members(b).all(|b| apart(a, b))) {
            return;
        }
        let first = self.first[a];
        let last = self.members(a).last().unwrap_or(a);
        self.next[last] = self.first[b];
        let mut at = self.first[b];
        while at != NONE {
            self.first[at as usize] = first;
            at = self.next[at as usize];
        }
    }
}

/// Which locals are initialized wherever control can have come from: reading or assigning
/// one needs no TDZ check. A captured one never is, since its cell can change in a call.
struct Initialized {
    /// Words per set, a bit per local.
    words: usize,
    /// Per block, the set at its start.
    starts: Vec<u64>,
    /// The set where the walk is.
    now: Vec<u64>,
    /// The locals not captured.
    known: Vec<u64>,
    set: bool,
}

impl Initialized {
    /// `set`: whether to find those initialized, or those declared and not initialized yet.
    fn new(function: &Function, captured: &[bool], index_of: impl Fn(&Target) -> usize, set: bool) -> Self {
        let words = captured.len().div_ceil(64);
        let mut known = vec![0; words];
        for (local, _) in captured.iter().enumerate().filter(|&(_, &captured)| !captured) {
            known[local / 64] |= 1 << (local % 64);
        }
        // Every set starts full and loses what some way in does not have.
        let mut all = Self { words, starts: known.repeat(function.blocks.len()), now: Vec::new(), known, set };
        if words == 0 {
            return all;
        }
        all.starts[..words].fill(0);
        let mut at = vec![NONE; numbers(function).map_or(0, |(_, blocks)| blocks)];
        for (index, block) in function.blocks.iter().enumerate() {
            at[block.id.0 as usize] = index as u32;
        }
        // A handler is entered from anywhere its region reaches.
        for instruction in function.blocks.iter().flat_map(|block| &block.instructions) {
            if let Op::TryEnter(handler, _) = instruction.op {
                let handler = at[handler.0 as usize] as usize;
                all.starts[handler * words..][..words].fill(0);
            }
        }
        loop {
            let mut again = false;
            for (from, block) in function.blocks.iter().enumerate() {
                all.enter(from);
                block.instructions.iter().for_each(|instruction| all.step(&instruction.op));
                for target in block.terminator.targets() {
                    let to = index_of(target);
                    for (start, now) in all.starts[to * words..][..words].iter_mut().zip(&all.now) {
                        let both = *start & now;
                        // Blocks after this one are still to come in this round.
                        again |= both != *start && to <= from;
                        *start = both;
                    }
                }
            }
            if !again {
                return all;
            }
        }
    }

    /// Goes to the start of a block.
    fn enter(&mut self, block: usize) {
        self.now.clear();
        self.now.extend_from_slice(&self.starts[block * self.words..][..self.words]);
    }

    fn has(&self, local: u32) -> bool {
        self.now[local as usize / 64] >> (local % 64) & 1 != 0
    }

    /// Goes past `op`. One that fails goes to a handler, where nothing is known.
    fn step(&mut self, op: &Op) {
        let (local, set) = match *op {
            Op::LocalDeclare(local) => (local, false),
            Op::LocalInit(local, _)
            | Op::LocalSet(local, _)
            | Op::LocalGet(local)
            | Op::TypedSet(local, _)
            | Op::TypedGet(local, _) => (local, true),
            _ => return,
        };
        let (word, bit) = (local as usize / 64, 1 << (local % 64));
        match set == self.set {
            true => self.now[word] |= bit & self.known[word],
            false => self.now[word] &= !bit,
        }
    }
}

/// The place in [Plan::hoist] of constants made before the first block.
const ENTRY: usize = 0;

/// Where the constants a block in a loop reads are made instead, once for all its rounds: at
/// the end of the block that leads into the loop, or at [ENTRY].
#[derive(Clone, Copy)]
enum Before {
    /// Every round comes to the block.
    Always(usize),
    /// Some do, of the loop with this header. Its constants may be made for nothing: that is
    /// worth it for a [FEW], not for those of every `case` in a scanner's `while (true)`.
    Some { header: usize, place: usize },
}

/// How many constants a loop has made before it that a round may not come to.
const FEW: usize = 16;

/// A constant, to find the same one again.
#[derive(PartialEq, Eq, Hash)]
enum Constant<'f> {
    Number(u64),
    BigInt(&'f str),
    String(&'f [u16]),
    Boolean(bool),
    Undefined,
    Null,
}

impl<'f> Constant<'f> {
    fn of(op: &'f Op) -> Option<Self> {
        Some(match op {
            Op::ConstNumber(value) => Self::Number(value.to_bits()),
            Op::ConstBigInt(digits) => Self::BigInt(digits),
            Op::ConstString(units) => Self::String(units),
            Op::ConstBoolean(value) => Self::Boolean(*value),
            Op::Undefined => Self::Undefined,
            Op::Null => Self::Null,
            _ => return None,
        })
    }
}

/// Per block, where its constants are made; `None` for one in no loop.
fn preheaders(function: &Function, block_index: &[u32]) -> Vec<Option<Before>> {
    let count = function.blocks.len();
    let index_of = |target: &Target| block_index[target.block.0 as usize] as usize;
    // Blocks are laid out in source order, so a backward edge spans a loop. Per block, the
    // end of the loop it is the header of.
    let mut end = vec![0; count];
    let mut loops = false;
    for (from, block) in function.blocks.iter().enumerate() {
        for to in block.terminator.targets().map(index_of).filter(|&to| to <= from) {
            end[to] = end[to].max(from + 1);
            loops = true;
        }
    }
    if !loops {
        return vec![None; count];
    }
    // Loops nest: one that starts in another ends in it.
    for header in (0..count).rev() {
        let mut inner = header + 1;
        while inner < end[header] {
            end[header] = end[header].max(end[inner]);
            inner = end[inner].max(inner + 1);
        }
    }
    // Per block, the header of the innermost loop it is in; per header, of the loop around.
    let (mut inside, mut around) = (vec![None; count], vec![None; count]);
    let mut open: Vec<usize> = Vec::new();
    for block in 0..count {
        while open.last().is_some_and(|&header| end[header] <= block) {
            open.pop();
        }
        if end[block] > 0 {
            around[block] = open.last().copied();
            open.push(block);
        }
        inside[block] = open.last().copied();
    }

    let dominators = Dominators::new(function, block_index);
    // Per header: the only block that leads to the loop from outside, [ENTRY] when there are
    // several; and the last block every round comes to.
    let (mut before, mut always) = (vec![None; count], vec![None; count]);
    for (from, block) in function.blocks.iter().enumerate() {
        let jumps = matches!(block.terminator, Terminator::Jump(_));
        let targets = block.terminator.targets().map(|target| (index_of(target), jumps));
        for (to, jumps) in targets.chain(handlers(block, block_index).map(|to| (to, false))) {
            if to <= from && end[to] > 0 {
                always[to] = Some(always[to].map_or(from, |other| dominators.common(other, from)));
            }
            let mut entered = inside[to];
            while let Some(header) = entered.filter(|&header| from < header || from >= end[header]) {
                let only = jumps && to == header && from < to && before[header].is_none();
                before[header] = Some(if only { from } else { ENTRY });
                entered = around[header];
            }
        }
    }

    (0..count)
        .map(|block| {
            let (mut place, mut at) = (None, block);
            while let Some(header) = inside[at]
                && let Some(last) = always[header]
                && dominators.dominates(header, last)
                && dominators.dominates(at, last)
            {
                let outside = before[header].unwrap_or(ENTRY);
                if outside == ENTRY {
                    // Made on every call: only for a loop every call may come to first.
                    if around[header].is_none() {
                        place = Some(ENTRY);
                    }
                    break;
                }
                (place, at) = (Some(outside), outside);
            }
            let header = inside[block]?;
            Some(match place {
                Some(place) => Before::Always(place),
                None if around[header].is_some() && before[header].is_none_or(|place| place == ENTRY) => return None,
                None => Before::Some { header, place: before[header].unwrap_or(ENTRY) },
            })
        })
        .collect()
}

/// The blocks where what `block` begins to `try` goes on when it throws.
fn handlers<'f>(block: &'f Block, block_index: &'f [u32]) -> impl Iterator<Item = usize> + 'f {
    block.instructions.iter().filter_map(|instruction| match instruction.op {
        Op::TryEnter(handler, _) => Some(block_index[handler.0 as usize] as usize),
        _ => None,
    })
}

/// Which blocks every way to a block goes through (Cooper, Harvey and Kennedy).
struct Dominators {
    /// Per block, the nearest one before it that does; itself for the first.
    nearest: Vec<usize>,
    /// Per block, its place in an order where a block comes after what dominates it; [LOST]
    /// for one nothing leads to.
    order: Vec<usize>,
}

const LOST: usize = usize::MAX;

impl Dominators {
    fn new(function: &Function, block_index: &[u32]) -> Self {
        let count = function.blocks.len();
        let next: Vec<Vec<usize>> = function
            .blocks
            .iter()
            .map(|block| block.terminator.targets().map(|target| block_index[target.block.0 as usize] as usize).chain(handlers(block, block_index)).collect())
            .collect();
        // Depth first; a block is done after all it leads to.
        let mut done = Vec::with_capacity(count);
        let mut seen = vec![false; count];
        seen[0] = true;
        let mut path = vec![(0, 0)];
        while let Some((block, way)) = path.last_mut() {
            match next[*block].get(*way) {
                Some(&to) => {
                    *way += 1;
                    if !std::mem::replace(&mut seen[to], true) {
                        path.push((to, 0));
                    }
                }
                None => {
                    done.push(*block);
                    path.pop();
                }
            }
        }
        let mut order = vec![LOST; count];
        for (place, &block) in done.iter().rev().enumerate() {
            order[block] = place;
        }
        let mut from = vec![Vec::new(); count];
        for &block in &done {
            for &to in &next[block] {
                from[to].push(block);
            }
        }
        let mut all = Self { nearest: vec![LOST; count], order };
        all.nearest[0] = 0;
        loop {
            let mut again = false;
            for &block in done.iter().rev().skip(1) {
                let known = from[block].iter().copied().filter(|&before| all.nearest[before] != LOST);
                let nearest = known.reduce(|a, b| all.common(a, b)).expect("a block before it in the order");
                again |= std::mem::replace(&mut all.nearest[block], nearest) != nearest;
            }
            if !again {
                return all;
            }
        }
    }

    /// The last block every way to `a` and every way to `b` goes through.
    fn common(&self, mut a: usize, mut b: usize) -> usize {
        if self.order[a] == LOST || self.order[b] == LOST {
            return 0;
        }
        while a != b {
            if self.order[a] > self.order[b] {
                a = self.nearest[a];
            } else {
                b = self.nearest[b];
            }
        }
        a
    }

    fn dominates(&self, a: usize, b: usize) -> bool {
        self.order[a] != LOST && self.common(a, b) == a
    }
}

/// Marks what a local's declaration or a store to it need not do: a store nothing reads, the
/// TDZ marker nothing asks about, and a read nothing uses. Also marks the initializations
/// that need no check, which is what makes most markers unasked. Returns which locals
/// something may read before anything sets or declares them.
#[expect(clippy::too_many_arguments)]
fn dead_stores(
    function: &Function,
    captured: &[bool],
    block_index: &[u32],
    starts: &[usize],
    initialized: &mut Initialized,
    fates: &mut [Fate],
    used: impl Fn(Reg) -> bool,
    once: impl Fn(Reg) -> bool,
) -> Vec<bool> {
    let index_of = |target: &Target| block_index[target.block.0 as usize] as usize;
    let pure = |op: &Op| {
        matches!(op, Op::ConstNumber(_) | Op::ConstString(_) | Op::ConstBigInt(_) | Op::ConstBoolean(_) | Op::Undefined | Op::Null)
    };
    let mut declared = Initialized::new(function, captured, index_of, false);
    let mut handlers = vec![false; function.blocks.len()];
    for (index, block) in function.blocks.iter().enumerate() {
        initialized.enter(index);
        declared.enter(index);
        for (i, instruction) in block.instructions.iter().enumerate() {
            let fate = &mut fates[starts[index] + i];
            match instruction.op {
                Op::LocalInit(local, _) if declared.has(local) => *fate = Fate::Unchecked,
                Op::LocalGet(local) | Op::LocalSet(local, _) if initialized.has(local) => *fate = Fate::Unchecked,
                Op::TryEnter(handler, _) => handlers[block_index[handler.0 as usize] as usize] = true,
                _ if pure(&instruction.op) && !used(instruction.dst) => *fate = Fate::Skip,
                _ => {}
            }
            initialized.step(&instruction.op);
            declared.step(&instruction.op);
        }
    }
    let words = declared.words;
    if words == 0 {
        return Vec::new();
    }
    let bit = |local: u32| (local as usize / 64, 1u64 << (local % 64));
    // Per block, the locals whose value there may still be read.
    let mut live = vec![0u64; words * function.blocks.len()];
    // Those a handler reads: an instruction that throws leads there.
    let mut caught = vec![0u64; words];
    let mut now = vec![0u64; words];
    // Goes back over a block; `last`: marks what is dead.
    let back = |index: usize, live: &[u64], caught: &[u64], now: &mut Vec<u64>, fates: &mut [Fate], last: bool| {
        let block = &function.blocks[index];
        now.copy_from_slice(caught);
        for target in block.terminator.targets() {
            for (now, live) in now.iter_mut().zip(&live[index_of(target) * words..]) {
                *now |= live;
            }
        }
        for (i, instruction) in block.instructions.iter().enumerate().rev() {
            let at = starts[index] + i;
            let unchecked = fates[at] == Fate::Unchecked;
            match instruction.op {
                Op::LocalGet(local) | Op::TypedGet(local, _) => {
                    let (word, bit) = bit(local);
                    if (unchecked || matches!(instruction.op, Op::TypedGet(..))) && !used(instruction.dst) {
                        if last {
                            fates[at] = Fate::Skip;
                        }
                    } else {
                        now[word] |= bit;
                    }
                }
                Op::LocalDeclare(local) | Op::LocalInit(local, _) | Op::LocalSet(local, _) | Op::TypedSet(local, _) => {
                    let (word, bit) = bit(local);
                    let cell = captured[local as usize] && !matches!(instruction.op, Op::LocalDeclare(_));
                    if cell || !unchecked && matches!(instruction.op, Op::LocalInit(..) | Op::LocalSet(..)) {
                        now[word] |= bit;
                        continue;
                    }
                    // `x = null` lets go of what `x` held.
                    let releases = matches!(instruction.op, Op::LocalSet(_, src) | Op::TypedSet(_, src)
                        if i.checked_sub(1).is_some_and(|made| {
                            let made = &block.instructions[made];
                            made.dst == src && matches!(made.op, Op::Null | Op::Undefined)
                        }));
                    let dead = now[word] & bit == 0 && !captured[local as usize] && !used(instruction.dst) && !releases;
                    now[word] &= !bit | caught[word];
                    if !last || !dead {
                        continue;
                    }
                    fates[at] = Fate::Skip;
                    if let Op::LocalInit(_, src) | Op::LocalSet(_, src) | Op::TypedSet(_, src) = instruction.op
                        && let Some(made) = i.checked_sub(1)
                        && block.instructions[made].dst == src
                        && once(src)
                        && pure(&block.instructions[made].op)
                    {
                        fates[at - 1] = Fate::Skip;
                    }
                }
                Op::Closure { ref captures, .. } => {
                    for &local in captures {
                        let (word, bit) = bit(local);
                        now[word] |= bit;
                    }
                }
                _ => {}
            }
        }
    };
    loop {
        let mut again = false;
        for index in (0..function.blocks.len()).rev() {
            back(index, &live, &caught, &mut now, fates, false);
            for (live, now) in live[index * words..].iter_mut().zip(&now) {
                again |= *live != *now;
                *live = *now;
            }
            if handlers[index] {
                for (caught, now) in caught.iter_mut().zip(&now) {
                    *caught |= now;
                }
            }
        }
        if !again {
            break;
        }
    }
    for index in 0..function.blocks.len() {
        back(index, &live, &caught, &mut now, fates, true);
    }
    (0..function.locals)
        .map(|local| {
            let (word, bit) = bit(local);
            live[word] & bit != 0
        })
        .collect()
}

/// Calls `each` with every register `terminator` reads, as `operands` does.
fn reads(terminator: &Terminator, mut each: impl FnMut(Reg)) {
    match terminator {
        Terminator::Return(reg)
        | Terminator::Throw(reg)
        | Terminator::Branch { condition: reg, .. }
        | Terminator::Switch { value: reg, .. } => each(*reg),
        Terminator::Guard { values, .. } => values.iter().copied().for_each(&mut each),
        Terminator::Jump(_) => {}
    }
    terminator.targets().flat_map(|target| &target.args).copied().for_each(each);
}

/// Calls `touched` with each local `op` reads, writes or captures.
fn touches(op: &Op, mut touched: impl FnMut(u32)) {
    match op {
        Op::LocalDeclare(s)
        | Op::LocalInit(s, _)
        | Op::LocalSet(s, _)
        | Op::LocalGet(s)
        | Op::TypedGet(s, _)
        | Op::TypedSet(s, _) => touched(*s),
        Op::Closure { captures, .. } => captures.iter().copied().for_each(touched),
        _ => {}
    }
}

/// How an instruction can write a local instead of a register of its own.
#[derive(PartialEq, Eq)]
enum Fold {
    /// Even one it reads: it reads all its operands before it writes.
    Shared,
    /// One it does not read: it can call code, and read operands again after.
    Apart,
}

/// For single-instruction producers that do not write if they throw.
/// The instruction before `i`, past the declaration of `slot` when that emits nothing:
/// what may write `slot`'s initial value in place.
fn producer(instructions: &[Instruction], fates: &[Fate], i: usize, slot: u32) -> Option<usize> {
    let before = i.checked_sub(1)?;
    match instructions[before].op {
        Op::LocalDeclare(declared) if declared == slot && fates[before] == Fate::Skip => before.checked_sub(1),
        _ => Some(before),
    }
}

fn foldable(op: &Op) -> Option<Fold> {
    Some(match op {
        Op::NumberAdd(..)
        | Op::NumberSub(..)
        | Op::NumberMul(..)
        | Op::NumberDiv(..)
        | Op::NumberRem(..)
        | Op::NumberNeg(..)
        | Op::NumberLess(..)
        | Op::NumberLessEq(..)
        | Op::StringAdd(..)
        | Op::JsAdd(..)
        | Op::JsSub(..)
        | Op::JsMul(..)
        | Op::JsDiv(..)
        | Op::JsRem(..)
        | Op::JsNumeric(..)
        | Op::JsBitNot(..)
        | Op::JsUnary(..)
        | Op::JsNeg(..)
        | Op::StrictEq(..)
        | Op::Not(..)
        | Op::Truthy(..)
        | Op::Primitive(..)
        | Op::PlainPart(..)
        | Op::TypeOf(..)
        | Op::ConstNumber(..)
        | Op::ConstBigInt(..)
        | Op::ConstString(..)
        | Op::ConstBoolean(..)
        | Op::Undefined
        | Op::Null
        | Op::GlobalGet(..)
        | Op::This
        | Op::NewObject => Fold::Shared,
        Op::JsLess(..)
        | Op::JsLessEq(..)
        | Op::JsGreater(..)
        | Op::JsGreaterEq(..)
        | Op::LooseEq(..)
        | Op::InstanceOf(..)
        | Op::HasProp(..)
        | Op::WithHas(..)
        | Op::GetProp(..)
        | Op::GetIndex(..)
        | Op::NewArray(..)
        | Op::Call { .. }
        | Op::CallValue { .. }
        | Op::CallThis { .. }
        | Op::CallMethod { .. }
        | Op::FreeGet { .. }
        | Op::FreeSet { .. }
        | Op::CallSpread { .. }
        | Op::CallForward { .. }
        | Op::CallMethodSpread { .. }
        | Op::HostCall { .. }
        | Op::Native { .. }
        | Op::AsyncStep { .. }
        | Op::ConstructResult(..) => Fold::Apart,
        _ => return None,
    })
}

#[cfg(test)]
#[test]
fn locations_are_kept_per_run() {
    let at = |line| Loc { line, column: 1, len: 1 };
    let locs = |lines: &[u32]| {
        let mut locs = Locs::default();
        lines.iter().for_each(|&line| locs.push(at(line)));
        locs
    };
    // A base whose own tables did not read, then code that did.
    let mut all = Locs { len: 2, ..Locs::default() };
    all.append(&locs(&[1, 1, 2]));
    all.append(&locs(&[2, 2, 3]));
    let lines: Vec<u32> = (0..9).map(|pc| all.get(pc).line).collect();
    assert_eq!(lines, [0, 0, 1, 1, 2, 2, 2, 3, 0]);
    assert_eq!(locs(&[1, 1, 2, 2]).since, 1);
}

#[cfg(test)]
#[test]
fn locations_read_back_as_they_were() {
    // Short and long runs, moves either way, the widest numbers and unknown locations.
    let mut seed = 7u32;
    let mut random = move |below: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % below
    };
    let (mut all, mut expected) = (Locs::default(), Vec::new());
    for _ in 0..40 {
        let mut part = Locs::default();
        for _ in 0..random(300) {
            let loc = match random(12) {
                0 => Loc::default(),
                1 => Loc { line: u32::MAX, column: u32::MAX, len: u32::MAX },
                _ => Loc { line: 1 + random(400), column: 1 + random(90_000), len: random(300) },
            };
            for _ in 0..=random(5) {
                part.push(loc);
                expected.push(loc);
            }
        }
        all.append(&part);
        let next = Loc { line: 3, column: 1, len: 1 };
        all.push(next);
        expected.push(next);
    }
    let mut out = Writer::default();
    all.write(&mut out);
    let read = Locs::read(&mut Reader { input: &out.out }).expect("what was written reads");
    for locs in [&all, &read] {
        assert!(expected.iter().enumerate().all(|(pc, &loc)| locs.get(pc) == loc));
        assert_eq!(locs.get(expected.len()), Loc::default());
    }
}
