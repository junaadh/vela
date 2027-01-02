//! Code made ahead of time, by the region it is of.

use crate::library::{Code, Way};
#[cfg(feature = "compile")]
use crate::{ALIGNED, Codegen, Processor};
use std::borrow::Cow;
use std::cell::OnceCell;
use std::cmp::Ordering;
use std::collections::HashMap;
#[cfg(feature = "compile")]
use std::collections::{BTreeMap, btree_map::Entry};
use std::hash::BuildHasher;
use std::ops::Range;
use std::sync::Arc;
#[cfg(feature = "compile")]
use vela_ir::ffi::Signature;
use vela_sys::executable::Executable;
use vela_vm::tier::{Region, bits, layout, layout_of_calls};

const MAGIC: &[u8; 8] = b"VELAAO14";

/// What the code depends on beside its region: the processor, the system, and how values and
/// steps look (the version covers what the steps mean).
pub fn stamp() -> String {
    let values = [bits::INT_TOP, bits::NUM_MAX, bits::UNDEFINED, bits::NULL, bits::FALSE, bits::UNINIT, bits::CELL_TOP, bits::OBJECT_TOP, bits::HOLE];
    format!("{} {} {} {values:x?} {:?} {:?}", env!("CARGO_PKG_VERSION"), std::env::consts::ARCH, std::env::consts::OS, layout::ALL, layout_of_calls::ALL)
}

/// A region, by its [Region::key]: two hashes of that, which no two regions of a program share but by
/// a chance of one in 2^90 or so. All zero for what functions share, which is of no region.
type Name = [u64; 2];
const SHARED: Name = [0; 2];

/// The name of what [list_of] gives, which is of no region either.
const LIST: Name = [1, 0];

fn name(region: &Region) -> Name {
    hashed(&region.key(), [0x5645_4c41, 0x4a49_5421])
}

fn hashed(key: &[u8], seeds: [u64; 2]) -> Name {
    seeds.map(|seed| foldhash::quality::FixedState::with_seed(seed).hash_one(key))
}

fn bytes_of(name: Name) -> [u8; 16] {
    let [a, b] = name.map(u64::to_le_bytes);
    std::array::from_fn(|at| if at < 8 { a[at] } else { b[at - 8] })
}

/// What the code of C functions called in that way is found by: that of any call, and that of
/// one with numbers and booleans alone. No region has such a name but by the same chance.
pub(crate) fn names_of_calls(Way(way): &Way) -> [[u8; 16]; 2] {
    [0, 1].map(|quick| {
        let mut key = way.clone();
        key.push(quick);
        bytes_of(hashed(&key, [0x4643_414c, 0x4c53_4643]))
    })
}

/// The name that [name_of] gave.
fn named(found_by: &[u8; 16]) -> Name {
    [0, 8].map(|at| u64::from_le_bytes(std::array::from_fn(|byte| found_by[at + byte])))
}

/// What the code of `region` is found by in [Archive::of_parts].
pub fn name_of(region: &Region) -> [u8; 16] {
    bytes_of(name(region))
}

/// A part that says which functions of Vela's library, by their numbers, the code was made for: a
/// bit each. See [vela_vm::tier::Compiler::library].
pub fn list_of(functions: &[u32]) -> Part<'static> {
    let mut bits = vec![0; functions.iter().max().map_or(0, |&last| last as usize / 8 + 1)];
    for &func in functions {
        bits[func as usize / 8] |= 1 << (func % 8);
    }
    let found_by = std::array::from_fn(|at| LIST[at / 8].to_le_bytes()[at % 8]);
    (found_by, Cow::Owned(bits))
}

/// An entry of the index: the name, then where the code starts and how long it is.
const ENTRY: usize = 24;

/// How much code is put where it can run at once: of a whole library a program runs a little.
/// A multiple of the system's pages.
const PIECE: usize = 1 << 18;

/// Code made before, with its [name_of].
pub type Part<'a> = ([u8; 16], Cow<'a, [u8]>);

/// The code of a program's loops and functions.
pub struct Archive(Codes);

enum Codes {
    Read {
        /// Sorted by name.
        index: &'static [u8],
        /// All code, one after another.
        code: &'static [u8],
        /// Each [PIECE] of it where it can run, once a function needs it.
        placed: Box<[OnceCell<Option<Arc<Executable>>>]>,
    },
    /// Of the executable that is running: each can run where it is.
    Linked { stubs: &'static [u8], functions: HashMap<Name, &'static [u8]> },
}

