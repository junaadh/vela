//! What ends the straight way of compiled code: an instruction that failed, and a stack that is
//! full. For a run without the dispatch loop ([super::only]), and for all code where the thread's
//! own stack ends.

#![cfg_attr(not(feature = "threaded"), allow(dead_code))]

use super::functions::{CALLS_OF_ONE, ROOM};
use super::only::{Did, Place};
use super::*;
use crate::{Host, Limits, NEST_STACK, RunError};

/// The most of the thread's stack that the calls of one [Vm::run_native] take. When code leaves for
/// that, it goes on from the run's own place on the stack, so this bounds no recursion; it
/// leaves enough for many runs inside one another.
const MOST: usize = 256 << 10;
/// What a function's code may have on the thread's stack at most: none that needs more is made.
pub const LARGEST: usize = 64 << 10;
/// What code leaves free where it calls no deeper: what a call into JavaScript from a helper asks for,
/// and the code and the helper that are entered last.
const FREE: usize = NEST_STACK + 2 * LARGEST;
/// With less than this nothing is entered.
const LAST: usize = 2 * LARGEST;
/// How much is taken to be there when the system does not tell.
const UNKNOWN: usize = 128 << 10;

/// The address on the thread's stack from which on code calls no code; `None`: there is too little
/// left to enter any.
#[inline]
pub(super) fn lowest() -> Option<u64> {
    let room = match vela_sys::stack::remaining() {
        Some(left) if left < LAST => return None,
        Some(left) => left.saturating_sub(FREE).min(MOST),
        None => UNKNOWN,
    };
    Some(vela_sys::stack::here().saturating_sub(room) as u64)
}

/// Whether `insn` calls something.
fn calls(insn: Insn) -> bool {
    matches!(
        insn,
        Insn::Call { .. }
            | Insn::CallValue { .. }
            | Insn::CallThis { .. }
            | Insn::CallMethod { .. }
            | Insn::CallSpread { .. }
            | Insn::CallMethodSpread { .. }
            | Insn::HostCall { .. }
            | Insn::ArmSuper {}
            | Insn::NewObjectProto { .. }
    )
}

impl Vm {
    /// The instruction at `at`, which is `Vm::fault_pc` too, failed with `Heap::failed`: takes the
    /// error from there and goes on at what catches it, or ends the run with it. Also a
    /// `throw` that was not done. With [Did::Not] there is no error.
    #[cold]
    #[inline(never)]
    pub(crate) fn fails_here(&mut self, program: &Program, _: &dyn Host, limits: &Limits, at: Place, _: &mut u64) -> Did {
        self.fault_pc = at.pc;
        let on = |(pc, base, top)| Did::At(Place { pc, base, top });
        let error = match self.heap.failed.take() {
            Some(error) => error,
            None => {
                let Some(Insn::Throw { src }) = program.insn(at.pc) else { return Did::Not };
                match self.throw_value(program, self.regs[at.base + src as usize], *limits) {
                    Ok(next) => return on(next),
                    // Nothing catches it, and [Vm::catch] says where it was thrown.
                    Err(error) => error,
                }
            }
        };
        // It goes through `finally`s and out of generators and async functions, and does what
        // is no error: the call of a getter, or a write that sloppy code ignores.
        match self.catch(program, error, limits) {
            Ok(next) => on(next),
            Err(error) => Did::Ends(Err(error)),
        }
    }

    /// Asked first of every instruction that code left at, before [Vm::one_instruction]: when there
    /// was no room for a call (registers, or records in `Vm::frames`), makes it, and goes on there.
    /// [Did::Not] when there is room. That of the thread's stack is there again once the code left;
    /// a call with next to none of it left is the RangeError that too deep a recursion is.
    ///
    /// [Limits::call_depth] is for the call to look at: a built-in is called at any depth.
    pub(crate) fn goes_deeper(&mut self, program: &Program, _: &dyn Host, _: &Limits, at: Place, _: &mut u64) -> Did {
        if vela_sys::stack::remaining().is_some_and(|left| left < LAST) && program.insn(at.pc).is_some_and(calls) {
            self.fault_pc = at.pc;
            return Did::Fails(RunError::CallLimit);
        }
        if self.regs.len() >= at.top + ROOM && self.frames.capacity() >= self.frames.len() + CALLS_OF_ONE {
            return Did::Not;
        }
        self.reserve(at.top + ROOM);
        self.frames.reserve(CALLS_OF_ONE);
        Did::At(at)
    }
}
