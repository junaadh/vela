//! Arrays with few elements for their length: `a[1e9] = 1`, `a.length = 4294967295`.
//!
//! The record of such an array has no elements, so no fast path finds one. [SPARSE] says they
//! are here, by index, with the array's length beside them. [INDEX_PROPS] goes with it: what
//! works on elements in a row leaves the array to the paths that ask for each.

use super::{ArrayRec, HOLEY, Heap, INDEX_PROPS, MAX_ARRAY, SPARSE, index_name};
use crate::value::{Pool, Val};
use crate::RunError;
use std::collections::BTreeMap;

/// How far past an array's room a write leaves it sparse, when that takes less memory: V8's
/// `kMaxGap`.
pub(super) const GAP: u32 = 1024;
/// How far past it setting `length` does: V8's `kMaxFastArrayLength`.
pub(super) const LONG: u32 = 1 << 25;
/// How many slots an element here counts for, as in V8.
const COST: usize = 9;
/// The least part of its length an array has elements for when it goes back to slots.
const FULL: usize = 4;
/// Up to how many properties an array has for the next index among them to be looked for.
const FEW: u32 = 64;
/// About what an element here takes.
const ENTRY: usize = 3 * size_of::<Val>();

/// A sparse array's length and elements.
pub(crate) struct Sparse {
    len: u32,
    items: BTreeMap<u32, Val>,
    /// Some index is among the array's properties: what [INDEX_PROPS] says of the others.
    described: bool,
}

impl Heap {
    /// The length of array `index`, whose record is `rec`.
    #[inline(always)]
    pub(crate) fn len_of(&self, index: u32, rec: &ArrayRec) -> u32 {
        if rec.flags & SPARSE == 0 { rec.len } else { self.sparse_len(index) }
    }

    #[cold]
    #[inline(never)]
    fn sparse_len(&self, index: u32) -> u32 {
        self.sparse.get(&index).map_or(0, |sparse| sparse.len)
    }

    /// Element `i` of array `index`, whose record is `rec`: `None` past its end, for a hole
    /// and for an index among its properties.
    #[inline(always)]
    pub(crate) fn item_of(&self, index: u32, rec: &ArrayRec, i: u32) -> Option<Val> {
        if i < rec.len {
            let value = self.slots.data[(rec.start + i) as usize];
            return (value != Val::HOLE).then_some(value);
        }
        if rec.flags & SPARSE == 0 { None } else { self.sparse_item(index, i) }
    }

    #[cold]
    #[inline(never)]
    fn sparse_item(&self, index: u32, i: u32) -> Option<Val> {
        self.sparse.get(&index)?.items.get(&i).copied()
    }

    /// Writes element `i` of array `index`, which is within its length, or makes it a hole.
    pub(super) fn put_held(&mut self, index: u32, i: u32, value: Val) {
        let rec = self.arrays.items[index as usize];
        if i < rec.len {
            self.slots.data[(rec.start + i) as usize] = value;
        }
        let Some(sparse) = self.sparse.get_mut(&index).filter(|_| rec.flags & SPARSE != 0) else {
            return;
        };
        if value == Val::HOLE {
            sparse.items.remove(&i);
        } else if sparse.items.insert(i, value).is_none() {
            self.allocated += ENTRY;
            if sparse.items.len().is_power_of_two() {
                self.fill_out(index);
            }
        }
    }

    /// The elements of array `index`, holes left out.
    pub(crate) fn held_items(&self, index: u32) -> Vec<(u32, Val)> {
        match self.sparse.get(&index) {
            Some(sparse) => sparse.items.iter().map(|(&i, &value)| (i, value)).collect(),
            None => self.elements(index).iter().zip(0..).filter(|&(&value, _)| value != Val::HOLE).map(|(&value, i)| (i, value)).collect(),
        }
    }

    /// Where the last element of array `index` is that is no hole.
    pub(super) fn last_held(&self, index: u32) -> Option<u32> {
        match self.sparse.get(&index) {
            Some(sparse) => sparse.items.last_key_value().map(|(&i, _)| i),
            None => self.elements(index).iter().rposition(|&item| item != Val::HOLE).map(|i| i as u32),
        }
    }

    /// Whether an index of array `index` may be among its properties.
    #[inline(always)]
    pub(super) fn describes(&self, index: u32, rec: &ArrayRec) -> bool {
        rec.flags & INDEX_PROPS != 0 && (rec.flags & SPARSE == 0 || self.sparse_describes(index))
    }

    #[cold]
    fn sparse_describes(&self, index: u32) -> bool {
        self.sparse.get(&index).is_none_or(|sparse| sparse.described)
    }

    /// Notes that an index of array `index` is among its properties now.
    pub(super) fn describe(&mut self, index: u32) {
        self.arrays.items[index as usize].flags |= HOLEY | INDEX_PROPS;
        if let Some(sparse) = self.sparse.get_mut(&index) {
            sparse.described = true;
        }
    }

    /// From element `from` of sparse array `index` on, or down with `back`: the first index that
    /// may be there, or `len` (`-1` down). `None` when that is `from` itself, among the
    /// array's properties, or when there are many such.
    pub(super) fn sparse_next(&self, index: u32, pool: Pool<'_>, rec: &ArrayRec, from: u32, len: u32, back: bool) -> Option<i64> {
        let Sparse { items, described, .. } = self.sparse.get(&index)?;
        let mut next = if back { items.range(..=from).next_back() } else { items.range(from..len.max(from)).next() }.map(|(&i, _)| i64::from(i));
        if *described
            && let Some(props) = self.objects.get(rec.props)
        {
            if self.shapes.len(props.shape) > FEW {
                return None;
            }
            for (atom, _) in self.shapes.properties(props.shape) {
                let Some(i) = index_name(self.atoms.name(pool, atom)).filter(|&i| if back { i <= from } else { i >= from && i < len }) else { continue };
                if i == from {
                    return None;
                }
                next = Some(next.map_or(i.into(), |next| if back { next.max(i.into()) } else { next.min(i.into()) }));
            }
        }
        Some(next.unwrap_or(if back { -1 } else { len.into() }))
    }

