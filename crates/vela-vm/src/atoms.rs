//! A program's property names, each with a number.
//!
//! One text and one table of numbers, so that those of the library (8,000) are copied from the
//! binary as they are.

use crate::snapshot::{Reader, Writer};
use std::hash::BuildHasher;

#[derive(Clone, Default)]
pub(crate) struct AtomTable {
    units: Vec<u16>,
    /// Per name: where it ends in `units`, and the next starts.
    ends: Vec<u32>,
    /// Where a name's [hash] points, or the next place that is free then: one more than its
    /// number. 0: free, as half of them are at least. A power of two of them, or none.
    slots: Vec<u32>,
}

/// The same in every process: the names are the program's text, not what it is given.
fn hash(name: &[u16]) -> usize {
    foldhash::fast::FixedState::default().hash_one(name) as usize
}

impl AtomTable {
    pub(crate) fn len(&self) -> usize {
        self.ends.len()
    }

    #[inline]
    pub(crate) fn get(&self, atom: usize) -> Option<&[u16]> {
        let end = *self.ends.get(atom)?;
        let start = if atom == 0 { 0 } else { self.ends[atom - 1] };
        self.units.get(start as usize..end as usize)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &[u16]> {
        (0..self.len()).filter_map(|atom| self.get(atom))
    }

    /// The number of `name`.
    #[inline]
    pub(crate) fn find(&self, name: &[u16]) -> Option<u32> {
        let last = self.slots.len().checked_sub(1)?;
        let mut at = hash(name) & last;
        loop {
            let atom = self.slots[at].checked_sub(1)?;
            if self.get(atom as usize) == Some(name) {
                return Some(atom);
            }
            at = (at + 1) & last;
        }
    }

    /// The number of `name`, which it gets now if it had none.
    pub(crate) fn intern(&mut self, name: &[u16]) -> u32 {
        self.find(name).unwrap_or_else(|| {
            let atom = self.add(name);
            self.enter(atom);
            atom
        })
    }

    /// Makes [Self::find] find `atom`, whose name has no number yet.
    pub(crate) fn enter(&mut self, atom: u32) {
        if self.len() * 2 > self.slots.len() {
            self.index((self.len() * 4).next_power_of_two());
        }
        self.place(atom);
    }

    /// A new number for `name`, by which [Self::find] does not find it: a symbol's.
    pub(crate) fn add(&mut self, name: &[u16]) -> u32 {
        let atom = self.len() as u32;
        self.units.extend_from_slice(name);
        self.ends.push(self.units.len() as u32);
        atom
    }

    fn place(&mut self, atom: u32) {
        let last = self.slots.len() - 1;
        let mut at = hash(self.get(atom as usize).unwrap_or_default()) & last;
        while self.slots[at] != 0 {
            at = (at + 1) & last;
        }
        self.slots[at] = atom + 1;
    }

    /// Places the names that are in `slots` in `count` new ones.
    fn index(&mut self, count: usize) {
        let before = std::mem::replace(&mut self.slots, vec![0; count]);
        before.into_iter().filter(|&slot| slot != 0).for_each(|slot| self.place(slot - 1));
    }

    pub(crate) fn put(&self, out: &mut Writer) {
        out.units(&self.units);
        out.u32s(&self.ends);
        out.u32s(&self.slots);
        out.u64(hash(&PROBE) as u64);
    }

    /// What [Self::put] wrote.
    pub(crate) fn read(input: &mut Reader<'_>) -> Option<Self> {
        let mut atoms = Self { units: input.units()?, ends: input.u32s(0)?, slots: input.u32s(0)? };
        if input.u64()? != hash(&PROBE) as u64 {
            // Built on a machine that hashes otherwise.
            atoms.index(atoms.slots.len());
        }
        Some(atoms)
    }
}

/// Tells whether two machines hash alike.
const PROBE: [u16; 5] = [1, 20, 300, 4000, 50000];

#[cfg(test)]
mod tests {
    use super::*;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn names_keep_their_numbers() {
        let mut atoms = AtomTable::default();
        assert_eq!(atoms.find(&units("a")), None);
        let names: Vec<_> = (0..1000).map(|i| units(&if i == 7 { String::new() } else { format!("name{i}") })).collect();
        for (i, name) in names.iter().enumerate() {
            assert_eq!(atoms.intern(name), i as u32);
        }
        // A symbol with the text of a name is another.
        assert_eq!(atoms.add(&names[3]), 1000);
        assert_eq!(atoms.intern(&units("after")), 1001);
        let mut out = Writer::default();
        atoms.put(&mut out);
        let mut read = AtomTable::read(&mut Reader { input: &out.out }).unwrap();
        // As one from a machine that hashes otherwise would be read.
        read.index(read.slots.len());
        for (i, name) in names.iter().enumerate() {
            assert_eq!((atoms.find(name), read.find(name)), (Some(i as u32), Some(i as u32)));
            assert_eq!(read.get(i), Some(&name[..]));
        }
        assert_eq!((read.find(&units("after")), read.find(&units("none")), read.len()), (Some(1001), None, 1002));
        for i in 0..3000 {
            read.intern(&units(&format!("more{i}")));
        }
        assert_eq!((read.find(&names[3]), read.find(&units("more2999"))), (Some(3), Some(4001)));
    }
}
