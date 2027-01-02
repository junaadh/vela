//! Tail-call threaded interpreter: one handler per instruction, each ending by
//! jumping (`become`) straight into the next instruction's handler.

use vela_ir::Type;

use crate::heap::bigint::Arith;
use crate::heap::direct::Each;
use crate::heap::targets::Target;

use crate::{
    Fault, Exit, Host, Limits, Program, RunError, Vm,
    load::Insn,
    heap::{ClosureRec, direct::{Direct, Entry, Leaf}},
    value::{V, Val},
    Call, Frame, Made,
};

pub(crate) type Handler = for<'c, 'x, 'a> extern "rust-preserve-none" fn(
    &'c [std::cell::Cell<Insn>], // code,
    usize,          // pc
    *mut Val,       // regs: register 0 of the current frame
    usize,          // len: registers in the current frame
    &'x mut Cx<'a>, // everything else
);

/// State that is not needed on every instruction.
pub(crate) struct Cx<'a> {
    pub vm: &'a mut Vm,
    pub program: &'a Program,
    pub host: &'a dyn Host,
    pub limits: Limits,
    /// Where the current frame starts and ends in `vm.regs`.
    pub base: usize,
    pub top: usize,
    /// Step budget left.
    pub steps: u64,
    /// The call `op_make_call` is to make, from the handler that jumped there.
    pub call: Call,
    /// For `op_call_leaf`, the entry of what `call` calls.
    pub leaf: Leaf,
    /// Set by whichever handler ends the run: a final `Return`, or an error.
    pub outcome: Option<Result<Val, RunError>>,
    /// Whether `outcome` is an error that nothing in this run catches, as that was looked at.
    ended: bool,
    /// The program whose code ran before this run, by address (see `Targets::of`).
    before: usize,
}

impl<'a> Cx<'a> {
    #[inline(always)]
    pub(crate) fn new(
        vm: &'a mut Vm,
        program: &'a Program,
        host: &'a dyn Host,
        limits: Limits,
    ) -> Self {
        let before = vm.heap.targets.of(std::ptr::from_ref(program).addr());
        Self {
            vm,
            program,
            host,
            limits,
            base: 0,
            top: 0,
            // Taken from the budget as they are needed: see `Vm::refuel`.
            steps: 0,
            call: Call { callee: Val::UNDEFINED, this: Val::UNDEFINED, args: 0, dst: 0, left: false },
            leaf: |_, _, _, _| Val::UNINIT,
            outcome: None,
            ended: false,
            before,
        }
    }

    /// Spends one step from this run's fuel, refuelling from the VM's budget when empty.
    #[inline(always)]
    pub(crate) fn spend(&mut self) -> Result<(), RunError> {
        self.steps = match self.steps.checked_sub(1) {
            Some(left) => left,
            None => self.vm.refuel(&self.host)?,
        };
        Ok(())
    }

    /// Runs from `pc` with frame `base..top` until it returns or raises an uncaught error.
    #[inline(always)]
    pub(crate) fn run(&mut self, pc: usize, base: usize, top: usize) -> Result<Val, RunError> {
        self.base = base;
        self.top = top;
        let program = self.program;
        let code = &program.code[..];
        let (regs, len) = frame(self);
        // A program that is to run without these handlers starts in its code.
        let only = self.vm.runs_only();
        let start: Handler = if only { op_enter_code } else { TABLE[code[pc].get().tag() as usize] };
        start(code, pc, regs, len, self);
        loop {
            match self.outcome.take().expect("every run ends by setting an outcome") {
                Err(error) => {
                    if std::mem::take(&mut self.ended) {
                        return Err(error);
                    }
                    // A `catch` for an error the VM raised: dispatch again from there.
                    let (pc, base, top) = match self.vm.catch(program, error, &self.limits) {
                        Ok(resume) => resume,
                        Err(error) => return Err(error),
                    };
                    self.base = base;
                    self.top = top;
                    let (regs, len) = frame(self);
                    let start: Handler = if only { op_enter_code } else { TABLE[code[pc].get().tag() as usize] };
                    start(code, pc, regs, len, self);
                }
                done => return done,
            }
        }
    }
}

impl Cx<'_> {
    /// What the run took from the budget and did not spend goes back, and the functions
    /// called lately are again those of the program that made this run.
    #[inline(always)]
    fn end(&mut self) {
        self.vm.heap.steps += self.steps;
        if self.before != 0 {
            self.vm.heap.targets.of(self.before);
        }
    }

    /// [Drop] for a run that ended, whose outcome was taken: nothing else is left to drop.
    #[inline(always)]
    fn close(mut self) {
        self.end();
        core::mem::forget(self);
    }
}

impl Drop for Cx<'_> {
    fn drop(&mut self) {
        self.end();
    }
}

#[inline(always)]
pub(crate) fn run_threaded(
    vm: &mut Vm,
    program: &Program,
    func: u32,
    host: &dyn Host,
    limits: Limits,
    base: usize,
) -> Result<Val, RunError> {
    let info = program.funcs[func as usize].get();
    let (pc, top) = vm.resume_at.take().unwrap_or((info.entry as usize, base + info.frame as usize));
    let mut cx = Cx::new(vm, program, host, limits);
    let result = cx.run(pc, base, top);
    cx.close();
    result
}

/// `a + b` when they are not both numbers: string concatenation if either is a
/// string, otherwise both converted to numbers (`true + 1`, `null + 1`).
/// Out of line, so `op_add` stays small for the number case. Not `#[cold]`: in
/// string-heavy code this is the hot path, but its copying costs far more than the call.
#[inline(never)]
fn add_slow(cx: &mut Cx<'_>, a: Val, b: Val) -> Result<Val, RunError> {
    cx.vm.heap.operate(cx.program.pool(), Arith::Add, a, b)
}

/// \`a op b\` for \`-\`, \`*\`, \`/\` when they are not both numbers: both are converted to
/// numbers first (\`"6" * 2\` is 12, \`true - 1\` is 0, \`undefined * 2\` is NaN).
#[inline(never)]
fn arith_slow(cx: &mut Cx<'_>, a: Val, b: Val, op: Arith) -> Result<Val, RunError> {
    cx.vm.heap.operate(cx.program.pool(), op, a, b)
}

/// JavaScript `a < b` when they are not both numbers: two strings compare by UTF-16 code
/// unit, anything else is converted to numbers (NaN makes it false).
#[inline(never)]
fn less_slow(cx: &mut Cx<'_>, a: Val, b: Val) -> Result<bool, RunError> {
    crate::value::less(cx.program.pool(), &cx.vm.heap, a, b, false)
}

/// `<=` and `==` when the operands are not both numbers.
#[inline(never)]
fn compare_slow(cx: &mut Cx<'_>, insn: Insn, a: Val, b: Val) -> Result<bool, RunError> {
    let pool = cx.program.pool();
    let strings = &cx.vm.heap;
    match insn {
        Insn::LessEq { .. } => crate::value::less_eq(pool, strings, a, b),
        Insn::GreaterEq { .. } => crate::value::less_eq(pool, strings, b, a),
        Insn::Greater { .. } => crate::value::less(pool, strings, b, a, false),
        Insn::LooseEq { .. } => crate::value::loose_eq(pool, strings, a, b),
        _ => unreachable!("compare_slow reached from a non-comparison instruction"),
    }
}

/// The current frame's registers, taken fresh from `vm.regs`. Needed whenever the
/// frame changed (call, return) or the array may have moved (`enter` can grow it).
#[inline(always)]
fn frame(cx: &mut Cx<'_>) -> (*mut Val, usize) {
    // SAFETY: `enter` grows `vm.regs` to cover every frame it pushes, so base..top is inside it.
    let regs = unsafe { cx.vm.regs.as_mut_ptr().add(cx.base) };
    (regs, cx.top - cx.base)
}

/// `Vm::enter` for a handler's fast path: pushes the callee's frame above the current
/// one, switches `cx.base` and `cx.top` to it and returns its entry pc.
///
/// Never grows a `Vec` and never indexes with `[]`: growth is a call, and so is the panic
/// behind every `[]`. Any call makes LLVM give the handler a stack frame. `None`, with
/// nothing changed that `enter` would not do again: take the slow handler, which runs
/// `enter` and gets the same result, or the same error, the `match` loop would.
#[inline(always)]
fn enter_fast(
    cx: &mut Cx<'_>,
    callee: Val,
    func: u32,
    captures: Option<ClosureRec>,
    args: u32,
    ret_pc: usize,
    dst: u32,
) -> Option<usize> {
    let program = cx.program;
    let argv = arguments(program, args)?;
    enter_with(cx, callee, func, captures, argv, ret_pc, dst)
}

/// The slots of the arguments listed at `args`: `[len, slots...]`.
#[inline(always)]
fn arguments(program: &Program, args: u32) -> Option<&[u32]> {
    let (&argc, rest) = program.operands.get(args as usize..)?.split_first()?;
    rest.get(..argc as usize)
}

/// [`enter_fast`] with the arguments in the caller's slots `argv`. Next time `callee`, which
/// has no direct way, is found in `Heap::targets`.
#[inline(always)]
fn enter_with(
    cx: &mut Cx<'_>,
    callee: Val,
    func: u32,
    captures: Option<ClosureRec>,
    argv: &[u32],
    ret_pc: usize,
    dst: u32,
) -> Option<usize> {
    // Realms (`vm` contexts) are `enter`'s to switch.
    if !cx.vm.main_realm(captures) {
        return None;
    }
    let local = cx.program.is_local_func(func)?;
    let target = Target::new(callee, cx.program.funcs.get(local as usize)?.get(), captures, &cx.program.code)?;
    cx.vm.heap.targets.remember(target);
    enter_target(cx, target, argv, ret_pc, dst)
}

/// How to enter `callee`, looked up and remembered when it was not called lately. The caller
/// has checked that the main realm runs.
#[inline(always)]
fn target_of(vm: &mut Vm, program: &Program, callee: Val) -> Option<Target> {
    if let Some(known) = vm.heap.targets.find(callee) {
        return Some(known);
    }
    let (func, captures) = vm.function(callee)?;
    if vm.heap.direct(func).is_some() || !vm.main_realm(captures) {
        return None;
    }
    let local = program.is_local_func(func)?;
    let target = Target::new(callee, program.funcs.get(local as usize)?.get(), captures, &program.code)?;
    vm.heap.targets.remember(target);
    Some(target)
}

/// [`enter_fast`] of a function called lately. The caller has checked that the main realm runs.
#[inline(always)]
fn enter_target(cx: &mut Cx<'_>, target: Target, argv: &[u32], ret_pc: usize, dst: u32) -> Option<usize> {
    let vm = &mut *cx.vm;
    if vm.frames.len() >= cx.limits.call_depth {
        return None;
    }
    let caps = vm.heap.captures_at(target.caps_start, target.caps_len.into())?;
    let (base, top) = (cx.base, cx.top);
    let new_top = top + usize::from(target.frame);
    let (locals, params) = (usize::from(target.cleared), usize::from(target.params));
    // The caller's frame and the callee's, side by side. Not there: `enter` grows `regs`.
    let (caller, callee) = vm.regs.get_mut(base..new_top)?.split_at_mut_checked(top - base)?;
    let (callee_params, rest) = callee.split_at_mut_checked(params)?;
    let callee_locals = rest.get_mut(..locals)?;
    // Nothing here changes what the caller has: `enter`, on a `None` further down, does it
    // all again. So each slot is checked as it is written, in one pass.
    let (cells, unset) = callee_locals.split_at_mut_checked(caps.len())?;
    // Not `fill`: with an 8-byte `Val`, LLVM makes that a `memset_pattern16` call, and
    // the call gives this handler a stack frame. A conditional store is no memset.
    for reg in unset {
        if *reg != Val::UNINIT {
            *reg = Val::UNINIT;
        }
    }
    for (reg, &cell) in cells.iter_mut().zip(caps) {
        *reg = Val::cell(cell);
    }
    let (passed, missing) = callee_params.split_at_mut(argv.len().min(params));
    for (reg, &slot) in passed.iter_mut().zip(argv) {
        *reg = *caller.get(slot as usize)?;
    }
    for reg in missing {
        if *reg != Val::UNDEFINED {
            *reg = Val::UNDEFINED;
        }
    }
    target.count(callee_params, argv.len());
    vm.frames
        .push_within_capacity(Frame {
            closure: target.identity,
            ret_pc: ret_pc as u32,
            base: base as u32,
            top: top as u32,
            dst,
            realm: Val::UNDEFINED,
        })
        .ok()?;
    // A plain call's receiver. Method and constructor calls set theirs after entering.
    vm.this_arg = Val::UNDEFINED;
    vm.callee = target.callee;
    cx.base = top;
    cx.top = new_top;
    Some(target.entry as usize)
}

/// The `CallThis` after a fused `new` at `pc` (see `load::fused_news`), done without a
/// frame when its constructor `ctor` is `this.a = p; this.b = 0; ...` and nothing more:
/// each store adds a property through the constructor's own cache, as running it would.
/// Gives the call's result register; `None` to run the call. A store that misses (a setter
/// on the chain, say) leaves the ones before it done: the call then stores the same values
/// again, over properties that are the object's own data, which no one can tell.
#[inline(always)]
fn frameless_init(cx: &mut Cx<'_>, pc: usize, object: Val, ctor: crate::heap::Ctor) -> Option<u16> {
    let program = cx.program;
    let vm = &mut *cx.vm;
    if !ctor.plain || vm.current_realm != Val::UNDEFINED {
        return None;
    }
    let info = program.funcs.get(program.is_local_func(ctor.func)? as usize)?.get();
    // Its parameter is an array of the arguments.
    if info.rest {
        return None;
    }
    let Insn::CallThis { dst, args } = program.code.get(pc + 1)?.get() else {
        return None;
    };
    only_stores(cx, info.entry, object, args)?;
    Some(dst)
}

/// The call of a `CallThis` whose operands are at `args`, when the function at `entry` only
/// stores into `object`: see [crate::load::stores].
#[inline(always)]
fn only_stores(cx: &mut Cx<'_>, entry: u32, object: Val, args: u32) -> Option<()> {
    let program = cx.program;
    let vm = &mut *cx.vm;
    // `[callee, this, count, slots...]`
    let ops = program.operands.get(args as usize + 2..)?;
    let (&count, slots) = ops.split_first()?;
    let slots = slots.get(..count as usize)?;
    let frame = vm.regs.get(cx.base..cx.top)?;
    crate::load::stores(program, &mut vm.heap, &vm.sites, entry, object, |at| match slots.get(at) {
        Some(&slot) => frame.get(slot as usize).copied(),
        None => Some(Val::UNDEFINED),
    })
}

enum EachFast {
    Enter(usize),
    Done { dst: u32, ret_pc: usize, value: Val },
}

/// Applies `given` from an `each` callback to `result`. Returns `None` without changing
/// anything when the slow path must grow or flatten `result`.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn take_each_given(
    heap: &mut crate::heap::Heap,
    typed: bool,
    each: Each,
    target: Val,
    result: Val,
    item: Val,
    index: u32,
    given: Val,
    truth: bool,
) -> Option<()> {
    match each {
        // Without room it changes nothing, and the slow path grows it.
        Each::From if target.as_array().is_some() => {
            heap.push_fast(result, given)?;
        }
        _ if each.replaces() => {
            heap.push_fast(result, given)?;
        }
        Each::Map if typed => heap.typed_put_num(result, index, given)?,
        Each::Map | Each::From => heap.put_item(result, index, given)?,
        Each::FlatMap => heap.push_mapped_fast(result, given)?,
        Each::Filter if truth => {
            heap.push_fast(result, item)?;
        }
        Each::GroupBy => heap.group_add_fast(result, given, item)?,
        Each::MapGroupBy => heap.map_group_add_fast(result, given, item)?,
        _ => {}
    }
    Some(())
}

/// [Insn::EachNext]'s usual step, for an array with the next element there (or running out)
/// and an `f` of this program that needs nothing [Vm::enter] alone does: what `f` gave taken
/// and `f` entered for that element, or the loop's frame popped when it finishes. `None`,
/// with nothing changed, for anything else, which [Vm::each_next] does. `BACK` is
/// `each.backwards()`, and `KIND` fixes `each` at compile time when `< Each::ALL.len()`.
#[inline(always)]
fn each_fast<const BACK: bool, const KIND: usize, const TYPED: bool>(vm: &mut Vm, program: &Program, limits: &Limits, frame: &mut (usize, usize), each: Each, ret_pc: usize) -> Option<EachFast> {
    use crate::each_reg::*;
    let each = if KIND < Each::ALL.len() { Each::ALL[KIND] } else { each.base() };
    let finds = if BACK { each.finds() } else { matches!(each, Each::Find | Each::FindIndex) };
    let reduces = each == if BACK { Each::ReduceRight } else { Each::Reduce };
    let (at, top) = *frame;
    if top != at + FRAME {
        return None;
    }
    let held: &[Val; FRAME] = vm.regs.get(at..top)?.try_into().ok()?;
    let &[given, result, item, target, callee, this, index, len] = held;
    let replaces = each.replaces();
    let truth = match each {
        Each::Some | Each::Every | Each::Filter => given.plain_truth()?,
        _ if finds => given.plain_truth()?,
        _ => false,
    };
    let found = each.found(truth, item, index);
    let (index, len) = (index.as_int()?, len.as_int()?);
    // Before the first element, going back, is past every length.
    let next = if BACK { index.wrapping_sub(1) } else { index.wrapping_add(1) };
    // The next entry of a collection's store.
    let mut entry = None;
    let (next, len) = if let Some(stride) = each.stride() {
        entry = vm.heap.entry_from(target.as_array()?, stride, next as u32);
        entry.map_or((0, 0), |(at, ..)| (at as i32, i32::MAX))
    } else if each.is_group_by() {
        // A sparse one's is not in its record.
        (next, vm.heap.arrays.get(target.as_array()?).filter(|rec| rec.len != 0)?.len as i32)
    } else {
        (next, len)
    };
    if index < 0 {
        return None;
    }
    if found.is_some() || next as u32 >= len as u32 {
        if replaces || each == Each::From || vm.frames.is_empty() {
            return None;
        }
        take_each_given(&mut vm.heap, TYPED, each, target, result, item, index as u32, given, truth)?;
        if each.guarded() {
            vm.handlers.pop();
        }
        if each.stride().is_some() {
            vm.heap.unpin_store(target);
        }
        let caller = vm.frames.pop()?;
        *frame = (caller.base as usize, caller.top as usize);
        vm.restore_realm();
        return Some(EachFast::Done {
            dst: caller.dst,
            ret_pc: caller.ret_pc as usize,
            value: found.unwrap_or(if reduces { given } else { result }),
        });
    }
    if vm.frames.len() >= limits.call_depth || vm.frames.len() == vm.frames.capacity() {
        return None;
    }
    let (index, at_next, next) = (index as u32, Val::int(next), next as u32);
    let mut replace_slice = (0u32, 0usize, 0usize);
    // What it is called with, and what stays in the frame.
    let mut second = at_next;
    let mut third = target;
    let mut kept = None;
    let next_item = if let Some((_, key, value)) = entry {
        (second, third, kept) = (key, item, Some(item));
        value
    } else if replaces {
        if !matches!(given.unpack(), V::Str(_) | V::Num(_)) {
            return None;
        }
        let V::Array(matches) = target.unpack() else {
            return None;
        };
        let total = vm.heap.array_len(matches) as usize;
        let stride = total / len as usize;
        let start = next as usize * stride;
        if start + stride > total {
            return None;
        }
        replace_slice = (matches, start, stride);
        Val::UNDEFINED
    } else {
        match each {
            Each::From if target.as_array().is_none() => {
                if !vm.heap.is_plain_array_like(target) {
                    return None;
                }
                Val::UNDEFINED
            }
            _ => match target.unpack() {
                V::Array(array) => vm.heap.array_item(array, next)?,
                _ if TYPED => vm.heap.typed_get(target, next)?.unwrap_or(Val::UNDEFINED),
                _ => return None,
            },
        }
    };
    // A callback runs repeatedly with the same target. Reuse the call handlers'
    // checks and capture range, including their invalidation on collection.
    if vm.current_realm != Val::UNDEFINED {
        return None;
    }
    let callback = target_of(vm, program, callee)?;
    let (params, locals) = (usize::from(callback.params), usize::from(callback.cleared));
    let new_top = top + usize::from(callback.frame);
    let caps = usize::from(callback.caps_len);
    if new_top > vm.regs.len() || params + locals > usize::from(callback.frame) || caps > locals {
        return None;
    }
    // From here on nothing fails but what changes nothing.
    take_each_given(&mut vm.heap, TYPED, each, target, result, item, index, given, truth)?;
    let acc = if reduces { given } else { result };
    let caps = vm.heap.captures_at(callback.caps_start, caps)?;
    // In range, checked above. Not `[]`: a panic is a call.
    let (held, slots) = vm.regs.get_mut(at..new_top)?.split_first_chunk_mut::<FRAME>()?;
    held[RESULT] = acc;
    held[ITEM] = kept.unwrap_or(next_item);
    held[INDEX] = at_next;
    let (callee_params, rest) = slots.split_at_mut_checked(params)?;
    if replaces {
        let (matches, start, stride) = replace_slice;
        let elems = vm.heap.elements(matches).get(start..start + stride)?;
        for (i, reg) in callee_params.iter_mut().enumerate() {
            *reg = elems.get(i).copied().unwrap_or(Val::UNDEFINED);
        }
    } else {
        let first = usize::from(!reduces);
        for (i, reg) in callee_params.iter_mut().enumerate() {
            *reg = match i + first {
                0 => acc,
                1 => next_item,
                2 => second,
                3 if !matches!(each, Each::From | Each::GroupBy | Each::MapGroupBy) => third,
                _ => Val::UNDEFINED,
            };
        }
    }
    if callback.counting {
        let given = match each {
            _ if replaces => replace_slice.2,
            _ if reduces => 4,
            Each::From | Each::GroupBy | Each::MapGroupBy => 2,
            _ => 3,
        };
        *callee_params.last_mut()? = Val::int(given as i32);
    }
    let callee_locals = rest.get_mut(..locals)?;
    for reg in callee_locals.iter_mut() {
        if *reg != Val::UNINIT {
            *reg = Val::UNINIT;
        }
    }
    for (reg, &cell) in callee_locals.iter_mut().zip(caps) {
        *reg = Val::cell(cell);
    }
    vm.frames
        .push_within_capacity(Frame {
            closure: callback.identity,
            ret_pc: ret_pc as u32,
            base: at as u32,
            top: top as u32,
            dst: GIVEN as u32,
            realm: vm.current_realm,
        })
        .ok()?;
    vm.callee = callee;
    vm.this_arg = this;
    *frame = (top, new_top);
    Some(EachFast::Enter(callback.entry as usize))
}

/// [each_fast] for the [Insn::EachNext] `kind` at `pc`, in the loop's `frame`, for a callback whose
/// machine code returned: where to go on, and in which frame.
pub(crate) fn each_again(vm: &mut Vm, program: &Program, limits: &Limits, frame: &mut (usize, usize), kind: u16, pc: usize) -> Option<usize> {
    const ANY: usize = usize::MAX;
    if kind >= u16::MAX - 1 || vm.heap.due() {
        return None;
    }
    let each = Each::ALL[kind as usize % Each::ALL.len()];
    // With its own copy for the usual ones, as `each_handlers!` has.
    macro_rules! step {
        ($($kind:ident)*) => {
            match each {
                $(Each::$kind => each_fast::<false, { Each::$kind as usize }, false>(vm, program, limits, frame, each, pc),)*
                _ if each.is_iter() => None,
                _ => match (each.is_typed(), each.backwards()) {
                    (false, false) => each_fast::<false, ANY, false>(vm, program, limits, frame, each, pc),
                    (false, true) => each_fast::<true, ANY, false>(vm, program, limits, frame, each, pc),
                    (true, false) => each_fast::<false, ANY, true>(vm, program, limits, frame, each, pc),
                    (true, true) => each_fast::<true, ANY, true>(vm, program, limits, frame, each, pc),
                },
            }
        };
    }
    let step = step!(Map Visit Filter Some Every Find FindIndex Reduce);
    Some(match step? {
        EachFast::Enter(entry) => entry,
        EachFast::Done { dst, ret_pc, value } => {
            vm.regs[frame.0 + dst as usize] = value;
            ret_pc
        }
    })
}

