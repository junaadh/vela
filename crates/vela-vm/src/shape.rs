//! Structures (JavaScriptCore's name; V8 says maps, the literature hidden classes): an
//! object's property names and their slot order, shared by every object built the same way.
//!
//! Structures form a tree rooted at the empty structure. Adding property `p` to an object
//! moves it along the `p` transition, created the first time. Two objects that gained the
//! same properties in the same order share a structure, so an inline cache that saw one
//! structure knows the slot of a name for all of them.
//!
//! A structure also fixes the object's prototype (as in JSC): each prototype has its own
//! empty root structure, so a cache that checks the structure knows the prototype too.
//!
//! A structure also records each property's attributes (writable, enumerable,
//! configurable): objects whose properties differ only in attributes have different
//! structures, so a cache keyed by structure knows those too. A root says whether its
//! objects can gain properties (`Object.preventExtensions`, `seal` and `freeze` move an
//! object onto a non-extensible root).
//!
//! A small structure finds a name by walking its chain to the root. A larger one builds
//! a table, which moves to the child when a property is added (as in JSC), so filling an
//! object one property at a time stays O(1) per property.

use crate::FastMap as HashMap;
use crate::value::Val;

/// The empty structure with no prototype.
pub(crate) const ROOT: u32 = 0;
const NONE: u32 = u32::MAX;
/// No prototype: an object index no object has.
pub(crate) const NO_PROTO: u32 = u32::MAX;
/// Up to this many properties a lookup walks the chain instead of building a table.
pub(crate) const WALK: u32 = 8;
/// With more properties than this, a structure is a dictionary's: few others share it, and
/// its table is worth freeing.
const WIDE: u32 = 256;
/// The most properties a new instance gets room for at once, as others with its prototype have.
const ROOMY: u32 = 64;

/// Property attributes, as JavaScript's property descriptors have them.
pub(crate) const WRITABLE: u8 = 1;
pub(crate) const ENUMERABLE: u8 = 2;
pub(crate) const CONFIGURABLE: u8 = 4;
/// A getter and setter, stored as a two-element array in the slot; never `WRITABLE`.
pub(crate) const ACCESSOR: u8 = 8;
/// With `ACCESSOR`: a module namespace object's property, whose getter reads an export
/// live. JavaScript describes it as a writable data property.
pub(crate) const EXPORT: u8 = 16;
/// An ordinary property, as assignment and object literals make.
pub(crate) const DATA: u8 = WRITABLE | ENUMERABLE | CONFIGURABLE;

struct Shape {
    parent: u32,
    /// For a suffix, the original shape whose lookup table it reuses.
    suffix_of: u32,
    /// The property this structure added: the one in slot `len - 1`. A root added none: the
    /// chain of its prototypes in `cache::Chains`, or `NONE`.
    atom: u32,
    /// Its attributes.
    flags: u8,
    /// Whether objects with this structure can gain properties (from the root).
    extensible: bool,
    len: u32,
    /// The prototype object of every object with this structure, or `NO_PROTO`.
    proto: u32,
    /// The empty structure this one descends from.
    root: u32,
    /// On a root, the bounded initial capacity for its objects. On others, which of
    /// `Shapes::listings` is theirs, or `NONE`.
    widest: u32,
    transitions: Transitions,
    /// Name to slot and attributes, built on demand for structures with more than `WALK`
    /// properties.
    table: Option<Box<HashMap<u32, (u32, u8)>>>,
    /// Whether every property is an ordinary one (`DATA`).
    data: bool,
}

/// The keys of objects with one structure, which `Object.keys`, `{...x}` and the rest copy.
pub(crate) struct Listing {
    /// The enumerable string keys, in JavaScript's order. The heap keeps them alive.
    pub keys: Box<[Val]>,
    /// Whether the properties are ordinary ones, in the order of their slots.
    pub plain: bool,
    /// A structure, if none of the properties is in it: that of `Object.prototype`, where
    /// one could be a setter.
    pub clear_of: u32,
}

/// The structures one more property leads to, by its name and attributes. Nearly every
/// structure has one at most, which needs no table.
#[derive(Default)]
enum Transitions {
    #[default]
    None,
    One(u32, u8, u32),
    Many(Box<HashMap<(u32, u8), u32>>),
}

