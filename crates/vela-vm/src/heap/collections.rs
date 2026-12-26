//! `Map` and `Set` storage. A collection keeps its entries in an ordinary array (its
//! *store*): `[key, value, key, value, ...]` for a `Map`, `[key, key, ...]` for a `Set`,
//! in insertion order, so the collector traces them like any array. A deleted entry
//! becomes a hole and stays in place, so an iterator, which holds a position, sees
//! entries added after it and skips deleted ones, as JavaScript requires. An entry is
//! found by key (SameValueZero: `-0` is `0`, `NaN` finds `NaN`, strings by content,
//! everything else by identity): in a small store by looking at each, in a larger one
//! through a table of positions beside it, which holds no keys itself.
//!
//! Holes are squeezed out when they are at least three quarters of the store, but only
//! while no iterator is running (`pins`), since squeezing moves positions. `clear()`
//! truncates the store the same way, or turns every entry into a hole while an iterator
//! runs.
//!
//! A `WeakMap`'s and a `WeakSet`'s store hold their keys weakly (see [super::weak]).

use super::weak::Cells;
use super::{ArrayRec, COLLECTION, Heap, LIVE, MAP_STORE, MAX_ARRAY, PLAIN_ARRAY_ITERATOR, PLAIN_MAP_ITERATOR, PLAIN_SET_ITERATOR, SET_STORE};
use crate::shape;
use crate::{Fault, RunError};
use crate::value::{Pool, Units, V, Val, quick_eq, units};
use std::hash::BuildHasher;

/// No collection record for this array id.
const NO_RECORD: u32 = u32::MAX;

/// Up to this many entries are looked at one by one.
const SMALL: u32 = 8;
/// No entry at this place of a [Collection::table].
const EMPTY: Place = Place { hash: 0, at: u32::MAX };

/// Where an entry is, and its key's hash.
#[derive(Clone, Copy)]
struct Place {
    hash: u32,
    at: u32,
}

/// What a store keeps alive.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Holds {
    #[default]
    Strong,
    /// The values whose keys live.
    Weak,
    /// The held values of a `FinalizationRegistry`'s cells.
    Cells,
}

/// What is known of one store.
#[derive(Default)]
pub(crate) struct Collection {
    holds: Holds,
    /// A `WeakRef`'s: when its target was last kept (see `Heap::keep`).
    kept: u32,
    /// A registry's places.
    cells: Option<Box<Cells>>,
    /// Elements per entry: 2 for a `Map`, 1 for a `Set`.
    stride: u32,
    /// Entries that are not holes: `size`.
    live: u32,
    /// Iterators running over the store; positions must not move while there are any.
    pins: u32,
    /// Places of `table` in use, those of deleted entries too.
    used: u32,
    /// By hash, or at the first free place after it: every entry added since the table was
    /// made. A deleted one is a hole in the store, which no key equals. Its length is a
    /// power of two, or 0 in a small store without one.
    table: Vec<Place>,
}

impl Collection {
    /// An empty table with room for `entries`.
    fn make_table(&mut self, entries: u32) {
        let len = (entries as usize * 2).next_power_of_two().max(4 * SMALL as usize);
        self.table.clear();
        self.table.resize(len, EMPTY);
        self.used = 0;
    }

    fn is_full(&self) -> bool {
        (self.used as usize + 1) * 4 > self.table.len() * 3
    }

    fn insert(&mut self, place: Place) {
        let mask = self.table.len() - 1;
        let mut i = place.hash as usize & mask;
        while self.table[i].at != EMPTY.at {
            i = (i + 1) & mask;
        }
        self.table[i] = place;
        self.used += 1;
    }
}

/// Collection records, and the record of each array id.
pub(crate) struct Stores {
    records: Vec<Collection>,
    /// Free record ids: a stack, `alloc` pops and sweep pushes.
    free: Vec<u32>,
    /// Record id of each array, or [`NO_RECORD`].
    index: Vec<u32>,
    /// What hashes start from, so that no program can know which keys collide.
    seed: u64,
    /// Last found string key as `(record, raw_bits, entry)`: equal bits are the same text
    /// until a collection frees a string.
    memo: (u32, u64, u32),
}

impl Default for Stores {
    fn default() -> Self {
        Self {
            records: Vec::new(),
            free: Vec::new(),
            index: Vec::new(),
            seed: foldhash::fast::RandomState::default().hash_one(0u8),
            memo: (NO_RECORD, 0, 0),
        }
    }
}

impl Stores {
    pub(super) fn clear(&mut self) {
        self.records.clear();
        self.free.clear();
        self.index.clear();
        self.forget_memo();
    }

    #[inline(always)]
    pub(super) fn forget_memo(&mut self) {
        self.memo.0 = NO_RECORD;
    }

    fn alloc(&mut self, value: Collection) -> u32 {
        self.forget_memo();
        if let Some(id) = self.free.pop() {
            self.records[id as usize] = value;
            id
        } else {
            let id = self.records.len() as u32;
            self.records.push(value);
            id
        }
    }

    fn bind(&mut self, array: u32, record: u32) {
        let at = array as usize;
        if self.index.len() <= at {
            self.index.resize(at + 1, NO_RECORD);
        }
        self.index[at] = record;
    }

    fn record_of(&self, array: u32) -> Option<u32> {
        self.index.get(array as usize).copied().filter(|&record| record != NO_RECORD)
    }

    fn get(&self, record: u32) -> &Collection {
        &self.records[record as usize]
    }

    fn get_mut(&mut self, record: u32) -> &mut Collection {
        &mut self.records[record as usize]
    }
}

/// The two halves of a product, together: every bit of `a` and `b` moves many of them.
#[inline(always)]
fn mix(a: u64, b: u64) -> u64 {
    let product = u128::from(a ^ 0x9e37_79b9_7f4a_7c15) * u128::from(b ^ 0xf39c_c060_5ced_c835);
    product as u64 ^ (product >> 64) as u64
}

/// The hash of a text, the same for both widths.
#[inline(never)]
fn hash_text(text: &Units<'_>, seed: u64) -> u32 {
    fn hash<T: Copy + Into<u64>>(units: &[T], seed: u64) -> u64 {
        let pack = |units: &[T]| units.iter().rev().fold(0, |all, &unit| all << 16 | unit.into());
        let (chunks, rest) = units.as_chunks::<4>();
        let start = mix(seed, units.len() as u64);
        mix(chunks.iter().fold(start, |hash, chunk| mix(hash, pack(chunk))), pack(rest))
    }
    let hash = text.with(|units| hash(units, seed), |units| hash(units, seed));
    (hash ^ hash >> 32) as u32
}

