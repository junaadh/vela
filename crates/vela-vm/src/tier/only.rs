//! A program that runs without the interpreter's dispatch loop ([When::Only]).
//!
//! [Vm::run_only] goes from one function's code to the next: where code comes back, it does what
//! follows by a method that is called for that, and goes on in code. Each of them gives a [Did].
//! With [Did::Not] the dispatch loop does it, which is counted, or ends the process when that is
//! asked for.
//!
//! What all of them have to keep to:
//! - `limits`, `host` and `program` are those of the run, and `steps` what it has left of its own.
//! - The frame is `at.base..at.top` of `Vm::regs`, and what called it is in `Vm::frames`, as the
//!   interpreter has them. Both may be other ones afterwards, and `regs` may have moved: the
//!   answer says where to go on, and nothing else is taken from before.
//! - For [Did::Not] nothing was done: neither registers, frames, the heap nor `steps` changed.

#![cfg_attr(not(feature = "threaded"), allow(dead_code))]

use super::*;
use crate::{Host, Limits, RunError};

/// What the dispatch loop was needed for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Why {
    /// Taking more steps.
    Steps,
    Collection,
    /// An instruction that code left.
    Instruction,
    /// Finding what catches an error.
    Error,
    /// Nothing: there is no machine code from the instruction on, which was done by itself.
    Alone,
}

/// How often, by the instruction it was at, of which one is kept for its name.
#[derive(Default)]
pub(super) struct Falls(FastMap<(Why, u8), (Insn, u64)>);

/// The name of an instruction.
fn name(insn: Insn) -> String {
    let text = format!("{insn:?}");
    text.split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default().to_string()
}

/// An instruction, and the frame it is run in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub pc: usize,
    pub base: usize,
    pub top: usize,
}

/// What came of something that compiled code left to others.
pub(crate) enum Did {
    /// It is done, and the run goes on there: in code when there is some.
    At(Place),
    /// It failed with this at `Vm::fault_pc`, and no `catch` was looked for.
    Fails(RunError),
    /// The run is over. An error is as [Vm::catch] gives it, and is caught nowhere in this run.
    Ends(Result<Val, RunError>),
    /// Not handled, and nothing was done: it is the dispatch loop's.
    Not,
}

impl Vm {
    /// Whether the program runs without the dispatch loop, as far as it can.
    #[inline(always)]
    pub(crate) fn runs_only(&self) -> bool {
        self.tier.as_ref().is_some_and(|tier| tier.when.is_only())
    }