impl Transitions {
    fn get(&self, atom: u32, flags: u8) -> Option<u32> {
        match self {
            Transitions::None => None,
            &Transitions::One(name, attributes, child) => (name == atom && attributes == flags).then_some(child),
            Transitions::Many(children) => children.get(&(atom, flags)).copied(),
        }
    }

    /// Adds one that is not there.
    fn insert(&mut self, atom: u32, flags: u8, child: u32) {
        match self {
            Transitions::None => *self = Transitions::One(atom, flags, child),
            &mut Transitions::One(name, attributes, first) => {
                *self = Transitions::Many(Box::new(HashMap::from_iter([((name, attributes), first), ((atom, flags), child)])));
            }
            Transitions::Many(children) => {
                children.insert((atom, flags), child);
            }
        }
    }
}

impl Shape {
    fn root(proto: u32, id: u32, extensible: bool) -> Shape {
        Shape {
            parent: NONE,
            suffix_of: NONE,
            atom: NONE,
            flags: 0,
            extensible,
            len: 0,
            proto,
            root: id,
            widest: 0,
            transitions: Transitions::None,
            table: None,
            data: true,
        }
    }
}

pub(crate) struct Shapes {
    shapes: Vec<Shape>,
    /// The empty structure of each prototype, extensible or not.
    roots: HashMap<(u32, bool), u32>,
    suffixes: HashMap<u32, u32>,
    /// The keys of structures something listed (`Heap::listed`). The first is for the empty ones.
    listings: Vec<Option<Listing>>,
    /// What a structure becomes with a string of some length wrapped (`Heap::wrap_string`).
    wrappers: HashMap<(u32, u32), u32>,
}

impl Default for Shapes {
    fn default() -> Self {
        Shapes {
            shapes: vec![Shape::root(NO_PROTO, ROOT, true)],
            roots: HashMap::default(),
            suffixes: HashMap::default(),
            listings: Vec::new(),
            wrappers: HashMap::default(),
        }
    }
}

impl Shapes {
    pub(crate) fn reset(&mut self) {
        self.shapes.clear();
        self.shapes.push(Shape::root(NO_PROTO, ROOT, true));
        self.roots.clear();
        self.suffixes.clear();
        self.listings.clear();
        self.wrappers.clear();
    }

    pub(crate) fn wrapper(&self, shape: u32, len: u32) -> Option<u32> {
        self.wrappers.get(&(shape, len)).copied()
    }

    pub(crate) fn set_wrapper(&mut self, shape: u32, len: u32, wrapped: u32) {
        self.wrappers.insert((shape, len), wrapped);
    }

    /// The empty structure of objects whose prototype is object `proto`.
    pub(crate) fn root(&mut self, proto: u32) -> u32 {
        self.root_with(proto, true)
    }

    /// The empty structure of objects with prototype `proto` that can or cannot gain
    /// properties.
    pub(crate) fn root_with(&mut self, proto: u32, extensible: bool) -> u32 {
        if proto == NO_PROTO && extensible {
            return ROOT;
        }
        let next = self.shapes.len() as u32;
        let shapes = &mut self.shapes;
        *self.roots.entry((proto, extensible)).or_insert_with(|| {
            shapes.push(Shape::root(proto, next, extensible));
            next
        })
    }

    /// An empty structure with prototype `proto` that nothing else gets.
    pub(crate) fn lone(&mut self, proto: u32, extensible: bool) -> u32 {
        let id = self.shapes.len() as u32;
        self.shapes.push(Shape::root(proto, id, extensible));
        id
    }

    /// Whether objects with structure `shape` can gain properties.
    #[inline]
    pub(crate) fn extensible(&self, shape: u32) -> bool {
        self.shapes.get(shape as usize).is_none_or(|s| s.extensible)
    }

    /// The prototype of objects with structure `shape`.
    #[inline(always)]
    pub(crate) fn proto(&self, shape: u32) -> u32 {
        self.shapes.get(shape as usize).map_or(NO_PROTO, |s| s.proto)
    }

