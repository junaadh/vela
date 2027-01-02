//! The execution heap: strings, closures, cells and objects, reclaimed by a mark-sweep
//! collector.
//!
//! Objects never move. A value names one by index, and a freed slot is reused. The layout
//! follows Go's runtime: fixed-size objects live in slabs with a free list; variable-size
//! storage (string code units, property values, capture lists) is in arenas of pages, each
//! page for one power-of-two size (see `arena`).
//!
//! Collection is precise and stop-the-world. It runs only at a safe point, the end of an
//! instruction that allocated, when everything live is in the frame registers or the
//! globals. It is due once allocation since the last collection exceeds the live size
//! times a growth factor (Go's `GOGC`), with a floor.

use crate::{Fault, ProxyOp, RunError};
use bytemuck::AnyBitPattern;
use vela_sys::pages::Pages;
use crate::shape::{self, Listing, NO_PROTO, ROOT, Shapes};
use crate::value::{
    INCLUDES, INDEX_OF, JOIN, LENGTH, NEXT, ARRAY_STRING, DEFAULT_STRING, OBJECT_STRING, TYPE_NAME_IDS, TYPE_NAMES, POP, PROTOTYPE, PUSH, Pool, S, SLICE,
    STACK, TO_STRING, V, VALUE_OF, Val, View, MAX_SHORT, Short, Units, is_narrow, narrow, strict_eq,
    to_number, units, widen,
};
use crate::{FastMap as HashMap, FastSet as HashSet};

mod arena;
pub(crate) mod bigint;
pub(crate) mod buffers;
mod clone;
mod collections;
mod dump;
mod sequence;
pub(crate) mod direct;
pub(crate) mod hosted;
mod mark;
pub(crate) mod plans;
mod promise;
pub(crate) mod record;
pub(crate) mod date;
pub(crate) mod json;
pub(crate) mod locale;
pub(crate) mod regexp;
mod serialize;
mod sparse;
pub(crate) mod targets;
mod timers;
mod weak;

use arena::Chunks;
pub(crate) use promise::{AsyncStep, RESUME_FULFILLED, RESUME_REJECTED};
pub(crate) use record::ObjectRec;
use record::{Kind, Links, NO_CLASS_CALL};

/// What a structure costs, roughly, counted against the heap limit.
const SHAPE_BYTES: usize = 64;
/// Bytes allocated before the first collection, and the least between any two: each marks
/// all that lives, the library's objects too, so it is not done for every megabyte.
const MIN_TRIGGER: usize = 8 << 20;
/// The heap may grow this many percent over the live size before the next collection.
const GROWTH_PERCENT: usize = 250;
/// Node's 64-bit string limit. A saturated 24-bit length reads the full
/// length from the block, which must then stay immutable.
pub(crate) const MAX_STR_LEN: usize = (1 << 29) - 24;
pub(crate) const LONG_STR: u32 = (1 << 24) - 1;
const MAX_BLOCKS: usize = 1 << 24;

/// The bytes to allocate before the next collection.
fn allocation_budget(live: usize, limit: usize) -> usize {
    (live * GROWTH_PERCENT / 100).clamp(MIN_TRIGGER, limit.max(MIN_TRIGGER))
}

/// The block that makes a collection due, with `blocks` live: a string's id has 24 bits.
/// Leaves as much again for native operations allocating between safe points.
fn block_budget(blocks: usize) -> usize {
    blocks + MAX_BLOCKS.saturating_sub(blocks) / 2
}

#[cfg(test)]
#[test]
fn dead_objects_stay_ready_until_a_cycle_has_no_use_for_them() {
    let mut heap = Heap::default();
    heap.reset(0);
    let limit = 1 << 30;
    let made: Vec<Val> = (0..1000).map(|_| heap.try_new_object().unwrap()).collect();
    let pages = heap.slots.live_bytes();
    let (first, kept) = (made[0], made[500]);
    heap.collect(&[kept], limit).unwrap();
    // All but the one kept, and those of the last batch that were not taken.
    assert_eq!(heap.ready.len(), BATCH * 4 - 1);
    assert_eq!(heap.slots.live_bytes(), pages);
    // The lowest next, and nothing marks a ready one.
    assert_eq!(heap.try_new_object(), Some(first));
    let stale = made[1];
    heap.collect(&[kept, first, stale], limit).unwrap();
    // One was taken since: one is worth keeping, the lowest.
    assert_eq!(heap.ready.len(), 1);
    assert_eq!(heap.try_new_object(), Some(stale));
    heap.collect(&[], limit).unwrap();
    heap.collect(&[], limit).unwrap();
    assert_eq!(heap.ready.len(), 0);
    assert_eq!(heap.slots.live_bytes(), pages - BATCH * 4 * READY_SLOTS * size_of::<Val>());
    assert_eq!(heap.try_new_object(), Some(first));
}

#[cfg(test)]
#[test]
fn the_next_collection_is_due_by_bytes_or_by_strings() {
    let limit = 1 << 30;
    assert_eq!(allocation_budget(0, limit), MIN_TRIGGER);
    assert_eq!(allocation_budget(8 * MIN_TRIGGER, limit), 8 * MIN_TRIGGER * GROWTH_PERCENT / 100);
    assert_eq!(allocation_budget(limit, limit), limit);
    assert_eq!(block_budget(0), MAX_BLOCKS / 2);
    assert_eq!(block_budget(MAX_BLOCKS - 2), MAX_BLOCKS - 1);

    let mut heap = Heap::default();
    heap.reset(0);
    heap.block_limit = 2;
    for due in [false, false, true] {
        heap.alloc_bytes(b"long enough to need a block").unwrap();
        assert_eq!(heap.due(), due);
    }
    heap.collect(&[], limit).unwrap();
    assert!(!heap.due());
}

/// What the heap holds, in bytes ([crate::Cx::heap_statistics]).
#[derive(Clone, Copy, Debug, Default)]
pub struct HeapStatistics {
    /// Memory in use for the heap, its free parts included, and what of it holds values.
    pub total: usize,
    pub used: usize,
    /// Outside the heap: `ArrayBuffer`s' bytes and the views on them, and the bytes alone.
    pub external: usize,
    pub buffers: usize,
    /// All that was ever allocated.
    pub allocated: usize,
}

const FREE: u8 = 0;
const LIVE: u8 = 1;
const MARKED: u8 = 2;
/// An object's record that has a chunk of [READY_SLOTS] values and is in `Heap::ready`: all
/// that is missing is its structure, who made it and the values. Nothing marks it.
const READY: u8 = 3;

/// The values a ready object has room for, which is the least a chunk has.
pub(crate) const READY_SLOTS: usize = 4;
/// How many are made ready at once.
const BATCH: usize = 256;

/// Fixed-size records, with a state per slot, in address space reserved once: growing
/// copies nothing. Slots are used lowest first, as in Go's heap, so the live ones stay
/// together.
pub(crate) struct Slab<T: AnyBitPattern> {
    items: Pages<T>,
    /// Zero, which is `FREE`, for slots never handed out.
    state: Pages<u8>,
    /// Slots from here on are free and not in `free`.
    len: usize,
    /// The free slots below `len`, the lowest last.
    free: Vec<u32>,
}

impl<T: AnyBitPattern> Default for Slab<T> {
    fn default() -> Self {
        Slab { items: Pages::default(), state: Pages::default(), len: 0, free: Vec::new() }
    }
}

impl<T: AnyBitPattern> Slab<T> {
    fn clear(&mut self) {
        self.state[..self.len].fill(FREE);
        self.len = 0;
        self.free.clear();
    }

    fn alloc(&mut self, value: T) -> u32 {
        if self.full() {
            self.make_room();
        }
        self.try_alloc(value).expect("more records than there is address space for")
    }

    /// The places that are taken.
    pub(crate) fn taken(&self) -> impl Iterator<Item = u32> + '_ {
        self.state[..self.len].iter().zip(0..).filter(|&(&state, _)| state != FREE).map(|(_, at)| at)
    }

    /// Like a `Vec` that cannot grow, this ends the process when there is no memory.
    #[cold]
    fn make_room(&mut self) {
        if self.items.is_empty() {
            self.items = Pages::reserve(1 << 28, 1 << 16).expect("address space for the heap");
            self.state = Pages::reserve(self.items.len(), self.items.len()).expect("address space for the heap");
        }
        let room = self.items.grow(self.len + 1) && self.state.grow(self.items.len());
        assert!(room, "more records than there is address space for");
    }

    /// Whether `try_alloc` would fail.
    #[inline(always)]
    fn full(&self) -> bool {
        self.free.is_empty() && self.len == self.items.len()
    }

    /// `alloc` once the space is reserved: small enough for a threaded handler.
    #[inline(always)]
    fn try_alloc(&mut self, value: T) -> Option<u32> {
        let reused = self.free.last().copied();
        let index = reused.unwrap_or(self.len as u32);
        *self.items.get_mut(index as usize)? = value;
        *self.state.get_mut(index as usize)? = LIVE;
        if reused.is_some() {
            self.free.pop();
        } else {
            self.len += 1;
        }
        Some(index)
    }

    #[inline]
    pub(crate) fn get(&self, index: u32) -> Option<&T> {
        self.items.get(index as usize)
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, index: u32) -> Option<&mut T> {
        self.items.get_mut(index as usize)
    }

    /// The slots used so far, free ones among them included.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) fn all_mut(&mut self) -> &mut [T] {
        &mut self.items[..self.len]
    }

    /// Where the states are, which is where they stay.
    pub(crate) fn states_mut(&mut self) -> *mut u8 {
        self.state.as_mut_ptr()
    }

    /// `sweep`, where a dead slot that `keeps` says can be used again as it is becomes
    /// `READY`; those that are so already stay. Writes them to `kept`, which has room for all,
    /// the highest first, and gives how many are live and how many it wrote.
    fn sweep_keeping(&mut self, mut keeps: impl FnMut(&T) -> bool, kept: &mut [u32]) -> (usize, usize) {
        let mut live = 0;
        let mut count = 0;
        let kept = &mut kept[..self.len];
        let mut end = 0;
        self.free.clear();
        let slots = self.state[..self.len].iter_mut().zip(&self.items[..self.len]);
        for (index, (state, item)) in slots.enumerate().rev() {
            if *state == MARKED {
                *state = LIVE;
                live += 1;
                end = end.max(index + 1);
                continue;
            }
            if *state == READY || (*state == LIVE && keeps(item)) {
                *state = READY;
                end = end.max(index + 1);
                kept[count] = index as u32;
                count += 1;
                continue;
            }
            *state = FREE;
            self.free.push(index as u32);
        }
        self.len = end;
        self.free.retain(|&index| (index as usize) < end);
        (live, count)
    }

    /// Frees `READY` slots, the highest first, that are not to be kept after all.
    fn give_up(&mut self, slots: &[u32]) {
        for &index in slots {
            self.state[index as usize] = FREE;
        }
        // The lowest are taken last: these are higher than those that stayed ready.
        self.free.splice(0..0, slots.iter().copied());
    }

    /// How many slots there is memory for.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) fn room(&self) -> usize {
        self.items.len()
    }

    /// Where the slots are, which is where they stay.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) fn start_mut(&mut self) -> *mut T {
        self.items.as_mut_ptr()
    }

    /// Bytes of the slots used so far, free ones among them included.
    fn bytes(&self) -> usize {
        self.len * (size_of::<T>() + 1)
    }

    /// Marks a live slot; true if it was not marked yet. A stale index (out of range, or a
    /// freed slot) marks nothing.
    fn mark(&mut self, index: u32) -> bool {
        match self.state.get_mut(index as usize) {
            Some(state) if *state == LIVE => {
                *state = MARKED;
                true
            }
            _ => false,
        }
    }

    /// Frees every unmarked live slot, passing each to `on_free`, and unmarks the rest.
    fn sweep(&mut self, mut on_free: impl FnMut(&T)) -> usize {
        let mut live = 0;
        let mut end = 0;
        self.free.clear();
        let slots = self.state[..self.len].iter_mut().zip(&self.items[..self.len]);
        // From the last, so that the lowest free slot is the next one used.
        for (index, (state, item)) in slots.enumerate().rev() {
            if *state == MARKED {
                *state = LIVE;
                live += 1;
                end = end.max(index + 1);
                continue;
            }
            if *state == LIVE {
                *state = FREE;
                on_free(item);
            }
            if index < end {
                self.free.push(index as u32);
            }
        }
        self.len = end;
        live
    }
}

/// Where compiled code, which takes ready objects itself, finds what that changes.
pub(crate) mod taken {
    use super::Heap;
    use std::mem::offset_of;
    pub const ALLOCATED: usize = offset_of!(Heap, allocated);
    pub const TRIGGER: usize = offset_of!(Heap, trigger);
    pub const STRESS: usize = offset_of!(Heap, stress);
    pub const ROOT: usize = offset_of!(Heap, object_root);
    pub const NO_MADE_FUNC: u32 = super::NO_MADE_FUNC;
    pub const STATE: u8 = super::LIVE;
    /// What an object taken counts.
    pub const BYTES: usize = size_of::<super::ObjectRec>() + super::READY_SLOTS * size_of::<super::Val>();
}

/// A stack of the indices of `READY` records, filled here and by sweeps, and taken from here
/// and by compiled code, which knows it only as a count followed by the indices.
#[derive(Default)]
struct Ready {
    stack: Pages<u32>,
    /// How many were put there since the last collection, with those it left.
    filled: u32,
}

impl Ready {
    #[inline(always)]
    fn len(&self) -> usize {
        self.stack.first().map_or(0, |&count| count as usize)
    }

    /// Empties it, and gives room for `most` indices, for [Ready::set_len] to count.
    fn emptied(&mut self, most: usize) -> &mut [u32] {
        if self.stack.is_empty() {
            self.reserve();
        }
        assert!(most < self.stack.len() || self.stack.grow(most + 1), "more records than there is address space for");
        self.stack[0] = 0;
        &mut self.stack[1..most + 1]
    }

    fn set_len(&mut self, count: usize) {
        self.stack[0] = count as u32;
    }

    /// Where the count is, with the indices after it.
    fn start_mut(&mut self) -> *mut u32 {
        self.stack.as_mut_ptr()
    }

    #[cold]
    fn reserve(&mut self) {
        self.stack = Pages::reserve((1 << 28) + 1, 1 << 12).expect("address space for the heap");
    }

    fn clear(&mut self) {
        if self.stack.is_empty() {
            self.reserve();
        }
        self.stack[0] = 0;
        self.filled = 0;
    }

    /// Those taken since the last collection.
    fn used(&self) -> usize {
        (self.filled as usize).saturating_sub(self.len())
    }

    fn push(&mut self, index: u32) {
        if self.stack.is_empty() {
            self.reserve();
        }
        let count = self.len() + 1;
        assert!(count < self.stack.len() || self.stack.grow(count + 1), "more records than there is address space for");
        self.stack[count] = index;
        self.stack[0] = count as u32;
    }

    #[inline(always)]
    fn pop(&mut self) -> Option<u32> {
        let count = self.len();
        let index = *self.stack.get(count).filter(|_| count != 0)?;
        self.stack[0] = count as u32 - 1;
        Some(index)
    }

    /// The first `count` that were pushed.
    fn bottom(&self, count: usize) -> &[u32] {
        &self.stack[1..1 + count]
    }

    fn drop_bottom(&mut self, count: usize) {
        let len = self.len();
        self.stack.copy_within(1 + count..1 + len, 1);
        self.stack[0] = (len - count) as u32;
    }
}

/// A string's storage: `used` units of `capacity` are written. The string that ends at
/// `used` may grow in place; shorter strings in the same block share its prefix.
#[derive(Clone, Copy, Debug, AnyBitPattern)]
pub(crate) struct Block {
    pub start: u32,
    /// The capacity, with `WIDE` when the units are in `Heap::units`, not `Heap::bytes`.
    size: u32,
    pub used: u32,
    /// For a view of part of another string: the block whose units these are, which lives
    /// as long as this one does. `NO_PARENT` for a block with units of its own. A view
    /// itself if a longer string took its units over (`Heap::prepend`). A view's capacity is its length, so it never grows in place.
    pub parent: u32,
    /// The atom of the string that ends at `used`, once it was a key.
    pub atom: u32,
}

const NO_PARENT: u32 = u32::MAX;

/// Where compiled code finds a heap string's units, and whether a string's methods are as they
/// were: offsets in a [Block] and in the [Heap] (see [crate::tier::layout]).
pub mod text_at {
    use super::{Block, Heap, Intrinsics, STRING_PROTO, Slab, Val};
    use crate::heap::arena::Chunks;
    use std::mem::offset_of;
    use vela_sys::pages::Pages;

    pub const BLOCK: usize = size_of::<Block>();
    pub const BLOCK_START: usize = offset_of!(Block, start);
    pub const BLOCK_SIZE: usize = offset_of!(Block, size);
    pub const BLOCKS: usize = offset_of!(Heap, blocks) + offset_of!(Slab<Block>, items) + Pages::<Block>::START;
    pub const BYTES: usize = offset_of!(Heap, bytes) + offset_of!(Chunks<u8>, data) + Pages::<u8>::START;
    pub const UNITS: usize = offset_of!(Heap, units) + offset_of!(Chunks<u16>, data) + Pages::<u16>::START;
    pub const PROTO: usize = offset_of!(Heap, intrinsics) + offset_of!(Intrinsics, 0) + STRING_PROTO * size_of::<Val>();
    pub const SHAPE: usize = offset_of!(Heap, unit_shape.0);
    pub const SLOTS: usize = offset_of!(Heap, unit_shape.1);
    pub const METHODS: usize = offset_of!(Heap, unit_methods);
}
const NO_ATOM: u32 = u32::MAX;
/// From this many units on, a string leaves room before it: text is often put in front of a
/// long one (`"<script>" + json`), and then need not be copied.
const LONG: usize = 1 << 16;
const WIDE: u32 = 1 << 31;

impl Block {
    #[inline(always)]
    fn capacity(&self) -> u32 {
        self.size & !WIDE
    }

    #[inline(always)]
    fn wide(&self) -> bool {
        self.size & WIDE != 0
    }
}
/// The shortest slice that shares its string's units. A shorter one is copied: that is as
/// cheap, and does not keep a long string alive for a few units of it.
const MIN_VIEW: usize = 128;

/// What `new` runs (see [`Heap::ctor`]).
#[derive(Clone, Copy)]
pub(crate) struct Ctor {
    /// The function or closure itself, which a call of it enters.
    pub function: Val,
    pub func: u32,
    /// Neither made in a `vm` context nor a class whose call does something of its own.
    pub plain: bool,
}

/// `new` did not make this object, so it has no recorded constructor.
pub(crate) const NO_MADE_FUNC: u32 = u32::MAX;

/// An ES6 Proxy's internal slots (`[[ProxyTarget]]`, `[[ProxyHandler]]`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ProxyRec {
    pub target: Val,
    pub handler: Val,
    pub revoked: bool,
}

/// The `Symbol.toStringTag` of a module namespace object, and of a deferred one.
const NAMESPACE_TAGS: [&str; 2] = ["Module", "Deferred Module"];

/// Not a generator object.
pub(crate) const NO_TASK: u32 = u32::MAX;

/// No structure.
const NO_SHAPE: u32 = u32::MAX;
/// The most properties a structure's keys are kept for: one with more is likely a table
/// of its own, listed once.
const MAX_LISTED: u32 = 128;

/// What the prelude registers, by position in `Heap::intrinsics`: the error classes
/// (by [`ErrorKind`]), then the prototypes of arrays, strings and numbers, then the
/// function operators call when an operand is an object (`ToPrimitive` in JavaScript).
pub(crate) const ARRAY_PROTO: usize = 4;
pub(crate) const STRING_PROTO: usize = 5;
pub(crate) const NUMBER_PROTO: usize = 6;
pub(crate) const OBJECT_OPERATOR: usize = 7;
/// `construct(class, ...args)`: `new class(...args)`, for built-in classes that construct
/// when called without `new` (`Error("x")`).
pub(crate) const CONSTRUCT: usize = 8;
/// `Function.prototype`: what every function's property object inherits from.
pub(crate) const FUNCTION_PROTO: usize = 9;
/// `Object.prototype`: what `{}` inherits from.
pub(crate) const OBJECT_PROTO: usize = 10;
/// `Symbol.prototype`, what a symbol's methods come from.
pub(crate) const SYMBOL_PROTO: usize = 11;
/// The prelude's `copyDataProperties(target, source, excluded)`: object spread and rest
/// over a source with getters (see `Fault::SpreadGetters`).
pub(crate) const COPY_PROPERTIES: usize = 12;
/// `Symbol.toStringTag`.
pub(crate) const TO_STRING_TAG: usize = 13;
/// `%GeneratorPrototype%`: what a generator function's `prototype` inherits from.
pub(crate) const GENERATOR_PROTO: usize = 14;
/// `%GeneratorFunction.prototype%`: what generator functions inherit from.
pub(crate) const GENERATOR_FUNCTION_PROTO: usize = 15;
/// The prelude's `resumeGenerator`: what `next`, `return` and `throw` do on a generator
/// that cannot run (or on something else).
pub(crate) const RESUME_GENERATOR: usize = 16;
/// `%AsyncFunction.prototype%`: what async functions inherit from.
pub(crate) const ASYNC_FUNCTION_PROTO: usize = 17;
/// `typedArraySet(pair)` with a typed array as `this`: writes `pair[1]`, an object,
/// converted to a number, at index `pair[0]` (a write the VM cannot convert itself).
pub(crate) const TYPED_SET: usize = 18;
/// An array of `ArrayBuffer.prototype` and then each typed array class's prototype, by
/// element kind: what objects the host makes ([buffers]) inherit from.
pub(crate) const TYPED_PROTOS: usize = 19;
/// Where those have `TypedArray.prototype.values`.
pub(crate) const TYPED_VALUES: i32 = 15;
/// `BigInt.prototype`, where a BigInt's properties come from.
pub(crate) const BIGINT_PROTO: usize = 20;
/// `%AsyncGeneratorPrototype%`: what an async generator function's `prototype` inherits
/// from.
pub(crate) const ASYNC_GENERATOR_PROTO: usize = 21;
/// `%AsyncGeneratorFunction.prototype%`: what async generator functions inherit from.
pub(crate) const ASYNC_GENERATOR_FUNCTION_PROTO: usize = 22;
/// `Boolean.prototype`, where a boolean's methods come from.
pub(crate) const BOOLEAN_PROTO: usize = 23;
/// `Function.prototype[Symbol.hasInstance]`: a class that has only this one needs no call
/// for `instanceof`.
pub(crate) const FUNCTION_HAS_INSTANCE: usize = 24;
/// The prelude's `instanceOfCall`: calls a class's own `[Symbol.hasInstance]`.
pub(crate) const INSTANCE_OF_CALL: usize = 25;
pub(crate) const HAS_INSTANCE_SYMBOL: usize = 26;
/// Errors' own `stack` accessor, and the private names behind it: the frames, until the
/// first read makes the "Name: message" header and keeps the text under the other.
pub(crate) const STACK_GETTER: usize = 28;
pub(crate) const STACK_SETTER: usize = 29;
pub(crate) const STACK_VALUE: usize = 30;
pub(crate) const STACK_FRAMES: usize = 31;
/// Private brand (`[[ErrorData]]`) placed on genuine `Error` instances (and VM-raised
/// errors), checked by `Error.isError` and `util.types.isNativeError`.
pub(crate) const ERROR_DATA: usize = 32;
/// Walks a prototype chain that needs JavaScript to continue past a proxy.
const IS_PROTOTYPE_OF: usize = 34;
const ENUMERATE_PROPERTIES: usize = 35;
const STACK_LIMIT_KEY: usize = 36;
/// The private names a `Map` and a `Set` keep their entries under.
const MAP_STORE: usize = 40;
const SET_STORE: usize = 41;
/// `Heap::regexp_call` does for a `RegExp` like `PLAIN_REGEXP` while `RegExp.prototype`
/// is as `REGEXP_GUARD` has it.
const PLAIN_REGEXP: usize = 42;
const REGEXP_GUARD: usize = 43;
/// What `exec` returns, for its structure.
const PLAIN_MATCH: usize = 44;
const PROXY_SET: usize = 37;
const PROXY_GET: usize = 38;
const PROXY_HAS: usize = 39;
/// A `Date` as `new Date` makes it, for its structure.
const PLAIN_DATE: usize = 45;
/// The prelude's ToString, for an object.
pub(crate) const STRING_OF: usize = 46;
/// The main realm's global object.
const GLOBAL_OBJECT: usize = 47;
/// The main realm's `Scope` (builtins/global.ts), from when a classic script first declares a
/// `let`, `const` or `class`: those hide the global object's properties.
const MAIN_SCOPE: usize = 48;
/// A `Scope`'s fields, by slot.
const SCOPE_GLOBAL: u32 = 0;
const SCOPE_LEXICALS: u32 = 1;
const SCOPE_PENDING: u32 = 2;
/// `Symbol.isConcatSpreadable`.
const SPREADABLE_SYMBOL: usize = 49;
/// The `arguments` object of a call without any.
const PLAIN_ARGUMENTS: usize = 50;
/// The private name a mapped `arguments` object keeps its parameter map under: per
/// parameter, a hole while the property and the parameter are one, else the parameter's
/// value since (see `Heap::unmap_argument`).
const ARGUMENTS_MAP: usize = 51;
/// The `arguments` object of a sloppy function with plain parameters and no arguments.
const MAPPED_ARGUMENTS: usize = 52;
/// `{ value, done }` as an iterator gives it, for its structure.
const PLAIN_RESULT: usize = 53;
/// The private symbols the prelude's `CollectionIterator` keeps its state under.
const STORE_SLOT: usize = 54;
const NEXT_INDEX_SLOT: usize = 55;
/// The prelude's functions for the steps of async functions, by [vela_ir::AsyncOp], when
/// `Heap::async_step` declines.
pub(crate) const ASYNC_STEPS: usize = 57;
const KIND_SLOT: usize = 56;
/// What `Promise.allSettled` gives for an element fulfilled and one rejected.
const SETTLED_ENTRIES: usize = 61;
/// Arrays' iteration as the prelude defines it: `Array.prototype.values`, the prototype of
/// the iterators it makes, their `next`, and `Symbol.iterator`.
const ARRAY_VALUES: usize = 63;
pub(crate) const ARRAY_ITERATOR_PROTO: usize = 64;
const ARRAY_ITERATOR_NEXT: usize = 65;
const ITERATOR_SYMBOL: usize = 66;
/// Sets' iteration as the prelude defines it: `Set.prototype`, `Set.prototype.values`,
/// the prototype of the iterators it makes, and their `next`.
const SET_PROTO: usize = 67;
const SET_VALUES: usize = 68;
const SET_ITERATOR_PROTO: usize = 69;
const SET_ITERATOR_NEXT: usize = 70;
/// A `Map`, `Set`, `WeakMap` or `WeakSet` as `new` with no entries makes it, for its structure.
const PLAIN_MAP: usize = 71;
const PLAIN_SET: usize = 72;
const PLAIN_WEAK_MAP: usize = 73;
const PLAIN_WEAK_SET: usize = 74;
/// The private names a `WeakMap` and a `WeakSet` keep their entries under.
const WEAK_MAP_STORE: usize = 75;
const WEAK_SET_STORE: usize = 76;
/// `Set.prototype.add`, which `new Set(array)` calls only while it is this function.
const SET_ADD: usize = 77;
/// `Map.prototype.set`, the same for `new Map(array)`.
const MAP_SET: usize = 78;
/// Maps' iteration as the prelude defines it: `Map.prototype`, `Map.prototype.entries`,
/// the prototype of the iterators it makes, and their `next`.
const MAP_PROTO: usize = 79;
const MAP_ENTRIES: usize = 80;
const MAP_ITERATOR_PROTO: usize = 81;
const MAP_ITERATOR_NEXT: usize = 82;
/// Strings' iteration as the prelude defines it: `String.prototype[Symbol.iterator]`,
/// the prototype of the iterators it makes, and their `next`.
const STRING_ITERATOR: usize = 83;
const STRING_ITERATOR_PROTO: usize = 84;
const STRING_ITERATOR_NEXT: usize = 85;
/// `%IteratorPrototype%` and its `[Symbol.iterator]`, which a built-in iterator returns
/// itself through.
const ITERATOR_PROTO: usize = 86;
const ITERATOR_SELF: usize = 87;
/// `Array`.
pub(crate) const ARRAY: usize = 88;
/// An iterator `[].values()` made, for its structure.
const PLAIN_ARRAY_ITERATOR: usize = 89;
/// An iterator `new Map().values()` made, for its structure.
const PLAIN_MAP_ITERATOR: usize = 90;
/// An iterator `new Set().values()` made, for its structure.
const PLAIN_SET_ITERATOR: usize = 91;
/// The private symbol an `ArrayIterator` keeps the array under.
const ITERATED_SLOT: usize = 92;
/// `Array.prototype.join` and `Array.prototype.toString`, for nested arrays in `join`.
const ARRAY_JOIN: usize = 93;
const ARRAY_TO_STRING: usize = 94;
/// The prelude's `toPropertyKey`.
pub(crate) const TO_PROPERTY_KEY: usize = 95;
/// The prelude's `proxyGetRefused`.
pub(crate) const TRAP_REFUSED: usize = 120;
/// What `matchAll` returns, for `Heap::match_all`.
const PLAIN_MATCH_ITERATOR: usize = 121;
/// `Object.prototype.valueOf` and `Symbol.toPrimitive`, for plain array-to-string conversion.
const OBJECT_VALUE_OF: usize = 96;
const TO_PRIMITIVE_SYMBOL: usize = 97;
/// `Object.prototype.toString` and `toPrimitiveRest`, for direct object-operator conversion.
const OBJECT_TO_STRING: usize = 98;
pub(crate) const TO_PRIMITIVE_REST: usize = 99;
/// The private symbols a wrapper object and a regular expression keep what they are under.
pub(crate) const PRIMITIVE_SLOT: usize = 108;
const REGEXP_MATCHER: usize = 109;
/// The prelude's `withHas` and `Symbol.unscopables`, for `with`.
const WITH_HAS: usize = 110;
const UNSCOPABLES_SYMBOL: usize = 111;
/// `Date.prototype`'s guard and private time slot, for `Heap::json_plain`.
const DATE_GUARD: usize = 100;
const DATE_VALUE: usize = 101;
/// Original `%GeneratorPrototype%.next`, for draining sync generators in `iterableOf`.
const GENERATOR_NEXT: usize = 102;

/// Which of an object's own names [Heap::own_names] lists.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Names {
    Enumerable,
    All,
    /// All but the array indexes.
    NotIndexes,
}

/// What an object is wanted as when it converts to a primitive.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hint {
    Default,
    Number,
    String,
}

impl Hint {
    /// The string `[Symbol.toPrimitive]` is called with.
    pub(crate) fn text(self) -> Val {
        let name = |name: &str| TYPE_NAME_IDS + TYPE_NAMES.iter().position(|known| *known == name).unwrap_or(0) as u32;
        Val::str(match self {
            Self::Default => DEFAULT_STRING,
            Self::Number => name("number"),
            Self::String => name("string"),
        })
    }
}

/// How an object converts to a primitive.
pub(crate) enum Conversion {
    /// By what `method` returns, called with `hint` if there is one. `second`: nothing is
    /// left to try when that is an object.
    Call { method: Val, hint: Option<Hint>, second: bool },
    /// It is this text.
    Text(Val),
}

/// Result of a side-effect-free property lookup on a prototype chain.
pub(crate) enum ReadonlyProp {
    Missing,
    Value(Val),
    SideEffect,
}

/// What turning a plain array to text does, while `Array.prototype` and `Object.prototype`
/// keep their shapes and original `join`, `toString` and `valueOf`.
struct ArrayText {
    /// `Array.prototype` and `Object.prototype`, each with the structure it had.
    objects: [(u32, u32); 2],
    /// Own data slots: `join` and `toString` on `Array.prototype`, `valueOf` on `Object.prototype`.
    join: u32,
    to_string: u32,
    value_of: u32,
}

/// What iterating an array does, while it is what the prelude defined.
struct ArrayIteration {
    /// `Array.prototype`, then the prototype of its iterators and the two above that: each
    /// with the structure it had.
    objects: [(u32, u32); 4],
    /// The slots of `Array.prototype[Symbol.iterator]` and the iterators' `next`.
    values: u32,
    next: u32,
}

/// What iterating a `Set`, a `Map` or a string does, while it is what the prelude defined.
struct CollectionIteration {
    /// The collection's (or string's) prototype, then the prototype of its iterators and
    /// the two above that: each with the structure it had.
    objects: [(u32, u32); 4],
    /// The slots of the prototype's `Symbol.iterator` and the iterators' `next`.
    values: u32,
    next: u32,
}

/// Cached `Date.prototype` shape and original `valueOf` / `[Symbol.toPrimitive]`
/// slots for numeric conversion of a plain `Date`.
#[derive(Clone, Copy)]
struct DateNumeric {
    proto: u32,
    shape: u32,
    value_of_slot: u32,
    value_of: Val,
    to_primitive_slot: u32,
    to_primitive: Val,
}

/// An iterator `""[Symbol.iterator]()` made, for its structure.
const PLAIN_STRING_ITERATOR: usize = 103;
/// The prelude's `flatten`.
const FLATTEN: usize = 104;
/// Template closures for `Function.prototype.bind`: constructible and non-constructible.
const BOUND_CONSTRUCTOR: usize = 105;
const BOUND_ARROW: usize = 106;
/// The prelude's `setArrayLength`.
const SET_ARRAY_LENGTH: usize = 107;
/// `RegExp` and its `get [Symbol.species]`, for `split` with a plain RegExp.
pub(super) const REGEXP_CLASS: usize = 115;
pub(super) const REGEXP_SPECIES_GETTER: usize = 116;
/// `bufferMaxBytes` (WeakMap), for `structuredClonePlain`.
pub(super) const BUFFER_MAX_BYTES: usize = 117;
/// Template descriptor objects for `Object.getOwnPropertyDescriptor`.
pub(super) const PLAIN_DATA_DESC: usize = 122;
pub(super) const PLAIN_ACCESSOR_DESC: usize = 123;
/// A `WeakRef` as `new WeakRef({})` makes it, and its private target slot.
pub(super) const PLAIN_WEAK_REF: usize = 124;
pub(super) const WEAK_REF_TARGET: usize = 125;
/// Iterator helper internals, for `Vm::iter_begin`.
pub(super) const HELPER_SLOT: usize = 126;
pub(super) const HELPER_NEXT: usize = 127;
pub(super) const HELPER_RETURN: usize = 128;
pub(crate) const HELPER_CLOSE_NORMAL: usize = 129;
pub(crate) const HELPER_CLOSE_ABRUPT: usize = 130;
pub(super) const PLAIN_HELPER_STATE: usize = 131;
pub(super) const PLAIN_ITER_RECORD: usize = 132;
const ERROR_TO_STRING: usize = 133;
/// Private mark on `arguments` objects (both plain and mapped).
const ARGUMENTS_TAG: usize = 134;
/// `TypedArray[Symbol.species]` getter, for `TypedArray.prototype.slice`.
pub(super) const TYPED_SPECIES_GETTER: usize = 135;
/// `JSON.rawJSON` brand, cycle error helper and `Object.keys`, for `Vm::json_stringify_replacer`.
pub(crate) const IS_RAW_JSON_SLOT: usize = 136;
pub(crate) const JSON_CIRCLE_ERROR: usize = 137;
pub(crate) const OBJECT_KEYS: usize = 138;
/// `Buffer`, `FastBuffer.prototype`, `FastBuffer` and `poolState`, for direct `Buffer` paths.
pub(super) const BUFFER_CTOR: usize = 139;
pub(super) const FAST_BUFFER_PROTO: usize = 140;
pub(super) const FAST_BUFFER_CTOR: usize = 141;
pub(super) const BUFFER_POOL_STATE: usize = 142;
/// What `Promise.withResolvers()` returns.
pub(super) const PLAIN_RESOLVERS: usize = 143;
/// The prelude's `proxyConstructor` and `proxyMethod`.
const PROXY_CONSTRUCTOR: usize = 144;
const PROXY_METHOD: usize = 145;
/// The private symbol an error has its source line and caret under: Node's `arrow_message_private_symbol`.
pub(crate) const ARROW_MESSAGE: usize = 146;
const PROXY_DEFINE: usize = 147;
/// The promise of an entry that awaits at its top level, from its beginning.
pub(crate) const ENTRY_PROMISE: usize = 148;
const INTRINSICS: usize = 149;
/// The most bytes `concat_few` joins on the stack.
const FEW: usize = 96;

/// Fixed-size table of prelude-registered intrinsics (`[Val; INTRINSICS]` exceeds std's
/// 32-element `Default` impl).
pub(crate) struct Intrinsics([Val; INTRINSICS]);

impl Default for Intrinsics {
    fn default() -> Self {
        Self([Val::UNDEFINED; INTRINSICS])
    }
}

impl std::ops::Deref for Intrinsics {
    type Target = [Val; INTRINSICS];
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Intrinsics {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// No object, where an object index is optional.
pub(crate) const NO_OBJECT: u32 = u32::MAX;
pub(crate) const NO_ARRAY: u32 = u32::MAX;

/// A function's name: that of one built in is a range of the program's pool, so that reading
/// the library allocates none.
#[derive(Clone, Debug)]
pub(crate) enum FnName {
    Pool(crate::value::Str),
    Own(Box<[u16]>),
}

impl FnName {
    /// `pool`: the units of the program's strings.
    pub(crate) fn units<'a>(&'a self, pool: &'a [u16]) -> &'a [u16] {
        match self {
            Self::Pool(name) => pool.get(name.start as usize..(name.start + name.len) as usize).unwrap_or_default(),
            Self::Own(name) => name,
        }
    }
}

/// What JavaScript sees of a function as a value, from the program.
#[derive(Clone, Debug)]
pub(crate) struct FnMeta {
    /// Its `name` property.
    pub name: FnName,
    /// Its `length` property.
    pub length: u32,
    /// Whether `new` can call it: it gets a `prototype` object.
    pub constructible: bool,
    /// Each evaluation makes a new function value.
    pub fresh: bool,
    /// A generator function.
    pub generator: bool,
    /// An async function.
    pub is_async: bool,
    /// Its source text (`None`: built in, shown as `[native code]`).
    pub source: Option<vela_ir::SourceText>,
    /// User code runs in the realm that created the function.
    pub realm_bound: bool,
    /// A sloppy function's missing receiver is the realm global.
    pub sloppy: bool,
}

/// What a built-in class does when called without `new`. Every other class throws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClassCall {
    /// Runs its constructor with no `this`: `String(x)`, `Number(x)`, `Array(n)`.
    Constructor,
    /// Constructs, as `new` would: `Error(message)`.
    Construct,
}

/// The error classes the VM instantiates, indexing `Heap::intrinsics`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ErrorKind {
    Error = 0,
    TypeError = 1,
    RangeError = 2,
    ReferenceError = 3,
    SyntaxError = 33,
}

impl ErrorKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            ErrorKind::Error => "Error",
            ErrorKind::TypeError => "TypeError",
            ErrorKind::RangeError => "RangeError",
            ErrorKind::ReferenceError => "ReferenceError",
            ErrorKind::SyntaxError => "SyntaxError",
        }
    }
}

/// An array: `len` elements in `Heap::slots` from `start`, with room for `capacity`.
#[derive(Clone, Copy, Debug, AnyBitPattern)]
pub(crate) struct ArrayRec {
    pub start: u32,
    pub len: u32,
    pub capacity: u32,
    /// `NOT_EXTENSIBLE`, `SEALED` and `FROZEN`: what `Object.freeze` and the like set.
    /// The fast paths leave any array with one set to the slow ones.
    pub flags: u16,
    /// Named and symbol-keyed own properties, and the indexes [INDEX_PROPS] tells of.
    /// `NO_OBJECT` until the first of either is set.
    pub props: u32,
}

/// An array's integrity, as `Object.preventExtensions`, `seal` and `freeze` set it.
pub(crate) const NOT_EXTENSIBLE: u16 = 1;
pub(crate) const SEALED: u16 = 2;
pub(crate) const FROZEN: u16 = 4;
/// The array has or had a hole: the prelude checks `i in a` where it must skip them.
/// Only `fill` of the whole array clears it. Fast writes leave such arrays to the slow paths.
pub(crate) const HOLEY: u16 = 8;
/// The array is a `Map`'s or `Set`'s store (see `collections`).
pub(crate) const COLLECTION: u16 = 16;
/// The array's prototype is not `Array.prototype` (an instance of a subclass of `Array`):
/// it is its property object's prototype. Fast paths leave such arrays to the slow ones.
pub(crate) const CUSTOM_PROTO: u16 = 32;
/// An index has an accessor, or attributes other than an ordinary element's. It lives on
/// `props`; the element slot is a hole, so the packed read misses it and the slow path
/// finds it there.
const INDEX_PROPS: u16 = 64;
/// `length` is read-only (a frozen array's is without it).
const LENGTH_FIXED: u16 = 128;
/// The array's elements and length are in `Heap::sparse`, and its record has none.
pub(crate) const SPARSE: u16 = 256;
/// What `Object.freeze` and the like set.
const INTEGRITY: u16 = NOT_EXTENSIBLE | SEALED | FROZEN;






/// A getter, setter, or Proxy trap call an access needs: the function, its `this`, and
/// up to 4 arguments.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pending {
    pub function: Val,
    pub this: Val,
    pub args: [Val; 4],
    pub argc: u8,
    /// Whether the instruction runs again with the result, which is not its own (a key).
    pub again: bool,
}

impl Pending {
    pub(crate) fn getter(function: Val, this: Val) -> Self {
        Self {
            function,
            this,
            args: [Val::UNDEFINED; 4],
            argc: 0,
            again: false,
        }
    }

    pub(crate) fn setter(function: Val, this: Val, value: Val) -> Self {
        Self {
            function,
            this,
            args: [value, Val::UNDEFINED, Val::UNDEFINED, Val::UNDEFINED],
            argc: 1,
            again: false,
        }
    }

    pub(crate) fn call(function: Val, this: Val, slice: &[Val]) -> Self {
        let mut args = [Val::UNDEFINED; 4];
        let n = slice.len().min(4);
        args[..n].copy_from_slice(&slice[..n]);
        Self {
            function,
            this,
            args,
            argc: n as u8,
            again: false,
        }
    }

    pub(crate) fn args(&self) -> &[Val] {
        &self.args[..self.argc as usize]
    }
}

/// The most slots an array may have. A longer one, up to JavaScript's 2^32 - 1, is sparse.
pub(crate) const MAX_ARRAY: u32 = 1 << 26;

/// `key` as an array index, when it is a number that names one.
#[inline(always)]
pub(crate) fn array_index(key: Val) -> Option<u32> {
    let n = key.as_num()?;
    let i = n as u32;
    (f64::from(i) == n && i != u32::MAX).then_some(i)
}

/// How many places `Heap::key_atoms` has, as a power of two.
const KEY_BITS: u32 = 10;

/// The place of `key` in `Heap::key_atoms`.
#[inline(always)]
fn key_place(key: Val) -> usize {
    (key.raw_bits().wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - KEY_BITS)) as usize
}

/// A property name that is an array index: canonical digits, below 2^32 - 1.
fn index_name(name: &[u16]) -> Option<u32> {
    if name.is_empty() || name.len() > 10 || (name.len() > 1 && name[0] == u16::from(b'0')) {
        return None;
    }
    let mut n: u64 = 0;
    for &unit in name {
        let digit = unit.checked_sub(u16::from(b'0')).filter(|&d| d < 10)?;
        n = n * 10 + u64::from(digit);
    }
    u32::try_from(n).ok().filter(|&i| i != u32::MAX)
}

pub(crate) use crate::cache::{ABSENT, ARRAYS, CHAIN_COUNT, CHAIN_ID, COUNT, COUNTED, ENTRY, ENTRY_ATOM, ENTRY_IC, ENTRY_SHAPE, HASH_ATOM, HASH_SHAPE, Ic, SHARED_AT, SHARED_SHIFT, STRINGS};

/// `value` as an array's `length`.
fn array_length(value: Val) -> Result<u32, Fault> {
    let whole = |n: &f64| n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(n);
    value.as_num().filter(whole).map(|n| n as u32).ok_or(Fault::ArrayLength)
}

/// How [`copy_data`](Heap::copy_data) gives the target a property.
#[derive(Clone, Copy)]
pub(crate) enum Copying<'a> {
    /// Object spread and rest: it is defined, unless it is one of these.
    Define(&'a [u32]),
    /// `Object.assign`.
    Set,
}

/// What an inherited array property does to a write on the receiver.
enum ArrayProtoSet {
    /// Not an own index or length: keep walking.
    Continue,
    /// A writable inherited data property: the receiver gets its own.
    AddOwn,
    /// A setter ran.
    Done(Ic),
}
use crate::cache::{self, Chain, Chains, Shared};

/// Property names made at run time (computed keys), numbered after the program's.
#[derive(Default)]
pub(crate) struct Atoms {
    ids: HashMap<Box<[u16]>, u32>,
    names: Vec<Box<[u16]>>,
}

impl Atoms {
    // A new batch of bytecode must number its property names after all
    // computed keys and symbols already in use by the running heap.
    pub(crate) fn append_to(&self, out: &mut crate::load::Lowered) {
        for name in &self.names {
            let atom = out.atoms.add(name);
            // A symbol's is found by no name.
            if self.ids.get(name) == Some(&atom) {
                out.atoms.enter(atom);
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        self.ids.clear();
        self.names.clear();
    }

    /// The number of `name`, if it has one.
    fn find(&self, pool: Pool<'_>, name: &[u16]) -> Option<u32> {
        pool.atoms.find(name).or_else(|| self.ids.get(name).copied())
    }

    fn intern(&mut self, pool: Pool<'_>, name: &[u16]) -> u32 {
        if let Some(id) = self.find(pool, name) {
            return id;
        }
        let id = (pool.atoms.len() + self.names.len()) as u32;
        self.names.push(name.into());
        self.ids.insert(name.into(), id);
        id
    }

    /// A new atom no name finds: a symbol's.
    fn unique(&mut self, pool: Pool<'_>, description: &[u16]) -> u32 {
        let id = (pool.atoms.len() + self.names.len()) as u32;
        self.names.push(description.into());
        id
    }

    pub(crate) fn name<'a>(&'a self, pool: Pool<'a>, atom: u32) -> &'a [u16] {
        let atom = atom as usize;
        match pool.atoms.get(atom) {
            Some(name) => name,
            None => self
                .names
                .get(atom - pool.atoms.len())
                .map_or(&[], |name| name),
        }
    }
}

#[derive(Clone, Copy, Debug, AnyBitPattern)]
pub(crate) struct ClosureRec {
    /// Stack traces need identity even after a collected closure's slot is reused.
    pub identity: u64,
    pub func: u32,
    /// The object holding its properties (see `Heap::function_object`), or `NO_OBJECT`.
    pub props: u32,
    /// The captured cells, in `Heap::captured`.
    pub caps_start: u32,
    pub caps_len: u32,
    pub caps_capacity: u32,
    /// The array `[target, thisArg, name, length, ...bound]` of a function `Heap::bind_function` made,
    /// else `NO_ARRAY`.
    pub bound: u32,
    /// The `vm` context active when this closure was made, or `undefined` for the main realm.
    pub realm: crate::value::Val,
}

/// Structured V8 CallSite parts interned on the heap for one run.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FrameRecord {
    pub type_name: Option<Box<str>>,
    pub function_name: Option<Box<str>>,
    pub method_name: Option<Box<str>>,
    pub file: Box<str>,
    pub line: u32,
    pub column: u32,
    pub is_constructor: bool,
    pub is_async: bool,
    pub is_toplevel: bool,
    pub is_eval: bool,
}

impl FrameRecord {
    /// The frame of built-in `name` called on a `type_name`.
    pub(crate) fn method(type_name: &str, name: &str) -> Self {
        Self {
            type_name: Some(type_name.into()),
            function_name: Some(name.into()),
            method_name: Some(name.into()),
            file: crate::StackFrame::NO_FILE.into(),
            line: 0,
            column: 0,
            is_constructor: false,
            is_async: false,
            is_toplevel: false,
            is_eval: false,
        }
    }

    pub(crate) fn from_frame(frame: &crate::StackFrame) -> Self {
        Self {
            type_name: frame.type_name.as_deref().map(Box::from),
            function_name: frame.function_name.as_deref().map(Box::from),
            method_name: frame.method_name.as_deref().map(Box::from),
            file: frame.file.as_str().into(),
            line: frame.line,
            column: frame.column,
            is_constructor: frame.is_constructor,
            is_async: frame.is_async,
            is_toplevel: frame.is_toplevel,
            is_eval: frame.is_eval,
        }
    }

    pub(crate) fn to_frame(&self, len: u32) -> crate::StackFrame {
        crate::StackFrame::from_parts(
            self.type_name.as_deref().map(str::to_string),
            self.function_name.as_deref().map(str::to_string),
            self.method_name.as_deref().map(str::to_string),
            self.file.to_string(),
            self.line,
            self.column,
            len,
            self.is_constructor,
            self.is_async,
            self.is_toplevel,
            self.is_eval,
        )
    }
}

/// Interned stack frame records and their pre-formatted V8 text, alive for one heap.
#[derive(Default)]
pub(crate) struct FrameTable {
    items: Vec<(FrameRecord, Box<str>)>,
    index: HashMap<FrameRecord, u32>,
}

impl FrameTable {
    pub(crate) fn clear(&mut self) {
        self.items.clear();
        self.index.clear();
    }

    pub(crate) fn intern(&mut self, record: FrameRecord) -> u32 {
        if let Some(&id) = self.index.get(&record) {
            return id;
        }
        let text = crate::StackFrame::format_parts(
            record.type_name.as_deref(),
            record.function_name.as_deref(),
            record.method_name.as_deref(),
            &record.file,
            record.line,
            record.column,
            record.is_constructor,
            record.is_async,
            record.is_toplevel,
        );
        let id = self.items.len() as u32;
        self.items.push((record.clone(), text.into()));
        self.index.insert(record, id);
        id
    }

    pub(crate) fn intern_frame(&mut self, frame: &crate::StackFrame) -> u32 {
        self.intern(FrameRecord::from_frame(frame))
    }

    pub(crate) fn get(&self, id: u32) -> Option<(&FrameRecord, &str)> {
        self.items.get(id as usize).map(|(rec, text)| (rec, text.as_ref()))
    }

    pub(crate) fn text(&self, id: u32) -> Option<&str> {
        self.items.get(id as usize).map(|(_, text)| text.as_ref())
    }
}

const NAME_U16: &[u16] = &[b'n' as u16, b'a' as u16, b'm' as u16, b'e' as u16];

/// Allocation-free key identifying a method frame's receiver type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ReceiverTypeKey {
    Proxy,
    Arguments,
    Array,
    Object,
    Function,
    /// A function or class constructor by global function id.
    FnId(u32),
    /// A `Symbol.toStringTag` string: program constant, inline short string, or interned atom.
    TagConst(u32),
    TagShort([u8; MAX_SHORT]),
    TagAtom(u32),
}

/// Everything an execution allocates. Reset at the start of each top-level call, keeping
/// capacity, so a warmed-up VM does not allocate.
#[derive(Default)]
pub(crate) struct Heap {
    /// What [Heap::world] gave, or 0.
    world: u64,
    /// The closures compiled code compares with, which are kept so that it can.
    pub(crate) held: Vec<Val>,
    /// The Rust values host objects carry.
    pub(crate) hosted: hosted::Hosted,
    /// The snapshot a host function asked for.
    dump: Option<Box<dump::Dump>>,
    /// What to do when the heap is full.
    near_limit: Option<dump::NearLimit>,
    /// How far the heap may go over its limit, by the snapshots made there.
    headroom: usize,
    /// `ArrayBuffer` bytes and the views over them.
    pub(crate) buffers: buffers::Buffers,
    /// The BigInts too big for a value.
    bigints: bigint::Bigints,
    /// The regular expressions compiled so far.
    regexps: regexp::Regexps,
    /// Legacy `RegExp` static state (`input`/`$_`, `lastMatch`/`$&`, ..., `$1`..`$9`). Roots.
    regexp_legacy: regexp::RegExpLegacy,
    /// The local time zone `Date` uses, read from the system the first time it needs it.
    zone: Option<jiff::tz::TimeZone>,
    /// Last named time zone resolved by `date_format`, avoiding repeated database lookups.
    cached_zone: Option<(String, jiff::tz::TimeZone)>,
    zone_span: date::ZoneSpan,
    /// The zone was set, and the prelude still has the names of the one before.
    pub(crate) zone_renamed: bool,
    /// How many deletes there were, so that a `for...in` knows when to look for its keys.
    pub(crate) deletions: u64,
    for_in_cache: ForInCache,
    collators: locale::Collators,
    /// What the prelude registered (see [`ARRAY_PROTO`]); `undefined` before. Roots.
    pub(crate) intrinsics: Intrinsics,
    /// See [Heap::iterates_plainly].
    array_iteration: Option<ArrayIteration>,
    /// See [Heap::plain_array_text].
    array_text_guard: Option<ArrayText>,
    /// The shape of the last function `bind` was called on, and the slots there of its
    /// `name` and `length`, both data.
    bind_shape: (u32, u32, u32),
    /// The structure of `String.prototype` when last asked, and the places of the methods
    /// `unit_at` stands for.
    unit_shape: (u32, [u32; 2]),
    /// Those methods, once seen to be the built-in ones; else, and after each collection,
    /// `UNINIT`, which no property is.
    unit_methods: [Val; 2],
    /// See [Heap::set_iterates_plainly].
    set_iteration: Option<CollectionIteration>,
    /// See [Heap::map_iterates_plainly].
    map_iteration: Option<CollectionIteration>,
    /// See [Heap::plain_iterable].
    string_iteration: Option<CollectionIteration>,
    /// See [Heap::plain_date_number].
    date_numeric: Option<DateNumeric>,
    /// Immutable VM-lifetime metadata for `Heap::structured_clone_plain`.
    clone_meta: Option<clone::CloneMeta>,
    /// Reusable piece ranges for `Heap::split`.
    split_parts: Vec<(usize, usize)>,
    /// Direct-mapped cache for `String.prototype.split` on literal or short strings.
    split_cache: SplitCache,
    /// The built-in functions the VM can do itself, by function id.
    direct: Vec<Option<direct::Entry>>,
    /// Functions called lately.
    pub(crate) targets: targets::Targets,
    /// The structure of the `Map` or `Set` iterator stepped last, and where it has its
    /// store, position and kind (structures are never freed).
    stepped: (u32, [u32; 3]),
    /// Why the last of them failed (see [`direct::Leaf`]).
    pub(crate) failed: Option<RunError>,
    /// The atoms of strings `key` met since the last collection, by the string's value: a
    /// place for each is its hash.
    key_atoms: Vec<(u64, u32)>,
    /// `Array.prototype` or `Object.prototype` has had an index property: reading or
    /// writing an index an array lacks must look up the chain. Never cleared.
    pub(crate) proto_indices: bool,
    /// The object `new` made last and the constructor it calls, until the construction
    /// ends: what `new.target` is in a function whose `this` is that object. Roots.
    pub(crate) constructing: Option<(Val, Val)>,
    /// The next call with this receiver is `new` or `super()`, so it initializes that
    /// object. `Error.call(this)` is not one: `Error` then makes a new error.
    pub(crate) construct_call: bool,
    /// The `Atomics.wait` under way, which sleeps for a while at a time.
    pub(crate) waiting: Option<buffers::Waiting>,
    /// `Math.random`'s state.
    random: crate::random::Random,
    /// The getter or setter call the last access needs (see `Fault::AccessorCall`).
    pub(crate) pending: Option<Pending>,
    /// The host's handle stack (`api::Cx::push_handle`): values native code holds across
    /// calls into JavaScript. Roots.
    pub(crate) handles: Vec<Val>,
    /// What the scope closed last held, and where it began ([Heap::close_handles]). Not roots.
    lapsed: (usize, Vec<Val>),
    /// Which caches of inherited properties still hold.
    chains: Chains,
    /// The lookups all sites share.
    shared: Shared,
    /// The writes found last, which all sites and computed keys share.
    written: Shared,
    /// The structure of the generator function called last and the slot of its `prototype`.
    generator_function: (u32, u32),
    /// Symbols: each one's description (a string or `undefined`) and the atom it is as a
    /// property key. Never collected.
    symbols: Vec<(Val, u32)>,
    /// The symbol each symbol atom is, to tell symbol keys from names.
    symbol_atoms: HashMap<u32, u32>,
    /// Symbols only the prelude holds (its private slots): no listing shows them.
    private_atoms: HashSet<u32>,
    /// Collection records, and the record of each `Map` and `Set` store's array id.
    stores: collections::Stores,
    plans: plans::Plans,
    /// What the collector holds weakly.
    weak: weak::Weak,
    /// Generators' stacks (see `task`).
    pub(crate) tasks: crate::task::Tasks,
    /// Promises' records and the microtask queue (see `promise`).
    pub(crate) promises: promise::Promises,
    /// Proxy records, indexed by `ObjectRec::proxy`.
    proxies: Vec<ProxyRec>,
    /// Those of `proxies` whose proxy is gone.
    free_proxies: Vec<u32>,
    links: Links,
    /// See `Heap::proxy_trap_atoms`.
    proxy_traps: Option<[u32; 5]>,
    /// `setTimeout`'s schedule (see `timers`).
    pub(crate) timers: timers::Timers,
    /// Pending host calls that must not keep the event loop alive (`unref`'d handles).
    pub(crate) unref_host: i32,
    /// The empty structure of `{}`: inheriting from `Object.prototype` once the prelude
    /// registered it, `ROOT` before.
    object_root: u32,
    /// The structure of proxies, which no other object has. No cache is made for it, so what
    /// compares structures with a cache's need not ask whether the object is a proxy.
    proxy_shape: u32,
    /// The property objects of functions without a closure record, by function id.
    fn_objects: Vec<u32>,
    /// One closure per non-fresh function and `vm` realm, so reading a declaration twice
    /// returns the same function. Keyed by function id and the realm value's bits.
    pub(crate) realm_fns: HashMap<(u32, u64), Val>,
    /// Shapes store property object ids. Preserve the original callable or array
    /// installed as a prototype, including captured closures.
    callable_protos: HashMap<u32, Val>,
    /// Elements of the arrays [SPARSE] tells of.
    sparse: HashMap<u32, sparse::Sparse>,
    /// The keys of `callable_protos` that stand for arrays: few, usually none, so
    /// `chain_has_array` answers without hashing.
    array_protos: Vec<u32>,
    /// The built-in classes callable without `new`, by object index. The prelude's
    /// classes are globals, so their indices are never reused.
    /// The structure of an `arguments` object, by how many arguments; `NO_SHAPE` before one was made.
    arguments_shapes: Vec<(u32, u32)>,
    pub(crate) units: Chunks<u16>,
    /// The same for strings whose units all fit in a byte.
    bytes: Chunks<u8>,
    pub(crate) blocks: Slab<Block>,
    pub(crate) cells: Slab<Val>,
    pub(crate) closures: Slab<ClosureRec>,
    last_closure: u64,
    pub(crate) captured: Chunks<u32>,
    pub(crate) objects: Slab<ObjectRec>,
    pub(crate) arrays: Slab<ArrayRec>,
    /// Objects' property values and arrays' elements.
    pub(crate) slots: Chunks<Val>,
    pub(crate) shapes: Shapes,
    pub(crate) atoms: Atoms,
    /// A computed key's units, kept for its capacity.
    key: Vec<u16>,
    /// Reusable scratch buffers for `Heap::json_plain` and `Vm::json_stringify_replacer`.
    pub(crate) json_buffers: Option<Box<json::JsonBuffers>>,
    layouts: serialize::Layouts,
    /// The last one-byte string a pattern ran on, as bits, and its units widened for the
    /// pattern engine: a loop over one string's matches widens it once. Until the next
    /// collection, which may give its block to another string.
    regexp_text: (u64, Vec<u16>),
    /// Steps left of the run's budget ([crate::Limits]), beyond those the running
    /// interpreter took. Matching a regular expression spends them too.
    pub(crate) steps: u64,
    /// The last structure found to have none of the slots built-in classes tell their objects
    /// by (see `object_tag`).
    untagged: u32,
    /// For sets, then maps: the structure of the last found to iterate as the prelude
    /// defines, and its store's slot (see `plain_store`).
    plain_shapes: [Option<(u32, u32)>; 2],
    /// Flat match ranges reused by `Heap::replaced`.
    pub(crate) replace_matches: Vec<usize>,
    /// Reusable narrow-or-wide string builder for `replace` / `replaceAll`.
    pub(crate) text_buf: TextBuf,
    /// Cells `0..globals` are the module globals: always live.
    globals: u32,
    pub(crate) interactive_cells: Vec<Val>,
    /// The string constants of code loaded at runtime: equal ones are one string.
    pub(crate) literals: crate::FastMap<Box<[u16]>, Val>,
    /// Metadata for functions loaded dynamically via `eval` / `Function`, indexed by
    /// `func_id - main_program.fn_meta.len()`.
    pub(crate) dyn_fn_meta: Vec<FnMeta>,
    /// The id of the first function loaded at runtime, `dyn_fn_meta`'s first.
    pub(crate) dyn_fn_base: u32,
    /// The objects that are made but for what tells them apart: see [Ready].
    ready: Ready,
    /// Bytes allocated since the last collection, and the amount that makes one due.
    allocated: usize,
    /// Bytes the last collection left, and all those allocated before it.
    live: usize,
    allocated_before: usize,
    trigger: usize,
    /// The block that makes one due.
    block_limit: usize,
    /// Collect at every safe point: for testing the collector.
    pub(crate) stress: bool,
    /// Interned stack frame records and their formatted text, alive for this heap.
    pub(crate) frames: FrameTable,
    /// Marking's to-do list, kept for its capacity.
    work: Vec<Val>,
    pub(crate) collections: u64,
    /// The collections since the host took them last, when it wants to hear of them.
    pub(crate) tracked: Option<Vec<Collection>>,
}

/// One collection, as the host hears of it ([crate::Cx::track_collections]).
#[derive(Clone, Copy, Debug)]
pub struct Collection {
    pub began: crate::Instant,
    pub took: std::time::Duration,
    /// The program asked for it.
    pub requested: bool,
    /// The heap when it began and when it was done.
    pub before: HeapStatistics,
    pub after: HeapStatistics,
}

/// Reusable output builder for string assembly (`replace`, `replaceAll`): stays in bytes
/// while every appended unit is below 256, widening once if a unit above 255 arrives.
#[derive(Default)]
pub(crate) struct TextBuf {
    bytes: Vec<u8>,
    units: Vec<u16>,
    wide: bool,
}

impl TextBuf {
    pub(crate) fn clear(&mut self) {
        self.bytes.clear();
        self.units.clear();
        self.wide = false;
    }

    pub(crate) fn reserve(&mut self, len: usize) {
        if self.wide {
            self.units.reserve(len);
        } else {
            self.bytes.reserve(len);
        }
    }

    fn widen(&mut self, extra: usize) {
        self.units.clear();
        self.units.reserve(self.bytes.len() + extra);
        self.units.extend(self.bytes.iter().map(|&b| u16::from(b)));
        self.bytes.clear();
        self.wide = true;
    }

    pub(crate) fn push_byte(&mut self, b: u8) {
        if self.wide {
            self.units.push(u16::from(b));
        } else {
            self.bytes.push(b);
        }
    }

    pub(crate) fn push_bytes(&mut self, src: &[u8]) {
        if self.wide {
            self.units.extend(src.iter().map(|&b| u16::from(b)));
        } else {
            self.bytes.extend_from_slice(src);
        }
    }

    pub(crate) fn push_units(&mut self, src: &[u16]) {
        if !self.wide {
            if is_narrow(src) {
                // Appended at once: nothing to zero first.
                self.bytes.extend(src.iter().map(|&unit| unit as u8));
                return;
            }
            self.widen(src.len());
        }
        self.units.extend_from_slice(src);
    }

    pub(crate) fn push_str(&mut self, u: Units<'_>) {
        match u.view() {
            View::One(bytes) => self.push_bytes(bytes),
            View::Two(words) => self.push_units(words),
        }
    }

    pub(crate) fn push_part(&mut self, u: Units<'_>, range: std::ops::Range<usize>) {
        match u.view() {
            View::One(bytes) => self.push_bytes(&bytes[range]),
            View::Two(words) => self.push_units(&words[range]),
        }
    }

    pub(crate) fn finish(self, heap: &mut Heap) -> Result<Val, RunError> {
        let out = if self.wide {
            heap.alloc_str(&self.units)
        } else {
            heap.alloc_bytes(&self.bytes)
        };
        if self.bytes.capacity() <= 65536 && self.units.capacity() <= 32768 {
            heap.text_buf = self;
        }
        out
    }
}

/// Direct-mapped cache for `String.prototype.split` on literal or short strings without a limit.
#[derive(Default)]
struct SplitCache {
    entries: Vec<SplitEntry>,
}

#[derive(Default)]
struct SplitEntry {
    text: u64,
    sep: u64,
    parts: Vec<Val>,
}

impl SplitCache {
    const SIZE: usize = 16;
    const MAX_PARTS: usize = 128;

    #[inline(always)]
    fn slot(text: u64, sep: u64) -> usize {
        ((text.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ sep.wrapping_mul(0xBF58_476D_1CE4_E5B9)) >> 60) as usize
    }

    #[inline(always)]
    fn find(&self, text: Val, sep: Val) -> Option<usize> {
        let (t, s) = (text.raw_bits(), sep.raw_bits());
        let index = Self::slot(t, s);
        let entry = self.entries.get(index)?;
        (entry.text == t && entry.sep == s).then_some(index)
    }

    fn take_parts(&mut self, index: usize) -> Vec<Val> {
        std::mem::take(&mut self.entries[index].parts)
    }

    fn restore_parts(&mut self, index: usize, parts: Vec<Val>) {
        self.entries[index].parts = parts;
    }

    fn store(&mut self, text: Val, sep: Val, parts: &[Val]) {
        if parts.len() > Self::MAX_PARTS {
            return;
        }
        if self.entries.is_empty() {
            self.entries.resize_with(Self::SIZE, SplitEntry::default);
        }
        let (t, s) = (text.raw_bits(), sep.raw_bits());
        let entry = &mut self.entries[Self::slot(t, s)];
        entry.text = t;
        entry.sep = s;
        entry.parts.clear();
        entry.parts.extend_from_slice(parts);
    }

    /// Empties all cached entries while keeping their piece buffers for reuse.
    fn clear(&mut self) {
        for entry in &mut self.entries {
            entry.text = 0;
            entry.sep = 0;
            entry.parts.clear();
        }
    }
}

/// The `for...in` key arrays of objects whose prototypes give no keys, by structure, each
/// with what it assumes of the prototypes. Cleared on collection.
#[derive(Default)]
struct ForInCache {
    entries: Vec<(u32, Chain, Val)>,
}

impl ForInCache {
    const BITS: u32 = 8;

    #[inline(always)]
    fn slot(shape: u32) -> usize {
        (shape.wrapping_mul(0x9E37_79B1) >> (32 - Self::BITS)) as usize
    }

    #[inline(always)]
    fn get(&self, shape: u32) -> Option<(Chain, Val)> {
        let &(held, chain, keys) = self.entries.get(Self::slot(shape))?;
        (held == shape).then_some((chain, keys))
    }

    fn put(&mut self, shape: u32, chain: Chain, keys: Val) {
        if self.entries.is_empty() {
            self.entries.resize(1 << Self::BITS, (NO_SHAPE, Chain::NEVER, Val::UNDEFINED));
        }
        self.entries[Self::slot(shape)] = (shape, chain, keys);
    }
}

impl Heap {
    /// A number that no other heap has, and that this one has until it is reset: what is known
    /// of its structures holds for as long.
    pub(crate) fn world(&mut self) -> u64 {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        if self.world == 0 {
            self.world = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        self.world
    }

    /// Empties the heap for a new top-level call and creates `globals` uninitialized cells.
    pub(crate) fn reset(&mut self, globals: u32) {
        self.world = 0;
        self.held.clear();
        *self.intrinsics = [Val::UNDEFINED; INTRINSICS];
        self.array_iteration = None;
        self.array_text_guard = None;
        self.bind_shape = (NO_SHAPE, 0, 0);
        self.unit_shape = (NO_SHAPE, [0; 2]);
        self.unit_methods = [Val::UNINIT; 2];
        self.set_iteration = None;
        self.map_iteration = None;
        self.string_iteration = None;
        self.date_numeric = None;
        self.regexps.clear_literals();
        self.clone_meta = None;
        self.cached_zone = None;
        self.split_parts.clear();
        self.split_cache.clear();
        self.plans.clear();
        self.for_in_cache.entries.clear();
        self.replace_matches.clear();
        self.text_buf.clear();
        self.direct.clear();
        self.targets.clear();
        self.stepped = (NO_SHAPE, [0; 3]);
        self.untagged = NO_SHAPE;
        self.plain_shapes = [None; 2];
        self.failed = None;
        self.proto_indices = false;
        self.key_atoms.clear();
        self.json_buffers = None;
        self.layouts.clear();
        self.handles.clear();
        self.lapsed.1.clear();
        self.arguments_shapes.clear();
        self.fn_objects.clear();
        self.realm_fns.clear();
        self.callable_protos.clear();
        self.sparse.clear();
        self.array_protos.clear();
        self.object_root = ROOT;
        self.symbols.clear();
        self.symbol_atoms.clear();
        self.private_atoms.clear();
        self.stores.clear();
        self.weak.clear();
        self.tasks.clear();
        self.promises.clear();
        self.proxies.clear();
        self.free_proxies.clear();
        self.links.clear();
        self.proxy_traps = None;
        self.timers.clear();
        self.unref_host = 0;
        self.constructing = None;
        self.construct_call = false;
        self.stop_waiting();
        self.hosted.clear();
        self.dump = None;
        self.near_limit = None;
        self.headroom = 0;
        self.buffers.clear();
        self.bigints.clear();
        self.units.clear();
        self.bytes.clear();
        self.regexp_text = (0, Vec::new());
        self.regexp_legacy = Default::default();
        self.blocks.clear();
        self.cells.clear();
        self.closures.clear();
        self.captured.clear();
        self.objects.clear();
        if self.objects.items.is_empty() {
            self.objects.make_room();
        }
        self.ready.clear();
        self.arrays.clear();
        self.slots.clear();
        self.shapes.reset();
        self.proxy_shape = self.shapes.lone(NO_PROTO, true);
        self.chains.clear();
        self.shared.clear();
        self.written.clear();
        self.generator_function = (NO_SHAPE, 0);
        self.atoms.clear();
        for _ in 0..globals {
            self.cells.alloc(Val::UNINIT);
        }
        self.globals = globals;
        self.interactive_cells.clear();
        self.literals.clear();
        self.dyn_fn_meta.clear();
        self.frames.clear();
        self.allocated = 0;
        self.live = 0;
        self.allocated_before = 0;
        self.trigger = MIN_TRIGGER;
        self.block_limit = block_budget(0);
        self.collections = 0;
        self.tracked = None;
    }

    pub(crate) fn take_text_buf(&mut self, reserve: usize) -> TextBuf {
        let mut buf = std::mem::take(&mut self.text_buf);
        buf.clear();
        buf.reserve(reserve);
        buf
    }

    pub(crate) fn put_replace_matches(&mut self, buf: Vec<usize>) {
        if buf.capacity() <= 4096 {
            self.replace_matches = buf;
        }
    }

    /// What the heap holds now: as in V8, what died since the last collection included.
    pub(crate) fn statistics(&self) -> HeapStatistics {
        let external = self.buffers.bytes();
        let used = (self.live + self.allocated).saturating_sub(external);
        let pages = self.units.page_bytes() + self.bytes.page_bytes() + self.captured.page_bytes() + self.slots.page_bytes();
        let records = self.blocks.bytes() + self.closures.bytes() + self.cells.bytes() + self.objects.bytes() + self.arrays.bytes();
        HeapStatistics {
            total: used.max(pages + records),
            used,
            external,
            buffers: self.buffers.held(),
            allocated: self.allocated_before + self.allocated,
        }
    }

    pub(crate) fn request_collection(&mut self) {
        self.trigger = 0;
    }

    /// The host took `bytes` for what an object carries.
    pub(crate) fn count_outside(&mut self, bytes: usize) {
        self.allocated += bytes;
    }

    /// Whether a collection is due at the next safe point.
    #[inline(always)]
    pub(crate) fn due(&self) -> bool {
        // Under stress, at the first safe point after any allocation: a collection where
        // nothing was allocated finds what the last one found.
        self.allocated >= self.trigger || (self.stress && self.allocated > 0)
    }

    pub(crate) fn new_cell(&mut self) -> Val {
        self.allocated += size_of::<Val>();
        Val::cell(self.cells.alloc(Val::UNINIT))
    }

    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn try_new_cell(&mut self) -> Option<Val> {
        let index = self.cells.try_alloc(Val::UNINIT)?;
        self.allocated += size_of::<Val>();
        Some(Val::cell(index))
    }

    #[inline]
    pub(crate) fn cell_mut(&mut self, index: u32) -> Option<&mut Val> {
        self.cells.get_mut(index)
    }

    pub(crate) fn closure(&self, index: u32) -> Option<ClosureRec> {
        self.closures.get(index).copied()
    }

    /// The `len` cells from `start` on.
    #[inline(always)]
    pub(crate) fn captures_at(&self, start: u32, len: usize) -> Option<&[u32]> {
        self.captured.data.get(start as usize..start as usize + len)
    }

    /// What a call of `target` gives when that is only to read a captured variable that is set.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn returned(&self, target: targets::Target) -> Option<Val> {
        let at = u32::from(target.returns).checked_sub(1)?;
        let &cell = self.captured.data.get((target.caps_start + at) as usize)?;
        self.cells.get(cell).copied().filter(|&value| value != Val::UNINIT)
    }

    /// The cells a closure captured.
    pub(crate) fn captures(&self, rec: ClosureRec) -> Option<&[u32]> {
        let start = rec.caps_start as usize;
        self.captured.data.get(start..start + rec.caps_len as usize)
    }

    /// A closure of the main realm's that captures these cells, without growing anything.
    pub(crate) fn try_new_closure(&mut self, func: u32, cells: &[Val]) -> Option<Val> {
        let (start, capacity) = self.try_reserve_closure(cells.len())?;
        for (at, cell) in cells.iter().enumerate() {
            self.set_capture(start, at, cell.as_cell()?)?;
        }
        self.finish_closure(func, start, cells.len() as u32, capacity, Val::UNDEFINED)
    }

    pub(crate) fn new_closure(&mut self, func: u32, cells: &[u32]) -> Result<Val, RunError> {
        self.new_closure_in(func, cells, crate::value::Val::UNDEFINED)
    }

    pub(crate) fn new_closure_in(&mut self, func: u32, cells: &[u32], realm: crate::value::Val) -> Result<Val, RunError> {
        let (start, capacity) = if cells.is_empty() { (0, 0) } else { self.captured.alloc(cells.len())? };
        self.captured.data[start as usize..start as usize + cells.len()].copy_from_slice(cells);
        self.allocated += size_of::<ClosureRec>() + size_of_val(cells);
        self.last_closure += 1;
        let rec = ClosureRec {
            identity: self.last_closure,
            func,
            props: NO_OBJECT,
            caps_start: start,
            caps_len: cells.len() as u32,
            caps_capacity: capacity,
            bound: NO_ARRAY,
            realm,
        };
        Ok(Val::closure(self.closures.alloc(rec)))
    }

    /// Room for a closure capturing `len` cells, without growing anything (for the
    /// threaded fast path): the capture chunk's start and capacity. Fill it with
    /// [`Heap::set_capture`], then [`Heap::finish_closure`].
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn try_reserve_closure(&mut self, len: usize) -> Option<(u32, u32)> {
        let slab = &self.closures;
        if slab.full() {
            return None;
        }
        if len == 0 { Some((0, 0)) } else { self.captured.try_alloc(len) }
    }

    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn set_capture(&mut self, start: u32, i: usize, cell: u32) -> Option<()> {
        *self.captured.data.get_mut(start as usize + i)? = cell;
        Some(())
    }

    /// The closure over a chunk from `try_reserve_closure`.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn finish_closure(
        &mut self,
        func: u32,
        start: u32,
        len: u32,
        capacity: u32,
        realm: crate::value::Val,
    ) -> Option<Val> {
        self.last_closure += 1;
        let rec = ClosureRec {
            identity: self.last_closure,
            func,
            props: NO_OBJECT,
            caps_start: start,
            caps_len: len,
            caps_capacity: capacity,
            bound: NO_ARRAY,
            realm,
        };
        // Never fails after `try_reserve_closure`, which checked for room. Not giving the
        // chunk back if it did: `release` may grow a free list, a call. At worst the chunk
        // goes unused until the next reset.
        let index = self.closures.try_alloc(rec)?;
        self.allocated += size_of::<ClosureRec>() + len as usize * size_of::<u32>();
        Some(Val::closure(index))
    }

    /// A new string block for `n` units, `wide` ones or bytes, with room to grow.
    fn new_block(&mut self, n: usize, wide: bool) -> Result<u32, RunError> {
        if n > MAX_STR_LEN {
            return Err(RunError::Fault(Fault::StringTooLong));
        }
        let most = if wide { Chunks::<u16>::PAGE } else { Chunks::<u8>::PAGE };
        // A long one has a page to spare on each side of it, wherever its size falls.
        // The longest are not worth a size class more.
        let ask = if (LONG..MAX_STR_LEN / 4).contains(&n) { n + 2 * most } else { n };
        let (mut start, mut capacity) = if wide { self.units.alloc(ask)? } else { self.bytes.alloc(ask)? };
        if n >= LONG {
            let before = ((capacity - n as u32) / 2).min(most as u32 - 1);
            start += before;
            capacity -= before;
        }
        let block = self.blocks.alloc(Block {
            start,
            size: if wide { capacity | WIDE } else { capacity },
            used: n as u32,
            parent: NO_PARENT,
            atom: NO_ATOM,
        });
        // Room to grow costs nothing until it is written.
        self.allocated += size_of::<Block>() + (n << u32::from(wide));
        self.count_block(block)
    }

    /// A new block's id, which a string has 24 bits for.
    fn count_block(&mut self, block: u32) -> Result<u32, RunError> {
        if block as usize >= self.block_limit {
            self.trigger = 0;
            if block as usize >= MAX_BLOCKS {
                return Err(RunError::Fault(Fault::TooManyStrings));
            }
        }
        Ok(block)
    }

    /// Copies UTF-16 units into a new string, a byte each when they fit.
    pub(crate) fn alloc_str(&mut self, units: &[u16]) -> Result<Val, RunError> {
        if units.is_empty() {
            return Ok(Val::str(crate::value::EMPTY));
        }
        if let Some(text) = Short::narrowed(units) {
            return Ok(Val::short(text));
        }
        let wide = !is_narrow(units);
        let block = self.new_block(units.len(), wide)?;
        let start = self.blocks.items[block as usize].start as usize;
        if wide {
            self.units.data[start..start + units.len()].copy_from_slice(units);
        } else {
            narrow(units, &mut self.bytes.data[start..start + units.len()]);
        }
        self.string_prefix(block, units.len())
    }

    /// The string constant `units` of code loaded at runtime, which lives as long as the heap.
    pub(crate) fn literal(&mut self, units: &[u16]) -> Result<Val, RunError> {
        if let Some(&known) = self.literals.get(units) {
            return Ok(known);
        }
        let value = self.alloc_str(units)?;
        self.interactive_cells.push(value);
        self.literals.insert(units.into(), value);
        Ok(value)
    }

    /// Copies units of a byte each (Latin-1) into a new string.
    pub(crate) fn alloc_bytes(&mut self, units: &[u8]) -> Result<Val, RunError> {
        if units.is_empty() {
            return Ok(Val::str(crate::value::EMPTY));
        }
        if let Some(text) = Short::new(units) {
            return Ok(Val::short(text));
        }
        let block = self.new_block(units.len(), false)?;
        let start = self.blocks.items[block as usize].start as usize;
        copy_few(units, &mut self.bytes.data[start..start + units.len()]);
        self.string_prefix(block, units.len())
    }

    /// ToString of a number.
    pub(crate) fn number_text(&mut self, n: f64) -> Result<Val, RunError> {
        let mut text = Ok(Val::UNDEFINED);
        number_bytes(n, |digits| text = self.alloc_bytes(digits));
        text
    }

    /// `text` as a string, a byte each when its units fit.
    pub(crate) fn alloc_utf8(&mut self, text: &str) -> Result<Val, RunError> {
        if text.is_ascii() {
            return self.alloc_bytes(text.as_bytes());
        }
        let (len, wide) = crate::value::utf16_len(text);
        if !wide {
            return self.alloc_str(&crate::value::utf16(text));
        }
        let block = self.new_block(len, true)?;
        let start = self.blocks.items[block as usize].start as usize;
        crate::value::write_utf16(text, &mut self.units.data[start..start + len]);
        self.string_prefix(block, len)
    }

    // A long prefix must keep its own length even as the backing block grows.
    fn string_prefix(&mut self, block: u32, len: usize) -> Result<Val, RunError> {
        if len < LONG_STR as usize {
            Ok(Val::heap_str(block, len as u32))
        } else {
            self.string_view(block, 0, len)
        }
    }

    fn string_view(&mut self, from: u32, start: usize, end: usize) -> Result<Val, RunError> {
        let source = self.blocks.items[from as usize];
        let len = (end - start) as u32;
        let view = self.blocks.alloc(Block {
            start: source.start + start as u32,
            size: len | source.size & WIDE,
            used: len,
            parent: if source.parent == NO_PARENT { from } else { source.parent },
            atom: NO_ATOM,
        });
        self.allocated += size_of::<Block>();
        Ok(Val::heap_str(self.count_block(view)?, len))
    }

    /// Units `start..end` of `s` (within it) as a string: a long one shares `s`'s units.
    pub(crate) fn substring(&mut self, pool: Pool<'_>, s: S, start: usize, end: usize) -> Result<Val, RunError> {
        if end <= start {
            return Ok(Val::str(crate::value::EMPTY));
        }
        match s {
            S::Const(id) => self.alloc_str(&pool.get(id)[start..end]),
            S::Short(text) => self.alloc_bytes(&text.bytes()[start..end]),
            // The start of a block is a string already.
            S::Heap { block, .. } if start == 0 && end >= MIN_VIEW && end < LONG_STR as usize => Ok(Val::heap_str(block, end as u32)),
            S::Heap { block: from, .. } if end - start >= MIN_VIEW => {
                self.string_view(from, start, end)
            }
            S::Heap { block: from, .. } => {
                let source = self.blocks.items[from as usize];
                let from = source.start as usize + start..source.start as usize + end;
                // Part of a two-byte string often fits in bytes.
                let wide = source.wide() && !is_narrow(&self.units.data[from.clone()]);
                if !wide && end - start <= MAX_SHORT {
                    let mut short = [0; MAX_SHORT];
                    let short = &mut short[..end - start];
                    if source.wide() {
                        narrow(&self.units.data[from.clone()], short);
                    } else {
                        short.copy_from_slice(&self.bytes.data[from.clone()]);
                    }
                    if let Some(text) = Short::new(short) {
                        return Ok(Val::short(text));
                    }
                }
                let block = self.new_block(end - start, wide)?;
                let to = self.blocks.items[block as usize].start as usize;
                match (source.wide(), wide) {
                    (_, true) => self.units.data.copy_within(from, to),
                    (true, false) => narrow(&self.units.data[from], &mut self.bytes.data[to..to + end - start]),
                    (false, false) => self.bytes.data.copy_within(from, to),
                }
                Ok(Val::heap_str(block, (end - start) as u32))
            }
        }
    }

    /// The code units of a heap string.
    #[inline]
    pub(crate) fn str_units(&self, block: u32, len: u32) -> Units<'_> {
        let rec = &self.blocks.items[block as usize];
        let start = rec.start as usize;
        let len = if len == LONG_STR { rec.used } else { len };
        let range = start..start + len as usize;
        if rec.wide() { Units::Two(&self.units.data[range]) } else { Units::One(&self.bytes.data[range]) }
    }

    /// The code unit at `at` of the heap string `text`, which is in `block`.
    #[inline(always)]
    fn unit_of(&self, block: u32, len: u32, at: u32) -> Option<u16> {
        let rec = self.blocks.items.get(block as usize)?;
        if at >= if len == LONG_STR { rec.used } else { len } {
            return None;
        }
        let at = (rec.start + at) as usize;
        if rec.wide() { self.units.data.get(at).copied() } else { self.bytes.data.get(at).copied().map(u16::from) }
    }

    /// ECMAScript string concatenation of two non-function primitives.
    ///
    /// Like Go's `append`: when `a` is the longest string in its block and the block has
    /// room, `b` is written after it in place, and the result shares the block. Otherwise
    /// the result gets a new block with room to double.
    pub(crate) fn concat(&mut self, pool: Pool<'_>, a: Val, b: Val) -> Result<Val, RunError> {
        match self.append(pool, a, b) {
            Some(value) => Ok(value),
            None => self.concat_slow(pool, a, b),
        }
    }

    /// All of `parts`, primitives, as one string: made once, not once for each part.
    pub(crate) fn concat_all(&mut self, pool: Pool<'_>, parts: &[Val]) -> Result<Val, RunError> {
        const MOST: usize = 16;
        let empty = Val::str(crate::value::EMPTY);
        if parts.len() > MOST {
            let mut text = empty;
            for some in parts.chunks(MOST) {
                let some = self.concat_all(pool, some)?;
                text = self.concat(pool, text, some)?;
            }
            return Ok(text);
        }
        // A text that grows: what is added goes after it in place.
        if let [first, rest @ ..] = parts
            && let V::Str(S::Heap { len, .. }) = first.unpack()
            && len >= 32
            && rest.iter().all(|part| !matches!(part.unpack(), V::Str(S::Heap { len, .. }) if len >= 32))
        {
            if let Some(text) = self.append_few(pool, *first, rest) {
                return Ok(text);
            }
            return rest.iter().try_fold(*first, |text, &part| self.concat(pool, text, part));
        }
        if let Some(text) = self.concat_few(pool, parts) {
            return text;
        }
        let (mut digits, mut scratch) = (ryu_js::Buffer::new(), [0; 32]);
        let mut texts = [empty; MOST];
        let texts = &mut texts[..parts.len()];
        let mut total = 0;
        let mut wide = false;
        let mut first_len = 0;
        for (at, (text, &part)) in texts.iter_mut().zip(parts).enumerate() {
            *text = if matches!(part.unpack(), V::Str(_)) { part } else { self.concat(pool, empty, part)? };
            let piece = Piece::of(self, *text, &mut digits, &mut scratch);
            total += piece.len(pool);
            wide |= !piece.narrow(self, pool);
            if at == 0 {
                first_len = total;
            }
        }
        if total >= LONG
            && let Some(text) = self.concat_around(pool, texts)?
        {
            return Ok(text);
        }
        // A long text with a little after it may have room for that in place. A short one,
        // and one that is too long, are `concat`'s too.
        if first_len * 2 > total && first_len >= 32 || total <= MAX_SHORT || total > MAX_STR_LEN {
            let mut text = empty;
            for &part in &*texts {
                text = self.concat(pool, text, part)?;
            }
            return Ok(text);
        }
        let block = self.new_block(total, wide)?;
        self.blocks.items[block as usize].used = total as u32;
        let mut at = self.blocks.items[block as usize].start as usize;
        for &text in &*texts {
            let piece = Piece::of(self, text, &mut digits, &mut scratch);
            piece.copy_to(self, pool, wide, at);
            at += piece.len(pool);
        }
        self.string_prefix(block, total)
    }

    /// `texts`, strings, when one of them is at least `LONG` units and its block has room for
    /// those before it and those after it: they are written around it, and it is not copied.
    /// `None`, with nothing done, otherwise.
    #[inline(never)]
    fn concat_around(&mut self, pool: Pool<'_>, texts: &[Val]) -> Result<Option<Val>, RunError> {
        let long = texts.iter().enumerate().find_map(|(at, text)| match text.unpack() {
            V::Str(S::Heap { block, len }) => {
                let len = self.str_units(block, len).len();
                (len >= LONG).then_some((at, block, len))
            }
            _ => None,
        });
        let Some((long, block, len)) = long else { return Ok(None) };
        let block = self.blocks.items[self.whole(block) as usize];
        if block.parent != NO_PARENT || block.used as usize != len {
            return Ok(None);
        }
        let wide = block.wide();
        let page = if wide { Chunks::<u16>::PAGE } else { Chunks::<u8>::PAGE };
        let (mut before, mut after) = (0, 0);
        let (mut digits, mut scratch) = (ryu_js::Buffer::new(), [0; 32]);
        for (at, &text) in texts.iter().enumerate() {
            if at == long {
                continue;
            }
            let piece = Piece::of(self, text, &mut digits, &mut scratch);
            if !wide && !piece.narrow(self, pool) {
                return Ok(None);
            }
            *(if at < long { &mut before } else { &mut after }) += piece.len(pool);
        }
        let room = block.capacity() as usize - len;
        if before > block.start as usize % page || after > room || before + len + after > MAX_STR_LEN {
            return Ok(None);
        }
        let mut head = Val::str(crate::value::EMPTY);
        for &part in &texts[..long] {
            head = self.concat(pool, head, part)?;
        }
        texts[long..].iter().try_fold(head, |text, &part| self.concat(pool, text, part)).map(Some)
    }

    /// The block that has the units of the string in `block` from their start: its parent for
    /// one too long to say its length, which is a view of all of it.
    fn whole(&self, block: u32) -> u32 {
        let rec = &self.blocks.items[block as usize];
        match rec.parent {
            NO_PARENT => block,
            parent if self.blocks.items[parent as usize].start == rec.start => parent,
            _ => block,
        }
    }

    /// `concat_all` of a few units of a byte each.
    /// `None`, with nothing done, for others.
    #[inline(always)]
    fn concat_few(&mut self, pool: Pool<'_>, parts: &[Val]) -> Option<Result<Val, RunError>> {
        let mut out = [0; FEW];
        let len = self.gather(pool, parts, &mut out)?;
        Some(self.alloc_bytes(&out[..len]))
    }

    /// [concat_few](Self::concat_few) of two, one of them a string.
    pub(crate) fn concat_two(&mut self, pool: Pool<'_>, a: Val, b: Val) -> Option<Result<Val, RunError>> {
        self.concat_few(pool, &[a, b])
    }

    /// The name of what `bind` makes of a function called `name`.
    fn bound_name(&mut self, pool: Pool<'_>, name: Val) -> Result<Val, RunError> {
        let prefix = [&b"bound"[..], b" "].map(|text| Short::new(text).map_or(Val::UNDEFINED, Val::short));
        self.concat_all(pool, &[prefix[0], prefix[1], name])
    }

    /// `parts`, likewise few, after `text` in its block, when it is the longest there and the
    /// block has room.
    fn append_few(&mut self, pool: Pool<'_>, text: Val, parts: &[Val]) -> Option<Val> {
        let V::Str(S::Heap { block, len }) = text.unpack() else { return None };
        let head = *self.blocks.items.get(block as usize)?;
        if len == LONG_STR || head.used != len {
            return None;
        }
        let mut out = [0; FEW];
        let added = self.gather(pool, parts, &mut out)?;
        if added > (head.capacity().min(LONG_STR - 1) - len) as usize {
            return None;
        }
        let at = (head.start + len) as usize;
        if head.wide() {
            widen(&out[..added], self.units.data.get_mut(at..at + added)?);
        } else {
            self.bytes.data.get_mut(at..at + added)?.copy_from_slice(&out[..added]);
        }
        let total = len + added as u32;
        let rec = self.blocks.items.get_mut(block as usize)?;
        rec.used = total;
        rec.atom = NO_ATOM;
        self.allocated += added << u32::from(head.wide());
        Some(Val::heap_str(block, total))
    }

    /// Writes `parts` to `out`, one after another; how much that is.
    #[inline(always)]
    fn gather(&self, pool: Pool<'_>, parts: &[Val], out: &mut [u8; FEW]) -> Option<usize> {
        let mut len = 0;
        for &part in parts {
            let room = &mut out[len..];
            len += match part.unpack() {
                V::Str(S::Short(text)) => {
                    let text = text.bytes();
                    room.get_mut(..text.len())?.iter_mut().zip(text).for_each(|(to, &from)| *to = from);
                    text.len()
                }
                V::Str(S::Const(id)) => {
                    let text = pool.get(id);
                    let room = room.get_mut(..text.len())?;
                    if !is_narrow(text) {
                        return None;
                    }
                    narrow(text, room);
                    text.len()
                }
                // A longer one may have room for the others after it.
                V::Str(S::Heap { block, len }) if len < 32 => {
                    let block = self.blocks.items.get(block as usize)?;
                    if block.wide() {
                        return None;
                    }
                    let (start, len) = (block.start as usize, len as usize);
                    copy_few(self.bytes.data.get(start..start + len)?, room.get_mut(..len)?);
                    len
                }
                V::Num(n) if n.trunc() == n && n.abs() < 9_007_199_254_740_992.0 => {
                    let mut scratch = [0; 32];
                    let digits = integer(n as i64, &mut scratch);
                    room.get_mut(..digits.len())?.iter_mut().zip(digits).for_each(|(to, &from)| *to = from);
                    digits.len()
                }
                V::Bool(_) | V::Null | V::Undefined => {
                    let text = match part.unpack() {
                        V::Bool(true) => &b"true"[..],
                        V::Bool(false) => b"false",
                        V::Null => b"null",
                        _ => b"undefined",
                    };
                    copy_few(text, room.get_mut(..text.len())?);
                    text.len()
                }
                _ => return None,
            };
        }
        Some(len)
    }

    /// `concat` in the common case of building a string: `a` can grow in place (or two
    /// short strings fit inline) and `b` is a string or `i32`. No conversion, no new block.
    #[inline]
    pub(crate) fn append(&mut self, pool: Pool<'_>, a: Val, b: Val) -> Option<Val> {
        let (block, len) = match a.unpack() {
            V::Str(S::Heap { block, len }) => (block, len),
            V::Str(S::Short(head)) => {
                if let V::Str(S::Short(tail)) = b.unpack() {
                    let (hl, tl) = (head.len() as usize, tail.len() as usize);
                    if hl + tl <= MAX_SHORT {
                        let mut buf = [0u8; MAX_SHORT];
                        buf[..hl].copy_from_slice(head.bytes());
                        buf[hl..hl + tl].copy_from_slice(tail.bytes());
                        return Short::new(&buf[..hl + tl]).map(Val::short);
                    }
                }
                return None;
            }
            _ => return None,
        };
        let head = *self.blocks.items.get(block as usize)?;
        if len == LONG_STR || head.used != len {
            return None;
        }
        let room = (head.capacity().min(LONG_STR - 1) - len) as usize;
        let at = (head.start + len) as usize;
        let tail = if let Some(n) = b.as_int() {
            let mut scratch = [0u8; 32];
            let digits = integer(i64::from(n), &mut scratch);
            if digits.len() > room {
                return None;
            }
            if head.wide() {
                widen(digits, self.units.data.get_mut(at..at + digits.len())?);
            } else {
                let dst = self.bytes.data.get_mut(at..at + digits.len())?;
                dst.iter_mut().zip(digits).for_each(|(to, &from)| *to = from);
            }
            digits.len()
        } else {
            match b.unpack() {
                V::Str(S::Const(id)) => {
                    let units = pool.get(id);
                    if units.len() > room {
                        return None;
                    }
                    if head.wide() {
                        let dst = self.units.data.get_mut(at..at + units.len())?;
                        match units {
                            // One character, the usual case: a store, not a call to `memcpy`.
                            [unit] => dst[0] = *unit,
                            _ => dst.copy_from_slice(units),
                        }
                    } else {
                        let dst = self.bytes.data.get_mut(at..at + units.len())?;
                        match units {
                            [unit] => dst[0] = u8::try_from(*unit).ok()?,
                            _ if is_narrow(units) => narrow(units, dst),
                            _ => return None,
                        }
                    }
                    units.len()
                }
                V::Str(S::Short(text)) => {
                    let text = text.bytes();
                    if text.len() > room {
                        return None;
                    }
                    if head.wide() {
                        widen(text, self.units.data.get_mut(at..at + text.len())?);
                    } else {
                        // A loop, not a call to `memcpy`: at most five.
                        let dst = self.bytes.data.get_mut(at..at + text.len())?;
                        dst.iter_mut().zip(text).for_each(|(to, &from)| *to = from);
                    }
                    text.len()
                }
                V::Str(S::Heap {
                    block: other,
                    len: tail,
                }) => {
                    let tail = self.str_units(other, tail).len();
                    if tail > room {
                        return None;
                    }
                    let other = self.blocks.items.get(other as usize)?;
                    let from = other.start as usize;
                    // May overlap (`s + s`): `copy_within` allows it.
                    match (head.wide(), other.wide()) {
                        (true, true) => self.units.data.copy_within(from..from + tail, at),
                        (false, false) => self.bytes.data.copy_within(from..from + tail, at),
                        (true, false) => widen(&self.bytes.data[from..from + tail], &mut self.units.data[at..at + tail]),
                        (false, true) => return None,
                    }
                    tail
                }
                _ => return None,
            }
        };
        let total = len + tail as u32;
        let rec = &mut self.blocks.items[block as usize];
        rec.used = total;
        rec.atom = NO_ATOM;
        self.allocated += tail << u32::from(head.wide());
        Some(Val::heap_str(block, total))
    }

    #[inline(never)]
    fn concat_slow(&mut self, pool: Pool<'_>, a: Val, b: Val) -> Result<Val, RunError> {
        // Without the prelude's conversion: a function is its source text.
        if a.is_function() || b.is_function() {
            let part = |heap: &mut Self, value: Val| {
                if value.is_function() { Ok(heap.function_text(pool, value)) } else { heap.to_units(pool, value) }
            };
            let mut text = part(self, a)?;
            text.extend(part(self, b)?);
            return self.alloc_str(&text);
        }
        if matches!(a.unpack(), V::Symbol(_)) || matches!(b.unpack(), V::Symbol(_)) {
            return Err(RunError::Fault(Fault::SymbolToString));
        }
        if a.is_array() || b.is_array() || a.is_bigint() || b.is_bigint() {
            return self.concat_arrays(pool, a, b);
        }
        let mut digits = ryu_js::Buffer::new();
        let mut scratch = [0; 32];
        let tail = Piece::of(self, b, &mut digits, &mut scratch);
        let tail_len = tail.len(pool);
        if tail_len == 0 {
            // Still a conversion: `1 + ""` is "1".
            if let V::Str(_) = a.unpack() {
                return Ok(a);
            }
        }
        // `"" + text` is `text` itself: no copy, however long.
        if a == Val::str(crate::value::EMPTY) && matches!(b.unpack(), V::Str(_)) {
            return Ok(b);
        }

        if let V::Str(S::Heap { block, len }) = a.unpack() {
            let source = self.blocks.items[block as usize];
            let len = if len == LONG_STR { source.used } else { len };
            let block = if source.parent == NO_PARENT { block } else { source.parent };
            let b_ = self.blocks.items[block as usize];
            let total = len as usize + tail_len;
            let fits = total <= b_.capacity() as usize && total <= MAX_STR_LEN;
            if source.start == b_.start && b_.used == len && fits && (b_.wide() || tail.narrow(self, pool)) {
                let at = (b_.start + len) as usize;
                tail.copy_to(self, pool, b_.wide(), at);
                let rec = &mut self.blocks.items[block as usize];
                rec.used = total as u32;
                rec.atom = NO_ATOM;
                self.allocated += tail_len << u32::from(b_.wide());
                return self.string_prefix(block, total);
            }
        }

        let mut digits_a = ryu_js::Buffer::new();
        let mut scratch_a = [0; 32];
        let head = Piece::of(self, a, &mut digits_a, &mut scratch_a);
        let head_len = head.len(pool);
        let total = head_len + tail_len;
        if tail_len >= LONG
            && let V::Str(S::Heap { block, .. }) = b.unpack()
            && let Some(text) = self.prepend(pool, &head, head_len, block, tail_len)?
        {
            return Ok(text);
        }
        if total == 0 {
            return Ok(Val::str(crate::value::EMPTY));
        }
        // Room to double, so repeated appends are amortized O(1).
        let wide = !(head.narrow(self, pool) && tail.narrow(self, pool));
        if !wide && total <= MAX_SHORT {
            let mut text = [0; MAX_SHORT];
            head.write_short(self, pool, &mut text[..head_len]);
            tail.write_short(self, pool, &mut text[head_len..total]);
            if let Some(text) = Short::new(&text[..total]) {
                return Ok(Val::short(text));
            }
        }
        let block = self.new_block(total.max((head_len * 2).min(MAX_STR_LEN)), wide)?;
        self.blocks.items[block as usize].used = total as u32;
        let start = self.blocks.items[block as usize].start as usize;
        head.copy_to(self, pool, wide, start);
        tail.copy_to(self, pool, wide, start + head_len);
        self.string_prefix(block, total)
    }

    /// `head` followed by the `len` units, at least `LONG`, of string `block`: written into the
    /// room before them, if there is enough. The new string's block takes the units over, and
    /// `block` is a view of it from then on, so only one string can have that room.
    fn prepend(&mut self, pool: Pool<'_>, head: &Piece<'_>, head_len: usize, block: u32, len: usize) -> Result<Option<Val>, RunError> {
        let block = self.whole(block);
        let old = self.blocks.items[block as usize];
        let wide = old.wide();
        let page = if wide { Chunks::<u16>::PAGE } else { Chunks::<u8>::PAGE };
        // Storage this long starts at a page.
        let room = old.start as usize % page;
        let total = head_len + len;
        let whole = old.parent == NO_PARENT && old.used as usize == len;
        if !whole || head_len > room || total > MAX_STR_LEN || !(wide || head.narrow(self, pool)) {
            return Ok(None);
        }
        let start = old.start - head_len as u32;
        let new = self.blocks.alloc(Block {
            start,
            size: old.size + head_len as u32,
            used: total as u32,
            parent: NO_PARENT,
            atom: NO_ATOM,
        });
        let view = &mut self.blocks.items[block as usize];
        view.parent = new;
        view.size = old.used | (old.size & WIDE);
        head.copy_to(self, pool, wide, start as usize);
        self.allocated += size_of::<Block>() + (head_len << u32::from(wide));
        self.count_block(new)?;
        self.string_prefix(new, total).map(Some)
    }

    /// Cuts the handle stack at `len`. What was above can still be read until the next cut or
    /// collection: V8 leaves the slots of a closed scope as they are, and addons return values
    /// they made in one.
    pub(crate) fn close_handles(&mut self, len: usize) {
        self.lapsed.0 = len;
        self.lapsed.1.clear();
        if let Some(closed) = self.handles.get(len..) {
            self.lapsed.1.extend_from_slice(closed);
        }
        self.handles.truncate(len);
    }

    /// The value at `index` of a handle stack that was cut below it, if it is still there.
    #[cold]
    pub(crate) fn lapsed_handle(&self, index: usize) -> Option<Val> {
        self.lapsed.1.get(index.checked_sub(self.lapsed.0)?).copied()
    }

    /// Marks everything reachable from `roots` and the globals, frees the rest, and sets
    /// the next trigger. Fails if more than `limit` bytes stay live.
    pub(crate) fn collect(&mut self, roots: &[Val], limit: usize) -> Result<(), RunError> {
        if self.tracked.is_none() {
            return self.collect_now(roots, limit);
        }
        let (before, requested) = (self.statistics(), self.trigger == 0);
        let began = crate::Instant::now();
        let result = self.collect_now(roots, limit);
        let took = began.elapsed();
        let after = self.statistics();
        if let Some(tracked) = &mut self.tracked {
            tracked.push(Collection { began, took, requested, before, after });
        }
        result
    }

    fn collect_now(&mut self, roots: &[Val], limit: usize) -> Result<(), RunError> {
        let limit = limit.saturating_add(self.headroom);
        self.key_atoms.clear();
        self.split_cache.clear();
        self.for_in_cache.entries.clear();
        self.targets.clear();
        // The place of a closure that is freed may be another's.
        self.unit_methods = [Val::UNINIT; 2];
        self.stores.forget_memo();
        self.plans.collected();
        self.lapsed.1.clear();
        self.collections += 1;
        let mut work = roots.to_vec();
        work.extend((0..self.globals).map(Val::cell));
        work.extend_from_slice(&self.interactive_cells);
        work.extend(self.shapes.protos().map(Val::object));
        work.extend(self.shapes.protos().filter_map(|id| self.callable_protos.get(&id).copied()));
        work.extend(*self.intrinsics);
        work.extend_from_slice(&self.handles);
        work.extend([self.regexp_legacy.subject, self.regexp_legacy.input]);
        work.extend(self.constructing.iter().flat_map(|&(object, callee)| [object, callee]));
        work.extend(self.symbols.iter().map(|&(description, _)| description));
        work.extend(self.fn_objects.iter().filter(|&&index| index != NO_OBJECT).map(|&index| Val::object(index)));
        work.extend(self.realm_fns.values().copied());
        // A running generator's object may be reachable only from the stack it swapped out.
        work.extend(self.tasks.running.iter().map(|&task| Val::object(self.tasks.items[task as usize].owner)));
        self.promises.roots(&mut work);
        self.timers.roots(&mut work);
        self.hosted.roots(&mut work);
        self.weak.roots(&mut work);
        self.mark(&work);
        if self.dump.is_some() {
            self.make_dump(&work, roots.len());
        }
        self.drop_dead();

        self.regexp_text = (0, Vec::new());
        let units = &mut self.units;
        let bytes = &mut self.bytes;
        let mut live = 0;
        let blocks = self
            .blocks
            .sweep(|block| {
                if block.parent == NO_PARENT {
                    if block.wide() {
                        units.release(block.start, block.capacity());
                    } else {
                        bytes.release(block.start, block.capacity());
                    }
                }
            });
        live += blocks * size_of::<Block>();
        let captured = &mut self.captured;
        let closures = self
            .closures
            .sweep(|rec| {
                if rec.caps_capacity != 0 {
                    captured.release(rec.caps_start, rec.caps_capacity);
                }
            });
        live += closures * size_of::<ClosureRec>();
        let closure_state = &self.closures.state;
        // A rejected prototype change may never have created a shape. Arrays are
        // still marked here and swept below.
        self.callable_protos.retain(|_, value| match value.unpack() {
            V::Closure(id) => closure_state.get(id as usize) == Some(&LIVE),
            _ => true,
        });
        self.promises
            .combinations_retain(|closure| closure_state.get(closure as usize) == Some(&LIVE));
        live += self.cells.sweep(|_| {}) * size_of::<Val>();
        let slots = &mut self.slots;
        let tasks = &mut self.tasks;
        let promises = &mut self.promises;
        let hosted = &mut self.hosted;
        let buffers = &mut self.buffers;
        let links = &mut self.links;
        let free_proxies = &mut self.free_proxies;
        let ready = &mut self.ready;
        // As many as were taken since the last collection are worth keeping.
        let used = ready.used();
        let room = ready.emptied(self.objects.len);
        let keeps = |rec: &ObjectRec| {
            if rec.is_only_object() && rec.capacity == READY_SLOTS as u32 && rec.watched == 0 && rec.instances == NO_SHAPE && rec.class_call == NO_CLASS_CALL {
                return true;
            }
            slots.release(rec.start, rec.capacity);
            if rec.is_generator() {
                tasks.release(rec.task);
            }
            links.release(rec, |kind, number| match kind {
                Kind::Host if number & buffers::TAG_MASK == 0 => hosted.release(number),
                Kind::Host => buffers.release(number),
                Kind::Promise => promises.release(number),
                Kind::Proxy => free_proxies.push(number),
                Kind::Class => {}
            });
            false
        };
        let (objects, count) = self.objects.sweep_keeping(keeps, room);
        ready.set_len(count);
        // Those more than that, the highest, give their chunks back.
        let spare = ready.len().saturating_sub(used + used / 10);
        if spare != 0 {
            let slots = &mut self.slots;
            let given = ready.bottom(spare);
            for &index in given {
                slots.release(self.objects.items[index as usize].start, READY_SLOTS as u32);
            }
            self.objects.give_up(given);
            ready.drop_bottom(spare);
        }
        ready.filled = ready.len() as u32;
        live += (self.proxies.len() - self.free_proxies.len()) * size_of::<ProxyRec>();
        live += self.tasks.bytes();
        live += self.promises.bytes();
        live += self.timers.bytes();
        live += self.hosted.count() * size_of::<usize>() * 2;
        live += self.buffers.bytes();
        live += self.bigints.sweep();
        live += objects * size_of::<ObjectRec>();
        let slots = &mut self.slots;
        let arrays = self.arrays.sweep(|rec| slots.release(rec.start, rec.capacity));
        live += arrays * size_of::<ArrayRec>();
        self.callable_protos.retain(|&props, value| {
            if self.objects.state.get(props as usize) != Some(&LIVE) {
                return false;
            }
            match value.unpack() {
                V::Array(id) => self.arrays.state.get(id as usize) == Some(&LIVE),
                V::Closure(id) => self.closures.state.get(id as usize) == Some(&LIVE),
                _ => true,
            }
        });
        let protos = &self.callable_protos;
        self.array_protos.retain(|props| protos.contains_key(props));
        self.sweep_collections();
        live += self.sweep_sparse();
        self.units.swept();
        self.bytes.swept();
        self.captured.swept();
        self.slots.swept();
        // Structures are not collected; they count against the limit.
        live += self.shapes.count() * SHAPE_BYTES;
        // Storage still held by live objects.
        live += self.units.live_bytes() + self.bytes.live_bytes() + self.captured.live_bytes() + self.slots.live_bytes();
        // What is ready holds nothing.
        live -= self.ready.len() * READY_SLOTS * size_of::<Val>();

        if live > limit {
            return Err(RunError::HeapLimit);
        }
        self.allocated_before += self.allocated;
        self.allocated = 0;
        self.live = live;
        // What is allocated takes up to twice its size in an arena, and leaves gaps: the next
        // collection has to come before one is full.
        let room = self.units.room().min(self.bytes.room()).min(self.captured.room()).min(self.slots.room());
        self.trigger = allocation_budget(live, limit).min(room / 4).max(MIN_TRIGGER);
        self.block_limit = block_budget(blocks);
        Ok(())
    }

    /// Intrinsic `which` (see `ARRAY_PROTO` and the rest).
    pub(crate) fn intrinsic(&self, which: usize) -> Val {
        self.intrinsics[which]
    }

    /// The task of generator object `value`, or `NO_TASK`.
    pub(crate) fn task_of(&self, value: Val) -> u32 {
        match value.unpack() {
            V::Object(index) => self.objects.items.get(index as usize).map_or(NO_TASK, |rec| rec.task),
            _ => NO_TASK,
        }
    }

    /// A new task for object `owner`, which must have none (or one made ahead, still
    /// empty: an async generator's): its index.
    pub(crate) fn new_task(&mut self, owner: Val) -> Option<u32> {
        let V::Object(owner) = owner.unpack() else {
            return None;
        };
        let rec = self.objects.items.get(owner as usize)?;
        if rec.is_generator() {
            let task = self.tasks.items.get(rec.task as usize)?;
            let empty = task.state == crate::task::TaskState::Start && task.top == 0 && task.regs.is_empty();
            return empty.then_some(rec.task);
        }
        let index = self.tasks.alloc(owner);
        self.objects.items[owner as usize].task = index;
        Some(index)
    }

    /// Ends generator `value` before it started.
    pub(crate) fn end_task(&mut self, value: Val) {
        let index = self.task_of(value);
        if self.tasks.items.get(index as usize).is_some_and(|task| task.state == crate::task::TaskState::Start) {
            self.tasks.finish(index);
        }
    }

    /// [`new_generator`](Self::new_generator) of a `callee` shaped like the last one, whose
    /// `prototype` made instances already.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn try_new_generator(&mut self, callee: Val) -> Option<Val> {
        let rec = self.objects.get(self.function_props(callee)?)?;
        let (shape, slot) = self.generator_function;
        if rec.shape != shape {
            return None;
        }
        let proto = *self.slots.data.get((rec.start + slot) as usize)?;
        let root = self.instance_root(proto)?;
        let capacity = if root == ROOT { 0 } else { self.shapes.widest(root) };
        self.try_new_object_with(root, capacity, NO_MADE_FUNC)
    }

    /// `newGenerator(callee)`: a sync generator object inheriting from `callee.prototype`
    /// (or `%GeneratorPrototype%` when that is not an object).
    pub(crate) fn new_generator(&mut self, pool: Pool<'_>, callee: Val) -> Result<Val, RunError> {
        let proto = self.get(pool, callee, PROTOTYPE)?;
        // Where the next generator function made alike has it.
        if let Some(rec) = self.function_props(callee).and_then(|index| self.objects.get(index)) {
            let shape = rec.shape;
            if let Some((slot, flags)) = self.shapes.property(shape, PROTOTYPE)
                && flags & shape::ACCESSOR == 0
            {
                self.generator_function = (shape, slot);
            }
        }
        let proto = if matches!(proto.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)) {
            self.prototype_object(pool, proto)?
        } else {
            self.intrinsics[GENERATOR_PROTO]
        };
        self.new_object_proto(proto)
    }

    /// `drainInto(value, out)`: arms `out` as the yield sink of sync generator `value`
    /// when it is ready to run and its `[Symbol.iterator]` and `next` are unpatched data
    /// properties. Whether it did.
    pub(crate) fn drain_into(&mut self, pool: Pool<'_>, value: Val, out: Val) -> Result<bool, RunError> {
        if !out.is_array() || self.is_promise(value) {
            return Ok(false);
        }
        let index = self.task_of(value);
        if index == NO_TASK {
            return Ok(false);
        }
        let Some(task) = self.tasks.items.get(index as usize) else {
            return Ok(false);
        };
        if task.asynchronous
            || !matches!(task.state, crate::task::TaskState::Start | crate::task::TaskState::Suspended)
        {
            return Ok(false);
        }
        let iter_sym = self.intrinsics[ITERATOR_SYMBOL];
        let iter_self = self.intrinsics[ITERATOR_SELF];
        let gen_next = self.intrinsics[GENERATOR_NEXT];
        if iter_sym == Val::UNDEFINED || iter_self == Val::UNDEFINED || gen_next == Val::UNDEFINED {
            return Ok(false);
        }
        let iterator_atom = self.key(pool, iter_sym)?;
        if self.data_get(value, iterator_atom) != Some(iter_self)
            || self.data_get(value, NEXT) != Some(gen_next)
        {
            return Ok(false);
        }
        self.tasks.items[index as usize].data = out;
        Ok(true)
    }

    /// `newAsyncGenerator(proto, record)`: an async generator object, its task made
    /// ahead (its frame moves there at its first suspension) holding the prelude's
    /// `record`.
    pub(crate) fn new_async_generator(&mut self, proto: Val, record: Val) -> Result<Val, RunError> {
        let object = self.new_object_proto(proto)?;
        let index = self
            .new_task(object)
            .ok_or(Fault::AsyncGeneratorObject)?;
        let task = &mut self.tasks.items[index as usize];
        task.asynchronous = true;
        task.data = record;
        Ok(object)
    }

    /// `sameShape(one, other)`: whether they are objects with one layout.
    pub(crate) fn same_shape(&self, one: Val, other: Val) -> Result<bool, RunError> {
        Ok(match (one.as_object(), other.as_object()) {
            (Some(one), Some(other)) => self.object(one)?.shape == self.object(other)?.shape,
            _ => false,
        })
    }

    /// `asyncGeneratorRecord(value)`: the prelude's record of async generator `value`;
    /// `undefined` for anything else.
    pub(crate) fn async_generator_record(&self, value: Val) -> Val {
        let index = self.task_of(value);
        match self.tasks.items.get(index as usize) {
            Some(task) if task.asynchronous && task.state != crate::task::TaskState::Free => task.data,
            _ => Val::UNDEFINED,
        }
    }

    /// Whether `index` is an async generator's task.
    pub(crate) fn is_async_generator_task(&self, index: u32) -> bool {
        self.tasks.items.get(index as usize).is_some_and(|task| task.asynchronous)
    }

    /// `taskState(value)`: 0 not started, 1 suspended, 2 running, 3 done; `undefined` for
    /// anything but a generator object.
    pub(crate) fn task_state(&self, value: Val) -> Val {
        // An async function's task is not a generator's, nor an async generator's.
        if self.is_promise(value) {
            return Val::UNDEFINED;
        }
        let index = self.task_of(value);
        if self.is_async_generator_task(index) {
            return Val::UNDEFINED;
        }
        match self.tasks.items.get(index as usize).map(|task| task.state) {
            Some(crate::task::TaskState::Start) => Val::num(0.0),
            Some(crate::task::TaskState::Suspended) => Val::num(1.0),
            Some(crate::task::TaskState::Running) => Val::num(2.0),
            Some(crate::task::TaskState::Done) => Val::num(3.0),
            _ => Val::UNDEFINED,
        }
    }

    /// `{}`, with room for `capacity` properties before it must grow.
    pub(crate) fn new_object(&mut self, capacity: usize) -> Result<Val, RunError> {
        if capacity <= READY_SLOTS
            && let Some(object) = self.try_new_object_with(self.object_root, capacity as u32, NO_MADE_FUNC)
        {
            return Ok(object);
        }
        let (start, capacity) = self.slots.alloc(capacity)?;
        let index = self.objects.alloc(ObjectRec::new(self.object_root, start, capacity, NO_MADE_FUNC));
        self.allocated += size_of::<ObjectRec>() + capacity as usize * size_of::<Val>();
        Ok(Val::object(index))
    }

    /// Creates an ES6 Proxy wrapping `target` with `handler`.
    /// `new Proxy(target, handler)`: made of `into`, a new object, unless it can be called.
    pub(crate) fn new_proxy(&mut self, pool: Pool<'_>, target: Val, handler: Val, into: Option<u32>) -> Result<Val, RunError> {
        let is_obj = |v: Val| matches!(v.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_));
        if !is_obj(target) || !is_obj(handler) {
            return Err(RunError::Fault(Fault::ProxyNeedsObjects));
        }
        let made = ProxyRec { target, handler, revoked: false };
        let proxy_id = match self.free_proxies.pop() {
            Some(free) => {
                self.proxies[free as usize] = made;
                free
            }
            None => {
                self.proxies.push(made);
                self.proxies.len() as u32 - 1
            }
        };
        self.allocated += size_of::<ProxyRec>();
        let callable = target.is_function() || self.constructor(target).is_some();
        if let Some(index) = into.filter(|_| !callable) {
            let mut rec = self.object(index)?;
            rec.shape = self.proxy_shape;
            rec.made_func = NO_MADE_FUNC;
            self.links.set(&mut rec, Kind::Proxy, proxy_id);
            self.objects.items[index as usize] = rec;
            return Ok(Val::object(index));
        }
        let (start, capacity) = self.slots.alloc(0)?;
        let mut rec = ObjectRec::new(self.proxy_shape, start, capacity, NO_MADE_FUNC);
        self.links.set(&mut rec, Kind::Proxy, proxy_id);
        let index = self.objects.alloc(rec);
        self.allocated += size_of::<ObjectRec>();
        if !callable {
            return Ok(Val::object(index));
        }
        // A closure for calls, with the proxy itself as its property storage.
        let runs = self.intrinsics[if self.constructible(pool, target) { PROXY_CONSTRUCTOR } else { PROXY_METHOD }];
        let func = match runs.unpack() {
            V::Fn(func) => func,
            V::Closure(index) => self.closure(index).ok_or(Fault::ClosureRange)?.func,
            _ => return Err(Fault::ClosureRange.into()),
        };
        let made = self.new_closure(func, &[])?;
        if let V::Closure(id) = made.unpack() {
            self.closures.items[id as usize].props = index;
        }
        Ok(made)
    }

    /// `Array.isArray`: an array, or a proxy whose target is. A revoked proxy throws.
    pub(crate) fn is_array(&self, mut value: Val) -> Result<bool, RunError> {
        for _ in 0..1_000 {
            // Class prototypes use object storage so they can be shape parents.
            if value.is_array() || (matches!(value.unpack(), V::Object(_)) && value == self.intrinsics[ARRAY_PROTO]) {
                return Ok(true);
            }
            let V::Object(index) = value.unpack() else {
                return Ok(false);
            };
            let Some(rec) = self.objects.get(index) else {
                return Ok(false);
            };
            if !rec.is_proxy() {
                return Ok(false);
            }
            let Some(proxy) = self.links.get(rec, Kind::Proxy).and_then(|id| self.proxies.get(id as usize)) else {
                return Ok(false);
            };
            if proxy.revoked {
                return Err(RunError::Thrown {
                    kind: crate::api::ErrorKind::TypeError,
                    message: "Cannot perform 'IsArray' on a proxy that has been revoked".into(),
                });
            }
            value = proxy.target;
        }
        Ok(false)
    }

    pub(crate) fn proxy_id(&self, value: Val) -> Option<u32> {
        let index = match value.unpack() {
            V::Object(index) => index,
            V::Closure(index) => self.closure(index)?.props,
            _ => return None,
        };
        self.links.get(self.objects.get(index)?, Kind::Proxy)
    }

    /// A proxy's `[target, handler]`, or `[null, null]` once revoked.
    pub(crate) fn proxy_record(&self, value: Val) -> Option<(Val, Val)> {
        let proxy = self.proxies.get(self.proxy_id(value)? as usize)?;
        if proxy.revoked {
            Some((Val::NULL, Val::NULL))
        } else {
            Some((proxy.target, proxy.handler))
        }
    }

    /// Proxy `value` becomes what its target, an object that no longer changes, is: with the
    /// same properties, and no proxy. One that is something else besides stays as it is.
    pub(crate) fn settle_proxy(&mut self, value: Val) -> Result<(), RunError> {
        let (V::Object(index), Some(proxy), Some((target, _))) = (value.unpack(), self.proxy_id(value), self.proxy_record(value)) else {
            return Ok(());
        };
        let V::Object(target) = target.unpack() else { return Ok(()) };
        let (rec, from) = (self.object(index)?, self.object(target)?);
        if !rec.is_only_proxy() || !from.is_only_object() {
            return Ok(());
        }
        let (start, capacity) = self.slots.alloc(from.capacity as usize)?;
        let own = from.start as usize..(from.start + from.capacity) as usize;
        self.slots.data.copy_within(own, start as usize);
        self.slots.release(rec.start, rec.capacity);
        let mut settled = ObjectRec::new(rec.shape, start, capacity, NO_MADE_FUNC);
        settled.watched = rec.watched;
        self.objects.items[index as usize] = settled;
        self.restructure(index, from.shape);
        self.free_proxies.push(proxy);
        Ok(())
    }

    /// Marks a Proxy as revoked.
    pub(crate) fn revoke_proxy(&mut self, proxy: Val) -> Result<(), RunError> {
        if let Some(id) = self.proxy_id(proxy) {
            let p = &mut self.proxies[id as usize];
            p.revoked = true;
            p.target = Val::UNDEFINED;
            p.handler = Val::UNDEFINED;
        }
        Ok(())
    }

    pub(crate) fn atom_to_val(&mut self, pool: Pool<'_>, atom: u32) -> Result<Val, RunError> {
        if let Some(sym) = self.atom_symbol(atom) {
            return Ok(sym);
        }
        let name = self.atoms.name(pool, atom);
        if name.len() <= MAX_SHORT && is_narrow(name) {
            let mut short = [0; MAX_SHORT];
            narrow(name, &mut short);
            return Ok(Short::new(&short[..name.len()]).map_or(Val::str(crate::value::EMPTY), Val::short));
        }
        let name = name.to_vec();
        self.alloc_str(&name)
    }

    /// Finishes a module namespace object: `Symbol.toStringTag` is `"Module"`, or
    /// `"Deferred Module"` of one that is `deferred`, and it is not extensible.
    pub(crate) fn seal_namespace(&mut self, pool: Pool<'_>, target: Val, deferred: bool) -> Result<Val, RunError> {
        let tag = self.intrinsics[TO_STRING_TAG];
        if matches!(tag.unpack(), V::Symbol(_)) {
            let atom = self.key(pool, tag)?;
            let module: Vec<u16> = NAMESPACE_TAGS[usize::from(deferred)].encode_utf16().collect();
            let value = self.alloc_str(&module)?;
            self.define(pool, target, atom, value, 0)?;
        }
        self.restrict(pool, target, 1)?;
        Ok(target)
    }

    /// The tag of `value` if it is one: no prototype, not extensible, and its own tag is one of
    /// [NAMESPACE_TAGS].
    pub(crate) fn namespace_tag(&self, pool: Pool<'_>, value: Val) -> Option<&'static str> {
        let V::Object(index) = value.unpack() else { return None };
        let object = self.object(index).ok()?;
        if self.shapes.proto(object.shape) != NO_PROTO || self.shapes.extensible(object.shape) {
            return None;
        }
        let tag = self.intrinsic_symbol_atom(TO_STRING_TAG).and_then(|atom| self.own_slot_val(value, atom))?;
        let V::Str(tag) = tag.unpack() else { return None };
        let tag = units(pool, self, tag).lossy();
        NAMESPACE_TAGS.into_iter().find(|&known| known == tag)
    }

    /// A new symbol with `description` (a string or `undefined`).
    pub(crate) fn new_symbol(
        &mut self,
        pool: Pool<'_>,
        description: Val,
    ) -> Result<Val, RunError> {
        const PREFIX: [u16; 7] = [b'S' as u16, b'y' as u16, b'm' as u16, b'b' as u16, b'o' as u16, b'l' as u16, b'(' as u16];
        const EMPTY_SYM: [u16; 8] = [b'S' as u16, b'y' as u16, b'm' as u16, b'b' as u16, b'o' as u16, b'l' as u16, b'(' as u16, b')' as u16];
        let id = self.symbols.len() as u32;
        let atom = if description == Val::UNDEFINED {
            self.atoms.unique(pool, &EMPTY_SYM)
        } else if let V::Str(s) = description.unpack() {
            let u = units(pool, self, s);
            let len = u.len();
            if len <= 56 {
                let mut buf = [0u16; 64];
                buf[..7].copy_from_slice(&PREFIX);
                match u.view() {
                    View::One(bytes) => {
                        for (dst, &b) in buf[7..7 + len].iter_mut().zip(bytes) {
                            *dst = u16::from(b);
                        }
                    }
                    View::Two(words) => buf[7..7 + len].copy_from_slice(words),
                }
                buf[7 + len] = u16::from(b')');
                self.atoms.unique(pool, &buf[..8 + len])
            } else {
                let mut text = Vec::with_capacity(8 + len);
                text.extend_from_slice(&PREFIX);
                u.append_to(&mut text);
                text.push(u16::from(b')'));
                self.atoms.unique(pool, &text)
            }
        } else {
            let mut text = Vec::with_capacity(16);
            text.extend_from_slice(&PREFIX);
            text.extend(self.to_units(pool, description)?);
            text.push(u16::from(b')'));
            self.atoms.unique(pool, &text)
        };
        self.symbols.push((description, atom));
        self.symbol_atoms.insert(atom, id);
        Ok(Val::symbol(id))
    }

    /// A symbol no listing shows: the prelude's private slots.
    pub(crate) fn new_private_symbol(&mut self, pool: Pool<'_>, description: Val) -> Result<Val, RunError> {
        let symbol = self.new_symbol(pool, description)?;
        if let Some(&(_, atom)) = self.symbols.last() {
            self.private_atoms.insert(atom);
        }
        Ok(symbol)
    }

    /// A symbol's description: a string, or `undefined`.
    pub(crate) fn symbol_description(&self, value: Val) -> Val {
        match value.unpack() {
            V::Symbol(id) => self
                .symbols
                .get(id as usize)
                .map_or(Val::UNDEFINED, |&(description, _)| description),
            _ => Val::UNDEFINED,
        }
    }

    /// `Object.getOwnPropertySymbols(value)`: its symbol keys, in insertion order.
    pub(crate) fn own_symbols(
        &mut self,
        pool: Pool<'_>,
        value: Val,
    ) -> Result<Vec<Val>, RunError> {
        let value = self.as_object(pool, value)?;
        let index = match value.unpack() {
            V::Object(index) => index,
            V::Array(array) => match self.array(array)?.props {
                NO_OBJECT => return Ok(Vec::new()),
                props => props,
            },
            _ => return Ok(Vec::new()),
        };
        let rec = self.object(index)?;
        Ok(self
            .shapes
            .properties(rec.shape)
            .into_iter()
            .filter(|(atom, _)| !self.private_atoms.contains(atom))
            .filter_map(|(atom, _)| self.atom_symbol(atom))
            .collect())
    }

    /// Whether `atom` is a symbol's, not a name.
    /// The atom of property name `name`.
    pub(crate) fn atom(&mut self, pool: Pool<'_>, name: &[u16]) -> u32 {
        self.atoms.intern(pool, name)
    }

    pub(crate) fn is_private_atom(&self, atom: u32) -> bool {
        self.private_atoms.contains(&atom)
    }

    pub(crate) fn is_symbol_atom(&self, atom: u32) -> bool {
        self.symbol_atoms.contains_key(&atom)
    }

    /// The symbol property key `atom` is.
    pub(crate) fn atom_symbol(&self, atom: u32) -> Option<Val> {
        self.symbol_atoms.get(&atom).map(|&id| Val::symbol(id))
    }

    /// `protoGuard(object)`: what [`Heap::untouched`] compares, as an array: the object, its
    /// structure and its property values. An accessor's value is its pair, which is made
    /// anew when it is redefined. The array keeps them all alive, so no other value can
    /// come to have the same bits.
    pub(crate) fn proto_guard(&mut self, object: Val) -> Result<Val, RunError> {
        let V::Object(index) = object.unpack() else {
            return Err(RunError::Fault(Fault::ObjectRange));
        };
        let rec = self.object(index)?;
        let start = rec.start as usize;
        let mut parts = vec![object, Val::num(f64::from(rec.shape))];
        parts.extend_from_slice(&self.slots.data[start..start + self.shapes.len(rec.shape) as usize]);
        self.new_array(parts.into_iter())
    }

    /// The object `guard` was made from, if it has the same properties, values, attributes
    /// and prototype as it had then: its built-in methods are the original ones.
    pub(crate) fn untouched(&self, guard: Val) -> Option<u32> {
        let V::Array(guard) = guard.unpack() else {
            return None;
        };
        let [object, shape, values @ ..] = self.elements(guard) else {
            return None;
        };
        let V::Object(index) = object.unpack() else {
            return None;
        };
        let rec = self.objects.get(index)?;
        let start = rec.start as usize;
        let same = shape.as_num() == Some(f64::from(rec.shape)) && self.slots.data.get(start..start + values.len())? == values;
        same.then_some(index)
    }

    /// Registers intrinsic `which` ahead of the prelude's `__vela_intrinsics`: the
    /// prototypes every object made after it must inherit from. `Function.prototype` is
    /// a function, kept as the object behind it, as any function prototype is.
    pub(crate) fn set_intrinsic(&mut self, pool: Pool<'_>, which: usize, value: Val) -> Result<(), RunError> {
        let value = if which == FUNCTION_PROTO { self.prototype_object(pool, value)? } else { value };
        let Some(slot) = self.intrinsics.get_mut(which) else {
            return Ok(());
        };
        *slot = value;
        if which == OBJECT_PROTO
            && let V::Object(proto) = value.unpack()
        {
            self.object_root = self.shapes.root(proto);
            self.proxy_shape = self.shapes.lone(proto, true);
        }
        Ok(())
    }

    /// `new_object(0)` without growing anything (for the threaded fast path).
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn try_new_object(&mut self) -> Option<Val> {
        self.try_new_object_with(self.object_root, 0, NO_MADE_FUNC)
    }

    /// An array of `len` elements and where they are in `slots`, for the caller to write,
    /// without growing anything (for the threaded fast paths).
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn try_new_array(&mut self, len: usize) -> Option<(Val, usize)> {
        if self.arrays.full() {
            return None;
        }
        let (start, capacity) = self.slots.try_alloc(len)?;
        let index = self.arrays.try_alloc(ArrayRec { start, len: len as u32, capacity, flags: 0, props: NO_OBJECT })?;
        self.allocated += size_of::<ArrayRec>() + capacity as usize * size_of::<Val>();
        Some((Val::array(index), start as usize))
    }

    /// An empty object with structure `shape` and room for `capacity` properties,
    /// without growing anything (for the threaded fast paths).
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn try_new_object_with(&mut self, shape: u32, capacity: u32, made_func: u32) -> Option<Val> {
        if capacity as usize <= READY_SLOTS {
            if self.ready.len() == 0 {
                self.refill();
            }
            let index = self.ready.pop()?;
            let rec = self.objects.items.get_mut(index as usize)?;
            (rec.shape, rec.made_func) = (shape, made_func);
            *self.objects.state.get_mut(index as usize)? = LIVE;
            self.allocated += size_of::<ObjectRec>() + READY_SLOTS * size_of::<Val>();
            return Some(Val::object(index));
        }
        let slab = &self.objects;
        if slab.full() {
            return None;
        }
        let (start, capacity) = self.slots.try_alloc(capacity as usize)?;
        // Never fails after the check above. If it did, the chunk would go unused until
        // the next reset: giving it back may grow a free list, a call.
        let index = self.objects.try_alloc(ObjectRec::new(shape, start, capacity, made_func))?;
        self.allocated += size_of::<ObjectRec>() + capacity as usize * size_of::<Val>();
        Some(Val::object(index))
    }

    /// Makes a batch of objects ready, the lowest of them to be taken first. Fewer, or none,
    /// when there is no room.
    #[cold]
    #[inline(never)]
    fn refill(&mut self) {
        let mut made = [0; BATCH];
        let mut count = 0;
        while count < BATCH {
            let Ok((start, capacity)) = self.slots.alloc(READY_SLOTS) else { break };
            let index = self.objects.alloc(ObjectRec::new(NO_SHAPE, start, capacity, NO_MADE_FUNC));
            self.objects.state[index as usize] = READY;
            made[count] = index;
            count += 1;
        }
        for &index in made[..count].iter().rev() {
            self.ready.push(index);
        }
        self.ready.filled += count as u32;
    }

    /// The ready objects, their states and the plans, for compiled code (see [taken]).
    pub(crate) fn ready_for_code(&mut self) -> (*mut u32, *mut u8, *const u8) {
        (self.ready.start_mut(), self.objects.states_mut(), self.plans.stored())
    }

    /// The interned name for computed key `key` (ToPropertyKey).
    pub(crate) fn key(&mut self, pool: Pool<'_>, key: Val) -> Result<u32, RunError> {
        match key.unpack() {
            V::Symbol(id) => {
                let symbol = self.symbols.get(id as usize).ok_or(Fault::SymbolRange)?;
                Ok(symbol.1)
            }
            V::Str(s) => {
                if let Some(atom) = self.known_key(key) {
                    return Ok(atom);
                }
                let atom = self.name_key(pool, key)?;
                if let S::Heap { block, len } = s
                    && len != LONG_STR
                    && let Some(rec) = self.blocks.get_mut(block)
                    && rec.used == len
                {
                    rec.atom = atom;
                    return Ok(atom);
                }
                self.remember_key(key, atom);
                Ok(atom)
            }
            V::Num(_) | V::Bool(_) | V::Null | V::Undefined => {
                if let Some(atom) = self.known_key(key) {
                    return Ok(atom);
                }
                let atom = self.name_key(pool, key)?;
                self.remember_key(key, atom);
                Ok(atom)
            }
            _ => self.name_key(pool, key),
        }
    }

    /// Remembers `key -> atom` in `key_atoms` until the next collection.
    fn remember_key(&mut self, key: Val, atom: u32) {
        if self.key_atoms.is_empty() {
            // No key is `UNINIT`.
            self.key_atoms.resize(1 << KEY_BITS, (Val::UNINIT.raw_bits(), 0));
        }
        self.key_atoms[key_place(key)] = (key.raw_bits(), atom);
    }

    /// The call that converts `key`, an object: the result of the instruction that asks, or
    /// what it runs `again` with.
    #[cold]
    pub(crate) fn convert_key(&mut self, key: Val, again: bool) -> RunError {
        let call = Pending::call(self.intrinsics[TO_PROPERTY_KEY], Val::UNDEFINED, &[key]);
        self.pending = Some(Pending { again, ..call });
        RunError::Fault(Fault::AccessorCall)
    }

    /// The error by which an instruction calls `function` and runs again with the result.
    pub(crate) fn ask_again(&mut self, function: Val, this: Val, args: &[Val]) -> RunError {
        self.pending = Some(Pending { again: true, ..Pending::call(function, this, args) });
        RunError::Fault(Fault::AccessorCall)
    }

    /// The atom of `key` when finding it costs nothing: a symbol's own, or a string's met
    /// lately (`known_key`). For the caches all sites share.
    #[inline(always)]
    fn cheap_key(&self, key: Val) -> Option<u32> {
        match key.unpack() {
            V::Symbol(id) => self.symbols.get(id as usize).map(|symbol| symbol.1),
            _ => self.known_key(key),
        }
    }

    /// The atom of `key`, if it is a string `key` met before: on its block when whole,
    /// else in `key_atoms` since the last collection.
    #[inline(always)]
    pub(crate) fn known_key(&self, key: Val) -> Option<u32> {
        if let V::Str(S::Heap { block, len }) = key.unpack()
            && len != LONG_STR
            && let Some(rec) = self.blocks.get(block)
            && rec.used == len
        {
            return (rec.atom != NO_ATOM).then_some(rec.atom);
        }
        let &(seen, atom) = self.key_atoms.get(key_place(key))?;
        (seen == key.raw_bits()).then_some(atom)
    }

    /// Whether `target` is an object with nothing of the host's: a typed array answers for
    /// names that are numbers itself.
    #[inline(always)]
    fn hostless(&self, target: Val) -> bool {
        matches!(target.unpack(), V::Object(index) if self.objects.get(index).is_some_and(|rec| !rec.is_host()))
    }

    fn name_key(&mut self, pool: Pool<'_>, key: Val) -> Result<u32, RunError> {
        let mut name = std::mem::take(&mut self.key);
        name.clear();
        let ascii = |name: &mut Vec<u16>, text: &str| name.extend(text.encode_utf16());
        match key.unpack() {
            V::Str(s) => {
                // A name already interned (most are) is found without copying it.
                let text = units(pool, self, s).wide();
                let found = self.atoms.find(pool, &text);
                if let Some(atom) = found {
                    self.key = name;
                    return Ok(atom);
                }
                name.extend_from_slice(&text);
            }
            V::Num(n) => number_units(n, &mut name),
            V::Bool(b) => ascii(&mut name, if b { "true" } else { "false" }),
            V::Null => ascii(&mut name, "null"),
            V::Undefined | V::Uninit | V::Cell(_) => ascii(&mut name, "undefined"),
            V::Object(_) => name.extend_from_slice(pool.get(OBJECT_STRING)),
            V::Array(index) => name.extend(self.joined(pool, index)?),
            V::BigInt(_) => name.extend(self.bigint_units(key, 10).unwrap_or_default()),
            V::Fn(_) | V::Closure(_) => name.extend(self.function_text(pool, key)),
            V::Symbol(_) => return Err(RunError::Fault(Fault::SymbolRange)),
        }
        let atom = self.atoms.intern(pool, &name);
        self.key = name;
        Ok(atom)
    }

    /// The object at `index`, which a live value names.
    fn object(&self, index: u32) -> Result<ObjectRec, RunError> {
        self.objects
            .get(index)
            .copied()
            .ok_or(Fault::ObjectRange).map_err(RunError::Fault)
    }

    /// What an own data property in `slot` holds, when `target` is an object of `shape`:
    /// the read a cache entry makes, for the host's field keys (`api::Key`).
    pub(crate) fn own_slot(&self, target: Val, shape: u32, slot: u32) -> Option<Val> {
        let V::Object(index) = target.unpack() else {
            return None;
        };
        let rec = self.objects.get(index)?;
        (rec.shape == shape).then(|| self.slots.data[(rec.start + slot) as usize])
    }

    fn proxy_set(&mut self, pool: Pool<'_>, target: Val, atom: u32, value: Val) -> Result<Ic, RunError> {
        if self.try_proxy_set_trapless(pool, target, atom, value)? {
            return Ok(Ic::EMPTY);
        }
        // OrdinarySet must retain the proxy as receiver even without a set trap.
        self.proxy_set_for(pool, target, atom, value, target)
    }

    /// The proxy's [[Set]], with `receiver` the object written to: the proxy itself, or one
    /// that has it on its prototype chain.
    /// Whether `call` is the prelude's write to a proxy.
    pub(crate) fn is_proxy_set(&self, call: &Pending) -> bool {
        call.argc == 3 && call.function == self.intrinsics[PROXY_SET]
    }

    fn proxy_set_for(&mut self, pool: Pool<'_>, proxy: Val, atom: u32, value: Val, receiver: Val) -> Result<Ic, RunError> {
        let prop = self.atom_to_val(pool, atom)?;
        self.pending = Some(Pending::call(self.intrinsics[PROXY_SET], proxy, &[prop, value, receiver]));
        Err(RunError::Fault(Fault::AccessorCall))
    }

    fn proxy_get(&mut self, pool: Pool<'_>, proxy: Val, atom: u32, receiver: Val) -> Result<Val, RunError> {
        // The prelude's slots are not properties: no proxy has one, and no trap sees them.
        if self.private_atoms.contains(&atom) {
            return Ok(Val::UNDEFINED);
        }
        if let Some(value) = self.get_trapless(pool, proxy, atom)? {
            return Ok(value);
        }
        let prop = self.atom_to_val(pool, atom)?;
        self.pending = Some(Pending::call(self.intrinsics[PROXY_GET], proxy, &[prop, receiver]));
        Err(RunError::Fault(Fault::AccessorCall))
    }

    /// Callable proxies do not allocate the final receiver here. Only
    /// forwarding to the target needs to read newTarget.prototype.
    pub(crate) fn get_site(&mut self, pool: Pool<'_>, target: Val, site: crate::load::Site) -> Result<Val, RunError> {
        if site.new_prototype && self.proxy_id(target).is_some() {
            return Ok(self.intrinsics[OBJECT_PROTO]);
        }
        self.get(pool, target, site.atom)
    }

    /// `target[atom]`. Never inlined: the interpreters' loops call it on their slow paths,
    /// and inlined it would crowd them.
    #[inline(never)]
    pub(crate) fn get(&mut self, pool: Pool<'_>, target: Val, atom: u32) -> Result<Val, RunError> {
        match target.unpack() {
            V::Object(index) => {
                let rec = self.object(index)?;
                if rec.is_proxy() {
                    return self.proxy_get(pool, target, atom, target);
                }
                if self.is_view(&rec)
                    && let Some(n) = self.typed_index(pool, target, atom)
                {
                    return Ok(self.typed_read(target, n));
                }
                self.look_up(pool, index, atom, target)
            }
            V::Array(index) => {
                let rec = self.array(index)?;
                if atom == LENGTH {
                    return Ok(Val::num(f64::from(self.len_of(index, &rec))));
                }
                let Some(i) = index_name(self.atoms.name(pool, atom)) else {
                    if rec.props != NO_OBJECT {
                        let props = self.object(rec.props)?;
                        if let Some((slot, flags)) = self.shapes.property(props.shape, atom) {
                            let value = self.slots.data[(props.start + slot) as usize];
                            if flags & shape::ACCESSOR != 0 {
                                return self.getter(value, target);
                            }
                            return Ok(value);
                        }
                    }
                    return self.array_inherited(pool, index, atom, target);
                };
                if let Some((value, flags)) = self.index_prop(index, atom) {
                    return if flags & shape::ACCESSOR != 0 { self.getter(value, target) } else { Ok(value) };
                }
                match self.item_of(index, &rec, i) {
                    Some(value) => Ok(value),
                    None if i < rec.len || self.proto_indices || rec.flags & CUSTOM_PROTO != 0 => {
                        self.array_inherited(pool, index, atom, target)
                    }
                    None => Ok(Val::UNDEFINED),
                }
            }
            V::Str(s) if atom == LENGTH => {
                let len = units(pool, self, s).len();
                Ok(Val::num(len as f64))
            }
            V::Str(s) => match index_name(self.atoms.name(pool, atom)) {
                Some(i) if !self.proto_indices || (i as usize) < units(pool, self, s).len() => self.char_at(pool, s, i),
                _ => self.inherited_from(pool, STRING_PROTO, atom, target),
            },
            V::Num(_) => self.inherited_from(pool, NUMBER_PROTO, atom, target),
            V::Symbol(_) => self.inherited_from(pool, SYMBOL_PROTO, atom, target),
            V::BigInt(_) => self.inherited_from(pool, BIGINT_PROTO, atom, target),
            V::Bool(_) => self.inherited_from(pool, BOOLEAN_PROTO, atom, target),
            V::Undefined | V::Null | V::Uninit | V::Cell(_) => Err(RunError::Fault(Fault::ReadNullish)),
            V::Fn(_) | V::Closure(_) => {
                if self.proxy_id(target).is_some() {
                    return self.proxy_get(pool, target, atom, target);
                }
                let object = self.as_object(pool, target)?;
                self.get_on(pool, object, atom, target)
            }
        }
    }

    /// What array `index` inherits under `atom`: from `Array.prototype`, or from its own
    /// prototype when it has one (`CUSTOM_PROTO`).
    fn array_inherited(&mut self, pool: Pool<'_>, index: u32, atom: u32, receiver: Val) -> Result<Val, RunError> {
        let rec = self.array(index)?;
        if rec.flags & CUSTOM_PROTO == 0 {
            return self.inherited_from(pool, ARRAY_PROTO, atom, receiver);
        }
        match self.shapes.proto(self.object(rec.props)?.shape) {
            NO_PROTO => Ok(Val::UNDEFINED),
            proto => self.look_up(pool, proto, atom, receiver),
        }
    }

    /// `new.target` in a function called with `this`: the constructor, when `new` made
    /// `this` (and has not finished); else `undefined`.
    pub(crate) fn new_target(&self, this: Val) -> Val {
        match self.constructing {
            Some((object, callee)) if object == this => callee,
            _ => Val::UNDEFINED,
        }
    }

    /// `Function.prototype.toString` of `target`: its source text, `Some(None)` for a
    /// built-in (the prelude shows `[native code]`), `None` for a non-function.
    pub(crate) fn function_source(&self, pool: Pool<'_>, target: Val) -> Option<Option<Vec<u16>>> {
        let target = match target.unpack() {
            // A class: its constructor's, which is the class's text.
            V::Object(_) => self.constructor(target)?,
            _ => target,
        };
        let func = match target.unpack() {
            V::Fn(func) => func,
            V::Closure(index) => self.closure(index)?.func,
            _ => return None,
        };
        let meta = self.fn_meta(pool, func)?;
        Some(meta.source.as_ref().map(|source| source.get().encode_utf16().collect()))
    }

    pub(crate) fn fn_meta<'a>(&'a self, pool: Pool<'a>, func: u32) -> Option<&'a FnMeta> {
        let idx = func as usize;
        if idx < pool.fns.len() {
            pool.fns.get(idx)
        } else {
            self.dyn_fn_meta.get(func.checked_sub(self.dyn_fn_base)? as usize)
        }
    }

    /// A function as a string (its `toString`): its source text, or V8's text for a
    /// built-in.
    pub(crate) fn function_text(&self, pool: Pool<'_>, target: Val) -> Vec<u16> {
        match self.function_source(pool, target) {
            Some(Some(text)) => text,
            _ => {
                let name = match target.unpack() {
                    V::Fn(func) => Some(func),
                    V::Closure(index) => self.closure(index).map(|rec| rec.func),
                    _ => None,
                }
                .and_then(|func| self.fn_meta(pool, func))
                .map(|meta| String::from_utf16_lossy(meta.name.units(pool.units)))
                .unwrap_or_default();
                format!("function {name}() {{ [native code] }}").encode_utf16().collect()
            }
        }
    }

    /// Array `index`'s prototype: `Array.prototype` unless it was given another.
    fn array_proto(&self, index: u32) -> Result<Val, RunError> {
        let rec = self.array(index)?;
        if rec.flags & CUSTOM_PROTO == 0 {
            return Ok(self.intrinsics[ARRAY_PROTO]);
        }
        Ok(match self.shapes.proto(self.object(rec.props)?.shape) {
            NO_PROTO => Val::NULL,
            proto => self.prototype_value(proto),
        })
    }

    /// A primitive's or an array's property `atom`, from the prototype the prelude registered
    /// at `intrinsic`.
    fn inherited_from(&mut self, pool: Pool<'_>, intrinsic: usize, atom: u32, receiver: Val) -> Result<Val, RunError> {
        match self.intrinsics[intrinsic].unpack() {
            V::Object(index) => self.look_up(pool, index, atom, receiver),
            _ => Ok(Val::UNDEFINED),
        }
    }

    /// Property `atom` of object `holder` (own or inherited), with a getter run on
    /// `receiver`: `super.x`.
    pub(crate) fn get_on(&mut self, pool: Pool<'_>, holder: Val, atom: u32, receiver: Val) -> Result<Val, RunError> {
        match holder.unpack() {
            V::Object(_) if self.proxy_id(holder).is_some() => self.proxy_get(pool, holder, atom, receiver),
            V::Object(index) => self.look_up(pool, index, atom, receiver),
            _ => self.get(pool, holder, atom),
        }
    }

    /// Property `atom` of object `index`, own or inherited, with a getter run on `receiver`.
    fn look_up(&mut self, pool: Pool<'_>, index: u32, atom: u32, receiver: Val) -> Result<Val, RunError> {
        let rec = self.object(index)?;
        if self.chain_has_array(rec.shape) {
            return self.look_up_arrays(pool, index, atom, receiver);
        }
        let ic = self.find(rec.shape, atom)?;
        if ic.chain == Chain::NEVER
            && let Some(proxy) = self.proxy_above(rec.shape, ic.holder)?
        {
            return self.proxy_get(pool, proxy, atom, receiver);
        }
        let value = self.found(&rec, ic).ok_or(Fault::ObjectRange)?;
        if ic.shape & cache::GETTER != 0 {
            return self.getter(value, receiver);
        }
        Ok(value)
    }

    /// The first proxy among the prototypes of `shape` before `holder`: it answers for all
    /// that come after it.
    #[cold]
    fn proxy_above(&self, shape: u32, holder: u32) -> Result<Option<Val>, RunError> {
        let mut at = self.shapes.proto(shape);
        while at != NO_PROTO && at != holder {
            let rec = self.object(at)?;
            if rec.is_proxy() {
                return Ok(Some(self.prototype_value(at)));
            }
            at = self.shapes.proto(rec.shape);
        }
        Ok(None)
    }

    /// Where objects with structure `shape` have property `atom`.
    fn find(&mut self, shape: u32, atom: u32) -> Result<Ic, RunError> {
        // Array indices change without a shape change, so a chain that includes an
        // array cannot keep an inherited or absent cache entry.
        if self.chain_has_array(shape) {
            if let Some((slot, flags)) = self.shapes.property(shape, atom) {
                let mut ic = Ic::existing(shape, slot);
                if flags & shape::ACCESSOR != 0 {
                    ic.shape |= cache::GETTER;
                }
                return Ok(ic);
            }
            return Ok(Ic { shape, slot: 0, next: shape, holder: cache::ABSENT, chain: Chain::NEVER });
        }
        if let Some(ic) = self.shared.get(shape, atom)
            && (ic.holder == NO_PROTO || self.chains.holds(ic.chain))
        {
            return Ok(ic);
        }
        let ic = match self.shapes.property(shape, atom) {
            Some((slot, flags)) => {
                let mut ic = Ic::existing(shape, slot);
                if flags & shape::ACCESSOR != 0 {
                    ic.shape |= cache::GETTER;
                }
                ic
            }
            None => {
                let chain = self.chain(shape)?;
                self.find_up(shape, self.shapes.proto(shape), atom, chain)?
            }
        };
        self.shared.put(shape, atom, ic);
        Ok(ic)
    }

    /// Where the prototypes from `holder` up, which make up `chain`, have property `atom`,
    /// for receivers of structure or kind `shape`.
    fn find_up(&mut self, shape: u32, mut holder: u32, atom: u32, chain: Chain) -> Result<Ic, RunError> {
        while holder != NO_PROTO {
            let proto = self.object(holder)?.shape;
            if let Some((slot, flags)) = self.shapes.property(proto, atom) {
                let getter = if flags & shape::ACCESSOR != 0 { cache::GETTER } else { 0 };
                return Ok(Ic { shape: shape | getter, slot, next: shape, holder, chain });
            }
            holder = self.shapes.proto(proto);
        }
        Ok(Ic { shape, slot: 0, next: shape, holder: cache::ABSENT, chain })
    }

    /// The prototypes of objects with structure `shape`, watched for changes.
    fn chain(&mut self, shape: u32) -> Result<Chain, RunError> {
        let proto = self.shapes.proto(shape);
        if proto == NO_PROTO {
            return Ok(Chain::ALWAYS);
        }
        let id = match self.shapes.chain(shape) {
            Some(id) => id,
            None => {
                let id = self.chains.add();
                self.shapes.set_chain(shape, id);
                id
            }
        };
        match self.chains.live(id) {
            Some(chain) => Ok(chain),
            None => self.watch(id, proto),
        }
    }

    #[cold]
    #[inline(never)]
    fn watch(&mut self, id: u32, proto: u32) -> Result<Chain, RunError> {
        let mut objects = Vec::new();
        let mut at = proto;
        while at != NO_PROTO {
            let rec = self.object(at)?;
            if rec.is_proxy() {
                return Ok(Chain::NEVER);
            }
            objects.push(at);
            at = self.shapes.proto(rec.shape);
        }
        for &object in &objects {
            self.objects.items[object as usize].watched = 1;
        }
        Ok(self.chains.watch(id, &objects))
    }

    /// Object `index` gets structure `shape`: how every change to an object in use is made,
    /// since caches may assume it has the old one.
    #[inline(always)]
    fn restructure(&mut self, index: u32, shape: u32) {
        let rec = &mut self.objects.items[index as usize];
        rec.shape = shape;
        if rec.watched != 0 {
            rec.watched = 0;
            self.chains.changed(index);
        }
    }

    /// Reading accessor `pair` on `receiver`: `undefined` without a getter, else the
    /// getter call, left in `pending`.
    fn getter(&mut self, pair: Val, receiver: Val) -> Result<Val, RunError> {
        let function = match pair.unpack() {
            V::Array(index) => self.elements(index).first().copied().unwrap_or(Val::UNDEFINED),
            _ => Val::UNDEFINED,
        };
        if function == Val::UNDEFINED {
            return Ok(Val::UNDEFINED);
        }
        if let Some(value) = self.fast_getter(function, receiver)? {
            return Ok(value);
        }
        self.pending = Some(Pending::getter(function, receiver));
        Err(RunError::Fault(Fault::AccessorCall))
    }

    /// Writing `value` through accessor `pair` on `receiver`: the setter call, left in
    /// `pending`; without a setter, a `TypeError` (strict mode).
    fn setter(&mut self, pair: Val, receiver: Val, value: Val) -> Result<Ic, RunError> {
        let function = match pair.unpack() {
            V::Array(index) => self.elements(index).get(1).copied().unwrap_or(Val::UNDEFINED),
            _ => Val::UNDEFINED,
        };
        if function == Val::UNDEFINED {
            return Err(RunError::Fault(Fault::GetterOnly));
        }
        self.pending = Some(Pending::setter(function, receiver, value));
        Err(RunError::Fault(Fault::AccessorCall))
    }

    /// The object holding function `f`'s own properties, made the first time a program
    /// touches one: `length` and `name` (as V8 orders them) and, for a function `new`
    /// can call, `prototype` (an object whose `constructor` is `f`). It inherits from
    /// `Function.prototype`. `None` when `f` is not a function.
    pub(crate) fn function_object(&mut self, pool: Pool<'_>, f: Val) -> Result<Option<u32>, RunError> {
        let func = match f.unpack() {
            V::Fn(func) => {
                if let Some(&index) = self.fn_objects.get(func as usize)
                    && index != NO_OBJECT
                {
                    return Ok(Some(index));
                }
                func
            }
            V::Closure(index) => {
                let rec = self.closure(index).ok_or(Fault::ClosureRange)?;
                if rec.props != NO_OBJECT {
                    return Ok(Some(rec.props));
                }
                if rec.bound != NO_ARRAY {
                    return self.bound_object(pool, index, rec.bound).map(Some);
                }
                rec.func
            }
            _ => return Ok(None),
        };
        let (name, length, constructible, generator, is_async) = self.fn_meta(pool, func).map_or(
            (Vec::new(), 0, false, false, false),
            |meta| (meta.name.units(pool.units).to_vec(), meta.length, meta.constructible, meta.generator, meta.is_async),
        );
        let name = &name[..];
        let intrinsic = |heap: &Self, which: usize| match heap.intrinsics[which].unpack() {
            V::Object(_) => heap.intrinsics[which],
            _ => Val::NULL,
        };
        let proto = intrinsic(
            self,
            if generator && is_async {
                ASYNC_GENERATOR_FUNCTION_PROTO
            } else if generator {
                GENERATOR_FUNCTION_PROTO
            } else if is_async {
                ASYNC_FUNCTION_PROTO
            } else {
                FUNCTION_PROTO
            },
        );
        let object = self.new_object_proto(proto)?;
        let V::Object(index) = object.unpack() else {
            unreachable!("new_object_proto makes an object")
        };
        match f.unpack() {
            V::Fn(func) => {
                let func = func as usize;
                if self.fn_objects.len() <= func {
                    self.fn_objects.resize(func + 1, NO_OBJECT);
                }
                self.fn_objects[func] = index;
            }
            V::Closure(closure) => self.closures.items[closure as usize].props = index,
            _ => {}
        }
        let named = |heap: &mut Self, name: &str| -> Result<u32, RunError> {
            let name = heap.alloc_utf8(name)?;
            heap.key(pool, name)
        };
        self.add_property(index, LENGTH, Val::num(f64::from(length)), shape::CONFIGURABLE)?;
        let name = self.alloc_str(name)?;
        let atom = named(self, "name")?;
        self.add_property(index, atom, name, shape::CONFIGURABLE)?;
        if constructible {
            let prototype = self.new_object(1)?;
            let V::Object(prototype_index) = prototype.unpack() else {
                unreachable!("new_object makes an object")
            };
            let constructor = named(self, "constructor")?;
            self.add_property(prototype_index, constructor, f, shape::WRITABLE | shape::CONFIGURABLE)?;
            self.add_property(index, PROTOTYPE, prototype, shape::WRITABLE)?;
        } else if generator {
            // Its generators' prototype, with no `constructor`.
            let which = if is_async { ASYNC_GENERATOR_PROTO } else { GENERATOR_PROTO };
            let prototype = self.new_object_proto(intrinsic(self, which))?;
            self.add_property(index, PROTOTYPE, prototype, shape::WRITABLE)?;
        }
        Ok(Some(index))
    }

    /// `value`, or for a function, the object holding its properties.
    pub(crate) fn as_object(&mut self, pool: Pool<'_>, value: Val) -> Result<Val, RunError> {
        Ok(match self.function_object(pool, value)? {
            Some(index) => Val::object(index),
            None => value,
        })
    }

    // Property descriptors live on the wrapped object. Forward through nested
    // proxies as ownKeys does, rejecting revoked proxies along the way.
    fn descriptor_target(&mut self, pool: Pool<'_>, mut target: Val) -> Result<Val, RunError> {
        while let V::Object(index) = target.unpack() {
            let Some(id) = self.links.get(&self.object(index)?, Kind::Proxy) else { break };
            target = self.proxies.get(id as usize).filter(|p| !p.revoked)
                .ok_or(Fault::ProxyRevoked)?.target;
        }
        self.as_object(pool, target)
    }

    pub(crate) fn prototype_object(&mut self, pool: Pool<'_>, proto: Val) -> Result<Val, RunError> {
        if let Some(index) = self.function_object(pool, proto)? {
            self.callable_protos.insert(index, proto);
            return Ok(Val::object(index));
        }
        if let V::Array(index) = proto.unpack() {
            return self.array_as_prototype(pool, index, proto);
        }
        Ok(proto)
    }

    /// The property object that stands for array `index` in a prototype chain.
    /// Named lookups continue to the array's prototype; indices are read from the array.
    fn array_as_prototype(&mut self, pool: Pool<'_>, index: u32, array: Val) -> Result<Val, RunError> {
        let props = self.array_props(pool, index)?;
        if self.array(index)?.flags & CUSTOM_PROTO == 0
            && self.shapes.proto(self.object(props)?.shape) == NO_PROTO
            && let V::Object(array_proto) = self.intrinsics[ARRAY_PROTO].unpack()
        {
            let extensible = self.shapes.extensible(self.object(props)?.shape);
            self.reshape_onto(props, array_proto, extensible, |_, flags| Some(flags))?;
        }
        self.callable_protos.insert(props, array);
        if !self.array_protos.contains(&props) {
            self.array_protos.push(props);
        }
        Ok(Val::object(props))
    }

    /// The array whose property object is `props`, when that array is a prototype.
    fn array_of_proto(&self, props: u32) -> Option<u32> {
        match self.callable_protos.get(&props).copied()?.unpack() {
            V::Array(index) => Some(index),
            _ => None,
        }
    }

    /// Whether a prototype of objects with structure `shape` is an array.
    fn chain_has_array(&self, shape: u32) -> bool {
        if self.array_protos.is_empty() {
            return false;
        }
        let mut holder = self.shapes.proto(shape);
        while holder != NO_PROTO {
            if self.array_protos.contains(&holder) {
                return true;
            }
            let Some(rec) = self.objects.get(holder) else {
                return false;
            };
            holder = self.shapes.proto(rec.shape);
        }
        false
    }

    /// [`look_up`](Self::look_up) when an array is on the prototype chain.
    fn look_up_arrays(&mut self, pool: Pool<'_>, index: u32, atom: u32, receiver: Val) -> Result<Val, RunError> {
        let rec = self.object(index)?;
        if let Some((slot, flags)) = self.shapes.property(rec.shape, atom) {
            let value = self.slots.data[(rec.start + slot) as usize];
            if flags & shape::ACCESSOR != 0 {
                return self.getter(value, receiver);
            }
            return Ok(value);
        }
        let mut holder = self.shapes.proto(rec.shape);
        while holder != NO_PROTO {
            let proto = self.object(holder)?;
            if proto.is_proxy() {
                return self.proxy_get(pool, self.prototype_value(holder), atom, receiver);
            }
            if let Some(array) = self.array_of_proto(holder) {
                if let Some(value) = self.array_proto_property(pool, array, atom, receiver)? {
                    return Ok(value);
                }
            } else if let Some((slot, flags)) = self.shapes.property(proto.shape, atom) {
                let value = self.slots.data[(proto.start + slot) as usize];
                if flags & shape::ACCESSOR != 0 {
                    return self.getter(value, receiver);
                }
                return Ok(value);
            }
            holder = self.shapes.proto(proto.shape);
        }
        Ok(Val::UNDEFINED)
    }

    /// Own `atom` of array `index` when that array is a prototype: length, an element,
    /// an index accessor, or a named property. `None` when the lookup continues.
    fn array_proto_property(
        &mut self,
        pool: Pool<'_>,
        index: u32,
        atom: u32,
        receiver: Val,
    ) -> Result<Option<Val>, RunError> {
        let rec = self.array(index)?;
        if atom == LENGTH {
            return Ok(Some(Val::num(f64::from(self.len_of(index, &rec)))));
        }
        if let Some(i) = index_name(self.atoms.name(pool, atom)) {
            if let Some((value, flags)) = self.index_prop(index, atom) {
                return if flags & shape::ACCESSOR != 0 { self.getter(value, receiver).map(Some) } else { Ok(Some(value)) };
            }
            return Ok(self.item_of(index, &rec, i));
        }
        if rec.props != NO_OBJECT {
            let props = self.object(rec.props)?;
            if let Some((slot, flags)) = self.shapes.property(props.shape, atom) {
                let value = self.slots.data[(props.start + slot) as usize];
                if flags & shape::ACCESSOR != 0 {
                    return self.getter(value, receiver).map(Some);
                }
                return Ok(Some(value));
            }
        }
        Ok(None)
    }

    fn prototype_value(&self, index: u32) -> Val {
        self.callable_protos.get(&index).copied().unwrap_or_else(|| Val::object(index))
    }

    /// `Object.getPrototypeOf(value)`: an object, or `null`.
    pub(crate) fn prototype_of(&mut self, pool: Pool<'_>, value: Val) -> Result<Val, RunError> {
        let value = self.as_object(pool, value)?;
        let intrinsic = |heap: &Self, which: usize| match heap.intrinsics[which].unpack() {
            V::Object(_) => heap.intrinsics[which],
            _ => Val::NULL,
        };
        Ok(match value.unpack() {
            V::Object(index) => match self.shapes.proto(self.object(index)?.shape) {
                NO_PROTO => Val::NULL,
                proto => self.prototype_value(proto),
            },
            V::Array(index) if self.array(index)?.flags & CUSTOM_PROTO != 0 => self.array_proto(index)?,
            V::Array(_) => intrinsic(self, ARRAY_PROTO),
            V::Str(_) => intrinsic(self, STRING_PROTO),
            V::Num(_) => intrinsic(self, NUMBER_PROTO),
            V::BigInt(_) => intrinsic(self, BIGINT_PROTO),
            V::Bool(_) => intrinsic(self, BOOLEAN_PROTO),
            V::Symbol(_) => intrinsic(self, SYMBOL_PROTO),
            V::Undefined | V::Null => {
                return Err(RunError::Fault(Fault::NullishToObject));
            }
            _ => Val::NULL,
        })
    }

    /// `Object.setPrototypeOf(target, proto)` for an object: `proto` an object or `null`.
    pub(crate) fn set_prototype(&mut self, pool: Pool<'_>, target: Val, proto: Val) -> Result<(), RunError> {
        let target = self.as_object(pool, target)?;
        let proto = self.prototype_object(pool, proto)?;
        let proto = match proto.unpack() {
            V::Object(index) => index,
            V::Null => NO_PROTO,
            _ => return Err(RunError::Fault(Fault::BadPrototype)),
        };
        if let V::Array(array) = target.unpack() {
            return self.set_array_prototype(pool, array, proto);
        }
        let V::Object(index) = target.unpack() else {
            return Err(RunError::Fault(Fault::FixedPrototype));
        };
        // A cycle would make lookups loop forever.
        let mut at = proto;
        while at != NO_PROTO {
            if at == index {
                return Err(RunError::Fault(Fault::CyclicPrototype));
            }
            at = self.shapes.proto(self.object(at)?.shape);
        }
        let rec = self.object(index)?;
        if !self.shapes.extensible(rec.shape) && self.shapes.proto(rec.shape) != proto {
            return Err(RunError::Fault(Fault::NotExtensible));
        }
        let extensible = self.shapes.extensible(rec.shape);
        // Whatever comes between it and `Object.prototype` may have elements, now or later.
        let indexed = [ARRAY_PROTO, STRING_PROTO].iter().any(|&proto| self.intrinsics[proto] == Val::object(index));
        if indexed && self.intrinsics[OBJECT_PROTO] != Val::object(proto) {
            self.proto_indices = true;
        }
        self.reshape_onto(index, proto, extensible, |_, flags| Some(flags))
    }

    /// `Object.setPrototypeOf(array, proto)`: kept as its property object's prototype.
    fn set_array_prototype(&mut self, pool: Pool<'_>, array: u32, proto: u32) -> Result<(), RunError> {
        let rec = self.array(array)?;
        let standard = matches!(self.intrinsics[ARRAY_PROTO].unpack(), V::Object(index) if index == proto);
        if rec.flags & CUSTOM_PROTO == 0 && standard {
            return Ok(());
        }
        if rec.flags & NOT_EXTENSIBLE != 0 {
            return Err(RunError::Fault(Fault::NotExtensible));
        }
        let props = self.array_props(pool, array)?;
        let mut at = proto;
        while at != NO_PROTO {
            if at == props {
                return Err(RunError::Fault(Fault::CyclicPrototype));
            }
            at = self.shapes.proto(self.object(at)?.shape);
        }
        let extensible = self.shapes.extensible(self.object(props)?.shape);
        self.reshape_onto(props, proto, extensible, |_, flags| Some(flags))?;
        self.arrays.items[array as usize].flags |= CUSTOM_PROTO;
        Ok(())
    }

    /// Whether a prototype of array `index` before `Array.prototype` has its own `atom`.
    fn overridden(&mut self, index: u32, atom: u32) -> Result<bool, RunError> {
        let array_proto = match self.intrinsics[ARRAY_PROTO].unpack() {
            V::Object(proto) => proto,
            _ => NO_PROTO,
        };
        let mut at = self.shapes.proto(self.object(self.array(index)?.props)?.shape);
        while at != NO_PROTO && at != array_proto {
            let rec = self.object(at)?;
            if self.shapes.property(rec.shape, atom).is_some() {
                return Ok(true);
            }
            at = self.shapes.proto(rec.shape);
        }
        Ok(false)
    }

    /// Gives object `target` (a class) the prototype `parent` (a class or function), or
    /// `Function.prototype` without one: how a subclass inherits static members.
    pub(crate) fn set_class_parent(&mut self, pool: Pool<'_>, target: Val, parent: Val) -> Result<(), RunError> {
        let V::Object(index) = target.unpack() else {
            return Ok(());
        };
        // A function parent is kept as its own prototype value, so
        // `Object.getPrototypeOf(target)` gives back that function.
        let parent = if parent == Val::UNDEFINED {
            self.intrinsics[FUNCTION_PROTO]
        } else {
            self.prototype_object(pool, parent)?
        };
        let proto = match parent.unpack() {
            V::Object(proto) => proto,
            _ => NO_PROTO,
        };
        let rec = self.object(index)?;
        let extensible = self.shapes.extensible(rec.shape);
        self.reshape_onto(index, proto, extensible, |_, flags| Some(flags))
    }

    /// Lets built-in `class` be called without `new`, as `how` says.
    pub(crate) fn set_class_call(&mut self, class: Val, how: ClassCall) {
        if let V::Object(index) = class.unpack()
            && let Some(rec) = self.objects.get_mut(index)
        {
            rec.class_call = how as u8 + 1;
        }
    }

    /// What calling `class` without `new` does; `None` (a `TypeError`) for most classes.
    pub(crate) fn class_call(&self, class: Val) -> Option<ClassCall> {
        let V::Object(index) = class.unpack() else {
            return None;
        };
        match self.objects.get(index)?.class_call {
            NO_CLASS_CALL => None,
            1 => Some(ClassCall::Constructor),
            _ => Some(ClassCall::Construct),
        }
    }

    /// Whether the prelude registered intrinsic `intrinsic`.
    pub(crate) fn registered(&self, intrinsic: usize) -> bool {
        matches!(self.intrinsics[intrinsic].unpack(), V::Object(_))
    }

    /// ToPrimitive of the plain object `value` with `hint`: the function to call for it, or
    /// what it is. `None` for proxies, getters, classes and what is not a function, which
    /// the prelude tells apart.
    pub(crate) fn conversion(&mut self, pool: Pool<'_>, value: Val, hint: Hint) -> Result<Option<Conversion>, RunError> {
        let V::Object(index) = value.unpack() else {
            return Ok(None);
        };
        if self.object(index)?.is_proxy() {
            return Ok(None);
        }
        let symbol = self.intrinsics[TO_PRIMITIVE_SYMBOL];
        let (value_of, to_string) = (self.intrinsics[OBJECT_VALUE_OF], self.intrinsics[OBJECT_TO_STRING]);
        if [symbol, value_of, to_string].contains(&Val::UNDEFINED) {
            return Ok(None);
        }
        let exotic = self.key(pool, symbol)?;
        let Some(exotic) = self.data_get(value, exotic) else { return Ok(None) };
        if !exotic.is_nullish() {
            return Ok(self.enterable(exotic).then_some(Conversion::Call { method: exotic, hint: Some(hint), second: true }));
        }
        let first = if hint == Hint::String { TO_STRING } else { VALUE_OF };
        let Some(mut method) = self.data_get(value, first) else { return Ok(None) };
        // `Object.prototype.valueOf` gives the object: `toString` is next.
        let second = hint != Hint::String && method == value_of;
        if second {
            let Some(next) = self.data_get(value, TO_STRING) else { return Ok(None) };
            method = next;
        }
        if method == to_string {
            return Ok(self.object_tag(pool, value)?.map(Conversion::Text));
        }
        Ok(self.enterable(method).then_some(Conversion::Call { method, hint: None, second }))
    }

    /// Whether `method` is a function a call enters as it is.
    pub(crate) fn enterable(&self, method: Val) -> bool {
        method.is_function() && !self.needs_new(method) && self.proxy_id(method).is_none()
    }

    /// Whether a proxy's trap for `op` may answer `answer` for property `atom` of `target`,
    /// which is no proxy: the invariants of [[Get]], [[Set]] (a write that was done) and
    /// [[HasProperty]] (ECMAScript 10.5.7 to 10.5.9).
    pub(crate) fn trap_may_answer(&mut self, pool: Pool<'_>, target: Val, atom: u32, op: ProxyOp, answer: Val) -> Result<bool, RunError> {
        if op == ProxyOp::Has && answer == Val::TRUE {
            return Ok(true);
        }
        let plain = target.as_object().filter(|_| self.hostless(target)).and_then(|index| self.objects.get(index)).map(|rec| rec.shape);
        let flags = match plain {
            Some(shape) => self.shapes.property(shape, atom).map(|(_, flags)| flags),
            None => self.own_flags(pool, target, atom)?,
        };
        let Some(flags) = flags else { return Ok(true) };
        let value = match op {
            ProxyOp::Has => return Ok(flags & shape::CONFIGURABLE != 0 && !self.restricted(pool, target, 1)?),
            ProxyOp::Get => answer,
            ProxyOp::Set(value) => value,
        };
        if flags & (shape::CONFIGURABLE | shape::EXPORT) != 0 {
            return Ok(true);
        }
        if flags & shape::ACCESSOR != 0 {
            let which = usize::from(op != ProxyOp::Get);
            let half = match self.own_accessor(pool, target, atom)?.map(Val::unpack) {
                Some(V::Array(pair)) => self.elements(pair).get(which).copied().unwrap_or(Val::UNDEFINED),
                _ => Val::UNDEFINED,
            };
            return Ok(half != Val::UNDEFINED || (op == ProxyOp::Get && value == Val::UNDEFINED));
        }
        if flags & shape::WRITABLE != 0 {
            return Ok(true);
        }
        let stored = self.get(pool, target, atom)?;
        Ok(self.same_value(pool, value, stored))
    }

    /// The pair `[getter, setter]` of `target`'s own accessor `atom`.
    fn own_accessor(&mut self, pool: Pool<'_>, target: Val, atom: u32) -> Result<Option<Val>, RunError> {
        let holder = match target.unpack() {
            V::Array(index) => match self.index_prop(index, atom) {
                Some((pair, _)) => return Ok(Some(pair)),
                None => self.array(index)?.props,
            },
            _ => self.as_object(pool, target)?.as_object().unwrap_or(NO_OBJECT),
        };
        let Some(rec) = self.objects.get(holder).copied() else { return Ok(None) };
        let slot = self.shapes.property(rec.shape, atom).filter(|(_, flags)| flags & shape::ACCESSOR != 0);
        Ok(slot.map(|(slot, _)| self.slots.data[(rec.start + slot) as usize]))
    }

    /// `Object.prototype.toString` of a plain object or array. `None` when only the prelude
    /// can tell: for a proxy, a getter, and what a built-in class made.
    pub(crate) fn object_tag(&mut self, pool: Pool<'_>, value: Val) -> Result<Option<Val>, RunError> {
        let symbol = self.intrinsics[TO_STRING_TAG];
        // The last the prelude registers.
        if self.intrinsics[REGEXP_MATCHER] == Val::UNDEFINED || self.constructor(value).is_some() {
            return Ok(None);
        }
        if let V::Object(index) = value.unpack() {
            let shape = self.object(index)?.shape;
            if self.untagged != shape {
                for slot in [PRIMITIVE_SLOT, ERROR_DATA, REGEXP_MATCHER, DATE_VALUE, ARGUMENTS_TAG] {
                    let slot = self.key(pool, self.intrinsics[slot])?;
                    if self.shapes.property(shape, slot).is_some() {
                        return Ok(None);
                    }
                }
                self.untagged = shape;
            }
        }
        let tag = self.key(pool, symbol)?;
        let Some(tag) = self.data_get(value, tag) else { return Ok(None) };
        let V::Str(tag) = tag.unpack() else {
            return Ok(Some(Val::str(if self.is_array(value)? { ARRAY_STRING } else { OBJECT_STRING })));
        };
        let mut text: Vec<u16> = "[object ".encode_utf16().collect();
        units(pool, self, tag).append_to(&mut text);
        text.push(u16::from(b']'));
        self.alloc_str(&text).map(Some)
    }

    /// The prelude function that applies an operator to `a` and `b` when one is an
    /// object, converting it through its `valueOf` or `toString`; `None` when neither
    /// is, or without the prelude. `==` (`equality`) converts only an object compared
    /// with a primitive other than `null` and `undefined`.
    #[inline]
    pub(crate) fn object_operator(&self, a: Val, b: Val, equality: bool) -> Option<Val> {
        let applies = if equality {
            let primitive = |v: Val| {
                matches!(v.unpack(), V::Num(_) | V::Str(_) | V::Bool(_) | V::Symbol(_) | V::BigInt(_))
            };
            (a.converts() && primitive(b)) || (b.converts() && primitive(a))
        } else {
            a.converts() || b.converts()
        };
        let helper = self.intrinsics[OBJECT_OPERATOR];
        (applies && helper.is_function()).then_some(helper)
    }

    /// `target[atom] = value`, and the cache entry that would repeat it. Never inlined, as
    /// `get`.
    #[inline(never)]
    pub(crate) fn set(
        &mut self,
        pool: Pool<'_>,
        target: Val,
        atom: u32,
        value: Val,
    ) -> Result<Ic, RunError> {
        if matches!(target.unpack(), V::Fn(_) | V::Closure(_)) {
            if self.proxy_id(target).is_some() {
                return self.proxy_set(pool, target, atom, value);
            }
            let object = self.as_object(pool, target)?;
            return self.set_receiver(pool, object, target, atom, value).map(|_| Ic::EMPTY);
        }
        if let V::Array(index) = target.unpack() {
            if atom == LENGTH {
                if matches!(value.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)) {
                    // Its conversion may call: the prelude's `setArrayLength`.
                    self.pending = Some(Pending::setter(self.intrinsics[SET_ARRAY_LENGTH], target, value));
                    return Err(RunError::Fault(Fault::AccessorCall));
                }
                let len = array_length(Val::num(to_number(pool, self, value)?))?;
                if self.array(index)?.flags & (FROZEN | LENGTH_FIXED) != 0 {
                    return Err(RunError::Fault(Fault::ReadOnly));
                }
                self.resize(pool, index, len)?;
            } else if let Some(i) = index_name(self.atoms.name(pool, atom)) {
                if let Some((held, flags)) = self.index_prop(index, atom) {
                    return self.set_index_prop(index, atom, held, flags, target, value);
                }
                if self.inherits_index_write(index, i)? && self.array_inherited_set(pool, index, atom, target, value)? {
                    return Ok(Ic::EMPTY);
                }
                self.set_element(index, i, value)?;
            } else {
                let props = self.array_props(pool, index)?;
                // The array's own object has no prototype unless one was set: look up
                // `Array.prototype`'s chain for a setter first.
                if self.array(index)?.flags & CUSTOM_PROTO == 0
                    && self.shapes.property(self.object(props)?.shape, atom).is_none()
                    && self.array_inherited_set(pool, index, atom, target, value)?
                {
                    return Ok(Ic::EMPTY);
                }
                self.set_receiver(pool, Val::object(props), target, atom, value)?;
            }
            return Ok(Ic::EMPTY);
        }
        self.set_receiver(pool, target, target, atom, value)
    }

    /// `target[atom] = value` for a primitive: only a setter it inherits (or a proxy among
    /// its prototypes) can take it.
    fn set_on_primitive(&mut self, pool: Pool<'_>, target: Val, atom: u32, value: Val) -> Result<Ic, RunError> {
        if matches!(target.unpack(), V::Undefined | V::Null) {
            return Err(RunError::Fault(Fault::SetNullish));
        }
        if let V::Str(s) = target.unpack() {
            let index = index_name(self.atoms.name(pool, atom));
            if atom == LENGTH || index.is_some_and(|i| (i as usize) < units(pool, self, s).len()) {
                return Err(RunError::Fault(Fault::ReadOnly));
            }
        }
        if let V::Object(proto) = self.prototype_of(pool, target)?.unpack()
            && let Some(ic) = self.inherited_set(pool, proto, atom, target, value)?
        {
            return Ok(ic);
        }
        Err(RunError::Fault(Fault::SetOnPrimitive))
    }

    /// `set` on object `target`, where a setter runs with `receiver` as `this`: the
    /// function or array whose properties `target` holds, or `target` itself.
    fn set_receiver(&mut self, pool: Pool<'_>, target: Val, receiver: Val, atom: u32, value: Val) -> Result<Ic, RunError> {
        let V::Object(index) = target.unpack() else {
            return self.set_on_primitive(pool, target, atom, value);
        };
        let rec = self.object(index)?;
        if rec.is_proxy() {
            return self.proxy_set(pool, target, atom, value);
        }
        if self.is_view(&rec)
            && let Some(n) = self.typed_index(pool, target, atom)
        {
            self.typed_write(pool, target, n, value)?;
            return Ok(Ic::EMPTY);
        }
        if let Some((slot, flags)) = self.shapes.property(rec.shape, atom) {
            if flags & shape::ACCESSOR != 0 {
                let pair = self.slots.data[(rec.start + slot) as usize];
                return self.setter(pair, receiver, value);
            }
            if flags & shape::WRITABLE == 0 {
                return Err(RunError::Fault(Fault::ReadOnly));
            }
            if atom == LENGTH && target == self.intrinsics[ARRAY_PROTO] {
                let len = self.prototype_length(pool, index, slot, value)?;
                self.slots.data[(rec.start + slot) as usize] = len;
                return Ok(Ic::EMPTY);
            }
            self.slots.data[(rec.start + slot) as usize] = value;
            return Ok(Ic::existing(rec.shape, slot));
        }
        if let Some(ic) = self.inherited_set(pool, self.shapes.proto(rec.shape), atom, receiver, value)? {
            return Ok(ic);
        }
        // No setter up the chain takes it, until the chain changes.
        let chain = self.chain(rec.shape)?;
        Ok(Ic { chain, ..self.add_own(pool, index, atom, value, shape::DATA)? })
    }

    /// A write of `atom` that the receiver does not have, decided by the prototype chain
    /// from `holder` (an object index, or `NO_PROTO`): a setter runs (`Some`), a
    /// read-only property refuses it, or the receiver gets its own (`None`).
    fn inherited_set(&mut self, pool: Pool<'_>, mut holder: u32, atom: u32, receiver: Val, value: Val) -> Result<Option<Ic>, RunError> {
        while holder != NO_PROTO {
            let proto = self.object(holder)?;
            // A proxy decides the rest of the write, the receiver staying the object written to.
            if proto.is_proxy() {
                return self.proxy_set_for(pool, self.prototype_value(holder), atom, value, receiver).map(Some);
            }
            if let Some(array) = self.array_of_proto(holder) {
                match self.array_proto_set(pool, array, atom, receiver, value)? {
                    ArrayProtoSet::Continue => {}
                    ArrayProtoSet::AddOwn => return Ok(None),
                    ArrayProtoSet::Done(ic) => return Ok(Some(ic)),
                }
            }
            if let Some((slot, flags)) = self.shapes.property(proto.shape, atom) {
                if flags & shape::ACCESSOR != 0 {
                    let pair = self.slots.data[(proto.start + slot) as usize];
                    return self.setter(pair, receiver, value).map(Some);
                }
                if flags & shape::WRITABLE == 0 {
                    return Err(RunError::Fault(Fault::ReadOnly));
                }
                return Ok(None);
            }
            holder = self.shapes.proto(proto.shape);
        }
        Ok(None)
    }

    /// [`inherited_set`](Self::inherited_set) for array `index`, from its prototype:
    /// whether a setter took the write.
    fn array_inherited_set(&mut self, pool: Pool<'_>, index: u32, atom: u32, receiver: Val, value: Val) -> Result<bool, RunError> {
        let V::Object(proto) = self.array_proto(index)?.unpack() else {
            return Ok(false);
        };
        Ok(self.inherited_set(pool, proto, atom, receiver, value)?.is_some())
    }

    /// Whether writing index `i` of array `index` must ask its prototypes: the array
    /// lacks it, and a prototype may have it as an accessor or read-only.
    fn inherits_index_write(&self, index: u32, i: u32) -> Result<bool, RunError> {
        let rec = self.array(index)?;
        Ok((self.proto_indices || rec.flags & CUSTOM_PROTO != 0)
            && self.item_of(index, &rec, i).is_none())
    }

    /// Object `index`'s parameter map, if it is a mapped `arguments` object (see
    /// [`ARGUMENTS_MAP`]).
    fn arguments_map(&mut self, index: u32) -> Result<Option<u32>, RunError> {
        let V::Symbol(id) = self.intrinsics[ARGUMENTS_MAP].unpack() else {
            return Ok(None);
        };
        let Some(&(_, map_atom)) = self.symbols.get(id as usize) else {
            return Ok(None);
        };
        let rec = self.object(index)?;
        let Some((slot, _)) = self.shapes.property(rec.shape, map_atom) else {
            return Ok(None);
        };
        Ok(match self.slots.data[(rec.start + slot) as usize].unpack() {
            V::Array(map) => Some(map),
            _ => None,
        })
    }

    /// Whether property `atom` of object `index` may be a parameter: an index, of a mapped
    /// `arguments` object.
    pub(crate) fn may_map(&mut self, pool: Pool<'_>, index: u32, atom: u32) -> Result<bool, RunError> {
        Ok(index_name(self.atoms.name(pool, atom)).is_some() && self.arguments_map(index)?.is_some())
    }

    /// When object `index` is a mapped `arguments` whose property `atom` is still its
    /// parameter: unmaps it, leaving the value the property has in the map, the
    /// parameter's from now on. Before `delete` or a redefinition as an accessor, and
    /// after one as read-only.
    fn unmap_argument(&mut self, pool: Pool<'_>, index: u32, atom: u32) -> Result<(), RunError> {
        let Some(map) = self.arguments_map(index)? else {
            return Ok(());
        };
        let Some(i) = index_name(self.atoms.name(pool, atom)) else {
            return Ok(());
        };
        let entry = self.array(map)?;
        if i >= entry.len || self.slots.data[(entry.start + i) as usize] != Val::HOLE {
            return Ok(());
        }
        let rec = self.object(index)?;
        let value = match self.shapes.property(rec.shape, atom) {
            Some((slot, flags)) if flags & shape::ACCESSOR == 0 => self.slots.data[(rec.start + slot) as usize],
            _ => Val::UNDEFINED,
        };
        self.set_element(map, i, value)
    }

    /// [`unmap_argument`](Self::unmap_argument) for every parameter: `Object.freeze`.
    fn unmap_arguments(&mut self, pool: Pool<'_>, index: u32) -> Result<(), RunError> {
        let Some(map) = self.arguments_map(index)? else {
            return Ok(());
        };
        for i in 0..self.array(map)?.len {
            let atom = self.key(pool, Val::num(f64::from(i)))?;
            self.unmap_argument(pool, index, atom)?;
        }
        Ok(())
    }

    /// Notes property `atom` of object `index`: see
    /// [`proto_indices`](Self::proto_indices).
    fn note_proto_index(&mut self, pool: Pool<'_>, index: u32, atom: u32) {
        let object = Val::object(index);
        if [ARRAY_PROTO, STRING_PROTO, OBJECT_PROTO].iter().any(|&proto| object == self.intrinsics[proto])
            && index_name(self.atoms.name(pool, atom)).is_some()
        {
            self.proto_indices = true;
        }
    }

    // Array.prototype must remain a shape parent, so its indices use ordinary
    // property slots. Keep its length in sync without allocating dense elements.
    fn add_own(&mut self, pool: Pool<'_>, index: u32, atom: u32, value: Val, flags: u8) -> Result<Ic, RunError> {
        self.note_proto_index(pool, index, atom);
        if Val::object(index) == self.intrinsics[ARRAY_PROTO]
            && let Some(i) = index_name(self.atoms.name(pool, atom))
        {
            let rec = self.object(index)?;
            if let Some((slot, attrs)) = self.shapes.property(rec.shape, LENGTH)
                && self.slots.data[(rec.start + slot) as usize].as_num().is_some_and(|len| f64::from(i) >= len)
            {
                if attrs & shape::WRITABLE == 0 {
                    return Err(RunError::Fault(Fault::ReadOnly));
                }
                self.add_property(index, atom, value, flags)?;
                let start = self.object(index)?.start;
                self.slots.data[(start + slot) as usize] = Val::num(f64::from(i + 1));
                return Ok(Ic::EMPTY);
            }
        }
        self.add_property(index, atom, value, flags)
    }

    /// `define` of a writable, enumerable, configurable data property, as an object
    /// literal makes one; with the cache for the next time when it added the property.
    /// Such an add never looks at the prototypes, so the cache assumes nothing of them.
    pub(crate) fn define_data(&mut self, pool: Pool<'_>, target: Val, atom: u32, value: Val) -> Result<Option<Ic>, RunError> {
        if let V::Object(index) = target.unpack()
            && target != self.intrinsics[ARRAY_PROTO]
            && let Ok(rec) = self.object(index)
            && !rec.is_proxy()
            && self.typed_index(pool, target, atom).is_none()
        {
            match self.shapes.property(rec.shape, atom) {
                None => {
                    let ic = self.add_property(index, atom, value, shape::DATA)?;
                    return Ok(Some(Ic { chain: Chain::ALWAYS, ..ic }));
                }
                // Defined again as it is (`{ ...o, a }`): only its value changes.
                Some((slot, shape::DATA)) => {
                    self.slots.data[(rec.start + slot) as usize] = value;
                    return Ok(Some(Ic::existing(rec.shape, slot)));
                }
                Some(_) => {}
            }
        }
        self.define(pool, target, atom, value, shape::DATA)?;
        Ok(None)
    }

    fn prototype_length(&mut self, pool: Pool<'_>, index: u32, slot: u32, value: Val) -> Result<Val, RunError> {
        let n = to_number(pool, self, value)?;
        if n != f64::from(n as u32) {
            return Err(RunError::Fault(Fault::ArrayLength));
        }
        let rec = self.object(index)?;
        let length = (rec.start + slot) as usize;
        if self.slots.data[length].as_num().is_some_and(|old| n < old) {
            // Deletion stops at the highest non-configurable index.
            let mut indices = HashMap::default();
            let mut keep = n as u32;
            for (name, flags) in self.shapes.properties(rec.shape) {
                if let Some(i) = index_name(self.atoms.name(pool, name)) {
                    if flags & shape::CONFIGURABLE == 0 {
                        keep = keep.max(i + 1);
                    }
                    indices.insert(name, i);
                }
            }
            let open = self.shapes.extensible(rec.shape);
            self.reshape(index, open, |name, flags| {
                indices.get(&name).is_none_or(|&i| i < keep).then_some(flags)
            })?;
            if keep > n as u32 {
                self.slots.data[length] = Val::num(f64::from(keep));
                return Err(RunError::Fault(Fault::Undeletable));
            }
        }
        Ok(Val::num(f64::from(n as u32)))
    }

    /// Adds property `atom` to object `index`, which lacks it, with attributes `flags`.
    fn add_property(&mut self, index: u32, atom: u32, value: Val, flags: u8) -> Result<Ic, RunError> {
        let mut rec = self.object(index)?;
        if !self.shapes.extensible(rec.shape) {
            return Err(RunError::Fault(Fault::NotExtensible));
        }
        let from = rec.shape;
        let next = self.shapes.add_with(from, atom, flags);
        let slot = self.shapes.len(next) - 1;
        if slot >= rec.capacity {
            // Like a Go slice: double, copy, give the old chunk back.
            rec = self.widen(index, rec, slot, rec.capacity as usize * 2)?;
        }
        self.slots.data[(rec.start + slot) as usize] = value;
        self.restructure(index, next);
        // Only `set` knows what it assumes of the prototypes.
        Ok(Ic { shape: from, slot, next, holder: NO_PROTO, chain: Chain::NEVER })
    }

    /// Object `index` (`rec`), its first `used` slots moved to a chunk of at least `capacity`.
    fn widen(&mut self, index: u32, mut rec: ObjectRec, used: u32, capacity: usize) -> Result<ObjectRec, RunError> {
        let (start, capacity) = self.slots.alloc(capacity)?;
        let old = rec.start as usize;
        self.slots.data.copy_within(old..old + used as usize, start as usize);
        self.slots.release(rec.start, rec.capacity);
        self.allocated += (capacity - rec.capacity) as usize * size_of::<Val>();
        rec.start = start;
        rec.capacity = capacity;
        self.objects.items[index as usize] = rec;
        Ok(rec)
    }

    /// Gives `target`, a new `String` object, the characters of `text` and its length as own
    /// properties. Sloppy functions called on strings make many of these: what the structure
    /// becomes is remembered, and then only the values are written.
    pub(crate) fn wrap_string(&mut self, pool: Pool<'_>, target: Val, text: Val) -> Result<(), RunError> {
        let (V::Object(index), V::Str(s)) = (target.unpack(), text.unpack()) else {
            return Err(RunError::Fault(Fault::DefineOnPrimitive));
        };
        let rec = self.object(index)?;
        let from = rec.shape;
        let len = units(pool, self, s).len() as u32;
        if let Some(next) = self.shapes.wrapper(from, len) {
            let used = self.shapes.len(from);
            let rec = if used + len >= rec.capacity { self.widen(index, rec, used, (used + len + 1) as usize)? } else { rec };
            let start = rec.start + used;
            // The collector reads the slots the structure has: it changes when they are written.
            for i in 0..len {
                let unit = self.char_at(pool, s, i)?;
                self.slots.data[(start + i) as usize] = unit;
            }
            self.slots.data[(start + len) as usize] = Val::num(f64::from(len));
            self.restructure(index, next);
            return Ok(());
        }
        for i in 0..len {
            let unit = self.char_at(pool, s, i)?;
            let atom = self.key(pool, Val::num(f64::from(i)))?;
            self.define(pool, target, atom, unit, shape::ENUMERABLE)?;
        }
        self.define(pool, target, LENGTH, Val::num(f64::from(len)), 0)?;
        let next = self.object(index)?.shape;
        self.shapes.set_wrapper(from, len, next);
        Ok(())
    }

    /// `atom in target`.
    /// The object holding array `index`'s named own properties, made now if it has none
    /// (as restricted as the array).
    fn array_props(&mut self, pool: Pool<'_>, index: u32) -> Result<u32, RunError> {
        let rec = self.array(index)?;
        if rec.props != NO_OBJECT {
            return Ok(rec.props);
        }
        let integrity = rec.flags & INTEGRITY;
        let object = self.new_object_proto(Val::NULL)?;
        let V::Object(props) = object.unpack() else {
            unreachable!("new_object_proto makes an object")
        };
        self.arrays.items[index as usize].props = props;
        if integrity != 0 {
            let level = if integrity & FROZEN != 0 {
                3
            } else if integrity & SEALED != 0 {
                2
            } else {
                1
            };
            self.restrict(pool, object, level)?;
        }
        Ok(props)
    }

    /// Whether what array `rec` has no element for is not there at all: no index of its own
    /// is kept elsewhere, and its prototypes have none.
    #[inline(always)]
    fn holds_all(&self, index: u32, rec: &ArrayRec) -> bool {
        rec.flags & CUSTOM_PROTO == 0 && !self.proto_indices && !self.describes(index, rec)
    }

    /// `key in target` for an index of an array, when its elements tell.
    pub(crate) fn has_index(&self, target: Val, key: Val) -> Option<bool> {
        let index = target.as_array()?;
        let rec = self.arrays.get(index)?;
        if self.item_of(index, rec, array_index(key)?).is_some() {
            return Some(true);
        }
        self.holds_all(index, rec).then_some(false)
    }

    /// From element `from` of array `array` on, or down with `back`: the first that may be there,
    /// or `len` (`-1` down). `None` when `from` itself may have a value elsewhere.
    pub(crate) fn past_holes(&self, pool: Pool<'_>, array: u32, from: u32, len: u32, back: bool) -> Option<i64> {
        let rec = self.arrays.get(array)?;
        if rec.flags & CUSTOM_PROTO != 0 || self.proto_indices {
            return None;
        }
        self.next_own(pool, array, rec, from, len, back)
    }

    /// [`past_holes`](Self::past_holes) of the array's own elements and indexes alone.
    pub(crate) fn next_own(&self, pool: Pool<'_>, array: u32, rec: &ArrayRec, from: u32, len: u32, back: bool) -> Option<i64> {
        if rec.flags & SPARSE != 0 {
            return self.sparse_next(array, pool, rec, from, len, back);
        }
        if rec.flags & INDEX_PROPS != 0 {
            return None;
        }
        let held = &self.slots.data[rec.start as usize..(rec.start + rec.len) as usize];
        let there = |item: &Val| *item != Val::HOLE;
        Some(if back {
            let below = &held[..held.len().min(from as usize + 1)];
            below.iter().rposition(there).map_or(-1, |at| at as i64)
        } else {
            let ahead = held.get(from as usize..held.len().min(len as usize)).unwrap_or_default();
            ahead.iter().position(there).map_or(i64::from(len), |at| i64::from(from) + at as i64)
        })
    }

    pub(crate) fn has(&mut self, pool: Pool<'_>, target: Val, atom: u32) -> Result<bool, RunError> {
        let target = self.as_object(pool, target)?;
        if let V::Array(index) = target.unpack() {
            let rec = self.array(index)?;
            let own = atom == LENGTH
                || index_name(self.atoms.name(pool, atom)).is_some_and(|i| self.item_of(index, &rec, i).is_some())
                || (rec.props != NO_OBJECT && {
                    let props = self.object(rec.props)?;
                    self.shapes.slot(props.shape, atom).is_some()
                });
            // Otherwise what `Array.prototype` and its chain have (`"push" in a`).
            let proto = self.array_proto(index)?;
            return Ok(own || (matches!(proto.unpack(), V::Object(_)) && self.has(pool, proto, atom)?));
        }
        let V::Object(index) = target.unpack() else {
            return Err(RunError::Fault(Fault::InNeedsObject));
        };
        if self.object(index)?.is_proxy() {
            return self.proxy_has(pool, target, atom);
        }
        if let Some(n) = self.typed_index(pool, target, atom) {
            return Ok(self.typed_has(target, n));
        }
        let shape = self.object(index)?.shape;
        if self.chain_has_array(shape) {
            return self.has_arrays(pool, index, atom);
        }
        let ic = self.find(shape, atom)?;
        if ic.chain == Chain::NEVER
            && let Some(proxy) = self.proxy_above(shape, ic.holder)?
        {
            return self.proxy_has(pool, proxy, atom);
        }
        Ok(ic.holder != cache::ABSENT)
    }

    /// `has` of an object with no way of its own to have properties, when the cache all sites
    /// share knows.
    pub(crate) fn quick_has(&self, target: Val, key: Val) -> Option<bool> {
        let rec = self.objects.get(target.as_object()?)?;
        if rec.is_proxy() || rec.is_host() || self.typed_array(target).is_some() {
            return None;
        }
        let ic = self.shared.get(rec.shape, self.known_key(key)?)?;
        (ic.holder == NO_PROTO || self.chains.holds(ic.chain)).then_some(ic.holder != cache::ABSENT)
    }

    /// `super.key` of a method with the home object `home`, when it is data and the cache all
    /// sites share knows it.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) fn quick_super_get(&self, home: Val, key: Val) -> Option<Val> {
        let proto = self.shapes.proto(self.objects.get(home.as_object()?)?.shape);
        if self.objects.get(proto)?.is_proxy() {
            return None;
        }
        let (value, _) = self.get_shared(Val::object(proto), self.known_key(key)?)?;
        (value != Val::UNINIT).then_some(value)
    }

    /// Whether `target`, a `with`'s object, is asked for `atom`. Answered here for plain
    /// objects without `[Symbol.unscopables]`; the prelude's `withHas` does the rest.
    pub(crate) fn with_has(&mut self, pool: Pool<'_>, target: Val, atom: u32) -> Result<bool, RunError> {
        if let Some(found) = self.plain_with_has(pool, target, atom)? {
            return Ok(found);
        }
        let name = self.atom_to_val(pool, atom)?;
        self.pending = Some(Pending::call(self.intrinsics[WITH_HAS], Val::UNDEFINED, &[target, name]));
        Err(RunError::Fault(Fault::AccessorCall))
    }

    fn plain_with_has(&mut self, pool: Pool<'_>, target: Val, atom: u32) -> Result<Option<bool>, RunError> {
        let V::Object(index) = target.unpack() else { return Ok(None) };
        let unscopables = self.key(pool, self.intrinsics[UNSCOPABLES_SYMBOL])?;
        let first = self.object(index)?.shape;
        if self.chain_has_array(first) || self.typed_index(pool, target, atom).is_some() {
            return Ok(None);
        }
        let (mut found, mut hides, mut holder) = (false, false, index);
        while holder != NO_PROTO {
            let rec = self.object(holder)?;
            if rec.is_proxy() {
                return Ok(None);
            }
            found |= self.shapes.slot(rec.shape, atom).is_some();
            hides |= self.shapes.slot(rec.shape, unscopables).is_some();
            holder = self.shapes.proto(rec.shape);
        }
        Ok(if found && hides { None } else { Some(found) })
    }

    /// Whether `proxy` has `atom`: its trap says, which the instruction then calls.
    fn proxy_has(&mut self, pool: Pool<'_>, proxy: Val, atom: u32) -> Result<bool, RunError> {
        if let Some(found) = self.has_trapless(pool, proxy, atom)? {
            return Ok(found);
        }
        let prop = self.atom_to_val(pool, atom)?;
        self.pending = Some(Pending::call(self.intrinsics[PROXY_HAS], proxy, &[prop]));
        Err(RunError::Fault(Fault::AccessorCall))
    }

    /// [`has`](Self::has) when an array is on the prototype chain.
    fn has_arrays(&mut self, pool: Pool<'_>, index: u32, atom: u32) -> Result<bool, RunError> {
        if self.shapes.slot(self.object(index)?.shape, atom).is_some() {
            return Ok(true);
        }
        let mut holder = self.shapes.proto(self.object(index)?.shape);
        while holder != NO_PROTO {
            let proto = self.object(holder)?;
            if proto.is_proxy() {
                return self.proxy_has(pool, Val::object(holder), atom);
            }
            if let Some(array) = self.array_of_proto(holder) {
                if self.array_proto_has(pool, array, atom)? {
                    return Ok(true);
                }
            } else if self.shapes.slot(proto.shape, atom).is_some() {
                return Ok(true);
            }
            holder = self.shapes.proto(proto.shape);
        }
        Ok(false)
    }

    /// Whether array `index`, used as a prototype, has own `atom`.
    fn array_proto_has(&mut self, pool: Pool<'_>, index: u32, atom: u32) -> Result<bool, RunError> {
        let rec = self.array(index)?;
        if atom == LENGTH {
            return Ok(true);
        }
        if let Some(i) = index_name(self.atoms.name(pool, atom)) {
            return Ok(self.item_of(index, &rec, i).is_some() || self.index_prop(index, atom).is_some());
        }
        Ok(rec.props != NO_OBJECT && self.shapes.slot(self.object(rec.props)?.shape, atom).is_some())
    }

    /// An inherited array element or length while setting `atom` on `target`.
    fn array_proto_set(
        &mut self,
        pool: Pool<'_>,
        array: u32,
        atom: u32,
        target: Val,
        value: Val,
    ) -> Result<ArrayProtoSet, RunError> {
        let rec = self.array(array)?;
        if atom == LENGTH {
            if rec.flags & (FROZEN | LENGTH_FIXED) != 0 {
                return Err(RunError::Fault(Fault::ReadOnly));
            }
            return Ok(ArrayProtoSet::AddOwn);
        }
        let Some(i) = index_name(self.atoms.name(pool, atom)) else {
            return Ok(ArrayProtoSet::Continue);
        };
        if let Some((held, flags)) = self.index_prop(array, atom) {
            return if flags & shape::ACCESSOR != 0 {
                Ok(ArrayProtoSet::Done(self.setter(held, target, value)?))
            } else if flags & shape::WRITABLE == 0 {
                Err(RunError::Fault(Fault::ReadOnly))
            } else {
                Ok(ArrayProtoSet::AddOwn)
            };
        }
        if self.item_of(array, &rec, i).is_some() {
            if rec.flags & FROZEN != 0 {
                return Err(RunError::Fault(Fault::ReadOnly));
            }
            // A writable inherited data property: the receiver gets its own.
            return Ok(ArrayProtoSet::AddOwn);
        }
        Ok(ArrayProtoSet::Continue)
    }

    /// Non-index names for the editor. Avoid allocating a JS string for
    /// every index of an array or typed array on each keystroke.
    pub(crate) fn completion_keys(&mut self, pool: Pool<'_>, value: Val) -> Result<Vec<u32>, RunError> {
        let value = self.as_object(pool, value)?;
        let mut keys = Vec::new();
        let index = match value.unpack() {
            V::Object(index) => index,
            V::Array(index) => {
                keys.push(LENGTH);
                self.array(index)?.props
            }
            V::Str(_) => return Ok(vec![LENGTH]),
            _ => return Ok(keys),
        };
        if index != NO_OBJECT {
            keys.extend(self.shapes.names(self.object(index)?.shape).into_iter().filter(|&atom| !self.is_symbol_atom(atom)));
        }
        Ok(keys)
    }

    /// An object's properties in order, as (name, value).
    pub(crate) fn properties(&self, index: u32) -> Vec<(u32, Val)> {
        let Some(rec) = self.objects.get(index) else {
            return Vec::new();
        };
        let names = self.shapes.names(rec.shape);
        let start = rec.start as usize;
        names
            .into_iter()
            .zip(&self.slots.data[start..start + self.shapes.len(rec.shape) as usize])
            .map(|(name, &value)| (name, value))
            .collect()
    }

    /// `[items...]`.
    pub(crate) fn new_array(
        &mut self,
        items: impl ExactSizeIterator<Item = Val>,
    ) -> Result<Val, RunError> {
        self.new_array_reserving(items, 0)
    }

    /// `new_array` with room for `reserve` elements before it must grow.
    pub(crate) fn new_array_reserving(
        &mut self,
        items: impl ExactSizeIterator<Item = Val>,
        reserve: usize,
    ) -> Result<Val, RunError> {
        let (array, start) = self.new_array_room(items.len(), reserve)?;
        for (slot, item) in self.slots.data[start..].iter_mut().zip(items) {
            *slot = item;
        }
        Ok(array)
    }

    /// An array of `len` elements and where they are in `slots`, for the caller to write
    /// before anything runs, with room for `reserve` before it must grow.
    pub(crate) fn new_array_room(&mut self, len: usize, reserve: usize) -> Result<(Val, usize), RunError> {
        if len > MAX_ARRAY as usize {
            return Err(RunError::Fault(Fault::ArrayTooLong));
        }
        let (start, capacity) = self.slots.alloc(len.max(reserve))?;
        let index = self.arrays.alloc(ArrayRec {
            start,
            len: len as u32,
            capacity,
            flags: 0,
            props: NO_OBJECT,
        });
        self.allocated += size_of::<ArrayRec>() + capacity as usize * size_of::<Val>();
        Ok((Val::array(index), start as usize))
    }

    pub(crate) fn array(&self, index: u32) -> Result<ArrayRec, RunError> {
        self.arrays
            .get(index)
            .copied()
            .ok_or(Fault::ArrayRange).map_err(RunError::Fault)
    }

    /// An array's elements.
    pub(crate) fn elements(&self, index: u32) -> &[Val] {
        match self.arrays.get(index) {
            Some(rec) => &self.slots.data[rec.start as usize..(rec.start + rec.len) as usize],
            None => &[],
        }
    }

    /// Replaces array `index`'s elements by `items`, as many.
    pub(crate) fn put_elements(&mut self, index: u32, items: &[Val]) {
        if let Some(rec) = self.arrays.get(index) {
            self.slots.data[rec.start as usize..(rec.start + rec.len) as usize].copy_from_slice(items);
        }
    }

    /// Whether array `index` can be sorted as it is: not frozen, no index descriptors,
    /// and no holes or `undefined` elements.
    pub(crate) fn sorts_as_is(&self, index: u32) -> bool {
        let Some(rec) = self.arrays.get(index) else {
            return false;
        };
        if rec.flags & (FROZEN | INDEX_PROPS) != 0 {
            return false;
        }
        self.elements(index)
            .iter()
            .all(|&v| v != Val::HOLE && v != Val::UNDEFINED)
    }

    /// Writes `items` over the first `items.len()` elements of array `index`; false,
    /// writing nothing, if it is now frozen, descriptor-backed, shorter, or holey there.
    pub(crate) fn write_sorted(&mut self, index: u32, items: &[Val]) -> bool {
        let Some(rec) = self.arrays.get(index).copied() else {
            return false;
        };
        let n = items.len();
        if rec.flags & (FROZEN | INDEX_PROPS) != 0 || (rec.len as usize) < n {
            return false;
        }
        let start = rec.start as usize;
        if rec.flags & HOLEY != 0 && self.slots.data[start..start + n].contains(&Val::HOLE) {
            return false;
        }
        self.slots.data[start..start + n].copy_from_slice(items);
        true
    }

    /// Dense array of `target`'s elements that are neither holes nor `undefined`, in order,
    /// when `target` is a plain array of length `len`; `None` otherwise.
    pub(crate) fn sort_present(&mut self, target: Val, len: u32) -> Result<Option<Val>, RunError> {
        let V::Array(index) = target.unpack() else {
            return Ok(None);
        };
        let rec = self.array(index)?;
        if self.proto_indices || rec.flags & (FROZEN | CUSTOM_PROTO) != 0 || self.describes(index, &rec) || self.len_of(index, &rec) != len {
            return Ok(None);
        }
        if rec.flags & SPARSE != 0 {
            let items: Vec<Val> = self.held_items(index).into_iter().map(|(_, item)| item).filter(|&item| item != Val::UNDEFINED).collect();
            return self.new_array(items.into_iter()).map(Some);
        }
        let items: Vec<Val> = self
            .elements(index)
            .iter()
            .copied()
            .filter(|&v| v != Val::HOLE && v != Val::UNDEFINED)
            .collect();
        self.new_array(items.into_iter()).map(Some)
    }

    /// Number of holes in array `target` (0 when it is not holey).
    pub(crate) fn sort_holes(&self, target: Val) -> u32 {
        let V::Array(index) = target.unpack() else {
            return 0;
        };
        let Some(rec) = self.arrays.get(index) else {
            return 0;
        };
        if rec.flags & HOLEY == 0 {
            return 0;
        }
        if rec.flags & SPARSE != 0 {
            return self.len_of(index, rec) - self.held_items(index).len() as u32;
        }
        self.elements(index).iter().filter(|&&v| v == Val::HOLE).count() as u32
    }

    /// Writes `present`'s elements at `0..`, `undefined` up to `len - holes`, and holes up
    /// to `len` into `target`, leaving elements past `len` alone. False, writing nothing,
    /// if `target` is no longer a plain extensible array of length at least `len`.
    pub(crate) fn sort_write(&mut self, target: Val, present: Val, len: u32, holes: u32) -> bool {
        let (V::Array(index), V::Array(src)) = (target.unpack(), present.unpack()) else {
            return false;
        };
        let (Some(rec), Some(src_rec)) = (self.arrays.get(index).copied(), self.arrays.get(src).copied()) else {
            return false;
        };
        let count = src_rec.len;
        let defined_end = len.saturating_sub(holes);
        if self.proto_indices
            || rec.flags & (INTEGRITY | CUSTOM_PROTO) != 0
            || self.describes(index, &rec)
            || self.len_of(index, &rec) < len
            || count > defined_end
            || holes > len
        {
            return false;
        }
        if rec.flags & SPARSE != 0 {
            let sorted = self.elements(src).iter().copied().chain(std::iter::repeat_n(Val::UNDEFINED, (defined_end - count) as usize));
            let sorted = (0..).zip(sorted).collect();
            return self.replace_sparse(index, 0, len, sorted);
        }
        let dst_start = rec.start as usize;
        let src_start = src_rec.start as usize;
        let count = count as usize;
        let defined_end = defined_end as usize;
        let len = len as usize;
        self.slots.data.copy_within(src_start..src_start + count, dst_start);
        self.slots.data[dst_start + count..dst_start + defined_end].fill(Val::UNDEFINED);
        self.slots.data[dst_start + defined_end..dst_start + len].fill(Val::HOLE);
        if holes > 0 {
            self.arrays.items[index as usize].flags |= HOLEY;
        }
        true
    }

    /// Sorts array `index` by its elements' text, stably. False, with nothing done, when one
    /// is an object, whose conversion may run code, or a symbol, which has none.
    pub(crate) fn sort_by_text(&mut self, pool: Pool<'_>, index: u32) -> Result<bool, RunError> {
        let mut items = self.elements(index).to_vec();
        if !items.iter().all(|item| matches!(item.unpack(), V::Str(_) | V::Num(_) | V::Bool(_) | V::Null | V::BigInt(_))) {
            return Ok(false);
        }
        if items.iter().all(|item| matches!(item.unpack(), V::Str(_))) {
            // Prefix key per string: 8 one-byte units when all are narrow, else 4 UTF-16 units.
            let key_of = |u: Units<'_>, narrow: bool| -> u64 {
                match u.view() {
                    View::One(bytes) if narrow => {
                        let mut b = [0u8; 8];
                        let n = bytes.len().min(8);
                        b[..n].copy_from_slice(&bytes[..n]);
                        u64::from_be_bytes(b)
                    }
                    View::One(bytes) => {
                        let mut w = [0u16; 4];
                        for (dst, &b) in w.iter_mut().zip(bytes) {
                            *dst = u16::from(b);
                        }
                        (u64::from(w[0]) << 48)
                            | (u64::from(w[1]) << 32)
                            | (u64::from(w[2]) << 16)
                            | u64::from(w[3])
                    }
                    View::Two(words) => {
                        let mut w = [0u16; 4];
                        let n = words.len().min(4);
                        w[..n].copy_from_slice(&words[..n]);
                        (u64::from(w[0]) << 48)
                            | (u64::from(w[1]) << 32)
                            | (u64::from(w[2]) << 16)
                            | u64::from(w[3])
                    }
                }
            };
            let narrow = items.iter().all(|item| match item.unpack() {
                V::Str(s) => units(pool, self, s).latin1().is_some(),
                _ => false,
            });
            let mut pairs: Vec<(u64, S, Val)> = Vec::with_capacity(items.len());
            for &item in &items {
                if let V::Str(s) = item.unpack() {
                    pairs.push((key_of(units(pool, self, s), narrow), s, item));
                }
            }
            pairs.sort_by(|&(ka, sa, a), &(kb, sb, b)| {
                ka.cmp(&kb).then_with(|| {
                    if a == b {
                        std::cmp::Ordering::Equal
                    } else {
                        units(pool, self, sa).order(units(pool, self, sb))
                    }
                })
            });
            for (dst, (_, _, item)) in items.iter_mut().zip(pairs) {
                *dst = item;
            }
        } else {
            let texts: Result<Vec<_>, RunError> = items.iter().map(|&item| Ok((self.to_units(pool, item)?, item))).collect();
            let mut texts = texts?;
            texts.sort_by(|a, b| a.0.cmp(&b.0));
            items = texts.into_iter().map(|(_, item)| item).collect();
        }
        self.put_elements(index, &items);
        Ok(true)
    }

    /// Sets an array's length: shorter drops elements, longer adds holes. Storage grows
    /// like a Go slice: at least double, copied, the old chunk given back.
    fn set_len(&mut self, index: u32, len: u32) -> Result<(), RunError> {
        let mut rec = self.array(index)?;
        if rec.flags & FROZEN != 0 && len != self.len_of(index, &rec) {
            return Err(RunError::Fault(Fault::ReadOnly));
        }
        if rec.flags & SPARSE != 0 || len > MAX_ARRAY {
            if rec.flags & SPARSE == 0 {
                self.make_sparse(index)?;
            }
            self.set_sparse_len(index, len);
            return Ok(());
        }
        // Room `shift` left in front, when it is worth moving everything for.
        let before = if len > rec.capacity { Chunks::<Val>::trimmed(rec.start, rec.capacity) } else { 0 };
        if before > 0 && before >= rec.capacity / 3 && len <= rec.capacity + before {
            let old = rec.start as usize;
            rec.start -= before;
            rec.capacity += before;
            self.slots.data.copy_within(old..old + rec.len as usize, rec.start as usize);
        }
        if len > rec.capacity {
            let want = (rec.capacity as usize * 2).max(len as usize).max(4);
            let (start, capacity) = self.slots.alloc(want)?;
            let old = rec.start as usize;
            self.slots
                .data
                .copy_within(old..old + rec.len as usize, start as usize);
            self.slots.release(rec.start, rec.capacity);
            self.allocated += (capacity - rec.capacity) as usize * size_of::<Val>();
            rec.start = start;
            rec.capacity = capacity;
        }
        if len > rec.len {
            self.slots.data[(rec.start + rec.len) as usize..(rec.start + len) as usize]
                .fill(Val::HOLE);
            rec.flags |= HOLEY;
        }
        rec.len = len;
        self.arrays.items[index as usize] = rec;
        Ok(())
    }

    /// [`set_len`](Self::set_len), the array sparse from then on when it would be mostly holes
    /// and `len` is more than `gap` past the room it has.
    fn stretch(&mut self, index: u32, len: u32, gap: u32) -> Result<(), RunError> {
        let rec = self.array(index)?;
        if self.spreads_out(index, &rec, len, gap) {
            self.make_sparse(index)?;
        }
        self.set_len(index, len)
    }

    /// `array[i] = value`. Past the end, the array grows, leaving holes in any gap.
    pub(crate) fn set_element(&mut self, index: u32, i: u32, value: Val) -> Result<(), RunError> {
        let mut rec = self.array(index)?;
        // One more at the end of a plain array with room for it.
        if rec.flags == 0 && i == rec.len && i < rec.capacity {
            self.slots.data[(rec.start + i) as usize] = value;
            self.arrays.items[index as usize].len = i + 1;
            return Ok(());
        }
        let len = self.len_of(index, &rec);
        if rec.flags & FROZEN != 0 && self.item_of(index, &rec, i).is_some() {
            return Err(RunError::Fault(Fault::ReadOnly));
        }
        if i >= len && rec.flags & (FROZEN | NOT_EXTENSIBLE | LENGTH_FIXED) != 0 {
            return Err(RunError::Fault(Fault::NotExtensible));
        }
        // Filling a hole adds a property: not on a non-extensible array.
        if i < len && rec.flags & NOT_EXTENSIBLE != 0 && self.item_of(index, &rec, i).is_none() {
            return Err(RunError::Fault(Fault::NotExtensible));
        }
        if i >= len {
            self.stretch(index, i + 1, sparse::GAP)?;
            if self.array(index)?.flags & SPARSE != 0 {
                self.put_held(index, i, value);
                return Ok(());
            }
            if i == len && rec.flags & SPARSE == 0 {
                // Only the new last element, which is written next: no hole. An array that was
                // sparse until now has the flags its slots gave it.
                self.arrays.items[index as usize].flags = rec.flags;
            }
            rec = self.array(index)?;
        }
        if rec.flags & SPARSE != 0 {
            self.put_held(index, i, value);
            return Ok(());
        }
        self.slots.data[(rec.start + i) as usize] = value;
        Ok(())
    }

    /// Replaces `count` elements of `target` from `start` with those of array `items`, moving
    /// the rest at once: what `splice`, `shift` and `unshift` do. `false`, with nothing
    /// done, for anything but a packed, unrestricted array: the prelude's loops do those.
    pub(crate) fn splice_elements(&mut self, target: Val, start: usize, count: usize, items: &[Val]) -> Result<bool, RunError> {
        let V::Array(index) = target.unpack() else {
            return Ok(false);
        };
        let rec = self.array(index)?;
        if rec.flags & SPARSE != 0 {
            return Ok(self.splice_sparse(index, &rec, start, count, items));
        }
        let len = rec.len as usize;
        if !self.moves_whole(rec) || start > len || count > len - start {
            return Ok(false);
        }
        let total = len - count + items.len();
        if total > MAX_ARRAY as usize || items.contains(&Val::HOLE) {
            return Ok(false);
        }
        if total > len {
            self.set_len(index, total as u32)?;
            // The room it made is filled below: no hole.
            self.arrays.items[index as usize].flags = rec.flags;
        }
        let at = self.array(index)?.start as usize;
        let end = start + items.len();
        self.slots.data.copy_within(at + start + count..at + len, at + end);
        self.slots.data[at + start..at + end].copy_from_slice(items);
        self.arrays.items[index as usize].len = total as u32;
        Ok(true)
    }

    /// Whether moving an array's elements, holes and all, is what moving them one by one
    /// would do: no attributes, and nothing a hole could show from a prototype.
    pub(crate) fn moves_whole(&self, rec: ArrayRec) -> bool {
        rec.flags & !CUSTOM_PROTO == 0 || (rec.flags == HOLEY && !self.proto_indices)
    }

    /// Takes the first element of array `index`, which has one and moves whole. A long array's elements stay where they are and it starts one later, until that
    /// leaves half its room, or a page, in front.
    pub(crate) fn shift_element(&mut self, index: u32) -> Result<Val, RunError> {
        const SHORT: u32 = 16;
        let mut rec = self.array(index)?;
        let at = rec.start as usize;
        let first = self.slots.data[at];
        if rec.len <= SHORT {
            self.slots.data.copy_within(at + 1..at + rec.len as usize, at);
        } else {
            let before = Chunks::<Val>::trimmed(rec.start, rec.capacity);
            if before + 1 < ((before + rec.capacity) / 2).min(Chunks::<Val>::PAGE as u32) {
                rec.start += 1;
                rec.capacity -= 1;
            } else {
                rec.start -= before;
                rec.capacity += before;
                self.slots.data.copy_within(at + 1..at + rec.len as usize, rec.start as usize);
            }
        }
        rec.len -= 1;
        self.arrays.items[index as usize] = rec;
        Ok(first.unhole())
    }

    /// Marks `target` as having holes when `source` has.
    fn inherit_holes(&mut self, source: u32, target: Val) {
        if let (Some(rec), V::Array(index)) = (self.arrays.get(source), target.unpack())
            && rec.flags & HOLEY != 0
        {
            self.arrays.items[index as usize].flags |= HOLEY;
        }
    }

    /// Whether array `value` has (or had) holes, or `value` is an array-like or a proxy,
    /// which may: the prelude's `holey`.
    pub(crate) fn holey(&self, value: Val) -> bool {
        match value.unpack() {
            V::Array(index) => self.arrays.get(index).is_some_and(|rec| rec.flags & HOLEY != 0),
            V::Object(_) | V::Fn(_) | V::Closure(_) => true,
            _ => false,
        }
    }

    /// Appends a hole to array `target`: `[1, , 3]`.
    pub(crate) fn push_hole(&mut self, target: Val) -> Result<(), RunError> {
        let V::Array(index) = target.unpack() else {
            return Err(RunError::Fault(Fault::NotArray));
        };
        let len = self.array_len(index);
        self.set_len(index, len + 1)
    }

    /// `target[key]`: arrays and strings with a number key directly, anything else
    /// through the key's name.
    #[inline(never)]
    pub(crate) fn get_index(&mut self, pool: Pool<'_>, target: Val, key: Val) -> Result<Val, RunError> {
        if let Some(value) = self.get_computed_cached(target, key) {
            return Ok(value);
        }
        if let Some(i) = array_index(key) {
            match target.unpack() {
                V::Array(index) => {
                    let rec = self.array(index)?;
                    if let Some(value) = self.item_of(index, &rec, i) {
                        return Ok(value);
                    }
                    if self.holds_all(index, &rec) {
                        return Ok(Val::UNDEFINED);
                    }
                    // A hole, or an index accessor past `length`: the named lookup.
                }
                V::Str(s) if !self.proto_indices => return self.char_at(pool, s, i),
                V::Object(_) => {
                    if let Some(value) = self.typed_get(target, i) {
                        return Ok(value.unwrap_or(Val::UNDEFINED));
                    }
                }
                _ => {}
            }
        }
        let atom = self.key(pool, key)?;
        Ok(self.get(pool, target, atom)?)
    }

    /// `target[key] = value`.
    #[inline(never)]
    pub(crate) fn set_index(
        &mut self,
        pool: Pool<'_>,
        target: Val,
        key: Val,
        value: Val,
    ) -> Result<(), RunError> {
        if self.set_computed_cached(target, key, value).is_some() {
            return Ok(());
        }
        match (target.unpack(), array_index(key)) {
            (V::Array(index), Some(i)) => {
                let rec = self.array(index)?;
                if self.describes(index, &rec) {
                    let atom = self.key(pool, key)?;
                    if let Some((held, flags)) = self.index_prop(index, atom) {
                        return self.set_index_prop(index, atom, held, flags, target, value).map(drop);
                    }
                }
                if self.inherits_index_write(index, i)? {
                    let atom = self.key(pool, key)?;
                    if self.array_inherited_set(pool, index, atom, target, value)? {
                        return Ok(());
                    }
                }
                return self.set_element(index, i, value);
            }
            (V::Object(_), Some(i)) if self.typed_array(target).is_some() => {
                return self.typed_write(pool, target, f64::from(i), value);
            }
            _ => {}
        }
        let atom = self.key(pool, key)?;
        let ic = self.set(pool, target, atom, value)?;
        self.note_written(atom, ic);
        Ok(())
    }

    /// `delete target[key]`. An object moves to the structure it would have had without
    /// the property, so caches keyed by structure stay right; its later slots shift down.
    /// An array element becomes a hole. A property that
    /// cannot be deleted (`length`, a string's characters) is a `TypeError`, as in strict
    /// mode.
    pub(crate) fn delete(&mut self, pool: Pool<'_>, target: Val, key: Val) -> Result<(), RunError> {
        let target = self.as_object(pool, target)?;
        let undeletable = || RunError::Fault(Fault::Undeletable);
        self.deletions += 1;
        match target.unpack() {
            V::Object(index) => {
                let atom = self.key(pool, key)?;
                if let Some(n) = self.typed_index(pool, target, atom) {
                    return match self.typed_has(target, n) {
                        false => Ok(()),
                        true => Err(undeletable()),
                    };
                }
                let rec = self.object(index)?;
                match self.shapes.property(rec.shape, atom) {
                    None => Ok(()),
                    Some((_, flags)) if flags & shape::CONFIGURABLE == 0 => Err(undeletable()),
                    Some((slot, _)) => {
                        self.unmap_argument(pool, index, atom)?;
                        let rec = self.object(index)?;
                        if slot + 1 == self.shapes.len(rec.shape)
                            && let Some(parent) = self.shapes.without_last(rec.shape)
                        {
                            self.slots.data[(rec.start + slot) as usize] = Val::UNDEFINED;
                            self.restructure(index, parent);
                            Ok(())
                        } else if slot == 0 && self.shapes.len(rec.shape) > shape::WALK {
                            let start = rec.start as usize;
                            let end = start + self.shapes.len(rec.shape) as usize;
                            self.slots.data.copy_within(start + 1..end, start);
                            self.slots.data[end - 1] = Val::UNDEFINED;
                            let shape = self.shapes.without_first(rec.shape);
                            self.restructure(index, shape);
                            Ok(())
                        } else {
                            let extensible = self.shapes.extensible(rec.shape);
                            self.reshape(index, extensible, |name, flags| (name != atom).then_some(flags))
                        }
                    }
                }
            }
            V::Array(index) => {
                // An index as a number or as its canonical name (`delete a["1"]`).
                let element = match array_index(key) {
                    Some(i) => Some(i),
                    None if matches!(key.unpack(), V::Str(_)) => {
                        let atom = self.key(pool, key)?;
                        index_name(self.atoms.name(pool, atom))
                    }
                    None => None,
                };
                if let Some(i) = element {
                    let rec = self.array(index)?;
                    if rec.props != NO_OBJECT && self.describes(index, &rec) {
                        let atom = self.key(pool, key)?;
                        if self.index_prop(index, atom).is_some() {
                            return self.delete(pool, Val::object(rec.props), key);
                        }
                    }
                    let held = self.item_of(index, &rec, i).is_some();
                    if held && rec.flags & (SEALED | FROZEN) != 0 {
                        return Err(undeletable());
                    }
                    if held {
                        self.put_held(index, i, Val::HOLE);
                        self.arrays.items[index as usize].flags |= HOLEY;
                    }
                    return Ok(());
                }
                if self.key(pool, key)? == LENGTH {
                    return Err(undeletable());
                }
                match self.array(index)?.props {
                    NO_OBJECT => Ok(()),
                    props => self.delete(pool, Val::object(props), key),
                }
            }
            V::Str(s) => {
                let length = units(pool, self, s).len() as u32;
                let atom = self.key(pool, key)?;
                if atom == LENGTH || index_name(self.atoms.name(pool, atom)).is_some_and(|i| i < length) {
                    Err(undeletable())
                } else {
                    Ok(())
                }
            }
            V::Undefined | V::Null => Err(RunError::Fault(Fault::NullishToObject)),
            _ => Ok(()),
        }
    }

    /// `s[i]` in range, of a string whose units are a byte each: the character fits in the
    /// value, so nothing is made.
    #[inline(always)]
    pub(crate) fn char_fast(&self, pool: Pool<'_>, target: Val, key: Val) -> Option<Val> {
        let V::Str(text) = target.unpack() else { return None };
        let at = usize::try_from(key.as_int()?).ok()?;
        let unit = match text {
            S::Heap { block, len } if len != LONG_STR && at < len as usize => {
                let block = self.blocks.items.get(block as usize)?;
                if block.wide() {
                    return None;
                }
                *self.bytes.data.get(block.start as usize + at)?
            }
            S::Short(text) => *text.bytes().get(at)?,
            S::Const(id) => u8::try_from(*pool.get(id).get(at)?).ok()?,
            S::Heap { .. } => return None,
        };
        Short::new(&[unit]).map(Val::short)
    }

    /// Whether two strings of one length, neither too long to say it, have the same units.
    /// `None` when they are not both a byte a unit.
    #[inline(always)]
    pub(crate) fn same_bytes(&self, a: Val, b: Val) -> Option<bool> {
        let (V::Str(S::Heap { block: a, len }), V::Str(S::Heap { block: b, len: other })) = (a.unpack(), b.unpack()) else {
            return None;
        };
        if len != other || len == LONG_STR {
            return None;
        }
        let bytes = |block: u32| {
            let block = self.blocks.items.get(block as usize)?;
            let start = block.start as usize;
            if block.wide() { None } else { self.bytes.data.get(start..start + len as usize) }
        };
        Some(bytes(a)? == bytes(b)?)
    }

    /// `s[i]`: a one-unit string, or `undefined` past the end.
    fn char_at(&mut self, pool: Pool<'_>, s: S, i: u32) -> Result<Val, RunError> {
        match units(pool, self, s).get(i as usize) {
            Some(unit) => self.alloc_str(&[unit]),
            None => Ok(Val::UNDEFINED),
        }
    }

    /// The length `for...of` iterates over.
    pub(crate) fn iter_len(&self, pool: Pool<'_>, target: Val) -> Result<f64, RunError> {
        match target.unpack() {
            V::Array(index) => Ok(f64::from(self.len_of(index, &self.array(index)?))),
            V::Str(s) => Ok(units(pool, self, s).len() as f64),
            // A typed array that a `for...of` reads by index: as its iterator's `next` has it.
            _ => match self.typed_array(target) {
                Some((view, _)) if self.view_out_of_bounds(&view) => Err(RunError::Thrown {
                    kind: crate::api::ErrorKind::TypeError,
                    message: "Cannot perform Array Iterator.prototype.next on a detached or out-of-bounds ArrayBuffer".into(),
                }),
                Some((view, _)) => Ok(f64::from(view.length)),
                None => Err(RunError::Fault(Fault::NotIterable)),
            },
        }
    }

    /// ToString of an array: its elements joined with commas.
    pub(crate) fn joined(&self, pool: Pool<'_>, index: u32) -> Result<Vec<u16>, RunError> {
        let mut out = Vec::new();
        self.join_into(pool, index, &[u16::from(b',')], &mut out, &mut Vec::new(), false)?;
        Ok(out)
    }

    /// ToString of any value, as code units.
    pub(crate) fn to_units(&self, pool: Pool<'_>, value: Val) -> Result<Vec<u16>, RunError> {
        let mut out = Vec::new();
        self.string_into(pool, value, &mut out, &mut Vec::new())?;
        Ok(out)
    }

    /// [join_into](Self::join_into) of a few short strings and numbers.
    /// `None`, with nothing done, for others.
    fn join_few(&mut self, pool: Pool<'_>, index: u32, separator: Val) -> Option<Result<Val, RunError>> {
        const MOST: usize = 16;
        let items = self.elements(index);
        let plain = |value: &Val| matches!(value.unpack(), V::Str(_) | V::Num(_));
        if items.is_empty() || items.len() > MOST || !items.iter().all(plain) {
            return None;
        }
        let separator = if separator == Val::UNDEFINED { Val::short(Short::new(b",")?) } else { separator };
        if !matches!(separator.unpack(), V::Str(_)) {
            return None;
        }
        let mut parts = [separator; MOST * 2];
        for (part, &item) in parts.iter_mut().step_by(2).zip(items) {
            *part = item;
        }
        let len = items.len() * 2 - 1;
        self.concat_few(pool, &parts[..len])
    }

    /// `Array.prototype.join`: `undefined` and `null` elements are empty, and an array
    /// already being joined (a cycle) is too. With `plain`, false when an element converts
    /// through a method of its own, at any depth: the library's `join` calls it.
    fn join_into(
        &self,
        pool: Pool<'_>,
        index: u32,
        separator: &[u16],
        out: &mut Vec<u16>,
        seen: &mut Vec<u32>,
        plain: bool,
    ) -> Result<bool, RunError> {
        if seen.contains(&index) {
            return Ok(true);
        }
        let rec = self.array(index)?;
        if rec.flags & SPARSE != 0 {
            if plain {
                return Ok(false);
            }
            let len = self.len_of(index, &rec) as usize;
            if len.saturating_mul(separator.len()) > MAX_STR_LEN {
                return Err(RunError::Fault(Fault::StringTooLong));
            }
            seen.push(index);
            let mut at = 0;
            for (i, value) in self.held_items(index).into_iter().filter(|(_, value)| !matches!(value.unpack(), V::Null | V::Undefined)) {
                for _ in at..i {
                    out.extend_from_slice(separator);
                }
                at = i;
                self.string_into(pool, value, out, seen)?;
            }
            for _ in at as usize + 1..len {
                out.extend_from_slice(separator);
            }
            seen.pop();
            return Ok(true);
        }
        seen.push(index);
        for (i, &value) in self.elements(index).iter().enumerate() {
            if i > 0 {
                out.extend_from_slice(separator);
            }
            match value.unpack() {
                V::Undefined | V::Null => {}
                _ if value == Val::HOLE => {}
                V::Object(_) | V::Fn(_) | V::Closure(_) if plain => return Ok(false),
                V::Array(inner) if plain => {
                    let rec = self.array(inner)?;
                    if rec.flags & CUSTOM_PROTO != 0 || rec.props != NO_OBJECT || !self.join_into(pool, inner, &[u16::from(b',')], out, seen, true)? {
                        return Ok(false);
                    }
                }
                _ => self.string_into(pool, value, out, seen)?,
            }
        }
        seen.pop();
        Ok(true)
    }

    fn string_into(
        &self,
        pool: Pool<'_>,
        value: Val,
        out: &mut Vec<u16>,
        seen: &mut Vec<u32>,
    ) -> Result<(), RunError> {
        let ascii = |out: &mut Vec<u16>, text: &str| out.extend(text.encode_utf16());
        match value.unpack() {
            V::Str(s) => units(pool, self, s).append_to(out),
            V::Num(n) => number_units(n, out),
            V::Bool(b) => ascii(out, if b { "true" } else { "false" }),
            V::Null => ascii(out, "null"),
            V::Undefined => ascii(out, "undefined"),
            V::Object(_) => out.extend_from_slice(pool.get(OBJECT_STRING)),
            V::Array(index) => {
                self.join_into(pool, index, &[u16::from(b',')], out, seen, false)?;
            }
            V::BigInt(_) => out.extend(self.bigint_units(value, 10).unwrap_or_default()),
            V::Fn(_) | V::Closure(_) => out.extend(self.function_text(pool, value)),
            V::Symbol(_) => return Err(RunError::Fault(Fault::SymbolToString)),
            V::Uninit | V::Cell(_) => {
                return Err(RunError::Fault(Fault::InternalSlot));
            }
        }
        Ok(())
    }

    /// A relative position argument (`slice`, `indexOf`'s start): negative counts from
    /// `len`, and the result is clamped to `0..=len`.
    fn relative(&self, pool: Pool<'_>, arg: Val, len: usize) -> Result<usize, RunError> {
        if let Some(n) = arg.as_int() {
            let from_end = || len.saturating_sub(n.unsigned_abs() as usize);
            return Ok(usize::try_from(n).map_or_else(|_| from_end(), |n| n.min(len)));
        }
        let n = to_number(pool, self, arg)?;
        let n = if n.is_nan() { 0.0 } else { n.trunc() };
        Ok(if n < 0.0 {
            (len as f64 + n).max(0.0) as usize
        } else {
            n.min(len as f64) as usize
        })
    }

    /// Whether what [Heap::check_array_text] found still holds.
    #[inline]
    fn array_text_holds(&self) -> bool {
        let Some(known) = &self.array_text_guard else {
            return false;
        };
        let [(array, array_shape), (object, object_shape)] = known.objects;
        let array_rec = &self.objects.items[array as usize];
        let object_rec = &self.objects.items[object as usize];
        array_rec.shape == array_shape
            && object_rec.shape == object_shape
            && self.slots.data[(array_rec.start + known.join) as usize] == self.intrinsics[ARRAY_JOIN]
            && self.slots.data[(array_rec.start + known.to_string) as usize] == self.intrinsics[ARRAY_TO_STRING]
            && self.slots.data[(object_rec.start + known.value_of) as usize] == self.intrinsics[OBJECT_VALUE_OF]
    }

    /// Checks `Array.prototype` and `Object.prototype` for plain array-to-string conversion
    /// and caches their shapes and slot offsets while all three methods are still the originals.
    #[cold]
    fn check_array_text(&mut self, pool: Pool<'_>) -> bool {
        self.array_text_guard = None;
        let (V::Object(array_proto), V::Object(object_proto)) =
            (self.intrinsics[ARRAY_PROTO].unpack(), self.intrinsics[OBJECT_PROTO].unpack())
        else {
            return false;
        };
        let join_fn = self.intrinsics[ARRAY_JOIN];
        let to_string_fn = self.intrinsics[ARRAY_TO_STRING];
        let value_of_fn = self.intrinsics[OBJECT_VALUE_OF];
        let to_primitive_sym = self.intrinsics[TO_PRIMITIVE_SYMBOL];
        if join_fn == Val::UNDEFINED
            || to_string_fn == Val::UNDEFINED
            || value_of_fn == Val::UNDEFINED
            || to_primitive_sym == Val::UNDEFINED
        {
            return false;
        }
        let (Some(&array_rec), Some(&object_rec)) =
            (self.objects.get(array_proto), self.objects.get(object_proto))
        else {
            return false;
        };
        if array_rec.is_proxy()
            || object_rec.is_proxy()
            || self.shapes.proto(array_rec.shape) != object_proto
            || self.shapes.proto(object_rec.shape) != NO_PROTO
        {
            return false;
        }
        let Ok(to_primitive_atom) = self.key(pool, to_primitive_sym) else {
            return false;
        };
        let Some((join, join_flags)) = self.shapes.property(array_rec.shape, JOIN) else {
            return false;
        };
        let Some((to_string, to_string_flags)) = self.shapes.property(array_rec.shape, TO_STRING) else {
            return false;
        };
        let Some((value_of, value_of_flags)) = self.shapes.property(object_rec.shape, VALUE_OF) else {
            return false;
        };
        if (join_flags | to_string_flags | value_of_flags) & shape::ACCESSOR != 0
            || self.shapes.property(array_rec.shape, VALUE_OF).is_some()
            || self.shapes.property(array_rec.shape, to_primitive_atom).is_some()
            || self.shapes.property(object_rec.shape, to_primitive_atom).is_some()
        {
            return false;
        }
        if self.slots.data[(array_rec.start + join) as usize] != join_fn
            || self.slots.data[(array_rec.start + to_string) as usize] != to_string_fn
            || self.slots.data[(object_rec.start + value_of) as usize] != value_of_fn
        {
            return false;
        }
        self.array_text_guard = Some(ArrayText {
            objects: [(array_proto, array_rec.shape), (object_proto, object_rec.shape)],
            join,
            to_string,
            value_of,
        });
        true
    }

    /// Whether plain arrays convert to text without running user code.
    #[inline]
    fn plain_array_text(&mut self, pool: Pool<'_>) -> bool {
        !self.proto_indices && (self.array_text_holds() || self.check_array_text(pool))
    }

    /// `ToString` of a plain array without running JavaScript, or `None` for the library.
    pub(crate) fn array_text(&mut self, pool: Pool<'_>, value: Val) -> Option<Val> {
        let V::Array(index) = value.unpack() else {
            return None;
        };
        let rec = self.arrays.get(index)?;
        if rec.props != NO_OBJECT || rec.flags & CUSTOM_PROTO != 0 {
            return None;
        }
        if !self.plain_array_text(pool) {
            return None;
        }
        let mut out = Vec::new();
        let Ok(true) = self.join_into(pool, index, &[u16::from(b',')], &mut out, &mut Vec::new(), true) else {
            return None;
        };
        self.alloc_str(&out).ok()
    }

    /// Converts every converting operand of `+` / comparison / `==` (`equality`) when each
    /// is a plain array, giving both operands as primitives. `None` when any converting
    /// operand needs `objectOperator`, or when `==` does not convert.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) fn array_operands(&mut self, pool: Pool<'_>, a: Val, b: Val, equality: bool) -> Option<(Val, Val)> {
        if equality {
            let primitive = |v: Val| {
                matches!(v.unpack(), V::Num(_) | V::Str(_) | V::Bool(_) | V::Symbol(_) | V::BigInt(_))
            };
            if a.converts() && primitive(b) {
                return Some((self.array_text(pool, a)?, b));
            }
            if b.converts() && primitive(a) {
                return Some((a, self.array_text(pool, b)?));
            }
            return None;
        }
        if (a.converts() && !a.is_array()) || (b.converts() && !b.is_array()) {
            return None;
        }
        let a = if a.converts() { self.array_text(pool, a)? } else { a };
        let b = if b.converts() { self.array_text(pool, b)? } else { b };
        Some((a, b))
    }

    /// `target.atom(args)` when `target` is an array or a string, whose methods are
    /// built in; `None` for anything else.
    #[inline(always)]
    pub(crate) fn call_builtin(
        &mut self,
        pool: Pool<'_>,
        target: Val,
        atom: u32,
        args: &[Val],
    ) -> Result<Option<Val>, RunError> {
        // A subclass instance whose class (or one between) has its own method by that
        // name: the method is called, not the built-in. So is `slice` when the result
        // may be something other than a plain array.
        // While a prototype has indices, the library's methods run: they get and set
        // each element as JavaScript does, so its accessors run. They also say what of an array
        // that takes no more elements, or keeps those it has, refused.
        if let V::Array(index) = target.unpack()
            && (!self.array_is_direct(target)
                || (matches!(atom, PUSH | POP) && self.array(index)?.flags & INTEGRITY != 0)
                || (atom == SLICE && !self.plain_array_species(target))
                || (self.array(index)?.flags & CUSTOM_PROTO != 0 && self.overridden(index, atom)?))
        {
            return Ok(None);
        }
        self.call_builtin_direct(pool, target, atom, args)
    }

    /// A built-in method of a primitive or an array, whatever its prototype says.
    #[inline(always)]
    pub(crate) fn call_builtin_direct(
        &mut self,
        pool: Pool<'_>,
        target: Val,
        atom: u32,
        args: &[Val],
    ) -> Result<Option<Val>, RunError> {
        let arg = |i: usize| args.get(i).copied().unwrap_or(Val::UNDEFINED);
        // A position that is an object converts through its `valueOf` or `toString`,
        // which run JavaScript: the prelude's method, which converts it first.
        let runs_code = |value: Val| matches!(value.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_));
        let converts = match atom {
            INDEX_OF | INCLUDES => runs_code(arg(1)),
            SLICE => runs_code(arg(0)) || runs_code(arg(1)),
            JOIN => runs_code(arg(0)),
            _ => false,
        };
        match target.unpack() {
            V::Array(_) if converts && self.registered(ARRAY_PROTO) => Ok(None),
            V::Str(_) if converts && self.registered(STRING_PROTO) => Ok(None),
            V::Array(index) => {
                let rec = self.array(index)?;
                let len = rec.len as usize;
                Ok(Some(match atom {
                    PUSH => {
                        for &value in args {
                            self.set_element(index, self.array_len(index), value)?;
                        }
                        Val::num(f64::from(self.array_len(index)))
                    }
                    POP => {
                        if rec.len == 0 {
                            return Ok(Some(Val::UNDEFINED));
                        }
                        let value = self.slots.data[(rec.start + rec.len - 1) as usize];
                        self.arrays.items[index as usize].len -= 1;
                        value.unhole()
                    }
                    // Objects/functions and patched nested arrays convert in the prelude's `join`.
                    JOIN if let Some(text) = self.join_few(pool, index, arg(0)) => return text.map(Some),
                    JOIN => {
                        if self.registered(ARRAY_PROTO) {
                            // A hole reads the prototype's element.
                            if self.proto_indices && self.elements(index).contains(&Val::HOLE) {
                                return Ok(None);
                            }
                            let mut nested = false;
                            for &value in self.elements(index) {
                                match value.unpack() {
                                    V::Object(_) | V::Fn(_) | V::Closure(_) => return Ok(None),
                                    V::Array(_) => nested = true,
                                    _ => {}
                                }
                            }
                            if nested && !self.plain_array_text(pool) {
                                return Ok(None);
                            }
                        }
                        let separator = match arg(0) {
                            value if value == Val::UNDEFINED => vec![u16::from(b',')],
                            value => self.to_units(pool, value)?,
                        };
                        let mut out = Vec::new();
                        if !self.join_into(pool, index, &separator, &mut out, &mut Vec::new(), self.registered(ARRAY_PROTO))? {
                            return Ok(None);
                        }
                        self.alloc_str(&out)?
                    }
                    INDEX_OF | INCLUDES => {
                        return self.array_search(pool, target, args, if atom == INCLUDES { 1 } else { 0 });
                    }
                    SLICE => {
                        let start = self.relative(pool, arg(0), len)?;
                        let end = match arg(1) {
                            value if value == Val::UNDEFINED => len,
                            value => self.relative(pool, value, len)?,
                        };
                        let count = end.saturating_sub(start);
                        let (out, to) = self.new_array_room(count, 0)?;
                        let from = rec.start as usize + start;
                        self.slots.data.copy_within(from..from + count, to);
                        self.inherit_holes(index, out);
                        out
                    }
                    // Not built in: the prelude's `Array.prototype`, when there is one.
                    _ if self.registered(ARRAY_PROTO) => return Ok(None),
                    _ => return Err(RunError::Fault(Fault::NoArrayMethod)),
                }))
            }
            V::Str(s) => {
                // Borrowed, never copied: a call must not cost the string's length.
                let len = units(pool, self, s).len();
                Ok(Some(match atom {
                    // A needle that can run code converts in the prelude (`includes` rejects a RegExp).
                    INDEX_OF | INCLUDES if runs_code(arg(0)) && self.registered(STRING_PROTO) => {
                        return Ok(None);
                    }
                    INDEX_OF | INCLUDES => {
                        let converted;
                        let needle = match arg(0).unpack() {
                            V::Str(needle) => units(pool, self, needle),
                            _ => {
                                converted = self.to_units(pool, arg(0))?;
                                Units::Two(&converted)
                            }
                        };
                        // Unlike an array's, a negative start is 0.
                        let from = match arg(1) {
                            value if value == Val::UNDEFINED => 0,
                            value => (to_number(pool, self, value)?.max(0.0) as usize).min(len),
                        };
                        let found = units(pool, self, s).find(needle, from);
                        match (atom, found) {
                            (INCLUDES, found) => Val::bool(found.is_some()),
                            (_, Some(i)) => Val::num(i as f64),
                            (_, None) => Val::num(-1.0),
                        }
                    }
                    SLICE => {
                        let start = self.relative(pool, arg(0), len)?;
                        let end = match arg(1) {
                            value if value == Val::UNDEFINED => len,
                            value => self.relative(pool, value, len)?,
                        };
                        if start == 0 && end == len { target } else { self.substring(pool, s, start, end)? }
                    }
                    _ if self.registered(STRING_PROTO) => return Ok(None),
                    _ => return Err(RunError::Fault(Fault::NoStringMethod)),
                }))
            }
            _ => Ok(None),
        }
    }

    /// `Array.prototype.indexOf` (`mode == 0`), `includes` (`mode == 1`), or `lastIndexOf`
    /// (`mode == 2`) on plain array `target`. `None`, with nothing done, when only the
    /// prelude can tell.
    pub(super) fn array_search(
        &self,
        pool: Pool<'_>,
        target: Val,
        args: &[Val],
        mode: u8,
    ) -> Result<Option<Val>, RunError> {
        let V::Array(index) = target.unpack() else {
            return Ok(None);
        };
        let rec = self.array(index)?;
        // A hole on a custom-prototype array may read through that prototype. Only
        // `lastIndexOf` says so: the prelude's `indexOf` and `includes` take this answer.
        if !self.array_is_direct(target) || (mode == 2 && rec.flags & (HOLEY | CUSTOM_PROTO) == (HOLEY | CUSTOM_PROTO)) {
            return Ok(None);
        }
        let len = rec.len as usize;
        let not_found = if mode == 1 { Val::FALSE } else { Val::num(-1.0) };
        if len == 0 {
            return Ok(Some(not_found));
        }
        let arg = |i: usize| args.get(i).copied().unwrap_or(Val::UNDEFINED);
        let from_arg = arg(1);
        let (slice, offset, reverse) = if mode == 2 {
            let start = if args.len() <= 1 {
                len - 1
            } else {
                let n = match from_arg.unpack() {
                    V::Undefined => 0.0,
                    V::Num(n) => if n.is_nan() { 0.0 } else { n.trunc() },
                    V::Bool(_) | V::Null | V::Str(_) => {
                        let n = to_number(pool, self, from_arg)?;
                        if n.is_nan() { 0.0 } else { n.trunc() }
                    }
                    _ => return Ok(None),
                };
                if n >= 0.0 {
                    n.min((len - 1) as f64) as usize
                } else {
                    let k = len as f64 + n;
                    if k < 0.0 {
                        return Ok(Some(not_found));
                    }
                    k as usize
                }
            };
            (&self.elements(index)[..=start], 0usize, true)
        } else {
            let from = if args.len() <= 1 || from_arg == Val::UNDEFINED {
                0
            } else {
                match from_arg.unpack() {
                    V::Num(n) => {
                        let t = if n.is_nan() { 0.0 } else { n.trunc() };
                        if t >= len as f64 {
                            return Ok(Some(not_found));
                        }
                        if t < 0.0 { (len as f64 + t).max(0.0) as usize } else { t as usize }
                    }
                    // A symbol or a BigInt throws.
                    V::Bool(_) | V::Null | V::Str(_) | V::Symbol(_) | V::BigInt(_) => self.relative(pool, from_arg, len)?,
                    _ => return Ok(None),
                }
            };
            (&self.elements(index)[from..], from, false)
        };
        let needle = arg(0);
        let found = match needle.unpack() {
            V::Num(n) if n.is_nan() => {
                if mode != 1 {
                    None
                } else {
                    slice.iter().position(|&v| v.as_num().is_some_and(f64::is_nan))
                }
            }
            V::Num(0.0) => {
                let (i0, p0, n0) = (Val::int(0), Val::num(0.0), Val::num(-0.0));
                let matches = |&v: &Val| v == i0 || v == p0 || v == n0;
                if reverse { slice.iter().rposition(matches) } else { slice.iter().position(matches) }
            }
            V::Num(n) => {
                let i = n as i32;
                let as_f64 = Val::num(n);
                if f64::from(i) == n {
                    let as_int = Val::int(i);
                    let matches = |&v: &Val| v == as_int || v == as_f64;
                    if reverse { slice.iter().rposition(matches) } else { slice.iter().position(matches) }
                } else {
                    let matches = |&v: &Val| v == as_f64;
                    if reverse { slice.iter().rposition(matches) } else { slice.iter().position(matches) }
                }
            }
            V::Undefined if mode == 1 => slice.iter().position(|&v| v == Val::UNDEFINED || v == Val::HOLE),
            V::Str(ns) => {
                let target = units(pool, self, ns);
                // The needle as a short string, if it can be one: only that is equal to
                // those held in their value.
                let short = if needle.is_short_str() || target.len() > MAX_SHORT {
                    needle
                } else {
                    let mut text = [0; MAX_SHORT];
                    let text = &mut text[..target.len()];
                    let short = match target.view() {
                        View::One(bytes) => {
                            text.copy_from_slice(bytes);
                            Short::new(text)
                        }
                        View::Two(wide) if is_narrow(wide) => {
                            narrow(wide, text);
                            Short::new(text)
                        }
                        View::Two(_) => None,
                    };
                    short.map_or(needle, Val::short)
                };
                let matches = |&v: &Val| {
                    if v.is_short_str() {
                        return v == short;
                    }
                    v == needle
                        || match v.unpack() {
                            V::Str(vs) => crate::value::quick_eq(v, needle).unwrap_or_else(|| units(pool, self, vs) == target),
                            _ => false,
                        }
                };
                if reverse { slice.iter().rposition(matches) } else { slice.iter().position(matches) }
            }
            V::BigInt(_) => {
                let matches = |&v: &Val| strict_eq(pool, self, v, needle);
                if reverse { slice.iter().rposition(matches) } else { slice.iter().position(matches) }
            }
            _ => {
                let matches = |&v: &Val| v == needle;
                if reverse { slice.iter().rposition(matches) } else { slice.iter().position(matches) }
            }
        };
        Ok(Some(match (mode, found) {
            (1, found) => Val::bool(found.is_some()),
            (_, Some(i)) => Val::num((offset + i) as f64),
            (_, None) => Val::num(-1.0),
        }))
    }

    /// An object whose prototype is `proto`: an object, or `null` for none.
    /// What `new F()` makes its object from: `F.prototype` when that is an object, else
    /// `Object.prototype` (a bound function has none; `F.prototype = null` or `5` too).
    /// Arrays and functions are objects, so they stay.
    pub(crate) fn instance_proto(&self, proto: Val) -> Val {
        match proto.unpack() {
            V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_) => proto,
            _ => match self.intrinsics[OBJECT_PROTO].unpack() {
                V::Object(_) => self.intrinsics[OBJECT_PROTO],
                _ => proto,
            },
        }
    }

    /// What `{ __proto__: proto }` inherits from: `proto`, or what `{}` does when that is
    /// neither an object nor `null`.
    pub(crate) fn literal_proto(&self, proto: Val) -> Val {
        if proto == Val::NULL { proto } else { self.instance_proto(proto) }
    }

    pub(crate) fn new_object_proto(&mut self, proto: Val) -> Result<Val, RunError> {
        let proto = match proto.unpack() {
            V::Object(index) => {
                self.object(index)?;
                index
            }
            V::Null => NO_PROTO,
            _ => return Err(RunError::Fault(Fault::NotConstructor)),
        };
        let root = match self.instance_root(Val::object(proto)) {
            Some(root) => root,
            None => {
                let root = self.shapes.root(proto);
                if let Some(rec) = self.objects.get_mut(proto) {
                    rec.instances = root;
                }
                root
            }
        };
        // `ROOT` is shared by every null-prototype object, so it starts as small as `{}`.
        let capacity = if root == ROOT { 0 } else { self.shapes.widest(root) as usize };
        let object = self.new_object(capacity)?;
        if let V::Object(index) = object.unpack() {
            self.objects.items[index as usize].shape = root;
        }
        Ok(object)
    }

    /// An object with `like`'s structure whose properties hold `values`, in the order they were
    /// added; none when it does not have that many.
    pub(crate) fn new_object_like(&mut self, like: Val, values: &[Val]) -> Result<Option<Val>, RunError> {
        let V::Object(index) = like.unpack() else { return Ok(None) };
        let shape = self.object(index)?.shape;
        if self.shapes.len(shape) as usize != values.len() {
            return Ok(None);
        }
        let object = self.new_object(values.len())?;
        if let V::Object(index) = object.unpack() {
            let rec = &mut self.objects.items[index as usize];
            rec.shape = shape;
            let start = rec.start as usize;
            self.slots.data[start..start + values.len()].copy_from_slice(values);
        }
        Ok(Some(object))
    }

    /// What `...src` spreads, appended to `out`: an array's elements or a string's code
    /// units (one-unit strings). Anything else is not iterable.
    pub(crate) fn spread_values(
        &mut self,
        pool: Pool<'_>,
        src: Val,
        out: &mut Vec<Val>,
    ) -> Result<(), RunError> {
        match src.unpack() {
            V::Array(index) => {
                if self.array(index)?.flags & SPARSE != 0 {
                    let len = self.array_len(index);
                    out.extend((0..len).map(|i| self.own_item(index, i).unwrap_or(Val::UNDEFINED)));
                    return Ok(());
                }
                out.extend(self.elements(index).iter().map(|value| value.unhole()));
            }
            V::Str(s) => {
                let len = units(pool, self, s).len() as u32;
                for i in 0..len {
                    let unit = self.char_at(pool, s, i)?;
                    out.push(unit);
                }
            }
            _ => return Err(RunError::Fault(Fault::NotIterable)),
        }
        Ok(())
    }

    /// Appends `values` to array `target`.
    pub(crate) fn append_elements(&mut self, target: Val, values: &[Val]) -> Result<(), RunError> {
        let V::Array(index) = target.unpack() else {
            return Err(RunError::Fault(Fault::NotArray));
        };
        for &value in values {
            self.set_element(index, self.array_len(index), value)?;
        }
        Ok(())
    }

    /// Appends array `src`'s slots to array `target`. Holes become `undefined` only when
    /// `src` is holey. The source record is read again after the target grows, because
    /// growing can move the slots.
    pub(crate) fn append_array(&mut self, target: Val, src: Val) -> Result<(), RunError> {
        let (V::Array(dst), V::Array(from)) = (target.unpack(), src.unpack()) else {
            return Err(RunError::Fault(Fault::NotArray));
        };
        if (self.array(from)?.flags | self.array(dst)?.flags) & SPARSE != 0 {
            for i in 0..self.array_len(from) {
                let value = self.own_item(from, i).unwrap_or(Val::UNDEFINED);
                self.set_element(dst, self.array_len(dst), value)?;
            }
            return Ok(());
        }
        let add = self.array(from)?.len;
        let holey = self.array(from)?.flags & HOLEY != 0;
        let target_rec = self.array(dst)?;
        let start = target_rec.len;
        if add == 0 {
            return Ok(());
        }
        let end = start.checked_add(add).filter(|&end| end <= MAX_ARRAY).ok_or(Fault::ArrayTooLong)?;
        self.set_len(dst, end)?;
        // `set_len` marks the target holey and fills the new slots with holes. Every new
        // slot is written next, so the flags from before the grow still hold.
        self.arrays.items[dst as usize].flags = target_rec.flags;
        // Growing may have moved either array's slots.
        let src_rec = self.array(from)?;
        let dst_rec = self.array(dst)?;
        let src_at = src_rec.start as usize;
        let dst_at = (dst_rec.start + start) as usize;
        let n = add as usize;
        if holey {
            for i in 0..n {
                let value = self.slots.data[src_at + i].unhole();
                self.slots.data[dst_at + i] = value;
            }
        } else {
            // After the grow the destination starts at the old length, so a spread of an
            // array onto itself copies a prefix onto a range that does not overlap it.
            self.slots.data.copy_within(src_at..src_at + n, dst_at);
        }
        Ok(())
    }

    /// The listing of the structure of object `value`, made the first time. `None` when its
    /// keys are not the structure's alone (a proxy, a typed array), or too many to keep.
    fn listed(&mut self, pool: Pool<'_>, value: Val) -> Result<Option<(ObjectRec, &mut Listing)>, RunError> {
        let V::Object(index) = value.unpack() else {
            return Ok(None);
        };
        let rec = self.object(index)?;
        if rec.is_proxy() || self.typed_array(value).is_some() || self.shapes.len(rec.shape) > MAX_LISTED {
            return Ok(None);
        }
        if self.shapes.listing(rec.shape).is_none() {
            let properties = self.shapes.properties(rec.shape);
            let order = self.key_order(pool, properties.iter().map(|&(atom, _)| atom));
            let mut plain = self.shapes.all_data(rec.shape);
            let mut keys = Vec::with_capacity(order.len());
            for (place, (atom, slot)) in order.into_iter().enumerate() {
                let symbol = self.is_symbol_atom(atom);
                plain &= place == slot && !symbol;
                if !symbol && properties[slot].1 & shape::ENUMERABLE != 0 {
                    let name = self.atoms.name(pool, atom).to_vec();
                    keys.push(self.literal(&name)?);
                }
            }
            let listing = Listing { keys: keys.into(), plain, clear_of: NO_SHAPE };
            *self.shapes.listing(rec.shape) = Some(listing);
        }
        Ok(self.shapes.listing(rec.shape).as_mut().map(|listing| (rec, listing)))
    }

    /// Whether object `index` is empty and may gain any property.
    fn fillable(&self, index: u32) -> Result<bool, RunError> {
        let rec = self.object(index)?;
        Ok(self.shapes.len(rec.shape) == 0 && self.shapes.extensible(rec.shape) && !rec.is_proxy())
    }

    /// Gives the empty object `index` the properties of `from`, whose listing is plain, but
    /// for those in `excluded`.
    fn copy_whole(&mut self, index: u32, from: ObjectRec, excluded: &[u32]) -> Result<(), RunError> {
        let mut rec = self.object(index)?;
        let len = self.shapes.len(from.shape);
        if rec.capacity < len {
            let (start, capacity) = self.slots.alloc(len as usize)?;
            self.slots.release(rec.start, rec.capacity);
            self.allocated += (capacity - rec.capacity) as usize * size_of::<Val>();
            (rec.start, rec.capacity) = (start, capacity);
            self.objects.items[index as usize] = rec;
        }
        let (source, start) = (from.start as usize, rec.start as usize);
        if excluded.is_empty() && self.shapes.root_of(from.shape) == rec.shape {
            self.slots.data.copy_within(source..source + len as usize, start);
            self.restructure(index, from.shape);
            return Ok(());
        }
        let (mut shape, mut filled) = (rec.shape, 0);
        for (slot, (atom, flags)) in self.shapes.properties(from.shape).into_iter().enumerate() {
            if !excluded.contains(&atom) {
                shape = self.shapes.add_with(shape, atom, flags);
                self.slots.data[start + filled] = self.slots.data[source + slot];
                filled += 1;
            }
        }
        self.restructure(index, shape);
        Ok(())
    }

    /// `Object.keys(value)`: own property names, in the order they were added; indexes
    /// for arrays and strings.
    pub(crate) fn keys_array(&mut self, pool: Pool<'_>, value: Val) -> Result<Val, RunError> {
        let Some((rec, _)) = self.listed(pool, value)? else {
            let keys = self.own_names(pool, value, Names::Enumerable)?;
            return self.new_array(keys.into_iter());
        };
        // Out of its place meanwhile, as the array is made in the same heap.
        let listing = self.shapes.listing(rec.shape).take();
        let array = self.new_array(listing.as_ref().map_or(&[][..], |listing| &listing.keys).iter().copied());
        *self.shapes.listing(rec.shape) = listing;
        array
    }

    /// Decimal string for array or string index `i`, without allocating a temporary `Vec`.
    pub(crate) fn index_string(&mut self, i: usize) -> Result<Val, RunError> {
        let mut buf = [0u8; 32];
        let digits = integer(i as i64, &mut buf);
        self.alloc_bytes(digits)
    }

    /// `Object.entries(value)` (`entries`) or `Object.values(value)` of an array of elements
    /// alone, or of an object whose properties are all enumerable data, in order. `None` for the library to do the rest.
    pub(crate) fn object_items(&mut self, pool: Pool<'_>, value: Val, entries: bool) -> Result<Option<Val>, RunError> {
        if let V::Array(index) = value.unpack() {
            let rec = self.array(index)?;
            if rec.props != NO_OBJECT || rec.flags & (HOLEY | INDEX_PROPS) != 0 {
                return Ok(None);
            }
            let mut items = self.elements(index).to_vec();
            if entries {
                for (i, item) in items.iter_mut().enumerate() {
                    let key = self.index_string(i)?;
                    *item = self.new_array([key, *item].into_iter())?;
                }
            }
            return self.new_array(items.into_iter()).map(Some);
        }
        let Some((rec, listing)) = self.listed(pool, value)? else {
            return Ok(None);
        };
        let count = listing.keys.len();
        let (plain, start) = (listing.plain, rec.start as usize);
        if !plain || count != self.shapes.len(rec.shape) as usize || self.slots.data[start..start + count].contains(&Val::UNINIT) {
            return Ok(None);
        }
        let V::Object(index) = value.unpack() else {
            return Ok(None);
        };
        let shape = rec.shape;
        // Nothing is collected before an instruction ends, so the pairs need no root meanwhile.
        let out = self.new_array((0..count).map(|_| Val::UNDEFINED))?;
        let V::Array(out_index) = out.unpack() else {
            return Ok(Some(out));
        };
        if entries {
            let (src_start, dst_start) = (self.objects.items[index as usize].start as usize, self.arrays.items[out_index as usize].start as usize);
            // Out of its place meanwhile, as the pairs are made in the same heap.
            let listing = self.shapes.listing(shape).take();
            let made = listing.as_ref().map_or(&[][..], |listing| &listing.keys).iter().enumerate().try_for_each(|(i, &key)| {
                let (pair, at) = self.new_array_room(2, 0)?;
                let value = self.slots.data[src_start + i];
                if let Some(room) = self.slots.data[at..].first_chunk_mut::<2>() {
                    *room = [key, value];
                }
                self.slots.data[dst_start + i] = pair;
                Ok::<(), RunError>(())
            });
            *self.shapes.listing(shape) = listing;
            made?;
        } else {
            let src_start = self.objects.items[index as usize].start as usize;
            let dst_start = self.arrays.items[out_index as usize].start as usize;
            self.slots.data.copy_within(src_start..src_start + count, dst_start);
        }
        Ok(Some(out))
    }

    /// The names of `value`'s own properties, of the kind `which` asks for.
    pub(crate) fn own_names(&mut self, pool: Pool<'_>, value: Val, which: Names) -> Result<Vec<Val>, RunError> {
        let all = which != Names::Enumerable;
        let indexes = which != Names::NotIndexes;
        let value = self.as_object(pool, value)?;
        let mut keys = Vec::new();
        match value.unpack() {
            V::Object(index) => {
                let rec = self.object(index)?;
                if rec.is_proxy() {
                    let inner = self
                        .proxies
                        .get(self.links.get(&rec, Kind::Proxy).ok_or(Fault::ProxyRevokedKeys)? as usize)
                        .filter(|p| !p.revoked)
                        .map(|p| p.target)
                        .ok_or(Fault::ProxyRevokedKeys)?;
                    return self.own_names(pool, inner, which);
                }
                if !all && let Some((_, listing)) = self.listed(pool, value)? {
                    return Ok(listing.keys.to_vec());
                }
                if indexes {
                    self.typed_names(value, &mut keys)?;
                }
                let properties: Vec<(u32, u8)> = self.shapes.properties(rec.shape);
                let listed = properties
                    .iter()
                    .filter(|&&(atom, flags)| {
                        (all || flags & shape::ENUMERABLE != 0) && !self.is_symbol_atom(atom)
                    })
                    .map(|&(atom, _)| atom);
                let mut buf = Vec::new();
                for (atom, _) in self.key_order(pool, listed) {
                    let name = self.atoms.name(pool, atom);
                    if !indexes && index_name(name).is_some() {
                        continue;
                    }
                    buf.clear();
                    buf.extend_from_slice(name);
                    keys.push(self.alloc_str(&buf)?);
                }
            }
            V::Str(s) => {
                let len = if indexes { units(pool, self, s).len() } else { 0 };
                for i in 0..len {
                    keys.push(self.index_string(i)?);
                }
                if all {
                    keys.push(self.alloc_bytes(b"length")?);
                }
            }
            V::Array(index) => {
                let rec = self.array(index)?;
                let len = if indexes { rec.len } else { 0 };
                let start = rec.start;
                let props = rec.props;
                let index_props = rec.flags & INDEX_PROPS != 0;
                // The indexes there, in order: the element's slot is a hole.
                let mut described = Vec::new();
                if indexes && index_props && props != NO_OBJECT {
                    let shape = self.object(props)?.shape;
                    for &(atom, flags) in &self.shapes.properties(shape) {
                        if !all && flags & shape::ENUMERABLE == 0 {
                            continue;
                        }
                        if let Some(i) = index_name(self.atoms.name(pool, atom)) {
                            described.push(i);
                        }
                    }
                }
                if indexes && rec.flags & SPARSE != 0 {
                    described.extend(self.held_items(index).into_iter().map(|(i, _)| i));
                }
                described.sort_unstable();
                let mut at = 0;
                for i in 0..len {
                    if at < described.len() && described[at] == i {
                        at += 1;
                    } else if self.slots.data[(start + i) as usize] == Val::HOLE {
                        continue;
                    }
                    keys.push(self.index_string(i as usize)?);
                }
                for &i in &described[at..] {
                    keys.push(self.index_string(i as usize)?);
                }
                if all {
                    keys.push(self.alloc_bytes(b"length")?);
                }
                if props != NO_OBJECT {
                    let named = self.own_names(pool, Val::object(props), which)?;
                    if index_props {
                        for name in named {
                            if index_name(&self.to_units(pool, name)?).is_none() {
                                keys.push(name);
                            }
                        }
                    } else {
                        keys.extend(named);
                    }
                }
            }
            V::Undefined | V::Null => {
                return Err(RunError::Fault(Fault::NullishToObject));
            }
            _ => {}
        }
        Ok(keys)
    }

    /// The key array kept for an object of this structure, if its prototypes are as they
    /// were. No calls, for the threaded handler.
    #[inline(always)]
    pub(crate) fn for_in_keys_cached(&self, value: Val) -> Option<Val> {
        let rec = self.objects.get(value.as_object()?)?;
        if rec.is_proxy() || rec.is_host() || self.is_global_object(value) {
            return None;
        }
        let (chain, keys) = self.for_in_cache.get(rec.shape)?;
        self.chains.holds(chain).then_some(keys)
    }

    /// Keeps `keys` for `value`'s structure, when they are the structure's alone.
    fn keep_for_in_keys(&mut self, pool: Pool<'_>, value: Val, keys: Val) -> Result<(), RunError> {
        let Some((rec, _)) = self.listed(pool, value)? else {
            return Ok(());
        };
        if rec.is_host() || self.is_global_object(value) || self.chain_has_array(rec.shape) {
            return Ok(());
        }
        let chain = self.chain(rec.shape)?;
        if chain != Chain::NEVER {
            self.for_in_cache.put(rec.shape, chain, keys);
        }
        Ok(())
    }

    /// Whether `for...in` over `target` surely visits its current key still: nothing was
    /// deleted since the loop began, and it is not an array, whose length may have changed.
    #[inline(always)]
    pub(crate) fn for_in_still_fast(&self, target: Val, deletions: Val) -> bool {
        deletions.as_num() == Some(self.deletions as f64) && target.as_array().is_none()
    }

    /// Array of keys for `for (k in value)`: reuses `keys_array` directly when `value` is a
    /// non-proxy object or array whose prototypes are all plain objects with no enumerable keys.
    pub(crate) fn for_in_keys_array(&mut self, pool: Pool<'_>, value: Val) -> Result<Val, RunError> {
        if let Some(keys) = self.for_in_keys_cached(value) {
            return Ok(keys);
        }
        if matches!(value.unpack(), V::Object(_) | V::Array(_)) && self.proxy_id(value).is_none() {
            let mut current = self.prototype_of(pool, value)?;
            let mut empty_protos = true;
            loop {
                match current.unpack() {
                    V::Null | V::Undefined => break,
                    V::Object(_) => {
                        let Some((_, listing)) = self.listed(pool, current)? else {
                            empty_protos = false;
                            break;
                        };
                        if !listing.keys.is_empty() {
                            empty_protos = false;
                            break;
                        }
                        current = self.prototype_of(pool, current)?;
                    }
                    _ => {
                        empty_protos = false;
                        break;
                    }
                }
            }
            if empty_protos {
                let keys = self.keys_array(pool, value)?;
                self.keep_for_in_keys(pool, value, keys)?;
                return Ok(keys);
            }
        }
        let keys = self.for_in_keys(pool, value)?;
        self.new_array(keys.into_iter())
    }

    /// What `for (k in value)` visits: own enumerable keys, then each prototype's, in
    /// key order, without a name an object closer to `value` has (enumerable or not).
    pub(crate) fn for_in_keys(&mut self, pool: Pool<'_>, value: Val) -> Result<Vec<Val>, RunError> {
        if matches!(value.unpack(), V::Undefined | V::Null) {
            return Ok(Vec::new());
        }
        let mut keys = Vec::new();
        // Few prototypes have an enumerable property, so asking the closer objects about
        // those names is far less work than listing every name they have.
        let mut closer = Vec::new();
        let mut current = value;
        loop {
            // No user code has run yet. Restart in the prelude if any object
            // in the chain needs ownKeys or getPrototypeOf.
            if self.proxy_record(current).is_some() {
                self.pending = Some(Pending::setter(self.intrinsics[ENUMERATE_PROPERTIES], Val::UNDEFINED, value));
                return Err(RunError::Fault(Fault::AccessorCall));
            }
            for name in self.own_names(pool, current, Names::Enumerable)? {
                let mut hidden = false;
                if !closer.is_empty() {
                    let atom = self.key(pool, name)?;
                    for &object in &closer {
                        if self.own_flags(pool, object, atom)?.is_some() {
                            hidden = true;
                            break;
                        }
                    }
                }
                if !hidden {
                    keys.push(name);
                }
            }
            closer.push(current);
            current = self.prototype_of(pool, current)?;
            // A prototype may be a function: `Function.prototype` is one.
            if !matches!(current.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)) {
                break;
            }
        }
        Ok(keys)
    }

    /// Whether `for...in` over `value` still visits `name`, one of [Heap::for_in_keys]:
    /// not when it was deleted since, which only an array or a later delete can have done.
    pub(crate) fn for_in_still(&mut self, pool: Pool<'_>, value: Val, name: Val, deletions: f64) -> Result<bool, RunError> {
        if let (V::Array(index), V::Str(text)) = (value.unpack(), name.unpack()) {
            // Its indexes come first, so a name of digits is one.
            let text = units(pool, self, text);
            let digit = |unit: &u8| unit.checked_sub(b'0').filter(|&digit| digit < 10);
            let at = match text.view() {
                View::One(text) => text.iter().try_fold(0u32, |at, unit| at.checked_mul(10)?.checked_add(digit(unit)?.into())),
                View::Two(_) => None,
            };
            let rec = self.array(index)?;
            if let Some(at) = at && self.item_of(index, &rec, at).is_some() {
                return Ok(true);
            }
        } else if self.deletions as f64 == deletions {
            return Ok(true);
        }
        let atom = self.key(pool, name)?;
        let mut current = value;
        // What a primitive or a proxy has is as it was.
        while matches!(current.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)) && self.proxy_id(current).is_none() {
            if let Some(flags) = self.own_flags(pool, current, atom)? {
                return Ok(flags & shape::ENUMERABLE != 0);
            }
            current = self.prototype_of(pool, current)?;
        }
        Ok(!matches!(current.unpack(), V::Null | V::Undefined))
    }

    /// `atoms` in JavaScript's key order: integer-like names (array indices) first,
    /// ascending, then the rest as they come (insertion order). Each with its position
    /// in `atoms`.
    fn key_order(&self, pool: Pool<'_>, atoms: impl Iterator<Item = u32>) -> Vec<(u32, usize)> {
        let mut indices = Vec::new();
        let mut names = Vec::new();
        let mut symbols = Vec::new();
        for (at, atom) in atoms.enumerate() {
            if self.is_symbol_atom(atom) {
                symbols.push((atom, at));
                continue;
            }
            match index_name(self.atoms.name(pool, atom)) {
                Some(i) => indices.push((i, atom, at)),
                None => names.push((atom, at)),
            }
        }
        indices.sort_unstable_by_key(|&(i, ..)| i);
        indices.into_iter().map(|(_, atom, at)| (atom, at)).chain(names).chain(symbols).collect()
    }

    /// Takes the `prototype` that `class` syntax gives from class `class`.
    pub(crate) fn without_prototype(&mut self, class: Val) -> Result<(), RunError> {
        let index = class.as_object().ok_or(Fault::NotObject)?;
        self.reshape(index, true, |atom, flags| (atom != PROTOTYPE).then_some(flags))
    }

    /// Moves object `index` to the structure it would have with its properties' attributes
    /// as `change` gives them (`None`: without the property), from an extensible root or
    /// not. Slots keep their order; later ones shift down over dropped ones.
    fn reshape(
        &mut self,
        index: u32,
        extensible: bool,
        change: impl FnMut(u32, u8) -> Option<u8>,
    ) -> Result<(), RunError> {
        let rec = self.object(index)?;
        let proto = self.shapes.proto(rec.shape);
        self.reshape_onto(index, proto, extensible, change)
    }

    /// `reshape`, onto prototype `proto` (an object index, or `NO_PROTO`).
    fn reshape_onto(
        &mut self,
        index: u32,
        proto: u32,
        extensible: bool,
        mut change: impl FnMut(u32, u8) -> Option<u8>,
    ) -> Result<(), RunError> {
        let rec = self.object(index)?;
        let properties = self.shapes.properties(rec.shape);
        let mut shape = self.shapes.root_with(proto, extensible);
        let mut kept = 0;
        for (slot, &(atom, flags)) in properties.iter().enumerate() {
            let Some(flags) = change(atom, flags) else {
                continue;
            };
            shape = self.shapes.add_with(shape, atom, flags);
            let value = self.slots.data[rec.start as usize + slot];
            self.slots.data[(rec.start + kept) as usize] = value;
            kept += 1;
        }
        // Nothing may keep a dropped value alive.
        for slot in kept..properties.len() as u32 {
            self.slots.data[(rec.start + slot) as usize] = Val::UNDEFINED;
        }
        self.restructure(index, shape);
        Ok(())
    }

    /// The attributes of `target`'s own property `atom` (`shape::WRITABLE` and the rest),
    /// or `None` when it has no such property.
    pub(crate) fn own_flags(&mut self, pool: Pool<'_>, target: Val, atom: u32) -> Result<Option<u8>, RunError> {
        let target = self.descriptor_target(pool, target)?;
        Ok(match target.unpack() {
            V::Object(index) => {
                // A typed array's indexes are own data properties, not stored on the shape.
                if let Some(n) = self.typed_index(pool, target, atom) {
                    return Ok(self.typed_has(target, n).then_some(shape::WRITABLE | shape::ENUMERABLE | shape::CONFIGURABLE));
                }
                let rec = self.object(index)?;
                self.shapes.property(rec.shape, atom).map(|(_, flags)| flags)
            }
            V::Array(index) => {
                let rec = self.array(index)?;
                let frozen = rec.flags & FROZEN != 0;
                if atom == LENGTH {
                    Some(if rec.flags & (FROZEN | LENGTH_FIXED) != 0 { 0 } else { shape::WRITABLE })
                } else if index_name(self.atoms.name(pool, atom)).is_some_and(|i| self.item_of(index, &rec, i).is_some()) {
                    let mut flags = shape::ENUMERABLE;
                    if !frozen {
                        flags |= shape::WRITABLE;
                    }
                    if rec.flags & (SEALED | FROZEN) == 0 {
                        flags |= shape::CONFIGURABLE;
                    }
                    Some(flags)
                } else if rec.props != NO_OBJECT {
                    let props = self.object(rec.props)?;
                    self.shapes.property(props.shape, atom).map(|(_, flags)| flags)
                } else {
                    None
                }
            }
            V::Str(s) => {
                let len = units(pool, self, s).len() as u32;
                if atom == LENGTH {
                    Some(0)
                } else if index_name(self.atoms.name(pool, atom)).is_some_and(|i| i < len) {
                    Some(shape::ENUMERABLE)
                } else {
                    None
                }
            }
            _ => None,
        })
    }

    /// Index `atom` of array `array` when it is among its properties (see [INDEX_PROPS]):
    /// its value, or `[getter, setter]`, and its attributes.
    #[inline]
    fn index_prop(&mut self, array: u32, atom: u32) -> Option<(Val, u8)> {
        let rec = self.arrays.get(array)?;
        if rec.flags & INDEX_PROPS == 0 {
            return None;
        }
        let props = self.objects.get(rec.props)?;
        let (start, shape) = (props.start, props.shape);
        let (slot, flags) = self.shapes.property(shape, atom)?;
        Some((*self.slots.data.get((start + slot) as usize)?, flags))
    }

    /// Writes such an index, which holds `held`.
    fn set_index_prop(&mut self, array: u32, atom: u32, held: Val, flags: u8, target: Val, value: Val) -> Result<Ic, RunError> {
        if flags & shape::ACCESSOR != 0 {
            return self.setter(held, target, value);
        }
        if flags & shape::WRITABLE == 0 {
            return Err(RunError::Fault(Fault::ReadOnly));
        }
        let props = self.object(self.array(array)?.props)?;
        if let Some((slot, _)) = self.shapes.property(props.shape, atom) {
            self.slots.data[(props.start + slot) as usize] = value;
        }
        Ok(Ic::EMPTY)
    }

    /// Sets `length`, as ArraySetLength does: from the end, up to an index that cannot be
    /// deleted.
    fn resize(&mut self, pool: Pool<'_>, index: u32, len: u32) -> Result<(), RunError> {
        let rec = self.array(index)?;
        if rec.flags & SEALED == 0 && !self.describes(index, &rec) || len >= self.len_of(index, &rec) {
            return self.stretch(index, len, sparse::LONG);
        }
        let mut dropped = Vec::new();
        let mut end = len;
        if rec.flags & SEALED != 0
            && let Some(last) = self.last_held(index)
        {
            end = end.max(last + 1);
        }
        let shape = match rec.props {
            NO_OBJECT => shape::ROOT,
            props => self.object(props)?.shape,
        };
        for &(atom, flags) in &self.shapes.properties(shape) {
            let Some(i) = index_name(self.atoms.name(pool, atom)).filter(|&i| i >= len) else {
                continue;
            };
            dropped.push((i, atom));
            if flags & shape::CONFIGURABLE == 0 {
                end = end.max(i + 1);
            }
        }
        for (_, atom) in dropped.into_iter().filter(|&(i, _)| i >= end) {
            let key = self.atom_to_val(pool, atom)?;
            self.delete(pool, Val::object(rec.props), key)?;
        }
        self.set_len(index, end)?;
        if end > len { Err(RunError::Fault(Fault::Undeletable)) } else { Ok(()) }
    }

    /// Whether array `value` cannot grow only because its `length` is read-only.
    pub(crate) fn length_is_fixed(&self, value: Val) -> bool {
        value.as_array().and_then(|index| self.arrays.get(index)).is_some_and(|rec| rec.flags & (LENGTH_FIXED | NOT_EXTENSIBLE) == LENGTH_FIXED)
    }

    /// Whether the VM's own array methods may run on `value`: they take a hole for a missing
    /// element, and `length` for writable.
    pub(crate) fn array_is_direct(&self, value: Val) -> bool {
        !self.proto_indices
            && value.as_array().and_then(|index| self.arrays.get(index)).is_some_and(|rec| rec.flags & (INDEX_PROPS | LENGTH_FIXED) == 0)
    }

    /// Index `i` is among the properties now: the element slot is a hole.
    fn hide_index_element(&mut self, array: u32, i: u32) -> Result<(), RunError> {
        self.put_held(array, i, Val::HOLE);
        self.describe(array);
        Ok(())
    }

    /// A getter or setter on array index `atom`. It is stored on the array's property
    /// object; the element slot is a hole. Past the end, `length` grows, as in
    /// `Array` [[DefineOwnProperty]].
    fn define_index_accessor(
        &mut self,
        pool: Pool<'_>,
        array: u32,
        atom: u32,
        getter: Val,
        setter: Val,
        which: u8,
        flags: u8,
    ) -> Result<(), RunError> {
        let Some(i) = index_name(self.atoms.name(pool, atom)) else {
            unreachable!("only an index name");
        };
        if self.index_prop(array, atom).is_some() {
            let props = Val::object(self.array(array)?.props);
            return self.define_accessor(pool, props, atom, getter, setter, which, flags);
        }
        let rec = self.array(array)?;
        let occupied = self.item_of(array, &rec, i).is_some();
        if occupied && rec.flags & (SEALED | FROZEN) != 0 {
            return Err(RunError::Fault(Fault::NotConfigurable));
        }
        self.describe_element(pool, array, i, occupied, |heap, props| {
            heap.define_accessor(pool, props, atom, getter, setter, which, flags)
        })
    }

    /// Moves index `i` of array `array` among its properties, where `define` defines it.
    fn describe_element(
        &mut self,
        pool: Pool<'_>,
        array: u32,
        i: u32,
        occupied: bool,
        define: impl FnOnce(&mut Self, Val) -> Result<(), RunError>,
    ) -> Result<(), RunError> {
        let rec = self.array(array)?;
        if (!occupied && rec.flags & NOT_EXTENSIBLE != 0) || (rec.flags & LENGTH_FIXED != 0 && i >= self.len_of(array, &rec)) {
            return Err(RunError::Fault(Fault::NotExtensible));
        }
        let props = self.array_props(pool, array)?;
        // Replacing an existing element is not a new property. `props` may already
        // be non-extensible because the array is; open it for this one add.
        let extensible = self.shapes.extensible(self.object(props)?.shape);
        if !extensible {
            self.reshape(props, true, |_, now| Some(now))?;
        }
        let defined = define(self, Val::object(props));
        if !extensible {
            self.restrict(pool, Val::object(props), 1)?;
        }
        defined?;
        if i >= self.array_len(array) {
            self.stretch(array, i + 1, sparse::GAP)?;
        }
        self.hide_index_element(array, i)
    }

    /// `Object.defineProperty(array, i, { value, ...flags })`.
    fn define_element(&mut self, pool: Pool<'_>, array: u32, atom: u32, i: u32, value: Val, flags: u8) -> Result<(), RunError> {
        let rec = self.array(array)?;
        if self.index_prop(array, atom).is_some() {
            let props = Val::object(rec.props);
            self.define(pool, props, atom, value, flags)?;
            if flags == shape::DATA {
                // An ordinary element again.
                let key = self.atom_to_val(pool, atom)?;
                self.delete(pool, props, key)?;
                self.put_held(array, i, value);
            }
            return Ok(());
        }
        let held = self.item_of(array, &rec, i);
        if let Some(held) = held
            && rec.flags & (SEALED | FROZEN) != 0
        {
            let old = shape::ENUMERABLE | if rec.flags & FROZEN != 0 { 0 } else { shape::WRITABLE };
            if !self.redefines(pool, old, held, flags, value) {
                return Err(RunError::Fault(Fault::NotConfigurable));
            }
            if flags == old {
                self.put_held(array, i, value);
                return Ok(());
            }
        } else if flags == shape::DATA {
            return self.set_element(array, i, value);
        }
        self.describe_element(pool, array, i, held.is_some(), |heap, props| heap.define(pool, props, atom, value, flags))
    }

    /// `Object.defineProperty(array, "length", { value, ...flags })`.
    fn define_length(&mut self, pool: Pool<'_>, array: u32, value: Val, flags: u8) -> Result<(), RunError> {
        let len = array_length(value)?;
        let rec = self.array(array)?;
        let now = self.len_of(array, &rec);
        let fixed = rec.flags & (FROZEN | LENGTH_FIXED) != 0;
        if flags & (shape::ENUMERABLE | shape::CONFIGURABLE) != 0
            || (fixed && (len != now || flags & shape::WRITABLE != 0))
        {
            return Err(RunError::Fault(Fault::NotConfigurable));
        }
        let resized = if len == now { Ok(()) } else { self.resize(pool, array, len) };
        if flags & shape::WRITABLE == 0 {
            self.arrays.items[array as usize].flags |= LENGTH_FIXED;
        }
        resized
    }

    /// Whether a data property that is not configurable, with attributes `old` and value
    /// `held`, may become `flags` and `value`.
    fn redefines(&self, pool: Pool<'_>, old: u8, held: Val, flags: u8, value: Val) -> bool {
        flags & !shape::WRITABLE == old & !shape::WRITABLE
            && (old & shape::WRITABLE != 0 || (flags & shape::WRITABLE == 0 && self.same_value(pool, held, value)))
    }

    /// `Object.defineProperty(target, atom, { value, ...flags })` for a data property: a
    /// new one, or a change to one that is configurable (or only made read-only, or
    /// written while writable), as JavaScript allows.
    pub(crate) fn define(&mut self, pool: Pool<'_>, target: Val, atom: u32, value: Val, flags: u8) -> Result<(), RunError> {
        // Only a class field's: the prelude asks a proxy, and writes a typed array, itself.
        if flags == shape::DATA && (self.proxy_id(target).is_some() || self.typed_index(pool, target, atom).is_some()) {
            let prop = self.atom_to_val(pool, atom)?;
            self.pending = Some(Pending::call(self.intrinsics[PROXY_DEFINE], target, &[prop, value]));
            return Err(RunError::Fault(Fault::AccessorCall));
        }
        let target = self.descriptor_target(pool, target)?;
        let redefine = || RunError::Fault(Fault::NotConfigurable);
        match target.unpack() {
            V::Object(index) => {
                let rec = self.object(index)?;
                let Some((slot, old)) = self.shapes.property(rec.shape, atom) else {
                    self.add_own(pool, index, atom, value, flags)?;
                    return Ok(());
                };
                if old & (shape::CONFIGURABLE | shape::ACCESSOR) == shape::ACCESSOR {
                    return Err(redefine());
                }
                if old & shape::CONFIGURABLE == 0
                    && !self.redefines(pool, old, self.slots.data[(rec.start + slot) as usize], flags, value)
                {
                    return Err(redefine());
                }
                let value = if atom == LENGTH && target == self.intrinsics[ARRAY_PROTO] {
                    self.prototype_length(pool, index, slot, value)?
                } else {
                    value
                };
                self.slots.data[(rec.start + slot) as usize] = value;
                if flags != old {
                    let extensible = self.shapes.extensible(rec.shape);
                    self.reshape(index, extensible, |name, now| Some(if name == atom { flags } else { now }))?;
                }
                // A mapped argument made read-only keeps its value but is no longer the
                // parameter.
                if flags & shape::WRITABLE == 0 {
                    self.unmap_argument(pool, index, atom)?;
                }
                Ok(())
            }
            V::Array(index) if atom == LENGTH => self.define_length(pool, index, value, flags),
            V::Array(index) => match index_name(self.atoms.name(pool, atom)) {
                Some(i) => self.define_element(pool, index, atom, i, value, flags),
                None => {
                    let props = self.array_props(pool, index)?;
                    self.define(pool, Val::object(props), atom, value, flags)
                }
            },
            _ => Err(RunError::Fault(Fault::DefineOnPrimitive)),
        }
    }

    /// SameValue: `===`, but NaN is itself and 0 is not -0.
    fn same_value(&self, pool: Pool<'_>, a: Val, b: Val) -> bool {
        match (a.as_num(), b.as_num()) {
            (Some(x), Some(y)) => (x.is_nan() && y.is_nan()) || x.to_bits() == y.to_bits(),
            _ => crate::value::strict_eq(pool, self, a, b),
        }
    }

    /// Defines accessor property `atom` on object `target`: its getter and/or setter
    /// (`which`: 1 the getter, 2 the setter, 3 both; an existing accessor keeps the other)
    /// with attributes `flags` (enumerable, configurable).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn define_accessor(
        &mut self,
        pool: Pool<'_>,
        target: Val,
        atom: u32,
        getter: Val,
        setter: Val,
        which: u8,
        flags: u8,
    ) -> Result<(), RunError> {
        let target = self.descriptor_target(pool, target)?;
        if let V::Array(array) = target.unpack() && atom != LENGTH {
            if index_name(self.atoms.name(pool, atom)).is_some() {
                return self.define_index_accessor(pool, array, atom, getter, setter, which, flags);
            }
            let props = self.array_props(pool, array)?;
            return self.define_accessor(pool, Val::object(props), atom, getter, setter, which, flags);
        }
        let V::Object(index) = target.unpack() else {
            return Err(RunError::Fault(Fault::DefineOnPrimitive));
        };
        let flags = (flags & (shape::ENUMERABLE | shape::CONFIGURABLE | shape::EXPORT)) | shape::ACCESSOR;
        let rec = self.object(index)?;
        let existing = self.shapes.property(rec.shape, atom);
        let (mut get, mut set) = (Val::UNDEFINED, Val::UNDEFINED);
        if let Some((slot, old)) = existing {
            if old & shape::ACCESSOR != 0
                && let V::Array(pair) = self.slots.data[(rec.start + slot) as usize].unpack()
            {
                let elements = self.elements(pair);
                get = elements.first().copied().unwrap_or(Val::UNDEFINED);
                set = elements.get(1).copied().unwrap_or(Val::UNDEFINED);
            }
            if old & shape::CONFIGURABLE == 0 {
                // Only to what it is already.
                let same = old == flags && (which & 1 == 0 || getter == get) && (which & 2 == 0 || setter == set);
                return if same { Ok(()) } else { Err(RunError::Fault(Fault::NotConfigurable)) };
            }
            // A mapped argument that becomes an accessor is no longer the parameter.
            self.unmap_argument(pool, index, atom)?;
        }
        if which & 1 != 0 {
            get = getter;
        }
        if which & 2 != 0 {
            set = setter;
        }
        let pair = self.new_array([get, set].into_iter())?;
        match existing {
            None => self.add_own(pool, index, atom, pair, flags).map(drop),
            Some((slot, _)) => {
                let rec = self.object(index)?;
                self.slots.data[(rec.start + slot) as usize] = pair;
                let extensible = self.shapes.extensible(rec.shape);
                self.reshape(index, extensible, |name, now| Some(if name == atom { flags } else { now }))
            }
        }
    }

    /// The getter and setter of `target`'s own accessor property `atom`, as an array, or
    /// `undefined`.
    pub(crate) fn accessor_pair(&mut self, pool: Pool<'_>, target: Val, atom: u32) -> Result<Val, RunError> {
        let target = self.descriptor_target(pool, target)?;
        if let V::Array(array) = target.unpack() {
            let props = self.array(array)?.props;
            if props == NO_OBJECT {
                return Ok(Val::UNDEFINED);
            }
            return self.accessor_pair(pool, Val::object(props), atom);
        }
        let V::Object(index) = target.unpack() else {
            return Ok(Val::UNDEFINED);
        };
        let rec = self.object(index)?;
        match self.shapes.property(rec.shape, atom) {
            Some((slot, flags)) if flags & shape::ACCESSOR != 0 => {
                let pair = self.slots.data[(rec.start + slot) as usize];
                let copy: Vec<Val> = match pair.unpack() {
                    V::Array(pair) => self.elements(pair).to_vec(),
                    _ => Vec::new(),
                };
                self.new_array(copy.into_iter())
            }
            _ => Ok(Val::UNDEFINED),
        }
    }

    /// The getter of own accessor property `atom` of `target`, or `undefined`.
    pub(crate) fn getter_of(&mut self, target: Val, atom: u32) -> Result<Val, RunError> {
        let V::Object(index) = target.unpack() else {
            return Ok(Val::UNDEFINED);
        };
        let rec = self.object(index)?;
        Ok(match self.shapes.property(rec.shape, atom) {
            Some((slot, flags)) if flags & shape::ACCESSOR != 0 => match self.slots.data[(rec.start + slot) as usize].unpack() {
                V::Array(pair) => self.elements(pair).first().copied().unwrap_or(Val::UNDEFINED),
                _ => Val::UNDEFINED,
            },
            _ => Val::UNDEFINED,
        })
    }

    /// `value` in a message about a class or its prototype. V8 shows a function's source;
    /// Vela has no source text for functions.
    fn shown(&mut self, pool: Pool<'_>, value: Val) -> String {
        let text = match value.unpack() {
            V::Symbol(_) if self.symbol_description(value) == Val::UNDEFINED => return "Symbol()".into(),
            V::Symbol(_) => return format!("Symbol({})", self.private_name(pool, value)),
            V::Fn(_) | V::Closure(_) => return "function".into(),
            V::Object(_) | V::Array(_) => return "[object Object]".into(),
            _ => self.to_units(pool, value),
        };
        text.map(|units| String::from_utf16_lossy(&units)).unwrap_or_default()
    }

    /// `class extends parent`: the object the new prototype inherits from, `null` for
    /// `extends null`; a `TypeError` when `parent` is not a constructor or its
    /// `prototype` is neither an object nor `null`.
    pub(crate) fn class_heritage(&mut self, pool: Pool<'_>, parent: Val) -> Result<Val, RunError> {
        if parent == Val::NULL {
            return Ok(Val::NULL);
        }
        let callable = match parent.unpack() {
            V::Fn(_) | V::Closure(_) => self.constructible(pool, parent),
            V::Object(_) => self.constructor(parent).is_some(),
            _ => false,
        };
        if !callable {
            let shown = self.shown(pool, parent);
            return Err(RunError::Detailed {
                fault: Fault::NotConstructor,
                message: format!("Class extends value {shown} is not a constructor or null"),
            });
        }
        let holder = self.as_object(pool, parent)?;
        let proto = self.get(pool, holder, PROTOTYPE)?;
        match proto.unpack() {
            V::Null => Ok(proto),
            V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_) => self.prototype_object(pool, proto),
            _ => {
                let shown = self.shown(pool, proto);
                Err(RunError::Detailed {
                    fault: Fault::NotConstructor,
                    message: format!("Class extends value does not have valid prototype property {shown}"),
                })
            }
        }
    }

    /// The object holding `target`'s own properties, for a private member: the object
    /// itself, a function's or an array's property object (made when `create`).
    fn private_holder(&mut self, pool: Pool<'_>, target: Val, create: bool) -> Result<Option<u32>, RunError> {
        let target = match target.unpack() {
            V::Fn(_) | V::Closure(_) => self.as_object(pool, target)?,
            _ => target,
        };
        Ok(match target.unpack() {
            V::Object(index) => Some(index),
            V::Array(index) if create => Some(self.array_props(pool, index)?),
            V::Array(index) => Some(self.array(index)?.props).filter(|&props| props != NO_OBJECT),
            _ => None,
        })
    }

    /// The description of symbol `name` (`#x` for a private one), for error messages.
    fn private_name(&mut self, pool: Pool<'_>, name: Val) -> String {
        self.private_label(pool, name).0
    }

    /// The name of a private member, and what has it when that is a method or an accessor:
    /// `class A`, or `an instance of class A`. The compiler writes both in the description.
    fn private_label(&mut self, pool: Pool<'_>, name: Val) -> (String, Option<String>) {
        let description = self.symbol_description(name);
        let text = self.to_units(pool, description).map(|units| String::from_utf16_lossy(&units)).unwrap_or_default();
        match text.split_once('\0') {
            Some((name, owner)) => (name.into(), Some(owner.into())),
            None => (text, None),
        }
    }

    /// The error of `target.#x` where `target` does not have it: V8 checks the brand of the
    /// class for a method or an accessor, and reports that check.
    fn private_missing(&mut self, pool: Pool<'_>, target: Val, name: Val, write: bool) -> RunError {
        let (name, owner) = self.private_label(pool, name);
        Self::private_error(match (owner, nullish(target)) {
            (Some(owner), None) => format!("Receiver must be {owner}"),
            (Some(owner), Some(target)) => match owner.strip_prefix("an instance of class ") {
                Some(class) => format!("Cannot read properties of {target} (reading '{class}')"),
                None => format!("Receiver must be {owner}"),
            },
            (None, Some(target)) if write => format!("Cannot set properties of {target} (setting '{name}')"),
            (None, Some(target)) => format!("Cannot read properties of {target} (reading '{name}')"),
            (None, None) if write => format!("Cannot write private member {name} to an object whose class did not declare it"),
            (None, None) => format!("Cannot read private member {name} from an object whose class did not declare it"),
        })
    }

    /// A `TypeError` about a private member.
    fn private_error(message: String) -> RunError {
        RunError::Detailed {
            fault: Fault::PrivateMember,
            message,
        }
    }

    /// Where object `target` has private member `name`, or would add it (`holder` is then
    /// `ABSENT`), if an access of its structure met it lately. In the cache all sites share:
    /// nothing else asks it for a private name. Another symbol's own property is found the
    /// same way. No calls.
    #[inline(always)]
    fn private_ic(&self, target: Val, name: Val) -> Option<Ic> {
        let V::Symbol(id) = name.unpack() else { return None };
        self.shared.get(self.objects.get(target.as_object()?)?.shape, self.symbols.get(id as usize)?.1)
    }

    /// `target.#x` of a field or a method, or `target[symbol]` of an own data property, if
    /// the cache all sites share has it.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn symbol_cached(&self, target: Val, name: Val) -> Option<Val> {
        self.own_cached(target, self.private_ic(target, name)?)
    }

    /// `target.#x = value` of a field, if `private_ic` has it; with `add`, the field added.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn private_put_cached(&mut self, target: Val, name: Val, value: Val, add: bool) -> Option<()> {
        let ic = self.private_ic(target, name)?;
        if (ic.holder == cache::ABSENT) != add {
            return None;
        }
        self.set_cached(target, ic, value)
    }

    /// `target`'s own private member `name`: its slot in the holder and its attributes.
    fn private_own(&mut self, pool: Pool<'_>, target: Val, name: Val) -> Result<Option<(u32, u32, u8)>, RunError> {
        let atom = self.key(pool, name)?;
        let Some(holder) = self.private_holder(pool, target, false)? else {
            return Ok(None);
        };
        let shape = self.object(holder)?.shape;
        let Some((slot, flags)) = self.shapes.property(shape, atom) else {
            return Ok(None);
        };
        let mut ic = Ic::existing(shape, slot);
        if flags & shape::ACCESSOR != 0 {
            ic.shape |= cache::GETTER;
        } else if flags & shape::WRITABLE == 0 {
            // A method: `set_cached` takes it for an add whose chain does not hold.
            ic.next = u32::MAX;
            ic.chain = Chain::NEVER;
        }
        self.shared.put(shape, atom, ic);
        Ok(Some((holder, slot, flags)))
    }

    /// `target.#x` (`name` its private symbol): a field's value, a method, or what a
    /// getter returns; a `TypeError` when `target` does not have it.
    pub(crate) fn private_get(&mut self, pool: Pool<'_>, target: Val, name: Val) -> Result<Val, RunError> {
        let Some((holder, slot, flags)) = self.private_own(pool, target, name)? else {
            return Err(self.private_missing(pool, target, name, false));
        };
        let value = self.slots.data[(self.object(holder)?.start + slot) as usize];
        if flags & shape::ACCESSOR == 0 {
            return Ok(value);
        }
        let has_getter = matches!(value.unpack(), V::Array(pair) if self.elements(pair).first().is_some_and(|&g| g != Val::UNDEFINED));
        if !has_getter {
            let name = self.private_name(pool, name);
            return Err(Self::private_error(format!("'{name}' was defined without a getter")));
        }
        self.getter(value, target)
    }

    /// `target.#x = value`: a field written (frozen or not), a setter called; a
    /// `TypeError` for a method, an accessor without a setter, or a member `target` lacks.
    pub(crate) fn private_set(&mut self, pool: Pool<'_>, target: Val, name: Val, value: Val) -> Result<(), RunError> {
        let Some((holder, slot, flags)) = self.private_own(pool, target, name)? else {
            return Err(self.private_missing(pool, target, name, true));
        };
        let at = (self.object(holder)?.start + slot) as usize;
        if flags & shape::ACCESSOR != 0 {
            let pair = self.slots.data[at];
            let has_setter = matches!(pair.unpack(), V::Array(p) if self.elements(p).get(1).is_some_and(|&s| s != Val::UNDEFINED));
            if !has_setter {
                let name = self.private_name(pool, name);
                return Err(Self::private_error(format!("'{name}' was defined without a setter")));
            }
            return self.setter(pair, target, value).map(drop);
        }
        if flags & shape::WRITABLE == 0 {
            let name = self.private_name(pool, name);
            return Err(Self::private_error(format!("Private method '{name}' is not writable")));
        }
        self.slots.data[at] = value;
        Ok(())
    }

    /// Adds private member `name` to `target` (a field, writable; a method, not), whether
    /// or not `target` is extensible; a `TypeError` when it has it already.
    pub(crate) fn private_add(&mut self, pool: Pool<'_>, target: Val, name: Val, value: Val, method: bool) -> Result<(), RunError> {
        let holder = self.private_new(pool, target, name)?;
        let atom = self.key(pool, name)?;
        let flags = if method { 0 } else { shape::WRITABLE };
        self.add_private_property(holder, atom, value, flags)
    }

    /// Adds private accessor `name` (its getter and setter, either `undefined`).
    pub(crate) fn private_add_accessor(&mut self, pool: Pool<'_>, target: Val, name: Val, getter: Val, setter: Val) -> Result<(), RunError> {
        let holder = self.private_new(pool, target, name)?;
        let atom = self.key(pool, name)?;
        let pair = self.new_array([getter, setter].into_iter())?;
        self.add_private_property(holder, atom, pair, shape::ACCESSOR)
    }

    /// The holder a new private member of `target` goes in: a `TypeError` when it has
    /// that member already, or is not an object.
    fn private_new(&mut self, pool: Pool<'_>, target: Val, name: Val) -> Result<u32, RunError> {
        if self.private_own(pool, target, name)?.is_some() {
            let name = self.private_name(pool, name);
            return Err(Self::private_error(format!("Cannot initialize {name} twice on the same object")));
        }
        match self.private_holder(pool, target, true)? {
            Some(holder) => Ok(holder),
            None => Err(Self::private_error("Cannot define a private member on a primitive".into())),
        }
    }

    /// Adds a property even to a non-extensible object: private members are not
    /// properties JavaScript can see, so `preventExtensions` does not stop them.
    fn add_private_property(&mut self, holder: u32, atom: u32, value: Val, flags: u8) -> Result<(), RunError> {
        let rec = self.object(holder)?;
        let extensible = self.shapes.extensible(rec.shape);
        if !extensible {
            self.reshape(holder, true, |_, flags| Some(flags))?;
        }
        let ic = self.add_property(holder, atom, value, flags)?;
        if !extensible {
            self.reshape(holder, false, |_, flags| Some(flags))?;
        } else if flags == shape::WRITABLE {
            // No prototype has a say in a private field.
            self.shared.put(ic.shape, atom, Ic { holder: cache::ABSENT, chain: Chain::ALWAYS, ..ic });
        }
        Ok(())
    }

    /// `#x in target`: whether `target` has private member `name`; a `TypeError` when
    /// `target` is not an object.
    pub(crate) fn private_has(&mut self, pool: Pool<'_>, target: Val, name: Val) -> Result<bool, RunError> {
        if !matches!(target.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)) {
            let name = self.private_name(pool, name);
            let shown = match target.unpack() {
                V::Str(_) => format!("\"{}\"", String::from_utf16_lossy(&self.to_units(pool, target)?)),
                V::Symbol(_) => "Symbol()".to_string(),
                _ => String::from_utf16_lossy(&self.to_units(pool, target)?),
            };
            return Err(Self::private_error(format!("Cannot use 'in' operator to search for '{name}' in {shown}")));
        }
        Ok(self.private_own(pool, target, name)?.is_some())
    }

    /// `Object.preventExtensions` (level 1), `seal` (2) or `freeze` (3) on `target`.
    pub(crate) fn restrict(&mut self, pool: Pool<'_>, target: Val, level: u8) -> Result<(), RunError> {
        let target = self.as_object(pool, target)?;
        match target.unpack() {
            V::Object(index) => {
                if level == 3 {
                    self.unmap_arguments(pool, index)?;
                }
                // Freezing leaves accessors as they are, but not configurable; private
                // members as they are.
                let private = std::mem::take(&mut self.private_atoms);
                let done = self.reshape(index, false, |name, flags| {
                    if private.contains(&name) {
                        return Some(flags);
                    }
                    Some(match level {
                        1 => flags,
                        2 => flags & !shape::CONFIGURABLE,
                        _ if flags & shape::ACCESSOR != 0 => flags & !shape::CONFIGURABLE,
                        _ => flags & !(shape::CONFIGURABLE | shape::WRITABLE),
                    })
                });
                self.private_atoms = private;
                done
            }
            V::Array(index) => {
                let set = match level {
                    1 => NOT_EXTENSIBLE,
                    2 => NOT_EXTENSIBLE | SEALED,
                    _ => NOT_EXTENSIBLE | SEALED | FROZEN,
                };
                let props = self.array(index)?.props;
                self.arrays.items[index as usize].flags |= set;
                if props != NO_OBJECT {
                    self.restrict(pool, Val::object(props), level)?;
                }
                Ok(())
            }
            // Primitives are already all three.
            _ => Ok(()),
        }
    }

    /// `!Object.isExtensible` (level 1), `Object.isSealed` (2) or `Object.isFrozen` (3).
    pub(crate) fn restricted(&mut self, pool: Pool<'_>, target: Val, level: u8) -> Result<bool, RunError> {
        let target = self.as_object(pool, target)?;
        Ok(match target.unpack() {
            V::Object(index) => {
                let rec = self.object(index)?;
                let needs = match level {
                    1 => 0,
                    2 => shape::CONFIGURABLE,
                    _ => shape::CONFIGURABLE | shape::WRITABLE,
                };
                // A namespace object's exports count as writable, as JavaScript describes them.
                let effective = |flags: u8| {
                    if flags & shape::EXPORT != 0 { flags | shape::WRITABLE } else { flags }
                };
                !self.shapes.extensible(rec.shape)
                    && self
                        .shapes
                        .properties(rec.shape)
                        .iter()
                        .all(|&(name, flags)| self.private_atoms.contains(&name) || effective(flags) & needs == 0)
            }
            V::Array(index) => {
                let rec = self.array(index)?;
                let bit = match level {
                    1 => NOT_EXTENSIBLE,
                    2 => SEALED,
                    _ => FROZEN,
                };
                // Without elements of its own only the properties count: V8 leaves `length` out.
                let elements = rec.flags & bit != 0
                    || (rec.flags & NOT_EXTENSIBLE != 0
                        && self.last_held(index).is_none());
                let props = rec.props;
                if props == NO_OBJECT || !elements || level == 1 {
                    elements
                } else {
                    self.restricted(pool, Val::object(props), level)?
                }
            }
            _ => true,
        })
    }

    /// `Math.random`.
    pub(crate) fn random(&mut self) -> f64 {
        self.random.next()
    }

    /// Copies the enumerable own properties of object `src` onto `target`, in order. False when
    /// JavaScript may run or an error come of it, or `src` keeps some elsewhere (a getter, a
    /// proxy, a typed array, a setter of the target): the caller then does all of them in
    /// JavaScript, for which those copied by then, plain data, make no difference.
    #[inline(always)]
    pub(crate) fn copy_data(&mut self, pool: Pool<'_>, target: Val, src: Val, how: Copying<'_>) -> Result<bool, RunError> {
        let V::Object(from) = src.unpack() else { return Ok(false) };
        let (rec, plain) = match self.listed(pool, src)? {
            Some((rec, listing)) => (rec, listing.plain),
            None => (self.object(from)?, false),
        };
        if !plain && (rec.is_proxy() || self.typed_array(src).is_some()) {
            return Ok(false);
        }
        // A name of a module that has not run to its declaration: reading it throws.
        let start = rec.start as usize;
        if matches!(how, Copying::Set) && self.slots.data[start..start + self.shapes.len(rec.shape) as usize].contains(&Val::UNINIT) {
            return Ok(false);
        }
        let excluded = match how {
            Copying::Define(excluded) => excluded,
            Copying::Set => &[],
        };
        if plain
            && let V::Object(index) = target.unpack()
            && self.fillable(index)?
            && (matches!(how, Copying::Define(_)) || self.fills_plainly(index, rec.shape)?)
        {
            self.copy_whole(index, rec, excluded)?;
            return Ok(true);
        }
        let properties = self.shapes.properties(rec.shape);
        let getter = shape::ACCESSOR | shape::ENUMERABLE;
        if !plain && properties.iter().any(|&(_, flags)| flags & getter == getter) {
            return Ok(false);
        }
        let order = if plain || properties.len() < 2 {
            properties.iter().enumerate().map(|(slot, &(atom, _))| (atom, slot)).collect()
        } else {
            self.key_order(pool, properties.iter().map(|&(atom, _)| atom))
        };
        for (atom, slot) in order {
            if properties[slot].1 & shape::ENUMERABLE == 0 || excluded.contains(&atom) {
                continue;
            }
            let value = self.slots.data[self.object(from)?.start as usize + slot];
            match how {
                // An inherited setter (`__proto__`'s) does not run.
                Copying::Define(_) => self.define(pool, target, atom, value, shape::DATA)?,
                Copying::Set => {
                    if !self.set_plainly(pool, target, atom, value)? {
                        return Ok(false);
                    }
                }
            }
        }
        Ok(true)
    }

    /// Whether setting the properties of structure `from` on the empty object `index` only adds
    /// them.
    fn fills_plainly(&mut self, index: u32, from: u32) -> Result<bool, RunError> {
        let rec = self.object(index)?;
        if rec.is_host() {
            return Ok(false);
        }
        let proto = self.shapes.proto(rec.shape);
        if proto == NO_PROTO {
            return Ok(true);
        }
        if Val::object(proto) == self.intrinsics[OBJECT_PROTO] {
            // Which has no prototype itself: once none of them is there, none is while it keeps
            // its structure.
            let inherited = self.object(proto)?.shape;
            if self.shapes.listing(from).as_ref().is_some_and(|listing| listing.clear_of == inherited) {
                return Ok(true);
            }
            if self.shapes.properties(from).iter().all(|&(atom, _)| self.shapes.property(inherited, atom).is_none()) {
                if let Some(listing) = self.shapes.listing(from) {
                    listing.clear_of = inherited;
                }
                return Ok(true);
            }
        }
        for (atom, _) in self.shapes.properties(from) {
            if !self.adds_plainly(proto, atom)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether a set of `atom`, which the receiver lacks, only adds it: no setter, read-only
    /// property or proxy is among its prototypes, from `holder` (an object index, or `NO_PROTO`).
    fn adds_plainly(&mut self, mut holder: u32, atom: u32) -> Result<bool, RunError> {
        while holder != NO_PROTO {
            let proto = self.object(holder)?;
            if proto.is_proxy() || self.array_of_proto(holder).is_some() {
                return Ok(false);
            }
            if let Some((_, flags)) = self.shapes.property(proto.shape, atom) {
                return Ok(flags & (shape::ACCESSOR | shape::WRITABLE) == shape::WRITABLE);
            }
            holder = self.shapes.proto(proto.shape);
        }
        Ok(true)
    }

    /// `target[atom] = value` when that writes or adds a data property of an ordinary object, or
    /// a named one of an array. False, with nothing done, for any other.
    fn set_plainly(&mut self, pool: Pool<'_>, target: Val, atom: u32, value: Val) -> Result<bool, RunError> {
        let (own, extensible, proto) = match target.unpack() {
            V::Object(index) => {
                let rec = self.object(index)?;
                if rec.is_host() || rec.is_proxy() || target == self.intrinsics[ARRAY_PROTO] {
                    return Ok(false);
                }
                if self.set_shared(target, atom, value).is_some() {
                    return Ok(true);
                }
                // A parameter's.
                if index_name(self.atoms.name(pool, atom)).is_some() && self.arguments_map(index)?.is_some() {
                    return Ok(false);
                }
                (self.shapes.property(rec.shape, atom), self.shapes.extensible(rec.shape), self.shapes.proto(rec.shape))
            }
            V::Array(index) => {
                if atom == LENGTH || index_name(self.atoms.name(pool, atom)).is_some() {
                    return Ok(false);
                }
                let rec = self.array(index)?;
                let proto = match self.array_proto(index)?.unpack() {
                    V::Object(proto) => proto,
                    V::Null => NO_PROTO,
                    _ => return Ok(false),
                };
                if rec.props == NO_OBJECT {
                    (None, rec.flags & INTEGRITY == 0, proto)
                } else {
                    let shape = self.object(rec.props)?.shape;
                    (self.shapes.property(shape, atom), self.shapes.extensible(shape), proto)
                }
            }
            _ => return Ok(false),
        };
        let plain = match own {
            Some((_, flags)) => flags & (shape::ACCESSOR | shape::WRITABLE) == shape::WRITABLE,
            None => extensible && self.adds_plainly(proto, atom)?,
        };
        if plain {
            let ic = self.set(pool, target, atom, value)?;
            self.note_written(atom, ic);
        }
        Ok(plain)
    }

    /// Copies `src`'s own properties onto `target`, in order, except the atoms in
    /// `excluded`. Arrays and strings have index properties; other primitives none.
    pub(crate) fn copy_props(
        &mut self,
        pool: Pool<'_>,
        target: Val,
        src: Val,
        excluded: &[u32],
    ) -> Result<(), RunError> {
        let src = self.as_object(pool, src)?;
        if self.copy_data(pool, target, src, Copying::Define(excluded))? {
            return Ok(());
        }
        // Those with names beside the elements are the prelude's too.
        let mixed = match src.unpack() {
            V::Array(index) => self.array(index)?.props != NO_OBJECT,
            _ => self.typed_array(src).is_some(),
        };
        if mixed && self.intrinsics[COPY_PROPERTIES].is_function() {
            return Err(RunError::Fault(Fault::SpreadGetters));
        }
        let mut props = Vec::new();
        match src.unpack() {
            V::Object(index) => {
                return Err(RunError::Fault(if self.intrinsics[COPY_PROPERTIES].is_function() {
                    Fault::SpreadGetters
                } else if self.object(index)?.is_proxy() {
                    Fault::SpreadProxy
                } else {
                    Fault::SpreadGetter
                }));
            }
            V::Array(_) | V::Str(_) => {
                let values = match src.unpack() {
                    V::Array(index) => self.held_items(index),
                    _ => {
                        let mut values = Vec::new();
                        self.spread_values(pool, src, &mut values)?;
                        (0..).zip(values).collect()
                    }
                };
                for (i, value) in values {
                    let atom = self.key(pool, Val::count(i))?;
                    props.push((atom, value));
                }
            }
            _ => {}
        }
        // Defined, not set: an inherited setter (`__proto__`'s) does not run.
        for (atom, value) in props {
            if !excluded.contains(&atom) {
                self.define(pool, target, atom, value, 7)?;
            }
        }
        Ok(())
    }

    /// V8 consults the intrinsic Error's own data property at capture time.
    /// In particular a getter must not run in the middle of raising a fault.
    pub(crate) fn stack_limit(&mut self, pool: Pool<'_>) -> Option<usize> {
        let error = self.intrinsics[ErrorKind::Error as usize];
        let V::Object(index) = error.unpack() else { return Some(crate::TRACE_FRAMES) };
        let name = self.key(pool, self.intrinsics[STACK_LIMIT_KEY]).ok()?;
        let shape = self.objects.get(index)?.shape;
        let (slot, flags) = self.shapes.property(shape, name)?;
        if flags & shape::ACCESSOR != 0 {
            return None;
        }
        self.own_slot(error, shape, slot)?.as_num().map(|number| number as usize)
    }

    /// An instance of error class `kind` with `message`: what a `catch` receives for an
    /// error the VM raised. Before the prelude registered the classes, a plain object
    /// with `name` and `message`.
    pub(crate) fn error_value(
        &mut self,
        pool: Pool<'_>,
        kind: ErrorKind,
        message: &str,
    ) -> Result<Val, RunError> {
        let class = self.intrinsics[kind as usize];
        let object = if self.constructor(class).is_some() {
            let prototype = self.get(pool, class, PROTOTYPE)?;
            let object = self.new_object_proto(prototype)?;
            let frames = self.new_array(std::iter::empty())?;
            self.install_stack(pool, object, frames)?;
            let key = self.alloc_str(&"message".encode_utf16().collect::<Vec<_>>())?;
            let atom = self.key(pool, key)?;
            let message = self.alloc_str(&message.encode_utf16().collect::<Vec<_>>())?;
            self.define(pool, object, atom, message, shape::WRITABLE | shape::CONFIGURABLE)?;
            object
        } else {
            let object = self.new_object(2)?;
            self.set_named(pool, object, "name", kind.name())?;
            self.set_named(pool, object, "message", message)?;
            object
        };
        Ok(object)
    }

    /// Gives `object` the own `stack` accessor errors have, with `frames` (an array of
    /// interned frame record ids, or `undefined` when there is no stackTraceLimit) for the
    /// header to come before at the first read. False before the prelude registered it.
    pub(crate) fn install_stack(&mut self, pool: Pool<'_>, object: Val, frames: Val) -> Result<bool, RunError> {
        let getter = self.intrinsics[STACK_GETTER];
        if getter == Val::UNDEFINED {
            return Ok(false);
        }
        let setter = self.intrinsics[STACK_SETTER];
        let stack_value = self.intrinsics[STACK_VALUE];
        let stack_frames = self.intrinsics[STACK_FRAMES];
        let error_data = self.intrinsics[ERROR_DATA];
        if let V::Object(index) = object.unpack()
            && let Some(rec) = self.objects.get(index).copied()
            && !rec.is_proxy()
            && self.shapes.len(rec.shape) == 0
            && self.shapes.extensible(rec.shape)
        {
            let pair = self.new_array([getter, setter].into_iter())?;
            self.add_property(index, STACK, pair, shape::CONFIGURABLE | shape::ACCESSOR)?;
            let value_atom = self.key(pool, stack_value)?;
            self.add_property(index, value_atom, Val::UNDEFINED, shape::WRITABLE)?;
            let frames_atom = self.key(pool, stack_frames)?;
            self.add_property(index, frames_atom, frames, shape::WRITABLE)?;
            if error_data != Val::UNDEFINED {
                let data_atom = self.key(pool, error_data)?;
                self.add_property(index, data_atom, Val::TRUE, shape::WRITABLE)?;
            }
            return Ok(true);
        }
        self.define_accessor(pool, object, STACK, getter, setter, 3, shape::CONFIGURABLE)?;
        self.private_add(pool, object, stack_value, Val::UNDEFINED, false)?;
        self.private_add(pool, object, stack_frames, frames, false)?;
        if error_data != Val::UNDEFINED {
            self.private_add(pool, object, error_data, Val::TRUE, false)?;
        }
        Ok(true)
    }

    /// The same with an array of interned frame record ids.
    pub(crate) fn set_frame_ids(&mut self, pool: Pool<'_>, object: Val, frames: Val) -> Result<(), RunError> {
        let slot = self.intrinsics[STACK_FRAMES];
        if slot != Val::UNDEFINED && self.private_has(pool, object, slot)? {
            self.private_set(pool, object, slot, frames)?;
        }
        Ok(())
    }

    /// Sets the frames of an error `install_stack` set up; false for any other value.
    pub(crate) fn set_stack_frames(
        &mut self,
        pool: Pool<'_>,
        object: Val,
        frames: &[crate::StackFrame],
    ) -> Result<bool, RunError> {
        let slot = self.intrinsics[STACK_FRAMES];
        if slot == Val::UNDEFINED || !matches!(object.unpack(), V::Object(_)) || !self.private_has(pool, object, slot)? {
            return Ok(false);
        }
        let frames = if self.stack_limit(pool).is_some() {
            let ids: Vec<Val> = frames
                .iter()
                .map(|frame| Val::num(f64::from(self.frames.intern_frame(frame))))
                .collect();
            self.new_array(ids.into_iter())?
        } else {
            Val::UNDEFINED
        };
        self.private_set(pool, object, slot, frames)?;
        Ok(true)
    }

    /// Formats an array of interned frame record ids into `\n    at ...` lines.
    fn format_frame_ids(&self, index: u32) -> String {
        let mut out = String::new();
        for &id in self.elements(index) {
            if let Some(n) = id.as_num()
                && let Some(text) = self.frames.text(n as u32)
            {
                out.push_str("\n    at ");
                out.push_str(text);
            }
        }
        out
    }

    /// `formatFrames(ids)`: joins interned frame record ids into `\n    at ...` text.
    pub(crate) fn format_frames(&mut self, ids: Val) -> Result<Val, RunError> {
        let V::Array(index) = ids.unpack() else {
            return Ok(Val::str(crate::value::EMPTY));
        };
        let text = self.format_frame_ids(index);
        self.alloc_utf8(&text)
    }

    /// `frameParts(id)`: returns `[raw, typeName, functionName, methodName, fileName, line,
    /// column, isConstructor, isToplevel, isAsync, isEval, promiseIndex]` for one record id.
    pub(crate) fn frame_parts(&mut self, id: Val) -> Result<Val, RunError> {
        let Some(id) = id.as_num().map(|n| n as u32) else {
            return Ok(Val::UNDEFINED);
        };
        let Some((rec, text)) = self.frames.get(id) else {
            return Ok(Val::UNDEFINED);
        };
        let text = text.to_string();
        let type_name = rec.type_name.clone();
        let function_name = rec.function_name.clone();
        let method_name = rec.method_name.clone();
        let file = rec.file.clone();
        let line = rec.line;
        let column = rec.column;
        let is_constructor = rec.is_constructor;
        let is_toplevel = rec.is_toplevel;
        let is_async = rec.is_async;
        let is_eval = rec.is_eval;
        let opt_str = |heap: &mut Self, s: Option<&str>| -> Result<Val, RunError> {
            match s {
                Some(s) => heap.alloc_utf8(s),
                None => Ok(Val::NULL),
            }
        };
        let raw = self.alloc_utf8(&text)?;
        let ty = opt_str(self, type_name.as_deref())?;
        let fn_name = opt_str(self, function_name.as_deref().filter(|&name| name != "<module>"))?;
        let method = opt_str(self, method_name.as_deref())?;
        let (file_val, line_val, col_val, promise_idx) = if line > 0 {
            (
                self.alloc_utf8(&file)?,
                Val::num(f64::from(line)),
                Val::num(f64::from(column)),
                Val::NULL,
            )
        } else {
            let idx = file
                .strip_prefix("index ")
                .and_then(|s| s.parse::<u32>().ok())
                .map_or(Val::NULL, |n| Val::num(f64::from(n)));
            (Val::NULL, Val::NULL, Val::NULL, idx)
        };
        let items = [
            raw,
            ty,
            fn_name,
            method,
            file_val,
            line_val,
            col_val,
            Val::bool(is_constructor),
            Val::bool(is_toplevel),
            Val::bool(is_async),
            Val::bool(is_eval),
            promise_idx,
        ];
        self.new_array(items.into_iter())
    }

    /// An error's `stack` text without running its getter: the frames under a stand-in
    /// header while it was never read, else what it was read or set as.
    pub(crate) fn stack_text(&mut self, pool: Pool<'_>, object: Val) -> Result<Option<String>, RunError> {
        let slot = self.intrinsics[STACK_FRAMES];
        if slot != Val::UNDEFINED && matches!(object.unpack(), V::Object(_)) && self.private_has(pool, object, slot)? {
            let frames = self.private_get(pool, object, slot)?;
            if let V::Array(index) = frames.unpack() {
                return Ok(Some(format!("Error{}", self.format_frame_ids(index))));
            }
            let value = self.private_get(pool, object, self.intrinsics[STACK_VALUE])?;
            return Ok(match value.unpack() {
                V::Str(s) => Some(units(pool, self, s).lossy()),
                _ => None,
            });
        }
        match self.named_text(pool, object, "stack") {
            Ok(text) => Ok(text),
            // A getter of its own: not run here.
            Err(_) => {
                self.pending = None;
                Ok(None)
            }
        }
    }

    /// `object[name]`, through the prototype chain, when it is a string.
    pub(crate) fn named_text(&mut self, pool: Pool<'_>, object: Val, name: &str) -> Result<Option<String>, RunError> {
        let name: Vec<u16> = name.encode_utf16().collect();
        let name = self.alloc_str(&name)?;
        let atom = self.key(pool, name)?;
        let value = self.get(pool, object, atom)?;
        Ok(match value.unpack() {
            V::Str(s) => Some(units(pool, self, s).lossy()),
            _ => None,
        })
    }

    pub(crate) fn set_named(&mut self, pool: Pool<'_>, object: Val, name: &str, value: &str) -> Result<(), RunError> {
        let name: Vec<u16> = name.encode_utf16().collect();
        let name = self.alloc_str(&name)?;
        let atom = self.key(pool, name)?;
        let value: Vec<u16> = value.encode_utf16().collect();
        let value = self.alloc_str(&value)?;
        self.set(pool, object, atom, value)?;
        Ok(())
    }

    /// Whether `object` has the properties `made` has, and its prototype.
    fn has_shape_of(&self, object: Val, made: Val) -> bool {
        let (V::Object(object), V::Object(made)) = (object.unpack(), made.unpack()) else {
            return false;
        };
        matches!((self.objects.get(object), self.objects.get(made)), (Some(object), Some(made)) if object.shape == made.shape)
    }

    /// Whether `object` is new and empty, and `new` would give it the prototype of `made`.
    fn made_like(&self, object: Val, made: Val) -> bool {
        let (V::Object(object), V::Object(made)) = (object.unpack(), made.unpack()) else {
            return false;
        };
        let (Some(object), Some(made)) = (self.objects.get(object), self.objects.get(made)) else {
            return false;
        };
        !object.is_proxy() && self.instance_root(Val::object(self.shapes.proto(made.shape))) == Some(object.shape)
    }

    /// Gives the new, empty `object` the structure of `made`, with `slots` for its
    /// properties. False, with nothing done, if it has no room for them.
    fn fill(&mut self, object: Val, made: Val, slots: &[Val]) -> Result<bool, RunError> {
        let (V::Object(object), V::Object(made)) = (object.unpack(), made.unpack()) else {
            return Ok(false);
        };
        let shape = self.object(made)?.shape;
        let rec = &mut self.objects.items[object as usize];
        if self.shapes.len(shape) as usize != slots.len() || (rec.capacity as usize) < slots.len() {
            return Ok(false);
        }
        rec.shape = shape;
        let start = rec.start as usize;
        self.slots.data[start..start + slots.len()].copy_from_slice(slots);
        Ok(true)
    }

    /// The structure of `value`, an object.
    pub(crate) fn shape_of(&self, value: Val) -> Option<u32> {
        Some(self.objects.get(value.as_object()?)?.shape)
    }

    /// The empty structure of `proto`'s instances, when `new` made one already.
    #[inline(always)]
    pub(crate) fn instance_root(&self, proto: Val) -> Option<u32> {
        let V::Object(index) = proto.unpack() else {
            return None;
        };
        let root = self.objects.get(index)?.instances;
        (root != NO_SHAPE).then_some(root)
    }

    /// A class whose constructor is `ctor`.
    pub(crate) fn make_class(&mut self, ctor: Val) -> Result<Val, RunError> {
        let class = self.new_object(2)?;
        if let V::Object(index) = class.unpack() {
            self.links.set_constructor(&mut self.objects.items[index as usize], ctor);
        }
        Ok(class)
    }

    /// The constructor of class `target`, or `None` when it is not a class.
    #[inline(always)]
    /// Whether `new` may call `callee`: functions not arrows, methods or generators. Other
    /// values are left to the `prototype` read and the call.
    pub(crate) fn constructible(&self, pool: Pool<'_>, callee: Val) -> bool {
        let func = match callee.unpack() {
            V::Fn(func) => func,
            V::Closure(index) => match self.closure(index) {
                Some(rec) => rec.func,
                None => return false,
            },
            _ => return true,
        };
        self.fn_meta(pool, func).is_some_and(|meta| meta.constructible)
    }

    pub(crate) fn constructor(&self, target: Val) -> Option<Val> {
        let V::Object(index) = target.unpack() else {
            return None;
        };
        let call = self.links.constructor(self.objects.get(index)?);
        (call != Val::UNDEFINED).then_some(call)
    }

    /// What `new callee` runs, looked up once for all `new` needs of it. `None` when `callee`
    /// is no class or constructor, or not one that is a function.
    #[inline(always)]
    pub(crate) fn ctor(&self, pool: Pool<'_>, callee: Val) -> Option<Ctor> {
        let mut plain = true;
        let mut function = callee;
        if let Some(index) = callee.as_object() {
            let rec = self.objects.get(index)?;
            plain = matches!(rec.class_call, NO_CLASS_CALL | 1);
            function = self.links.constructor(rec);
        } else if !self.constructible(pool, callee) {
            return None;
        }
        match function.unpack() {
            V::Fn(func) => Some(Ctor { function, func, plain }),
            V::Closure(index) => {
                let rec = self.closures.get(index)?;
                Some(Ctor { function, func: rec.func, plain: plain && rec.realm == Val::UNDEFINED })
            }
            _ => None,
        }
    }

    /// The function `new callee` runs, when `callee` is a function or a class.
    #[inline(always)]
    pub(crate) fn ctor_func(&self, callee: Val) -> Option<u32> {
        let resolved = self.constructor(callee).unwrap_or(callee);
        match resolved.unpack() {
            V::Fn(func) => Some(func),
            V::Closure(index) => self.closure(index).map(|rec| rec.func),
            _ => None,
        }
    }

    /// True when `this` is the object `new` or `super()` just armed, and this call
    /// initializes it. Clears that arm. A later `Error.call(this)` is not one.
    pub(crate) fn take_construct_receiver(&mut self, this: Val) -> bool {
        if self.construct_call && self.constructing.is_some_and(|(object, _)| object == this) {
            self.construct_call = false;
            true
        } else {
            false
        }
    }

    /// Whether calling `callee` now is a class called without `new` that does not allow it.
    #[inline(always)]
    pub(crate) fn needs_new(&self, callee: Val) -> bool {
        !self.construct_call && self.constructor(callee).is_some() && self.class_call(callee).is_none()
    }

    /// Records that `new callee` made `object`. The name stays after `setPrototype`.
    #[inline(always)]
    pub(crate) fn note_ctor(&mut self, object: Val, callee: Val) {
        let Some(func) = self.ctor_func(callee) else {
            return;
        };
        let V::Object(index) = object.unpack() else {
            return;
        };
        if let Some(rec) = self.objects.get_mut(index) {
            rec.made_func = func;
        }
    }

    /// The name recorded for `object` when `new` made it, or `undefined` when none was.
    pub(crate) fn constructor_name(&mut self, pool: Pool<'_>, object: Val) -> Result<Val, RunError> {
        let V::Object(index) = object.unpack() else {
            return Ok(Val::UNDEFINED);
        };
        let func = self.object(index)?.made_func;
        if func == NO_MADE_FUNC {
            return Ok(Val::UNDEFINED);
        }
        let name = self.fn_meta(pool, func).map(|meta| meta.name.units(pool.units).to_vec()).unwrap_or_default();
        if name.is_empty() || name.iter().copied().eq("<anonymous>".encode_utf16()) {
            return Ok(Val::UNDEFINED);
        }
        self.alloc_str(&name)
    }

    /// `value instanceof class` (InstanceofOperator): a `[Symbol.hasInstance]` of `class`
    /// other than `Function.prototype`'s is called (left in `pending`, as a getter is),
    /// else whether `class.prototype` is on `value`'s chain.
    pub(crate) fn instance_of(
        &mut self,
        pool: Pool<'_>,
        value: Val,
        class: Val,
    ) -> Result<bool, RunError> {
        if let Some(found) = self.quick_instance_of(value, class) {
            return Ok(found);
        }
        // A trap's return value is the method, not the result of instanceof.
        // Let the prelude perform both the lookup and the call.
        if self.proxy_id(class).is_some() {
            self.pending = Some(Pending::setter(self.intrinsics[INSTANCE_OF_CALL], class, value));
            return Err(RunError::Fault(Fault::AccessorCall));
        }
        let symbol = self.intrinsics[HAS_INSTANCE_SYMBOL];
        if symbol != Val::UNDEFINED && matches!(class.unpack(), V::Object(_) | V::Fn(_) | V::Closure(_)) {
            let atom = self.key(pool, symbol)?;
            let method = match self.get(pool, class, atom) {
                Ok(method) => Some(method),
                // Behind a getter or a proxy, which has not run: the prelude looks the
                // method up itself, and calls it.
                Err(RunError::Fault(Fault::AccessorCall)) => None,
                Err(error) => return Err(error),
            };
            if method.is_none_or(|method| {
                !matches!(method.unpack(), V::Undefined | V::Null) && method != self.intrinsics[FUNCTION_HAS_INSTANCE]
            }) {
                self.pending = Some(Pending::setter(
                    self.intrinsics[INSTANCE_OF_CALL],
                    class,
                    value,
                ));
                return Err(RunError::Fault(Fault::AccessorCall));
            }
        }
        let callable = self.constructor(class).is_some() || matches!(class.unpack(), V::Fn(_) | V::Closure(_));
        if !callable {
            return Err(RunError::Fault(Fault::InstanceofNotCallable));
        }
        self.ordinary_has_instance(pool, value, class)
    }

    /// `instance_of` for an object and a function, when the cache all sites share has both
    /// properties of the function that it reads, and nothing on the way runs code.
    fn quick_instance_of(&self, value: Val, class: Val) -> Option<bool> {
        let mut current = value.as_object()?;
        // A class is an object itself.
        let class = match class.as_object() {
            Some(index) if self.objects.get(index)?.is_proxy() => return None,
            Some(_) => self.constructor(class).map(|_| class)?,
            None => Val::object(self.function_props(class)?),
        };
        let (method, _) = self.get_shared(class, self.intrinsic_symbol_atom(HAS_INSTANCE_SYMBOL)?)?;
        if method != self.intrinsics[FUNCTION_HAS_INSTANCE] {
            return None;
        }
        let target = self.get_shared(class, PROTOTYPE)?.0.as_object()?;
        loop {
            let rec = self.objects.get(current)?;
            if rec.is_proxy() {
                return None;
            }
            current = self.shapes.proto(rec.shape);
            if current == target || current == NO_PROTO {
                return Some(current == target);
            }
        }
    }

    /// V8's function kind: 0 not callable, 1 ordinary, 2 generator, 3 async, 4 async
    /// generator. A bound function is an ordinary one, whatever its target is. Prototype changes
    /// do not change the kind.
    pub(crate) fn function_kind(&mut self, pool: Pool<'_>, value: Val) -> f64 {
        if !matches!(value.unpack(), V::Fn(_) | V::Closure(_)) {
            return 0.0;
        }
        if self.bound_parts(value).is_some() {
            return 1.0;
        }
        match self.code_of(pool, value) {
            Some(meta) if meta.generator && meta.is_async => 4.0,
            Some(meta) if meta.generator => 2.0,
            Some(meta) if meta.is_async => 3.0,
            _ => 1.0,
        }
    }

    /// What function `value` runs.
    fn code_of<'a>(&'a self, pool: Pool<'a>, value: Val) -> Option<&'a FnMeta> {
        let func = match value.unpack() {
            V::Fn(func) => func,
            V::Closure(index) => self.closure(index)?.func,
            _ => return None,
        };
        self.fn_meta(pool, func)
    }

    /// Whether `value` is an ordinary function of sloppy code: no arrow, method or generator.
    pub(crate) fn function_sloppy(&self, pool: Pool<'_>, value: Val) -> bool {
        self.bound_parts(value).is_none()
            && self.code_of(pool, value).is_some_and(|meta| meta.sloppy && meta.constructible && !meta.generator && !meta.is_async)
    }

    /// The parts of bound function `value` (see `ClosureRec::bound`).
    #[inline(always)]
    pub(crate) fn bound_parts(&self, value: Val) -> Option<u32> {
        let V::Closure(index) = value.unpack() else { return None };
        Some(self.closure(index)?.bound).filter(|&parts| parts != NO_ARRAY)
    }

    /// Whether `proto` is on `value`'s prototype chain, as far as that is plain objects.
    pub(crate) fn on_chain(&self, value: Val, proto: Val) -> bool {
        let (Some(mut index), Some(proto)) = (value.as_object(), proto.as_object()) else {
            return false;
        };
        while let Some(rec) = self.objects.get(index).filter(|rec| !rec.is_proxy()) {
            index = self.shapes.proto(rec.shape);
            if index == proto {
                return true;
            }
        }
        false
    }

    /// OrdinaryHasInstance: false for a `class` that is not callable; a bound function's
    /// target decides for it; else whether `class.prototype` is on `value`'s chain.
    pub(crate) fn ordinary_has_instance(
        &mut self,
        pool: Pool<'_>,
        value: Val,
        class: Val,
    ) -> Result<bool, RunError> {
        if let Some(parts) = self.bound_parts(class) {
            let target = self.elements(parts).first().copied();
            return self.instance_of(pool, value, target.unwrap_or(Val::UNDEFINED));
        }
        let callable = self.constructor(class).is_some() || matches!(class.unpack(), V::Fn(_) | V::Closure(_));
        // A primitive is no instance, whatever `prototype` is: it is not read.
        if !callable || !matches!(value.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)) {
            return Ok(false);
        }
        let prototype = self.get(pool, class, PROTOTYPE)?;
        let target = match self.prototype_object(pool, prototype)?.unpack() {
            V::Object(index) => index,
            _ => {
                return Err(RunError::Detailed {
                    fault: Fault::InstanceofNoPrototype,
                    message: format!("Function has non-object prototype '{}' in instanceof check", self.shown(pool, prototype)),
                });
            }
        };
        // Where the left side's prototype chain starts: arrays at `Array.prototype`,
        // functions at their property object's prototype.
        let mut current = match value.unpack() {
            V::Object(index) => index,
            V::Array(index) => match self.prototype_object(pool, self.array_proto(index)?)?.unpack() {
                V::Object(proto) if proto == target => return Ok(true),
                V::Object(proto) => proto,
                _ => return Ok(false),
            },
            V::Fn(_) | V::Closure(_) => {
                let V::Object(index) = self.as_object(pool, value)?.unpack() else {
                    return Ok(false);
                };
                index
            }
            _ => return Ok(false),
        };
        loop {
            let rec = self.object(current)?;
            if rec.is_proxy() {
                self.pending = Some(Pending::setter(
                    self.intrinsics[IS_PROTOTYPE_OF],
                    Val::object(target),
                    Val::object(current),
                ));
                return Err(RunError::Fault(Fault::AccessorCall));
            }
            current = self.shapes.proto(rec.shape);
            if current == target {
                return Ok(true);
            }
            if current == NO_PROTO {
                break;
            }
        }
        Ok(false)
    }

    /// `array.length`, or `None` when `target` is not an array or `atom` is another
    /// name. No calls, for the threaded handlers.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn array_length(&self, target: Val, atom: u32) -> Option<Val> {
        let V::Array(index) = target.unpack() else {
            return None;
        };
        if atom != LENGTH {
            return None;
        }
        let rec = self.arrays.get(index)?;
        // None: it may be sparse.
        if rec.len == 0 && rec.flags & SPARSE != 0 {
            return None;
        }
        Some(Val::num(f64::from(rec.len)))
    }

    /// `length` of a string made at run time, or `None` for anything else. No calls, for the
    /// threaded handlers.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn string_length(&self, target: Val, atom: u32) -> Option<Val> {
        let len = match target.unpack() {
            V::Str(S::Heap { len, .. }) if atom == LENGTH && len != LONG_STR => len,
            V::Str(S::Short(text)) if atom == LENGTH => text.len(),
            _ => return None,
        };
        Some(Val::num(f64::from(len)))
    }

    /// The prelude's `flatten`: see [Heap::push_mapped].
    pub(crate) fn flatten(&self) -> Val {
        self.intrinsics[FLATTEN]
    }

    /// `array.push(value)` with room: the new length, or `None` for anything else. No
    /// calls.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn push_fast(&mut self, target: Val, value: Val) -> Option<u32> {
        let V::Array(index) = target.unpack() else {
            return None;
        };
        let inherited = self.proto_indices;
        let rec = self.arrays.get_mut(index)?;
        if rec.len >= rec.capacity || rec.flags != 0 || inherited {
            return None;
        }
        *self.slots.data.get_mut((rec.start + rec.len) as usize)? = value;
        rec.len += 1;
        Some(rec.len)
    }

    /// `array.pop()` of a plain array whose last element is there. No calls.
    pub(crate) fn pop_fast(&mut self, target: Val) -> Option<Val> {
        let V::Array(index) = target.unpack() else {
            return None;
        };
        let inherited = self.proto_indices;
        let rec = self.arrays.get_mut(index)?;
        if rec.len == 0 || rec.flags != 0 || inherited {
            return None;
        }
        let value = *self.slots.data.get((rec.start + rec.len - 1) as usize)?;
        if value == Val::HOLE {
            return None;
        }
        rec.len -= 1;
        Some(value)
    }

    /// `array[i]` for an index in range; `None` for anything else. No calls.
    #[inline(always)]
    pub(crate) fn array_element(&self, target: Val, key: Val) -> Option<Val> {
        let index = target.as_array()?;
        let i = array_index(key)?;
        let rec = self.arrays.get(index)?;
        if i >= rec.len {
            return None;
        }
        let value = *self.slots.data.get((rec.start + i) as usize)?;
        (value != Val::HOLE).then_some(value)
    }

    /// What a `for...of` over the array `target` finds at `key`: the element, or `None` past
    /// the end. An error for whatever takes more than that.
    #[inline(always)]
    pub(crate) fn array_pass(&self, target: Val, key: Val) -> Result<Option<(Val, Val)>, ()> {
        let index = target.as_array().ok_or(())?;
        let i = array_index(key).ok_or(())?;
        let rec = self.arrays.get(index).ok_or(())?;
        if i >= rec.len {
            return if rec.flags & SPARSE == 0 { Ok(None) } else { Err(()) };
        }
        let value = *self.slots.data.get((rec.start + i) as usize).ok_or(())?;
        let next = i32::try_from(i + 1).map_err(drop)?;
        if value == Val::HOLE { Err(()) } else { Ok(Some((value, Val::int(next)))) }
    }

    /// [array_pass](Self::array_pass) over a string [Heap::text_reads_by_index] answers for.
    #[inline(always)]
    pub(crate) fn string_pass(&self, pool: Pool<'_>, target: Val, key: Val) -> Result<Option<(Val, Val)>, ()> {
        let V::Str(text) = target.unpack() else {
            return self.typed_pass(target, key);
        };
        let i = array_index(key).ok_or(())?;
        let next = i32::try_from(i + 1).map_err(drop)?;
        let Some(unit) = units(pool, self, text).get(i as usize) else {
            return Ok(None);
        };
        let unit = u8::try_from(unit).map_err(drop)?;
        Ok(Some((Val::short(Short::new(&[unit]).ok_or(())?), Val::int(next))))
    }

    /// Cached read of `target[key]` for a plain object with a known symbol or string key.
    #[inline(always)]
    fn get_computed_cached(&self, target: Val, key: Val) -> Option<Val> {
        let atom = self.cheap_key(key)?;
        let (value, _) = self.get_shared(target, atom)?;
        self.hostless(target).then_some(value)
    }

    /// Cached write of `target[key] = value` for a plain object with a known symbol or string key.
    #[inline(always)]
    fn set_computed_cached(&mut self, target: Val, key: Val, value: Val) -> Option<()> {
        let atom = self.cheap_key(key)?;
        let index = target.as_object()?;
        let rec = self.objects.get(index)?;
        if rec.is_host() {
            return None;
        }
        let ic = self.written.get(rec.shape, atom)?;
        self.set_cached(target, ic, value)
    }

    /// [`array_element`](Self::array_element), or a typed array's element, or what an
    /// object keeps under a known symbol or string key in the shared cache.
    #[inline(always)]
    pub(crate) fn element(&self, target: Val, key: Val) -> Option<Val> {
        match target.unpack() {
            V::Array(_) => self.array_element(target, key).or_else(|| {
                let V::Str(S::Short(text)) = key.unpack() else {
                    return None;
                };
                let bytes = text.bytes();
                if bytes.is_empty() || (bytes.len() > 1 && bytes[0] == b'0') {
                    return None;
                }
                let mut n = 0u32;
                for &b in bytes {
                    let d = b.checked_sub(b'0')?;
                    if d >= 10 {
                        return None;
                    }
                    n = n * 10 + u32::from(d);
                }
                self.array_element(target, Val::int(n as i32))
            }),
            V::Object(_) if matches!(key.unpack(), V::Str(_) | V::Symbol(_)) => {
                self.get_computed_cached(target, key)
            }
            V::Object(_) => self.typed_get(target, array_index(key)?).flatten(),
            _ => None,
        }
    }

    /// `array[i] = value` for an index in range, or appending one with room; `None`
    /// for anything else. No calls.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn set_array_element(&mut self, target: Val, key: Val, value: Val) -> Option<()> {
        let index = target.as_array()?;
        let i = array_index(key)?;
        let inherited = self.proto_indices;
        let rec = self.arrays.get_mut(index)?;
        if i > rec.len || i >= rec.capacity || rec.flags != 0 || (inherited && i == rec.len) {
            return None;
        }
        *self.slots.data.get_mut((rec.start + i) as usize)? = value;
        if i == rec.len {
            rec.len += 1;
        }
        Some(())
    }

    /// [`set_array_element`](Self::set_array_element), a cached object write under a known
    /// symbol or string key, or a typed array's element.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn set_element_fast(&mut self, target: Val, key: Val, value: Val) -> Option<()> {
        match target.unpack() {
            V::Array(_) => self.set_array_element(target, key, value),
            V::Object(_) if matches!(key.unpack(), V::Str(_) | V::Symbol(_)) => {
                self.set_computed_cached(target, key, value)
            }
            // A typed array element from a number (a small BigInt for the 64-bit kinds): no
            // conversion that could call.
            V::Object(_) => {
                let (_, kind) = self.typed_array(target)?;
                let elem = match (kind.is_bigint(), value.unpack()) {
                    (false, V::Num(n)) => buffers::Elem::Num(n),
                    (true, V::BigInt(crate::value::Big::Small(n))) => buffers::Elem::Word(n as u64),
                    _ => return None,
                };
                self.typed_put(target, f64::from(array_index(key)?), elem).then_some(())
            }
            _ => None,
        }
    }

    /// `a + b` where one side is an array: it converts to its joined elements first.
    #[cold]
    #[inline(never)]
    fn concat_arrays(&mut self, pool: Pool<'_>, a: Val, b: Val) -> Result<Val, RunError> {
        let mut joined = |v: Val| match v.unpack() {
            V::Array(index) => {
                let units = self.joined(pool, index)?;
                self.alloc_str(&units)
            }
            V::BigInt(_) => {
                let units = self.bigint_units(v, 10).unwrap_or_default();
                self.alloc_str(&units)
            }
            _ => Ok(v),
        };
        let (a, b) = (joined(a)?, joined(b)?);
        self.concat_slow(pool, a, b)
    }

    /// What cache `ic` finds for object `rec`, whose structure it matches: a value or an
    /// accessor.
    #[inline(always)]
    fn found(&self, rec: &ObjectRec, ic: Ic) -> Option<Val> {
        let start = match ic.holder {
            NO_PROTO => rec.start,
            cache::ABSENT => return Some(Val::UNDEFINED),
            holder => self.objects.get(holder)?.start,
        };
        self.slots.data.get((start + ic.slot) as usize).copied()
    }

    /// A get through the cache all sites share, for an object: what it finds and the cache
    /// for next time. No calls, as `get_cached`.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn get_shared(&self, target: Val, atom: u32) -> Option<(Val, Ic)> {
        let V::Object(index) = target.unpack() else {
            return None;
        };
        let ic = self.shared.get(self.objects.get(index)?.shape, atom)?;
        Some((self.object_cached(index, ic, ic.shape)?, ic))
    }

    /// What `ic` finds for object `index` when it has structure `shape`.
    #[inline(always)]
    pub(crate) fn object_cached(&self, index: u32, ic: Ic, shape: u32) -> Option<Val> {
        let rec = self.objects.get(index)?;
        if rec.shape != shape {
            return None;
        }
        if ic.holder != NO_PROTO && !self.chains.holds(ic.chain) {
            return None;
        }
        self.found(rec, ic)
    }

    /// The value of `target`'s own property `atom`, when it is a data property of an object
    /// or of a function that has its properties already.
    pub(crate) fn own_data(&mut self, target: Val, atom: u32) -> Option<Val> {
        let index = target.as_object().or_else(|| self.function_props(target))?;
        let rec = self.objects.get(index).filter(|rec| !rec.is_proxy())?;
        let (shape, start) = (rec.shape, rec.start);
        let (slot, _) = self.shapes.property(shape, atom).filter(|(_, flags)| flags & shape::ACCESSOR == 0)?;
        self.slots.data.get((start + slot) as usize).copied()
    }

    /// The object with the properties of function `f`, if it has one yet.
    #[inline(always)]
    fn function_props(&self, f: Val) -> Option<u32> {
        let object = match f.unpack() {
            V::Fn(func) => *self.fn_objects.get(func as usize)?,
            V::Closure(index) => self.closure(index)?.props,
            _ => return None,
        };
        (object != NO_OBJECT).then_some(object)
    }

    /// Whether `value` is the main realm's global object.
    pub(crate) fn is_global_object(&self, value: Val) -> bool {
        value != Val::UNDEFINED && value == self.intrinsics[GLOBAL_OBJECT]
    }

    /// Read-only lookup of an already-interned atom.
    pub(crate) fn lookup_atom(&self, pool: Pool<'_>, name: &[u16]) -> Option<u32> {
        self.atoms.find(pool, name)
    }

    /// Walks `receiver` and its prototype chain without running user code (stops at proxies).
    /// Handles arrays whose `props` object has `NO_PROTO` by continuing to `Array.prototype`.
    fn walk_receiver_protos<R>(
        &self,
        receiver: Val,
        visit: impl FnMut(u32, ObjectRec) -> Option<R>,
    ) -> Option<R> {
        self.walk_receiver_protos_checked(receiver, &mut false, visit)
    }

    fn walk_receiver_protos_checked<R>(
        &self,
        receiver: Val,
        saw_proxy: &mut bool,
        mut visit: impl FnMut(u32, ObjectRec) -> Option<R>,
    ) -> Option<R> {
        let intrinsic = |which: usize| match self.intrinsics[which].unpack() {
            V::Object(index) => Some(index),
            _ => None,
        };
        let (mut holder, mut fallback_proto) = match receiver.unpack() {
            V::Object(index) => (index, NO_PROTO),
            V::Array(index) => {
                let rec = self.arrays.get(index)?;
                let array_proto = intrinsic(ARRAY_PROTO).unwrap_or(NO_PROTO);
                if rec.props != NO_OBJECT {
                    let next = if rec.flags & CUSTOM_PROTO == 0 { array_proto } else { NO_PROTO };
                    (rec.props, next)
                } else if array_proto != NO_PROTO {
                    (array_proto, NO_PROTO)
                } else {
                    return None;
                }
            }
            V::Fn(_) | V::Closure(_) => {
                if let Some(props) = self.function_props(receiver) {
                    (props, NO_PROTO)
                } else {
                    (intrinsic(FUNCTION_PROTO)?, NO_PROTO)
                }
            }
            V::Num(_) => (intrinsic(NUMBER_PROTO)?, NO_PROTO),
            V::Str(_) => (intrinsic(STRING_PROTO)?, NO_PROTO),
            V::Bool(_) => (intrinsic(BOOLEAN_PROTO)?, NO_PROTO),
            V::Symbol(_) => (intrinsic(SYMBOL_PROTO)?, NO_PROTO),
            V::BigInt(_) => (intrinsic(BIGINT_PROTO)?, NO_PROTO),
            _ => return None,
        };
        for _ in 0..64 {
            let rec = *self.objects.get(holder)?;
            if rec.is_proxy() {
                *saw_proxy = true;
                return None;
            }
            if let Some(done) = visit(holder, rec) {
                return Some(done);
            }
            holder = self.shapes.proto(rec.shape);
            if holder == NO_PROTO {
                if fallback_proto != NO_PROTO {
                    holder = fallback_proto;
                    fallback_proto = NO_PROTO;
                } else {
                    break;
                }
            }
        }
        None
    }

    /// Read-only property lookup on `receiver` and its prototype chain (no getters, no
    /// proxy traps, no allocation).
    pub(crate) fn readonly_prop(&self, receiver: Val, atom: u32) -> ReadonlyProp {
        let mut saw_proxy = false;
        let found = self.walk_receiver_protos_checked(receiver, &mut saw_proxy, |_, rec| {
            let (slot, flags) = self.shapes.peek(rec.shape, atom)?;
            if flags & (shape::ACCESSOR | shape::EXPORT) != 0 {
                return Some(ReadonlyProp::SideEffect);
            }
            let val = self.slots.data[(rec.start + slot) as usize];
            if val == Val::UNINIT {
                return Some(ReadonlyProp::SideEffect);
            }
            Some(ReadonlyProp::Value(val))
        });
        match found {
            Some(res) => res,
            None if saw_proxy => ReadonlyProp::SideEffect,
            None => ReadonlyProp::Missing,
        }
    }

    /// Read-only data property lookup on `receiver` and its prototype chain (no getters, no
    /// proxy traps, no allocation).
    pub(crate) fn data_get_readonly(&self, receiver: Val, atom: u32) -> Option<Val> {
        match self.readonly_prop(receiver, atom) {
            ReadonlyProp::Value(val) => Some(val),
            _ => None,
        }
    }

    fn intrinsic_symbol_atom(&self, which: usize) -> Option<u32> {
        match self.intrinsics[which].unpack() {
            V::Symbol(id) => self.symbols.get(id as usize).map(|&(_, atom)| atom),
            _ => None,
        }
    }

    fn own_slot_val(&self, value: Val, atom: u32) -> Option<Val> {
        let index = value.as_object()?;
        let rec = self.objects.get(index)?;
        if rec.is_proxy() {
            return None;
        }
        let (slot, flags) = self.shapes.peek(rec.shape, atom)?;
        if flags & (shape::ACCESSOR | shape::EXPORT) != 0 {
            return None;
        }
        Some(self.slots.data[(rec.start + slot) as usize])
    }

    /// Whether `value` has the `[[ErrorData]]` brand.
    pub(crate) fn is_error_object(&self, value: Val) -> bool {
        self.intrinsic_symbol_atom(ERROR_DATA)
            .and_then(|atom| self.own_slot_val(value, atom))
            .is_some()
    }

    /// Whether `value` is the intrinsic `Object.prototype.toString`.
    pub(crate) fn is_object_to_string(&self, value: Val) -> bool {
        let orig = self.intrinsics[OBJECT_TO_STRING];
        orig != Val::UNDEFINED && value == orig
    }

    /// The `name` function or class `callee` was given, a string, when its code has another:
    /// by a computed key, a static `name` or `defineProperty`.
    pub(crate) fn given_name(&self, pool: Pool<'_>, callee: Val) -> Option<Val> {
        if !matches!(callee.unpack(), V::Object(_)) && self.function_props(callee).is_none() {
            return None;
        }
        let atom = self.lookup_atom(pool, NAME_U16)?;
        let given = self.data_get_readonly(callee, atom)?;
        let V::Str(text) = given.unpack() else { return None };
        let code = self.fn_meta(pool, self.ctor_func(callee)?)?.name.units(pool.units);
        let text = units(pool, self, text);
        let same = text == Units::Two(code) || text.len() == 0 && Units::One(b"<anonymous>") == Units::Two(code);
        (!same).then_some(given)
    }

    /// Whether `value` is the intrinsic `Array.prototype.toString`.
    pub(crate) fn is_array_to_string(&self, value: Val) -> bool {
        value == self.intrinsics[ARRAY_TO_STRING]
    }

    /// Whether `value` is the intrinsic `Error.prototype.toString`.
    pub(crate) fn is_error_to_string(&self, value: Val) -> bool {
        let orig = self.intrinsics[ERROR_TO_STRING];
        orig != Val::UNDEFINED && value == orig
    }

    /// Whether the prelude has registered `Object.prototype.toString`.
    pub(crate) fn has_object_to_string(&self) -> bool {
        self.intrinsics[OBJECT_TO_STRING] != Val::UNDEFINED
    }

    /// A function or class's `name` property as a string, without running JS or allocating.
    pub(crate) fn function_own_name_readonly(&self, pool: Pool<'_>, value: Val) -> Option<String> {
        let has_props = matches!(value.unpack(), V::Object(_)) || self.function_props(value).is_some();
        if has_props {
            let name_atom = self.lookup_atom(pool, NAME_U16)?;
            return match self.readonly_prop(value, name_atom) {
                ReadonlyProp::Value(v) => match v.unpack() {
                    V::Str(s) => Some(units(pool, self, s).lossy()),
                    _ => None,
                },
                _ => None,
            };
        }
        if let Some(parts) = self.bound_parts(value) {
            let V::Str(name) = self.elements(parts).get(2)?.unpack() else { return None };
            return Some(format!("bound {}", units(pool, self, name).lossy()));
        }
        let func = self.ctor_func(value)?;
        let meta = self.fn_meta(pool, func)?;
        let name = String::from_utf16_lossy(meta.name.units(pool.units));
        if name == "<anonymous>" { Some(String::new()) } else { Some(name) }
    }

    /// Function source text, or `function <name>() { [native code] }` for built-ins and
    /// bound functions (without running JS).
    pub(crate) fn function_display_text(&self, pool: Pool<'_>, value: Val) -> String {
        if let Some(Some(source)) = self.function_source(pool, value) {
            return String::from_utf16_lossy(&source);
        }
        let name = self.function_own_name_readonly(pool, value).unwrap_or_default();
        let shown = if name.starts_with("bound ") { "" } else { name.as_str() };
        format!("function {shown}() {{ [native code] }}")
    }

    /// `[object Tag]` as `Object.prototype.toString` computes it, without running JS.
    pub(crate) fn object_proto_tag(&self, pool: Pool<'_>, value: Val) -> String {
        if let Some(tag_atom) = self.intrinsic_symbol_atom(TO_STRING_TAG)
            && let ReadonlyProp::Value(tag_val) = self.readonly_prop(value, tag_atom)
            && let V::Str(s) = tag_val.unpack()
        {
            return format!("[object {}]", units(pool, self, s).lossy());
        }
        let builtin = match value.unpack() {
            V::Undefined | V::Uninit => "Undefined",
            V::Null => "Null",
            V::Array(_) => "Array",
            V::Str(_) => "String",
            V::Num(_) => "Number",
            V::Bool(_) => "Boolean",
            V::Symbol(_) => "Symbol",
            V::BigInt(_) => "BigInt",
            V::Fn(_) | V::Closure(_) => "Function",
            V::Object(_) if value == self.intrinsics[ARRAY_PROTO] => "Array",
            V::Object(_) if self.constructor(value).is_some() => "Function",
            V::Object(_) => {
                if let Some(prim) = self
                    .intrinsic_symbol_atom(PRIMITIVE_SLOT)
                    .and_then(|atom| self.own_slot_val(value, atom))
                {
                    match prim.unpack() {
                        V::Str(_) => "String",
                        V::Num(_) => "Number",
                        V::Bool(_) => "Boolean",
                        V::BigInt(_) => "BigInt",
                        V::Symbol(_) => "Symbol",
                        _ => "Object",
                    }
                } else if let Some((_, kind)) = self.typed_array(value) {
                    kind.name()
                } else if self.is_error_object(value) {
                    "Error"
                } else if self
                    .intrinsic_symbol_atom(REGEXP_MATCHER)
                    .and_then(|atom| self.own_slot_val(value, atom))
                    .is_some()
                {
                    "RegExp"
                } else if self
                    .intrinsic_symbol_atom(DATE_VALUE)
                    .and_then(|atom| self.own_slot_val(value, atom))
                    .is_some()
                {
                    "Date"
                } else if self
                    .intrinsic_symbol_atom(ARGUMENTS_TAG)
                    .and_then(|atom| self.own_slot_val(value, atom))
                    .is_some()
                {
                    "Arguments"
                } else {
                    "Object"
                }
            }
            V::Cell(_) => "Object",
        };
        format!("[object {builtin}]")
    }

    /// What the own data property `atom` of `object` holds.
    fn data_slot(&self, object: &ObjectRec, atom: u32) -> Option<Val> {
        let (slot, flags) = self.shapes.peek(object.shape, atom)?;
        (flags & shape::ACCESSOR == 0).then(|| self.slots.data[(object.start + slot) as usize])
    }

    /// Lightweight receiver type key (no allocation, no user code). Returns `Ok(key)` when
    /// cacheable, or `Err(tag_val)` for a heap `Symbol.toStringTag` without an interned atom.
    pub(crate) fn receiver_type_key(
        &self,
        pool: Pool<'_>,
        receiver: Val,
        mut has_fn_name: impl FnMut(u32) -> bool,
        extends: impl Fn(u32) -> bool,
    ) -> Result<ReceiverTypeKey, Val> {
        const CONSTRUCTOR_U16: &[u16] = &[
            b'c' as u16, b'o' as u16, b'n' as u16, b's' as u16, b't' as u16, b'r' as u16,
            b'u' as u16, b'c' as u16, b't' as u16, b'o' as u16, b'r' as u16,
        ];
        if self.proxy_id(receiver).is_some() {
            return Ok(ReceiverTypeKey::Proxy);
        }
        if self.intrinsic_symbol_atom(ARGUMENTS_TAG).and_then(|atom| self.own_slot_val(receiver, atom)).is_some() {
            return Ok(ReceiverTypeKey::Arguments);
        }
        let empty = |name: Val| matches!(name.unpack(), V::Str(text) if units(pool, self, text).len() == 0);
        // The name function `made_by` has in its code, if it has one.
        let mut called = |made_by: Val| self.ctor_func(made_by).filter(|&func| has_fn_name(func)).map(ReceiverTypeKey::FnId);
        if receiver.is_function() || self.constructor(receiver).is_some() {
            return match self.given_name(pool, receiver) {
                Some(name) if !empty(name) => Err(name),
                Some(_) => Ok(ReceiverTypeKey::Function),
                None => Ok(called(receiver).unwrap_or(ReceiverTypeKey::Function)),
            };
        }
        let ctor_atom = self.lookup_atom(pool, CONSTRUCTOR_U16);
        let tag_atom = match self.intrinsics[TO_STRING_TAG].unpack() {
            V::Symbol(id) => self.symbols.get(id as usize).map(|&(_, atom)| atom),
            _ => None,
        };
        // Whether the constructor `proto` has of its own is a class that extends another.
        let derived = |proto: u32| {
            let rec = self.objects.get(proto)?;
            let class = self.data_slot(rec, ctor_atom?)?.as_object()?;
            let class = self.objects.get(class)?;
            Some(Val::object(self.shapes.proto(class.shape)) != self.intrinsics[FUNCTION_PROTO])
        };
        // As V8 has it, `new F` names what it made `F`, whatever its prototype became since. Not
        // what a class that extends another made, nor by `Object`.
        if let V::Object(index) = receiver.unpack()
            && let Some(rec) = self.objects.get(index)
        {
            let proto = self.shapes.proto(rec.shape);
            // The constructor its prototype has of its own.
            let inherited = self.objects.get(proto).and_then(|proto| self.data_slot(proto, ctor_atom?));
            let built_in = |function: Val| {
                let meta = self.ctor_func(function).and_then(|func| self.fn_meta(pool, func));
                meta.is_some_and(|meta| meta.source.is_none())
            };
            // Some of the built-ins make their objects themselves: those keep theirs as well.
            let made = match rec.made_func {
                NO_MADE_FUNC => inherited.filter(|&function| self.intrinsics[OBJECT_PROTO] != Val::object(proto) && built_in(function)),
                made if extends(made) || self.fn_meta(pool, made).is_some_and(|meta| meta.name.units(pool.units).iter().copied().eq("Object".encode_utf16())) => None,
                made => Some(inherited.filter(|&function| self.ctor_func(function) == Some(made)).unwrap_or_else(|| Val::function(made))),
            };
            if let Some(function) = made
                && let Some(key) = called(function)
            {
                // By its `name`, where that is no longer the one of its code.
                return match self.given_name(pool, function) {
                    Some(name) if !empty(name) => Err(name),
                    _ => Ok(key),
                };
            }
        }
        if receiver.is_array() && self.walk_receiver_protos(receiver, |at, _| derived(at)) != Some(true) {
            return Ok(ReceiverTypeKey::Array);
        }
        // Else the tag or the constructor nearest the object, but not a constructor of its own.
        let own = receiver.as_object();
        if let Some(found) = self.walk_receiver_protos(receiver, |at, rec| {
            if let Some(tag_atom) = tag_atom
                && let Some((slot, flags)) = self.shapes.peek(rec.shape, tag_atom)
                && flags & shape::ACCESSOR == 0
            {
                let tag_val = self.slots.data[(rec.start + slot) as usize];
                if let V::Str(s) = tag_val.unpack()
                    && units(pool, self, s).len() > 0
                {
                    return Some(match s {
                        S::Const(id) => Ok(ReceiverTypeKey::TagConst(id)),
                        S::Short(short) => {
                            let mut buf = [0u8; MAX_SHORT];
                            let bytes = short.bytes();
                            buf[..bytes.len()].copy_from_slice(bytes);
                            Ok(ReceiverTypeKey::TagShort(buf))
                        }
                        S::Heap { block, len } => {
                            let b = self.blocks.items[block as usize];
                            if b.atom != NO_ATOM && len == b.used {
                                Ok(ReceiverTypeKey::TagAtom(b.atom))
                            } else {
                                Err(tag_val)
                            }
                        }
                    });
                }
            }
            if let Some(ctor_atom) = ctor_atom
                && own != Some(at)
                && let Some((slot, flags)) = self.shapes.peek(rec.shape, ctor_atom)
                && flags & shape::ACCESSOR == 0
            {
                let ctor = self.slots.data[(rec.start + slot) as usize];
                if (ctor.is_function() || self.constructor(ctor).is_some())
                    && let Some(key) = called(ctor)
                {
                    return Some(Ok(key));
                }
            }
            None
        }) {
            return found;
        }
        Ok(if receiver.is_array() { ReceiverTypeKey::Array } else { ReceiverTypeKey::Object })
    }

    /// Atom of the property on `receiver` (or its prototypes, data properties only) holding
    /// `callee`: tries `hint_atoms` first (no allocation), else scans for the unique
    /// non-index string key holding `callee`; `None` if zero or two+ keys hold it.
    pub(crate) fn find_method_atom(
        &self,
        pool: Pool<'_>,
        receiver: Val,
        callee: Val,
        hint_atoms: [Option<u32>; 2],
    ) -> Option<u32> {
        for atom in hint_atoms.into_iter().flatten() {
            if self.data_get_readonly(receiver, atom) == Some(callee) {
                return Some(atom);
            }
        }
        let mut found: Option<u32> = None;
        let mut ambiguous = false;
        self.walk_receiver_protos(receiver, |_, rec| {
            for (slot, atom, flags) in self.shapes.reverse(rec.shape) {
                if flags & shape::ACCESSOR != 0 || self.is_symbol_atom(atom) {
                    continue;
                }
                if self.slots.data[rec.start as usize + slot as usize] != callee {
                    continue;
                }
                let name = self.atoms.name(pool, atom);
                if index_name(name).is_some() {
                    continue;
                }
                if self.data_get_readonly(receiver, atom) != Some(callee) {
                    continue;
                }
                match found {
                    None => found = Some(atom),
                    Some(prev) if prev == atom => {}
                    Some(_) => {
                        ambiguous = true;
                        return Some(());
                    }
                }
            }
            None
        });
        if ambiguous { None } else { found }
    }

    /// [`value_cached`](Self::value_cached) for an object's own property only, the commonest
    /// read: the shortest path there is. `None` for everything else.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn own_cached(&self, target: Val, ic: Ic) -> Option<Val> {
        let rec = self.objects.get(target.as_object()?)?;
        if rec.shape != ic.shape || ic.holder != NO_PROTO {
            return None;
        }
        self.slots.data.get((rec.start + ic.slot) as usize).copied()
    }

    /// [`get_cached`](Self::get_cached) whose receiver may also be a string, a number, an
    /// array or a function. No calls.
    #[inline(always)]
    pub(crate) fn value_cached(&self, target: Val, ic: Ic) -> Option<Val> {
        // Objects before the kinds `unpack` tries first: they are what most sites meet.
        if let Some(index) = target.as_object() {
            return self.object_cached(index, ic, ic.shape);
        }
        let kind = match target.unpack() {
            V::Fn(_) | V::Closure(_) => return self.object_cached(self.function_props(target)?, ic, ic.shape),
            V::Str(_) => cache::STRINGS,
            V::Num(_) => cache::NUMBERS,
            V::Array(index) if self.arrays.get(index)?.props == NO_OBJECT => cache::ARRAYS,
            _ => return None,
        };
        if ic.shape != kind || !self.chains.holds(ic.chain) {
            return None;
        }
        match ic.holder {
            cache::ABSENT => Some(Val::UNDEFINED),
            holder => self.slots.data.get((self.objects.get(holder)?.start + ic.slot) as usize).copied(),
        }
    }

    /// What `ic` finds on a prototype, for whichever object has its structure.
    pub(crate) fn inherited_cached(&self, ic: Ic) -> Option<Val> {
        if ic.holder == cache::ABSENT || !self.chains.holds(ic.chain) {
            return None;
        }
        self.slots.data.get((self.objects.get(ic.holder)?.start + ic.slot) as usize).copied()
    }

    /// The getter cache `ic` finds for an object or a function: `undefined` when the
    /// accessor has none. `None` on a miss.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn getter_cached(&self, target: Val, ic: Ic) -> Option<Val> {
        self.accessor_cached(target, ic, 0)
    }

    /// The setter, likewise.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn setter_cached(&self, target: Val, ic: Ic) -> Option<Val> {
        self.accessor_cached(target, ic, 1)
    }

    #[inline(always)]
    fn accessor_cached(&self, target: Val, ic: Ic, half: usize) -> Option<Val> {
        if ic.shape & cache::GETTER == 0 {
            return None;
        }
        let index = match target.unpack() {
            V::Object(index) => index,
            _ => self.function_props(target)?,
        };
        let V::Array(pair) = self.object_cached(index, ic, ic.shape & !cache::GETTER)?.unpack() else {
            return None;
        };
        self.elements(pair).get(half).copied()
    }

    /// Where code of `realm` finds a name nothing declares: the object with its scripts'
    /// `let`, `const` and `class` (`undefined` while they have none), and its global object.
    #[inline(always)]
    pub(crate) fn free_names(&self, realm: Val) -> Option<(Val, Val)> {
        let scope = if realm == Val::UNDEFINED { self.intrinsics[MAIN_SCOPE] } else { realm };
        if scope == Val::UNDEFINED {
            return Some((scope, self.intrinsics[GLOBAL_OBJECT]));
        }
        Some((self.scope_field(scope, SCOPE_LEXICALS)?, self.scope_field(scope, SCOPE_GLOBAL)?))
    }

    #[inline(always)]
    fn scope_field(&self, scope: Val, field: u32) -> Option<Val> {
        let rec = self.objects.get(scope.as_object()?)?;
        self.slots.data.get((rec.start + field) as usize).copied()
    }

    /// The value `ic` finds for a name nothing declares. A context's own global object is
    /// something else to its code (`contextGlobal` in builtins/global.ts).
    #[inline(always)]
    pub(crate) fn free_cached(&self, realm: Val, ic: Ic) -> Option<Val> {
        let (lexicals, global) = self.free_names(realm)?;
        if lexicals != Val::UNDEFINED
            && let Some(value) = self.own_cached(lexicals, ic)
        {
            return Some(value);
        }
        self.own_cached(global, ic).filter(|value| realm == Val::UNDEFINED || *value != global)
    }

    /// Writes where `ic` finds such a name.
    #[inline(always)]
    pub(crate) fn set_free_cached(&mut self, realm: Val, ic: Ic, value: Val) -> Option<()> {
        let (lexicals, global) = self.free_names(realm)?;
        if lexicals != Val::UNDEFINED && self.set_cached(lexicals, ic, value).is_some() {
            return Some(());
        }
        self.set_cached(global, ic, value)
    }

    /// The object of `realm` with name `atom` as its own property, and its attributes. A
    /// `let` that hides a global object's property gives that object a structure of its own
    /// (`renew_structure`), so no cache made before finds the property.
    fn free_property(&mut self, realm: Val, atom: u32) -> Option<(Val, u8)> {
        let (lexicals, global) = self.free_names(realm)?;
        if lexicals != Val::UNDEFINED {
            let shape = self.objects.get(lexicals.as_object()?)?.shape;
            if let Some((_, flags)) = self.shapes.property(shape, atom) {
                return Some((lexicals, flags));
            }
        }
        // Declared, and without a value yet: the prelude knows what to throw.
        let scope = if realm == Val::UNDEFINED { self.intrinsics[MAIN_SCOPE] } else { realm };
        if let Some(pending) = self.scope_field(scope, SCOPE_PENDING).and_then(Val::as_object) {
            let shape = self.objects.get(pending)?.shape;
            if self.shapes.property(shape, atom).is_some() {
                return None;
            }
        }
        let rec = *self.objects.get(global.as_object()?)?;
        let (_, flags) = self.shapes.property(rec.shape, atom)?;
        (!rec.is_proxy()).then_some((global, flags))
    }

    /// The object with name `atom` as its own property, and the cache that reads it.
    pub(crate) fn free_ic(&mut self, pool: Pool<'_>, realm: Val, atom: u32) -> Option<(Val, Ic)> {
        let (holder, _) = self.free_property(realm, atom)?;
        Some((holder, self.site_ic(pool, holder, atom)?))
    }

    /// Writes such a name, unless only the prelude can.
    pub(crate) fn set_free(&mut self, pool: Pool<'_>, realm: Val, atom: u32, value: Val) -> Option<Ic> {
        let (holder, flags) = self.free_property(realm, atom)?;
        if flags & shape::ACCESSOR != 0 || flags & shape::WRITABLE == 0 {
            return None;
        }
        self.set(pool, holder, atom, value).ok()
    }

    /// Gives `target` a structure nothing else has: every cache that found its properties
    /// looks them up again.
    pub(crate) fn renew_structure(&mut self, target: Val) -> Result<(), RunError> {
        let Some(index) = target.as_object() else { return Ok(()) };
        let rec = self.object(index)?;
        if rec.is_proxy() {
            return Ok(());
        }
        let (proto, extensible) = (self.shapes.proto(rec.shape), self.shapes.extensible(rec.shape));
        let mut shape = self.shapes.lone(proto, extensible);
        for (atom, flags) in self.shapes.properties(rec.shape) {
            shape = self.shapes.add_with(shape, atom, flags);
        }
        self.restructure(index, shape);
        Ok(())
    }

    /// The cache that finds `target.atom` again, unless only `get` can tell.
    pub(crate) fn site_ic(&mut self, pool: Pool<'_>, target: Val, atom: u32) -> Option<Ic> {
        let (kind, proto) = match target.unpack() {
            V::Object(index) => {
                let rec = self.object(index).ok()?;
                if rec.is_proxy()
                    || (self.is_view(&rec)
                        && self.typed_index(pool, target, atom).is_some())
                {
                    return None;
                }
                return self.find(rec.shape, atom).ok();
            }
            V::Fn(_) | V::Closure(_) => {
                if self.proxy_id(target).is_some() {
                    return None;
                }
                let V::Object(index) = self.as_object(pool, target).ok()?.unpack() else {
                    return None;
                };
                let shape = self.object(index).ok()?.shape;
                return self.find(shape, atom).ok();
            }
            V::Str(_) => (cache::STRINGS, STRING_PROTO),
            V::Num(_) => (cache::NUMBERS, NUMBER_PROTO),
            V::Array(index) if self.array(index).ok()?.props == NO_OBJECT => (cache::ARRAYS, ARRAY_PROTO),
            _ => return None,
        };
        // Their own properties have no cache.
        if kind != cache::NUMBERS && (atom == LENGTH || index_name(self.atoms.name(pool, atom)).is_some()) {
            return None;
        }
        let V::Object(proto) = self.intrinsics[proto].unpack() else {
            return None;
        };
        let root = self.shapes.root(proto);
        let chain = self.chain(root).ok()?;
        // With `GETTER` a kind would be no other shape than without.
        let ic = self.find_up(0, proto, atom, chain).ok()?;
        (ic.shape & cache::GETTER == 0).then_some(Ic { shape: kind, ..ic })
    }

    /// Remembers for all sites what [`set`](Self::set) of `atom` found.
    pub(crate) fn note_written(&mut self, atom: u32, ic: Ic) {
        if ic.shape != Ic::EMPTY.shape {
            self.written.put(ic.shape, atom, ic);
        }
    }

    /// A set at a site that saw another structure last, as a constructor's do that several
    /// classes extend: through what any site found, with its cache for the site.
    pub(crate) fn set_shared(&mut self, target: Val, atom: u32, value: Val) -> Option<Ic> {
        let ic = self.written.get(self.objects.get(target.as_object()?)?.shape, atom)?;
        self.set_cached(target, ic, value).or_else(|| self.set_growing(target, ic, value))?;
        Some(ic)
    }

    /// What compiled code looks in: the lookups all sites share, and the writes.
    pub(crate) fn shared_tables(&self) -> (*const u8, *const u8) {
        (std::ptr::from_ref(&self.shared).cast(), std::ptr::from_ref(&self.written).cast())
    }

    /// Where the counts of the prototype chains' changes are.
    pub(crate) fn chain_counts(&self) -> *const u8 {
        self.chains.counts()
    }

    /// `set_cached` when all it lacked was room for the property it adds, which is made here.
    pub(crate) fn set_growing(&mut self, target: Val, ic: Ic, value: Val) -> Option<()> {
        let index = target.as_object()?;
        let rec = *self.objects.get(index)?;
        // Before anything is moved: the rest that `set_cached` asks of an add.
        if rec.shape != ic.shape
            || ic.next == ic.shape
            || ic.slot != rec.capacity
            || rec.watched != 0
            || !self.chains.holds(ic.chain)
        {
            return None;
        }
        self.widen(index, rec, ic.slot, rec.capacity as usize * 2).ok()?;
        self.set_cached(target, ic, value)
    }

    /// A set through cache `ic`: `None` on a miss, or when adding the property needs
    /// more room. No calls, for the threaded handlers.
    #[inline(always)]
    pub(crate) fn set_cached(&mut self, target: Val, ic: Ic, value: Val) -> Option<()> {
        let rec = self.objects.get_mut(target.as_object()?)?;
        if rec.shape != ic.shape || ic.slot >= rec.capacity {
            return None;
        }
        // Adding it: no setter may take it, and no cache assume the object lacks it.
        if ic.next != ic.shape && (rec.watched != 0 || !self.chains.holds(ic.chain)) {
            return None;
        }
        let entry = self.slots.data.get_mut((rec.start + ic.slot) as usize)?;
        *entry = value;
        rec.shape = ic.next;
        Some(())
    }
}

/// `null` or `undefined` by name, when `value` is one.
fn nullish(value: Val) -> Option<&'static str> {
    match value.unpack() {
        V::Null => Some("null"),
        V::Undefined => Some("undefined"),
        _ => None,
    }
}

/// Copies `from` to `to`, which is as long: up to 32 bytes without a call to `memcpy`, as two
/// pieces that may overlap.
#[inline(always)]
fn copy_few(from: &[u8], to: &mut [u8]) {
    #[inline(always)]
    fn ends<const N: usize>(from: &[u8], to: &mut [u8]) -> bool {
        let (Some(first), Some(last)) = (from.first_chunk::<N>(), from.last_chunk::<N>()) else { return false };
        let (first, last) = (*first, *last);
        if let Some(to) = to.first_chunk_mut::<N>() {
            *to = first;
        }
        if let Some(to) = to.last_chunk_mut::<N>() {
            *to = last;
        }
        true
    }
    let copied = match from.len() {
        17..=32 => ends::<16>(from, to),
        8..=16 => ends::<8>(from, to),
        4..=7 => ends::<4>(from, to),
        _ => false,
    };
    if !copied {
        to.copy_from_slice(from);
    }
}

/// One operand of a concatenation, as code units.
enum Piece<'a> {
    Const(u32),
    Heap { block: u32, len: u32 },
    /// Units that fit in a byte each.
    Bytes(&'a [u8]),
}

/// The decimal digits of `n`, written at the end of `scratch`. `-0` arrives as 0.
fn integer(n: i64, scratch: &mut [u8; 32]) -> &[u8] {
    let mut rest = n.unsigned_abs();
    let mut at = scratch.len();
    loop {
        at -= 1;
        scratch[at] = b'0' + (rest % 10) as u8;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    if n < 0 {
        at -= 1;
        scratch[at] = b'-';
    }
    &scratch[at..]
}

/// ToString of a number, which is ASCII, passed to `take`.
fn number_bytes(n: f64, take: impl FnOnce(&[u8])) {
    if n.trunc() == n && n.abs() < 9_007_199_254_740_992.0 {
        take(integer(n as i64, &mut [0; 32]));
    } else if let Some(text) = few_decimals(n, &mut [0; 32]) {
        take(text);
    } else {
        take(ryu_js::Buffer::new().format(n).as_bytes());
    }
}

/// The text of `n`, which is not an integer below 2^53, if it has at most six decimals.
/// `m / 1e6` is correctly rounded, so when it gives `n` back the decimal `m`e-6 reads as `n`;
/// with `m` below 1e15 no other decimal of so few places does, so dropping its zeros leaves
/// the shortest, which is what `String(n)` writes (in exponential form only below 1e-6).
fn few_decimals(n: f64, scratch: &mut [u8; 32]) -> Option<&[u8]> {
    const SCALE: f64 = 1e6;
    let m = (n * SCALE).round();
    // NaN and the infinities fail these.
    if !(m.abs() < 1e15 && m / SCALE == n) {
        return None;
    }
    let mut rest = (m as i64).unsigned_abs();
    let mut places = 6;
    while places > 0 && rest.is_multiple_of(10) {
        rest /= 10;
        places -= 1;
    }
    let mut at = scratch.len();
    let mut put = |byte: u8| {
        at -= 1;
        scratch[at] = byte;
    };
    for _ in 0..places {
        put(b'0' + (rest % 10) as u8);
        rest /= 10;
    }
    put(b'.');
    loop {
        put(b'0' + (rest % 10) as u8);
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    if n < 0.0 {
        put(b'-');
    }
    Some(&scratch[at..])
}

/// ToString of a number, appended to `out`.
pub(crate) fn number_units(n: f64, out: &mut Vec<u16>) {
    number_bytes(n, |digits| out.extend(digits.iter().map(|&digit| u16::from(digit))));
}

impl<'a> Piece<'a> {
    fn of(heap: &Heap, v: Val, digits: &'a mut ryu_js::Buffer, scratch: &'a mut [u8; 32]) -> Piece<'a> {
        match v.unpack() {
            V::Str(S::Const(id)) => Piece::Const(id),
            V::Str(S::Short(text)) => {
                let text = text.bytes();
                scratch.iter_mut().zip(text).for_each(|(to, &from)| *to = from);
                Piece::Bytes(&scratch[..text.len()])
            }
            V::Str(S::Heap { block, len }) => Piece::Heap {
                block,
                len: heap.str_units(block, len).len() as u32,
            },
            // Integers, the usual case (`"item-" + i`), without ryu: below 2^53 every
            // integer prints as its plain digits.
            V::Num(n) if n.trunc() == n && n.abs() < 9_007_199_254_740_992.0 => {
                Piece::Bytes(integer(n as i64, scratch))
            }
            V::Num(n) => match few_decimals(n, scratch) {
                Some(text) => Piece::Bytes(text),
                None => Piece::Bytes(digits.format(n).as_bytes()),
            },
            V::Bool(true) => Piece::Bytes(b"true"),
            V::Bool(false) => Piece::Bytes(b"false"),
            V::Null => Piece::Bytes(b"null"),
            V::Undefined | V::Uninit | V::Cell(_) => Piece::Bytes(b"undefined"),
            V::Object(_) => Piece::Const(OBJECT_STRING),
            V::Fn(_) | V::Closure(_) | V::Array(_) | V::Symbol(_) | V::BigInt(_) => {
                unreachable!("converted by the caller")
            }
        }
    }

    fn len(&self, pool: Pool<'_>) -> usize {
        match *self {
            Piece::Const(id) => pool.get(id).len(),
            Piece::Heap { len, .. } => len as usize,
            Piece::Bytes(text) => text.len(),
        }
    }

    /// Whether every unit fits in a byte.
    fn narrow(&self, heap: &Heap, pool: Pool<'_>) -> bool {
        match *self {
            Piece::Const(id) => is_narrow(pool.get(id)),
            Piece::Heap { block, .. } => !heap.blocks.items[block as usize].wide(),
            Piece::Bytes(_) => true,
        }
    }

    /// Writes a `narrow` piece to `out`, which is as long.
    fn write_short(&self, heap: &Heap, pool: Pool<'_>, out: &mut [u8]) {
        match *self {
            Piece::Const(id) => narrow(pool.get(id), out),
            Piece::Bytes(text) => out.copy_from_slice(text),
            Piece::Heap { block, len } => narrow(&heap.str_units(block, len).wide(), out),
        }
    }

    /// Writes the units at `at` in `heap.units`, or, if not `wide`, `heap.bytes`, which
    /// has room. Only a `narrow` piece goes to `bytes`.
    fn copy_to(&self, heap: &mut Heap, pool: Pool<'_>, wide: bool, at: usize) {
        match *self {
            Piece::Const(id) => {
                let text = pool.get(id);
                if wide {
                    heap.units.data[at..at + text.len()].copy_from_slice(text);
                } else {
                    narrow(text, &mut heap.bytes.data[at..at + text.len()]);
                }
            }
            Piece::Bytes(text) if wide => widen(text, &mut heap.units.data[at..at + text.len()]),
            // A loop, not a call to `memcpy`: at most 32.
            Piece::Bytes(text) => {
                let to = &mut heap.bytes.data[at..at + text.len()];
                to.iter_mut().zip(text).for_each(|(to, &from)| *to = from);
            }
            Piece::Heap { block, len } => {
                let source = heap.blocks.items[block as usize];
                let from = source.start as usize..source.start as usize + len as usize;
                match (source.wide(), wide) {
                    (true, true) => heap.units.data.copy_within(from, at),
                    (false, false) => heap.bytes.data.copy_within(from, at),
                    (false, true) => widen(&heap.bytes.data[from], &mut heap.units.data[at..at + len as usize]),
                    (true, false) => unreachable!("not a narrow piece"),
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn slots_are_reused_lowest_first() {
    let mut slab = Slab::<u64>::default();
    let slots: Vec<u32> = (0..10).map(|n| slab.alloc(n)).collect();
    assert_eq!(slots, (0..10).collect::<Vec<u32>>());
    for live in [1, 4] {
        assert!(slab.mark(live) && !slab.mark(live));
    }
    let mut freed = Vec::new();
    assert_eq!(slab.sweep(|&n| freed.push(n)), 2);
    freed.sort();
    assert_eq!(freed, [0, 2, 3, 5, 6, 7, 8, 9]);
    assert!(!slab.mark(9), "a freed slot marks nothing");
    let reused: Vec<u32> = (0..5).map(|n| slab.alloc(n)).collect();
    assert_eq!(reused, [0, 2, 3, 5, 6]);
    assert_eq!((slab.get(1), slab.get(4)), (Some(&1), Some(&4)));
    slab.clear();
    assert!(!slab.mark(1));
    assert_eq!(slab.alloc(7), 0);
}