/// A key as stored: a number in its one form, `-0` as `0`. Two that are not strings are
/// one key exactly when their bits are the same.
#[inline(always)]
fn normalized(key: Val) -> Val {
    match key.as_num() {
        Some(_) if key.as_int().is_some() => key,
        // Matches -0 too: float patterns compare with ==.
        Some(0.0) => Val::int(0),
        // Arithmetic gives NaNs of either sign.
        Some(n) if n.is_nan() => Val::num_canonical(n),
        Some(n) => Val::num_compact(n),
        None => key,
    }
}

/// One of the seven ES2025 `Set.prototype` set-algebra methods.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SetOp {
    Union,
    Intersection,
    Difference,
    SymmetricDifference,
    IsSubsetOf,
    IsSupersetOf,
    IsDisjointFrom,
}

/// A step of a built-in iterator, not taken yet.
struct Step {
    /// `None` at the end.
    item: Option<Val>,
    /// The slot that holds how far the iterator is, and what it becomes.
    slot: usize,
    to: Val,
    /// The store the iterator leaves.
    unpin: Option<u32>,
}

/// The entry a `for...of` that goes on at `next` is at.
fn walked_at(next: Val) -> u32 {
    (next.as_num().unwrap_or(1.0) as u32).saturating_sub(1)
}

impl Heap {
    /// Runs `op` on two plain `Set` stores (`this_store`, `other_store`), returning the
    /// result store (`Ok(val)`) for set-returning ops or a boolean (`Err(bool)`) for
    /// predicates.
    pub(crate) fn set_store_op(
        &mut self,
        pool: Pool<'_>,
        op: SetOp,
        this_store: Val,
        other_store: Val,
    ) -> Result<Result<Val, bool>, RunError> {
        let same = this_store == other_store;
        if same {
            return Ok(match op {
                SetOp::Union | SetOp::Intersection => Ok(self.collection_copy(pool, this_store, 1)?),
                SetOp::Difference | SetOp::SymmetricDifference => Ok(self.collection_new(1)?),
                SetOp::IsSubsetOf | SetOp::IsSupersetOf => Err(true),
                SetOp::IsDisjointFrom => Err(self.collection_size(this_store)? == 0),
            });
        }
        let (this_index, _) = self.store(this_store)?;
        let (other_index, _) = self.store(other_store)?;
        let this_size = self.collection_size(this_store)?;
        let other_size = self.collection_size(other_store)?;
        let this_len = self.arrays.items[this_index as usize].len;
        let other_len = self.arrays.items[other_index as usize].len;
        Ok(match op {
            SetOp::Union => {
                let out = self.collection_copy(pool, this_store, 1)?;
                for at in 0..other_len {
                    let key = self.element_at(other_index, at);
                    if key != Val::HOLE {
                        self.collection_set(pool, out, key, key)?;
                    }
                }
                Ok(out)
            }
            SetOp::Intersection => {
                let out = self.collection_new_with(1, this_size.min(other_size) as usize)?;
                if this_size <= other_size {
                    for at in 0..this_len {
                        let key = self.element_at(this_index, at);
                        if key != Val::HOLE && self.collection_has(pool, other_store, key)? {
                            self.collection_set(pool, out, key, key)?;
                        }
                    }
                } else {
                    for at in 0..other_len {
                        let key = self.element_at(other_index, at);
                        if key != Val::HOLE && self.collection_has(pool, this_store, key)? {
                            self.collection_set(pool, out, key, key)?;
                        }
                    }
                }
                Ok(out)
            }
            SetOp::Difference => {
                let out = self.collection_copy(pool, this_store, 1)?;
                if this_size <= other_size {
                    for at in 0..this_len {
                        let key = self.element_at(this_index, at);
                        if key != Val::HOLE && self.collection_has(pool, other_store, key)? {
                            self.collection_delete(pool, out, key)?;
                        }
                    }
                } else {
                    for at in 0..other_len {
                        let key = self.element_at(other_index, at);
                        if key != Val::HOLE {
                            self.collection_delete(pool, out, key)?;
                        }
                    }
                }
                Ok(out)
            }
            SetOp::SymmetricDifference => {
                let out = self.collection_copy(pool, this_store, 1)?;
                for at in 0..other_len {
                    let key = self.element_at(other_index, at);
                    if key == Val::HOLE {
                        continue;
                    }
                    if self.collection_has(pool, this_store, key)? {
                        self.collection_delete(pool, out, key)?;
                    } else {
                        self.collection_set(pool, out, key, key)?;
                    }
                }
                Ok(out)
            }
            SetOp::IsSubsetOf => {
                if this_size > other_size {
                    return Ok(Err(false));
                }
                for at in 0..this_len {
                    let key = self.element_at(this_index, at);
                    if key != Val::HOLE && !self.collection_has(pool, other_store, key)? {
                        return Ok(Err(false));
                    }
                }
                Err(true)
            }
            SetOp::IsSupersetOf => {
                if this_size < other_size {
                    return Ok(Err(false));
                }
                for at in 0..other_len {
                    let key = self.element_at(other_index, at);
                    if key != Val::HOLE && !self.collection_has(pool, this_store, key)? {
                        return Ok(Err(false));
                    }
                }
                Err(true)
            }
            SetOp::IsDisjointFrom => {
                let (walk_index, walk_len, probe_store) = if this_size <= other_size {
                    (this_index, this_len, other_store)
                } else {
                    (other_index, other_len, this_store)
                };
                for at in 0..walk_len {
                    let key = self.element_at(walk_index, at);
                    if key != Val::HOLE && self.collection_has(pool, probe_store, key)? {
                        return Ok(Err(false));
                    }
                }
                Err(true)
            }
        })
    }

    /// A new, empty store with `stride` elements per entry.
    pub(crate) fn collection_new(&mut self, stride: u32) -> Result<Val, RunError> {
        self.collection_new_with(stride, 0)
    }

    /// A new, empty store with `stride` elements per entry and room for `cap` entries.
    pub(crate) fn collection_new_with(&mut self, stride: u32, cap: usize) -> Result<Val, RunError> {
        let stride = stride.clamp(1, 2);
        // Cap pre-allocation so a huge source or a Set of duplicates does not waste much.
        let cap = cap.min(4096);
        let store = self.new_array_reserving(std::iter::empty(), cap * stride as usize)?;
        let V::Array(index) = store.unpack() else {
            unreachable!("new_array makes an array")
        };
        self.arrays.items[index as usize].flags |= COLLECTION;
        let mut collection = Collection { stride, ..Collection::default() };
        if cap > SMALL as usize {
            collection.make_table(cap as u32);
        }
        let record = self.stores.alloc(collection);
        self.stores.bind(index, record);
        Ok(store)
    }

