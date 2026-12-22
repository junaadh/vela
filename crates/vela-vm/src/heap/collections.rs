//! `Map` and `Set` storage. A collection keeps its entries in an ordinary array (its
//! *store*): `[key, value, key, value, ...]` for a `Map`, `[key, key, ...]` for a `Set`,
//! in insertion order, so the collector traces them like any array. A deleted entry
//! becomes a hole and stays in place, so an iterator, which holds a position, sees
//! entries added after it and skips deleted ones, as JavaScript requires. Beside each
//! store, an index finds an entry's position by key (SameValueZero: `-0` is `0`, `NaN`
//! finds `NaN`, strings by content, everything else by identity).
//!
//! Holes are squeezed out when they are at least three quarters of the store, but only
//! while no iterator is running (`pins`), since squeezing moves positions. `clear()`
//! truncates the store the same way, or turns every entry into a hole while an iterator
//! runs.

use super::{ArrayRec, COLLECTION, Heap, ITERATED_SLOT, KIND_SLOT, LIVE, MAP_STORE, NEXT_INDEX_SLOT, NO_PROXY, PLAIN_ARRAY_ITERATOR, PLAIN_MAP_ITERATOR, PLAIN_SET_ITERATOR, SET_STORE, STORE_SLOT};
use crate::shape;
use crate::{Fault, RunError};
use crate::value::{Pool, V, Val, Wide, units};
use crate::FastMap;

/// No collection record for this array id.
const NO_RECORD: u32 = u32::MAX;

/// The index beside one store.
#[derive(Default)]
pub(crate) struct Collection {
    /// Elements per entry: 2 for a `Map`, 1 for a `Set`.
    stride: u32,
    /// Positions (entry numbers) of non-string keys, by their normalized bits.
    bits: FastMap<u64, u32>,
    /// Positions of string keys, by content.
    strings: FastMap<Box<[u16]>, u32>,
    /// Entries that are not holes: `size`.
    live: u32,
    /// Iterators running over the store; positions must not move while there are any.
    pins: u32,
}