    /// Whether array `index` with `len` elements would be mostly holes, and is better sparse:
    /// it is `gap` or more past the room it has.
    pub(super) fn spreads_out(&self, index: u32, rec: &ArrayRec, len: u32, gap: u32) -> bool {
        rec.flags & SPARSE == 0
            && len.saturating_sub(rec.capacity) > gap
            && self.elements(index).iter().filter(|&&item| item != Val::HOLE).count() * COST <= len as usize
    }

    /// Moves the elements of array `index` here from its slots.
    #[cold]
    pub(super) fn make_sparse(&mut self, index: u32) -> Result<(), RunError> {
        let mut rec = self.array(index)?;
        let (start, capacity) = self.slots.alloc(0)?;
        let items: BTreeMap<u32, Val> = self.held_items(index).into_iter().collect();
        self.allocated += items.len() * ENTRY;
        self.sparse.insert(index, Sparse { len: rec.len, items, described: rec.flags & INDEX_PROPS != 0 });
        self.slots.release(rec.start, rec.capacity);
        (rec.start, rec.len, rec.capacity) = (start, 0, capacity);
        rec.flags |= SPARSE | INDEX_PROPS | HOLEY;
        self.arrays.items[index as usize] = rec;
        Ok(())
    }

    /// Sets the length of a sparse array.
    #[cold]
    pub(super) fn set_sparse_len(&mut self, index: u32, len: u32) {
        let Some(sparse) = self.sparse.get_mut(&index) else { return };
        if len < sparse.len {
            sparse.items.split_off(&len);
        }
        sparse.len = len;
        self.fill_out(index);
    }

    /// Gives sparse array `index` the elements `items` in place of those from `from` to `to`:
    /// true.
    pub(super) fn replace_sparse(&mut self, index: u32, from: u32, to: u32, items: Vec<(u32, Val)>) -> bool {
        if let Some(sparse) = self.sparse.get_mut(&index) {
            sparse.items.retain(|i, _| !(from..to).contains(i));
            sparse.items.extend(items);
        }
        self.fill_out(index);
        true
    }

    /// [`splice_elements`](Self::splice_elements) of a sparse array.
    pub(super) fn splice_sparse(&mut self, index: u32, rec: &ArrayRec, start: usize, count: usize, items: &[Val]) -> bool {
        let len = self.len_of(index, rec) as usize;
        let total = (len + items.len()).saturating_sub(count);
        if self.proto_indices
            || rec.flags != SPARSE | INDEX_PROPS | HOLEY
            || self.describes(index, rec)
            || start > len
            || count > len - start
            || total > u32::MAX as usize
            || items.contains(&Val::HOLE)
        {
            return false;
        }
        let Some(sparse) = self.sparse.get_mut(&index) else { return false };
        let mut moved = sparse.items.split_off(&(start as u32));
        let rest = moved.split_off(&((start + count) as u32));
        sparse.items.extend((start as u32..).zip(items.iter().copied()));
        sparse.items.extend(rest.into_iter().map(|(i, item)| ((i as usize - count + items.len()) as u32, item)));
        sparse.len = total as u32;
        self.allocated += items.len() * ENTRY;
        self.fill_out(index);
        true
    }

    /// Gives a sparse array slots again when enough of it is there. It stays as it is when
    /// there is no room for them.
    fn fill_out(&mut self, index: u32) {
        let Some(sparse) = self.sparse.get(&index).filter(|sparse| sparse.len <= MAX_ARRAY && sparse.items.len() * FULL >= sparse.len as usize) else {
            return;
        };
        let (len, described) = (sparse.len, sparse.described);
        let Ok((start, capacity)) = self.slots.alloc(len as usize) else { return };
        self.allocated += capacity as usize * size_of::<Val>();
        let mut rec = self.arrays.items[index as usize];
        self.slots.release(rec.start, rec.capacity);
        let slots = &mut self.slots.data[start as usize..(start + len) as usize];
        slots.fill(Val::HOLE);
        for (i, value) in self.sparse.remove(&index).into_iter().flat_map(|sparse| sparse.items) {
            slots[i as usize] = value;
        }
        (rec.start, rec.len, rec.capacity) = (start, len, capacity);
        rec.flags &= if described { !SPARSE } else { !(SPARSE | INDEX_PROPS) };
        self.arrays.items[index as usize] = rec;
    }

    /// The elements of sparse array `index`, for the collector.
    pub(super) fn sparse_values(&self, index: u32) -> Vec<Val> {
        self.sparse.get(&index).map_or_else(Vec::new, |sparse| sparse.items.values().copied().collect())
    }

    /// Forgets the elements of arrays that are gone; the bytes the others take.
    pub(super) fn sweep_sparse(&mut self) -> usize {
        let state = &self.arrays.state;
        self.sparse.retain(|&index, _| state.get(index as usize) == Some(&super::LIVE));
        self.sparse.values().map(|sparse| sparse.items.len() * ENTRY).sum()
    }
}
