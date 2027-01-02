//! Functions a call entered lately, with all that entering them again needs: that a value is a
//! function of this program and its main realm, not a built-in with a way of its own, and
//! takes its arguments as they come was found out once.

use std::cell::Cell;

use super::ClosureRec;
use super::direct::{Direct, Leaf};
use crate::tier::{Like, MATH};
use crate::load::{FuncInfo, Insn};
use crate::value::{DATA_KINDS, Val};
use super::buffers::ElementKind;

/// The [Like] that a built-in done by `direct` is.
pub(crate) fn like_of(direct: Direct) -> Option<Like> {
    use crate::native::id;
    Some(match direct {
        Direct::Math(id::SQRT) => Like::Sqrt,
        Direct::Math(id::ABS) => Like::Abs,
        Direct::Math(id::FLOOR) => Like::Floor,
        Direct::Math(id::CEIL) => Like::Ceil,
        Direct::Math(id::TRUNC) => Like::Trunc,
        Direct::MathOfNumbers(id::MIN) => Like::Min,
        Direct::MathOfNumbers(id::MAX) => Like::Max,
        Direct::ArrayIsArray => Like::IsArray,
        Direct::OfArray(crate::value::POP) => Like::Pop,
        Direct::CharCodeAt => Like::CharCodeAt,
        Direct::CodePointAt => Like::CodePointAt,
        Direct::Math(id::IMUL) => Like::Imul,
        Direct::Math(id::FROUND) => Like::Fround,
        Direct::DataViewGet(code) => Like::Get(ElementKind::from_code(code).filter(|kind| DATA_KINDS.contains(kind))?),
        Direct::DataViewSet(code) => Like::Set(ElementKind::from_code(code).filter(|kind| DATA_KINDS.contains(kind))?),
        Direct::Math(id::CLZ32) => Like::Clz32,
        Direct::Math(id::ROUND) => Like::Round,
        Direct::Math(id::SIGN) => Like::Sign,
        Direct::Math(id) => math(id)?,
        Direct::MathOfNumbers(id::HYPOT) => math(id::HYPOT)?,
        _ => return None,
    })
}

fn math(id: u32) -> Option<Like> {
    Some(Like::Math(MATH.iter().position(|&(of, _)| of == id)? as u8))
}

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
    pub caps_len: u8,
    /// Its last parameter says how many arguments there are ([FuncInfo::counting]).
    pub counting: bool,
    pub params: u8,
    /// One more than which captured variable the function returns, when it does nothing else:
    /// the call reads it itself ([Self::returned]). 0 for the rest.
    pub returns: u8,
    /// See [FuncInfo::cleared].
    pub cleared: u16,
    pub frame: u16,
}

const _: () = assert!(size_of::<Target>() == 32);

impl Target {
    /// No call has this callee: a variable not set yet is an error to read.
    const NONE: Target = Target { callee: Val::UNINIT, identity: 0, entry: 0, caps_start: 0, caps_len: 0, counting: false, params: 0, returns: 0, cleared: 0, frame: 0 };

    /// How to enter `callee`, the function `info` with what `rec` captured. `None` when a
    /// call has more to do: a rest parameter allocates, code left for later is made; or
    /// when it does not fit here; or when `code`, the program's, has not read it yet, so that
    /// nothing is known of what it does.
    #[inline(always)]
    pub(crate) fn new(callee: Val, info: FuncInfo, rec: Option<ClosureRec>, code: &[Cell<Insn>]) -> Option<Target> {
        if info.rest && !info.counting || info.entry == FuncInfo::LATER {
            return None;
        }
        let body = code.get(info.entry as usize..)?;
        let returns = match body.first()?.get().plain() {
            Insn::Undecoded {} => return None,
            Insn::GetCell { dst, slot } if matches!(body.get(1)?.get(), Insn::Return { src } if src == dst) => {
                // The captured cells are the first locals, after the parameters.
                u32::from(slot).checked_sub(info.params).filter(|&at| at < info.captures).map_or(0, |at| u8::try_from(at + 1).unwrap_or(0))
            }
            _ => 0,
        };
        let small = |n: u32| u16::try_from(n).ok();
        let (identity, caps_start, caps_len) = rec.map_or((0, 0, 0), |rec| (rec.identity, rec.caps_start, rec.caps_len));
        Some(Target {
            callee,
            identity,
            entry: info.entry,
            caps_start,
            caps_len: u8::try_from(caps_len).ok()?,
            counting: info.counting,
            params: u8::try_from(info.params).ok()?,
            returns,
            cleared: small(info.cleared)?,
            frame: small(info.frame)?,
        })
    }