    /// A new, empty store that holds its keys weakly.
    pub(crate) fn weak_collection(&mut self, stride: u32) -> Result<Val, RunError> {
        let store = self.collection_new(stride)?;
        let (_, record) = self.store(store)?;
        self.stores.get_mut(record).holds = Holds::Weak;
        Ok(store)
    }

    /// A new store for a registry's cells, of `stride` elements each.
    pub(super) fn cells_collection(&mut self, stride: u32) -> Result<Val, RunError> {
        let store = self.collection_new(1)?;
        let (_, record) = self.store(store)?;
        let collection = self.stores.get_mut(record);
        (collection.holds, collection.stride) = (Holds::Cells, stride);
        collection.cells = Some(Box::default());
        Ok(store)
    }

    /// The array index of `store`, which must hold as `holds` says.
    pub(super) fn weak_store(&self, store: Val, holds: Holds) -> Result<u32, RunError> {
        let (index, record) = self.store(store)?;
        if self.stores.get(record).holds != holds {
            return Err(RunError::Fault(Fault::Incompatible));
        }
        Ok(index)
    }

    /// How array `index` holds its entries.
    pub(super) fn holds(&self, index: u32) -> Holds {
        self.stores.record_of(index).map_or(Holds::Strong, |record| self.stores.get(record).holds)
    }

    fn of_store(&mut self, index: u32) -> &mut Collection {
        let record = self.stores.record_of(index).expect("a store has a record");
        self.stores.get_mut(record)
    }

    pub(super) fn stride(&self, index: u32) -> u32 {
        self.stores.record_of(index).map_or(1, |record| self.stores.get(record).stride)
    }

    pub(super) fn cells(&mut self, index: u32) -> &mut Cells {
        self.of_store(index).cells.get_or_insert_default()
    }

    /// Notes that `WeakRef` store `index` keeps its target in `turn`: false if it did.
    pub(super) fn kept_in(&mut self, index: u32, turn: u32) -> bool {
        std::mem::replace(&mut self.of_store(index).kept, turn) != turn
    }

    /// An entry was put in store `index`, which has no table.
    pub(super) fn entry_added(&mut self, index: u32) {
        self.of_store(index).live += 1;
    }

    /// The collector made `count` entries of store `index` holes.
    pub(super) fn entries_dropped(&mut self, index: u32, count: u32) {
        let collection = self.of_store(index);
        collection.live -= count;
        if collection.live == 0 && collection.pins == 0 {
            collection.table = Vec::new();
            collection.used = 0;
            self.arrays.items[index as usize].len = 0;
        }
    }

    /// The array index and record of `store`, which must be a collection's.
    fn store(&self, store: Val) -> Result<(u32, u32), RunError> {
        match store.unpack() {
            V::Array(index) => match self.stores.record_of(index) {
                Some(record) => Ok((index, record)),
                None => Err(RunError::Fault(Fault::Incompatible)),
            },
            _ => Err(RunError::Fault(Fault::Incompatible)),
        }
    }

    /// The hash of `key`, which is [normalized]: equal keys have the same.
    #[inline(always)]
    fn key_hash(&self, pool: Pool<'_>, key: Val) -> u32 {
        let seed = self.stores.seed;
        match key.unpack() {
            V::Str(text) => hash_text(&units(pool, self, text), seed),
            V::Num(n) if key.as_int().is_none() => {
                let hash = mix(seed, n.to_bits());
                (hash ^ hash >> 32) as u32
            }
            // What tells these apart is in the low bits, often counted up one by one: times
            // an odd number no program knows, such keys lie far apart in the table.
            _ => (key.raw_bits().wrapping_mul(seed | 1) >> 32) as u32,
        }
    }

    /// Whether `a` and `b`, whose bits differ, are one text.
    #[inline(always)]
    fn same_text(&self, pool: Pool<'_>, a: Val, b: Val) -> bool {
        #[inline(never)]
        fn compare(heap: &Heap, pool: Pool<'_>, a: Val, b: Val) -> bool {
            matches!((a.unpack(), b.unpack()), (V::Str(x), V::Str(y)) if units(pool, heap, x) == units(pool, heap, y))
        }
        quick_eq(a, b).unwrap_or_else(|| compare(self, pool, a, b))
    }

    /// The position of `key`, which is [normalized], in store `index`, if it is there; else
    /// its hash, where the store has a table.
    #[inline(always)]
    fn position(&mut self, pool: Pool<'_>, index: u32, record: u32, key: Val) -> Result<u32, u32> {
        let collection = self.stores.get(record);
        let (rec, stride) = (self.arrays.items[index as usize], collection.stride);
        let is_str = matches!(key.unpack(), V::Str(_));
        if collection.table.is_empty() {
            let entries = &self.slots.data[rec.start as usize..(rec.start + rec.len) as usize];
            let entries = || entries.iter().step_by(stride as usize);
            // Usually it is the very value that was stored.
            let mut found = entries().position(|&entry| entry == key);
            if found.is_none() && is_str {
                let short = key.is_short_str();
                found = entries().position(|&entry| !(short && entry.is_short_str()) && self.same_text(pool, key, entry));
            }
            return found.map(|at| at as u32).ok_or(0);
        }
        if is_str {
            let (memo_record, memo_bits, memo_at) = self.stores.memo;
            if memo_record == record && memo_bits == key.raw_bits() {
                return Ok(memo_at);
            }
        }
        let hash = self.key_hash(pool, key);
        let mask = collection.table.len() - 1;
        let mut i = hash as usize & mask;
        loop {
            let place = collection.table[i];
            if place.at == EMPTY.at {
                return Err(hash);
            }
            if place.hash == hash {
                let entry = self.slots.data[(rec.start + place.at * stride) as usize];
                if entry == key || is_str && self.same_text(pool, key, entry) {
                    if is_str {
                        self.stores.memo = (record, key.raw_bits(), place.at);
                    }
                    return Ok(place.at);
                }
            }
            i = (i + 1) & mask;
        }
    }

