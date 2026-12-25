//! What the collector holds weakly: the stores behind `WeakMap`, `WeakSet` and `WeakRef`,
//! and the cells of a `FinalizationRegistry`.
//!
//! A weak store is a collection (see [super::collections]) whose keys marking does not
//! reach. A `WeakMap`'s value is marked when its key is (an ephemeron), in time that grows
//! with the entries alone: a value whose key is not marked yet waits under that key, and
//! marking the key takes it up. An entry whose key stays unmarked becomes a hole, as if
//! deleted. A `WeakRef` is a weak store of one entry.
//!
//! A registry's cells are a store too: `[target, held, token, number]` for each target, at a
//! place that stays its own until the cell goes. The held value is marked, the target and
//! the token are not. Once a target dies its cell is dead, and waits for the loop to call
//! the registry's callback ([Heap::next_finalized]), newest first, as V8 does.

use super::collections::Holds;
use super::{Heap, MARKED, MAX_ARRAY};
use crate::{Fault, RunError};
use crate::value::{V, Val};
use std::collections::HashMap;

/// Elements of a cell.
const CELL: u32 = 4;
const NOTHING: u32 = u32::MAX;

/// Beside a registry's cells. The first cell is the registry's own: its callback is held.
#[derive(Default)]
pub(crate) struct Cells {
    /// Places without a cell.
    free: Vec<u32>,
    /// Places of cells that died, oldest first; what was unregistered since is skipped.
    dead: Vec<u32>,
    /// The number of the next cell.
    next: u32,
}

/// What the heap keeps for weak references, besides the stores.
#[derive(Default)]
pub(crate) struct Weak {
    /// The weak stores marking reached.
    found: Vec<u32>,
    /// What a `WeakRef` was made of or gave since the last jobs ended: a program that saw
    /// it alive sees it so until then.
    kept: Vec<Val>,
    /// Counts the times `kept` was cleared, so that a value goes in once each time.
    turn: u32,
    /// Registries with dead cells, in the order to call them.
    finalizing: Vec<Val>,
    /// What a host holds weakly, by slot ([Heap::weak_root]): a hole once it died, or free.
    hosts: Vec<Val>,
    free: Vec<u32>,
}

impl Weak {
    pub(super) fn clear(&mut self) {
        *self = Weak::default();
    }

    pub(super) fn roots(&self, out: &mut Vec<Val>) {
        out.extend_from_slice(&self.kept);
        out.extend_from_slice(&self.finalizing);
    }
}

impl Heap {
    /// For store `index`, just marked, if it is weak: notes it, and shades what it holds
    /// all the same. False for any other array.
    #[cold]
    pub(super) fn trace_weak(&mut self, index: u32, work: &mut Vec<Val>) -> bool {
        match self.holds(index) {
            Holds::Strong => return false,
            Holds::Weak => {}
            Holds::Cells => {
                let rec = self.arrays.items[index as usize];
                for at in (rec.start..rec.start + rec.len).step_by(CELL as usize) {
                    self.shade(self.slots.data[at as usize + 1], work);
                }
            }
        }
        self.weak.found.push(index);
        true
    }

    /// Whether `value` is marked, or never freed.
    pub(super) fn is_marked(&self, value: Val) -> bool {
        let state = match value.unpack() {
            V::Object(index) => self.objects.state.get(index as usize),
            V::Array(index) => self.arrays.state.get(index as usize),
            V::Closure(index) => self.closures.state.get(index as usize),
            _ => return true,
        };
        state == Some(&MARKED)
    }