/// Collection records, and the record of each array id.
pub(crate) struct Stores {
    records: Vec<Collection>,
    /// Free record ids: a stack, `alloc` pops and sweep pushes.
    free: Vec<u32>,
    /// Record id of each array, or [`NO_RECORD`].
    index: Vec<u32>,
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

/// A key as the index looks it up.
enum Key<'a> {
    Bits(u64),
    Units(Wide<'a>),
}

/// A key as stored: `-0` becomes `+0` (`map.set(-0, x)` has key `0`).
fn normalized(key: Val) -> Val {
    match key.as_num() {
        // Matches -0 too: float patterns compare with ==.
        Some(0.0) => Val::num(0.0),
        _ => key,
    }
}

impl Heap {
    /// A new, empty store with `stride` elements per entry.
    pub(crate) fn collection_new(&mut self, stride: u32) -> Result<Val, RunError> {
        let store = self.new_array(std::iter::empty())?;
        let V::Array(index) = store.unpack() else {
            unreachable!("new_array makes an array")
        };
        self.arrays.items[index as usize].flags |= COLLECTION;
        let record = self.stores.alloc(Collection {
            stride: stride.clamp(1, 2),
            ..Collection::default()
        });
        self.stores.bind(index, record);
        Ok(store)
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

    fn lookup_key<'a>(&'a self, pool: Pool<'a>, key: Val) -> Key<'a> {
        match key.unpack() {
            // NaN is one key; 0 and -0 are one key.
            V::Num(n) if n.is_nan() => Key::Bits(f64::NAN.to_bits()),
            V::Num(0.0) => Key::Bits(0.0f64.to_bits()),
            V::Num(n) => Key::Bits(n.to_bits()),
            V::Str(s) => Key::Units(units(pool, self, s).wide()),
            _ => Key::Bits(key.raw_bits()),
        }
    }

    /// The position of `key` in record `record`, if it is there.
    fn position(&mut self, pool: Pool<'_>, record: u32, key: Val) -> Option<u32> {
        let is_str = matches!(key.unpack(), V::Str(_));
        if is_str {
            let (memo_record, memo_bits, memo_at) = self.stores.memo;
            if memo_record == record && memo_bits == key.raw_bits() {
                return Some(memo_at);
            }
        }
        let found = match self.lookup_key(pool, key) {
            Key::Bits(bits) => self.stores.get(record).bits.get(&bits).copied(),
            Key::Units(text) => self.stores.get(record).strings.get(&*text).copied(),
        };
        if is_str && let Some(at) = found {
            self.stores.memo = (record, key.raw_bits(), at);
        }
        found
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
        Ok(match self.position(pool, record, key) {
            Some(at) => self.element_at(index, at * stride + stride - 1),
            None => Val::UNDEFINED,
        })
    }

    /// `has(key)`.
    pub(crate) fn collection_has(
        &mut self,
        pool: Pool<'_>,
        store: Val,
        key: Val,
    ) -> Result<bool, RunError> {
        let (_, record) = self.store(store)?;
        Ok(self.position(pool, record, key).is_some())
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
        if let Some(at) = self.position(pool, record, key) {
            if stride == 2 {
                self.set_element(index, at * 2 + 1, value)?;
            }
            return Ok(());
        }
        self.squeeze(index, record);
        let len = self.arrays.items[index as usize].len;
        let at = len / stride;
        let key = normalized(key);
        self.set_element(index, len, key)?;
        if stride == 2 {
            self.set_element(index, len + 1, value)?;
        }
        self.remember(pool, record, key, at);
        self.stores.get_mut(record).live += 1;
        Ok(())
    }

    /// Records `key` at entry `at` in record `record`.
    fn remember(&mut self, pool: Pool<'_>, record: u32, key: Val, at: u32) {
        let owned = match self.lookup_key(pool, key) {
            Key::Bits(bits) => Ok(bits),
            Key::Units(text) => Err(Box::<[u16]>::from(&*text)),
        };
        let collection = self.stores.get_mut(record);
        match owned {
            Ok(bits) => collection.bits.insert(bits, at),
            Err(text) => collection.strings.insert(text, at),
        };
    }

    /// `delete(key)`: whether it was there. The entry becomes a hole.
    pub(crate) fn collection_delete(
        &mut self,
        pool: Pool<'_>,
        store: Val,
        key: Val,
    ) -> Result<bool, RunError> {
        let (index, record) = self.store(store)?;
        let Some(at) = self.take_position(pool, record, key) else {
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

    /// Removes `key` from record `record` and gives its position, or `None` if it was
    /// not there. The record is taken out so `lookup_key` can borrow the heap.
    fn take_position(&mut self, pool: Pool<'_>, record: u32, key: Val) -> Option<u32> {
        let mut collection = std::mem::take(self.stores.get_mut(record));
        let at = match self.lookup_key(pool, key) {
            Key::Bits(bits) => collection.bits.remove(&bits),
            Key::Units(text) => collection.strings.remove(&*text),
        };
        *self.stores.get_mut(record) = collection;
        at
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
            let bits = self.stores.get(src_record).bits.clone();
            let strings = self.stores.get(src_record).strings.clone();
            let collection = self.stores.get_mut(dest_record);
            collection.bits = bits;
            collection.strings = strings;
            collection.live = live;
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
            self.remember(pool, dest_record, key, kept);
            kept += 1;
        }
        self.stores.get_mut(dest_record).live = kept;
        Ok(dest)
    }

    /// `clear()`.
    pub(crate) fn collection_clear(&mut self, store: Val) -> Result<(), RunError> {
        let (index, record) = self.store(store)?;
        self.stores.forget_memo();
        let collection = self.stores.get_mut(record);
        collection.bits.clear();
        collection.strings.clear();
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
        if rec.proxy != super::NO_PROXY {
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

    /// `next()` of `iterator`, a `Map`'s (`stride` 2) or a `Set`'s (1), as the prelude's
    /// `stepCollection` has it. `None`, with nothing done, when it is not one.
    pub(crate) fn collection_step(&mut self, pool: Pool<'_>, iterator: Val, stride: u32) -> Result<Option<Val>, RunError> {
        let Some((iterated, next_index, kind)) = self.stepped_slots(pool, iterator)? else {
            return Ok(None);
        };
        // `kind * 2 + stride - 1`: see `CollectionIterator`.
        let kind = self.slots.data[kind].as_num().unwrap_or(0.0) as u32;
        if kind % 2 + 1 != stride {
            return Ok(None);
        }
        let store = self.slots.data[iterated];
        if store == Val::UNDEFINED {
            return Ok(self.iterator_result(Val::UNDEFINED, true));
        }
        let (index, record) = self.store(store)?;
        let at = self.next_live(index, stride, self.slots.data[next_index]);
        if at < 0.0 {
            let result = self.iterator_result(Val::UNDEFINED, true);
            if result.is_some() {
                self.slots.data[iterated] = Val::UNDEFINED;
                self.unpin(record);
            }
            return Ok(result);
        }
        let at = at as u32;
        let item = self.collection_item(index, stride, at, kind)?;
        let result = self.iterator_result(item, false);
        if result.is_some() {
            self.slots.data[next_index] = Val::count(at + 1);
        }
        Ok(result)
    }

    /// Live items of `store` from position `from`, as an iterator of `kind` gives them,
    /// at most `limit` of them. The position after the last item given, or `-1` when the
    /// store ended.
    pub(crate) fn collection_take(
        &mut self,
        store: Val,
        kind: u32,
        stride: u32,
        from: Val,
        limit: Option<usize>,
    ) -> Result<(Vec<Val>, f64), RunError> {
        let (index, _) = self.store(store)?;
        let mut out = Vec::new();
        let mut at_from = from;
        loop {
            if limit == Some(out.len()) {
                return Ok((out, at_from.as_num().unwrap_or(0.0)));
            }
            let at = self.next_live(index, stride, at_from);
            if at < 0.0 {
                return Ok((out, -1.0));
            }
            out.push(self.collection_item(index, stride, at as u32, kind)?);
            at_from = Val::count(at as u32 + 1);
        }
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
        Ok(Some(self.new_array(items.into_iter())?))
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
        let Some(made) = self.made_iterator(pool, sample, STORE_SLOT, store, encoded)? else {
            return Ok(None);
        };
        self.collection_pin(store, Val::num(1.0))?;
        Ok(Some(made))
    }

    /// `Array.prototype.values` and the other kinds, for a real array only.
    /// `None` for a proxy, a typed array, a primitive or an array-like.
    pub(crate) fn builtin_array_iterator(&mut self, pool: Pool<'_>, target: Val, kind: u32) -> Result<Option<Val>, RunError> {
        if !matches!(target.unpack(), V::Array(_)) {
            return Ok(None);
        }
        self.made_iterator(pool, PLAIN_ARRAY_ITERATOR, ITERATED_SLOT, target, f64::from(kind))
    }

    /// An object with `sample`'s structure: `held` under `held_slot`, position 0, `kind`.
    /// `None` without a sample or without room.
    fn made_iterator(
        &mut self,
        pool: Pool<'_>,
        sample_at: usize,
        held_slot: usize,
        held: Val,
        kind: f64,
    ) -> Result<Option<Val>, RunError> {
        let Some(index) = self.intrinsics[sample_at].as_object() else {
            return Ok(None);
        };
        let Some(sample) = self.objects.get(index).copied() else {
            return Ok(None);
        };
        if sample.proxy != NO_PROXY || self.shapes.len(sample.shape) != 3 {
            return Ok(None);
        }
        let Some(held_at) = self.hidden_slot(pool, sample.shape, held_slot)? else {
            return Ok(None);
        };
        let Some(next_at) = self.hidden_slot(pool, sample.shape, NEXT_INDEX_SLOT)? else {
            return Ok(None);
        };
        let Some(kind_at) = self.hidden_slot(pool, sample.shape, KIND_SLOT)? else {
            return Ok(None);
        };
        let Some(made) = self.try_new_object_with(sample.shape, 3, sample.made_func) else {
            return Ok(None);
        };
        let Some(start) = made.as_object().and_then(|index| self.objects.get(index)).map(|rec| rec.start as usize) else {
            return Ok(None);
        };
        self.slots.data[start + held_at as usize] = held;
        self.slots.data[start + next_at as usize] = Val::count(0);
        self.slots.data[start + kind_at as usize] = Val::num(kind);
        Ok(Some(made))
    }

    /// The slot of private symbol `which` in `shape`, when `hide` defined it.
    fn hidden_slot(&mut self, pool: Pool<'_>, shape: u32, which: usize) -> Result<Option<u32>, RunError> {
        let atom = self.key(pool, self.intrinsics[which])?;
        Ok(self.shapes.property(shape, atom).and_then(|(slot, flags)| (flags == shape::WRITABLE).then_some(slot)))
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
    /// the entries and no iterator runs. Positions change, so each index entry is
    /// rewritten from a table of old positions: no hashing map.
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
        let mut remap = vec![0u32; entries as usize];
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
        for position in collection
            .bits
            .values_mut()
            .chain(collection.strings.values_mut())
        {
            *position = remap[*position as usize];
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
            records[record as usize] = Collection::default();
            free.push(record);
        }
    }
}
