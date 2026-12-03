//! Tail-call threaded interpreter: one handler per instruction, each ending by
//! jumping (`become`) straight into the next instruction's handler.

use vela_ir::Type;

use crate::{Exit, Host, Limits, Program, RunError, Vm, load::Insn, value::Val};

pub(crate) type Handler = for<'c, 'x, 'a> extern "rust-preserve-none" fn(
    &'c [Insn],     // code,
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
    /// Set by whichever handler ends the run: a final `Return`, or an error.
    pub outcome: Option<Result<Val, RunError>>,
}

/// Each handler, listed once. Builds `TABLE` (who runs each tag) and `THREADED` (which
/// tags have a real handler, so the `match` loop knows when to hand control back).
macro_rules! handlers {
    ($($insn:expr => $handler:ident),* $(,)?) => {
        static TABLE: [Handler; 256] = {
            let mut table = [fallback as Handler; 256];
            $( table[$insn.tag() as usize] = $handler; )*
            table
        };
        pub(crate) static THREADED: [bool; 256] = {
            let mut threaded = [false; 256];
            $( threaded[$insn.tag() as usize] = true; )*
            threaded
        };
    };
}

handlers! {
    Insn::Num { dst: 0, value: 0.0 } => op_num,
    Insn::Move { dst: 0, src: 0 } => op_move,
    Insn::Add { dst: 0, a: 0, b: 0 } => op_add,
    Insn::AddNum { dst: 0, a: 0, b: 0 } => op_add_num,
    Insn::SubNum { dst: 0, a: 0, b: 0 } => op_sub_num,
    Insn::MulNum { dst: 0, a: 0, b: 0 } => op_mul_num,
    Insn::DivNum { dst: 0, a: 0, b: 0 } => op_div_num,
    Insn::LessNum { dst: 0, a: 0, b: 0 } => op_less_num,
    Insn::Call { dst: 0, func: 0, args: 0 } => op_call,
    Insn::Jump { target: 0 } => op_jump,
    Insn::JumpIfNotLessNum { a: 0, b: 0, target: 0 } => op_jnl_num,
    Insn::GuardOne { ty: Type::Value, val: 0, on_match: 0, on_other: 0 } => op_guard_one,
    Insn::Return { src: 0 } => op_return,
}

#[inline(always)]
pub(crate) fn run_threaded(
    vm: &mut Vm,
    program: &Program,
    func: u32,
    host: &dyn Host,
    limits: Limits,
) -> Result<Val, RunError> {
    let info = &program.funcs[func as usize];
    let pc = info.entry as usize;
    let len = info.frame as usize;
    let code = &program.code[..];
    let mut cx = Cx {
        vm,
        program,
        host,
        limits,
        base: 0,
        top: len,
        steps: limits.steps,
        outcome: None,
    };
    // Taken after `cx` exists, from the `Vm` that `cx` now holds.
    let regs = cx.vm.regs.as_mut_ptr();
    TABLE[code[pc].tag() as usize](code, pc, regs, len, &mut cx);
    cx.outcome.expect("every run ends by setting an outcome")
}

/// A register outside the frame: only malformed bytecode gets here.
#[cold]
fn out_of_frame(cx: &mut Cx<'_>) {
    cx.outcome = Some(Err(RunError::InvalidOperation(
        "register outside the frame",
    )));
}

/// The step budget ran out: a loop ran too long
#[cold]
fn out_of_steps(cx: &mut Cx<'_>) {
    cx.outcome = Some(Err(RunError::StepLimit));
}

/// `a + b` when they are not both numbers: string concatenation if either is a
/// string, otherwise both converted to numbers (`true + 1`, `null + 1`).
/// Out of line, so `op_add` stays small for the number case. Not `#[cold]`: in
/// string-heavy code this is the hot path, but its copying costs far more than the call.
#[inline(never)]
fn add_slow(cx: &mut Cx<'_>, a: Val, b: Val) -> Result<Val, RunError> {
    let pool = &cx.program.pool[..];
    let heap = &mut cx.vm.heap;
    match (a, b) {
        (Val::Str(_), _) | (_, Val::Str(_)) => heap.concat(pool, a, b),
        _ => {
            let x = crate::value::to_number(pool, &heap.strings, a)?;
            let y = crate::value::to_number(pool, &heap.strings, b)?;
            Ok(Val::Num(x + y))
        }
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
/// - `jump!(target)`: the same, spending a step when the jump goes backwards.
/// - `spend!()`: spend one step, for calls and backward jumps.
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
        #[allow(unused_mut, unused_variables, unused_assignments, unused_macros)]
        extern "rust-preserve-none" fn $name(
            $code: &[Insn],
            $pc: usize,
            mut regs: *mut Val,
            mut len: usize,
            $cx: &mut Cx<'_>,
        ) {
            macro_rules! decode {
                ($d($d pattern:tt)*) => {
                    let $d($d pattern)* = $code[$pc] else {
                        unreachable!(concat!("TABLE sent the wrong instruction to ", stringify!($name)))
                    };
                };
            }
            macro_rules! check {
                ($d($d i:expr),+) => {
                    if false $d(| ($d i as usize >= len))+ {
                        return out_of_frame($cx);
                    }
                };
            }
            macro_rules! r {
                ($d i:expr) => {{
                    let i = $d i as usize;
                    if i >= len {
                        return out_of_frame($cx);
                    }
                    // SAFETY: `regs` points at the `len` registers of the current frame, and i < len.
                    unsafe { *regs.add(i) }
                }};
            }
            macro_rules! w {
                ($d i:expr, $d value:expr) => {{
                    let i = $d i as usize;
                    if i >= len {
                        return out_of_frame($cx);
                    }
                    let value: Val = $d value;
                    // SAFETY: as in `r!`.
                    unsafe { *regs.add(i) = value }
                }};
            }
            macro_rules! fail {
                ($d error:expr) => {{
                    $cx.outcome = Some(Err($d error));
                    return;
                }};
            }
            macro_rules! spend {
                () => {
                    match $cx.steps.checked_sub(1) {
                        Some(left) => $cx.steps = left,
                        None => return out_of_steps($cx),
                    }
                };
            }
            macro_rules! refresh {
                () => {
                    (regs, len) = frame($cx)
                };
            }
            macro_rules! next {
                ($d to:expr) => {{
                    let to: usize = $d to;
                    let tag = $code[to].tag();
                    become TABLE[tag as usize]($code, to, regs, len, $cx)
                }};
            }
            macro_rules! jump {
                ($d target:expr) => {{
                    let target = $d target as usize;
                    if target <= $pc {
                        spend!();
                    }
                    next!(target)
                }};
            }
            $body
        }
    };
}