    /// Runs from `pc` of the frame `base..top` in compiled code, and does what that leaves to others,
    /// until the run is over, or something is the dispatch loop's: then both are the frame for that.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_only(&mut self, program: &Program, host: &dyn Host, limits: &Limits, pc: usize, base: &mut usize, top: &mut usize, steps: &mut u64) -> Option<Out> {
        let mut at = Place { pc, base: *base, top: *top };
        // Whether the function may be one not seen yet, and whether its code left at this
        // instruction, which is then done by itself.
        let (mut look, mut left) = (true, false);
        loop {
            let (mut why, mut did, mut out);
            if self.heap.due() {
                (why, did, out) = (Why::Collection, self.collect_here(program, limits, at), Out::Due(at.pc));
            } else if let Some(error) = look.then(|| self.code_here(program, at.pc).err()).flatten() {
                self.fault_pc = at.pc;
                (why, did, out) = (Why::Error, Did::Fails(error), Out::Failed(at.pc));
            } else {
                look = false;
                // One that runs again with what it called JavaScript for is not begun in code.
                let again = self.runs_again(at.base, at.pc);
                let ran = if left || again { None } else { self.run_native(program, limits, at.pc, &mut at.base, &mut at.top, steps) };
                if ran.is_none() && !left && !again {
                    self.count(program, Why::Alone, at.pc);
                }
                match ran {
                    Some(Out::At(to)) => {
                        at.pc = to;
                        (look, left) = (true, true);
                        continue;
                    }
                    // A collection, or there is no code to go on with: both are looked at again.
                    Some(Out::Due(to)) => {
                        at.pc = to;
                        look = true;
                        continue;
                    }
                    Some(Out::NoSteps { from, to }) => {
                        at.pc = to;
                        (why, did, out) = (Why::Steps, self.refuel_here(program, host, limits, from, at, steps), Out::NoSteps { from, to });
                    }
                    Some(Out::Failed(failed)) => {
                        (at.pc, self.fault_pc) = (failed, failed);
                        (why, did, out) = (Why::Error, self.fails_here(program, host, limits, at, steps), Out::Failed(failed));
                    }
                    // `run_native` looked for who resumed the stack: there is nobody.
                    Some(Out::Last(value)) => return Some(Out::Ended(value)),
                    Some(ended @ (Out::Alone(_) | Out::Ended(_) | Out::Uncaught)) => return Some(ended),
                    Some(Out::Here) | None => {
                        did = self.goes_deeper(program, host, limits, at, steps);
                        if matches!(did, Did::Not) {
                            did = self.between(program, host, limits, at, steps);
                        }
                        if matches!(did, Did::Not) {
                            did = self.one_instruction(program, host, limits, at, steps);
                        }
                        // Only its own handler knows how one that runs again goes on.
                        (why, out) = (Why::Instruction, if again { Out::At(at.pc) } else { Out::Alone(at.pc) });
                    }
                }
            }
            while let Did::Fails(error) = did {
                self.heap.failed = Some(error);
                at.pc = self.fault_pc;
                (why, out) = (Why::Error, Out::Failed(at.pc));
                did = self.fails_here(program, host, limits, at, steps);
            }
            match did {
                Did::At(next) => {
                    // A frame on another stack may have the same base.
                    look |= why != Why::Instruction || next.base != at.base || next.pc != at.pc + 1;
                    // After a collection the instruction is the same, and still not for code.
                    left &= why == Why::Collection;
                    at = next;
                }
                Did::Ends(outcome) => {
                    (*base, *top) = (at.base, at.top);
                    return Some(match outcome {
                        Ok(value) => Out::Ended(value),
                        Err(error) => {
                            self.heap.failed = Some(error);
                            Out::Uncaught
                        }
                    });
                }
                Did::Fails(_) | Did::Not => {
                    (*base, *top) = (at.base, at.top);
                    self.falls(program, why, at.pc);
                    return Some(out);
                }
            }
        }
    }

    /// Counts that the dispatch loop goes on at `pc`, or with `strict` ends the process.
    #[cold]
    #[inline(never)]
    fn falls(&mut self, program: &Program, why: Why, pc: usize) {
        if self.tier.as_ref().is_some_and(|tier| tier.when == (When::Only { strict: true })) {
            let insn = program.known(pc);
            let place = program.traced(pc).and_then(|(_, frame)| frame);
            let place = place.map_or_else(|| format!("instruction {pc}"), |frame| format!("{} ({}:{}:{})", frame.function, frame.file, frame.line, frame.column));
            eprintln!("vela: the interpreter is needed for {} at {place}, which has no machine code to go on with: {why:?}", name(insn));
            std::process::exit(70);
        }
        self.count(program, why, pc);
    }

    fn count(&mut self, program: &Program, why: Why, pc: usize) {
        let Some(tier) = &mut self.tier else { return };
        let insn = program.known(pc);
        tier.falls.0.entry((why, insn.tag())).or_insert((insn, 0)).1 += 1;
    }

    /// With [When::Only], how often the dispatch loop was needed, by reason and instruction: the most
    /// first.
    pub fn left_to_loop(&self) -> Vec<(u64, String)> {
        self.counted(|why| why != Why::Alone)
    }

    /// How often each instruction was done by itself, as no machine code goes on at it.
    pub fn done_alone(&self) -> Vec<(u64, String)> {
        self.counted(|why| why == Why::Alone)
    }

    fn counted(&self, which: impl Fn(Why) -> bool) -> Vec<(u64, String)> {
        let falls = self.tier.iter().flat_map(|tier| &tier.falls.0).filter(|&(&(why, _), _)| which(why));
        let mut all: Vec<_> = falls.map(|(&(why, _), &(insn, count))| (count, format!("{why:?} {}", name(insn)))).collect();
        all.sort_unstable_by(|a, b| b.cmp(a));
        all
    }
}