    /// The empty structure `shape` descends from.
    pub(crate) fn root_of(&self, shape: u32) -> u32 {
        self.shapes.get(shape as usize).map_or(ROOT, |s| s.root)
    }

    /// Whether every property of `shape` is an ordinary one.
    pub(crate) fn all_data(&self, shape: u32) -> bool {
        self.shapes.get(shape as usize).is_some_and(|s| s.data)
    }

    /// The place for the listing of `shape`, made now if it has none.
    pub(crate) fn listing(&mut self, shape: u32) -> &mut Option<Listing> {
        let shape = &mut self.shapes[shape as usize];
        if self.listings.is_empty() {
            self.listings.push(None);
        }
        let at = if shape.len == 0 { &mut 0 } else { &mut shape.widest };
        if *at == NONE {
            *at = self.listings.len() as u32;
            self.listings.push(None);
        }
        &mut self.listings[*at as usize]
    }

    /// The chain of caches' assumptions about the prototypes of `shape`, if it has one yet.
    #[inline]
    pub(crate) fn chain(&self, shape: u32) -> Option<u32> {
        let root = self.shapes.get(shape as usize)?.root;
        let chain = self.shapes.get(root as usize)?.atom;
        (chain != NONE).then_some(chain)
    }

    pub(crate) fn set_chain(&mut self, shape: u32, chain: u32) {
        let root = self.shapes[shape as usize].root;
        self.shapes[root as usize].atom = chain;
    }

    /// How many properties objects starting at root `root` grow to, at most so far.
    #[inline(always)]
    pub(crate) fn widest(&self, root: u32) -> u32 {
        self.shapes.get(root as usize).map_or(0, |s| s.widest)
    }

