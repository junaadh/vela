//! Inline caches: what a named property access found last time, and when that still holds.
//!
//! An own property depends on the object's structure alone. Everything else (an inherited
//! property, an absent one, adding one that no setter up the chain takes) also depends on
//! every object of the prototype chain. Each chain has a counter: a cache keeps the count
//! it saw, and a change to the structure of any object in the chain moves the counter on
//! ([`Chains::changed`]). So a hit is one comparison, however long the chain.

use crate::FastMap;
use crate::shape::NO_PROTO;

/// An inline cache for one named property access. A get hits when the object has structure
/// `shape`: the value is in `slot` of `holder`. A set hits on the same test, writes `slot`
/// and moves the object to structure `next` (the same one when the property existed).
/// Compiled code reads it, by [crate::tier::layout].
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub(crate) struct Ic {
    /// A structure, with [`GETTER`] for an accessor; or a kind of primitive or array
    /// ([`STRINGS`] and the rest).
    pub shape: u32,
    pub slot: u32,
    pub next: u32,
    /// The prototype that has the property; `NO_PROTO` for the object itself, [`ABSENT`]
    /// when none has.
    pub holder: u32,
    /// What it assumes of the object's prototypes, unless it finds an own property.
    pub chain: Chain,
}

/// In `Ic::shape`: `slot` holds an accessor. No object's structure has it, so the paths that
/// read a value miss.
pub(crate) const GETTER: u32 = 1 << 31;

/// The `shape` of a cache for strings, for arrays with no properties of their own (so with
/// the usual prototype) and for numbers: no structure's id.
pub(crate) const STRINGS: u32 = u32::MAX - 1;
pub(crate) const ARRAYS: u32 = u32::MAX - 2;
pub(crate) const NUMBERS: u32 = u32::MAX - 3;

/// The `holder` of a property no object of the chain has.
pub(crate) const ABSENT: u32 = u32::MAX - 1;

impl Ic {
    /// Matches no object.
    pub(crate) const EMPTY: Ic = Ic {
        shape: u32::MAX,
        slot: 0,
        next: 0,
        holder: NO_PROTO,
        chain: Chain::NEVER,
    };

    /// An own property in `slot` of objects with structure `shape`.
    pub(crate) fn existing(shape: u32, slot: u32) -> Ic {
        Ic { shape, slot, next: shape, holder: NO_PROTO, chain: Chain::ALWAYS }
    }

    /// Whether it finds an accessor.
    pub(crate) fn gets(&self) -> bool {
        self.shape < NUMBERS && self.shape & GETTER != 0
    }

    /// Whether it finds an own data property of the object.
    pub(crate) fn own(&self) -> bool {
        self.holder == NO_PROTO && self.shape & GETTER == 0
    }
}

/// A prototype chain and the count of its changes a cache saw.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub(crate) struct Chain {
    pub(crate) id: u32,
    pub(crate) count: u32,
}

impl Chain {
    /// No prototype: nothing can change.
    pub(crate) const ALWAYS: Chain = Chain { id: 0, count: 1 };
    /// Never holds: a chain with a proxy in it.
    pub(crate) const NEVER: Chain = Chain { id: 0, count: 0 };
}

/// Where a [Chain] has its two parts; and the size of a count of changes, and where in it that is.
pub(crate) const CHAIN_ID: usize = std::mem::offset_of!(Chain, id);
pub(crate) const CHAIN_COUNT: usize = std::mem::offset_of!(Chain, count);
pub(crate) const COUNT: usize = size_of::<Count>();
pub(crate) const COUNTED: usize = std::mem::offset_of!(Count, count);

struct Count {
    count: u32,
    /// Whether the chain's objects are watched: not since the last change.
    live: bool,
}

pub(crate) struct Chains {
    counts: Vec<Count>,
    /// The chains each watched object is in.
    users: FastMap<u32, FastMap<u32, ()>>,
}

impl Default for Chains {
    fn default() -> Self {
        Chains { counts: vec![Count { count: 1, live: true }], users: FastMap::default() }
    }
}

impl Chains {
    pub(crate) fn clear(&mut self) {
        self.counts.truncate(1);
        self.users.clear();
    }

    pub(crate) fn counts(&self) -> *const u8 {
        self.counts.as_ptr().cast()
    }

    /// Whether nothing in `chain` changed since it was made.
    #[inline(always)]
    pub(crate) fn holds(&self, chain: Chain) -> bool {
        self.counts.get(chain.id as usize).is_some_and(|c| c.count == chain.count)
    }

    /// Chain `id` as it is now, if its objects are watched.
    #[inline]
    pub(crate) fn live(&self, id: u32) -> Option<Chain> {
        let chain = self.counts.get(id as usize)?;
        chain.live.then_some(Chain { id, count: chain.count })
    }