    /// Makes the table of store `index` anew, from its entries.
    fn make_index(&mut self, pool: Pool<'_>, index: u32, record: u32) {
        let mut collection = std::mem::take(self.stores.get_mut(record));
        let rec = self.arrays.items[index as usize];
        let stride = collection.stride;
        let entries = rec.len / stride;
        // The hashes an old table has need no making.
        let old = std::mem::take(&mut collection.table);
        collection.make_table(collection.live + 1);
        let key = |at: u32| self.slots.data[(rec.start + at * stride) as usize];
        if old.is_empty() {
            for at in (0..entries).filter(|&at| key(at) != Val::HOLE) {
                collection.insert(Place { hash: self.key_hash(pool, key(at)), at });
            }
        } else {
            for place in old {
                if place.at != EMPTY.at && key(place.at) != Val::HOLE {
                    collection.insert(place);
                }
            }
        }
        *self.stores.get_mut(record) = collection;
    }

    fn element_at(&self, index: u32, at: u32) -> Val {
        let rec: ArrayRec = self.arrays.items[index as usize];
        self.slots.data[(rec.start + at) as usize]
    }

    /// `map.get(key)`: the value, or `undefined`.
    pub(crate) fn collection_get(
        &mut self,
        pool: Pool<'_>,
        store: Val,
        key: Val,
    ) -> Result<Val, RunError> {
        let (index, record) = self.store(store)?;
        let stride = self.stores.get(record).stride;
        Ok(match self.position(pool, index, record, normalized(key)) {
            Ok(at) => self.element_at(index, at * stride + stride - 1),
            Err(_) => Val::UNDEFINED,
        })
    }

    /// `has(key)`.
    pub(crate) fn collection_has(
        &mut self,
        pool: Pool<'_>,
        store: Val,
        key: Val,
    ) -> Result<bool, RunError> {
        let (index, record) = self.store(store)?;
        Ok(self.position(pool, index, record, normalized(key)).is_ok())
    }

    /// Puts `key`, and `value` when there is one, after the entries of store `index`.
    #[inline(always)]
    fn append_entry(&mut self, index: u32, key: Val, value: Option<Val>) -> Result<(), RunError> {
        let rec = self.arrays.items[index as usize];
        let len = rec.len + 1 + u32::from(value.is_some());
        if len > rec.capacity {
            // Entries are read from the record: a store is never sparse.
            if len > MAX_ARRAY {
                return Err(RunError::Fault(Fault::ArrayTooLong));
            }
            self.set_len(index, len)?;
        }
        let made = &mut self.arrays.items[index as usize];
        // Every new element is written here: no holes.
        made.len = len;
        made.flags = rec.flags;
        let end = (made.start + rec.len) as usize;
        self.slots.data[end] = key;
        if let Some(value) = value {
            self.slots.data[end + 1] = value;
        }
        Ok(())
    }

    /// `map.set(key, value)` or `set.add(key)`: replaces the value of a key that is
    /// there, else appends an entry.
    pub(crate) fn collection_set(
        &mut self,
        pool: Pool<'_>,
        store: Val,
        key: Val,
        value: Val,
    ) -> Result<(), RunError> {
        let (index, record) = self.store(store)?;
        let stride = self.stores.get(record).stride;
        let key = normalized(key);
        let hash = match self.position(pool, index, record, key) {
            Ok(at) => {
                if stride == 2 {
                    self.set_element(index, at * 2 + 1, value)?;
                }
                return Ok(());
            }
            Err(hash) => hash,
        };
        self.squeeze(index, record);
        let len = self.arrays.items[index as usize].len;
        let at = len / stride;
        self.append_entry(index, key, (stride == 2).then_some(value))?;
        let collection = self.stores.get_mut(record);
        collection.live += 1;
        if collection.table.is_empty() {
            if at >= SMALL {
                self.make_index(pool, index, record);
            }
        } else if collection.is_full() {
            // Full of deleted entries' places as well: those go.
            collection.insert(Place { hash, at });
            self.make_index(pool, index, record);
        } else {
            collection.insert(Place { hash, at });
        }
        Ok(())
    }

    /// Appends `item` to group `key` of a plain `Map` (`Map.groupBy`), using SameValueZero
    /// with `-0` normalized to `+0`.
    pub(crate) fn map_group_add(
        &mut self,
        pool: Pool<'_>,
        map: Val,
        key: Val,
        item: Val,
    ) -> Result<(), RunError> {
        let V::Object(obj_index) = map.unpack() else {
            return Err(RunError::Fault(Fault::NotObject));
        };
        let start = self.object(obj_index)?.start as usize;
        let store = self.store_at(start, MAP_STORE)?;
        let (index, record) = self.store(store)?;
        let key = normalized(key);
        if let Ok(at) = self.position(pool, index, record, key) {
            let arr = self.element_at(index, at * 2 + 1);
            return self.push_item(arr, item);
        }
        let arr = self.new_array_reserving(std::iter::once(item), 4)?;
        self.collection_set(pool, store, key, arr)
    }

