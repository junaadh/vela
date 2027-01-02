//! New steps and collections for compiled code.
//!
//! Code of a program that runs without the dispatch loop ([super::When::Only]) asks a helper for
//! both where it needs them, and stays in code: [refuel] and [collect]. What a helper cannot do from there,
//! the code leaves for, as in every other program, and the `Vm` does it between two entries of
//! code: [Vm::refuel_here] and [Vm::collect_here].

use super::Context;
use super::functions::{frame_of, made, vm};
use super::only::{Did, Place};
use crate::value::Val;
use crate::{Host, Limits, Program, RunError, Vm};

impl Vm {
    /// Takes new steps before the instruction at `Vm::fault_pc`, one of which is spent, and has the
    /// host do what it was asked for. The frame ends at `top`; the registers may have moved.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) fn take_steps(&mut self, host: &dyn Host, program: &Program, limits: &Limits, top: usize, steps: &mut u64) -> Result<(), RunError> {
        *steps = self.refuel(&host)?;
        if host.asked() {
            self.attend(program, host, *limits, top)?;
        }
        Ok(())
    }

    /// The jump at `from` to `at` found no step left: takes more, and has the host do what it was
    /// asked for, as the interpreter's `op_refuel_jump`. No loop gets code of its own, as its
    /// function has code.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn refuel_here(&mut self, program: &Program, host: &dyn Host, limits: &Limits, from: usize, at: Place, steps: &mut u64) -> Did {
        self.fault_pc = from;
        if let Err(error) = self.take_steps(host, program, limits, at.top, steps) {
            return Did::Fails(error);
        }
        self.warm_functions(program, at.pc, at.base, *steps);
        Did::At(at)
    }

    /// A collection is due before the instruction at `at`: every value in use is in a register.
    /// Generators that code was visiting have their stacks back already ([Vm::run_native]), so what
    /// they interrupted is among the roots.
    pub(crate) fn collect_here(&mut self, program: &Program, limits: &Limits, at: Place) -> Did {
        self.fault_pc = at.pc;
        // What [collect] failed with, before the code left.
        if let Some(error) = self.heap.failed.take() {
            return Did::Fails(error);
        }
        if self.heap.due()
            && let Err(error) = self.collect_heap(program.pool(), at.top, limits.heap_bytes)
        {
            return Did::Fails(error);
        }
        Did::At(at)
    }
}

/// More steps, when there are none: 0 when the code has to leave for them, as it does in all other
/// programs, where the interpreter then sees what the time goes into. One is spent already,
/// unless the first says 1: then it is still to be.
///
/// What the host was asked for may run JavaScript and move the registers under the code, and an
/// interrupt or the limit ends the run: both are found again by [Vm::take_steps].
///
/// A loop of the second compiler's code stays in it in every program, as it has no way back in
/// once it left: it gives the instruction it is at and its frame, where the others give `unspent`
/// again.
pub(super) extern "C" fn refuel(context: *mut Context, unspent: u64, at: u64, frame: u64) -> u64 {
    let looped = frame != unspent;
    // SAFETY: compiled code passes on its context, and nothing else has the `Vm` while it runs.
    let (context, vm) = unsafe { (&mut *context, &mut *(*context).vm.cast::<Vm>()) };
    let Some(running) = vm.active_host.filter(|_| looped || vm.runs_only()) else { return 0 };
    // SAFETY: the host outlives the run it is the host of.
    let host = unsafe { &*running };
    if host.asked() {
        return 0;
    }
    let Ok(left) = vm.refuel(&host) else { return 0 };
    context.steps = left + unspent;
    // Where the time goes is looked at here as where the interpreter takes steps.
    if looped && !vm.runs_only() {
        // SAFETY: as above.
        let program = unsafe { &*context.program.cast::<Program>() };
        // SAFETY: the context is the running code's own, and `at` an instruction of it.
        if let Some(vm) = unsafe { super::functions::vm(context, at) } {
            let base = (frame - context.regs as u64) as usize / size_of::<Val>();
            vm.warm_functions(program, at as u32 as usize, base, context.steps);
            // Code that was put in place meanwhile is beside what runs, which is kept as long as
            // the program. What was looked at for it may have allocated.
            // SAFETY: the context is the running code's own.
            unsafe { super::functions::made(context, &mut vm.heap) };
        }
    }
    1
}

/// Collects before the instruction `at` of the code's own frame, where every value in use is in the
/// registers: 0 when it is done, or the code has to leave as [super::left::DUE]. Nothing that a
/// collection keeps moves, but for what [made] tells the code of.
///
/// While generators run on stacks that the `Vm` does not have, not all roots can be told.
pub(super) extern "C" fn collect(context: *mut Context, at: u64, frame: u64, _: u64) -> u64 {
    // SAFETY: as in `refuel`.
    let (stays, program, limits) = unsafe {
        let vm = &*(*context).vm.cast::<Vm>();
        // Another realm is not for code, and where what it reads moved (see [after_javascript]), it
        // has the frame where that was.
        (vm.runs_only() && !vm.realms && (*context).moved.is_null(), &*(*context).program.cast::<Program>(), &*(*context).limits.cast::<Limits>())
    };
    if !stays {
        return 1;
    }
    // SAFETY: as in `refuel`.
    let Some(vm) = (unsafe { vm(context, at) }) else { return 1 };
    // SAFETY: as in `refuel`.
    let base = (frame - unsafe { (*context).regs } as u64) as usize / size_of::<Val>();
    let pc = at as u32 as usize;
    let at = Place { pc, base, top: base + frame_of(program, at) };
    if let Did::Fails(error) = vm.collect_here(program, limits, at) {
        vm.heap.failed = Some(error);
        return 1;
    }
    // SAFETY: the context is the running code's own.
    unsafe { made(context, &mut vm.heap) };
    0
}