    /// A chain not watched yet.
    pub(crate) fn add(&mut self) -> u32 {
        self.counts.push(Count { count: 1, live: false });
        self.counts.len() as u32 - 1
    }

    /// Watches `objects`, all those of chain `id`.
    pub(crate) fn watch(&mut self, id: u32, objects: &[u32]) -> Chain {
        for &object in objects {
            self.users.entry(object).or_default().insert(id, ());
        }
        let chain = &mut self.counts[id as usize];
        chain.live = true;
        Chain { id, count: chain.count }
    }

    /// The structure of watched object `index` changes: no cache of its chains holds.
    #[cold]
    #[inline(never)]
    pub(crate) fn changed(&mut self, index: u32) {
        for (id, ()) in self.users.remove(&index).unwrap_or_default() {
            let chain = &mut self.counts[id as usize];
            chain.count += 1;
            chain.live = false;
        }
    }
}

/// What lookups found last, by structure and name, for all sites: an access that meets more
/// structures than its own cache holds finds most of them here. Compiled code looks in it
/// too, by `at` and `shift` and the same hash.
#[repr(C)]
pub(crate) struct Shared {
    /// Where `entries` is, or one that matches nothing.
    at: usize,
    /// Leaves as many bits of a hash as count the entries.
    shift: u32,
    /// None, or a power of two of them.
    entries: Vec<Entry>,
    filled: usize,
}

/// A structure and a name, and what was found for them.
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct Entry {
    shape: u32,
    atom: u32,
    ic: Ic,
}

const NONE: Entry = Entry { shape: u32::MAX, atom: u32::MAX, ic: Ic::EMPTY };
static EMPTY: [Entry; 1] = [NONE];

/// The hash of a structure and a name is each by its factor, one over the other.
pub(crate) const HASH_SHAPE: u32 = 0x9E37_79B1;
pub(crate) const HASH_ATOM: u32 = 0x85EB_CA77;
pub(crate) const SHARED_AT: usize = std::mem::offset_of!(Shared, at);
pub(crate) const SHARED_SHIFT: usize = std::mem::offset_of!(Shared, shift);
pub(crate) const ENTRY: usize = size_of::<Entry>();
pub(crate) const ENTRY_SHAPE: usize = std::mem::offset_of!(Entry, shape);
pub(crate) const ENTRY_ATOM: usize = std::mem::offset_of!(Entry, atom);
pub(crate) const ENTRY_IC: usize = std::mem::offset_of!(Entry, ic);

impl Default for Shared {
    fn default() -> Self {
        Shared { at: EMPTY.as_ptr() as usize, shift: 32, entries: Vec::new(), filled: 0 }
    }
}

impl Shared {
    const FIRST: usize = 1 << 9;
    const MOST: usize = 1 << 14;

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    #[inline(always)]
    fn place(&self, shape: u32, atom: u32) -> usize {
        let mixed = shape.wrapping_mul(HASH_SHAPE) ^ atom.wrapping_mul(HASH_ATOM);
        (u64::from(mixed) >> self.shift) as usize
    }

    /// Has `len` places from here on. The place of an entry is the first bits of its hash, so
    /// among more of them no two come to share one.
    #[cold]
    fn resize(&mut self, len: usize) {
        let before = std::mem::replace(&mut self.entries, vec![NONE; len]);
        self.at = self.entries.as_ptr() as usize;
        self.shift = 32 - len.trailing_zeros();
        for entry in before.into_iter().filter(|entry| entry.shape != u32::MAX) {
            let place = self.place(entry.shape, entry.atom);
            self.entries[place] = entry;
        }
    }

    /// The caller checks the chain.
    #[inline(always)]
    pub(crate) fn get(&self, shape: u32, atom: u32) -> Option<Ic> {
        let entry = self.entries.get(self.place(shape, atom))?;
        (entry.shape == shape && entry.atom == atom).then_some(entry.ic)
    }

    pub(crate) fn put(&mut self, shape: u32, atom: u32, ic: Ic) {
        if self.entries.is_empty() {
            self.resize(Self::FIRST);
        }
        let mut place = self.place(shape, atom);
        let Entry { shape: of, atom: name, .. } = self.entries[place];
        // One pushes another out: more room, if that is what they lack.
        if of != u32::MAX && (of, name) != (shape, atom) && self.filled * 2 > self.entries.len() && self.entries.len() < Self::MOST {
            self.resize(self.entries.len() * 2);
            place = self.place(shape, atom);
        }
        self.filled += usize::from(self.entries[place].shape == u32::MAX);
        self.entries[place] = Entry { shape, atom, ic };
    }
}
