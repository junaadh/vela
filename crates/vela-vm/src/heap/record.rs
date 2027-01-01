//! The record of an object: small, since `new` writes one and a collection reads them all.

use super::{NO_SHAPE, NO_TASK, V, Val};
use bytemuck::AnyBitPattern;

/// An object: its structure, and storage for its property values in `Heap::slots`.
#[derive(Clone, Copy, Debug, AnyBitPattern)]
#[repr(align(16))]
pub(crate) struct ObjectRec {
    pub shape: u32,
    pub start: u32,
    pub capacity: u32,
    /// On a prototype: the empty structure of its instances, once one was made;
    /// `NO_SHAPE` before. Saves `new` a lookup.
    pub instances: u32,
    /// The function `new` called to make this object, or [`super::NO_MADE_FUNC`]. Its name is
    /// what `GetConstructorName` reports after `setPrototype` replaces the chain.
    pub made_func: u32,
    /// A generator, or what an async function gave: its task in `Heap::tasks`; `NO_TASK` for
    /// every other object. Not a [Kind], as the object of an async function is a promise too.
    pub task: u32,
    /// Where what else makes it special is: see [Links].
    pub(crate) link: u32,
    /// What it is besides an object: a bit for each [Kind].
    pub(crate) kinds: u8,
    /// Not 0 when caches assume its structure stays as it is: it is in a chain of
    /// `Heap::chains`.
    pub watched: u8,
    /// What calling this class without `new` does (see [super::ClassCall]): `NO_CLASS_CALL`
    /// but for a few built-in classes.
    pub class_call: u8,
}

// Half a cache line, so that none lies across two.
const _: () = assert!(size_of::<ObjectRec>() == 32);

/// A class that throws when called without `new`, as most do.
pub(crate) const NO_CLASS_CALL: u8 = 0;

/// What an object can be, each with a number that says which.
#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Kind {
    /// A promise: its record in `Heap::promises`.
    Promise,
    /// A host object: the slot of the Rust value it carries (see `hosted`), or its buffer
    /// or view (see `buffers`).
    Host,
    /// A Proxy: its record in `Heap::proxies`.
    Proxy,
    /// A class whose constructor, which `new` calls, is this closure, or with `NO_CAPTURES`
    /// this function.
    Class,
}

const KINDS: usize = 4;
const NO_CAPTURES: u32 = 1 << 31;

impl Kind {
    #[inline(always)]
    pub(crate) const fn bit(self) -> u8 {
        1 << self as u8
    }
}

impl ObjectRec {
    #[inline(always)]
    pub(crate) fn new(shape: u32, start: u32, capacity: u32, made_func: u32) -> Self {
        ObjectRec {
            shape,
            start,
            capacity,
            instances: NO_SHAPE,
            made_func,
            task: NO_TASK,
            link: 0,
            kinds: 0,
            watched: 0,
            class_call: NO_CLASS_CALL,
        }
    }

    #[inline(always)]
    pub(crate) fn is(&self, kind: Kind) -> bool {
        self.kinds & kind.bit() != 0
    }

    #[inline(always)]
    pub(crate) fn is_generator(&self) -> bool {
        self.task != NO_TASK
    }

    #[inline(always)]
    pub(crate) fn is_promise(&self) -> bool {
        self.is(Kind::Promise)
    }

    #[inline(always)]
    pub(crate) fn is_host(&self) -> bool {
        self.is(Kind::Host)
    }

    #[inline(always)]
    pub(crate) fn is_proxy(&self) -> bool {
        self.is(Kind::Proxy)
    }

    /// Whether it is a proxy and nothing else.
    pub(crate) fn is_only_proxy(&self) -> bool {
        self.kinds == Kind::Proxy.bit() && self.task == NO_TASK
    }

    #[inline(always)]
    pub(crate) fn is_class(&self) -> bool {
        self.is(Kind::Class)
    }

    /// Whether it is only an object: it has no task and no number of any [Kind].
    #[inline(always)]
    pub(crate) fn is_only_object(&self) -> bool {
        self.kinds == 0 && self.task == NO_TASK
    }
}

/// The numbers of the few objects that are of several kinds, as a promise an addon wraps is.
/// The number of one kind is in the object's record.
#[derive(Default)]
pub(crate) struct Links {
    several: Vec<[u32; KINDS]>,
    free: Vec<u32>,
}

impl Links {
    pub(crate) fn clear(&mut self) {
        self.several.clear();
        self.free.clear();
    }