/// Defines a handler. The body names the code, the pc and the context
/// (`fn op_x(code, pc, cx) { ... }`). The frame's registers stay hidden, and are
/// reached only through these helpers:
///
/// - `decode!(Insn::X { .. })`: this instruction's operands; `TABLE` only sends X here.
/// - `check!(a, b, ..)`: check several registers against the frame with one branch.
///   `r!` and `w!` check again, but after `check!` the compiler can prove those checks
///   redundant and removes them. Without it, each register gets its own compare and branch.
/// - `r!(i)`: read register `i`, checked against the frame.
/// - `w!(i, value)`: write register `i`, checked.
/// - `next!(pc)`: continue at `pc`, in this frame.
/// - `jump!(target)`: the same, spending a step when the jump goes backwards. `target` is
///   a pc: turn an instruction's offset into one with `load::target(pc, offset)`.
/// - `spend!()`: spend one step, for calls, before anything else is done; `spend_here!()`
///   in a slow handler, anywhere.
/// - `fail!(error)`: end the run with an error.
/// - `refresh!()`: find the frame again from `cx.base` and `cx.top`, after a call or a
///   return changed them, or `vm.regs` may have moved.
///
/// The check in `r!` and `w!` is what makes their `unsafe` sound: an index outside the
/// frame ends the run instead of touching memory the frame doesn't own.
///
/// The `($)` dance passes a literal `$` into the second arm, as `$d`, so the helper
/// macros defined inside can have metavariables of their own.
macro_rules! handler {
    ($(#[$attr:meta])* fn $name:ident($code:ident, $pc:ident, $cx:ident) $body:block) => {
        handler!(@ ($) [$(#[$attr])*] $name $code $pc $cx $body);
    };
    (@ ($d:tt) [$($attrs:tt)*] $name:ident $code:ident $pc:ident $cx:ident $body:block) => {
        $($attrs)*
        // Each handler starts on a 64-byte boundary, so where the linker happens to put it
        // can't change how it runs. Without this, editing unrelated code moved untyped
        // num_loop by up to 37% between builds; with it, builds of the same handlers
        // place them alike and time alike. 128 measured no better.
        #[rustc_align(64)]
        #[allow(unused_mut, unused_variables, unused_assignments, unused_macros)]
        extern "rust-preserve-none" fn $name(
            $code: &[std::cell::Cell<Insn>],
            $pc: usize,
            mut regs: *mut Val,
            mut len: usize,
            $cx: &mut Cx<'_>,
        ) {
            macro_rules! decode {
                ($d($d pattern:tt)*) => {
                    // SAFETY: whoever jumped here checked `$pc` against `code.len()` (`next!`,
                    // or `run_threaded` for the first instruction).
                    let insn = unsafe { $code.get_unchecked($pc) }.get();
                    let $d($d pattern)* = insn else {
                        // SAFETY: `TABLE` and the handlers come from the same list in
                        // `handlers!`, so a handler only ever sees its own variant.
                        unsafe { core::hint::unreachable_unchecked() }
                    };
                };
            }
            // Of a `GetProp`, whatever the instruction after it adds.
            macro_rules! decode_get {
                ($d dst:ident, $d site:ident) => {
                    decode!((Insn::GetProp { dst: $d dst, site: $d site }
                        | Insn::GetPropGet { dst: $d dst, site: $d site }
                        | Insn::GetPropBranch { dst: $d dst, site: $d site }))
                };
            }
            // The value of a `get.prop` through its site's cache: on a structure match, one
            // load, or two for a prototype's. Anything else goes on out of line, so this path
            // stays short.
            macro_rules! own_prop {
                ($d site:expr) => {{
                    let Some(&s) = $cx.vm.sites.get($d site as usize) else { slow!(op_get_prop_slow) };
                    let target = r!(s.obj);
                    match $cx.vm.heap.own_cached(target, s.ic) {
                        Some(value) => value,
                        // A prototype's.
                        None => match target.as_object() {
                            Some(index) => match $cx.vm.heap.object_cached(index, s.ic, s.ic.shape) {
                                Some(value) => value,
                                None => slow!(op_get_prop_other),
                            },
                            None => slow!(op_get_value_prop),
                        },
                    }
                }};
            }
            // Goes on at `$d entry` of a function just called on `$d this`: past its
            // `This`, done here, when it starts with that, as most methods do.
            macro_rules! next_with_this {
                ($d entry:expr, $d this:expr) => {{
                    let entry: usize = $d entry;
                    if let Some(Insn::This { dst, .. }) = $code.get(entry).map(std::cell::Cell::get) {
                        w!(dst, $d this);
                        next!(entry + 1)
                    }
                    next!(entry)
                }};
            }
            // Answers a call of `$d known` that only returns a captured variable, without a
            // frame. One not set yet is the function's own error: it is entered.
            macro_rules! answered {
                ($d known:expr, $d dst:expr) => {
                    if let Some(value) = $cx.vm.heap.returned($d known) {
                        let dst: u32 = $d dst;
                        w!(dst, value);
                        next!($pc + 1)
                    }
                };
            }
            // Enters `$d callee` on `$d this` with the caller's slots `$d argv`, a step spent for
            // it, when it was called lately. `$d declined` does it when there is no room.
            macro_rules! enter_known {
                ($d callee:expr, $d this:expr, $d argv:expr, $d dst:expr, $d declined:ident) => {
                    if $cx.vm.current_realm == Val::UNDEFINED
                        && let Some(known) = $cx.vm.heap.targets.find($d callee)
                    {
                        answered!(known, $d dst);
                        let this = $d this;
                        let Some(entry) = enter_target($cx, known, $d argv, $pc + 1, $d dst) else { slow!($d declined) };
                        $cx.vm.this_arg = this;
                        refresh!();
                        next_with_this!(entry, this)
                    }
                };
            }
            // The same for a call instruction: its arguments are listed at `$d args`.
            macro_rules! call_known {
                ($d callee:expr, $d this:expr, $d args:expr, $d dst:expr) => {
                    call_known!($d callee, $d this, $d args, $d dst, spend)
                };
                // `$d spend`: `spend_here` once the instruction has done something.
                ($d callee:expr, $d this:expr, $d args:expr, $d dst:expr, $d spend:ident) => {
                    if $cx.vm.current_realm == Val::UNDEFINED
                        && let Some(known) = $cx.vm.heap.targets.find($d callee)
                    {
                        $d spend!();
                        answered!(known, $d dst.into());
                        let (this, program) = ($d this, $cx.program);
                        if let Some(argv) = arguments(program, $d args)
                            && let Some(entry) = enter_target($cx, known, argv, $pc + 1, $d dst.into())
                        {
                            $cx.vm.this_arg = this;
                            refresh!();
                            next_with_this!(entry, this)
                        }
                        $cx.call = Call { callee: $d callee, this, args: $d args, dst: $d dst, left: false };
                        slow!(op_make_call)
                    }
                };
            }
            macro_rules! check {
                ($d($d i:expr),+) => {
                    if false $d(| ($d i as usize >= len))+ {
                        fail!(RunError::Fault(Fault::RegisterRange));
                    }
                };
            }
            macro_rules! r {
                ($d i:expr) => {{
                    let i = $d i as usize;
                    if i >= len {
                        fail!(RunError::Fault(Fault::RegisterRange));
                    }
                    // SAFETY: `regs` points at the `len` registers of the current frame, and i < len.
                    unsafe { *regs.add(i) }
                }};
            }
            // `r!` as raw bits: an integer load, for handlers whose fast path is on `i32`s.
            macro_rules! rb {
                ($d i:expr) => {{
                    let i = $d i as usize;
                    if i >= len {
                        fail!(RunError::Fault(Fault::RegisterRange));
                    }
                    // SAFETY: as in `r!`; a `Val` is a `u64`'s size and any bits are a `u64`.
                    unsafe { *regs.add(i).cast::<u64>() }
                }};
            }
            // `r!` as an `f64`, read apart from any `rb!` of the same register: volatile, so
            // LLVM keeps it a float load instead of moving the bits over from an integer one.
            macro_rules! rf {
                ($d i:expr) => {{
                    let i = $d i as usize;
                    if i >= len {
                        fail!(RunError::Fault(Fault::RegisterRange));
                    }
                    // SAFETY: as in `r!`; any bits are an `f64`.
                    unsafe { regs.add(i).cast::<f64>().read_volatile() }
                }};
            }
            macro_rules! w {
                ($d i:expr, $d value:expr) => {{
                    let i = $d i as usize;
                    if i >= len {
                        fail!(RunError::Fault(Fault::RegisterRange));
                    }
                    let value: Val = $d value;
                    // SAFETY: as in `r!`.
                    unsafe { *regs.add(i) = value }
                }};
            }
            macro_rules! fail {
                ($d error:expr) => {{
                    // Not `outcome = Some(..)`: that drops the old value, a call, and any
                    // call on a cold path makes LLVM give every handler a stack frame.
                    // `outcome` is always `None` while the run goes on, so nothing leaks.
                    $cx.vm.fault_pc = $pc;
                    core::mem::forget($cx.outcome.replace(Err($d error)));
                    return;
                }};
            }
            // Before the instruction has done anything: with no step left it runs again, from
            // `op_refuel`. That is a tail call, so that counting puts no call in a fast handler.
            macro_rules! spend {
                () => {
                    match $cx.steps.checked_sub(1) {
                        Some(left) => $cx.steps = left,
                        None => slow!(op_refuel),
                    }
                };
            }
            // `spend!` for slow handlers, wherever they are in their instruction.
            #[allow(unused_macros)]
            macro_rules! spend_here {
                () => {
                    match $cx.steps.checked_sub(1) {
                        Some(left) => $cx.steps = left,
                        // What the host was asked is attended to where a jump or a call
                        // finds no step left, not in the middle of an instruction: with
                        // the host asking, the next of those does.
                        None => match $cx.vm.refuel(&$cx.host) {
                            Ok(left) => $cx.steps = if $cx.host.asked() { 0 } else { left },
                            Err(error) => fail!(error),
                        },
                    }
                };
            }
            // The frame's registers as a slice, for a call that has them for itself.
            #[allow(unused_macros)]
            macro_rules! registers {
                () => {
                    // SAFETY: `regs` has `len` registers (see `frame`), and nothing else
                    // uses them until the slice's last use, in this handler.
                    unsafe { std::slice::from_raw_parts_mut(regs, len) }
                };
            }
            macro_rules! refresh {
                () => {
                    (regs, len) = frame($cx)
                };
            }
            // A property read or write that met an accessor: the heap asks for a call to
            // its getter or setter. Entered here, without leaving the handlers (the
            // `Vm`'s `catch` would do the same, after unwinding out of them). The result
            // lands in `dst`; a setter's in a scratch register.
            /// After `step` of an instruction on a proxy: goes on when it is done or entered a
            /// trap, falls through when the prelude does it.
            macro_rules! proxy_step {
                ($d step:expr, $d got:ident => $d done:expr) => {
                    match $d step {
                        Ok(crate::ProxyStep::None) => {}
                        Ok(crate::ProxyStep::Value($d got)) => {
                            $d done;
                            safepoint!();
                            next!($pc + 1)
                        }
                        Ok(crate::ProxyStep::Entered { base, top, pc: entry }) => {
                            spend_here!();
                            $cx.base = base;
                            $cx.top = top;
                            refresh!();
                            next!(entry)
                        }
                        Err(error) => fail!(error),
                    }
                };
            }
            macro_rules! accessor_or_fail {
                ($d error:expr, $d dst:expr) => {{
                    accessor_or_fail!($d error, $d dst, $pc + 1)
                }};
                ($d error:expr, $d dst:expr, $d ret:expr) => {{
                    let error = $d error;
                    if let Some(call) = $cx.vm.accessor_call(&error) {
                        let ret = $d ret;
                        $cx.vm.fault_pc = $pc;
                        let entered = $cx.vm.enter_accessor($cx.program, call, $d dst, ret, $cx.base, $cx.top, &$cx.limits);
                        match entered {
                            Ok((entry, base, top)) => {
                                if ret == $pc {
                                    $cx.vm.await_result($pc, $cx.base);
                                }
                                $cx.base = base;
                                $cx.top = top;
                                refresh!();
                                next!(entry)
                            }
                            Err(error) => fail!(error),
                        }
                    }
                    fail!(error)
                }};
            }
            macro_rules! next {
                ($d to:expr) => {{
                    let to: usize = $d to;
                    // A failure, not an index panic: a panic is a call (see `fail!`).
                    if to >= $code.len() {
                        fail!(RunError::Fault(Fault::JumpRange));
                    }
                    // SAFETY: just checked.
                    let tag = unsafe { $code.get_unchecked(to) }.get().tag();
                    #[cfg(feature = "pairs")]
                    crate::pairs::at(to);
                    #[cfg(feature = "pairs")]
                    crate::pairs::note($code.get($pc).map_or(0, |insn| insn.get().tag()), tag);
                    become TABLE[tag as usize]($code, to, regs, len, $cx)
                }};
            }
            // The last frame of a stack returns `$d value`: a generator's, back to the stack that
            // resumed it, or the outermost function's, and the run is over.
            #[allow(unused_macros)]
            macro_rules! returns_last {
                ($d value:expr) => {{
                    let value = $d value;
                    let resumer = if $cx.vm.in_task() { $cx.vm.return_from_task($cx.program.func_base, value) } else { None };
                    let (pc, base, top) = match resumer {
                        Some(Ok(next)) => next,
                        Some(Err(error)) => fail!(error),
                        None => {
                            // Not `outcome = Some(..)`, for the reason in `fail!`.
                            core::mem::forget($cx.outcome.replace(Ok(value)));
                            return;
                        }
                    };
                    $cx.base = base;
                    $cx.top = top;
                    refresh!();
                    next!(pc)
                }};
            }
            // The rest of this instruction, in a handler of its own. Slow paths call out
            // (to convert, concatenate, compare strings), and any call in a handler makes
            // LLVM give it a stack frame on every path, the fast one included. A tail
            // call keeps the fast handler free of calls.
            macro_rules! slow {
                ($d handler:ident) => {
                    slow!($d handler, $pc)
                };
                ($d handler:ident, $d pc:expr) => {
                    become $d handler($code, $d pc, regs, len, $cx)
                };
            }
            macro_rules! jump {
                ($d target:expr) => {{
                    // A `usize` pc, not `as usize`: an `i16` offset passed here by
                    // mistake would otherwise compile, and jump somewhere absolute.
                    let target: usize = $d target;
                    if target <= $pc {
                        match $cx.steps.checked_sub(1) {
                            Some(left) => $cx.steps = left,
                            None => {
                                // Where the jump is, for an error.
                                $cx.vm.fault_pc = $pc;
                                become op_refuel_jump($code, target, regs, len, $cx)
                            }
                        }
                    }
                    next!(target)
                }};
            }
            // An operator meeting an object operand: converts directly or calls `objectOperator`,
            // writing `dst` or entering the conversion call, returning to `$ret`.
            macro_rules! object_operator {
                ($d ret:expr) => {
                    // SAFETY: as in `decode!`.
                    let insn = unsafe { $code.get_unchecked($pc) }.get();
                    match $cx.vm.step_operator($cx.program, insn, $pc, $d ret, $cx.base, $cx.top, &$cx.limits) {
                        Ok(crate::OpStep::None) => {}
                        Ok(crate::OpStep::Entered { base, top, pc }) => {
                            spend_here!();
                            $cx.base = base;
                            $cx.top = top;
                            refresh!();
                            next!(pc)
                        }
                        Ok(crate::OpStep::Done) => {
                            safepoint!();
                            next!($pc + 1)
                        }
                        Ok(crate::OpStep::Branch(_)) => unreachable!("fused branch uses op_jnl_slow/op_jng_slow"),
                        Err(error) => fail!(error),
                    }
                };
            }
            macro_rules! arith {
                // With an `i32` result for two `i32`s, when `$d int` gives one.
                ($d dst:ident, $d a:ident, $d b:ident, int |$d i:ident, $d j:ident| $d int:expr, |$d x:ident, $d y:ident| $d op:expr) => {{
                    check!($d dst, $d a, $d b);
                    split_binary!($d dst, $d a, $d b, int |$d i, $d j| $d int, |$d x, $d y| Val::num($d op), slow!(op_arith_slow))
                }};
                ($d dst:ident, $d a:ident, $d b:ident, |$d x:ident, $d y:ident| $d op:expr) => {{
                    check!($d dst, $d a, $d b);
                    let result = match (r!($d a).as_num(), r!($d b).as_num()) {
                        (Some($d x), Some($d y)) => Val::num($d op),
                        _ => slow!(op_arith_slow),
                    };
                    w!($d dst, result);
                    next!($pc + 1)
                }};
            }
            // `dst = a op b` on numbers, read as bits (`rb!`) so the `i32` path never waits on a
            // float register. Each pair of forms gets a path of its own: merged, LLVM picks
            // between them with selects, which lengthen a float chain. Anything else: `$d other`.
            macro_rules! split_binary {
                ($d dst:ident, $d a:expr, $d b:expr, int |$d i:ident, $d j:ident| $d int:expr, |$d x:ident, $d y:ident| $d op:expr, $d other:expr) => {{
                    use crate::value::Split;
                    // A float's value comes from a float load (`rf!`), not from these bits.
                    match (Split::of(rb!($d a)), Split::of(rb!($d b))) {
                        (Split::Int($d i), Split::Int($d j)) => {
                            if let Some(value) = $d int {
                                w!($d dst, Val::int(value));
                                next!($pc + 1)
                            }
                            let ($d x, $d y) = (f64::from($d i), f64::from($d j));
                            w!($d dst, $d op);
                            next!($pc + 1)
                        }
                        (Split::Float, Split::Float) => {
                            let ($d x, $d y) = (rf!($d a), rf!($d b));
                            w!($d dst, $d op);
                            next!($pc + 1)
                        }
                        (Split::Float, Split::Int($d j)) => {
                            let ($d x, $d y) = (rf!($d a), f64::from($d j));
                            w!($d dst, $d op);
                            next!($pc + 1)
                        }
                        (Split::Int($d i), Split::Float) => {
                            let ($d x, $d y) = (f64::from($d i), rf!($d b));
                            w!($d dst, $d op);
                            next!($pc + 1)
                        }
                        _ => $d other,
                    }
                }};
            }
            // A loop latch (`AddLoop`, `IncLoop`): `reg += step`, then back to `body` while
            // `reg < limit`, else past the `Jump` after it. A `reg` not a number: `$d slow`, which
            // does the `add` or `inc` alone and goes on to that `Jump`.
            macro_rules! latch {
                ($d reg:ident, $d limit:ident, $d step:ident, $d body:ident, $d slow:ident) => {{
                    use crate::value::Split;
                    check!($d reg, $d limit);
                    let (from, to) = (Split::of(rb!($d reg)), Split::of(rb!($d limit)));
                    if let (Split::Int(i), Split::Int(n)) = (from, to)
                        && let Some(value) = i.checked_add(i32::from($d step))
                    {
                        w!($d reg, Val::int(value));
                        if value < n {
                            jump!(crate::load::target($pc, $d body.into()))
                        }
                        next!($pc + 2)
                    }
                    let x = match from {
                        Split::Int(i) => f64::from(i),
                        Split::Float => rf!($d reg),
                        Split::Other => slow!($d slow),
                    };
                    let sum = x + f64::from($d step);
                    w!($d reg, Val::num(sum));
                    let y = match to {
                        Split::Int(n) => f64::from(n),
                        Split::Float => rf!($d limit),
                        // Not a number: the `Jump` after this goes to the test, which knows what to do.
                        Split::Other => next!($pc + 1),
                    };
                    // Not less, NaN included, leaves the loop.
                    if sum < y {
                        jump!(crate::load::target($pc, $d body.into()))
                    }
                    next!($pc + 2)
                }};
            }
            // `dst = a op imm`: `i32` and float forms here; anything else takes `$d slow`.
            macro_rules! with_imm {
                ($d pc2:ident, $d dst:ident, $d a:ident, $d imm:ident, int |$d i:ident, $d j:ident| $d int:expr, |$d x:ident, $d y:ident| $d op:expr, $d slow:ident) => {{
                    check!($d dst, $d a);
                    let $d j = i32::from($d imm);
                    let $d x = match crate::value::Split::of(rb!($d a)) {
                        crate::value::Split::Int($d i) => {
                            if let Some(result) = $d int {
                                w!($d dst, Val::int(result));
                                next!($pc + 1)
                            }
                            f64::from($d i)
                        }
                        crate::value::Split::Float => rf!($d a),
                        crate::value::Split::Other => slow!($d slow),
                    };
                    let $d y = f64::from($d j);
                    w!($d dst, Val::num($d op));
                    next!($pc + 1)
                }};
            }
            macro_rules! cell {
                ($d slot:expr) => {
                    match r!($d slot).unpack() {
                        V::Cell(cell) => cell,
                        _ => fail!(RunError::Fault(Fault::LocalUndeclared))
                    }
                }
            }
            macro_rules! heap {
                () => { $cx.vm.heap };
            }
            // Collects if one is due. Only where every live value is in a register (after
            // the instruction's result is written), and only in handlers that keep a stack
            // frame anyway: fast handlers jump to `op_collect_slow` instead.
            macro_rules! safepoint {
                () => {
                    if $cx.vm.heap.due() {
                        let top = $cx.top;
                        let limit = $cx.limits.heap_bytes;
                        if let Err(error) = $cx.vm.collect_heap($cx.program.pool(), top, limit) {
                            fail!(error)
                        }
                    }
                };
            }
            // The cell `slot` points at. `get_mut`, not `cells[i]`: indexing calls
            // `panic_bounds_check` on its cold path, and that call alone gives the
            // handler a stack frame. A bad index fails the run instead.
            macro_rules! cell_mut {
                ($d slot:expr) => {{
                    let cell = cell!($d slot);
                    match heap!().cell_mut(cell) {
                        Some(entry) => entry,
                        None => fail!(RunError::Fault(Fault::CellRange)),
                    }
                }};
            }
            $body
        }
    };
}

/// Every handler, each written once: `Variant { fields } => fn name(code, pc, cx) { body }`.
///
/// Defines each handler with `handler!`, with its operands already decoded into `fields`,
/// and builds `TABLE` (who runs each tag) and `THREADED` (which tags have a handler, so the
/// `match` loop knows when to hand control back) from the same list, so the two can't
/// disagree. The fields must be all of the variant's fields: they are the decode pattern,
/// and they build the example value `TABLE` takes each tag from.
///
/// One invocation holds them all because `macro_rules!` keeps nothing between calls:
/// the only way to build one table from many handlers is to see them all at once.
macro_rules! handlers {
    ($(
        $(#[$attr:meta])*
        $variant:ident { $($field:ident),* $(,)? }
            => fn $name:ident($code:ident, $pc:ident, $cx:ident) $body:block
    )*) => {
        $(
            handler! {
                $(#[$attr])*
                fn $name($code, $pc, $cx) {
                    decode!(Insn::$variant { $($field),* });
                    $body
                }
            }
        )*

        static TABLE: [Handler; 256] = {
            let mut table = [fallback as Handler; 256];
            $( table[Insn::$variant { $($field: zero()),* }.tag() as usize] = $name; )*
            table
        };

        #[cfg(feature = "pairs")]
        pub(crate) static NAMES: [&str; 256] = {
            let mut names = [""; 256];
            $( names[Insn::$variant { $($field: zero()),* }.tag() as usize] = stringify!($variant); )*
            names
        };

        pub(crate) static THREADED: [bool; 256] = {
            let mut threaded = [false; 256];
            $( threaded[Insn::$variant { $($field: zero()),* }.tag() as usize] = true; )*
            threaded
        };
    };
}

/// A placeholder for any operand type: `TABLE` builds an example of each variant just to
/// read its tag, and the operand values don't matter.
trait Zero {
    const ZERO: Self;
}
impl Zero for u16 {
    const ZERO: Self = 0;
}
impl Zero for i16 {
    const ZERO: Self = 0;
}
impl Zero for u32 {
    const ZERO: Self = 0;
}
impl Zero for i32 {
    const ZERO: Self = 0;
}
impl Zero for i8 {
    const ZERO: Self = 0;
}impl Zero for [u8; crate::value::MAX_SHORT] {
    const ZERO: Self = [0; crate::value::MAX_SHORT];
}
impl Zero for bool {
    const ZERO: Self = false;
}
impl Zero for crate::load::Plain {
    const ZERO: Self = Self::Undefined;
}
impl Zero for Type {
    const ZERO: Self = Type::Value;
}
const fn zero<T: Zero>() -> T {
    T::ZERO
}

/// The body of a `dst = f(a, b)` handler on two numbers.
macro_rules! num_binary {
    // With an `i32` result for two `i32`s, when `$int` gives one.
    ($pc:ident, $dst:ident, $a:ident, $b:ident, int |$i:ident, $j:ident| $int:expr, |$x:ident, $y:ident| $result:expr) => {{
        check!($dst, $a, $b);
        split_binary!($dst, $a, $b, int |$i, $j| $int, |$x, $y| $result, fail!(crate::type_violation()))
    }};
    ($pc:ident, $dst:ident, $a:ident, $b:ident, |$x:ident, $y:ident| $result:expr) => {{
        check!($dst, $a, $b);
        let (Some($x), Some($y)) = (r!($a).as_num(), r!($b).as_num()) else {
            fail!(crate::type_violation())
        };
        w!($dst, $result);
        next!($pc + 1)
    }};
}

/// The body of a bitwise handler: on two numbers whose ToInt32 is a truncating cast, the
/// closure gets them as `i32`; anything else takes `op_numeric_slow`.
macro_rules! int_binary {
    ($pc:ident, $dst:ident, $a:ident, $b:ident, |$x:ident, $y:ident| $result:expr) => {{
        use crate::value::{IntResult, Split};
        check!($dst, $a, $b);
        // An operand's ToInt32: an `i32` as it is, a float whose ToInt32 is a truncating cast.
        macro_rules! int32 {
            ($reg:ident) => {
                match Split::of(rb!($reg)) {
                    Split::Int(i) => i,
                    Split::Float if crate::value::int_fast(rf!($reg)) => rf!($reg) as i64 as i32,
                    _ => slow!(op_numeric_slow),
                }
            };
        }
        let ($x, $y) = (int32!($a), int32!($b));
        w!($dst, ($result).into_val());
        next!($pc + 1)
    }};
}

handler! {
    /// Runs instructions without a handler in the `match` loop, until it reaches one
    /// that has a handler again.
    fn fallback(code, pc, cx) {
        let steps = cx.steps;
        let exit = cx.vm.run_from::<_, false, true, false>(
            cx.program, &cx.host, cx.limits, pc, cx.base, cx.top, &mut cx.steps,
        );
        match exit {
            // Not `fail!`: the `match` loop recorded the failing instruction already.
            Err(error) => core::mem::forget(cx.outcome.replace(Err(error))),
            Ok(Exit::Return(value)) => cx.outcome = Some(Ok(value)),
            Ok(Exit::Handback { pc, base, top }) => {
                cx.base = base;
                cx.top = top;
                refresh!();
                // It took new ones, as `op_refuel` does.
                if cx.steps > steps {
                    cx.vm.warm_functions(cx.program, pc, cx.base, cx.steps);
                }
                next!(pc)
            }
        }
    }
}

// Slow paths: the part of an instruction its fast handler leaves out, reached by
// `slow!` at the same `pc`. Not in `TABLE`: they decode the instruction again.
// The re-decode is a load from a line the fast handler just read.

handler! {
    /// `add` when the operands are not both numbers: concatenation or conversion.
    // Never inlined: inlined, its calls would put the stack frame back in the fast handler.
    #[inline(never)]
    fn op_add_slow(code, pc, cx) {
        // SAFETY: as in `decode!`: `pc` was checked before the fast handler ran.
        let (dst, a, b) = match unsafe { code.get_unchecked(pc) }.get() {
            Insn::Add { dst, a, b } => {
                check!(dst, a, b);
                (dst, r!(a), r!(b))
            }
            Insn::AddImm { dst, a, imm, .. } => {
                check!(dst, a);
                (dst, r!(a), Val::int(i32::from(imm)))
            }
            // Its `add` alone; the `Jump` after it runs the loop's test.
            Insn::AddLoop { reg, step, .. } => {
                check!(reg);
                (reg, r!(reg), Val::int(i32::from(step)))
            }
            _ => unreachable!("op_add_slow reached from a non-add instruction"),
        };
        // In-place append into a growable string block (or two short strings) avoids
        // `a.converts()`, the `add_slow` call, and `Heap::operate`.
        if let Some(value) = cx.vm.heap.append(cx.program.pool(), a, b) {
            w!(dst, value);
            safepoint!();
            next!(pc + 1)
        }
        // A part of a longer string (`addition` in vela-front), usually one already.
        if a == Val::str(crate::value::EMPTY) && matches!(b.unpack(), V::Str(_)) {
            w!(dst, b);
            next!(pc + 1)
        }
        if (matches!(a.unpack(), V::Str(_)) || matches!(b.unpack(), V::Str(_)))
            && let Some(value) = cx.vm.heap.concat_two(cx.program.pool(), a, b)
        {
            match value {
                Ok(value) => w!(dst, value),
                Err(error) => fail!(error),
            }
            safepoint!();
            next!(pc + 1)
        }
        let (a, b) = if a.converts() || b.converts() {
            match cx.vm.heap.array_operands(cx.program.pool(), a, b, false) {
                Some(pair) => pair,
                None => {
                    object_operator!(pc + 1);
                    (a, b)
                }
            }
        } else {
            (a, b)
        };
        let value = match add_slow(cx, a, b) {
            Ok(value) => value,
            Err(error) => fail!(error),
        };
        // `add_slow` touches `vm.heap`, never `vm.regs`: the frame is where it was.
        w!(dst, value);
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    /// `sub`, `mul` and `div` when the operands are not both numbers.
    // Never inlined: inlined, its calls would put the stack frame back in the fast handler.
    #[inline(never)]
    fn op_arith_slow(code, pc, cx) {
        // SAFETY: as in `decode!`: `pc` was checked before the fast handler ran.
        let (dst, a, b, op) =
            match unsafe { code.get_unchecked(pc) }.get() {
                Insn::Sub { dst, a, b } => (dst, a, Ok(b), Arith::Sub),
                Insn::Mul { dst, a, b } => (dst, a, Ok(b), Arith::Mul),
                Insn::Div { dst, a, b } => (dst, a, Ok(b), Arith::Div),
                Insn::Rem { dst, a, b } => (dst, a, Ok(b), Arith::Rem),
                Insn::SubImm { dst, a, imm, .. } => (dst, a, Err(imm), Arith::Sub),
                Insn::MulImm { dst, a, imm, .. } => (dst, a, Err(imm), Arith::Mul),
                Insn::RemImm { dst, a, imm, .. } => (dst, a, Err(imm), Arith::Rem),
                // Only `arith!` in those handlers jumps here. Checked, not assumed:
                // this handler has a frame anyway, so the panic path costs nothing.
                _ => unreachable!("op_arith_slow reached from a non-arith instruction"),
            };
        check!(dst, a);
        // The right operand: a register, or (`Err`) the instruction's constant.
        let b = match b {
            Ok(b) => {
                check!(b);
                r!(b)
            }
            Err(imm) => Val::int(i32::from(imm)),
        };
        if r!(a).converts() || b.converts() {
            object_operator!(pc + 1);
        }
        let value = match arith_slow(cx, r!(a), b, op) {
            Ok(value) => value,
            Err(error) => fail!(error),
        };
        // `arith_slow` touches `vm.heap`, never `vm.regs`: the frame is where it was.
        w!(dst, value);
        next!(pc + 1)
    }
}

handler! {
    /// `less` when the operands are not both numbers.
    // Never inlined: inlined, its calls would put the stack frame back in the fast handler.
    #[inline(never)]
    fn op_less_slow(code, pc, cx) {
        decode!(Insn::Less { dst, a, b });
        check!(dst, a, b);
        if r!(a).converts() || r!(b).converts() {
            object_operator!(pc + 1);
        }
        let less = match less_slow(cx, r!(a), r!(b)) {
            Ok(less) => less,
            Err(error) => fail!(error),
        };
        // `less_slow` touches `vm.heap`, never `vm.regs`: the frame is where it was.
        w!(dst, Val::bool(less));
        next!(pc + 1)
    }
}

handler! {
    /// `less_eq` and `loose_eq` when the operands are not both numbers.
    // Never inlined: inlined, its calls would put the stack frame back in the fast handler.
    #[inline(never)]
    fn op_compare_slow(code, pc, cx) {
        // SAFETY: as in `decode!`: `pc` was checked before the fast handler ran.
        let insn = unsafe { code.get_unchecked(pc) }.get();
        let (dst, a, b) = match insn {
            Insn::LessEq { dst, a, b }
            | Insn::GreaterEq { dst, a, b }
            | Insn::Greater { dst, a, b }
            | Insn::LooseEq { dst, a, b } => (dst, a, b),
            _ => unreachable!("op_compare_slow reached from a non-comparison instruction"),
        };
        check!(dst, a, b);
        let (x, y) = (r!(a), r!(b));
        let (x, y) = if x.converts() || y.converts() {
            let equality = matches!(insn, Insn::LooseEq { .. });
            match cx.vm.heap.array_operands(cx.program.pool(), x, y, equality) {
                Some(pair) => pair,
                None => {
                    object_operator!(pc + 1);
                    (x, y)
                }
            }
        } else {
            (x, y)
        };
        let result = match compare_slow(cx, insn, x, y) {
            Ok(result) => result,
            Err(error) => fail!(error),
        };
        // `compare_slow` reads `vm.heap`, never `vm.regs`: the frame is where it was.
        w!(dst, Val::bool(result));
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    /// `===` of two strings whose units must be compared.
    // Never inlined: inlined, its calls would put the stack frame back in the fast handler.
    #[inline(never)]
    fn op_strict_eq_slow(code, pc, cx) {
        decode!(Insn::StrictEq { dst, a, b });
        let equal = crate::value::strict_eq(cx.program.pool(), &cx.vm.heap, r!(a), r!(b));
        w!(dst, Val::bool(equal));
        next!(pc + 1)
    }
}

handler! {
    /// As `op_strict_eq_slow`, for either jump.
    #[inline(never)]
    fn op_jump_eq_slow(code, pc, cx) {
        // SAFETY: as in `decode!`: `pc` was checked before the fast handler ran.
        let insn = unsafe { code.get_unchecked(pc) }.get();
        let (a, b, target, when) = match insn {
            Insn::JumpIfStrictEq { a, b, target } => (a, b, target, true),
            Insn::JumpIfNotStrictEq { a, b, target } => (a, b, target, false),
            _ => unreachable!("op_jump_eq_slow reached from another instruction"),
        };
        if crate::value::strict_eq(cx.program.pool(), &cx.vm.heap, r!(a), r!(b)) == when {
            jump!(crate::load::target(pc, target.into()))
        } else {
            next!(pc + 1)
        }
    }
}

handler! {
    /// Either jump on `typeof` of an object: some are functions.
    #[inline(never)]
    fn op_jump_is_slow(code, pc, cx) {
        // SAFETY: as in `decode!`: `pc` was checked before the fast handler ran.
        let insn = unsafe { code.get_unchecked(pc) }.get();
        let (value, test, target, when) = match insn {
            Insn::JumpIfIs { value, test, target } => (value, test, target, true),
            Insn::JumpIfNotIs { value, test, target } => (value, test, target, false),
            _ => unreachable!("op_jump_is_slow reached from another instruction"),
        };
        if crate::immediate::is(&cx.vm.heap, test, r!(value)) == when {
            jump!(crate::load::target(pc, target.into()))
        } else {
            next!(pc + 1)
        }
    }
}

handler! {
    #[inline(never)]
    fn op_unit_at_slow(code, pc, cx) {
        let Some(Insn::UnitAt { point, dst, text, at }) = code.get(pc).map(std::cell::Cell::get) else {
            unreachable!("op_unit_at_slow reached from another instruction")
        };
        let unit = cx.vm.unit_at(cx.program, r!(text), r!(at), point);
        w!(dst, unit);
        next!(pc + 1)
    }
}

handler! {
    /// `**`, the bitwise operators and `~` off their fast paths: operands that are not
    /// numbers, or numbers whose ToInt32 needs more than a truncating cast.
    // Never inlined: inlined, its calls would put the stack frame back in the fast handler.
    #[inline(never)]
    fn op_numeric_slow(code, pc, cx) {
        // SAFETY: as in `decode!`: `pc` was checked before the fast handler ran.
        let insn = unsafe { code.get_unchecked(pc) }.get();
        let Some((op, dst, a, b)) = insn.numeric() else {
            unreachable!("op_numeric_slow reached from a non-numeric instruction")
        };
        check!(dst, a, b);
        let (x, y) = (r!(a), r!(b));
        if x.converts() || y.converts() {
            object_operator!(pc + 1);
        }
        let op = match insn {
            Insn::BitNot { .. } => Arith::BitNot,
            _ => Arith::of(op),
        };
        let value = match cx.vm.heap.operate(cx.program.pool(), op, x, y) {
            Ok(value) => value,
            Err(error) => fail!(error),
        };
        w!(dst, value);
        next!(pc + 1)
    }
}

handler! {
    /// `jng` when the operands are not both numbers.
    // Never inlined: inlined, its calls would put the stack frame back in the fast handler.
    #[inline(never)]
    fn op_jng_slow(code, pc, cx) {
        decode!(Insn::JumpIfNotGreater { a, b, target });
        check!(a, b);
        let greater = match cx.vm.awaited(pc, cx.base, cx.top) {
            Some(result) => result.truthy(),
            None => {
                if r!(a).converts() || r!(b).converts() {
                    // SAFETY: as in `decode!`.
                    let insn = unsafe { code.get_unchecked(pc) }.get();
                    match cx.vm.step_operator(cx.program, insn, pc, pc, cx.base, cx.top, &cx.limits) {
                        Ok(crate::OpStep::None) => match less_slow(cx, r!(b), r!(a)) {
                            Ok(greater) => greater,
                            Err(error) => fail!(error),
                        },
                        Ok(crate::OpStep::Entered { base, top, pc }) => {
                            spend_here!();
                            cx.base = base;
                            cx.top = top;
                            refresh!();
                            next!(pc)
                        }
                        Ok(crate::OpStep::Branch(greater)) => greater,
                        Ok(crate::OpStep::Done) => unreachable!("fused branch has no dst"),
                        Err(error) => fail!(error),
                    }
                } else {
                    match less_slow(cx, r!(b), r!(a)) {
                        Ok(greater) => greater,
                        Err(error) => fail!(error),
                    }
                }
            }
        };
        if !greater {
            jump!(crate::load::target(pc, target.into()))
        } else {
            next!(pc + 1)
        }
    }
}

handler! {
    /// `jnl` when the operands are not both numbers.
    // Never inlined: inlined, its calls would put the stack frame back in the fast handler.
    #[inline(never)]
    fn op_jnl_slow(code, pc, cx) {
        decode!(Insn::JumpIfNotLess { a, b, target });
        check!(a, b);
        let less = match cx.vm.awaited(pc, cx.base, cx.top) {
            Some(result) => result.truthy(),
            None => {
                if r!(a).converts() || r!(b).converts() {
                    // SAFETY: as in `decode!`.
                    let insn = unsafe { code.get_unchecked(pc) }.get();
                    match cx.vm.step_operator(cx.program, insn, pc, pc, cx.base, cx.top, &cx.limits) {
                        Ok(crate::OpStep::None) => match less_slow(cx, r!(a), r!(b)) {
                            Ok(less) => less,
                            Err(error) => fail!(error),
                        },
                        Ok(crate::OpStep::Entered { base, top, pc }) => {
                            spend_here!();
                            cx.base = base;
                            cx.top = top;
                            refresh!();
                            next!(pc)
                        }
                        Ok(crate::OpStep::Branch(less)) => less,
                        Ok(crate::OpStep::Done) => unreachable!("fused branch has no dst"),
                        Err(error) => fail!(error),
                    }
                } else {
                    match less_slow(cx, r!(a), r!(b)) {
                        Ok(less) => less,
                        Err(error) => fail!(error),
                    }
                }
            }
        };
        if !less {
            jump!(crate::load::target(pc, target.into()))
        } else {
            next!(pc + 1)
        }
    }
}

handler! {
    /// `to_number`, `to_numeric`, `inc` and `dec` when the operand is not a number: a
    /// BigInt, or an object the prelude converts.
    // Never inlined: inlined, its calls would put the stack frame back in the fast handler.
    #[inline(never)]
    fn op_numeric_unary_slow(code, pc, cx) {
        // SAFETY: as in `decode!`: `pc` was checked before the fast handler ran.
        let (dst, src, op) = match unsafe { code.get_unchecked(pc) }.get() {
            Insn::ToNumber { dst, src } => (dst, src, Arith::ToNumber),
            Insn::ToNumeric { dst, src } => (dst, src, Arith::ToNumeric),
            Insn::Inc { dst, src } => (dst, src, Arith::Inc),
            // Its `inc` alone; the `Jump` after it runs the loop's test.
            Insn::IncLoop { reg, .. } => (reg, reg, Arith::Inc),
            Insn::Dec { dst, src } => (dst, src, Arith::Dec),
            _ => unreachable!("op_numeric_unary_slow reached from another instruction"),
        };
        check!(dst, src);
        if r!(src).converts() {
            object_operator!(pc + 1);
        }
        let value = match cx.vm.heap.operate(cx.program.pool(), op, r!(src), r!(src)) {
            Ok(value) => value,
            Err(error) => fail!(error),
        };
        w!(dst, value);
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    /// `neg` when the operand is not a number.
    // Never inlined: inlined, its calls would put the stack frame back in the fast handler.
    #[inline(never)]
    fn op_neg_slow(code, pc, cx) {
        decode!(Insn::Neg { dst, src });
        check!(dst, src);
        if r!(src).converts() {
            object_operator!(pc + 1);
        }
        let value = match cx.vm.heap.operate(cx.program.pool(), Arith::Neg, r!(src), r!(src)) {
            Ok(value) => value,
            Err(error) => fail!(error),
        };
        w!(dst, value);
        next!(pc + 1)
    }
}

handler! {
    /// `call` when `enter_fast` declines: `enter` grows what has to grow, or fails.
    /// The step was spent by `op_call`.
    // Never inlined: inlined, its calls would put the stack frame back in the fast handler.
    #[inline(never)]
    fn op_call_slow(code, pc, cx) {
        decode!(Insn::Call { dst, args });
        // `[func, len, slots...]`
        let func = cx.program.operands[args as usize];
        cx.vm.fault_pc = pc;
        let entered = cx.vm.enter(
            cx.program,
            func,
            Val::function(func),
            None,
            Val::UNDEFINED,
            args + 1,
            cx.base,
            cx.top,
            pc + 1,
            dst.into(),
            &cx.limits,
            true,
        );
        let (base, top, entry) = match entered {
            Ok(callee) => callee,
            Err(error) => fail!(error),
        };
        // Switch to the callee's frame, from scratch: `enter` may have moved `vm.regs`.
        cx.base = base;
        cx.top = top;
        refresh!();
        next!(entry)
    }
}

handler! {
    /// `call.value` when `enter_fast` declines. `op_call_value` checked the callee and
    /// spent the step; the callee is read again, unchanged.
    // Never inlined: inlined, its calls would put the stack frame back in the fast handler.
    #[inline(never)]
    fn op_call_value_slow(code, pc, cx) {
        decode!(Insn::CallValue { dst, args });
        // `[callee, len, slots...]`
        let callee = cx.program.operands[args as usize];
        // A class called without `new` (the prelude's `String(x)`): its constructor, with
        // no `this`. `op_call_value` sent it here before spending the step.
        let value = r!(callee);
        let class = cx.vm.heap.constructor(value);
        if class.is_some() {
            spend_here!();
            // A `TypeError`, but for the built-in classes that allow it.
            match cx.vm.heap.class_call(value) {
                None => fail!(RunError::Fault(Fault::NeedsNew)),
                Some(crate::heap::ClassCall::Construct) => {
                    cx.vm.fault_pc = pc;
                    let entered = cx.vm.enter_new(cx.program, value, args + 1, cx.base, cx.top, pc + 1, dst.into(), &cx.limits);
                    let (base, top, entry) = match entered {
                        Ok(callee) => callee,
                        Err(error) => fail!(error),
                    };
                    cx.base = base;
                    cx.top = top;
                    refresh!();
                    next!(entry)
                }
                Some(crate::heap::ClassCall::Constructor) => {}
            }
        }
        cx.call = Call { callee: class.unwrap_or(value), this: Val::UNDEFINED, args: args + 1, dst, left: false };
        slow!(op_make_call)
    }
}

handler! {
    #[inline(never)]
    fn op_array_push_slow(code, pc, cx) {
        decode!(Insn::ArrayPush { dst, array, value });
        check!(dst, array, value);
        let target = r!(array);
        if let Err(error) = cx.vm.heap.append_elements(target, &[r!(value)]) {
            fail!(error)
        }
        w!(dst, target);
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    #[inline(never)]
    fn op_array_extend_slow(code, pc, cx) {
        decode!(Insn::ArrayExtend { dst, array, src });
        check!(dst, array, src);
        let target = r!(array);
        if let Err(error) = cx.vm.extend_array(cx.program.pool(), target, r!(src)) {
            fail!(error)
        }
        w!(dst, target);
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    /// `call.spread`, whose operands are `[callee, this, array, count, slots...]`, of a function
    /// called lately with an array without holes: enters it as a plain call does.
    #[inline(never)]
    fn op_call_spread_plain(code, pc, cx) {
        decode!(Insn::CallSpread { dst, args });
        check!(dst);
        if cx.vm.current_realm == Val::UNDEFINED
            && !cx.vm.heap.construct_call
            && let Some(&[callee, this, array, count, ref lead @ ..]) = cx.program.operands.get(args as usize..)
            && let Some(lead) = lead.get(..count as usize)
            && let Some((array, false)) = cx.vm.heap.apply_array(r!(array))
            && let callee = r!(callee)
            && let Some(target) = target_of(cx.vm, cx.program, callee)
        {
            let this = r!(this);
            spend_here!();
            if let Some(entry) = enter_target(cx, target, lead, pc + 1, dst.into()) {
                let vm = &mut *cx.vm;
                let params = &mut vm.regs[cx.base..cx.base + usize::from(target.params)];
                let given = vm.heap.elements(array);
                for (param, &value) in params[..target.takes()].iter_mut().skip(lead.len()).zip(given) {
                    *param = value;
                }
                target.count(params, lead.len() + given.len());
                vm.this_arg = this;
                refresh!();
                next_with_this!(entry, this)
            }
        }
        slow!(op_call_spread_slow)
    }
}

handler! {
    /// `call.spread` and `call.method.spread`.
    #[inline(never)]
    fn op_call_spread_slow(code, pc, cx) {
        let insn = code[pc].get();
        let (Insn::CallSpread { dst, .. } | Insn::CallForward { dst, .. } | Insn::CallMethodSpread { dst, .. }) = insn else {
            unreachable!("only these three come here")
        };
        check!(dst);
        spend_here!();
        let (base, top) = (cx.base, cx.top);
        // For a stack captured in what is called.
        cx.vm.fault_pc = pc;
        let made = match insn {
            Insn::CallMethodSpread { args, .. } => {
                cx.vm.call_method_spread(cx.program, cx.host, cx.limits, args, dst, base, top, pc, pc + 1)
            }
            Insn::CallSpread { args, .. } => cx.vm.call_spread(cx.program, cx.host, cx.limits, args, dst, base, top, pc + 1),
            Insn::CallForward { args, .. } => cx.vm.call_forward(cx.program, cx.limits, args, dst, base, top, pc + 1),
            _ => unreachable!("matched above"),
        };
        match made {
            Ok(Made::Value(value)) => {
                refresh!();
                w!(dst, value);
                safepoint!();
                next!(pc + 1)
            }
            Ok(Made::Entered { pc, base, top }) => {
                cx.base = base;
                cx.top = top;
                refresh!();
                next!(pc)
            }
            Err(error) => fail!(error),
        }
    }
}

handler! {
    /// Makes `cx.call`, a step spent for it, of a function with a native body.
    #[inline(never)]
    fn op_call_body(code, pc, cx) {
        let call = cx.call;
        let (base, top) = (cx.base, cx.top);
        // For a stack captured in what is called.
        cx.vm.fault_pc = pc;
        match cx.vm.call_body_here(cx.program, cx.host, cx.limits, call.callee, call.this, call.args, base, top) {
            Ok(Some(value)) => {
                refresh!();
                w!(call.dst, value);
                safepoint!();
                next!(pc + 1)
            }
            // `new`.
            Ok(None) => slow!(op_make_call),
            Err(error) => fail!(error),
        }
    }
}

handler! {
    /// Makes `cx.call`, a step spent for it, through `cx.leaf`.
    #[inline(never)]
    fn op_call_leaf(code, pc, cx) {
        let call = cx.call;
        let (base, top) = (cx.base, cx.top);
        let argc = cx.vm.pass_args(cx.program, call.args, base, top);
        let vm = &mut *cx.vm;
        let value = (cx.leaf)(&mut vm.heap, cx.program.pool(), call.this, &vm.regs[top..top + argc]);
        refresh!();
        if value == Val::UNINIT {
            if let Some(error) = cx.vm.heap.failed.take() {
                fail!(error)
            }
            cx.call.left = true;
            slow!(op_make_call)
        }
        w!(call.dst, value);
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    /// Makes `cx.call`, a step spent for it, of a primordial: through the leaf of what it
    /// captured, whose arguments follow the receiver.
    #[inline(never)]
    fn op_call_uncurried(code, pc, cx) {
        let call = cx.call;
        let heap = &cx.vm.heap;
        let leaf = heap.uncurried(call.callee).and_then(|method| match method.unpack() {
            V::Fn(func) => heap.direct(func)?.leaf,
            V::Closure(index) => heap.direct(heap.closure(index)?.func)?.leaf,
            _ => None,
        });
        let Some(leaf) = leaf else { slow!(op_make_call) };
        let top = cx.top;
        let argc = cx.vm.pass_args(cx.program, call.args, cx.base, top);
        if argc == 0 {
            refresh!();
            slow!(op_make_call)
        }
        let vm = &mut *cx.vm;
        let value = leaf(&mut vm.heap, cx.program.pool(), vm.regs[top], &vm.regs[top + 1..top + argc]);
        refresh!();
        if value == Val::UNINIT {
            if let Some(error) = cx.vm.heap.failed.take() {
                fail!(error)
            }
            slow!(op_make_call)
        }
        w!(call.dst, value);
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    /// Makes `cx.call`, a step spent for it, of what `bind` made: enters the function it is
    /// bound to, its bound arguments put before those given.
    #[inline(never)]
    fn op_call_bound(code, pc, cx) {
        let call = cx.call;
        if cx.vm.current_realm == Val::UNDEFINED
            && let Some(parts) = cx.vm.heap.bound_parts(call.callee)
            && let &[target, receiver, _, _, ref first @ ..] = cx.vm.heap.elements(parts)
        {
            let count = first.len();
            if let Some(target) = target_of(cx.vm, cx.program, target)
                && let Some(argv) = arguments(cx.program, call.args)
                && let Some(entry) = enter_target(cx, target, argv, pc + 1, call.dst.into())
            {
                let vm = &mut *cx.vm;
                let params = target.takes();
                let bound = count.min(params);
                if bound > 0 {
                    let regs = &mut vm.regs[cx.base..cx.base + params];
                    for i in (bound..params).rev() {
                        regs[i] = regs[i - bound];
                    }
                    regs[..bound].copy_from_slice(&vm.heap.elements(parts)[4..4 + bound]);
                }
                target.count(&mut vm.regs[cx.base..cx.base + usize::from(target.params)], count + argv.len());
                vm.this_arg = receiver;
                refresh!();
                next_with_this!(entry, receiver)
            }
        }
        slow!(op_make_call)
    }
}

handler! {
    /// Makes `cx.call`, a step spent for it, of `Function.prototype.call`: enters the function
    /// it is called on, with the first argument as its receiver.
    #[inline(never)]
    fn op_call_call(code, pc, cx) {
        let call = cx.call;
        if cx.vm.current_realm == Val::UNDEFINED
            && let Some(target) = target_of(cx.vm, cx.program, call.this)
            && let Some(argv) = arguments(cx.program, call.args)
        {
            let (receiver, argv) = match argv {
                [receiver, argv @ ..] => (r!(*receiver), argv),
                [] => (Val::UNDEFINED, argv),
            };
            if let Some(entry) = enter_target(cx, target, argv, pc + 1, call.dst.into()) {
                cx.vm.this_arg = receiver;
                refresh!();
                next_with_this!(entry, receiver)
            }
        }
        slow!(op_make_call)
    }
}

handler! {
    /// As `op_call_call`, of `Function.prototype.apply` with an array without holes or an
    /// `arguments` object.
    #[inline(never)]
    fn op_call_apply(code, pc, cx) {
        let call = cx.call;
        if cx.vm.current_realm == Val::UNDEFINED
            && let Some(target) = target_of(cx.vm, cx.program, call.this)
            && let Some(&[receiver, list, ..]) = arguments(cx.program, call.args)
        {
            let (receiver, list) = (r!(receiver), r!(list));
            let plain = matches!(cx.vm.heap.apply_array(list), Some((_, false)));
            if (plain || cx.vm.heap.arguments_elements(list).is_some())
                && let Some(entry) = enter_target(cx, target, &[], pc + 1, call.dst.into())
            {
                let vm = &mut *cx.vm;
                let given = match list.as_array() {
                    Some(index) => vm.heap.elements(index),
                    None => vm.heap.arguments_elements(list).unwrap_or(&[]),
                };
                let params = &mut vm.regs[cx.base..cx.base + usize::from(target.params)];
                for (param, &value) in params[..target.takes()].iter_mut().zip(given) {
                    *param = value;
                }
                target.count(params, given.len());
                vm.this_arg = receiver;
                refresh!();
                next_with_this!(entry, receiver)
            }
        }
        slow!(op_make_call)
    }
}

handler! {
    /// Makes `cx.call`, a step spent for it: in Rust for a function that has a way there,
    /// else by entering its code. Its arguments are put in the same place for either.
    #[inline(never)]
    fn op_make_call(code, pc, cx) {
        let call = cx.call;
        let (base, top) = (cx.base, cx.top);
        // For a stack captured in what is called.
        cx.vm.fault_pc = pc;
        let argc = cx.vm.pass_args(cx.program, call.args, base, top);
        match cx.vm.make_call(cx.program, cx.host, cx.limits, call, argc, base, top, pc + 1) {
            Ok(Made::Value(value)) => {
                refresh!();
                w!(call.dst, value);
                safepoint!();
                next!(pc + 1)
            }
            Ok(Made::Entered { pc, base, top }) => {
                cx.base = base;
                cx.top = top;
                refresh!();
                next!(pc)
            }
            Err(error) => fail!(error),
        }
    }
}

handler! {
    /// `new.cell` when `cells` is full.
    // Never inlined: inlined, its calls would put the stack frame back in the fast handler.
    #[inline(never)]
    fn op_new_cell_slow(code, pc, cx) {
        decode!(Insn::NewCell { slot });
        check!(slot);
        let cell = heap!().new_cell();
        w!(slot, cell);
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    /// `fn` while a `vm` realm is active: the function has to remember that realm.
    #[inline(never)]
    fn op_fn_slow(code, pc, cx) {
        decode!(Insn::Fn { dst, func });
        let value = match cx.vm.materialize_public(cx.program, func) {
            Ok(value) => value,
            Err(error) => fail!(error),
        };
        w!(dst, value);
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    /// `closure` when its operands are out of range or a `Vec` it pushes to is full.
    // Never inlined: inlined, its calls would put the stack frame back in the fast handler.
    #[inline(never)]
    fn op_closure_slow(code, pc, cx) {
        decode!(Insn::Closure { dst, caps });
        let program = cx.program;
        let ops = &program.operands[..];
        let func = ops[caps as usize];
        let caps = caps + 1;
        let len = ops[caps as usize];
        let mut cells = std::mem::take(&mut cx.vm.scratch);
        cells.clear();
        for &slot in &ops[caps as usize + 1..][..len as usize] {
            cells.push(cell!(slot));
        }
        let realm = cx.vm.realm_for_new(cx.program, func);
        let closure = cx.vm.closure_in(cx.program, func, &cells, realm);
        cx.vm.scratch = cells;
        let closure = match closure {
            Ok(closure) => closure,
            Err(error) => fail!(error),
        };
        w!(dst, closure);
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    /// `new.object` when the object slab or slot storage must grow.
    #[inline(never)]
    fn op_new_object_slow(code, pc, cx) {
        decode!(Insn::NewObject { dst });
        check!(dst);
        let object = match cx.vm.heap.new_object(0) {
            Ok(object) => object,
            Err(error) => fail!(error),
        };
        w!(dst, object);
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    /// Where `spend!` goes with no step left: takes more from the budget and runs the
    /// instruction, which had done nothing yet, again.
    #[cold]
    #[inline(never)]
    fn op_refuel(code, pc, cx) {
        cx.vm.fault_pc = pc;
        if let Err(error) = cx.vm.take_steps(cx.host, cx.program, &cx.limits, cx.top, &mut cx.steps) {
            fail!(error)
        }
        // The one it counts as spent is the instruction's to spend.
        cx.steps += 1;
        refresh!();
        cx.vm.warm_functions(cx.program, pc, cx.base, cx.steps);
        cx.vm.wake_functions(cx.program, cx.steps);
        next!(pc)
    }
}

handler! {
    /// Where `Atomics.wait` goes when it slept for a while and still waits: looks for what
    /// `op_refuel` looks for, and runs the instruction again.
    #[cold]
    #[inline(never)]
    fn op_still_waits(code, pc, cx) {
        cx.vm.fault_pc = pc;
        let done = if cx.host.interrupted() {
            Err(RunError::Interrupted)
        } else if cx.host.asked() {
            cx.vm.attend(cx.program, cx.host, cx.limits, cx.top)
        } else {
            Ok(())
        };
        if let Err(error) = done {
            cx.vm.heap.stop_waiting();
            fail!(error)
        }
        refresh!();
        next!(pc)
    }
}

handler! {
    /// An instruction that called JavaScript for something it needs runs again with that, and got
    /// machine code in between. Only its own handler knows how it goes on, so it has its place back.
    #[cold]
    #[inline(never)]
    fn op_run_again(code, pc, cx) {
        code[pc].set(cx.program.known(pc));
        next!(pc)
    }
}

handler! {
    /// Fails as the built-in did that compiled code called at `pc`.
    #[cold]
    #[inline(never)]
    fn op_failed(code, pc, cx) {
        match cx.vm.heap.failed.take() {
            Some(error) => fail!(error),
            None => next!(pc),
        }
    }
}

handler! {
    /// The code of a function, from here on.
    #[inline(never)]
    fn op_enter_code(code, pc, cx) {
        let out = if cx.vm.runs_only() {
            cx.vm.run_only(cx.program, cx.host, &cx.limits, pc, &mut cx.base, &mut cx.top, &mut cx.steps)
        } else {
            cx.vm.run_native(cx.program, &cx.limits, pc, &mut cx.base, &mut cx.top, &mut cx.steps)
        };
        match out {
            Some(crate::tier::Out::At(to)) => {
                refresh!();
                next!(to)
            }
            Some(crate::tier::Out::NoSteps { from, to }) => {
                refresh!();
                cx.vm.fault_pc = from;
                slow!(op_refuel_jump, to)
            }
            Some(crate::tier::Out::Due(to)) => {
                refresh!();
                safepoint!();
                next!(to)
            }
            // Its task, if it was one's, has ended already: one that still runs is whose code resumed it.
            Some(crate::tier::Out::Last(value)) => core::mem::forget(cx.outcome.replace(Ok(value))),
            Some(crate::tier::Out::Failed(at)) => {
                refresh!();
                slow!(op_failed, at)
            }
            Some(crate::tier::Out::Alone(at)) => {
                refresh!();
                slow!(fallback, at)
            }
            Some(crate::tier::Out::Ended(value)) => core::mem::forget(cx.outcome.replace(Ok(value))),
            Some(crate::tier::Out::Uncaught) => {
                cx.ended = true;
                let error = cx.vm.heap.failed.take().expect("`Vm::run_only` put it there");
                core::mem::forget(cx.outcome.replace(Err(error)));
            }
            // The instruction by itself, in the `match` loop: here it is this one again.
            Some(crate::tier::Out::Here) | None => slow!(fallback),
        }
    }
}

handler! {
    /// Where `jump!` goes with no step left: `pc` is the jump's target, `fault_pc` its own.
    #[cold]
    #[inline(never)]
    fn op_refuel_jump(code, pc, cx) {
        if let Err(error) = cx.vm.take_steps(cx.host, cx.program, &cx.limits, cx.top, &mut cx.steps) {
            core::mem::forget(cx.outcome.replace(Err(error)));
            return;
        }
        refresh!();
        cx.vm.warm(cx.program, pc, cx.base..cx.top, cx.steps);
        cx.vm.warm_functions(cx.program, pc, cx.base, cx.steps);
        cx.vm.wake_functions(cx.program, cx.steps);
        next!(pc)
    }
}

handler! {
    /// `return` from the last frame of a stack: a generator's, back to the stack that
    /// resumed it, or the outermost function's, and the run is over.
    #[inline(never)]
    fn op_return_last(code, pc, cx) {
        // SAFETY: as in `decode!`.
        let value = match unsafe { code.get_unchecked(pc) }.get() {
            Insn::ReturnIs { value } => value.val(),
            Insn::Return { src } => r!(src),
            _ => Val::UNDEFINED,
        };
        returns_last!(value)
    }
}

handler! {
    /// `get.index` of no array element: a typed array's, or a hidden slot of the prelude's.
    #[inline(never)]
    fn op_get_index_other(code, pc, cx) {
        decode!(Insn::GetIndex { dst, obj, key });
        check!(dst, obj, key);
        let (target, key) = (r!(obj), r!(key));
        let heap = &cx.vm.heap;
        let Some(value) = heap.element(target, key).or_else(|| heap.char_fast(cx.program.pool(), target, key)) else {
            slow!(op_get_index_slow)
        };
        w!(dst, value);
        next!(pc + 1)
    }
}

handler! {
    /// `set.index` of no array element: a typed array's.
    #[inline(never)]
    fn op_set_index_other(code, pc, cx) {
        decode!(Insn::SetIndex { obj, key, src });
        check!(obj, key, src);
        if cx.vm.heap.set_element_fast(r!(obj), r!(key), r!(src)).is_none() {
            slow!(op_set_index_slow)
        }
        next!(pc + 1)
    }
}

/// [each_fast] with the handler's own copy for `KIND`, so that no element asks which
/// loop it is in.
macro_rules! each_handlers {
    ($($name:ident $back:literal $kind:expr, $typed:literal;)*) => {$(
        handler! {
            #[inline(never)]
            fn $name(code, pc, cx) {
                decode!(Insn::EachNext { kind });
                let each = Each::ALL[kind as usize % Each::ALL.len()];
                let mut frame = (cx.base, cx.top);
                if !cx.vm.heap.due()
                    && let Some(step) = each_fast::<$back, { $kind }, $typed>(cx.vm, cx.program, &cx.limits, &mut frame, each, pc)
                {
                    (cx.base, cx.top) = frame;
                    match step {
                        EachFast::Enter(entry) => {
                            refresh!();
                            next!(entry)
                        }
                        EachFast::Done { dst, ret_pc, value } => {
                            refresh!();
                            w!(dst, value);
                            next!(ret_pc)
                        }
                    }
                }
                slow!(op_each_next_slow)
            }
        }
    )*};
}

each_handlers! {
    op_each_map false Each::Map as usize, false;
    op_each_visit false Each::Visit as usize, false;
    op_each_filter false Each::Filter as usize, false;
    op_each_some false Each::Some as usize, false;
    op_each_every false Each::Every as usize, false;
    op_each_find false Each::Find as usize, false;
    op_each_find_index false Each::FindIndex as usize, false;
    op_each_reduce false Each::Reduce as usize, false;
    op_each_group_by false Each::GroupBy as usize, false;
    op_each_map_group_by false Each::MapGroupBy as usize, false;
    op_each_replace false Each::Replace as usize, false;
    op_each_map_visit false Each::MapVisit as usize, false;
    op_each_set_visit false Each::SetVisit as usize, false;
    op_each_other false usize::MAX, false;
    op_each_back true usize::MAX, false;
    op_each_typed_map false Each::Map as usize, true;
    op_each_typed_visit false Each::Visit as usize, true;
    op_each_typed_filter false Each::Filter as usize, true;
    op_each_typed_some false Each::Some as usize, true;
    op_each_typed_every false Each::Every as usize, true;
    op_each_typed_find false Each::Find as usize, true;
    op_each_typed_find_index false Each::FindIndex as usize, true;
    op_each_typed_reduce false Each::Reduce as usize, true;
    op_each_typed false usize::MAX, true;
    op_each_typed_back true usize::MAX, true;
}

handler! {
    /// The step of `array.forEach(f)` and its kin that `each_fast` leaves: the end of the
    /// loop, a hole, a collection due, an array to grow. `op_each_next` spent the step.
    #[inline(never)]
    fn op_each_next_slow(code, pc, cx) {
        decode!(Insn::EachNext { kind });
        if kind == u16::MAX {
            cx.vm.fault_pc = pc;
            match cx.vm.iter_catch(cx.program, cx.host, cx.limits, cx.base) {
                Ok((pc, base, top)) => {
                    cx.base = base;
                    cx.top = top;
                    refresh!();
                    next!(pc)
                }
                Err(error) => fail!(error),
            }
        }
        if kind == u16::MAX - 1 {
            cx.vm.fault_pc = pc;
            match cx.vm.group_catch(cx.program, cx.host, cx.limits, cx.base) {
                Ok((pc, base, top)) => {
                    cx.base = base;
                    cx.top = top;
                    refresh!();
                    next!(pc)
                }
                Err(error) => fail!(error),
            }
        }
        safepoint!();
        let each = Each::ALL[kind as usize % Each::ALL.len()];
        let given = r!(crate::each_reg::GIVEN);
        cx.vm.fault_pc = pc;
        match cx.vm.each_next(cx.program, cx.host, cx.limits, each, cx.base, Some(given)) {
            Ok(crate::EachStep::Call { func, captures, argc }) => {
                match cx.vm.each_enter(cx.program, &cx.limits, each, cx.base, func, captures, argc) {
                    Ok((base, top, pc)) => {
                        cx.base = base;
                        cx.top = top;
                        refresh!();
                        next!(pc)
                    }
                    Err(error) => fail!(error),
                }
            }
            Ok(crate::EachStep::Done(value)) => {
                if each.guarded() {
                    cx.vm.handlers.pop();
                }
                // Returns from the loop's frame, as `return` does.
                let Some(caller) = cx.vm.frames.pop().or_else(|| cx.vm.leave_task()) else {
                    core::mem::forget(cx.outcome.replace(Ok(value)));
                    return;
                };
                cx.base = caller.base as usize;
                cx.top = caller.top as usize;
                cx.vm.restore_realm();
                refresh!();
                w!(caller.dst, value);
                next!(caller.ret_pc as usize)
            }
            Err(error) => {
                // The loop's own handler is not for what the loop throws itself.
                if each.guarded() {
                    cx.vm.handlers.pop();
                }
                fail!(error)
            }
        }
    }
}

handler! {
    /// `call.value` of what was not called lately, a built-in or something else to do first.
    #[inline(never)]
    fn op_call_value_other(code, pc, cx) {
        decode!(Insn::CallValue { dst, args });
        let Some(&callee) = cx.program.operands.get(args as usize) else {
            slow!(op_call_value_slow)
        };
        let callee = r!(callee);
        let (func, captures) = match callee.unpack() {
            V::Fn(func) => (func, None),
            V::Closure(index) => match cx.vm.heap.closure(index) {
                Some(rec) => (rec.func, Some(rec)),
                None => fail!(RunError::Fault(Fault::ClosureRange)),
            },
            // A class, or not a function: the slow path tells them apart.
            _ => slow!(op_call_value_slow),
        };
        spend!();
        let entered = match cx.vm.heap.direct(func) {
            None => enter_fast(cx, callee, func, captures, args + 1, pc + 1, dst.into()),
            Some(Entry { leaf: Some(leaf), .. }) => {
                cx.call = Call { callee, this: Val::UNDEFINED, args: args + 1, dst, left: false };
                cx.leaf = leaf;
                slow!(op_call_leaf)
            }
            Some(Entry { direct: Direct::Body, .. }) => {
                cx.call = Call { callee, this: Val::UNDEFINED, args: args + 1, dst, left: false };
                slow!(op_call_body)
            }
            Some(Entry { direct: Direct::Uncurried, .. }) => {
                cx.call = Call { callee, this: Val::UNDEFINED, args: args + 1, dst, left: false };
                slow!(op_call_uncurried)
            }
            Some(Entry { direct: Direct::Bound, .. }) => {
                cx.call = Call { callee, this: Val::UNDEFINED, args: args + 1, dst, left: false };
                slow!(op_call_bound)
            }
            Some(_) => None,
        };
        let Some(entry) = entered else {
            cx.call = Call { callee, this: Val::UNDEFINED, args: args + 1, dst, left: false };
            slow!(op_make_call)
        };
        refresh!();
        next!(entry)
    }
}

handler! {
    /// `call.this`, likewise.
    #[inline(never)]
    fn op_call_this_other(code, pc, cx) {
        decode!(Insn::CallThis { dst, args });
        let ops = &cx.program.operands;
        let at = args as usize;
        let (Some(&callee), Some(&this)) = (ops.get(at), ops.get(at + 1)) else {
            slow!(op_call_this_slow)
        };
        let (callee, this) = (r!(callee), r!(this));
        if cx.vm.heap.class_call(callee) == Some(crate::heap::ClassCall::Construct) {
            slow!(op_call_this_slow)
        }
        let arms = cx.vm.heap.construct_call;
        let class = cx.vm.heap.constructor(callee);
        if class.is_some() && !arms {
            slow!(op_call_this_slow)
        }
        // `super(a, b)` of a class called lately: a parent that only stores its parameters
        // needs no frame.
        if let Some(ctor) = class
            && cx.vm.current_realm == Val::UNDEFINED
            && let Some(known) = target_of(cx.vm, cx.program, ctor)
            && let Some(argv) = arguments(cx.program, args + 2)
        {
            spend!();
            if !cx.vm.heap.due() && only_stores(cx, known.entry, this, args).is_some() {
                let _ = cx.vm.heap.take_construct_receiver(this);
                w!(dst, Val::UNDEFINED);
                next!(pc + 1)
            }
            let Some(entry) = enter_target(cx, known, argv, pc + 1, dst.into()) else { slow!(op_call_this_slow) };
            let _ = cx.vm.heap.take_construct_receiver(this);
            cx.vm.this_arg = this;
            refresh!();
            next_with_this!(entry, this)
        }
        // `super()` of a parent that is no class: the slow path checks it is a constructor.
        if arms
            && class.is_none()
            && cx.vm.heap.constructing.is_none_or(|(_, class)| class != callee)
            && !cx.vm.heap.constructible(cx.program.pool(), callee)
        {
            slow!(op_call_this_slow)
        }
        let callee = class.unwrap_or(callee);
        let (func, captures) = match callee.unpack() {
            V::Fn(func) => (func, None),
            V::Closure(index) => match cx.vm.heap.closure(index) {
                Some(rec) => (rec.func, Some(rec)),
                None => slow!(op_call_this_slow),
            },
            _ => slow!(op_call_this_slow),
        };
        if let Some(entry) = cx.vm.heap.direct(func) {
            // A built-in method whose arguments ran code: as in `call.method`.
            if arms || class.is_some() {
                slow!(op_call_this_slow)
            }
            if ops.get(at + 2) == Some(&1)
                && cx.vm.heap.is_push(callee)
                && let Some(&slot) = ops.get(at + 3)
                && let Some(len) = cx.vm.heap.push_fast(this, r!(slot))
            {
                w!(dst, Val::num(f64::from(len)));
                next!(pc + 1)
            }
            spend!();
            cx.call = Call { callee, this, args: args + 2, dst, left: false };
            let Some(leaf) = entry.leaf else { slow!(op_make_call) };
            cx.leaf = leaf;
            slow!(op_call_leaf)
        }
        spend!();
        // `super(a, b)` of a parent that only stores its parameters: no frame.
        if cx.vm.current_realm == Val::UNDEFINED
            && !cx.vm.heap.due()
            && captures.is_none_or(|rec| rec.realm == Val::UNDEFINED)
            && let Some(info) = cx.program.is_local_func(func).and_then(|local| cx.program.funcs.get(local as usize))
            && !info.get().rest
            && only_stores(cx, info.get().entry, this, args).is_some()
        {
            if arms {
                let _ = cx.vm.heap.take_construct_receiver(this);
            }
            w!(dst, Val::UNDEFINED);
            next!(pc + 1)
        }
        let Some(entry) = enter_fast(cx, callee, func, captures, args + 2, pc + 1, dst.into()) else {
            slow!(op_call_this_slow)
        };
        if arms {
            let _ = cx.vm.heap.take_construct_receiver(this);
        }
        cx.vm.this_arg = this;
        refresh!();
        next_with_this!(entry, this)
    }
}

handler! {
    /// `call.method`, likewise. `a.push(x)` on an array with room is a store and a length bump.
    #[inline(never)]
    fn op_call_method_other(code, pc, cx) {
        decode!(Insn::CallMethod { dst, args });
        check!(dst);
        // `[site, len, slots...]`
        let ops = &cx.program.operands;
        let at = args as usize;
        let Some(&site) = ops.get(at) else { slow!(op_call_method_slow) };
        let Some(&s) = cx.vm.sites.get(site as usize) else { slow!(op_call_method_slow) };
        let target = r!(s.obj);
        let mut cached = cx.vm.heap.value_cached(target, s.ic);
        if cached.is_none()
            && let Some((value, ic)) = cx.vm.heap.get_shared(target, s.atom)
        {
            cx.vm.cache(site as usize, ic);
            cached = Some(value);
        }
        // `array.push(item)`, by name in the prelude (see `Vm::calls_by_name`).
        let pushes = match cached {
            Some(callee) => cx.vm.heap.is_push(callee),
            None => s.atom == crate::value::PUSH && (site as usize) < cx.vm.prelude_sites,
        };
        if pushes
            && ops.get(at + 1) == Some(&1)
            && let Some(&slot) = ops.get(at + 2)
            && let Some(len) = cx.vm.heap.push_fast(target, r!(slot))
        {
            w!(dst, Val::num(f64::from(len)));
            next!(pc + 1)
        }
        let Some(callee) = cached else { slow!(op_call_method_slow) };
        let (func, captures) = match callee.unpack() {
            V::Fn(func) => (func, None),
            V::Closure(index) => match cx.vm.heap.closure(index) {
                Some(rec) => (rec.func, Some(rec)),
                None => slow!(op_call_method_slow),
            },
            _ => slow!(op_call_method_slow),
        };
        spend!();
        let entered = match cx.vm.heap.direct(func) {
            None => enter_fast(cx, callee, func, captures, args + 1, pc + 1, dst.into()),
            Some(Entry { direct, leaf: Some(leaf) }) => {
                cx.call = Call { callee, this: target, args: args + 1, dst, left: false };
                cx.leaf = leaf;
                // Not `push`, which has the quicker way above.
                if cx.vm.current_realm == Val::UNDEFINED && !cx.vm.heap.is_push(callee) {
                    cx.vm.heap.targets.remember_built_in(callee, direct, leaf);
                }
                slow!(op_call_leaf)
            }
            Some(Entry { direct: Direct::Body, .. }) => {
                cx.call = Call { callee, this: target, args: args + 1, dst, left: false };
                slow!(op_call_body)
            }
            Some(Entry { direct: Direct::GeneratorNext, .. }) => {
                cx.call = Call { callee, this: target, args: args + 1, dst, left: false };
                slow!(op_call_gen_next)
            }
            Some(Entry { direct: Direct::Bound, .. }) => {
                cx.call = Call { callee, this: target, args: args + 1, dst, left: false };
                slow!(op_call_bound)
            }
            Some(Entry { direct: Direct::Call, .. }) => {
                cx.call = Call { callee, this: target, args: args + 1, dst, left: false };
                slow!(op_call_call)
            }
            Some(Entry { direct: Direct::Apply, .. }) => {
                cx.call = Call { callee, this: target, args: args + 1, dst, left: false };
                slow!(op_call_apply)
            }
            Some(_) => None,
        };
        let Some(entry) = entered else {
            cx.call = Call { callee, this: target, args: args + 1, dst, left: false };
            slow!(op_make_call)
        };
        cx.vm.this_arg = target;
        refresh!();
        next_with_this!(entry, target)
    }
}

handler! {
    /// `get.prop` of what is not an object: the `length` of an array or a string, which has
    /// no cache entry, else what the cache finds for a string, a number, an array or a function.
    #[inline(never)]
    fn op_get_value_prop(code, pc, cx) {
        decode_get!(dst, site);
        check!(dst);
        let Some(&s) = cx.vm.sites.get(site as usize) else { slow!(op_get_prop_slow) };
        let target = r!(s.obj);
        let heap = &cx.vm.heap;
        let value = match heap.array_length(target, s.atom) {
            Some(value) => value,
            None => match heap.string_length(target, s.atom) {
                Some(value) => value,
                None => match heap.value_cached(target, s.ic) {
                    Some(value) => value,
                    None => slow!(op_get_getter),
                },
            },
        };
        w!(dst, value);
        next!(pc + 1)
    }
}

handler! {
    /// `get.prop` of an object's property that is not its own where the cache says: an
    /// inherited one, or one of another structure than last time.
    #[inline(never)]
    fn op_get_prop_other(code, pc, cx) {
        decode_get!(dst, site);
        check!(dst);
        let Some(&s) = cx.vm.sites.get(site as usize) else { slow!(op_get_prop_slow) };
        let target = r!(s.obj);
        // Another structure than last time.
        let Some((value, ic)) = cx.vm.heap.get_shared(target, s.atom) else { slow!(op_get_getter) };
        cx.vm.cache(site as usize, ic);
        w!(dst, value);
        next!(pc + 1)
    }
}

handler! {
    /// `get.prop` whose cache finds a getter: enters it. No calls, as the fast handlers.
    #[inline(never)]
    fn op_get_getter(code, pc, cx) {
        decode_get!(dst, site);
        let Some(&s) = cx.vm.sites.get(site as usize) else { slow!(op_get_prop_slow) };
        let target = r!(s.obj);
        let Some(getter) = cx.vm.heap.getter_cached(target, s.ic) else { slow!(op_get_prop_slow) };
        enter_known!(getter, target, &[], dst.into(), op_get_prop_slow);
        let (func, captures) = match getter.unpack() {
            V::Fn(func) => (func, None),
            V::Closure(index) => match cx.vm.heap.closure(index) {
                // Only a getter with properties of its own can carry a Rust function.
                Some(rec) if rec.props != crate::heap::NO_OBJECT => slow!(op_get_hosted),
                Some(rec) => (rec.func, Some(rec)),
                None => slow!(op_get_prop_slow),
            },
            _ => slow!(op_get_prop_slow),
        };
        if cx.vm.heap.direct(func).is_some() {
            slow!(op_get_direct)
        }
        let Some(entry) = enter_with(cx, getter, func, captures, &[], pc + 1, dst.into()) else { slow!(op_get_prop_slow) };
        cx.vm.this_arg = target;
        refresh!();
        next_with_this!(entry, target)
    }
}

handler! {
    /// `get.prop` whose cache finds a direct built-in getter (`Map.prototype.size`,
    /// `TypedArray.prototype.length`, `byteLength`, ...): runs its leaf directly.
    #[inline(never)]
    fn op_get_direct(code, pc, cx) {
        decode_get!(dst, site);
        check!(dst);
        let Some(&s) = cx.vm.sites.get(site as usize) else { slow!(op_get_prop_slow) };
        let target = r!(s.obj);
        let Some(getter) = cx.vm.heap.getter_cached(target, s.ic) else { slow!(op_get_prop_slow) };
        let func = match getter.unpack() {
            V::Fn(func) => func,
            V::Closure(index) => match cx.vm.heap.closure(index) {
                Some(rec) => rec.func,
                None => slow!(op_get_prop_slow),
            },
            _ => slow!(op_get_prop_slow),
        };
        let Some(Entry { leaf: Some(leaf), .. }) = cx.vm.heap.direct(func) else { slow!(op_get_prop_slow) };
        let got = leaf(&mut cx.vm.heap, cx.program.pool(), target, &[]);
        if got != Val::UNINIT {
            w!(dst, got);
            safepoint!();
            next!(pc + 1)
        }
        if let Some(error) = cx.vm.heap.failed.take() {
            fail!(error)
        }
        slow!(op_get_prop_slow)
    }
}

handler! {
    /// `get.prop` whose cache finds a getter with properties of its own: its Rust function
    /// reads the value, if it has one, else it is entered. Its own handler, as the call of
    /// that function would make every getter save registers.
    #[inline(never)]
    fn op_get_hosted(code, pc, cx) {
        decode_get!(dst, site);
        check!(dst);
        let Some(&s) = cx.vm.sites.get(site as usize) else { slow!(op_get_prop_slow) };
        let target = r!(s.obj);
        let Some(getter) = cx.vm.heap.getter_cached(target, s.ic) else { slow!(op_get_prop_slow) };
        match cx.vm.heap.fast_getter(getter, target) {
            Ok(Some(value)) => {
                w!(dst, value);
                safepoint!();
                next!(pc + 1)
            }
            Ok(None) => {}
            Err(error) => fail!(error),
        }
        let V::Closure(index) = getter.unpack() else { slow!(op_get_prop_slow) };
        let Some(rec) = cx.vm.heap.closure(index) else { slow!(op_get_prop_slow) };
        let func = rec.func;
        if cx.vm.heap.direct(func).is_some() {
            slow!(op_get_prop_slow)
        }
        let Some(entry) = enter_with(cx, getter, func, Some(rec), &[], pc + 1, dst.into()) else { slow!(op_get_prop_slow) };
        cx.vm.this_arg = target;
        refresh!();
        next_with_this!(entry, target)
    }
}

handler! {
    /// `get.prop` on an inline cache miss: looks the name up, and caches where an own
    /// property was found.
    #[inline(never)]
    fn op_get_prop_slow(code, pc, cx) {
        decode_get!(dst, site);
        check!(dst);
        let Some(&s) = cx.vm.sites.get(site as usize) else {
            fail!(RunError::Fault(Fault::SiteRange))
        };
        let target = r!(s.obj);
        let pool = cx.program.pool();
        if !s.new_prototype && cx.vm.heap.proxy_id(target).is_some() {
            proxy_step!(
                cx.vm.step_proxy(cx.program, target, s.atom, crate::ProxyOp::Get, pc, cx.base, cx.top, &cx.limits),
                got => w!(dst, got)
            )
        }
        // A function's property, or a string's, an array's or a number's inherited one; or a
        // getter that is a built-in.
        let mut value = cx.vm.heap.value_cached(target, s.ic);
        if value.is_none() {
            match cx.vm.heap.getter_cached(target, s.ic).map(Val::unpack) {
                Some(V::Undefined) => value = Some(Val::UNDEFINED),
                Some(getter) => {
                    let func = match getter {
                        V::Fn(func) => Some(func),
                        V::Closure(index) => cx.vm.heap.closure(index).map(|rec| rec.func),
                        _ => None,
                    };
                    if let Some(Entry { leaf: Some(leaf), .. }) = func.and_then(|func| cx.vm.heap.direct(func)) {
                        let got = leaf(&mut cx.vm.heap, pool, target, &[]);
                        if got != Val::UNINIT {
                            value = Some(got);
                        } else if let Some(error) = cx.vm.heap.failed.take() {
                            fail!(error)
                        }
                    }
                }
                None => {
                    if cx.vm.heap.proxy_id(target).is_none()
                        && let Some(ic) = cx.vm.heap.site_ic(pool, target, s.atom)
                    {
                        cx.vm.cache(site as usize, ic);
                    }
                }
            }
        }
        let value = match value {
            Some(value) => value,
            None => {
                match cx.vm.heap.get_site(pool, target, s) {
                    Ok(value) => value,
                    Err(error) => accessor_or_fail!(error, u32::from(dst)),
                }
            }
        };
        w!(dst, value);
        next!(pc + 1)
    }
}

handler! {
    /// `get.free` on a cache miss: looks the name up, enters its getter, or calls what the
    /// instruction names for it.
    #[inline(never)]
    fn op_get_free_slow(code, pc, cx) {
        decode!(Insn::GetFree { dst, args });
        check!(dst);
        let Some(&site) = cx.program.operands.get(args as usize) else {
            fail!(RunError::Fault(Fault::SiteRange))
        };
        let Some(&s) = cx.vm.sites.get(site as usize) else {
            fail!(RunError::Fault(Fault::SiteRange))
        };
        let realm = cx.vm.current_realm;
        if let Some((global, ic)) = cx.vm.heap.free_ic(cx.program.pool(), realm, s.atom) {
            if let Some(value) = cx.vm.heap.free_cached(realm, ic) {
                cx.vm.cache(site as usize, ic);
                w!(dst, value);
                next!(pc + 1)
            }
            let getter = cx.vm.heap.getter_cached(global, ic).and_then(|getter| match getter.unpack() {
                V::Fn(func) => Some((getter, func, None)),
                V::Closure(index) => cx.vm.heap.closure(index).map(|rec| (getter, rec.func, Some(rec))),
                _ => None,
            });
            if let Some((getter, func, captures)) = getter
                && cx.vm.heap.direct(func).is_none()
                && let Some(entry) = enter_with(cx, getter, func, captures, &[], pc + 1, dst.into())
            {
                cx.vm.this_arg = global;
                refresh!();
                next!(entry)
            }
        }
        slow!(op_call_free)
    }
}

handler! {
    /// `set.free` on a cache miss, likewise.
    #[inline(never)]
    fn op_set_free_slow(code, pc, cx) {
        decode!(Insn::SetFree { args, .. });
        let Some(&[site, _, 2, _, src]) = cx.program.operands.get(args as usize..args as usize + 5) else {
            fail!(RunError::Fault(Fault::SiteRange))
        };
        let Some(&s) = cx.vm.sites.get(site as usize) else {
            fail!(RunError::Fault(Fault::SiteRange))
        };
        let value = r!(src);
        let realm = cx.vm.current_realm;
        if let Some(ic) = cx.vm.heap.set_free(cx.program.pool(), realm, s.atom, value) {
            cx.vm.cache(site as usize, ic);
            next!(pc + 1)
        }
        slow!(op_call_free)
    }
}

handler! {
    /// Calls the function a `get.free` or `set.free` names.
    #[inline(never)]
    fn op_call_free(code, pc, cx) {
        // SAFETY: as in `decode!`: `pc` was checked before the fast handler ran.
        let (Insn::GetFree { dst, args } | Insn::SetFree { dst, args }) = unsafe { code.get_unchecked(pc) }.get() else {
            unreachable!("op_call_free reached from another instruction")
        };
        let Some(&callee) = cx.program.operands.get(args as usize + 1) else {
            fail!(RunError::Fault(Fault::SiteRange))
        };
        spend!();
        cx.call = Call { callee: r!(callee), this: Val::UNDEFINED, args: args + 2, dst, left: false };
        slow!(op_make_call)
    }
}

handler! {
    /// `set.prop` of another structure than last time, or of an object without room for more.
    #[inline(never)]
    fn op_set_prop_other(code, pc, cx) {
        decode!(Insn::SetProp { src, site });
        let Some(&s) = cx.vm.sites.get(site as usize) else { slow!(op_set_prop_slow) };
        let Some(ic) = cx.vm.heap.set_shared(r!(s.obj), s.atom, r!(src)) else { slow!(op_set_setter) };
        cx.vm.cache(site as usize, ic);
        // Growing the object's storage allocated.
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    /// `set.prop` whose cache finds a setter: enters it, as `op_get_getter` does a getter.
    #[inline(never)]
    fn op_set_setter(code, pc, cx) {
        decode!(Insn::SetProp { src, site });
        let Some(&s) = cx.vm.sites.get(site as usize) else { slow!(op_set_prop_slow) };
        let target = r!(s.obj);
        let Some(setter) = cx.vm.heap.setter_cached(target, s.ic) else { slow!(op_set_prop_slow) };
        // What it returns goes to the frame's last register, which nothing reads.
        let unread = (cx.top - cx.base) as u32 - 1;
        enter_known!(setter, target, &[src.into()], unread, op_set_prop_slow);
        let (func, captures) = match setter.unpack() {
            V::Fn(func) => (func, None),
            V::Closure(index) => match cx.vm.heap.closure(index) {
                Some(rec) => (rec.func, Some(rec)),
                None => slow!(op_set_prop_slow),
            },
            _ => slow!(op_set_prop_slow),
        };
        if cx.vm.heap.direct(func).is_some() {
            slow!(op_set_prop_slow)
        }
        let Some(entry) = enter_with(cx, setter, func, captures, &[src.into()], pc + 1, unread) else {
            slow!(op_set_prop_slow)
        };
        cx.vm.this_arg = target;
        refresh!();
        next_with_this!(entry, target)
    }
}

handler! {
    #[inline(never)]
    fn op_private_get_slow(code, pc, cx) {
        decode!(Insn::PrivateGet { dst, obj, key });
        match cx.vm.heap.private_get(cx.program.pool(), r!(obj), r!(key)) {
            Ok(value) => w!(dst, value),
            Err(error) => accessor_or_fail!(error, u32::from(dst)),
        }
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    #[inline(never)]
    fn op_private_set_slow(code, pc, cx) {
        decode!(Insn::PrivateSet { obj, key, src });
        if let Err(error) = cx.vm.heap.private_set(cx.program.pool(), r!(obj), r!(key), r!(src)) {
            accessor_or_fail!(error, (cx.top - cx.base) as u32 - 1)
        }
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    #[inline(never)]
    fn op_private_add_slow(code, pc, cx) {
        decode!(Insn::PrivateAdd { obj, key, src });
        if let Err(error) = cx.vm.heap.private_add(cx.program.pool(), r!(obj), r!(key), r!(src), false) {
            fail!(error)
        }
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    #[inline(never)]
    fn op_array_is_slow(code, pc, cx) {
        decode!(Insn::ArrayIs { dst, args });
        check!(dst);
        let ops = &cx.program.operands[args as usize..];
        let (native, target) = (ops[0], r!(ops[2]));
        match crate::native::call(cx.vm, cx.program, native, &[target]) {
            Ok(value) => w!(dst, value),
            Err(error) => accessor_or_fail!(error, u32::from(dst)),
        }
        next!(pc + 1)
    }
}

handler! {
    /// A `Map`'s entry in an array of its own.
    #[inline(never)]
    fn op_walk_item_slow(code, pc, cx) {
        decode!(Insn::WalkItem { dst, args });
        check!(dst);
        let ops = &cx.program.operands[args as usize..];
        match cx.vm.heap.walked_entry(r!(ops[0]), r!(ops[1])) {
            Ok(entry) => w!(dst, entry),
            Err(error) => fail!(error),
        }
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    #[inline(never)]
    fn op_for_in_still_slow(code, pc, cx) {
        decode!(Insn::ForInStill { dst, args });
        check!(dst);
        let ops = &cx.program.operands[..];
        let at = args as usize;
        let (target, name, deletions) = (r!(ops[at]), r!(ops[at + 1]), r!(ops[at + 2]));
        let Some(deletions) = deletions.as_num() else {
            fail!(RunError::Fault(Fault::NumberRange))
        };
        match cx.vm.heap.for_in_still(cx.program.pool(), target, name, deletions) {
            Ok(still) => w!(dst, Val::bool(still)),
            Err(error) => accessor_or_fail!(error, u32::from(dst)),
        }
        next!(pc + 1)
    }
}

handler! {
    /// `set.prop` on an inline cache miss, or when adding the property needs more room.
    #[inline(never)]
    fn op_set_prop_slow(code, pc, cx) {
        decode!(Insn::SetProp { src, site });
        let Some(&s) = cx.vm.sites.get(site as usize) else {
            fail!(RunError::Fault(Fault::SiteRange))
        };
        let (target, value) = (r!(s.obj), r!(src));
        if cx.vm.heap.proxy_id(target).is_some() {
            proxy_step!(
                cx.vm.step_proxy(cx.program, target, s.atom, crate::ProxyOp::Set(value), pc, cx.base, cx.top, &cx.limits),
                _done => {}
            )
        }
        let ic = match cx.vm.heap.set(cx.program.pool(), target, s.atom, value) {
            Ok(ic) => ic,
            Err(error) => {
                if matches!(error, RunError::Fault(Fault::AccessorCall))
                    && let Some(ic) = cx.vm.heap.site_ic(cx.program.pool(), target, s.atom)
                    // Not a proxy's trap, which is called the same way.
                    && cx.vm.heap.setter_cached(target, ic).is_some()
                {
                    cx.vm.cache(site as usize, ic);
                }
                accessor_or_fail!(error, (cx.top - cx.base) as u32 - 1)
            }
        };
        cx.vm.cache(site as usize, ic);
        cx.vm.heap.note_written(s.atom, ic);
        // Growing the object's storage allocated.
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    /// `define.prop` on an inline cache miss: defines it, and caches an add.
    #[inline(never)]
    fn op_define_prop_slow(code, pc, cx) {
        decode!(Insn::DefineProp { src, site });
        let Some(&s) = cx.vm.sites.get(site as usize) else {
            fail!(RunError::Fault(Fault::SiteRange))
        };
        let (target, value) = (r!(s.obj), r!(src));
        if cx.vm.heap.set_growing(target, s.ic, value).is_some() {
            safepoint!();
            next!(pc + 1)
        }
        match cx.vm.heap.define_data(cx.program.pool(), target, s.atom, value) {
            Ok(Some(ic)) => cx.vm.cache(site as usize, ic),
            Ok(None) => {}
            Err(error) => accessor_or_fail!(error, (cx.top - cx.base) as u32 - 1),
        }
        // Growing the object's storage allocated.
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    /// `get.index`: the key is converted and interned, a hash lookup, so always here.
    #[inline(never)]
    fn op_get_index_slow(code, pc, cx) {
        decode!(Insn::GetIndex { dst, obj, key });
        check!(dst, obj, key);
        let pool = cx.program.pool();
        let (target, mut key) = (r!(obj), r!(key));
        if key.converts() && !target.is_nullish() {
            key = match cx.vm.index_key(cx.program.pool(), pc, cx.base, cx.top, key) {
                Ok(key) => key,
                Err(error) => fail!(error),
            };
        } else if cx.vm.heap.proxy_id(target).is_some() {
            proxy_step!(
                cx.vm.step_proxy_index(cx.program, target, key, crate::ProxyOp::Get, pc, cx.base, cx.top, &cx.limits),
                got => w!(dst, got)
            )
        }
        let found = cx.vm.heap.get_index(pool, target, key);
        match found {
            Ok(value) => w!(dst, value),
            Err(error) => accessor_or_fail!(error, u32::from(dst)),
        }
        // A string's character is a new string.
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    #[inline(never)]
    fn op_set_index_slow(code, pc, cx) {
        decode!(Insn::SetIndex { obj, key, src });
        check!(obj, key, src);
        let pool = cx.program.pool();
        let (target, value, mut key) = (r!(obj), r!(src), r!(key));
        if key.converts() && !target.is_nullish() {
            key = match cx.vm.index_key(cx.program.pool(), pc, cx.base, cx.top, key) {
                Ok(key) => key,
                Err(error) => fail!(error),
            };
        } else if cx.vm.heap.proxy_id(target).is_some() {
            proxy_step!(
                cx.vm.step_proxy_index(cx.program, target, key, crate::ProxyOp::Set(value), pc, cx.base, cx.top, &cx.limits),
                _done => {}
            )
        }
        let set = cx.vm.heap.set_index(pool, target, key, value);
        if let Err(error) = set {
            accessor_or_fail!(error, (cx.top - cx.base) as u32 - 1)
        }
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    #[inline(never)]
    fn op_with_has_slow(code, pc, cx) {
        decode!(Insn::WithHas { dst, site });
        check!(dst);
        let pool = cx.program.pool();
        let s = cx.vm.sites[site as usize];
        match cx.vm.heap.with_has(pool, r!(s.obj), s.atom) {
            Ok(found) => w!(dst, Val::bool(found)),
            Err(error) => fail!(error),
        }
        next!(pc + 1)
    }
}

handler! {
    #[inline(never)]
    fn op_has_prop_slow(code, pc, cx) {
        decode!(Insn::HasProp { dst, key, obj });
        check!(dst, key, obj);
        let pool = cx.program.pool();
        let (target, mut key) = (r!(obj), r!(key));
        if let Some(found) = cx.vm.heap.has_index(target, key).or_else(|| cx.vm.heap.quick_has(target, key)) {
            w!(dst, Val::bool(found));
            next!(pc + 1)
        }
        if key.converts() && target.converts() {
            key = match cx.vm.index_key(cx.program.pool(), pc, cx.base, cx.top, key) {
                Ok(key) => key,
                Err(error) => fail!(error),
            };
        } else if cx.vm.heap.proxy_id(target).is_some() {
            proxy_step!(
                cx.vm.step_proxy_index(cx.program, target, key, crate::ProxyOp::Has, pc, cx.base, cx.top, &cx.limits),
                got => w!(dst, got)
            )
        }
        let found = cx
            .vm
            .heap
            .key(pool, key)
            .and_then(|atom| cx.vm.heap.has(pool, target, atom));
        match found {
            Ok(found) => w!(dst, Val::bool(found)),
            Err(error) => fail!(error),
        }
        next!(pc + 1)
    }
}

handler! {
    #[inline(never)]
    fn op_instance_of_slow(code, pc, cx) {
        decode!(Insn::InstanceOf { dst, value, class });
        check!(dst, value, class);
        match cx.vm.heap.instance_of(cx.program.pool(), r!(value), r!(class)) {
            Ok(found) => w!(dst, Val::bool(found)),
            Err(error) => accessor_or_fail!(error, u32::from(dst)),
        }
        next!(pc + 1)
    }
}

handler! {
    /// `iter.len` on anything but an array: a string's length, or the error.
    #[inline(never)]
    fn op_iter_len_slow(code, pc, cx) {
        decode!(Insn::IterLen { dst, src });
        check!(dst, src);
        match cx.vm.heap.iter_len(cx.program.pool(), r!(src)) {
            Ok(len) => w!(dst, Val::num(len)),
            Err(error) => fail!(error),
        }
        next!(pc + 1)
    }
}

handler! {
    /// `array.next` of a string that is read by index.
    #[inline(never)]
    fn op_string_pass(code, pc, cx) {
        decode!(Insn::ArrayNext { dst, obj, key });
        check!(dst, obj, key);
        match cx.vm.heap.string_pass(cx.program.pool(), r!(obj), r!(key)) {
            Ok(Some((value, next))) => {
                w!(key, next);
                w!(dst, value);
                next!(pc + 3)
            }
            Ok(None) => next!(pc + 1),
            Err(()) => next!(pc + 2),
        }
    }
}

handler! {
    #[inline(never)]
    fn op_new_array_slow(code, pc, cx) {
        decode!(Insn::NewArray { dst, items });
        check!(dst);
        let ops = &cx.program.operands[..];
        // `[len, slots...]`
        let len = ops[items as usize] as usize;
        let mut values = std::mem::take(&mut cx.vm.native_args);
        values.clear();
        for &slot in &ops[items as usize + 1..][..len] {
            values.push(r!(slot));
        }
        let array = cx.vm.heap.new_array(values.iter().copied());
        cx.vm.native_args = values;
        match array {
            Ok(array) => w!(dst, array),
            Err(error) => fail!(error),
        }
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    /// `call.method`: a built-in method of an array or a string, or else the property
    /// called like `call.value`.
    #[inline(never)]
    fn op_call_method_slow(code, pc, cx) {
        decode!(Insn::CallMethod { dst, args });
        check!(dst);
        let program = cx.program;
        let pool = program.pool();
        let ops = &program.operands[..];
        // `[site, len, slots...]`
        let site = ops[args as usize] as usize;
        let args = args + 1;
        let Some(&s) = cx.vm.sites.get(site) else {
            fail!(RunError::Fault(Fault::SiteRange))
        };
        let target = r!(s.obj);
        if cx.vm.calls_by_name(site, target) {
            let (base, top) = (cx.base, cx.top);
            let argc = cx.vm.pass_args(program, args, base, top);
            refresh!();
            let vm = &mut *cx.vm;
            match vm.heap.call_builtin(pool, target, s.atom, &vm.regs[top..top + argc]) {
                Err(error) => fail!(error),
                Ok(Some(value)) => {
                    w!(dst, value);
                    safepoint!();
                    next!(pc + 1)
                }
                Ok(None) => {}
            }
        }
        // Back after a getter gave the method (see `Vm::catch`), or looked up.
        let callee = match cx.vm.awaited(pc, cx.base, cx.top) {
            Some(callee) => callee,
            None => {
                if let Some(ic) = cx.vm.heap.site_ic(pool, target, s.atom) {
                    cx.vm.cache(site, ic);
                }
                match cx.vm.heap.get(pool, target, s.atom) {
                    Ok(callee) => callee,
                    Err(error) => accessor_or_fail!(error, (cx.top - cx.base) as u32 - 1, pc),
                }
            }
        };
        if cx.vm.heap.needs_new(callee) {
            fail!(RunError::Fault(Fault::NeedsNew))
        }
        if cx.vm.heap.class_call(callee) == Some(crate::heap::ClassCall::Construct) {
            spend_here!();
            cx.vm.fault_pc = pc;
            let entered = cx.vm.enter_new(cx.program, callee, args, cx.base, cx.top, pc + 1, dst.into(), &cx.limits);
            let (base, top, entry) = match entered {
                Ok(callee) => callee,
                Err(error) => fail!(error),
            };
            cx.base = base;
            cx.top = top;
            refresh!();
            next!(entry)
        }
        let is_class_call = matches!(cx.vm.heap.class_call(callee), Some(crate::heap::ClassCall::Constructor));
        let callee = if is_class_call {
            cx.vm.heap.constructor(callee).unwrap_or(callee)
        } else {
            callee
        };
        // Where the receivers differ the site's cache misses, but the method it finds is
        // often one called lately: entered without the long way.
        // `target_of` remembers one not yet called, which a site like this may never
        // reach otherwise.
        if !is_class_call && cx.vm.current_realm == Val::UNDEFINED && target_of(cx.vm, cx.program, callee).is_some() {
            // A getter that gave the method has run: starting over would run it again.
            call_known!(callee, target, args, dst, spend_here);
        }
        spend_here!();
        let this = if is_class_call { Val::UNDEFINED } else { target };
        cx.call = Call { callee, this, args, dst, left: false };
        slow!(op_make_call)
    }
}

handler! {
    /// `call.this`: a call with a receiver, to a function or a class's constructor.
    #[inline(never)]
    fn op_call_this_slow(code, pc, cx) {
        decode!(Insn::CallThis { dst, args });
        check!(dst);
        let ops = &cx.program.operands[..];
        // `[callee, this, len, slots...]`
        let callee = r!(ops[args as usize]);
        let this = r!(ops[args as usize + 1]);
        if cx.vm.heap.needs_new(callee) {
            fail!(RunError::Fault(Fault::NeedsNew))
        }
        let armed = cx.vm.heap.take_construct_receiver(this);
        // `super()`, not the `new` itself: that one's frame shows in traces.
        let inner = armed && cx.vm.heap.constructing.is_some_and(|(_, class)| class != callee);
        let callee = if inner { cx.vm.runs_for(cx.program, callee) } else { callee };
        if inner && !cx.vm.heap.constructible(cx.program.pool(), callee) {
            fail!(RunError::Fault(Fault::NotConstructor))
        }
        if !armed && cx.vm.heap.class_call(callee) == Some(crate::heap::ClassCall::Construct) {
            cx.vm.fault_pc = pc;
            let entered = cx.vm.enter_new(cx.program, callee, args + 2, cx.base, cx.top, pc + 1, dst.into(), &cx.limits);
            let (base, top, entry) = match entered {
                Ok(callee) => callee,
                Err(error) => fail!(error),
            };
            cx.base = base;
            cx.top = top;
            refresh!();
            next!(entry)
        }
        let callee = cx.vm.heap.constructor(callee).unwrap_or(callee);
        let (func, captures) = match callee.unpack() {
            V::Fn(func) => (func, None),
            V::Closure(index) => match cx.vm.heap.closure(index) {
                Some(rec) => (rec.func, Some(rec)),
                None => fail!(RunError::Fault(Fault::ClosureRange)),
            },
            _ => fail!(RunError::Fault(Fault::NotFunction)),
        };
        spend_here!();
        cx.vm.fault_pc = pc;
        let (base, top) = (cx.base, cx.top);
        let argc = cx.vm.pass_args(cx.program, args + 2, base, top);
        refresh!();
        if let Some(entry) = cx.vm.heap.direct(func) {
            if armed && entry.direct == crate::heap::direct::Direct::NewPromise {
                match cx.vm.promise_construct(cx.program, this, argc, base, top, pc + 1, dst, &cx.limits) {
                    Ok(Some((pc, base, top))) => {
                        cx.base = base;
                        cx.top = top;
                        refresh!();
                        next!(pc)
                    }
                    Ok(None) => {}
                    Err(error) => fail!(error),
                }
            }
            let vm = &mut *cx.vm;
            match vm.heap.direct_construct(cx.program.pool(), entry.direct, this, &vm.regs[top..top + argc]) {
                Err(error) => fail!(error),
                Ok(true) => {
                    w!(dst, Val::UNDEFINED);
                    safepoint!();
                    next!(pc + 1)
                }
                Ok(false) => {}
            }
            if !armed && let Some(leaf) = entry.leaf {
                let value = leaf(&mut vm.heap, cx.program.pool(), this, &vm.regs[top..top + argc]);
                if value != Val::UNINIT {
                    w!(dst, value);
                    safepoint!();
                    next!(pc + 1)
                }
                if let Some(error) = vm.heap.failed.take() {
                    fail!(error)
                }
            }
        }
        let entered = cx.vm.enter_passed(
            cx.program, func, callee, captures, this, argc, base, top, pc + 1, dst.into(), &cx.limits, false,
        );
        let (base, top, entry) = match entered {
            Ok(callee) => callee,
            Err(error) => fail!(error),
        };
        cx.base = base;
        cx.top = top;
        refresh!();
        next!(entry)
    }
}

handler! {
    #[inline(never)]
    fn op_new_object_proto_slow(code, pc, cx) {
        decode!(Insn::NewObjectProto { dst, proto, callee, .. });
        check!(dst, proto);
        if callee != crate::load::NO_CALLEE {
            check!(callee);
            if !cx.vm.heap.constructible(cx.program.pool(), r!(callee)) {
                fail!(RunError::Fault(Fault::NotConstructor))
            }
        }
        let proto = if callee != crate::load::NO_CALLEE { cx.vm.heap.instance_proto(r!(proto)) } else { cx.vm.heap.literal_proto(r!(proto)) };
        let proto = match cx.vm.heap.prototype_object(cx.program.pool(), proto) {
            Ok(proto) => proto,
            Err(error) => fail!(error),
        };
        match cx.vm.heap.new_object_proto(proto) {
            Ok(object) => {
                w!(dst, object);
                if callee != crate::load::NO_CALLEE {
                    cx.vm.heap.constructing = Some((object, r!(callee)));
                    cx.vm.heap.construct_call = true;
                    cx.vm.heap.note_ctor(object, r!(callee));
                }
            }
            Err(error) => fail!(error),
        }
        safepoint!();
        next!(pc + 1)
    }
}

/// What Rust did of a `new` whose object is made.
enum Native {
    /// Its constructor is no built-in one, or what follows is not its call.
    Not,
    /// Only the prelude's constructor can tell: the call is to run.
    Declined,
    /// The object is made: `value` goes to `made`, `undefined` to the call's `result`.
    Built { result: u16, made: u16, value: Val },
}

/// Fills `object`, made for `new class`, from Rust when `func`, the function that
/// constructs it, is a built-in one's and the call and its result follow at `pc`.
#[inline(always)]
fn construct_natively(cx: &mut Cx<'_>, pc: usize, object: Val, class: Val, func: u32) -> Result<Native, RunError> {
    let program = cx.program;
    let Some(entry) = cx.vm.heap.direct(func) else {
        return Ok(Native::Not);
    };
    let Some(Insn::CallThis { dst: result, args }) = program.code.get(pc + 1).map(|insn| insn.get()) else {
        return Ok(Native::Not);
    };
    let Some(Insn::ConstructResult { dst: made, .. }) = program.code.get(pc + 2).map(|insn| insn.get()) else {
        return Ok(Native::Not);
    };
    cx.vm.heap.constructing = Some((object, class));
    cx.vm.heap.construct_call = false;
    cx.vm.fault_pc = pc + 1;
    let top = cx.top;
    let argc = cx.vm.pass_args(program, args + 2, cx.base, top);
    let vm = &mut *cx.vm;
    let built = if entry.direct == crate::heap::direct::Direct::NewArray {
        // Another realm's `Array` makes arrays of its own prototype.
        if vm.current_realm == Val::UNDEFINED {
            vm.heap.plain_new_array(program.pool(), object, &vm.regs[top..top + argc])?
        } else {
            None
        }
    } else {
        vm.heap.direct_construct(program.pool(), entry.direct, object, &vm.regs[top..top + argc])?.then_some(object)
    };
    Ok(match built {
        Some(value) => {
            vm.heap.constructing = None;
            Native::Built { result, made, value }
        }
        None => Native::Declined,
    })
}

/// Whether function `func` only passes its arguments on to its parent class.
#[inline(always)]
fn forwards(program: &Program, func: u32) -> bool {
    let info = program.is_local_func(func).and_then(|local| program.funcs.get(local as usize));
    info.is_some_and(|info| info.get().forwarding)
}

handler! {
    /// The rest of a fused `new`, its object made and no collection due: enters a constructor
    /// called lately, past the `CallThis`.
    #[inline(never)]
    fn op_new_enter(code, pc, cx) {
        decode!(Insn::NewObjectProto { dst, callee, .. });
        check!(dst, callee);
        let (object, class) = (r!(dst), r!(callee));
        if let Some(ctor) = cx.vm.heap.ctor(cx.program.pool(), class) {
            if forwards(cx.program, ctor.func) {
                slow!(op_new_forwarded)
            }
            // A built-in one that Rust fills in at once.
            match construct_natively(cx, pc, object, class, ctor.func) {
                Err(error) => fail!(error),
                Ok(Native::Built { result, made, value }) => {
                    refresh!();
                    spend_here!();
                    w!(result, Val::UNDEFINED);
                    w!(made, value);
                    safepoint!();
                    next!(pc + 3)
                }
                Ok(Native::Declined) => {
                    refresh!();
                    cx.vm.heap.construct_call = true;
                    next!(pc + 1)
                }
                Ok(Native::Not) => {}
            }
            if ctor.plain
                && cx.vm.current_realm == Val::UNDEFINED
                && let Some(known) = cx.vm.heap.targets.find(ctor.function)
                && let Some(Insn::CallThis { dst: result, args }) = cx.program.code.get(pc + 1).map(|insn| insn.get())
                && let Some(argv) = arguments(cx.program, args + 2)
            {
                spend!();
                if let Some(entry) = enter_target(cx, known, argv, pc + 2, result.into()) {
                    cx.vm.heap.constructing = Some((object, class));
                    cx.vm.heap.construct_call = false;
                    cx.vm.this_arg = object;
                    refresh!();
                    next_with_this!(entry, object)
                }
            }
        }
        cx.vm.heap.constructing = Some((object, class));
        cx.vm.heap.construct_call = true;
        next!(pc + 1)
    }
}

handler! {
    /// The rest of a fused `new` of a class that only passes its arguments on, its object
    /// made: no frame when the constructor they reach only stores its parameters, or is a
    /// built-in one that Rust fills in at once.
    #[inline(never)]
    fn op_new_forwarded(code, pc, cx) {
        decode!(Insn::NewObjectProto { dst, callee, .. });
        check!(dst, callee);
        let (object, class) = (r!(dst), r!(callee));
        let runs = cx.vm.runs_for(cx.program, class);
        if let Some(ctor) = cx.vm.heap.ctor(cx.program.pool(), runs) {
            // Most built-ins fill only an object of their own prototype, which a subclass's
            // is not: asking them here would only be asking twice.
            let native = match cx.vm.heap.direct(ctor.func) {
                Some(entry) if matches!(entry.direct, crate::heap::direct::Direct::NewTyped(_)) => {
                    construct_natively(cx, pc, object, class, ctor.func)
                }
                _ => Ok(Native::Not),
            };
            match native {
                Err(error) => fail!(error),
                Ok(Native::Built { result, made, value }) => {
                    refresh!();
                    spend_here!();
                    w!(result, Val::UNDEFINED);
                    w!(made, value);
                    safepoint!();
                    next!(pc + 3)
                }
                // The call that follows makes it, through the constructors between.
                Ok(Native::Declined) => refresh!(),
                Ok(Native::Not) => {
                    if !cx.vm.heap.due()
                        && let Some(result) = frameless_init(cx, pc, object, ctor)
                        && let Some(Insn::ConstructResult { dst: made, .. }) = cx.program.code.get(pc + 2).map(|insn| insn.get())
                    {
                        w!(result, Val::UNDEFINED);
                        w!(made, object);
                        next!(pc + 3)
                    }
                }
            }
        }
        cx.vm.heap.constructing = Some((object, class));
        cx.vm.heap.construct_call = true;
        safepoint!();
        next!(pc + 1)
    }
}

handler! {
    /// `gen.next(v)`: swaps straight into a resumable sync generator without `pass_args`
    /// or `Vm::make_call`.
    #[inline(never)]
    fn op_call_gen_next(code, pc, cx) {
        let Call { this, args, dst, .. } = cx.call;
        let ops = &cx.program.operands;
        let at = args as usize;
        let value = match ops.get(at) {
            Some(&argc) if argc > 0 => match ops.get(at + 1) {
                Some(&slot) => r!(slot),
                None => slow!(op_make_call),
            },
            Some(_) => Val::UNDEFINED,
            None => slow!(op_make_call),
        };
        cx.vm.fault_pc = pc;
        match cx.vm.resume_generator_next_direct(cx.program, this, value, dst, pc + 1, cx.base, cx.top, &cx.limits) {
            Ok(Some((next_pc, next_base, next_top))) => {
                cx.base = next_base;
                cx.top = next_top;
                refresh!();
                next!(next_pc)
            }
            Ok(None) => slow!(op_make_call),
            Err(error) => fail!(error),
        }
    }
}

handler! {
    /// Where a frameless handler goes once it has finished its instruction and a
    /// collection is due: collects, then carries on with the next instruction.
    #[inline(never)]
    fn op_collect_slow(code, pc, cx) {
        safepoint!();
        next!(pc + 1)
    }
}

handlers! {
    NewObject { dst } => fn op_new_object(code, pc, cx) {
        check!(dst);
        let Some(object) = cx.vm.heap.try_new_object() else { slow!(op_new_object_slow) };
        w!(dst, object);
        if cx.vm.heap.due() {
            slow!(op_collect_slow)
        }
        next!(pc + 1)
    }

    /// Through the site's inline cache: on a structure match, one load.
    GetProp { dst, site } => fn op_get_prop(code, pc, cx) {
        check!(dst);
        w!(dst, own_prop!(site));
        next!(pc + 1)
    }

    /// Two in a row. The second runs by itself when its cache does not find it.
    GetPropGet { dst, site } => fn op_get_prop_get(code, pc, cx) {
        check!(dst);
        w!(dst, own_prop!(site));
        if let Some(Insn::GetProp { dst, site } | Insn::GetPropGet { dst, site } | Insn::GetPropBranch { dst, site }) = code.get(pc + 1).map(std::cell::Cell::get)
            && let Some(&s) = cx.vm.sites.get(site as usize)
            && let Some(value) = cx.vm.heap.own_cached(r!(s.obj), s.ic)
        {
            w!(dst, value);
            next!(pc + 2)
        }
        next!(pc + 1)
    }

    /// One and the branch on it. A branch backwards runs by itself: it spends a step.
    GetPropBranch { dst, site } => fn op_get_prop_branch(code, pc, cx) {
        check!(dst);
        let value = own_prop!(site);
        w!(dst, value);
        if let Some(Insn::Branch { on_true, on_false, .. }) = code.get(pc + 1).map(std::cell::Cell::get) {
            let to = crate::load::target(pc + 1, if value.truthy() { on_true } else { on_false }.into());
            if to > pc {
                next!(to)
            }
        }
        next!(pc + 1)
    }

    /// Through the site's inline cache: an existing property is one store; adding one
    /// with room left is a store and a structure update.
    SetProp { src, site } => fn op_set_prop(code, pc, cx) {
        let Some(&s) = cx.vm.sites.get(site as usize) else { slow!(op_set_prop_slow) };
        let (target, value) = (r!(s.obj), r!(src));
        if cx.vm.heap.set_cached(target, s.ic, value).is_none() {
            slow!(op_set_prop_other)
        }
        next!(pc + 1)
    }

    /// Through the site's inline cache: adding the property with room left is a store
    /// and a structure update.
    DefineProp { src, site } => fn op_define_prop(code, pc, cx) {
        let Some(&s) = cx.vm.sites.get(site as usize) else { slow!(op_define_prop_slow) };
        let (target, value) = (r!(s.obj), r!(src));
        if cx.vm.heap.set_cached(target, s.ic, value).is_none() {
            slow!(op_define_prop_slow)
        }
        next!(pc + 1)
    }

    /// An array element in range: one load. Anything else converts the key.
    GetIndex { dst, obj, key } => fn op_get_index(code, pc, cx) {
        check!(dst, obj, key);
        let Some(value) = cx.vm.heap.array_element(r!(obj), r!(key)) else { slow!(op_get_index_other) };
        w!(dst, value);
        next!(pc + 1)
    }

    /// An array element in range, or one past the end with room: one store.
    SetIndex { obj, key, src } => fn op_set_index(code, pc, cx) {
        check!(obj, key, src);
        if cx.vm.heap.set_array_element(r!(obj), r!(key), r!(src)).is_none() {
            slow!(op_set_index_other)
        }
        next!(pc + 1)
    }

    PrivateGet { dst, obj, key } => fn op_private_get(code, pc, cx) {
        let Some(value) = cx.vm.heap.symbol_cached(r!(obj), r!(key)) else { slow!(op_private_get_slow) };
        w!(dst, value);
        next!(pc + 1)
    }

    PrivateSet { obj, key, src } => fn op_private_set(code, pc, cx) {
        if cx.vm.heap.private_put_cached(r!(obj), r!(key), r!(src), false).is_none() {
            slow!(op_private_set_slow)
        }
        next!(pc + 1)
    }

    PrivateAdd { obj, key, src } => fn op_private_add(code, pc, cx) {
        if cx.vm.heap.private_put_cached(r!(obj), r!(key), r!(src), true).is_none() {
            slow!(op_private_add_slow)
        }
        next!(pc + 1)
    }

    NewGenerator { dst, callee } => fn op_new_generator(code, pc, cx) {
        check!(dst);
        let callee = r!(callee);
        let made = match cx.vm.heap.try_new_generator(callee) {
            Some(made) => made,
            None => match cx.vm.heap.new_generator(cx.program.pool(), callee) {
                Ok(made) => made,
                Err(error) => accessor_or_fail!(error, u32::from(dst)),
            },
        };
        w!(dst, made);
        safepoint!();
        next!(pc + 1)
    }

    StepResult { result } => fn op_step_result(code, pc, cx) {
        if !r!(result).converts() {
            fail!(RunError::Fault(Fault::StepNotObject))
        }
        next!(pc + 1)
    }

    StepNext { iterator, next } => fn op_step_next(code, pc, cx) {
        let (iterator, next) = (r!(iterator), r!(next));
        let generator = cx.vm.heap.is_generator_next(next);
        if !generator && !cx.vm.heap.is_builtin_next(next) {
            next!(pc + 1)
        }
        let Some((read, done)) = cx.program.steps_over(pc) else { next!(pc + 1) };
        let at = |pc: usize| code.get(pc).map(std::cell::Cell::get);
        let (Some(Insn::CallThis { dst, .. }), Some(Insn::GetProp { dst: value, .. } | Insn::GetPropGet { dst: value, .. })) = (at(pc + 1), at(read)) else {
            next!(pc + 1)
        };
        if !generator {
            match cx.vm.heap.step_builtin(cx.program.pool(), iterator, next) {
                Ok(Ok(Some(item))) => w!(value, item),
                Ok(Ok(None)) => next!(done),
                Ok(Err(())) => next!(pc + 1),
                Err(error) => fail!(error),
            }
            // A pair is a new array.
            safepoint!();
            next!(read + 1)
        }
        spend!();
        cx.vm.fault_pc = pc + 1;
        // What it resumes would go on after the call, as a stack trace and a `yield*` have it.
        match cx.vm.resume_generator_next_direct(cx.program, iterator, Val::UNDEFINED, dst, pc + 2, cx.base, cx.top, &cx.limits) {
            Ok(Some((next_pc, next_base, next_top))) => {
                let step = crate::task::Step { dst: value, value: (read + 1) as u32, done: done as u32 };
                cx.vm.heap.tasks.set_step(step);
                cx.base = next_base;
                cx.top = next_top;
                refresh!();
                next!(next_pc)
            }
            Ok(None) => next!(pc + 1),
            Err(error) => fail!(error),
        }
    }

    LastResult { dst, src } => fn op_last_result(code, pc, cx) {
        check!(dst);
        if cx.vm.ends_step() {
            w!(dst, Val::UNDEFINED);
            next!(pc + 1)
        }
        let made = match cx.vm.heap.new_iterator_result(cx.program.pool(), r!(src), true) {
            Ok(made) => made,
            Err(error) => fail!(error),
        };
        w!(dst, made);
        safepoint!();
        next!(pc + 1)
    }

    ForInStill { dst, args } => fn op_for_in_still(code, pc, cx) {
        check!(dst);
        let Some(&[obj, _, del]) = cx.program.operands.get(args as usize..args as usize + 3) else {
            slow!(op_for_in_still_slow)
        };
        if !cx.vm.heap.for_in_still_fast(r!(obj), r!(del)) {
            slow!(op_for_in_still_slow)
        }
        w!(dst, Val::TRUE);
        next!(pc + 1)
    }

    IteratorMethod { dst, src } => fn op_iterator_method(code, pc, cx) {
        check!(dst, src);
        w!(dst, cx.vm.heap.iterator_method(r!(src)));
        next!(pc + 1)
    }

    WalkNext { dst, store, at } => fn op_walk_next(code, pc, cx) {
        check!(dst, store, at);
        match cx.vm.heap.walk_next(r!(store), r!(at)) {
            Ok(next) => w!(dst, next),
            Err(error) => fail!(error),
        }
        next!(pc + 1)
    }

    WalkItem { dst, args } => fn op_walk_item(code, pc, cx) {
        check!(dst);
        let Some(&[store, next, pair]) = cx.program.operands.get(args as usize..args as usize + 3) else {
            slow!(op_walk_item_slow)
        };
        let Ok(Some(item)) = cx.vm.heap.walked_item(r!(store), r!(next), r!(pair)) else {
            slow!(op_walk_item_slow)
        };
        w!(dst, item);
        next!(pc + 1)
    }

    HasProp { dst, key, obj } => fn op_has_prop(code, pc, cx) {
        let _ = (dst, key, obj);
        slow!(op_has_prop_slow)
    }

    WithHas { dst, site } => fn op_with_has(code, pc, cx) {
        let _ = (dst, site);
        slow!(op_with_has_slow)
    }

    Undef { dst } => fn op_undef(code, pc, cx) {
        w!(dst, Val::UNDEFINED);
        next!(pc + 1)
    }
    Null { dst } => fn op_null(code, pc, cx) {
        w!(dst, Val::NULL);
        next!(pc + 1)
    }
    Bool { dst, value } => fn op_bool(code, pc, cx) {
        w!(dst, Val::bool(value));
        next!(pc + 1)
    }
    /// `value` indexes `program.nums`.
    Num { dst, value } => fn op_num(code, pc, cx) {
        // `get`, not `[]`: the panic behind `[]` is a call (see `fail!`).
        let Some(&n) = cx.program.nums.get(value as usize) else {
            fail!(RunError::Fault(Fault::NumberRange))
        };
        w!(dst, Val::num(n));
        next!(pc + 1)
    }
    Int { dst, value } => fn op_int(code, pc, cx) {
        check!(dst);
        w!(dst, Val::int(value));
        next!(pc + 1)
    }
    /// With the `GetIndex` after it. What is no array's element is left to that.
    IntIndex { dst, value } => fn op_int_index(code, pc, cx) {
        check!(dst);
        let key = Val::int(value);
        w!(dst, key);
        if let Some(Insn::GetIndex { dst, obj, .. }) = code.get(pc + 1).map(std::cell::Cell::get)
            && let Some(value) = cx.vm.heap.array_element(r!(obj), key)
        {
            check!(dst);
            w!(dst, value);
            next!(pc + 2)
        }
        next!(pc + 1)
    }
    /// With the comparison and the branch after it. A branch backwards runs by itself: it
    /// spends a step.
    IntTest { test, dst, a, imm } => fn op_int_test(code, pc, cx) {
        check!(dst, a);
        w!(dst, Val::int(imm.into()));
        let order = match crate::value::Split::of(rb!(a)) {
            crate::value::Split::Int(i) => crate::load::order::of(i, imm.into()),
            crate::value::Split::Float => crate::load::order::of(rf!(a), imm.into()),
            crate::value::Split::Other => next!(pc + 1),
        };
        let Some(Insn::Branch { cond, on_true, on_false }) = code.get(pc + 2).map(std::cell::Cell::get) else { next!(pc + 1) };
        let passes = test & order != 0;
        w!(cond, Val::bool(passes));
        let to = crate::load::target(pc + 2, if passes { on_true } else { on_false }.into());
        if to > pc {
            next!(to)
        }
        next!(pc + 2)
    }
    /// With the comparing jump after it, unless that goes backwards.
    IntJump { test, dst, a, imm } => fn op_int_jump(code, pc, cx) {
        check!(dst, a);
        w!(dst, Val::int(imm.into()));
        let order = match crate::value::Split::of(rb!(a)) {
            crate::value::Split::Int(i) => crate::load::order::of(i, imm.into()),
            crate::value::Split::Float => crate::load::order::of(rf!(a), imm.into()),
            crate::value::Split::Other => next!(pc + 1),
        };
        if test & order != 0 {
            next!(pc + 2)
        }
        if let Some(Insn::JumpIfNotLess { target, .. } | Insn::JumpIfNotGreater { target, .. } | Insn::JumpIfNotLessNum { target, .. }) =
            code.get(pc + 1).map(std::cell::Cell::get)
        {
            let to = crate::load::target(pc + 1, target.into());
            if to > pc {
                next!(to)
            }
        }
        next!(pc + 1)
    }
    /// `value` indexes `program.bigints`.
    BigInt { dst, value } => fn op_bigint(code, pc, cx) {
        check!(dst);
        let Some(n) = cx.program.bigints.get(value as usize) else {
            fail!(RunError::Fault(Fault::NumberRange))
        };
        let val = cx.vm.heap.bigint_ref_val(n);
        w!(dst, val);
        safepoint!();
        next!(pc + 1)
    }
    AddImm { typed, dst, a, imm } => fn op_add_imm(code, pc, cx) {
        // Only the counters, in the `match` loop, tell typed from generic.
        let _ = typed;
        with_imm!(pc, dst, a, imm, int |i, j| i.checked_add(j), |x, y| x + y, op_add_slow)
    }
    AddLoop { reg, limit, step, body } => fn op_add_loop(code, pc, cx) {
        latch!(reg, limit, step, body, op_add_slow)
    }
    IncLoop { reg, limit, step, body } => fn op_inc_loop(code, pc, cx) {
        latch!(reg, limit, step, body, op_numeric_unary_slow)
    }
    /// With the guard after it, which a unit passes.
    UnitAt { point, dst, text, at } => fn op_unit_at(code, pc, cx) {
        check!(dst);
        let crate::value::Split::Int(index) = crate::value::Split::of(rb!(at)) else { slow!(op_unit_at_slow) };
        if cx.vm.current_realm != Val::UNDEFINED {
            slow!(op_unit_at_slow)
        }
        let Some(unit) = cx.vm.heap.unit_at_quick(r!(text), index, point) else { slow!(op_unit_at_slow) };
        w!(dst, Val::int(unit.into()));
        if let Some(Insn::GuardOne { ty: Type::Number, val, on_match, .. }) = code.get(pc + 1).map(std::cell::Cell::get)
            && val == dst
        {
            let to = crate::load::target(pc + 1, on_match.into());
            if to > pc {
                next!(to)
            }
        }
        next!(pc + 1)
    }
    StrictEqImm { dst, a, imm } => fn op_strict_eq_imm(code, pc, cx) {
        check!(dst, a);
        // A number equals it by value; anything else never does, as `===` never converts.
        let equal = match crate::value::Split::of(rb!(a)) {
            crate::value::Split::Int(i) => i == i32::from(imm),
            crate::value::Split::Float => rf!(a) == f64::from(imm),
            crate::value::Split::Other => false,
        };
        w!(dst, Val::bool(equal));
        next!(pc + 1)
    }
    SubImm { typed, dst, a, imm } => fn op_sub_imm(code, pc, cx) {
        // Only the counters, in the `match` loop, tell typed from generic.
        let _ = typed;
        with_imm!(pc, dst, a, imm, int |i, j| i.checked_sub(j), |x, y| x - y, op_arith_slow)
    }
    MulImm { typed, dst, a, imm } => fn op_mul_imm(code, pc, cx) {
        // Only the counters, in the `match` loop, tell typed from generic.
        let _ = typed;
        with_imm!(pc, dst, a, imm, int |i, j| crate::value::int_mul(i, j), |x, y| x * y, op_arith_slow)
    }
    RemImm { typed, dst, a, imm } => fn op_rem_imm(code, pc, cx) {
        // Only the counters, in the `match` loop, tell typed from generic.
        let _ = typed;
        with_imm!(pc, dst, a, imm, int |i, j| crate::value::int_rem(i, j), |x, y| crate::value::js_rem(x, y), op_arith_slow)
    }
    /// `value` indexes `program.strs`.
    Str { dst, value } => fn op_str(code, pc, cx) {
        let Some(text) = cx.program.string_constant(value) else {
            fail!(RunError::Fault(Fault::StringRange))
        };
        w!(dst, text);
        next!(pc + 1)
    }
    ShortStr { units, dst } => fn op_short_str(code, pc, cx) {
        w!(dst, Val::short(crate::value::Short::from_padded(units)));
        next!(pc + 1)
    }
    Fn { dst, func } => fn op_fn(code, pc, cx) {
        let realm = cx.vm.realm_for_new(cx.program, func);
        if realm != Val::UNDEFINED {
            slow!(op_fn_slow)
        }
        w!(dst, Val::function(func));
        next!(pc + 1)
    }

    Move { dst, src } => fn op_move(code, pc, cx) {
        check!(dst, src);
        w!(dst, r!(src));
        next!(pc + 1)
    }

    /// JavaScript `+` on any two values. Two numbers are added inline; everything else
    /// goes to `add_slow`.
    Add { dst, a, b } => fn op_add(code, pc, cx) {
        check!(dst, a, b);
        split_binary!(dst, a, b, int |i, j| i.checked_add(j), |x, y| Val::num(x + y), slow!(op_add_slow))
    }
    AddNum { dst, a, b } => fn op_add_num(code, pc, cx) {
        num_binary!(pc, dst, a, b, int |i, j| i.checked_add(j), |x, y| Val::num(x + y))
    }
    AddStr { dst, a, b } => fn op_add_str(code, pc, cx) {
        check!(dst, a, b);
        let pool = cx.program.pool();
        let value = match cx.vm.heap.concat(pool, r!(a), r!(b)) {
            Ok(value) => value,
            Err(error) => fail!(error),
        };
        w!(dst, value);
        safepoint!();
        next!(pc + 1)
    }

    SubNum { dst, a, b } => fn op_sub_num(code, pc, cx) {
        num_binary!(pc, dst, a, b, int |i, j| i.checked_sub(j), |x, y| Val::num(x - y))
    }
    MulNum { dst, a, b } => fn op_mul_num(code, pc, cx) {
        num_binary!(pc, dst, a, b, int |i, j| crate::value::int_mul(i, j), |x, y| Val::num(x * y))
    }
    DivNum { dst, a, b } => fn op_div_num(code, pc, cx) {
        num_binary!(pc, dst, a, b, |x, y| Val::num(x / y))
    }
    LessNum { dst, a, b } => fn op_less_num(code, pc, cx) {
        num_binary!(pc, dst, a, b, |x, y| Val::bool(x < y))
    }
    NegNum { dst, src } => fn op_neg_num(code, pc, cx) {
        check!(dst, src);
        let Some(value) = r!(src).as_num() else {
            fail!(crate::type_violation())
        };
        w!(dst, Val::num(-value));
        next!(pc + 1)
    }
    Sub { dst, a, b } => fn op_sub(code, pc, cx) {
        arith!(dst, a, b, int |i, j| i.checked_sub(j), |x, y| x - y)
    }
    Mul { dst, a, b } => fn op_mul(code, pc, cx) {
        arith!(dst, a, b, int |i, j| crate::value::int_mul(i, j), |x, y| x * y)
    }
    Div { dst, a, b } => fn op_div(code, pc, cx) {
        arith!(dst, a, b, |x, y| x / y)
    }
    Greater { dst, a, b } => fn op_greater(code, pc, cx) {
        check!(dst, a, b);
        let result = match (r!(a).unpack(), r!(b).unpack()) {
            (V::Num(x), V::Num(y)) => x > y,
            _ => slow!(op_compare_slow),
        };
        w!(dst, Val::bool(result));
        next!(pc + 1)
    }
    GreaterEq { dst, a, b } => fn op_greater_eq(code, pc, cx) {
        check!(dst, a, b);
        let result = match (r!(a).unpack(), r!(b).unpack()) {
            (V::Num(x), V::Num(y)) => x >= y,
            _ => slow!(op_compare_slow),
        };
        w!(dst, Val::bool(result));
        next!(pc + 1)
    }
    Less { dst, a, b } => fn op_less(code, pc, cx) {
        check!(dst, a, b);
        let result = match (r!(a).unpack(), r!(b).unpack()) {
            (V::Num(x), V::Num(y)) => Val::bool(x < y),
            _ => slow!(op_less_slow),
        };
        w!(dst, result);
        next!(pc + 1)
    }
    Neg { dst, src } => fn op_neg(code, pc, cx) {
        check!(dst, src);
        let value = match r!(src).unpack() {
            V::Num(s) => Val::num(-s),
            _ => slow!(op_neg_slow),
        };
        w!(dst, value);
        next!(pc + 1)
    }
    ToNumber { dst, src } => fn op_to_number(code, pc, cx) {
        check!(dst, src);
        let value = match r!(src).as_num() {
            Some(n) => Val::num(n),
            None => slow!(op_numeric_unary_slow),
        };
        w!(dst, value);
        next!(pc + 1)
    }
    ToNumeric { dst, src } => fn op_to_numeric(code, pc, cx) {
        check!(dst, src);
        let value = match r!(src).as_num() {
            Some(n) => Val::num(n),
            None => slow!(op_numeric_unary_slow),
        };
        w!(dst, value);
        next!(pc + 1)
    }
    Inc { dst, src } => fn op_inc(code, pc, cx) {
        check!(dst, src);
        let value = match crate::value::Split::of(rb!(src)) {
            crate::value::Split::Int(i) => match i.checked_add(1) {
                Some(n) => Val::int(n),
                None => Val::num(f64::from(i) + 1.0),
            },
            crate::value::Split::Float => Val::num(rf!(src) + 1.0),
            crate::value::Split::Other => slow!(op_numeric_unary_slow),
        };
        w!(dst, value);
        next!(pc + 1)
    }
    Dec { dst, src } => fn op_dec(code, pc, cx) {
        check!(dst, src);
        let value = match crate::value::Split::of(rb!(src)) {
            crate::value::Split::Int(i) => match i.checked_sub(1) {
                Some(n) => Val::int(n),
                None => Val::num(f64::from(i) - 1.0),
            },
            crate::value::Split::Float => Val::num(rf!(src) - 1.0),
            crate::value::Split::Other => slow!(op_numeric_unary_slow),
        };
        w!(dst, value);
        next!(pc + 1)
    }

    Truthy { dst, src } => fn op_truthy(code, pc, cx) {
        check!(dst, src);
        w!(dst, Val::bool(r!(src).truthy()));
        next!(pc + 1)
    }
    Not { dst, src } => fn op_not(code, pc, cx) {
        check!(dst, src);
        w!(dst, Val::bool(!r!(src).truthy()));
        next!(pc + 1)
    }
    TypeOf { dst, src } => fn op_typeof(code, pc, cx) {
        check!(dst, src);
        let name = crate::immediate::type_of(&cx.vm.heap, r!(src)) as u32;
        w!(dst, Val::str(crate::value::TYPE_NAME_IDS + name));
        next!(pc + 1)
    }
    // `**` calls `powf`, so it keeps a stack frame.
    Pow { dst, a, b } => fn op_pow(code, pc, cx) {
        check!(dst, a, b);
        let value = match (r!(a).unpack(), r!(b).unpack()) {
            (V::Num(x), V::Num(y)) => crate::value::pow(x, y),
            _ => slow!(op_numeric_slow),
        };
        w!(dst, Val::num(value));
        next!(pc + 1)
    }
    BitAnd { dst, a, b } => fn op_bit_and(code, pc, cx) {
        int_binary!(pc, dst, a, b, |x, y| x & y)
    }
    BitOr { dst, a, b } => fn op_bit_or(code, pc, cx) {
        int_binary!(pc, dst, a, b, |x, y| x | y)
    }
    BitXor { dst, a, b } => fn op_bit_xor(code, pc, cx) {
        int_binary!(pc, dst, a, b, |x, y| x ^ y)
    }
    Shl { dst, a, b } => fn op_shl(code, pc, cx) {
        int_binary!(pc, dst, a, b, |x, y| x << (y as u32 & 31))
    }
    Shr { dst, a, b } => fn op_shr(code, pc, cx) {
        int_binary!(pc, dst, a, b, |x, y| x >> (y as u32 & 31))
    }
    UShr { dst, a, b } => fn op_ushr(code, pc, cx) {
        int_binary!(pc, dst, a, b, |x, y| x as u32 >> (y as u32 & 31))
    }
    BitNot { dst, src } => fn op_bit_not(code, pc, cx) {
        check!(dst, src);
        let value = match r!(src).unpack() {
            V::Num(x) if crate::value::int_fast(x) => f64::from(!(x as i64 as i32)),
            _ => slow!(op_numeric_slow),
        };
        w!(dst, Val::num(value));
        next!(pc + 1)
    }
    LessEqNum { dst, a, b } => fn op_less_eq_num(code, pc, cx) {
        num_binary!(pc, dst, a, b, |x, y| Val::bool(x <= y))
    }
    // Integer operands need no `fmod` call (see `js_rem`).
    RemNum { dst, a, b } => fn op_rem_num(code, pc, cx) {
        num_binary!(pc, dst, a, b, int |i, j| crate::value::int_rem(i, j), |x, y| Val::num(crate::value::js_rem(x, y)))
    }
    Rem { dst, a, b } => fn op_rem(code, pc, cx) {
        arith!(dst, a, b, int |i, j| crate::value::int_rem(i, j), |x, y| crate::value::js_rem(x, y))
    }
    LessEq { dst, a, b } => fn op_less_eq(code, pc, cx) {
        check!(dst, a, b);
        let result = match (r!(a).unpack(), r!(b).unpack()) {
            (V::Num(x), V::Num(y)) => x <= y,
            _ => slow!(op_compare_slow),
        };
        w!(dst, Val::bool(result));
        next!(pc + 1)
    }
    StrictEq { dst, a, b } => fn op_strict_eq(code, pc, cx) {
        check!(dst, a, b);
        // Two `i32`s, read as bits (`rb!`) so this never waits on a float register.
        if let (crate::value::Split::Int(i), crate::value::Split::Int(j)) = (crate::value::Split::of(rb!(a)), crate::value::Split::of(rb!(b))) {
            w!(dst, Val::bool(i == j));
            next!(pc + 1)
        }
        // `===` never converts, so an object needs no call to the prelude.
        let Some(result) = crate::value::quick_eq(r!(a), r!(b)) else {
            slow!(op_strict_eq_slow)
        };
        w!(dst, Val::bool(result));
        next!(pc + 1)
    }
    LooseEq { dst, a, b } => fn op_loose_eq(code, pc, cx) {
        check!(dst, a, b);
        let (x, y) = (r!(a), r!(b));
        let nullish = |v: V| matches!(v, V::Undefined | V::Null);
        let result = match (x.unpack(), y.unpack()) {
            (V::Num(x), V::Num(y)) => x == y,
            (V::Bool(x), V::Bool(y)) => x == y,
            // `null` and `undefined` equal each other and nothing else.
            (p, q) if nullish(p) || nullish(q) => nullish(p) && nullish(q),
            // An object and a symbol: the object converts first (`Object(s) == s`).
            (V::Object(_), V::Symbol(_)) | (V::Symbol(_), V::Object(_)) => slow!(op_compare_slow),
            // Two objects (or arrays, functions, symbols): the same one.
            (V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_) | V::Symbol(_), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_) | V::Symbol(_)) => x == y,
            _ => slow!(op_compare_slow),
        };
        w!(dst, Val::bool(result));
        next!(pc + 1)
    }

    Clear { slot } => fn op_clear(code, pc, cx) {
        w!(slot, Val::UNINIT);
        next!(pc + 1)
    }

    InitLocal { slot, src } => fn op_init_local(code, pc, cx) {
        check!(src, slot);
        let value = r!(slot);
        if value != Val::UNINIT {
            fail!(RunError::Fault(Fault::SetLocalUnset))
        }
        w!(slot, r!(src));
        next!(pc + 1)
    }

    SetLocal { slot, src } => fn op_set_local(code, pc, cx) {
        check!(src, slot);
        let value = r!(slot);
        if value == Val::UNINIT {
            fail!(RunError::Fault(Fault::SetLocalUnset))
        }
        w!(slot, r!(src));
        next!(pc + 1)
    }

    GetLocal { dst, slot } => fn op_get_local(code, pc, cx) {
        check!(dst, slot);
        let value = r!(slot);
        if value == Val::UNINIT {
            fail!(RunError::Fault(Fault::LocalUnset));
        }
        w!(dst, value);
        next!(pc + 1)
    }

    NewCell { slot } => fn op_new_cell(code, pc, cx) {
        check!(slot);
        // No room: `op_new_cell_slow` grows the cells. Growing here is a call.
        let Some(cell) = heap!().try_new_cell() else { slow!(op_new_cell_slow) };
        w!(slot, cell);
        if heap!().due() {
            slow!(op_collect_slow)
        }
        next!(pc + 1)
    }

    InitCell { slot, src } => fn op_init_cell(code, pc, cx) {
        check!(slot, src);
        let value = r!(src);
        let entry = cell_mut!(slot);
        // A declaration runs once: the cell must still be empty.
        if *entry != Val::UNINIT {
            fail!(RunError::Fault(Fault::SetLocalUnset))
        }
        *entry = value;
        next!(pc + 1)
    }

    SetCell { slot, src } => fn op_set_cell(code, pc, cx) {
        check!(slot, src);
        let value = r!(src);
        let entry = cell_mut!(slot);
        // An assignment needs the declaration to have run first.
        if *entry == Val::UNINIT {
            fail!(RunError::Fault(Fault::SetLocalUnset))
        }
        *entry = value;
        next!(pc + 1)
    }

    InitGlobal { src, cell } => fn op_init_global(code, pc, cx) {
        check!(src);
        let value = r!(src);
        let Some(entry) = heap!().cell_mut(cell) else {
            fail!(RunError::Fault(Fault::GlobalRange))
        };
        if *entry != Val::UNINIT {
            fail!(RunError::Fault(Fault::SetGlobalUnset))
        }
        *entry = value;
        next!(pc + 1)
    }

    SetGlobal { src, cell } => fn op_set_global(code, pc, cx) {
        check!(src);
        let value = r!(src);
        let Some(entry) = heap!().cell_mut(cell) else {
            fail!(RunError::Fault(Fault::GlobalRange))
        };
        if *entry == Val::UNINIT {
            fail!(RunError::Fault(Fault::SetGlobalUnset))
        }
        *entry = value;
        next!(pc + 1)
    }

    GetGlobal { dst, cell } => fn op_get_global(code, pc, cx) {
        check!(dst);
        let Some(entry) = heap!().cell_mut(cell) else {
            fail!(RunError::Fault(Fault::GlobalRange))
        };
        if *entry == Val::UNINIT {
            fail!(RunError::Fault(Fault::GlobalUnset));
        }
        let value = *entry;
        w!(dst, value);
        next!(pc + 1)
    }

    /// It and the read under it. Any key but a symbol, and what is no own property where the
    /// cache all sites share says, is left to the `GetIndex`.
    GetGlobalIndex { dst, cell } => fn op_get_global_index(code, pc, cx) {
        check!(dst);
        let Some(entry) = heap!().cell_mut(cell) else {
            fail!(RunError::Fault(Fault::GlobalRange))
        };
        if *entry == Val::UNINIT {
            fail!(RunError::Fault(Fault::GlobalUnset));
        }
        let key = *entry;
        w!(dst, key);
        if let Some(Insn::GetIndex { dst, obj, .. }) = code.get(pc + 1).map(std::cell::Cell::get)
            && let Some(value) = cx.vm.heap.symbol_cached(r!(obj), key)
        {
            check!(dst);
            w!(dst, value);
            next!(pc + 2)
        }
        next!(pc + 1)
    }

    /// It and the property read of it, when that is its own and where the site's cache says.
    GetGlobalProp { dst, cell } => fn op_get_global_prop(code, pc, cx) {
        check!(dst);
        let Some(entry) = heap!().cell_mut(cell) else {
            fail!(RunError::Fault(Fault::GlobalRange))
        };
        if *entry == Val::UNINIT {
            fail!(RunError::Fault(Fault::GlobalUnset));
        }
        let target = *entry;
        w!(dst, target);
        if let Some(Insn::GetProp { dst, site } | Insn::GetPropGet { dst, site } | Insn::GetPropBranch { dst, site }) = code.get(pc + 1).map(std::cell::Cell::get)
            && let Some(&s) = cx.vm.sites.get(site as usize)
            && let Some(value) = cx.vm.heap.own_cached(target, s.ic)
        {
            check!(dst);
            w!(dst, value);
            next!(pc + 2)
        }
        next!(pc + 1)
    }

    GetCellGet { dst, slot } => fn op_get_cell_get(code, pc, cx) {
        check!(dst, slot);
        let entry = cell_mut!(slot);
        if *entry == Val::UNINIT {
            fail!(RunError::Fault(Fault::LocalUnset));
        }
        let value = *entry;
        w!(dst, value);
        // A second that fails does so by itself, at its own place.
        if let Some(Insn::GetCell { dst, slot } | Insn::GetCellGet { dst, slot } | Insn::GetCellInc { dst, slot }) = code.get(pc + 1).map(std::cell::Cell::get)
            && let V::Cell(cell) = r!(slot).unpack()
            && let Some(&mut value) = heap!().cell_mut(cell)
            && value != Val::UNINIT
        {
            // Of those with more after them, that is left to their own handler.
            check!(dst);
            w!(dst, value);
            next!(pc + 2)
        }
        next!(pc + 1)
    }
    GetCellInc { dst, slot } => fn op_get_cell_inc(code, pc, cx) {
        check!(dst, slot);
        let entry = cell_mut!(slot);
        if *entry == Val::UNINIT {
            fail!(RunError::Fault(Fault::LocalUnset));
        }
        let value = *entry;
        // Whole numbers; for the rest the `Inc` and the `SetCell` after it are there.
        if let crate::value::Split::Int(i) = crate::value::Split::of(value.bits())
            && let Some(more) = i.checked_add(1)
            && let Some(Insn::Inc { dst: sum, .. }) = code.get(pc + 1).map(std::cell::Cell::get)
        {
            *entry = Val::int(more);
            w!(dst, value);
            check!(sum);
            w!(sum, Val::int(more));
            next!(pc + 3)
        }
        w!(dst, value);
        next!(pc + 1)
    }
    GetCell { dst, slot } => fn op_get_cell(code, pc, cx) {
        check!(dst, slot);
        let entry = cell_mut!(slot);
        // Tested in place, then copied: copied first, LLVM spills the value to test its tag.
        if *entry == Val::UNINIT {
            fail!(RunError::Fault(Fault::LocalUnset));
        }
        let value = *entry;
        w!(dst, value);
        next!(pc + 1)
    }

    /// `caps` points into `program.operands`: a count, then that many slots, each
    /// holding the cell the closure captures.
    /// `caps`: `[func, len, slots...]`.
    Closure { dst, caps } => fn op_closure(code, pc, cx) {
        // Copied out so the borrow of `operands` doesn't hold on to `cx`.
        let program = cx.program;
        let ops = &program.operands[..];
        let Some(&func) = ops.get(caps as usize) else { slow!(op_closure_slow) };
        let caps = caps + 1;
        // Operands out of range, or no room to push: `op_closure_slow`, which indexes
        // and grows. Both are calls here.
        let Some(&len) = ops.get(caps as usize) else { slow!(op_closure_slow) };
        let Some(slots) = ops.get(caps as usize + 1..).and_then(|rest| rest.get(..len as usize)) else {
            slow!(op_closure_slow)
        };
        check!(dst);
        // A realm-bound declaration has to reuse one closure. The slow path interns it.
        if cx.vm.current_realm != Val::UNDEFINED {
            slow!(op_closure_slow)
        }
        let Some((start, capacity)) = heap!().try_reserve_closure(slots.len()) else {
            slow!(op_closure_slow)
        };
        for (i, &slot) in slots.iter().enumerate() {
            let cell = cell!(slot);
            // In range: the chunk holds `slots.len()`. Failing anyway is still correct.
            if heap!().set_capture(start, i, cell).is_none() {
                slow!(op_closure_slow)
            }
        }
        let Some(closure) = heap!().finish_closure(func, start, len, capacity, Val::UNDEFINED) else {
            slow!(op_closure_slow)
        };
        w!(dst, closure);
        if heap!().due() {
            slow!(op_collect_slow)
        }
        next!(pc + 1)
    }

    /// `args`: `[func, len, slots...]`.
    Call { dst, args } => fn op_call(code, pc, cx) {
        // Recursion has to run out of steps the way a loop does.
        spend!();
        let Some(&func) = cx.program.operands.get(args as usize) else {
            slow!(op_call_slow)
        };
        // Push the callee's frame. `pc + 1` is where its `return` comes back to.
        let Some(entry) = enter_fast(cx, Val::function(func), func, None, args + 1, pc + 1, dst.into()) else {
            slow!(op_call_slow)
        };
        // Switch to the callee's frame.
        refresh!();
        next!(entry)
    }

    /// `args`: `[callee, len, slots...]`.
    CallValue { dst, args } => fn op_call_value(code, pc, cx) {
        let Some(&callee) = cx.program.operands.get(args as usize) else {
            slow!(op_call_value_slow)
        };
        let callee = r!(callee);
        call_known!(callee, Val::UNDEFINED, args + 1, dst);
        slow!(op_call_value_other)
    }

    /// A name nothing declares, by the site's cache of the object that has it.
    GetFree { dst, args } => fn op_get_free(code, pc, cx) {
        check!(dst);
        let Some(&site) = cx.program.operands.get(args as usize) else { slow!(op_get_free_slow) };
        let Some(s) = cx.vm.sites.get(site as usize) else { slow!(op_get_free_slow) };
        let ic = s.ic;
        let realm = cx.vm.current_realm;
        let Some(value) = heap!().free_cached(realm, ic) else {
            slow!(op_get_free_slow)
        };
        w!(dst, value);
        next!(pc + 1)
    }

    SetFree { dst, args } => fn op_set_free(code, pc, cx) {
        let _ = dst;
        // `[site, callee, 2, name, value]`
        let Some(&[site, _, 2, _, src]) = cx.program.operands.get(args as usize..args as usize + 5) else {
            slow!(op_set_free_slow)
        };
        let Some(s) = cx.vm.sites.get(site as usize) else { slow!(op_set_free_slow) };
        let ic = s.ic;
        let realm = cx.vm.current_realm;
        let value = r!(src);
        if heap!().set_free_cached(realm, ic, value).is_none() {
            slow!(op_set_free_slow)
        }
        next!(pc + 1)
    }

    ArrayPush { dst, array, value } => fn op_array_push(code, pc, cx) {
        check!(dst, array, value);
        let target = r!(array);
        if cx.vm.heap.push_fast(target, r!(value)).is_none() {
            slow!(op_array_push_slow)
        }
        w!(dst, target);
        next!(pc + 1)
    }

    ArrayExtend { dst, array, src } => fn op_array_extend(code, pc, cx) {
        slow!(op_array_extend_slow)
    }

    CallSpread { dst, args } => fn op_call_spread(code, pc, cx) {
        slow!(op_call_spread_plain)
    }

    CallForward { dst, args } => fn op_call_forward(code, pc, cx) {
        slow!(op_call_spread_slow)
    }

    CallMethodSpread { dst, args } => fn op_call_method_spread(code, pc, cx) {
        slow!(op_call_spread_slow)
    }

    /// `target` is a pc, not an offset: see `Insn`.
    Jump { target } => fn op_jump(code, pc, cx) {
        jump!(target as usize)
    }

    Branch { cond, on_true, on_false } => fn op_branch(code, pc, cx) {
        check!(cond);
        let offset = if r!(cond).truthy() { on_true } else { on_false };
        jump!(crate::load::target(pc, offset.into()))
    }


    JumpIfNotLess { a, b, target } => fn op_jnl(code, pc, cx) {
        check!(a, b);
        if let (crate::value::Split::Int(i), crate::value::Split::Int(j)) = (crate::value::Split::of(rb!(a)), crate::value::Split::of(rb!(b))) {
            if i < j {
                next!(pc + 1)
            }
            jump!(crate::load::target(pc, target.into()))
        }
        let less = match (r!(a).unpack(), r!(b).unpack()) {
            (V::Num(x), V::Num(y)) => x < y,
            _ => slow!(op_jnl_slow),
        };
        // Not less, NaN included, takes the jump.
        if !less {
            jump!(crate::load::target(pc, target.into()))
        } else {
            next!(pc + 1)
        }
    }

    JumpIfNotGreater { a, b, target } => fn op_jng(code, pc, cx) {
        check!(a, b);
        let greater = match (r!(a).unpack(), r!(b).unpack()) {
            (V::Num(x), V::Num(y)) => x > y,
            _ => slow!(op_jng_slow),
        };
        if !greater {
            jump!(crate::load::target(pc, target.into()))
        } else {
            next!(pc + 1)
        }
    }

    JumpIfNotStrictEq { a, b, target } => fn op_jne(code, pc, cx) {
        check!(a, b);
        match crate::value::quick_eq(r!(a), r!(b)) {
            Some(true) => next!(pc + 1),
            Some(false) => jump!(crate::load::target(pc, target.into())),
            None => slow!(op_jump_eq_slow),
        }
    }

    JumpIfStrictEq { a, b, target } => fn op_jeq(code, pc, cx) {
        check!(a, b);
        match crate::value::quick_eq(r!(a), r!(b)) {
            Some(true) => jump!(crate::load::target(pc, target.into())),
            Some(false) => next!(pc + 1),
            None => slow!(op_jump_eq_slow),
        }
    }

    JumpIfNotIs { value, test, target } => fn op_jump_not_is(code, pc, cx) {
        check!(value);
        match crate::immediate::quick(test, r!(value)) {
            Some(true) => next!(pc + 1),
            Some(false) => jump!(crate::load::target(pc, target.into())),
            None => slow!(op_jump_is_slow),
        }
    }

    JumpIfIs { value, test, target } => fn op_jump_is(code, pc, cx) {
        check!(value);
        match crate::immediate::quick(test, r!(value)) {
            Some(true) => jump!(crate::load::target(pc, target.into())),
            Some(false) => next!(pc + 1),
            None => slow!(op_jump_is_slow),
        }
    }

    JumpIfOrder { test, a, imm, target } => fn op_jump_order(code, pc, cx) {
        check!(a);
        let constant = crate::load::order::constant(test, imm);
        let jumps = match crate::value::Split::of(rb!(a)) {
            crate::value::Split::Int(i) => crate::load::order::jumps(test, i, constant),
            crate::value::Split::Float => crate::load::order::jumps(test, rf!(a), constant.into()),
            crate::value::Split::Other => fail!(crate::type_violation()),
        };
        if jumps {
            jump!(crate::load::target(pc, target.into()))
        }
        next!(pc + 1)
    }

    Switch { src, table } => fn op_switch(code, pc, cx) {
        check!(src);
        let offset = crate::switch::find(cx.program, &cx.vm.heap, table, r!(src));
        jump!(crate::load::target(pc, offset))
    }

    JumpIfNotLessNum { a, b, target } => fn op_jnl_num(code, pc, cx) {
        use crate::value::Split;
        check!(a, b);
        let (left, right) = (Split::of(rb!(a)), Split::of(rb!(b)));
        if let (Split::Int(i), Split::Int(j)) = (left, right) {
            if i < j {
                next!(pc + 1)
            }
            jump!(crate::load::target(pc, target.into()))
        }
        let num = |split: Split, float: f64| match split {
            Split::Int(i) => Some(f64::from(i)),
            Split::Float => Some(float),
            Split::Other => None,
        };
        let (Some(x), Some(y)) = (num(left, rf!(a)), num(right, rf!(b))) else {
            fail!(crate::type_violation())
        };
        // NaN is never less, so it takes the jump, like the match loop.
        if x.partial_cmp(&y) != Some(std::cmp::Ordering::Less) {
            jump!(crate::load::target(pc, target.into()))
        } else {
            next!(pc + 1)
        }
    }

    GuardOne { ty, val, on_match, on_other } => fn op_guard_one(code, pc, cx) {
        let matched = matches!(
            (r!(val).unpack(), ty),
            (_, Type::Value)
                | (V::Num(_), Type::Number)
                | (V::Str(_), Type::String)
                | (V::Bool(_), Type::Boolean)
        );
        let offset = if matched { on_match } else { on_other };
        jump!(crate::load::target(pc, offset.into()))
    }

    /// Calls into the host. The host call is the work, so this handler keeps its stack
    /// frame; it is here so that a host call doesn't cross into the `match` loop and back.
    /// `args` points into `program.operands`: a count, then that many slots.
    HostCall { dst, args } => fn op_host_call(code, pc, cx) {
        check!(dst);
        let program = cx.program;
        let ops = &program.operands[..];
        // `[import, len, slots...]`
        let import = ops[args as usize];
        let (base, top) = (cx.base, cx.top);
        let argc = cx.vm.pass_args(program, args + 1, base, top);
        // Where a trace finds this frame, should the host call JavaScript.
        cx.vm.fault_pc = pc;
        let host_error = |message: String| {
            let (module, export) = &program.imports[(import - program.import_base) as usize];
            RunError::Host {
                module: module.clone(),
                export: export.clone(),
                message,
            }
        };
        let Some(id) = cx.vm.links[import as usize] else {
            fail!(host_error("unknown host export".into()))
        };
        // A stack taken by what the host calls names this place, not the last call before it.
        cx.vm.fault_pc = pc;
        let value = match cx.vm.host_call(cx.program, &cx.host, id, top, argc, cx.limits) {
            Ok(value) => value,
            Err(error) => fail!(error),
        };
        // The host may have called JavaScript (`Cx::call`), whose frames may have grown
        // `vm.regs`: the frame is where it was, but maybe not its registers.
        refresh!();
        w!(dst, value);
        safepoint!();
        next!(pc + 1)
    }

    /// `try`: a handler the `Vm`'s `catch` unwinds to.
    TryEnter { passes, slot, target } => fn op_try_enter(code, pc, cx) {
        let frames = cx.vm.frames.len() as u32;
        cx.vm.handlers.push(crate::Catch {
            frames,
            base: cx.base as u32,
            top: cx.top as u32,
            pc: target,
            slot,
            passes,
        });
        next!(pc + 1)
    }

    ArmSuper {} => fn op_arm_super(code, pc, cx) {
        cx.vm.heap.construct_call = true;
        next!(pc + 1)
    }

    TryExit { count } => fn op_try_exit(code, pc, cx) {
        let keep = cx.vm.handlers.len().saturating_sub(usize::from(count));
        cx.vm.handlers.truncate(keep);
        next!(pc + 1)
    }

    /// A native function of the prelude's (`__vela_native`). `args`: `[native, len, slots...]`.
    /// `args`: `[step, len, slots...]`.
    AsyncStep { dst, args } => fn op_async_step(code, pc, cx) {
        check!(dst);
        match cx.vm.async_step(cx.program, args, cx.base) {
            Ok(Some(value)) => {
                w!(dst, value);
                safepoint!();
                next!(pc + 1)
            }
            Ok(None) => {}
            Err(error) => fail!(error),
        }
        cx.vm.fault_pc = pc;
        let entered = cx.vm.enter_async_step(cx.program, args, dst, pc + 1, cx.base, cx.top, &cx.limits);
        let (base, top, entry) = match entered {
            Ok(callee) => callee,
            Err(error) => fail!(error),
        };
        cx.base = base;
        cx.top = top;
        refresh!();
        next!(entry)
    }

    /// What every spread, array pattern and `for...of` asks, of an ordinary array.
    ArrayIs { dst, args } => fn op_array_is(code, pc, cx) {
        check!(dst);
        let ops = &cx.program.operands[..];
        let at = args as usize;
        let target = r!(ops[at + 2]);
        let holds = cx.vm.heap.surely_spreads_plainly(target);
        if !holds && (target.is_array() || ops[at] == crate::native::id::READS_BY_INDEX && (matches!(target.unpack(), V::Str(_)) || cx.vm.heap.typed_array(target).is_some())) {
            slow!(op_array_is_slow)
        }
        w!(dst, Val::bool(holds));
        if let Some(Insn::Branch { cond, on_true, on_false }) = code.get(pc + 1).map(std::cell::Cell::get)
            && cond == dst
        {
            let to = crate::load::target(pc + 1, if holds { on_true } else { on_false }.into());
            if to > pc {
                next!(to)
            }
        }
        next!(pc + 1)
    }

    Native { dst, args } => fn op_native(code, pc, cx) {
        check!(dst);
        let base = cx.base;
        let value = cx.vm.native_step(cx.program, args, |vm, slot| vm.regs[base + slot as usize]);
        let value = match value {
            Ok(value) => value,
            Err(RunError::Fault(crate::Fault::StillWaits)) => slow!(op_still_waits),
            Err(error) => accessor_or_fail!(error, u32::from(dst)),
        };
        w!(dst, value);
        safepoint!();
        next!(pc + 1)
    }

    /// Object spread and rest (`{ ...src }`): copies `src`'s enumerable own properties onto
    /// `target`, except the listed excluded atoms.
    CopyProps { dst, args } => fn op_copy_props(code, pc, cx) {
        check!(dst);
        let ops = &cx.program.operands[..];
        let at = args as usize;
        let (target, src) = (r!(ops[at]), r!(ops[at + 1]));
        let excluded = &ops[at + 3..at + 3 + ops[at + 2] as usize];
        cx.vm.fault_pc = pc;
        if let Err(error) = cx.vm.heap.copy_props(cx.program.pool(), target, src, excluded) {
            fail!(error)
        }
        w!(dst, target);
        safepoint!();
        next!(pc + 1)
    }

    /// `args`: `[generator, value, mode]` slots. Swaps to the generator's stack.
    Resume { dst, args } => fn op_resume(code, pc, cx) {
        check!(dst);
        let resumed = cx.vm.resume_step(cx.program, args, dst, pc + 1, cx.base, cx.top, &cx.limits);
        let (pc, base, top) = match resumed {
            Ok(frame) => frame,
            Err(error) => fail!(error),
        };
        cx.base = base;
        cx.top = top;
        refresh!();
        next!(pc)
    }

    /// Swaps back to the stack that resumed the generator (or, the first time, moves
    /// the frame to a stack of its own).
    Suspend { dst, src } => fn op_suspend(code, pc, cx) {
        check!(src);
        let value = r!(src);
        let (pc, base, top) = match cx.vm.suspend(cx.program, value, dst, pc + 1, cx.base, cx.top) {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                cx.outcome = Some(Ok(value));
                return;
            }
            Err(error) => fail!(error),
        };
        cx.base = base;
        cx.top = top;
        refresh!();
        next!(pc)
    }

    Yield { dst, src } => fn op_yield(code, pc, cx) {
        check!(dst, src);
        let value = r!(src);
        match cx.vm.yield_step(cx.program, value, dst, pc + 1, cx.base, cx.top) {
            Ok(crate::YieldStep::Drained) => {
                safepoint!();
                next!(pc + 1)
            }
            Ok(crate::YieldStep::Suspended(pc, base, top)) => {
                cx.base = base;
                cx.top = top;
                refresh!();
                safepoint!();
                next!(pc)
            }
            Ok(crate::YieldStep::Return(result)) => {
                cx.outcome = Some(Ok(result));
                return;
            }
            Err(error) => fail!(error),
        }
    }

    ResumeMode { dst } => fn op_resume_mode(code, pc, cx) {
        check!(dst);
        w!(dst, cx.vm.resume_mode);
        next!(pc + 1)
    }

    Return { src } => fn op_return(code, pc, cx) {
        // Popped before `src` is read, so the value goes straight from load to store.
        // Read first, it lives across the pop and LLVM spills it to the stack.
        let Some(caller) = cx.vm.frames.pop() else { slow!(op_return_last) };
        let value = r!(src);
        // Back to the caller's frame. `w!` checks `dst` against the caller's registers.
        cx.base = caller.base as usize;
        cx.top = caller.top as usize;
        cx.vm.restore_realm();
        refresh!();
        w!(caller.dst, value);
        next!(caller.ret_pc as usize)
    }

    ReturnIs { value } => fn op_return_is(code, pc, cx) {
        let Some(caller) = cx.vm.frames.pop() else { slow!(op_return_last) };
        cx.base = caller.base as usize;
        cx.top = caller.top as usize;
        cx.vm.restore_realm();
        refresh!();
        w!(caller.dst, value.val());
        next!(caller.ret_pc as usize)
    }

    /// `array.forEach(f)` and its kin: `f` returned into the loop's frame.
    EachNext { kind } => fn op_each_next(code, pc, cx) {
        spend!();
        if kind >= u16::MAX - 1 {
            slow!(op_each_next_slow)
        }
        match Each::ALL[kind as usize % Each::ALL.len()] {
            Each::Map => slow!(op_each_map),
            Each::Visit => slow!(op_each_visit),
            Each::Filter => slow!(op_each_filter),
            Each::Some => slow!(op_each_some),
            Each::Every => slow!(op_each_every),
            Each::Find => slow!(op_each_find),
            Each::FindIndex => slow!(op_each_find_index),
            Each::Reduce => slow!(op_each_reduce),
            Each::GroupBy => slow!(op_each_group_by),
            Each::MapGroupBy => slow!(op_each_map_group_by),
            Each::MapVisit => slow!(op_each_map_visit),
            Each::SetVisit => slow!(op_each_set_visit),
            Each::TypedMap => slow!(op_each_typed_map),
            Each::TypedVisit => slow!(op_each_typed_visit),
            Each::TypedFilter => slow!(op_each_typed_filter),
            Each::TypedSome => slow!(op_each_typed_some),
            Each::TypedEvery => slow!(op_each_typed_every),
            Each::TypedFind => slow!(op_each_typed_find),
            Each::TypedFindIndex => slow!(op_each_typed_find_index),
            Each::TypedReduce => slow!(op_each_typed_reduce),
            each if each.is_typed() && each.backwards() => slow!(op_each_typed_back),
            each if each.is_typed() => slow!(op_each_typed),
            each if each.is_iter() => slow!(op_each_next_slow),
            each if each.replaces() => slow!(op_each_replace),
            each if each.backwards() => slow!(op_each_back),
            _ => slow!(op_each_other),
        }
    }

    /// `new Promise(executor)` returned or threw into its synthetic frame.
    /// A loop that has machine code.
    Loop { at } => fn op_loop(code, pc, cx) {
        if cx.vm.runs_again(cx.base, pc) {
            slow!(op_run_again)
        }
        if at & crate::tier::ENTRY != 0 && at & crate::tier::FIRST != 0 {
            cx.vm.first_run(cx.program, pc);
            next!(pc)
        }
        if at & crate::tier::ENTRY != 0 {
            slow!(op_enter_code)
        }
        match cx.program.natives.enter(cx.program, at, pc, registers!(), &mut cx.vm.heap, &cx.vm.sites, &mut cx.steps) {
            Some(crate::tier::Left::At(to)) if to != pc => next!(to),
            // The first instruction, by itself, in the `match` loop: here it is this one again.
            Some(crate::tier::Left::At(_)) | None => slow!(fallback),
            Some(crate::tier::Left::NoSteps { from, to }) => {
                cx.vm.fault_pc = from;
                slow!(op_refuel_jump, to)
            }
        }
    }
    PromiseDone { caught } => fn op_promise_done(code, pc, cx) {
        let Some((ret_pc, base, top)) = cx.vm.promise_done(cx.base, caught) else {
            core::mem::forget(cx.outcome.replace(Ok(Val::UNDEFINED)));
            return;
        };
        cx.base = base;
        cx.top = top;
        refresh!();
        safepoint!();
        next!(ret_pc)
    }

    ArrayNext { dst, obj, key } => fn op_array_next(code, pc, cx) {
        check!(dst, obj, key);
        match cx.vm.heap.array_pass(r!(obj), r!(key)) {
            Ok(Some((value, next))) => {
                w!(key, next);
                w!(dst, value);
                next!(pc + 3)
            }
            Ok(None) => next!(pc + 1),
            Err(()) if matches!(r!(obj).unpack(), V::Str(_)) => slow!(op_string_pass),
            Err(()) => next!(pc + 2),
        }
    }

    IterLen { dst, src } => fn op_iter_len(code, pc, cx) {
        check!(dst, src);
        let Some(len) = cx.vm.heap.array_length(r!(src), crate::value::LENGTH) else {
            slow!(op_iter_len_slow)
        };
        w!(dst, len);
        next!(pc + 1)
    }

    NewArray { dst, items } => fn op_new_array(code, pc, cx) {
        check!(dst);
        // `[len, slots...]`
        let Some(slots) = arguments(cx.program, items) else { slow!(op_new_array_slow) };
        let Some((array, start)) = cx.vm.heap.try_new_array(slots.len()) else { slow!(op_new_array_slow) };
        for (at, &slot) in slots.iter().enumerate() {
            cx.vm.heap.slots.data[start + at] = r!(slot);
        }
        w!(dst, array);
        if cx.vm.heap.due() {
            slow!(op_collect_slow)
        }
        next!(pc + 1)
    }

    This { stores, dst, skip } => fn op_this(code, pc, cx) {
        let _ = (stores, skip);
        check!(dst);
        w!(dst, cx.vm.this_arg);
        next!(pc + 1)
    }

    Callee { dst } => fn op_callee(code, pc, cx) {
        check!(dst);
        w!(dst, cx.vm.callee);
        next!(pc + 1)
    }

    InstanceOf { dst, value, class } => fn op_instance_of(code, pc, cx) {
        let _ = (dst, value, class);
        slow!(op_instance_of_slow)
    }

    /// `[callee, this, len, slots...]`. A function or a class's constructor: entered
    /// like `call.value`, then given its receiver.
    CallThis { dst, args } => fn op_call_this(code, pc, cx) {
        let ops = &cx.program.operands;
        let at = args as usize;
        let (Some(&callee), Some(&this)) = (ops.get(at), ops.get(at + 1)) else {
            slow!(op_call_this_slow)
        };
        // Not a `new` nor a `super()`.
        if !cx.vm.heap.construct_call {
            let (callee, this) = (r!(callee), r!(this));
            call_known!(callee, this, args + 2, dst);
        }
        slow!(op_call_this_other)
    }

    /// An instance of a prototype `new` has used before, with room for the properties
    /// its constructor added last time.
    NewObjectProto { fused, dst, proto, callee } => fn op_new_object_proto(code, pc, cx) {
        check!(dst, proto);
        // Not a constructor (a generator, say): the slow path fails.
        let mut ctor = None;
        if callee != crate::load::NO_CALLEE {
            ctor = cx.vm.heap.ctor(cx.program.pool(), r!(callee));
            if ctor.is_none() {
                slow!(op_new_object_proto_slow)
            }
        }
        let made_func = ctor.map_or(crate::heap::NO_MADE_FUNC, |ctor| ctor.func);
        let heap = &mut cx.vm.heap;
        let proto_val = r!(proto);
        let (root, capacity) = if callee == crate::load::NO_CALLEE && proto_val == Val::NULL {
            (crate::shape::ROOT, 0)
        } else {
            let root = heap.instance_root(proto_val);
            // A constructor without a `prototype` that is an object: `Proxy`.
            let Some(root) = root.or_else(|| heap.instance_root(heap.instance_proto(proto_val))) else {
                slow!(op_new_object_proto_slow)
            };
            (root, heap.shapes.widest(root))
        };
        let Some(object) = heap.try_new_object_with(root, capacity, made_func) else {
            slow!(op_new_object_proto_slow)
        };
        w!(dst, object);
        if let Some(ctor) = ctor {
            // `new`, its call and its result at once, for a constructor that only stores
            // its parameters: no frame. The other two instructions are on `fused`'s word.
            if fused
                && !cx.vm.heap.due()
                && let Some(result) = frameless_init(cx, pc, object, ctor)
                && let Some(Insn::ConstructResult { dst: made, .. }) = cx.program.code.get(pc + 2).map(|insn| insn.get())
            {
                w!(result, Val::UNDEFINED);
                w!(made, object);
                next!(pc + 3)
            }
            if fused && !cx.vm.heap.due() {
                slow!(op_new_enter)
            }
            cx.vm.heap.constructing = Some((object, r!(callee)));
            cx.vm.heap.construct_call = true;
        }
        if cx.vm.heap.due() {
            slow!(op_collect_slow)
        }
        next!(pc + 1)
    }

    ConstructResult { dst, value, obj } => fn op_construct_result(code, pc, cx) {
        check!(dst, value, obj);
        cx.vm.heap.constructing = None;
        cx.vm.heap.construct_call = false;
        let result = match r!(value).unpack() {
            V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_) => r!(value),
            _ => r!(obj),
        };
        w!(dst, result);
        next!(pc + 1)
    }

    /// A method the site's cache finds, called lately. Anything else goes on out of line.
    CallMethod { dst, args } => fn op_call_method(code, pc, cx) {
        check!(dst);
        // `[site, len, slots...]`
        let Some(&site) = cx.program.operands.get(args as usize) else { slow!(op_call_method_slow) };
        let Some(&s) = cx.vm.sites.get(site as usize) else { slow!(op_call_method_slow) };
        let target = r!(s.obj);
        let Some(callee) = cx.vm.heap.value_cached(target, s.ic) else { slow!(op_call_method_other) };
        call_known!(callee, target, args + 1, dst);
        if cx.vm.current_realm == Val::UNDEFINED
            && let Some(leaf) = cx.vm.heap.targets.built_in(callee)
        {
            spend!();
            cx.call = Call { callee, this: target, args: args + 1, dst, left: false };
            cx.leaf = leaf;
            slow!(op_call_leaf)
        }
        slow!(op_call_method_other)
    }
}