/// A handler for `dst = f(a, b)` on two numbers.
macro_rules! num_binary {
    ($name:ident, $variant:ident, |$x:ident, $y:ident| $result:expr) => {
        handler! {
            fn $name(code, pc, cx) {
                decode!(Insn::$variant { dst, a, b });
                check!(dst, a, b);
                let (Val::Num($x), Val::Num($y)) = (r!(a), r!(b)) else {
                    fail!(crate::type_violation())
                };
                w!(dst, $result);
                next!(pc + 1)
            }
        }
    };
}

num_binary!(op_add_num, AddNum, |x, y| Val::Num(x + y));
num_binary!(op_sub_num, SubNum, |x, y| Val::Num(x - y));
num_binary!(op_mul_num, MulNum, |x, y| Val::Num(x * y));
num_binary!(op_div_num, DivNum, |x, y| Val::Num(x / y));
num_binary!(op_less_num, LessNum, |x, y| Val::Bool(x < y));

handler! {
    /// Runs instructions without a handler in the `match` loop, until it reaches one
    /// that has a handler again.
    fn fallback(code, pc, cx) {
        let exit = cx.vm.run_from::<_, false, true>(
            cx.program, cx.host, cx.limits, pc, cx.base, cx.top, cx.steps,
        );
        match exit {
            Err(error) => fail!(error),
            Ok(Exit::Return(value)) => cx.outcome = Some(Ok(value)),
            Ok(Exit::Handback { pc, base, top, steps }) => {
                cx.base = base;
                cx.top = top;
                cx.steps = steps;
                refresh!();
                next!(pc)
            }
        }
    }
}

handler! {
    fn op_num(code, pc, cx) {
        decode!(Insn::Num { dst, value });
        w!(dst, Val::Num(value));
        next!(pc + 1)
    }
}

handler! {
    fn op_move(code, pc, cx) {
        decode!(Insn::Move { dst, src });
        check!(dst, src);
        w!(dst, r!(src));
        next!(pc + 1)
    }
}

handler! {
    /// JavaScript `+` on any two values. Two numbers are added inline; everything else
    /// goes to `add_slow`.
    fn op_add(code, pc, cx) {
        decode!(Insn::Add { dst, a, b });
        check!(dst, a, b);
        let result = match (r!(a), r!(b)) {
            (Val::Num(x), Val::Num(y)) => Val::Num(x + y),
            (x, y) => match add_slow(cx, x, y) {
                Ok(value) => value,
                Err(error) => fail!(error),
            },
        };
        // `add_slow` touches `vm.heap`, never `vm.regs`: the frame is where it was.
        w!(dst, result);
        next!(pc + 1)
    }
}

handler! {
    fn op_jnl_num(code, pc, cx) {
        decode!(Insn::JumpIfNotLessNum { a, b, target });
        check!(a, b);
        let (Val::Num(x), Val::Num(y)) = (r!(a), r!(b)) else {
            fail!(crate::type_violation())
        };
        // NaN is never less, so it takes the jump, like the match loop.
        if x.partial_cmp(&y) != Some(std::cmp::Ordering::Less) {
            jump!(target)
        } else {
            next!(pc + 1)
        }
    }
}

handler! {
    fn op_jump(code, pc, cx) {
        decode!(Insn::Jump { target });
        jump!(target)
    }
}

handler! {
    fn op_guard_one(code, pc, cx) {
        decode!(Insn::GuardOne { ty, val, on_match, on_other });
        let matched = matches!(
            (r!(val), ty),
            (_, Type::Value)
                | (Val::Num(_), Type::Number)
                | (Val::Str(_), Type::String)
                | (Val::Bool(_), Type::Boolean)
        );
        jump!(if matched { on_match } else { on_other })
    }
}

handler! {
    fn op_call(code, pc, cx) {
        decode!(Insn::Call { dst, func, args });
        // Recursion has to run out of steps the way a loop does.
        spend!();
        // Push the callee's frame. `pc + 1` is where its `return` comes back to.
        let entered = cx.vm.enter(
            cx.program, func, None, args, cx.base, cx.top, pc + 1, dst, &cx.limits,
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
    fn op_return(code, pc, cx) {
        decode!(Insn::Return { src });
        let value = r!(src);
        let Some(caller) = cx.vm.frames.pop() else {
            // The outermost function returned: the run is over.
            cx.outcome = Some(Ok(value));
            return;
        };
        // Back to the caller's frame. `w!` checks `dst` against the caller's registers.
        cx.base = caller.base as usize;
        cx.top = caller.top as usize;
        refresh!();
        w!(caller.dst, value);
        next!(caller.ret_pc as usize)
    }
}
