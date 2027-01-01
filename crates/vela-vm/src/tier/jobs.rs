//! What runs between two functions: the trampoline that callbacks return to (`forEach` and its kin,
//! `new Promise(executor)`), and the moves from one stack to another (`await`, `yield`, resuming).
//! Each is done here as the interpreter's handler for it does, so that a driver of compiled code
//! goes from code to code without the interpreter's loop.
//!
//! The queue of jobs needs no more than that: `runMicrotasks` of the prelude is a function like
//! any other, asks `Heap::next_job` in place, and resumes what awaits with `Insn::Resume`.

use super::only::{Did, Place};
use crate::heap::direct::Each;
use crate::load::Insn;
use crate::value::Val;
use crate::{EachStep, Host, Limits, Program, RunError, Vm, YieldStep, each_reg};

impl Vm {
    /// Does the instruction at `at`, and those of the trampoline that follow from it, when it is
    /// of the trampoline, goes to another stack, or is the step of an async function. Asked before
    /// `Vm::one_instruction`; [Did::Not] for any other. It may collect, and run a function of
    /// another program to its end.
    pub(crate) fn between(&mut self, program: &Program, host: &dyn Host, limits: &Limits, mut at: Place, steps: &mut u64) -> Did {
        let mut first = true;
        loop {
            let done = match program.insn(at.pc) {
                Some(Insn::EachNext { kind }) => {
                    let Some(left) = steps.checked_sub(1) else {
                        // Once something was done, what runs goes on there, and comes here again.
                        return if first { self.refuel_here(program, host, limits, at.pc, at, steps) } else { Did::At(at) };
                    };
                    *steps = left;
                    self.fault_pc = at.pc;
                    self.each_step(program, host, limits, kind, at)
                }
                Some(Insn::PromiseDone { caught }) => {
                    self.fault_pc = at.pc;
                    Ok(match self.promise_done(at.base, caught) {
                        Some((pc, base, top)) => Did::At(Place { pc, base, top }),
                        None => Did::Ends(Ok(Val::UNDEFINED)),
                    })
                }
                Some(insn) if first => self.switch_stack(program, limits, insn, at),
                None if first => return Did::Not,
                _ => return Did::At(at),
            };
            match done {
                Ok(Did::At(to)) => at = to,
                Ok(done) => return done,
                Err(error) => return Did::Fails(error),
            }
            // What it gave is in its slot now.
            if let Err(error) = self.collect_due(program, limits, at.top) {
                return Did::Fails(error);
            }
            first = false;
        }
    }

    /// Collects when that is due, where every live value is below `top`.
    fn collect_due(&mut self, program: &Program, limits: &Limits, top: usize) -> Result<(), RunError> {
        if self.heap.due() { self.collect_heap(program.pool(), top, limits.heap_bytes) } else { Ok(()) }
    }

    /// The [Insn::EachNext] `kind` at `at`, whose frame is the loop's.
    fn each_step(&mut self, program: &Program, host: &dyn Host, limits: &Limits, kind: u16, at: Place) -> Result<Did, RunError> {
        let Place { pc, base, top } = at;
        let to = |(pc, base, top)| Did::At(Place { pc, base, top });
        // What a callback threw, for the loops that let go of something first.
        if kind == u16::MAX {
            return self.iter_catch(program, host, *limits, base).map(to);
        }
        if kind == u16::MAX - 1 {
            return self.group_catch(program, host, *limits, base).map(to);
        }
        self.collect_due(program, limits, top)?;
        #[cfg(feature = "threaded")]
        {
            let mut frame = (base, top);
            if let Some(pc) = crate::threaded::each_again(self, program, limits, &mut frame, kind, pc) {
                return Ok(Did::At(Place { pc, base: frame.0, top: frame.1 }));
            }
        }
        #[cfg(not(feature = "threaded"))]
        let _ = pc;
        let each = Each::ALL[kind as usize % Each::ALL.len()];
        let given = self.regs[base + each_reg::GIVEN];
        let step = self.each_next(program, host, *limits, each, base, Some(given));
        // The loop's own handler is not for what the loop throws itself.
        if each.guarded() && !matches!(step, Ok(EachStep::Call { .. })) {
            self.handlers.pop();
        }
        match step? {
            EachStep::Call { func, captures, argc } => {
                let (base, top, pc) = self.each_enter(program, limits, each, base, func, captures, argc)?;
                Ok(Did::At(Place { pc, base, top }))
            }
            // Returns from the loop's frame, as `return` does.
            EachStep::Done(value) => {
                let Some(caller) = self.frames.pop().or_else(|| self.leave_task()) else {
                    return Ok(Did::Ends(Ok(value)));
                };
                self.restore_realm();
                let (base, top) = (caller.base as usize, caller.top as usize);
                self.regs[base + caller.dst as usize] = value;
                Ok(Did::At(Place { pc: caller.ret_pc as usize, base, top }))
            }
        }
    }

    /// Does `insn`, the one at `at`, when it goes to another stack, or is the step of an async
    /// function, which may call the prelude's.
    pub(super) fn switch_stack(&mut self, program: &Program, limits: &Limits, insn: Insn, at: Place) -> Result<Did, RunError> {
        let Place { pc, base, top } = at;
        let after = Place { pc: pc + 1, base, top };
        let to = |(pc, base, top)| Did::At(Place { pc, base, top });
        if matches!(insn, Insn::Suspend { .. } | Insn::Yield { .. } | Insn::Resume { .. } | Insn::AsyncStep { .. }) {
            self.fault_pc = pc;
        }
        Ok(match insn {
            Insn::Suspend { dst, src } => {
                let value = self.regs[base + src as usize];
                self.suspend(program, value, dst, pc + 1, base, top)?.map_or(Did::Ends(Ok(value)), to)
            }
            Insn::Yield { dst, src } => {
                let value = self.regs[base + src as usize];
                match self.yield_step(program, value, dst, pc + 1, base, top)? {
                    YieldStep::Drained => Did::At(after),
                    YieldStep::Suspended(pc, base, top) => Did::At(Place { pc, base, top }),
                    YieldStep::Return(result) => Did::Ends(Ok(result)),
                }
            }
            Insn::Resume { dst, args } => to(self.resume_step(program, args, dst, pc + 1, base, top, limits)?),
            Insn::AsyncStep { dst, args } => match self.async_step(program, args, base)? {
                Some(value) => {
                    self.regs[base + dst as usize] = value;
                    Did::At(after)
                }
                None => {
                    let (base, top, pc) = self.enter_async_step(program, args, dst, pc + 1, base, top, limits)?;
                    Did::At(Place { pc, base, top })
                }
            },
            _ => Did::Not,
        })
    }
}
