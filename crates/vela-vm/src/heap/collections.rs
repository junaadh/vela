//! `Map` and `Set` storage. A collection keeps its entries in an ordinary array (its
//! *store*): `[key, value, key, value, ...]` for a `Map`, `[key, key, ...]` for a `Set`,
//! in insertion order, so the collector traces them like any array. A deleted entry
//! becomes a hole and stays in place, so an iterator, which holds a position, sees
//! entries added after it and skips deleted ones, as JavaScript requires. Beside each
//! store, an index finds an entry's position by key (SameValueZero: `-0` is `0`, `NaN`
//! finds `NaN`, strings by content, everything else by identity).
//!
//! Holes are squeezed out when they outnumber the entries, but only while no iterator
//! is running (`pins`), since squeezing moves positions. `clear()` truncates the store
//! the same way, or turns every entry into a hole while an iterator runs.

use super::{ArrayRec, COLLECTION, Heap, LIVE};
use crate::RunError;
use crate::value::{Pool, V, Val, units};
use std::collections::HashMap;

const INCOMPATIBLE: &str = "method called on an incompatible receiver";

/// The index beside one store.
#[derive(Default)]
pub(crate) struct Collection {
    /// Elements per entry: 2 for a `Map`, 1 for a `Set`.
    stride: u32,
    /// Positions (entry numbers) of non-string keys, by their normalized bits.
    bits: HashMap<u64, u32>,
    /// Positions of string keys, by content.
    strings: HashMap<Box<[u16]>, u32>,
    /// Entries that are not holes: `size`.
    live: u32,
    /// Iterators running over the store; positions must not move while there are any.
    pins: u32,
}