    /// The number of `rec` as a `kind`, if it is one.
    #[inline(always)]
    pub(crate) fn get(&self, rec: &ObjectRec, kind: Kind) -> Option<u32> {
        if rec.kinds == kind.bit() {
            return Some(rec.link);
        }
        if rec.is(kind) { self.among(rec, kind) } else { None }
    }

    #[cold]
    #[inline(never)]
    fn among(&self, rec: &ObjectRec, kind: Kind) -> Option<u32> {
        self.several.get(rec.link as usize).map(|numbers| numbers[kind as usize])
    }

    /// Makes `rec` a `kind`, numbered `number`, besides what it is.
    #[inline]
    pub(crate) fn set(&mut self, rec: &mut ObjectRec, kind: Kind, number: u32) {
        if rec.kinds & !kind.bit() == 0 {
            rec.link = number;
        } else {
            self.add(rec, kind, number);
        }
        rec.kinds |= kind.bit();
    }

    #[cold]
    #[inline(never)]
    fn add(&mut self, rec: &mut ObjectRec, kind: Kind, number: u32) {
        if rec.kinds.is_power_of_two() {
            let mut numbers = [0; KINDS];
            numbers[rec.kinds.trailing_zeros() as usize] = rec.link;
            rec.link = match self.free.pop() {
                Some(at) => {
                    self.several[at as usize] = numbers;
                    at
                }
                None => {
                    self.several.push(numbers);
                    (self.several.len() - 1) as u32
                }
            };
        }
        if let Some(numbers) = self.several.get_mut(rec.link as usize) {
            numbers[kind as usize] = number;
        }
    }

    /// The object of `rec` is gone: `free` gets its number as each kind it was.
    #[inline(always)]
    pub(crate) fn release(&mut self, rec: &ObjectRec, mut free: impl FnMut(Kind, u32)) {
        let of = [Kind::Promise, Kind::Host, Kind::Proxy, Kind::Class];
        if rec.kinds.is_power_of_two() {
            free(of[rec.kinds.trailing_zeros() as usize % KINDS], rec.link);
        } else if rec.kinds != 0 {
            for kind in of {
                if let Some(number) = self.get(rec, kind) {
                    free(kind, number);
                }
            }
            self.free.push(rec.link);
        }
    }

    /// The constructor of class `rec`; `undefined` when it is no class.
    #[inline(always)]
    pub(crate) fn constructor(&self, rec: &ObjectRec) -> Val {
        match self.get(rec, Kind::Class) {
            None => Val::UNDEFINED,
            Some(index) if index & NO_CAPTURES == 0 => Val::closure(index),
            Some(func) => Val::function(func & !NO_CAPTURES),
        }
    }

    /// Makes `rec` a class whose constructor is `ctor`, a function.
    pub(crate) fn set_constructor(&mut self, rec: &mut ObjectRec, ctor: Val) {
        match ctor.unpack() {
            V::Closure(index) => self.set(rec, Kind::Class, index),
            V::Fn(func) => self.set(rec, Kind::Class, func | NO_CAPTURES),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_can_be_of_several_kinds() {
        let mut links = Links::default();
        let (mut one, mut two) = (ObjectRec::new(0, 0, 4, 0), ObjectRec::new(0, 0, 4, 0));
        links.set(&mut one, Kind::Promise, 7);
        assert_eq!((links.get(&one, Kind::Promise), links.get(&one, Kind::Host)), (Some(7), None));
        links.set(&mut one, Kind::Host, 8);
        links.set(&mut one, Kind::Proxy, 9);
        links.set(&mut two, Kind::Host, 5);
        links.set(&mut two, Kind::Host, 6);
        assert_eq!(links.get(&two, Kind::Host), Some(6));
        links.set(&mut one, Kind::Host, 10);
        let all = [Kind::Promise, Kind::Host, Kind::Proxy, Kind::Class].map(|kind| links.get(&one, kind));
        assert_eq!(all, [Some(7), Some(10), Some(9), None]);
        let mut freed = Vec::new();
        links.release(&one, |_, number| freed.push(number));
        links.release(&two, |_, number| freed.push(number));
        assert_eq!(freed, [7, 10, 9, 6]);
        assert_eq!(links.free.len(), 1);
        links.set(&mut two, Kind::Class, 3);
        assert_eq!((links.get(&two, Kind::Host), links.constructor(&two)), (Some(6), Val::closure(3)));
        assert!(links.free.is_empty() && links.several.len() == 1);
        links.set_constructor(&mut two, Val::function(4));
        assert_eq!(links.constructor(&two), Val::function(4));
    }
}
