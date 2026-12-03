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

/// Jump to the handler of the instruction at pc
macro_rules! next {
    ($code:expr, $pc:expr, $regs:expr, $len:expr, $cx:expr) => {{
        let pc: usize = $pc;
        let tag = $code[pc].tag();
        become TABLE[tag as usize]($code, pc, $regs, $len, $cx)
    }};
}

/// Continue at `target`. A backward jump spends one step.
macro_rules! jump {
    ($code:expr, $pc:expr, $target:expr, $regs:expr, $len:expr, $cx:expr) => {{
        let target = $target as usize;
        if target <= $pc {
            match $cx.steps.checked_sub(1) {
                Some(left) => $cx.steps = left,
                None => return out_of_steps($cx),
            }
        }
        next!($code, target, $regs, $len, $cx)
    }};
}

/// A handler for `dst = f(a, b)` on two numbers: checks the three registers,
/// reads two `Num`s, writes the result, continues with the next instruction.
macro_rules! num_binary {
    ($name:ident, $variant:ident, |$x:ident, $y:ident| $result:expr) => {
        extern "rust-preserve-none" fn $name(
            code: &[Insn],
            pc: usize,
            regs: *mut Val,
            len: usize,
            cx: &mut Cx<'_>,
        ) {
            let Insn::$variant { dst, a, b } = code[pc] else {
                unreachable!("TABLE sent a non-{} here", stringify!($variant))
            };
            let (dst, a, b) = (dst as usize, a as usize, b as usize);
            if dst >= len || a >= len || b >= len {
                return out_of_frame(cx);
            }
            // SAFETY: `regs` points at a frame of `len` registers; a, b < len was checked above.
            let (Val::Num($x), Val::Num($y)) = (unsafe { (*regs.add(a), *regs.add(b)) }) else {
                cx.outcome = Some(Err(crate::type_violation()));
                return;
            };
            // SAFETY: as above, dst < len.
            unsafe { *regs.add(dst) = $result };
            next!(code, pc + 1, regs, len, cx)
        }
    };
}

num_binary!(op_add_num, AddNum, |x, y| Val::Num(x + y));
num_binary!(op_sub_num, SubNum, |x, y| Val::Num(x - y));
num_binary!(op_mul_num, MulNum, |x, y| Val::Num(x * y));
num_binary!(op_div_num, DivNum, |x, y| Val::Num(x / y));
num_binary!(op_less_num, LessNum, |x, y| Val::Bool(x < y));

/// JavaScript `+` on any two values. Two numbers are added inline; everything else
/// goes to `add_slow`.
extern "rust-preserve-none" fn op_add(
    code: &[Insn],
    pc: usize,
    regs: *mut Val,
    len: usize,
    cx: &mut Cx<'_>,
) {
    let Insn::Add { dst, a, b } = code[pc] else {
        unreachable!("TABLE sent a non-Add here")
    };
    let (dst, a, b) = (dst as usize, a as usize, b as usize);
    if dst >= len || a >= len || b >= len {
        return out_of_frame(cx);
    }

    // SAFETY: `regs` points at a frame of `len` registers; a, b < len was checked above.
    let (x, y) = unsafe { (*regs.add(a), *regs.add(b)) };

    let result = match (x, y) {
        (Val::Num(x), Val::Num(y)) => Val::Num(x + y),
        _ => match add_slow(cx, x, y) {
            Ok(value) => value,
            Err(error) => {
                cx.outcome = Some(Err(error));
                return;
            }
        },
    };

    // SAFETY: as above, dst < len. `add_slow` touches `vm.heap`, never `vm.regs`,
    // so `regs` still points at this frame.
    unsafe { *regs.add(dst) = result };
    next!(code, pc + 1, regs, len, cx)
}

extern "rust-preserve-none" fn fallback(
    code: &[Insn],
    pc: usize,
    _regs: *mut Val,
    _lens: usize,
    cx: &mut Cx<'_>,
) {
    let exit = cx.vm.run_from::<_, false, true>(
        cx.program, cx.host, cx.limits, pc, cx.base, cx.top, cx.steps,
    );

    match exit {
        Err(error) => cx.outcome = Some(Err(error)),
        Ok(Exit::Return(value)) => cx.outcome = Some(Ok(value)),
        Ok(Exit::Handback {
            pc,
            base,
            top,
            steps,
        }) => {
            cx.base = base;
            cx.top = top;
            cx.steps = steps;
            let (regs, len) = frame(cx);
            next!(code, pc, regs, len, cx)
        }
    }
}

extern "rust-preserve-none" fn op_jnl_num(
    code: &[Insn],
    pc: usize,
    regs: *mut Val,
    len: usize,
    cx: &mut Cx<'_>,
) {
    let Insn::JumpIfNotLessNum { a, b, target } = code[pc] else {
        unreachable!("TABLE sent a non-JumpIfNotLessNum here")
    };
    let (a, b) = (a as usize, b as usize);

    if a >= len || b >= len {
        return out_of_frame(cx);
    }

    // SAFETY: `regs` points at a frame of `len` registers inside `vm.regs`, and
    // a, b < len was checked above
    let (x, y) = unsafe { (*regs.add(a), *regs.add(b)) };

    let (Val::Num(x), Val::Num(y)) = (x, y) else {
        cx.outcome = Some(Err(crate::type_violation()));
        return;
    };

    if x.partial_cmp(&y) != Some(std::cmp::Ordering::Less) {
        jump!(code, pc, target, regs, len, cx)
    } else {
        next!(code, pc + 1, regs, len, cx)
    }
}

