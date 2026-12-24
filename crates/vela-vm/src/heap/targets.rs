//! Functions a call entered lately, with all that entering them again needs: that a value is a
//! function of this program and its main realm, not a built-in with a way of its own, and
//! takes its arguments as they come was found out once.

use super::ClosureRec;
use crate::load::FuncInfo;
use crate::value::Val;

/// How to enter a function. 32 bytes, half a cache line.
#[derive(Clone, Copy)]
pub(crate) struct Target {
    /// The function itself, for one that reads its callee.
    pub callee: Val,
    /// Of the closure, for its frame; 0 for a function without captures.
    pub identity: u64,
    pub entry: u32,
    /// Where its captured cells are in `Heap::captured`.
    pub caps_start: u32,
    pub caps_len: u16,
    pub params: u16,
    /// See [FuncInfo::cleared].
    pub cleared: u16,
    pub frame: u16,
}

const _: () = assert!(size_of::<Target>() == 32);

impl Target {
    /// No call has this callee: a variable not set yet is an error to read.
    const NONE: Target = Target { callee: Val::UNINIT, identity: 0, entry: 0, caps_start: 0, caps_len: 0, params: 0, cleared: 0, frame: 0 };

    /// How to enter `callee`, the function `info` with what `rec` captured. `None` when a
    /// call has more to do: a rest parameter allocates, code left for later is made; or
    /// when it does not fit here.
    #[inline(always)]
    pub(crate) fn new(callee: Val, info: FuncInfo, rec: Option<ClosureRec>) -> Option<Target> {
        if info.rest || info.entry == FuncInfo::LATER {
            return None;
        }
        let small = |n: u32| u16::try_from(n).ok();
        let (identity, caps_start, caps_len) = rec.map_or((0, 0, 0), |rec| (rec.identity, rec.caps_start, rec.caps_len));
        Some(Target {
            callee,
            identity,
            entry: info.entry,
            caps_start,
            caps_len: small(caps_len)?,
            params: small(info.params)?,
            cleared: small(info.cleared)?,
            frame: small(info.frame)?,
        })
    }
}

const SLOTS: usize = 1024;

/// Those of one program at a time ([Targets::of]). Whatever may give a callee another
/// meaning forgets them all: a collection, a reset, a built-in's registration.
pub(crate) struct Targets {
    slots: Box<[Target; SLOTS]>,
    /// The address of the program they are of; 0 before any.
    program: usize,
}

impl Default for Targets {
    fn default() -> Self {
        Self { slots: Box::new([Target::NONE; SLOTS]), program: 0 }
    }
}

impl Targets {
    /// Functions are numbered as they are made, so neighbours go to different places.
    #[inline(always)]
    fn slot(callee: Val) -> usize {
        callee.low() as usize % SLOTS
    }

    #[inline(always)]
    pub(crate) fn find(&self, callee: Val) -> Option<Target> {
        let target = &self.slots[Self::slot(callee)];
        (target.callee == callee).then_some(*target)
    }

    #[inline(always)]
    pub(crate) fn remember(&mut self, target: Target) {
        self.slots[Self::slot(target.callee)] = target;
    }

    pub(crate) fn clear(&mut self) {
        self.slots.fill(Target::NONE);
    }

    /// From here on calls are made by the code of the program at `program`; gives the one
    /// before.
    #[inline(always)]
    pub(crate) fn of(&mut self, program: usize) -> usize {
        let before = std::mem::replace(&mut self.program, program);
        if before != program {
            self.clear();
        }
        before
    }
}