impl Archive {
    /// The archive of `regions`, for [Archive::read], and how many it has: those that are the
    /// same are one, and those there is no code for are left out.
    /// `None` on an architecture there is no code for.
    #[cfg(feature = "compile")]
    pub fn build<'a>(regions: impl IntoIterator<Item = &'a Region>) -> Option<(Vec<u8>, usize)> {
        Self::build_with(regions, &[], &[])
    }

    /// [Archive::build] with `parts` after the regions: what [Codegen::compile] gave for others, for
    /// [Processor::Any] and in this build of Vela. Beside them it has the code for calls of C
    /// functions with `signatures`.
    #[cfg(feature = "compile")]
    pub fn build_with<'a>(regions: impl IntoIterator<Item = &'a Region>, parts: &[Part], signatures: &[Signature]) -> Option<(Vec<u8>, usize)> {
        let mut codegen = Codegen::new(Processor::Any)?;
        let mut all = codegen.stubs()?;
        let mut index: BTreeMap<Name, (u32, u32)> = BTreeMap::from([(SHARED, (0, all.len() as u32))]);
        for region in regions {
            let Entry::Vacant(entry) = index.entry(name(region)) else { continue };
            let Some(code) = codegen.compile(region, None) else { continue };
            entry.insert(append(&mut all, &code)?);
        }
        for (found_by, code) in parts {
            if let Entry::Vacant(entry) = index.entry(named(found_by)) {
                entry.insert(append(&mut all, code)?);
            }
        }
        let count = index.len() - 1 - usize::from(index.contains_key(&LIST));
        for (found_by, code) in codegen.calls(signatures) {
            index.insert(named(&found_by), append(&mut all, &code)?);
        }
        Some((written(&index, &all), count))
    }

    /// The archive of `parts` alone, each one there once, which [Codegen::compile] gave in this build of
    /// Vela with the `stubs` of the same processor.
    #[cfg(feature = "compile")]
    pub(crate) fn of_code(stubs: &[u8], parts: &[Part]) -> Option<Vec<u8>> {
        let mut all = stubs.to_vec();
        let mut index = BTreeMap::from([(SHARED, (0, all.len() as u32))]);
        for (found_by, code) in parts {
            index.insert(named(found_by), append(&mut all, code)?);
        }
        Some(written(&index, &all))
    }

    /// The parts that [Archive::of_code] was given.
    #[cfg(feature = "compile")]
    pub(crate) fn parts(&self) -> impl Iterator<Item = Part<'_>> {
        let (index, all): (&'static [u8], &'static [u8]) = if let Codes::Read { index, code, .. } = &self.0 { (index, code) } else { (&[], &[]) };
        index.as_chunks::<ENTRY>().0.iter().filter_map(|entry| {
            let found_by = *entry.first_chunk()?;
            let code = all.get(find(entry, named(&found_by))?)?;
            (named(&found_by) != SHARED).then_some((found_by, Cow::Borrowed(code)))
        })
    }

    /// What [Archive::build] made. `None` for bytes that are no archive, or one for another
    /// Vela, processor or system: the program then runs without it.
    ///
    /// # Safety
    ///
    /// `bytes` are what `build` gave, unchanged: they hold code that is run as it is.
    pub unsafe fn read(bytes: &'static [u8]) -> Option<Self> {
        let (counts, rest) = bytes.strip_prefix(MAGIC)?.split_at_checked(8)?;
        let count = |at: usize| Some(u32::from_le_bytes(counts.get(at..at + 4)?.try_into().ok()?) as usize);
        let (made_for, rest) = rest.split_at_checked(count(0)?)?;
        if made_for != stamp().as_bytes() {
            return None;
        }
        let (index, code) = rest.split_at_checked(count(4)?.checked_mul(ENTRY)?)?;
        let placed = code.chunks(PIECE).map(|_| OnceCell::new()).collect();
        Some(Self(Codes::Read { index, code, placed }))
    }

    /// Of functions and loops that a linker put in this executable, each with its [name_of], with
    /// what [crate::Codegen::stubs] gave. `None` when `made_for` is not this [stamp].
    ///
    /// # Safety
    ///
    /// Each is what [crate::Codegen::compile] gave for the region of that name, or
    /// [crate::Codegen::calls] under it, for [crate::Processor::Any], unchanged and where it can run.
    pub unsafe fn of_parts(made_for: &[u8], stubs: &'static [u8], functions: impl Iterator<Item = ([u8; 16], &'static [u8])>) -> Option<Self> {
        if made_for != stamp().as_bytes() {
            return None;
        }
        let functions = functions.map(|(found_by, code)| (named(&found_by), code)).collect();
        Some(Self(Codes::Linked { stubs, functions }))
    }

    /// How many loops and functions it has, and pieces of code that call C functions.
    pub fn len(&self) -> usize {
        let all = match &self.0 {
            Codes::Read { index, .. } => (index.len() / ENTRY).saturating_sub(1),
            Codes::Linked { functions, .. } => functions.len(),
        };
        all - usize::from(self.library().is_some())
    }

    /// What [list_of] gave, when the code has that of the library.
    pub(crate) fn library(&self) -> Option<&'static [u8]> {
        self.named(LIST)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// What functions share.
    pub(crate) fn stubs(&self) -> Option<&'static [u8]> {
        match &self.0 {
            Codes::Read { index, code, .. } => code.get(find(index, SHARED)?),
            Codes::Linked { stubs, .. } => Some(stubs),
        }
    }

    pub(crate) fn get(&self, region: &Region) -> Option<&'static [u8]> {
        self.named(name(region))
    }

    /// The code that is found by `found_by`, a [name_of].
    pub fn part(&self, found_by: &[u8; 16]) -> Option<&'static [u8]> {
        self.named(named(found_by))
    }

    fn named(&self, name: Name) -> Option<&'static [u8]> {
        match &self.0 {
            Codes::Read { index, code, .. } => code.get(find(index, name)?),
            Codes::Linked { functions, .. } => functions.get(&name).copied(),
        }
    }

    /// Where the code of `region` can run, and what that lasts as long as.
    pub(crate) fn placed(&self, region: &Region) -> Option<(*const u8, Option<Arc<Executable>>)> {
        self.place(name(region))
    }

    /// The same for the code that calls C functions in that way.
    pub(crate) fn call(&self, way: &Way) -> Option<(Code, Option<Arc<Executable>>)> {
        let [thunk, quick] = names_of_calls(way).map(|found_by| named(&found_by));
        let (thunk, kept) = self.place(thunk)?;
        Some((Code { thunk, quick: self.place(quick).map(|(quick, _)| quick) }, kept))
    }

    fn place(&self, name: Name) -> Option<(*const u8, Option<Arc<Executable>>)> {
        match &self.0 {
            Codes::Read { index, code, placed } => {
                let place = find(index, name)?;
                let function = code.get(place.clone())?;
                let piece = place.start / PIECE;
                let start = piece * PIECE;
                let end = code.len().min(start + PIECE);
                if place.end > end {
                    // It is in more than one piece, and gets memory of its own.
                    let own = Arc::new(Executable::new(function).ok()?);
                    return Some((own.as_ptr(), Some(own)));
                }
                let all = placed.get(piece)?.get_or_init(|| Executable::new(&code[start..end]).ok().map(Arc::new)).clone()?;
                // SAFETY: inside the memory, which has all of the piece and so all of the function.
                Some((unsafe { all.as_ptr().add(place.start - start) }, Some(all)))
            }
            Codes::Linked { functions, .. } => Some((functions.get(&name)?.as_ptr(), None)),
        }
    }
}

