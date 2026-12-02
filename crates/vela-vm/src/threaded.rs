//! Tail-call threaded interpreter: one handler per instruction, each ending by
//! jumping (`become`) straight into the next instruction's handler.

use crate::{Host, Limits, Program, RunError, Vm, load::Insn, value::Val};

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

extern "rust-preserve-none" fn fallback(
    _code: &[Insn],
    pc: usize,
    _regs: *mut Val,
    _lens: usize,
    cx: &mut Cx<'_>,
) {
    let result = cx.vm.run_from::<_, false>(
        cx.program, cx.host, cx.limits, pc, cx.base, cx.top, cx.steps,
    );
    cx.outcome = Some(result);
}

/// Handler for each instruction tag. Every slot starts as `fallback`; real
/// handlers replace their own slot as they are written
static TABLE: [Handler; 256] = {
    let table = [fallback as Handler; 256];
    table
};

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