    /// How many of its parameters take an argument.
    #[inline(always)]
    pub(crate) fn takes(&self) -> usize {
        usize::from(self.params) - usize::from(self.counting)
    }

    /// Tells the function, whose parameters are `params`, that it was given `count` arguments.
    #[inline(always)]
    pub(crate) fn count(&self, params: &mut [Val], count: usize) {
        if self.counting
            && let Some(last) = params.last_mut()
        {
            *last = Val::num_compact(count as f64);
        }
    }
}

pub(crate) const SLOTS: usize = 1024;
/// Of the built-ins: a program calls few of them often.
const BUILT_INS: usize = 128;

/// Those of one program at a time ([Targets::of]). Whatever may give a callee another
/// meaning forgets them all: a collection, a reset, a built-in's registration.
pub(crate) struct Targets {
    slots: Box<[Target; SLOTS]>,
    /// The built-ins called lately that the VM does itself, and what does each.
    built_ins: Box<[(Val, Option<Leaf>); BUILT_INS]>,
    /// The built-ins that compiled code does itself, by [Like], of those called.
    likes: Box<[Val; Like::COUNT]>,
    /// `Function.prototype.call` and `hasOwnProperty`, once one was called on the other.
    own: (Val, Val),
    /// The address of the program they are of; 0 before any.
    program: usize,
}

impl Default for Targets {
    fn default() -> Self {
        Self { slots: Box::new([Target::NONE; SLOTS]), built_ins: Box::new([(Val::UNINIT, None); BUILT_INS]), likes: Box::new([Val::UNINIT; Like::COUNT]), own: (Val::UNINIT, Val::UNINIT), program: 0 }
    }
}

impl Targets {
    /// Functions are numbered as they are made, so neighbours go to different places.
    #[inline(always)]
    fn slot(callee: Val) -> usize {
        callee.low() as usize % SLOTS
    }

    /// Where they are: `callee`'s is at its low half's remainder by [SLOTS].
    pub(crate) fn start(&self) -> *const Target {
        self.slots.as_ptr()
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

    /// What does the built-in `callee`, when it was called lately.
    #[inline(always)]
    pub(crate) fn built_in(&self, callee: Val) -> Option<Leaf> {
        let (known, leaf) = self.built_ins[callee.low() as usize % BUILT_INS];
        leaf.filter(|_| known == callee)
    }

    #[inline(always)]
    pub(crate) fn remember_built_in(&mut self, callee: Val, direct: Direct, leaf: Leaf) {
        if let Some(like) = like_of(direct) {
            self.is_like(like, callee);
        }
        self.built_ins[callee.low() as usize % BUILT_INS] = (callee, Some(leaf));
    }

    /// Whether this call is `hasOwnProperty.call`.
    #[inline(always)]
    pub(crate) fn is_own_call(&self, callee: Val, this: Val) -> bool {
        self.own == (callee, this)
    }

    pub(crate) fn remember_own_call(&mut self, callee: Val, this: Val) {
        self.own = (callee, this);
    }

    /// Where they are, for [crate::tier::Context::likes].
    pub(crate) fn likes(&self) -> *const Val {
        self.likes.as_ptr()
    }

    /// `callee` is the built-in `like`.
    pub(crate) fn is_like(&mut self, like: Like, callee: Val) {
        self.likes[like.code()] = callee;
    }

    pub(crate) fn clear(&mut self) {
        self.likes.fill(Val::UNINIT);
        self.slots.fill(Target::NONE);
        self.built_ins.fill((Val::UNINIT, None));
        self.own = (Val::UNINIT, Val::UNINIT);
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