/// An archive: where `index` says each part is in `all`, and that.
#[cfg(feature = "compile")]
fn written(index: &BTreeMap<Name, (u32, u32)>, all: &[u8]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    let stamp = stamp();
    for number in [stamp.len(), index.len()] {
        out.extend((number as u32).to_le_bytes());
    }
    out.extend(stamp.as_bytes());
    for ([a, b], (start, len)) in index {
        out.extend(a.to_le_bytes());
        out.extend(b.to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend(len.to_le_bytes());
    }
    out.extend(all);
    out
}

/// Puts `code` after `all`, in one [PIECE] if it fits in one: where it is, and its length.
#[cfg(feature = "compile")]
fn append(all: &mut Vec<u8>, code: &[u8]) -> Option<(u32, u32)> {
    let mut start = all.len().next_multiple_of(ALIGNED);
    if code.len() <= PIECE && start % PIECE + code.len() > PIECE {
        start = start.next_multiple_of(PIECE);
    }
    all.resize(start, 0);
    all.extend_from_slice(code);
    Some((u32::try_from(start).ok()?, u32::try_from(code.len()).ok()?))
}

/// Where `index` says the code of that name is.
fn find(index: &[u8], name: Name) -> Option<Range<usize>> {
    let word = |at: usize| u64::from_le_bytes(index[at..at + 8].try_into().expect("8 bytes"));
    let (mut from, mut to) = (0, index.len() / ENTRY);
    while from < to {
        let at = (from + to) / 2;
        match [word(at * ENTRY), word(at * ENTRY + 8)].cmp(&name) {
            Ordering::Less => from = at + 1,
            Ordering::Greater => to = at,
            Ordering::Equal => {
                let place = word(at * ENTRY + 16);
                let start = place as u32 as usize;
                return Some(start..start + (place >> 32) as usize);
            }
        }
    }
    None
}
