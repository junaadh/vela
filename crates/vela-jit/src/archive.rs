//! Code made ahead of time, by the region it is of.

use crate::{ALIGNED, Codegen, Processor};
use std::cell::OnceCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::collections::btree_map::Entry;
use std::hash::BuildHasher;
use std::ops::Range;
use std::sync::Arc;
use vela_sys::executable::Executable;
use vela_vm::tier::{Region, bits, layout, layout_of_calls};

const MAGIC: &[u8; 8] = b"VELAAOT5";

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

fn name(region: &Region) -> Name {
    let key = region.key();
    [0x5645_4c41, 0x4a49_5421].map(|seed| foldhash::quality::FixedState::with_seed(seed).hash_one(&*key))
}

/// What the code of `region` is found by in [Archive::of_parts].
pub fn name_of(region: &Region) -> [u8; 16] {
    let [a, b] = name(region).map(u64::to_le_bytes);
    std::array::from_fn(|at| if at < 8 { a[at] } else { b[at - 8] })
}

/// An entry of the index: the name, then where the code starts and how long it is.
const ENTRY: usize = 24;

/// The code of a program's loops and functions.
pub struct Archive(Codes);

enum Codes {
    Read {
        /// Sorted by name.
        index: &'static [u8],
        /// All code, one after another.
        code: &'static [u8],
        /// It where it can run, once a function needs it.
        placed: OnceCell<Option<Arc<Executable>>>,
    },
    /// Of the executable that is running: each can run where it is.
    Linked { stubs: &'static [u8], functions: HashMap<Name, &'static [u8]> },
}

impl Archive {
    /// The archive of `regions`, for [Archive::read], and how many it has: those that are the
    /// same are one, and those there is no code for are left out.
    /// `None` on an architecture there is no code for.
    pub fn build<'a>(regions: impl IntoIterator<Item = &'a Region>) -> Option<(Vec<u8>, usize)> {
        let mut codegen = Codegen::new(Processor::Any)?;
        let mut all = codegen.stubs()?;
        let mut index: BTreeMap<Name, (u32, u32)> = BTreeMap::from([(SHARED, (0, all.len() as u32))]);
        for region in regions {
            let Entry::Vacant(entry) = index.entry(name(region)) else { continue };
            let Some(code) = codegen.compile(region, None) else { continue };
            all.resize(all.len().next_multiple_of(ALIGNED), 0);
            entry.insert((u32::try_from(all.len()).ok()?, code.len() as u32));
            all.extend(code);
        }
        let mut out = MAGIC.to_vec();
        let stamp = stamp();
        for number in [stamp.len(), index.len()] {
            out.extend((number as u32).to_le_bytes());
        }
        out.extend(stamp.as_bytes());
        for ([a, b], (start, len)) in &index {
            out.extend(a.to_le_bytes());
            out.extend(b.to_le_bytes());
            out.extend(start.to_le_bytes());
            out.extend(len.to_le_bytes());
        }
        out.extend(all);
        Some((out, index.len() - 1))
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
        Some(Self(Codes::Read { index, code, placed: OnceCell::new() }))
    }

    /// Of functions and loops that a linker put in this executable, each with its [name_of], with
    /// what [Codegen::stubs] gave. `None` when `made_for` is not this [stamp].
    ///
    /// # Safety
    ///
    /// Each is what [Codegen::compile] gave for the region of that name, for [Processor::Any],
    /// unchanged and where it can run.
    pub unsafe fn of_parts(made_for: &[u8], stubs: &'static [u8], functions: impl Iterator<Item = ([u8; 16], &'static [u8])>) -> Option<Self> {
        if made_for != stamp().as_bytes() {
            return None;
        }
        let word = |name: &[u8; 16], at: usize| u64::from_le_bytes(std::array::from_fn(|byte| name[at + byte]));
        let functions = functions.map(|(name, code)| ([word(&name, 0), word(&name, 8)], code)).collect();
        Some(Self(Codes::Linked { stubs, functions }))
    }

    /// How many loops and functions it has.
    pub fn len(&self) -> usize {
        match &self.0 {
            Codes::Read { index, .. } => (index.len() / ENTRY).saturating_sub(1),
            Codes::Linked { functions, .. } => functions.len(),
        }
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
        match &self.0 {
            Codes::Read { index, code, .. } => code.get(find(index, name(region))?),
            Codes::Linked { functions, .. } => functions.get(&name(region)).copied(),
        }
    }

    /// Where the code of `region` can run, and what that lasts as long as.
    pub(crate) fn placed(&self, region: &Region) -> Option<(*const u8, Option<Arc<Executable>>)> {
        match &self.0 {
            Codes::Read { index, code, placed } => {
                let place = find(index, name(region))?;
                let at = code.get(place.clone()).map(|_| place.start)?;
                let all = placed.get_or_init(|| Executable::new(code).ok().map(Arc::new)).clone()?;
                // SAFETY: inside the memory, which has all of the code.
                Some((unsafe { all.as_ptr().add(at) }, Some(all)))
            }
            Codes::Linked { functions, .. } => Some((functions.get(&name(region))?.as_ptr(), None)),
        }
    }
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
