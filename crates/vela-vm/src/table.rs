//! Tables that grow while code that reads them runs.
//!
//! Code loaded at runtime (`require`, `eval`) joins the code already loaded, and what
//! asked for it is still running: it holds slices of these tables. So a table takes all the
//! room it will ever have at the start, and adding to it moves nothing. Memory is only
//! used for the part that is filled: the system gives a large allocation its pages when
//! they are first written.

use std::cell::{Cell, UnsafeCell};

use crate::load::Insn;

/// A list that `push_all` adds to through a shared reference.
pub(crate) struct Table<T>(UnsafeCell<Vec<T>>);

impl<T> Table<T> {
    /// A table with room for `room` items, or `None` when there is no such memory.
    pub(crate) fn with_room(room: usize) -> Option<Self> {
        let mut items = Vec::new();
        items.try_reserve_exact(room).ok()?;
        Some(Self(UnsafeCell::new(items)))
    }

    /// How many more items fit.
    pub(crate) fn room(&self) -> usize {
        // SAFETY: reads two fields; no reference to the `Vec` outlives a method here.
        let items = unsafe { &*self.0.get() };
        items.capacity() - items.len()
    }

    /// Adds `more` at the end. The caller has checked [Table::room].
    pub(crate) fn push_all(&self, mut more: Vec<T>) {
        assert!(more.len() <= self.room(), "a table is never moved to make room");
        // SAFETY: the `Vec` has the room, so it does not reallocate, and `append` writes
        // only past its length: the slices `deref` has given out end before that. It runs
        // no code of ours, and the type is not `Sync`, so nothing else is in here.
        unsafe { (*self.0.get()).append(&mut more) }
    }
}

impl<T> Table<T> {
    /// `items` with room for `room` more, or for none when there is no such memory.
    pub(crate) fn growing(mut items: Vec<T>, room: usize) -> Self {
        if items.try_reserve_exact(room).is_err() {
            items.shrink_to_fit();
        }
        Self(UnsafeCell::new(items))
    }
}

impl<T> std::ops::Deref for Table<T> {
    type Target = [T];

    #[inline(always)]
    fn deref(&self) -> &[T] {
        // SAFETY: the items there are now stay where they are and are never written while
        // `self` is shared (see `push_all`).
        unsafe { &*self.0.get() }
    }
}

/// `room` instructions, all zero bytes, or `None` when there is no such memory. The
/// interpreter holds one slice of the code for a whole run, so that slice covers the room
/// too: code written there later is inside it.
pub(crate) fn blank_code(room: usize) -> Option<Box<[Cell<Insn>]>> {
    if room == 0 {
        return Some(Box::new([]));
    }
    let layout = std::alloc::Layout::array::<Cell<Insn>>(room).ok()?;
    // SAFETY: the layout is not empty. Zero bytes are an `Insn`: tag 0 is `Undecoded`
    // (checked below), which has no operands. The pointer is from the global
    // allocator with the layout a `Box` of this slice frees it with.
    unsafe {
        let start = std::alloc::alloc_zeroed(layout).cast::<Cell<Insn>>();
        (!start.is_null()).then(|| Box::from_raw(std::ptr::slice_from_raw_parts_mut(start, room)))
    }
}

/// `len` instructions not read yet ([Insn::Undecoded]) with room for `room` in all, all
/// zero bytes, or `None` when there is no such memory. The system gives the pages as
/// they are written, so code that is never read takes none.
pub(crate) fn blank_code_vec(len: usize, room: usize) -> Option<Vec<Insn>> {
    let room = room.max(len).max(1);
    let layout = std::alloc::Layout::array::<Insn>(room).ok()?;
    // SAFETY: the layout is not empty. Zero bytes are an `Insn`: tag 0 is `Undecoded`,
    // which has no operands (checked below). The pointer is from the global allocator with
    // the layout of `room` instructions, as a `Vec` of that capacity frees it, and the
    // first `len` are initialized.
    unsafe {
        let start = std::alloc::alloc_zeroed(layout).cast::<Insn>();
        (!start.is_null()).then(|| Vec::from_raw_parts(start, len, room))
    }
}

const _: () = assert!(Insn::Undecoded {}.tag() == 0);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_grows_under_slices_of_it() {
        let table = Table::with_room(1000).unwrap();
        table.push_all(vec![String::from("a"), String::from("b")]);
        let before: &[String] = &table;
        for i in 0..300 {
            table.push_all(vec![i.to_string(), String::new()]);
        }
        assert_eq!(before, ["a", "b"]);
        assert_eq!(before.as_ptr(), table.as_ptr());
        assert_eq!((table.len(), table[600].as_str()), (602, "299"));
        assert!(table.room() >= 398);
    }

    #[test]
    fn blank_code_is_instructions() {
        let code = blank_code(100).unwrap();
        assert!(code.iter().all(|insn| matches!(insn.get(), Insn::Undecoded {})));
        let code = blank_code_vec(10, 100).unwrap();
        assert!(code.len() == 10 && code.capacity() == 100 && code.iter().all(|insn| matches!(insn, Insn::Undecoded {})));
        assert!(blank_code(0).unwrap().is_empty());
        assert!(blank_code(usize::MAX).is_none());
    }
}