    /// The last part of marking: the values of weak maps whose keys are marked, and all
    /// that they reach, which may be more keys and more weak maps.
    pub(super) fn mark_ephemerons(&mut self, work: &mut Vec<Val>) {
        // By key: the first of its values that wait, in `waiting`, each with the next.
        let mut first: HashMap<u64, u32, foldhash::fast::RandomState> = HashMap::default();
        let mut waiting: Vec<(Val, u32)> = Vec::new();
        let mut scanned = 0;
        loop {
            while let Some(&index) = self.weak.found.get(scanned) {
                scanned += 1;
                if self.holds(index) != Holds::Weak || self.stride(index) != 2 {
                    continue;
                }
                let rec = self.arrays.items[index as usize];
                for at in (rec.start as usize..(rec.start + rec.len) as usize).step_by(2) {
                    let (key, value) = (self.slots.data[at], self.slots.data[at + 1]);
                    if !value.on_heap() || key == Val::HOLE {
                        continue;
                    }
                    if self.is_marked(key) {
                        self.shade(value, work);
                    } else {
                        let next = first.insert(key.raw_bits(), waiting.len() as u32);
                        waiting.push((value, next.unwrap_or(NOTHING)));
                    }
                }
            }
            let Some(marked) = work.pop() else {
                return;
            };
            if !waiting.is_empty() {
                let mut at = first.remove(&marked.raw_bits()).unwrap_or(NOTHING);
                while let Some(&(value, next)) = waiting.get(at as usize) {
                    self.shade(value, work);
                    at = next;
                }
            }
            self.trace(marked, work);
        }
    }

    /// Once everything is marked: takes what is not out of the weak stores.
    pub(super) fn drop_dead(&mut self) {
        let mut found = std::mem::take(&mut self.weak.found);
        for index in found.drain(..) {
            if self.holds(index) == Holds::Cells {
                self.drop_dead_targets(index);
                continue;
            }
            let (rec, stride) = (self.arrays.items[index as usize], self.stride(index));
            let mut dropped = 0;
            for at in (rec.start..rec.start + rec.len).step_by(stride as usize) {
                let key = self.slots.data[at as usize];
                if key != Val::HOLE && !self.is_marked(key) {
                    self.slots.data[at as usize..(at + stride) as usize].fill(Val::HOLE);
                    dropped += 1;
                }
            }
            if dropped > 0 {
                self.entries_dropped(index, dropped);
            }
        }
        self.weak.found = found;
        for at in 0..self.weak.hosts.len() {
            if !self.is_marked(self.weak.hosts[at]) {
                self.weak.hosts[at] = Val::HOLE;
            }
        }
    }

    /// A slot that holds `value` for a host until it dies.
    pub(crate) fn weak_root(&mut self, value: Val) -> u32 {
        if let Some(slot) = self.weak.free.pop() {
            self.weak.hosts[slot as usize] = value;
            return slot;
        }
        self.weak.hosts.push(value);
        self.weak.hosts.len() as u32 - 1
    }

    /// What [Heap::weak_root]'s `slot` holds, if it still lives.
    pub(crate) fn weak_rooted(&self, slot: u32) -> Option<Val> {
        self.weak.hosts.get(slot as usize).copied().filter(|&value| value != Val::HOLE)
    }

    pub(crate) fn weak_unroot(&mut self, slot: u32) {
        self.weak.hosts[slot as usize] = Val::HOLE;
        self.weak.free.push(slot);
    }

    fn drop_dead_targets(&mut self, index: u32) {
        let rec = self.arrays.items[index as usize];
        let mut died = Vec::new();
        for at in 0..rec.len / CELL {
            let start = (rec.start + at * CELL) as usize;
            let [target, _, token, number] = self.slots.data[start..start + CELL as usize] else {
                continue;
            };
            if token != Val::HOLE && !self.is_marked(token) {
                self.slots.data[start + 2] = Val::UNDEFINED;
            }
            if target != Val::HOLE && !self.is_marked(target) {
                self.slots.data[start] = Val::HOLE;
                died.push((number.as_num().unwrap_or(0.0) as u32, at));
            }
        }
        if died.is_empty() {
            return;
        }
        died.sort_unstable();
        self.cells(index).dead.extend(died.iter().map(|&(_, at)| at));
        let store = Val::array(index);
        if !self.weak.finalizing.contains(&store) {
            self.weak.finalizing.push(store);
        }
    }

    /// A `WeakRef`'s store, of `target`, which lives until the jobs running now end.
    pub(crate) fn weak_new(&mut self, target: Val) -> Result<Val, RunError> {
        let store = self.weak_collection(1)?;
        let index = store.as_array().expect("a store is an array");
        self.set_element(index, 0, target)?;
        self.entry_added(index);
        self.keep(index, target);
        Ok(store)
    }