extern "rust-preserve-none" fn op_jump(
    code: &[Insn],
    pc: usize,
    regs: *mut Val,
    len: usize,
    cx: &mut Cx<'_>,
) {
    let Insn::Jump { target } = code[pc] else {
        unreachable!("TABLE sent a non-Jump here")
    };
    jump!(code, pc, target, regs, len, cx)
}

extern "rust-preserve-none" fn op_guard_one(
    code: &[Insn],
    pc: usize,
    regs: *mut Val,
    len: usize,
    cx: &mut Cx<'_>,
) {
    let Insn::GuardOne {
        ty,
        val,
        on_match,
        on_other,
    } = code[pc]
    else {
        unreachable!("TABLE sent a non-GuardOne here")
    };

    let (val, on_match, on_other) = (val as usize, on_match as usize, on_other as usize);
    if val >= len {
        return out_of_frame(cx);
    }

    // SAFETY: `regs` points at a frame of `len` registers, and val < len was checked above
    let v = unsafe { *regs.add(val) };

    let matched = matches!(
        (v, ty),
        (_, Type::Value)
            | (Val::Num(_), Type::Number)
            | (Val::Str(_), Type::String)
            | (Val::Bool(_), Type::Boolean)
    );

    jump!(
        code,
        pc,
        if matched { on_match } else { on_other },
        regs,
        len,
        cx
    )
}

extern "rust-preserve-none" fn op_num(
    code: &[Insn],
    pc: usize,
    regs: *mut Val,
    len: usize,
    cx: &mut Cx<'_>,
) {
    let Insn::Num { dst, value } = code[pc] else {
        unreachable!("TABLE sent a non-Num here")
    };

    let dst = dst as usize;
    if dst >= len {
        return out_of_frame(cx);
    }

    // SAFETY: `regs` points at a frame of `len` registers, and dst < len was checked above
    unsafe { *regs.add(dst) = Val::Num(value) };

    next!(code, pc + 1, regs, len, cx)
}

extern "rust-preserve-none" fn op_move(
    code: &[Insn],
    pc: usize,
    regs: *mut Val,
    len: usize,
    cx: &mut Cx<'_>,
) {
    let Insn::Move { dst, src } = code[pc] else {
        unreachable!("TABLE sent a non-Move here")
    };

    let (dst, src) = (dst as usize, src as usize);
    if dst >= len || src >= len {
        return out_of_frame(cx);
    }

    // SAFETY: `regs` points at a frame of `len` registers, and dst, src < len was checked above
    unsafe { *regs.add(dst) = *regs.add(src) };

    next!(code, pc + 1, regs, len, cx)
}

extern "rust-preserve-none" fn op_call(
    code: &[Insn],
    pc: usize,
    _regs: *mut Val,
    _len: usize,
    cx: &mut Cx<'_>,
) {
    let Insn::Call { dst, func, args } = code[pc] else {
        unreachable!("TABLE sent a non-Call here")
    };

    match cx.steps.checked_sub(1) {
        Some(left) => cx.steps = left,
        None => return out_of_steps(cx),
    }

    // 2. Push the callee's frame. `pc + 1` is where its `return` comes back to.
    let entered = cx.vm.enter(
        cx.program,
        func,
        None,
        args,
        cx.base,
        cx.top,
        pc + 1,
        dst,
        &cx.limits,
    );
    let (base, top, entry) = match entered {
        Ok(frame) => frame,
        Err(error) => {
            cx.outcome = Some(Err(error));
            return;
        }
    };

    // 3. Switch to the callee's frame, from scratch: `enter` may have moved `vm.regs`.
    cx.base = base;
    cx.top = top;
    let (regs, len) = frame(cx);
    next!(code, entry, regs, len, cx)
}

extern "rust-preserve-none" fn op_return(
    code: &[Insn],
    pc: usize,
    regs: *mut Val,
    len: usize,
    cx: &mut Cx<'_>,
) {
    let Insn::Return { src } = code[pc] else {
        unreachable!("TABLE sent a non-Return here")
    };

    let src = src as usize;
    if src >= len {
        return out_of_frame(cx);
    }

    // SAFETY: src < len was checked above.
    let value = unsafe { *regs.add(src) };

    let Some(caller) = cx.vm.frames.pop() else {
        cx.outcome = Some(Ok(value));
        return;
    };

    cx.base = caller.base as usize;
    cx.top = caller.top as usize;
    let (regs, len) = frame(cx);

    let dst = caller.dst as usize;
    if dst >= len {
        return out_of_frame(cx);
    }

    // SAFETY: dst < len was checked just above.
    unsafe { *regs.add(dst) = value };

    next!(code, caller.ret_pc as usize, regs, len, cx)
}