    /// Every object some structure uses as a prototype. Structures are not collected, so
    /// these stay alive.
    pub(crate) fn protos(&self) -> impl Iterator<Item = u32> + '_ {
        self.roots.keys().map(|&(proto, _)| proto).filter(|&proto| proto != NO_PROTO)
    }

    /// How many structures exist: they are not collected, only reset with the heap.
    pub(crate) fn count(&self) -> usize {
        self.shapes.len()
    }

    /// The number of properties in `shape`.
    #[inline]
    pub(crate) fn len(&self, shape: u32) -> u32 {
        self.shapes.get(shape as usize).map_or(0, |s| s.len)
    }

    /// The slot of property `atom` in `shape`.
    #[inline]
    pub(crate) fn slot(&mut self, shape: u32, atom: u32) -> Option<u32> {
        self.property(shape, atom).map(|(slot, _)| slot)
    }

    /// The slot and attributes of property `atom` in `shape`.
    pub(crate) fn property(&mut self, shape: u32, atom: u32) -> Option<(u32, u8)> {
        let current = self.shapes.get(shape as usize)?;
        let len = current.len;
        if len <= WALK {
            return self.reverse(shape).find_map(|(slot, key, flags)| (key == atom).then_some((slot, flags)));
        }
        // An existing add transition proves the property was absent. Replaying
        // a wide object literal or JSON record must not materialize a lookup
        // table for every intermediate prefix of the same chain.
        if current.table.is_none() && current.transitions.get(atom, DATA).is_some() {
            return None;
        }
        let shape = if current.suffix_of == NONE { shape } else { current.suffix_of };
        let skipped = self.shapes[shape as usize].len - len;
        if self.shapes[shape as usize].table.is_none() {
            let table = self.moved(shape).unwrap_or_else(|| Box::new(self.build(shape)));
            self.shapes[shape as usize].table = Some(table);
        }
        self.shapes[shape as usize]
            .table
            .as_ref()
            .and_then(|table| table.get(&atom).copied())
            .and_then(|(slot, flags)| Some((slot.checked_sub(skipped)?, flags)))
    }

    /// [`property`](Self::property) by walking, building no lookup table: for stack traces.
    pub(crate) fn peek(&self, shape: u32, atom: u32) -> Option<(u32, u8)> {
        self.reverse(shape).find_map(|(slot, key, flags)| (key == atom).then_some((slot, flags)))
    }

    /// The slot of `atom` in `shape` without mutating or building a table: walks small
    /// shapes (`len <= WALK`) or probes an existing table.
    #[inline(always)]
    pub(crate) fn peek_existing(&self, shape: u32, atom: u32) -> Option<u32> {
        let current = self.shapes.get(shape as usize)?;
        if current.len <= WALK {
            let mut at = shape;
            loop {
                let s = self.shapes.get(at as usize)?;
                if s.len == 0 {
                    return None;
                }
                if s.atom == atom {
                    return Some(s.len - 1);
                }
                at = s.parent;
            }
        }
        if current.suffix_of != NONE {
            return None;
        }
        current.table.as_ref()?.get(&atom).map(|&(slot, _)| slot)
    }

    /// The table of the nearest structure `shape` descends from, with what was added since.
    /// An object that grows along structures another made takes the table with it, where
    /// one for each of them would cost the square of its properties.
    fn moved(&mut self, shape: u32) -> Option<Box<HashMap<u32, (u32, u8)>>> {
        let mut at = shape;
        while self.shapes[at as usize].table.is_none() {
            let s = &self.shapes[at as usize];
            // Beside a suffix, slots are not counted from the root.
            if s.suffix_of != NONE || s.len <= WALK {
                return None;
            }
            at = s.parent;
        }
        let mut table = self.shapes[at as usize].table.take()?;
        let mut id = shape;
        while id != at {
            let s = &self.shapes[id as usize];
            table.insert(s.atom, (s.len - 1, s.flags));
            id = s.parent;
        }
        Some(table)
    }

    fn build(&self, shape: u32) -> HashMap<u32, (u32, u8)> {
        let mut table = HashMap::with_capacity_and_hasher(self.shapes[shape as usize].len as usize, Default::default());
        for (slot, atom, flags) in self.reverse(shape) {
            table.insert(atom, (slot, flags));
        }
        table
    }

    /// The ordinary property objects with structure `shape` gained next, if it was always
    /// the same one. `shape` does not have it.
    #[inline]
    pub(crate) fn only_next(&self, shape: u32) -> Option<u32> {
        match self.shapes.get(shape as usize)?.transitions {
            Transitions::One(atom, DATA, _) => Some(atom),
            _ => None,
        }
    }

    /// The structure after adding `atom`, which `shape` does not have, with attributes
    /// `flags`.
    pub(crate) fn add_with(&mut self, shape: u32, atom: u32, flags: u8) -> u32 {
        if let Some(child) = self.shapes[shape as usize].transitions.get(atom, flags) {
            // Each object that grows this far would leave one more large table behind.
            if self.shapes[child as usize].len > WIDE && self.shapes[child as usize].table.is_some() {
                self.shapes[shape as usize].table = None;
            }
            return child;
        }
        let len = self.shapes[shape as usize].len + 1;
        let proto = self.shapes[shape as usize].proto;
        let root = self.shapes[shape as usize].root;
        let widest = &mut self.shapes[root as usize].widest;
        // One dictionary with thousands of keys must not determine the
        // initial allocation of every subsequent instance.
        *widest = if len > ROOMY || root == ROOT { 16.min((*widest).max(len)) } else { (*widest).max(len) };
        let extensible = self.shapes[shape as usize].extensible;
        let table = self.shapes[shape as usize].table.take().map(|mut table| {
            table.insert(atom, (len - 1, flags));
            table
        });
        let data = self.shapes[shape as usize].data && flags == DATA;
        let child = self.shapes.len() as u32;
        self.shapes.push(Shape {
            parent: shape,
            suffix_of: NONE,
            atom,
            flags,
            extensible,
            len,
            proto,
            root,
            widest: NONE,
            transitions: Transitions::None,
            table,
            data,
        });
        self.shapes[shape as usize].transitions.insert(atom, flags, child);
        child
    }

    /// The structure without its last property, when it is not a suffix and has one.
    #[inline]
    pub(crate) fn without_last(&mut self, shape: u32) -> Option<u32> {
        let s = self.shapes.get_mut(shape as usize)?;
        let (parent, atom) = (s.parent, s.atom);
        if s.suffix_of != NONE || parent == NONE {
            return None;
        }
        // Its table goes back with the object, as it came.
        if self.shapes[parent as usize].table.is_none()
            && self.shapes[parent as usize].suffix_of == NONE
            && let Some(mut table) = self.shapes[shape as usize].table.take()
        {
            table.remove(&atom);
            self.shapes[parent as usize].table = Some(table);
        }
        Some(parent)
    }

    /// Deleting keys in insertion order would otherwise rebuild every
    /// remaining prefix at each step. Share the chain and its lookup table.
    pub(crate) fn without_first(&mut self, shape: u32) -> u32 {
        if let Some(&id) = self.suffixes.get(&shape) {
            return id;
        }
        let source = &self.shapes[shape as usize];
        debug_assert!(source.len > 1);
        let id = self.shapes.len() as u32;
        self.shapes.push(Shape {
            suffix_of: if source.suffix_of == NONE { shape } else { source.suffix_of },
            parent: source.parent,
            atom: source.atom,
            flags: source.flags,
            len: source.len - 1,
            data: source.data,
            widest: NONE,
            ..Shape::root(source.proto, source.root, source.extensible)
        });
        self.suffixes.insert(shape, id);
        id
    }

    // A suffix ends before the root. Count the visible slots, including
    // when new properties have subsequently been appended to a suffix.
    pub(crate) fn reverse(&self, mut id: u32) -> impl Iterator<Item = (u32, u32, u8)> + '_ {
        (0..self.len(id)).rev().map(move |slot| {
            let s = &self.shapes[id as usize];
            id = s.parent;
            (slot, s.atom, s.flags)
        })
    }

    /// The property names and attributes of `shape`, in slot order.
    pub(crate) fn properties(&self, shape: u32) -> Vec<(u32, u8)> {
        let mut out: Vec<_> = self.reverse(shape).map(|(_, atom, flags)| (atom, flags)).collect();
        out.reverse();
        out
    }

    /// The property names of `shape`, in slot order.
    pub(crate) fn names(&self, shape: u32) -> Vec<u32> {
        let mut names: Vec<_> = self.reverse(shape).map(|(_, atom, _)| atom).collect();
        names.reverse();
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_order_same_structure() {
        let mut shapes = Shapes::default();
        let a = shapes.add_with(ROOT, 1, DATA);
        let ab = shapes.add_with(a, 2, DATA);
        let a = shapes.add_with(ROOT, 1, DATA);
        let again = shapes.add_with(a, 2, DATA);
        let b = shapes.add_with(ROOT, 2, DATA);
        let ba = shapes.add_with(b, 1, DATA);
        assert_eq!(ab, again);
        assert_ne!(ab, ba);
        assert_eq!(shapes.slot(ab, 1), Some(0));
        assert_eq!(shapes.slot(ba, 1), Some(1));
        assert_eq!(shapes.slot(ab, 3), None);
        assert_eq!(shapes.names(ba), vec![2, 1]);
    }

    #[test]
    fn the_only_next_property_is_known_until_another_follows() {
        let mut shapes = Shapes::default();
        assert_eq!(shapes.only_next(ROOT), None);
        let a = shapes.add_with(ROOT, 1, DATA);
        assert_eq!(shapes.only_next(ROOT), Some(1));
        shapes.add_with(a, 2, ENUMERABLE);
        assert_eq!(shapes.only_next(a), None);
        shapes.add_with(ROOT, 2, DATA);
        assert_eq!(shapes.only_next(ROOT), None);
    }

    #[test]
    fn instances_get_room_for_what_others_had_but_not_for_a_dictionary() {
        let mut shapes = Shapes::default();
        let root = shapes.root(7);
        let mut shape = root;
        for atom in 0..40 {
            shape = shapes.add_with(shape, atom, DATA);
        }
        assert_eq!(shapes.widest(root), 40);
        for atom in 40..100 {
            shape = shapes.add_with(shape, atom, DATA);
        }
        assert_eq!(shapes.widest(root), 16);
    }

    #[test]
    fn removing_first_keys_reuses_the_chain_without_reserving_dictionary_sized_instances() {
        let mut shapes = Shapes::default();
        let mut full = ROOT;
        for atom in 0..1024 {
            full = shapes.add_with(full, atom, DATA);
        }
        assert!(shapes.widest(ROOT) <= 16);
        let mut suffix = full;
        for atom in 0..1000 {
            let next = shapes.without_first(suffix);
            assert_eq!(shapes.without_first(suffix), next);
            suffix = next;
            assert_eq!(shapes.slot(suffix, atom), None);
            assert_eq!(shapes.slot(suffix, atom + 1), Some(0));
        }
        assert!(shapes.count() <= 2049);
        assert_eq!(shapes.slot(full, 0), Some(0));
        let appended = shapes.add_with(suffix, 0, ENUMERABLE);
        assert_eq!(shapes.property(appended, 0), Some((24, ENUMERABLE)));
        assert_eq!(shapes.slot(appended, 1000), Some(0));
        assert_eq!(shapes.slot(suffix, 0), None);
        assert_eq!(shapes.names(appended), (1000..1024).chain([0]).collect::<Vec<_>>());
    }

    #[test]
    fn rebuilding_wide_records_keeps_lookup_tables_linear() {
        let mut shapes = Shapes::default();
        for _ in 0..3 {
            let mut shape = ROOT;
            for atom in 0..2048 {
                assert_eq!(shapes.slot(shape, atom), None);
                shape = shapes.add_with(shape, atom, DATA);
            }
            assert_eq!(shapes.slot(shape, 42), Some(42));
        }
        assert_eq!(shapes.shapes.iter().filter(|s| s.table.is_some()).count(), 1);
    }

    #[test]
    fn looking_up_others_while_growing_again_keeps_one_table() {
        let mut shapes = Shapes::default();
        for _ in 0..9 {
            let mut shape = ROOT;
            for atom in 0..2048 {
                assert_eq!(shapes.property(shape, 5000), None);
                assert_eq!(shapes.slot(shape, atom / 2), (atom / 2 < atom).then_some(atom / 2));
                shape = shapes.add_with(shape, atom, DATA);
            }
            assert_eq!(shapes.slot(shape, 2047), Some(2047));
        }
        assert!(shapes.shapes.iter().filter(|s| s.table.is_some()).count() <= 2);
        // What branches off keeps to its own names.
        let mut middle = ROOT;
        for atom in 0..1000 {
            middle = shapes.add_with(middle, atom, DATA);
        }
        assert_eq!(shapes.slot(middle, 1000), None);
        let other = shapes.add_with(middle, 7000, ENUMERABLE);
        assert_eq!(shapes.property(other, 7000), Some((1000, ENUMERABLE)));
        assert_eq!(shapes.slot(other, 1000), None);
        assert_eq!(shapes.slot(middle, 7000), None);
        assert_eq!(shapes.slot(middle, 999), Some(999));
    }

    #[test]
    fn a_structure_finds_each_of_its_children() {
        let mut shapes = Shapes::default();
        let flags = [DATA, ENUMERABLE, 0];
        let children: Vec<u32> = (0..60).map(|i| shapes.add_with(ROOT, i / 3, flags[i as usize % 3])).collect();
        assert_eq!(shapes.count(), 61);
        for (i, &child) in children.iter().enumerate() {
            let (atom, flags) = (i as u32 / 3, flags[i % 3]);
            assert_eq!(shapes.add_with(ROOT, atom, flags), child);
            assert_eq!(shapes.properties(child), vec![(atom, flags)]);
        }
        assert_eq!(shapes.count(), 61);
        // There are a hundred thousand of them in a large program.
        assert!(size_of::<Shape>() <= 56);
    }

    #[test]
    fn large_structures_use_a_table_that_moves_to_the_child() {
        let mut shapes = Shapes::default();
        let mut shape = ROOT;
        for atom in 0..100 {
            assert_eq!(shapes.slot(shape, atom), None);
            shape = shapes.add_with(shape, atom, DATA);
        }
        for atom in 0..100 {
            assert_eq!(shapes.slot(shape, atom), Some(atom));
        }
        assert_eq!(shapes.len(shape), 100);
    }
}