/// A key as the index looks it up.
enum Key<'a> {
    Bits(u64),
    Units(&'a [u16]),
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
        self.stores.insert(
            index,
            Collection {
                stride: stride.clamp(1, 2),
                ..Collection::default()
            },
        );
        Ok(store)
    }

    /// The array index of `store`, which must be a collection's.
    fn store(&self, store: Val) -> Result<u32, RunError> {
        match store.unpack() {
            V::Array(index) if self.stores.contains_key(&index) => Ok(index),
            _ => Err(RunError::InvalidOperation(INCOMPATIBLE)),
        }
    }

    fn lookup_key<'a>(&'a self, pool: Pool<'a>, key: Val) -> Key<'a> {
        match key.unpack() {
            // NaN is one key; 0 and -0 are one key.
            V::Num(n) if n.is_nan() => Key::Bits(f64::NAN.to_bits()),
            V::Num(0.0) => Key::Bits(0.0f64.to_bits()),
            V::Num(n) => Key::Bits(n.to_bits()),
            V::Str(s) => Key::Units(units(pool, self, s)),
            _ => Key::Bits(key.raw_bits()),
        }
    }

    /// The position of `key` in `store`, if it is there.
    fn position(&self, pool: Pool<'_>, index: u32, key: Val) -> Option<u32> {
        let collection = self.stores.get(&index)?;
        match self.lookup_key(pool, key) {
            Key::Bits(bits) => collection.bits.get(&bits).copied(),
            Key::Units(text) => collection.strings.get(text).copied(),
        }
    }

    fn element_at(&self, index: u32, at: u32) -> Val {
        let rec: ArrayRec = self.arrays.items[index as usize];
        self.slots.data[(rec.start + at) as usize]
    }

    /// `map.get(key)`: the value, or `undefined`.
    pub(crate) fn collection_get(
        &self,
        pool: Pool<'_>,
        store: Val,
        key: Val,
    ) -> Result<Val, RunError> {
        let index = self.store(store)?;
        let stride = self.stores[&index].stride;
        Ok(match self.position(pool, index, key) {
            Some(at) => self.element_at(index, at * stride + stride - 1),
            None => Val::UNDEFINED,
        })
    }

    /// `has(key)`.
    pub(crate) fn collection_has(
        &self,
        pool: Pool<'_>,
        store: Val,
        key: Val,
    ) -> Result<bool, RunError> {
        let index = self.store(store)?;
        Ok(self.position(pool, index, key).is_some())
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
        let index = self.store(store)?;
        let stride = self.stores[&index].stride;
        if let Some(at) = self.position(pool, index, key) {
            if stride == 2 {
                self.set_element(index, at * 2 + 1, value)?;
            }
            return Ok(());
        }
        self.squeeze(index);
        let len = self.arrays.items[index as usize].len;
        let at = len / stride;
        let key = normalized(key);
        self.set_element(index, len, key)?;
        if stride == 2 {
            self.set_element(index, len + 1, value)?;
        }
        let owned = match self.lookup_key(pool, key) {
            Key::Bits(bits) => Ok(bits),
            Key::Units(text) => Err(Box::<[u16]>::from(text)),
        };
        let collection = self.stores.get_mut(&index).expect("checked above");
        match owned {
            Ok(bits) => collection.bits.insert(bits, at),
            Err(text) => collection.strings.insert(text, at),
        };
        collection.live += 1;
        Ok(())
    }

    /// `delete(key)`: whether it was there. The entry becomes a hole.
    pub(crate) fn collection_delete(
        &mut self,
        pool: Pool<'_>,
        store: Val,
        key: Val,
    ) -> Result<bool, RunError> {
        let index = self.store(store)?;
        let Some(at) = self.position(pool, index, key) else {
            return Ok(false);
        };
        let owned = match self.lookup_key(pool, key) {
            Key::Bits(bits) => Ok(bits),
            Key::Units(text) => Err(text.to_vec()),
        };
        let collection = self.stores.get_mut(&index).expect("checked above");
        match owned {
            Ok(bits) => collection.bits.remove(&bits),
            Err(text) => collection.strings.remove(text.as_slice()),
        };
        collection.live -= 1;
        let stride = collection.stride;
        let rec = self.arrays.items[index as usize];
        let from = (rec.start + at * stride) as usize;
        self.slots.data[from..from + stride as usize].fill(Val::HOLE);
        Ok(true)
    }

    /// `clear()`.
    pub(crate) fn collection_clear(&mut self, store: Val) -> Result<(), RunError> {
        let index = self.store(store)?;
        let collection = self.stores.get_mut(&index).expect("checked above");
        collection.bits.clear();
        collection.strings.clear();
        collection.live = 0;
        let rec = self.arrays.items[index as usize];
        if collection.pins == 0 {
            self.arrays.items[index as usize].len = 0;
        } else {
            let start = rec.start as usize;
            self.slots.data[start..start + rec.len as usize].fill(Val::HOLE);
        }
        Ok(())
    }

    /// `size`.
    pub(crate) fn collection_size(&self, store: Val) -> Result<u32, RunError> {
        let index = self.store(store)?;
        Ok(self.stores[&index].live)
    }

    /// The first entry at or after position `from` that is not a hole, or `-1` past
    /// the end.
    pub(crate) fn collection_next(&self, store: Val, from: Val) -> Result<f64, RunError> {
        let index = self.store(store)?;
        let stride = self.stores[&index].stride;
        let rec = self.arrays.items[index as usize];
        let entries = rec.len / stride;
        let mut at = from.as_num().unwrap_or(0.0).max(0.0) as u32;
        while at < entries {
            if self.slots.data[(rec.start + at * stride) as usize] != Val::HOLE {
                return Ok(f64::from(at));
            }
            at += 1;
        }
        Ok(-1.0)
    }

    /// An iterator starts (`delta` 1) or ends (`-1`) on `store`.
    pub(crate) fn collection_pin(&mut self, store: Val, delta: Val) -> Result<(), RunError> {
        let index = self.store(store)?;
        let collection = self.stores.get_mut(&index).expect("checked above");
        if delta.as_num().is_some_and(|d| d > 0.0) {
            collection.pins += 1;
        } else {
            collection.pins = collection.pins.saturating_sub(1);
        }
        Ok(())
    }

    /// Squeezes the holes out of store `index` when they outnumber the entries and no
    /// iterator runs. Positions change, so the index is rebuilt from the moved keys.
    fn squeeze(&mut self, index: u32) {
        let collection = &self.stores[&index];
        let stride = collection.stride;
        let rec = self.arrays.items[index as usize];
        let entries = rec.len / stride;
        if collection.pins > 0 || entries < 16 || collection.live * 2 > entries {
            return;
        }
        let start = rec.start as usize;
        let mut kept = 0u32;
        let mut moves = Vec::new();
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
                moves.push((at, kept));
            }
            kept += 1;
        }
        self.arrays.items[index as usize].len = kept * stride;
        let collection = self.stores.get_mut(&index).expect("checked above");
        let moved: HashMap<u32, u32> = moves.into_iter().collect();
        for position in collection
            .bits
            .values_mut()
            .chain(collection.strings.values_mut())
        {
            if let Some(&to) = moved.get(position) {
                *position = to;
            }
        }
    }

    /// After a collection: forgets the index of every store that was freed.
    pub(crate) fn sweep_collections(&mut self) {
        let arrays = &self.arrays;
        self.stores
            .retain(|&index, _| arrays.state.get(index as usize) == Some(&LIVE));
    }
}