    /// `deref()`: the target of `store`, or `undefined` once it died.
    pub(crate) fn weak_get(&mut self, store: Val) -> Result<Val, RunError> {
        let index = self.weak_store(store, Holds::Weak)?;
        let rec = self.arrays.items[index as usize];
        if rec.len == 0 {
            return Ok(Val::UNDEFINED);
        }
        let target = self.slots.data[rec.start as usize];
        self.keep(index, target);
        Ok(target)
    }

    fn keep(&mut self, index: u32, target: Val) {
        // 0 is what a new store has.
        let turn = self.weak.turn.wrapping_add(1).max(1);
        if self.kept_in(index, turn) {
            self.weak.kept.push(target);
        }
    }

    /// The jobs ended: what `WeakRef`s gave may die.
    #[inline]
    pub(crate) fn forget_kept(&mut self) {
        if !self.weak.kept.is_empty() {
            self.weak.kept.clear();
            self.weak.turn = self.weak.turn.wrapping_add(1);
        }
    }

    /// The cells of a new `FinalizationRegistry` that calls `callback`.
    pub(crate) fn registry_new(&mut self, callback: Val) -> Result<Val, RunError> {
        let store = self.cells_collection(CELL)?;
        self.registry_add(store, Val::UNDEFINED, callback, Val::UNDEFINED)?;
        Ok(store)
    }

    /// A cell for `target`: its place.
    pub(crate) fn registry_add(&mut self, store: Val, target: Val, held: Val, token: Val) -> Result<u32, RunError> {
        let index = self.weak_store(store, Holds::Cells)?;
        let len = self.arrays.items[index as usize].len;
        let cells = self.cells(index);
        let at = cells.free.pop().unwrap_or(len / CELL);
        let number = cells.next;
        cells.next += 1;
        // Cells are read from the record: never sparse.
        if at >= MAX_ARRAY / CELL {
            return Err(RunError::Fault(Fault::ArrayTooLong));
        }
        for (offset, value) in (0..).zip([target, held, token, Val::count(number)]) {
            self.set_element(index, at * CELL + offset, value)?;
        }
        Ok(at)
    }

    /// Whether the cell at `at` was registered with `token`, and goes on.
    pub(crate) fn registry_has(&self, store: Val, at: u32, token: Val) -> Result<bool, RunError> {
        let index = self.weak_store(store, Holds::Cells)?;
        let rec = self.arrays.items[index as usize];
        Ok(at < rec.len / CELL && self.slots.data[(rec.start + at * CELL) as usize + 2] == token)
    }

    /// Takes the cell at `at` out if it was registered with `token`: whether it was.
    pub(crate) fn registry_remove(&mut self, store: Val, at: u32, token: Val) -> Result<bool, RunError> {
        let has = self.registry_has(store, at, token)?;
        if has {
            self.free_cell(self.weak_store(store, Holds::Cells)?, at);
        }
        Ok(has)
    }

    fn free_cell(&mut self, index: u32, at: u32) {
        let start = (self.arrays.items[index as usize].start + at * CELL) as usize;
        self.slots.data[start..start + CELL as usize].fill(Val::HOLE);
        self.cells(index).free.push(at);
    }

    /// Whether a registry has a callback to call.
    pub(crate) fn has_finalized(&self) -> bool {
        !self.weak.finalizing.is_empty()
    }

    /// The next call to make for a target that died: the registry's callback and the held
    /// value, taken out of the registry.
    pub(crate) fn next_finalized(&mut self) -> Option<[Val; 2]> {
        while let Some(&store) = self.weak.finalizing.first() {
            let index = store.as_array().expect("a store is an array");
            while let Some(at) = self.cells(index).dead.pop() {
                let start = self.arrays.items[index as usize].start as usize;
                let cell = start + (at * CELL) as usize;
                let (target, held) = (self.slots.data[cell], self.slots.data[cell + 1]);
                // Else it was unregistered, and its place may have another cell.
                if target == Val::HOLE && held != Val::HOLE {
                    let callback = self.slots.data[start + 1];
                    self.free_cell(index, at);
                    return Some([callback, held]);
                }
            }
            self.weak.finalizing.remove(0);
        }
        None
    }
}
