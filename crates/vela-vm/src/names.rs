//! Functions' ids by their names in the IR.
//!
//! The base's (the prelude's and the library's, 17,000 functions) are looked up in the bytes
//! it was built as: a program names few of them, and reading them all takes longer than the
//! rest of the base.

use crate::FastMap;
use crate::snapshot::{Reader, Writer};
use std::cmp::Ordering;

#[derive(Clone, Default)]
pub(crate) struct Names {
    /// Of a base read from bytes: per name, in the names' order, where it starts in `text` and
    /// the function's id. It ends where the next starts.
    sorted: &'static [[u8; 8]],
    text: &'static [u8],
    /// The others.
    own: FastMap<Box<str>, u32>,
}

impl Names {
    pub(crate) fn get(&self, name: &str) -> Option<u32> {
        self.own.get(name).copied().or_else(|| {
            let (mut low, mut high) = (0, self.sorted.len());
            while low < high {
                let middle = low.midpoint(high);
                let (found, id) = self.entry(middle)?;
                match found.cmp(name.as_bytes()) {
                    Ordering::Less => low = middle + 1,
                    Ordering::Equal => return Some(id),
                    Ordering::Greater => high = middle,
                }
            }
            None
        })
    }

    pub(crate) fn insert(&mut self, name: &str, id: u32) {
        self.own.insert(name.into(), id);
    }

    pub(crate) fn remove(&mut self, name: &str) {
        self.own.remove(name);
    }

    pub(crate) fn reserve(&mut self, more: usize) {
        self.own.reserve(more);
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, u32)> {
        let base = (0..self.sorted.len()).filter_map(|at| self.entry(at));
        let base = base.filter_map(|(name, id)| Some((std::str::from_utf8(name).ok()?, id)));
        base.chain(self.own.iter().map(|(name, &id)| (&**name, id)))
    }

    fn entry(&self, at: usize) -> Option<(&'static [u8], u32)> {
        let entry = self.sorted.get(at)?;
        let start = start(entry);
        let end = self.sorted.get(at + 1).map_or(self.text.len(), self::start);
        let [_, _, _, _, id @ ..] = *entry;
        Some((self.text.get(start..end)?, u32::from_le_bytes(id)))
    }

    pub(crate) fn put(&self, out: &mut Writer) {
        let mut all: Vec<_> = self.iter().collect();
        all.sort_unstable();
        out.len(all.len());
        let mut start = 0;
        for (name, id) in &all {
            out.u32(start);
            out.u32(*id);
            start += u32::try_from(name.len()).expect("a name's length is a u32");
        }
        out.str(&all.iter().map(|(name, _)| *name).collect::<String>());
    }

    /// What [Self::put] wrote, left in place.
    pub(crate) fn get_from(input: &mut Reader<'static>) -> Option<Self> {
        let count = input.len()?;
        let sorted = input.bytes(count.checked_mul(8)?)?.as_chunks().0;
        let size = input.len()?;
        Some(Self { sorted, text: input.bytes(size)?, own: FastMap::default() })
    }
}

fn start(entry: &[u8; 8]) -> usize {
    let [start @ .., _, _, _, _] = *entry;
    u32::from_le_bytes(start) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_found_in_bytes_and_beside_them() {
        let mut written = Names::default();
        let all = ["b", "", "ab", "é", "a", "prelude:x", "prelude:xy"];
        for (id, name) in all.iter().enumerate() {
            written.insert(name, id as u32);
        }
        let mut out = Writer::default();
        written.put(&mut out);
        let mut names = Names::get_from(&mut Reader { input: out.out.leak() }).unwrap();
        names.insert("own", 7);
        names.insert("a", 8);
        for (id, name) in all.iter().enumerate() {
            assert_eq!(names.get(name), Some(if *name == "a" { 8 } else { id as u32 }), "{name}");
        }
        assert_eq!((names.get("own"), names.get("prelude"), names.get("z")), (Some(7), None, None));
        assert_eq!(names.iter().count(), all.len() + 2);
    }
}