    /// [`Heap::map_group_add`] without allocating or comparing strings: for an existing
    /// group whose array has room. `None`, with nothing done, otherwise.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn map_group_add_fast(&mut self, map: Val, key: Val, item: Val) -> Option<()> {
        let obj_index = map.as_object()?;
        let store = *self.slots.data.get(self.objects.get(obj_index)?.start as usize)?;
        let index = store.as_array()?;
        let record = self.stores.record_of(index)?;
        let collection = self.stores.get(record);
        let rec = *self.arrays.get(index)?;
        let key = normalized(key);
        let is_str = matches!(key.unpack(), V::Str(_));
        let at = if collection.table.is_empty() {
            let start = rec.start as usize;
            let len = rec.len as usize;
            let entries = self.slots.data.get(start..start + len)?;
            let mut found = None;
            let mut i = 0;
            while i < len {
                if *entries.get(i)? == key {
                    found = Some((i / 2) as u32);
                    break;
                }
                i += 2;
            }
            found?
        } else if is_str {
            let (memo_record, memo_bits, memo_at) = self.stores.memo;
            if memo_record == record && memo_bits == key.raw_bits() {
                memo_at
            } else {
                return None;
            }
        } else {
            let seed = self.stores.seed;
            let hash = match key.unpack() {
                V::Num(n) if key.as_int().is_none() => {
                    let h = mix(seed, n.to_bits());
                    (h ^ h >> 32) as u32
                }
                _ => (key.raw_bits().wrapping_mul(seed | 1) >> 32) as u32,
            };
            let mask = collection.table.len().checked_sub(1)?;
            let mut i = hash as usize & mask;
            loop {
                let place = *collection.table.get(i)?;
                if place.at == EMPTY.at {
                    return None;
                }
                if place.hash == hash {
                    let entry = *self.slots.data.get((rec.start + place.at * 2) as usize)?;
                    if entry == key {
                        break place.at;
                    }
                }
                i = (i + 1) & mask;
            }
        };
        let arr = *self.slots.data.get((rec.start + at * 2 + 1) as usize)?;
        self.push_fast(arr, item).map(|_| ())
    }

    /// `delete(key)`: whether it was there. The entry becomes a hole.
    pub(crate) fn collection_delete(
        &mut self,
        pool: Pool<'_>,
        store: Val,
        key: Val,
    ) -> Result<bool, RunError> {
        let (index, record) = self.store(store)?;
        let Ok(at) = self.position(pool, index, record, normalized(key)) else {
            return Ok(false);
        };
        self.stores.forget_memo();
        let collection = self.stores.get_mut(record);
        collection.live -= 1;
        let stride = collection.stride;
        let rec = self.arrays.items[index as usize];
        let from = (rec.start + at * stride) as usize;
        self.slots.data[from..from + stride as usize].fill(Val::HOLE);
        Ok(true)
    }

    /// A new store with the live entries of `source`, in order, holes skipped.
    pub(crate) fn collection_copy(&mut self, pool: Pool<'_>, source: Val, stride: u32) -> Result<Val, RunError> {
        let (src_index, src_record) = self.store(source)?;
        let dest = self.collection_new(stride)?;
        let (dest_index, dest_record) = self.store(dest)?;
        let live = self.stores.get(src_record).live;
        if live == 0 {
            return Ok(dest);
        }
        self.set_len(dest_index, live * stride)?;
        let src = self.arrays.items[src_index as usize];
        let entries = src.len / stride;
        if live == entries {
            let dest_start = self.arrays.items[dest_index as usize].start as usize;
            let src_start = src.start as usize;
            let n = (live * stride) as usize;
            self.slots.data.copy_within(src_start..src_start + n, dest_start);
            let source = self.stores.get(src_record);
            let (table, used) = (source.table.clone(), source.used);
            let collection = self.stores.get_mut(dest_record);
            (collection.table, collection.used, collection.live) = (table, used, live);
            return Ok(dest);
        }
        let mut kept = 0u32;
        for at in 0..entries {
            let key = self.element_at(src_index, at * stride);
            if key == Val::HOLE {
                continue;
            }
            let dest_start = self.arrays.items[dest_index as usize].start as usize;
            self.slots.data[dest_start + (kept * stride) as usize] = key;
            if stride == 2 {
                self.slots.data[dest_start + (kept * stride) as usize + 1] =
                    self.element_at(src_index, at * stride + 1);
            }
            kept += 1;
        }
        self.stores.get_mut(dest_record).live = kept;
        if kept > SMALL {
            self.make_index(pool, dest_index, dest_record);
        }
        Ok(dest)
    }

    /// `clear()`.
    pub(crate) fn collection_clear(&mut self, store: Val) -> Result<(), RunError> {
        let (index, record) = self.store(store)?;
        self.stores.forget_memo();
        let collection = self.stores.get_mut(record);
        collection.table.clear();
        collection.used = 0;
        collection.live = 0;
        let pins = collection.pins;
        let rec = self.arrays.items[index as usize];
        if pins == 0 {
            self.arrays.items[index as usize].len = 0;
        } else {
            let start = rec.start as usize;
            self.slots.data[start..start + rec.len as usize].fill(Val::HOLE);
        }
        Ok(())
    }

    /// `size`.
    pub(crate) fn collection_size(&self, store: Val) -> Result<u32, RunError> {
        let (_, record) = self.store(store)?;
        Ok(self.stores.get(record).live)
    }

    /// The first entry at or after position `from` that is not a hole, or `-1` past
    /// the end.
    pub(crate) fn collection_next(&self, store: Val, from: Val) -> Result<f64, RunError> {
        let (index, record) = self.store(store)?;
        Ok(self.next_live(index, self.stores.get(record).stride, from))
    }

    /// Where a `for...of` over `store`, whose next entry is at `from` or later, goes on after
    /// it; `undefined` when there is none.
    #[inline]
    pub(crate) fn walk_next(&self, store: Val, from: Val) -> Result<Val, RunError> {
        let (index, record) = self.store(store)?;
        let at = self.next_live(index, self.stores.get(record).stride, from);
        Ok(if at < 0.0 { Val::UNDEFINED } else { Val::num(at + 1.0) })
    }

    /// What the entry before position `next` of `store` gives a `for...of` when that takes no
    /// new array: a `Set`'s value, or a `Map`'s `[key, value]` in `pair`, an array only a
    /// pattern reads.
    #[inline]
    pub(crate) fn walked_item(&mut self, store: Val, next: Val, pair: Val) -> Result<Option<Val>, RunError> {
        let (index, record) = self.store(store)?;
        let stride = self.stores.get(record).stride;
        let from = (self.array(index)?.start + walked_at(next) * stride) as usize;
        if stride == 1 {
            return Ok(Some(self.slots.data[from]));
        }
        // A program's own array iterator would get to see it.
        if let V::Array(made) = pair.unpack()
            && self.array_iteration_holds()
        {
            let to = self.array(made)?.start as usize;
            self.slots.data.copy_within(from..from + 2, to);
            return Ok(Some(pair));
        }
        Ok(None)
    }

    /// The new `[key, value]` of a `Map` where [Heap::walked_item] has none.
    pub(crate) fn walked_entry(&mut self, store: Val, next: Val) -> Result<Val, RunError> {
        let (index, record) = self.store(store)?;
        self.collection_item(index, self.stores.get(record).stride, walked_at(next), 4)
    }

    /// A pair for [Heap::walked_item] to write to; `undefined` for a `Set`.
    pub(crate) fn walked_pair(&mut self, store: Val) -> Result<Val, RunError> {
        let (_, record) = self.store(store)?;
        match self.stores.get(record).stride {
            2 => self.new_array([Val::UNDEFINED; 2].into_iter()),
            _ => Ok(Val::UNDEFINED),
        }
    }

    /// 0 while what `store` belongs to iterates as the prelude defines it, else the stride.
    pub(crate) fn changed_iteration(&self, store: Val) -> Result<u32, RunError> {
        let (_, record) = self.store(store)?;
        let stride = self.stores.get(record).stride;
        let holds = if stride == 2 { self.map_iteration_holds() } else { self.set_iteration_holds() };
        Ok(if holds { 0 } else { stride })
    }

    /// The first live entry of store `index` at or after `from`, or `-1`.
    fn next_live(&self, index: u32, stride: u32, from: Val) -> f64 {
        let rec = self.arrays.items[index as usize];
        let entries = rec.len / stride;
        let mut at = from.as_num().unwrap_or(0.0).max(0.0) as u32;
        while at < entries {
            if self.slots.data[(rec.start + at * stride) as usize] != Val::HOLE {
                return f64::from(at);
            }
            at += 1;
        }
        -1.0
    }

    /// The store, position and kind slots of `iterator`, a `Map`'s or a `Set`'s.
    /// `None` when it is not one.
    fn stepped_slots(&mut self, pool: Pool<'_>, iterator: Val) -> Result<Option<(usize, usize, usize)>, RunError> {
        let Some(rec) = iterator.as_object().and_then(|index| self.objects.get(index)) else {
            return Ok(None);
        };
        if rec.is_proxy() {
            return Ok(None);
        }
        let (shape, start) = (rec.shape, rec.start);
        if self.stepped.0 != shape {
            let mut slots = [0; 3];
            for (slot, symbol) in slots.iter_mut().zip([super::STORE_SLOT, super::NEXT_INDEX_SLOT, super::KIND_SLOT]) {
                let atom = self.key(pool, self.intrinsics[symbol])?;
                let Some((at, _)) = self.shapes.property(shape, atom) else {
                    return Ok(None);
                };
                *slot = at;
            }
            self.stepped = (shape, slots);
        }
        let [iterated, next_index, kind] = self.stepped.1.map(|slot| (start + slot) as usize);
        Ok(Some((iterated, next_index, kind)))
    }

    /// The item at live entry `at` of store `index`, as an iterator of `kind` gives it.
    fn collection_item(&mut self, index: u32, stride: u32, at: u32, kind: u32) -> Result<Val, RunError> {
        let first = self.array(index)?.start + at * stride;
        let (key, value) = (self.slots.data[first as usize], self.slots.data[(first + stride - 1) as usize]);
        match kind / 2 {
            0 => Ok(key),
            1 => Ok(value),
            _ => self.new_array([key, value].into_iter()),
        }
    }

    /// What `iterator` goes over, its position and where its slots start, when it has just
    /// what the prelude gives one like `sample`: what it goes over, its position and, an
    /// array's, its kind, in the order its constructor adds them.
    fn plain_steps(&self, iterator: Val, sample: usize) -> Option<(Val, u32, usize)> {
        let rec = self.objects.get(iterator.as_object()?)?;
        let made = self.objects.get(self.intrinsics[sample].as_object()?)?;
        if rec.shape != made.shape {
            return None;
        }
        let start = rec.start as usize;
        Some((self.slots.data[start], self.slots.data[start + 1].as_num()? as u32, start))
    }

    /// The result object of `step`, which then counts. `None`, with nothing done, without
    /// a step or room.
    fn step_result(&mut self, step: Option<Step>) -> Option<Val> {
        let step = step?;
        let result = self.iterator_result(step.item.unwrap_or(Val::UNDEFINED), step.item.is_none())?;
        self.take_step(&step);
        Some(result)
    }

    fn take_step(&mut self, step: &Step) {
        self.slots.data[step.slot] = step.to;
        if let Some(record) = step.unpin {
            self.unpin(record);
        }
    }

    /// Whether `next` is that of the arrays', maps' or sets' iterators.
    #[inline(always)]
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) fn is_builtin_next(&self, next: Val) -> bool {
        next != Val::UNDEFINED && [super::ARRAY_ITERATOR_NEXT, super::MAP_ITERATOR_NEXT, super::SET_ITERATOR_NEXT].iter().any(|&which| self.intrinsics[which] == next)
    }

    /// What `next.call(iterator)` gives, without its result object: an item, or `None` at the
    /// end. `Err(())`, with nothing done, when only the prelude's can tell. `next`: see
    /// [Heap::is_builtin_next].
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) fn step_builtin(&mut self, pool: Pool<'_>, iterator: Val, next: Val) -> Result<Result<Option<Val>, ()>, RunError> {
        let step = if next == self.intrinsics[super::MAP_ITERATOR_NEXT] {
            self.next_in_collection(pool, iterator, 2)?
        } else if next == self.intrinsics[super::SET_ITERATOR_NEXT] {
            self.next_in_collection(pool, iterator, 1)?
        } else {
            self.next_in_array(iterator)?
        };
        let Some(step) = step else { return Ok(Err(())) };
        self.take_step(&step);
        Ok(Ok(step.item))
    }

    /// `next()` of `iterator`, an array's over an array. `None`, with nothing done, when
    /// only the prelude's can tell.
    pub(crate) fn array_step(&mut self, iterator: Val) -> Result<Option<Val>, RunError> {
        let step = self.next_in_array(iterator)?;
        Ok(self.step_result(step))
    }

    fn next_in_array(&mut self, iterator: Val) -> Result<Option<Step>, RunError> {
        let Some((items, at, start)) = self.plain_steps(iterator, super::PLAIN_ARRAY_ITERATOR) else {
            return Ok(None);
        };
        let ended = match items.unpack() {
            V::Undefined => true,
            V::Array(index) => at >= self.len_of(index, &self.array(index)?),
            _ => return Ok(None),
        };
        if ended {
            return Ok(Some(Step { item: None, slot: start, to: Val::UNDEFINED, unpin: None }));
        }
        let kind = self.slots.data[start + 2].as_num().unwrap_or(0.0);
        let index = Val::count(at);
        let item = if kind == 1.0 {
            index
        } else {
            // A hole or an accessor is the prelude's to read.
            let Some(value) = self.array_element(items, index) else {
                return Ok(None);
            };
            if kind == 0.0 { value } else { self.new_array([index, value].into_iter())? }
        };
        Ok(Some(Step { item: Some(item), slot: start + 1, to: Val::count(at + 1), unpin: None }))
    }

    /// `next()` of `iterator`, a string's, likewise.
    pub(crate) fn string_step(&mut self, pool: Pool<'_>, iterator: Val) -> Result<Option<Val>, RunError> {
        let Some((text, at, start)) = self.plain_steps(iterator, super::PLAIN_STRING_ITERATOR) else {
            return Ok(None);
        };
        let (from, mut size, mut s) = (at as usize, 0, None);
        if let V::Str(own) = text.unpack() {
            let units = crate::value::units(pool, self, own);
            let half = |at: usize, first: u16| units.get(at).is_some_and(|unit| unit & 0xfc00 == first);
            if from < units.len() {
                size = 1 + usize::from(half(from, 0xd800) && half(from + 1, 0xdc00));
                s = Some(own);
            }
        } else if text != Val::UNDEFINED {
            return Ok(None);
        }
        let result = match s {
            Some(s) => {
                let item = self.substring(pool, s, from, from + size)?;
                self.iterator_result(item, false)
            }
            None => self.iterator_result(Val::UNDEFINED, true),
        };
        if result.is_some() {
            match s {
                Some(_) => self.slots.data[start + 1] = Val::count(at + size as u32),
                None => self.slots.data[start] = Val::UNDEFINED,
            }
        }
        Ok(result)
    }

    /// `next()` of `iterator`, a `Map`'s (`stride` 2) or a `Set`'s (1), as the prelude's
    /// `stepCollection` has it. `None`, with nothing done, when it is not one.
    pub(crate) fn collection_step(&mut self, pool: Pool<'_>, iterator: Val, stride: u32) -> Result<Option<Val>, RunError> {
        let step = self.next_in_collection(pool, iterator, stride)?;
        Ok(self.step_result(step))
    }

    fn next_in_collection(&mut self, pool: Pool<'_>, iterator: Val, stride: u32) -> Result<Option<Step>, RunError> {
        let Some((iterated, next_index, kind)) = self.stepped_slots(pool, iterator)? else {
            return Ok(None);
        };
        // `kind * 2 + stride - 1`: see `CollectionIterator`.
        let kind = self.slots.data[kind].as_num().unwrap_or(0.0) as u32;
        if kind % 2 + 1 != stride {
            return Ok(None);
        }
        let ended = |unpin| Step { item: None, slot: iterated, to: Val::UNDEFINED, unpin };
        let store = self.slots.data[iterated];
        if store == Val::UNDEFINED {
            return Ok(Some(ended(None)));
        }
        let (index, record) = self.store(store)?;
        let at = self.next_live(index, stride, self.slots.data[next_index]);
        if at < 0.0 {
            return Ok(Some(ended(Some(record))));
        }
        let at = at as u32;
        let item = self.collection_item(index, stride, at, kind)?;
        Ok(Some(Step { item: Some(item), slot: next_index, to: Val::count(at + 1), unpin: None }))
    }

    /// The first live entry at or after `from` of array `index`, a store of `stride`
    /// elements an entry: its position, key and value.
    #[inline(always)]
    pub(crate) fn entry_from(&self, index: u32, stride: u32, from: u32) -> Option<(u32, Val, Val)> {
        let elements = self.elements(index);
        let mut at = from;
        loop {
            let first = at as usize * stride as usize;
            let key = *elements.get(first)?;
            if key != Val::HOLE {
                return Some((at, key, *elements.get(first + stride as usize - 1)?));
            }
            at += 1;
        }
    }

    /// The store of `target`, a `Map` or, of `stride` 1, a `Set`: pinned, for a loop over it.
    pub(crate) fn pinned_store(&mut self, pool: Pool<'_>, target: Val, stride: u32) -> Result<Option<Val>, RunError> {
        let Some(store) = self.store_of(pool, target, if stride == 2 { MAP_STORE } else { SET_STORE })? else {
            return Ok(None);
        };
        self.collection_pin(store, Val::num(1.0))?;
        Ok(Some(store))
    }

    /// A loop over `store` is over. Nothing when it is not a store.
    pub(crate) fn unpin_store(&mut self, store: Val) {
        if let Ok((_, record)) = self.store(store) {
            self.unpin(record);
        }
    }

    /// An array of the live items of `store` from position `from`, as an iterator of `kind`
    /// gives them, at most `limit` of them. The position after the last item given, or `-1`
    /// when the store ended.
    pub(crate) fn collection_take(
        &mut self,
        store: Val,
        kind: u32,
        stride: u32,
        from: Val,
        limit: Option<usize>,
    ) -> Result<(Val, f64), RunError> {
        let (index, record) = self.store(store)?;
        let rec = self.array(index)?;
        let entries = rec.len / stride;
        let limit = limit.unwrap_or(usize::MAX);
        let first = (from.as_num().unwrap_or(0.0).max(0.0) as u32).min(entries);
        // Keys or values with nothing deleted: each entry's, at one stride.
        if kind / 2 < 2 && self.stores.get(record).live == entries {
            let count = limit.min((entries - first) as usize);
            let (out, to) = self.new_array_room(count, 0)?;
            let from = (rec.start + first * stride) as usize + if kind / 2 == 1 { stride as usize - 1 } else { 0 };
            if stride == 1 {
                self.slots.data.copy_within(from..from + count, to);
            } else if count > 0 {
                let Ok([source, out]) = self.slots.data.get_disjoint_mut([from..from + count * 2 - 1, to..to + count]) else {
                    return Err(RunError::Fault(Fault::ArrayRange));
                };
                for (slot, item) in out.iter_mut().zip(source.iter().step_by(2)) {
                    *slot = *item;
                }
            }
            return Ok((out, if count == limit { f64::from(first) + count as f64 } else { -1.0 }));
        }
        let (mut end, mut count) = (first, 0);
        while end < entries && count < limit {
            count += usize::from(self.slots.data[(rec.start + end * stride) as usize] != Val::HOLE);
            end += 1;
        }
        let (out, mut to) = self.new_array_room(count, 0)?;
        for at in first..end {
            let key = (rec.start + at * stride) as usize;
            if self.slots.data[key] == Val::HOLE {
                continue;
            }
            self.slots.data[to] = match kind / 2 {
                0 => self.slots.data[key],
                1 => self.slots.data[key + stride as usize - 1],
                _ => self.collection_item(index, stride, at, kind)?,
            };
            to += 1;
        }
        Ok((out, if count == limit { f64::from(end) } else { -1.0 }))
    }

    /// What spreading `iterator` gives, advancing it as `next` would: finished when the
    /// store ends, else left at the position after the last item. `None` when it is not
    /// a collection iterator of `stride`.
    pub(crate) fn collection_drain(
        &mut self,
        pool: Pool<'_>,
        iterator: Val,
        stride: u32,
        limit: Option<usize>,
    ) -> Result<Option<Val>, RunError> {
        let Some((iterated, next_index, kind_slot)) = self.stepped_slots(pool, iterator)? else {
            return Ok(None);
        };
        let kind = self.slots.data[kind_slot].as_num().unwrap_or(0.0) as u32;
        if kind % 2 + 1 != stride {
            return Ok(None);
        }
        let store = self.slots.data[iterated];
        if store == Val::UNDEFINED || limit == Some(0) {
            return Ok(Some(self.new_array(std::iter::empty())?));
        }
        let from = self.slots.data[next_index];
        let (items, next) = self.collection_take(store, kind, stride, from, limit)?;
        if next < 0.0 {
            self.slots.data[iterated] = Val::UNDEFINED;
            let (_, record) = self.store(store)?;
            self.unpin(record);
        } else {
            self.slots.data[next_index] = Val::count(next as u32);
        }
        Ok(Some(items))
    }

    /// `Map.prototype.values` (`set` false) or `Set.prototype.values` (`set` true), and
    /// the other kinds: an iterator like the sample, with this collection's store pinned.
    /// `None` when the receiver is not one, or the sample is not what `new` would make.
    pub(crate) fn builtin_collection_iterator(
        &mut self,
        pool: Pool<'_>,
        target: Val,
        set: bool,
        kind: u32,
    ) -> Result<Option<Val>, RunError> {
        let (store_kind, sample, stride) = if set {
            (SET_STORE, PLAIN_SET_ITERATOR, 1)
        } else {
            (MAP_STORE, PLAIN_MAP_ITERATOR, 2)
        };
        let Some(store) = self.store_of(pool, target, store_kind)? else {
            return Ok(None);
        };
        // `kind * 2 + stride - 1`: see `CollectionIterator`.
        let encoded = f64::from(kind * 2 + stride - 1);
        let Some(made) = self.made_iterator(sample, store, encoded) else {
            return Ok(None);
        };
        self.collection_pin(store, Val::num(1.0))?;
        Ok(Some(made))
    }

    /// `Array.prototype.values` and the other kinds, for a real array only.
    /// `None` for a proxy, a typed array, a primitive or an array-like.
    pub(crate) fn builtin_array_iterator(&mut self, target: Val, kind: u32) -> Option<Val> {
        if !matches!(target.unpack(), V::Array(_)) {
            return None;
        }
        self.made_iterator(PLAIN_ARRAY_ITERATOR, target, f64::from(kind))
    }

    /// An object with `sample`'s structure: `held`, position 0, `kind`.
    /// `None` without a sample or without room.
    fn made_iterator(&mut self, sample: usize, held: Val, kind: f64) -> Option<Val> {
        let sample = self.objects.get(self.intrinsics[sample].as_object()?).copied()?;
        if sample.is_proxy() || self.shapes.len(sample.shape) != 3 {
            return None;
        }
        let made = self.try_new_object_with(sample.shape, 3, sample.made_func)?;
        let start = self.objects.get(made.as_object()?)?.start as usize;
        // The order the constructors add them in: no program can reach a sample.
        self.slots.data[start..start + 3].copy_from_slice(&[held, Val::count(0), Val::num(kind)]);
        Some(made)
    }

    /// `{ value, done }`; `None` without room, for the prelude to make it.
    fn iterator_result(&mut self, value: Val, done: bool) -> Option<Val> {
        let shape = self.objects.get(self.intrinsics[super::PLAIN_RESULT].as_object()?)?.shape;
        let made = self.try_new_object_with(shape, 2, super::NO_MADE_FUNC)?;
        let start = self.objects.get(made.as_object()?)?.start as usize;
        self.slots.data[start] = value;
        self.slots.data[start + 1] = Val::bool(done);
        Some(made)
    }

    /// `{ value, done }` as own data properties, so no setter on `Object.prototype` runs;
    /// for when [Heap::iterator_result] has no room.
    pub(crate) fn new_iterator_result(&mut self, pool: Pool<'_>, value: Val, done: bool) -> Result<Val, RunError> {
        if let Some(made) = self.iterator_result(value, done) {
            return Ok(made);
        }
        let made = self.new_object(2)?;
        let done_atom = self.atom(pool, &['d', 'o', 'n', 'e'].map(|unit| unit as u16));
        self.define(pool, made, crate::value::VALUE, value, shape::DATA)?;
        self.define(pool, made, done_atom, Val::bool(done), shape::DATA)?;
        Ok(made)
    }

    /// An iterator starts (`delta` 1) or ends (`-1`) on `store`.
    pub(crate) fn collection_pin(&mut self, store: Val, delta: Val) -> Result<(), RunError> {
        let (_, record) = self.store(store)?;
        if delta.as_num().is_some_and(|d| d > 0.0) {
            self.stores.get_mut(record).pins += 1;
        } else {
            self.unpin(record);
        }
        Ok(())
    }

    fn unpin(&mut self, record: u32) {
        let collection = self.stores.get_mut(record);
        collection.pins = collection.pins.saturating_sub(1);
    }

    /// Squeezes the holes out of store `index` when they are at least three quarters of
    /// the entries and no iterator runs. Positions change, so the table is made again
    /// from the old one, with the new position of each.
    fn squeeze(&mut self, index: u32, record: u32) {
        let collection = self.stores.get(record);
        let stride = collection.stride;
        let rec = self.arrays.items[index as usize];
        let entries = rec.len / stride;
        if collection.pins > 0 || entries < 16 || entries < collection.live.saturating_mul(4) {
            return;
        }
        self.stores.forget_memo();
        let start = rec.start as usize;
        let mut kept = 0u32;
        let mut remap = vec![EMPTY.at; entries as usize];
        for at in 0..entries {
            let from = start + (at * stride) as usize;
            if self.slots.data[from] == Val::HOLE {
                continue;
            }
            if kept != at {
                let to = start + (kept * stride) as usize;
                self.slots
                    .data
                    .copy_within(from..from + stride as usize, to);
            }
            remap[at as usize] = kept;
            kept += 1;
        }
        self.arrays.items[index as usize].len = kept * stride;
        let collection = self.stores.get_mut(record);
        let old = std::mem::take(&mut collection.table);
        if kept <= SMALL {
            return;
        }
        collection.make_table(kept + 1);
        for place in old {
            if place.at != EMPTY.at && remap[place.at as usize] != EMPTY.at {
                collection.insert(Place { hash: place.hash, at: remap[place.at as usize] });
            }
        }
    }

    /// After a collection: forgets the index of every store that was freed.
    pub(crate) fn sweep_collections(&mut self) {
        let arrays = &self.arrays;
        let Stores { records, free, index, .. } = &mut self.stores;
        for (array, slot) in index.iter_mut().enumerate() {
            let record = *slot;
            if record == NO_RECORD {
                continue;
            }
            if arrays.state.get(array) == Some(&LIVE) {
                continue;
            }
            *slot = NO_RECORD;
            // `alloc` writes it anew.
            let gone = &mut records[record as usize];
            if gone.table.capacity() != 0 {
                gone.table = Vec::new();
            }
            gone.cells = None;
            free.push(record);
        }
    }
}
