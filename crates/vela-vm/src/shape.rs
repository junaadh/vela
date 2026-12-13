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

/// The empty structure with no prototype.
pub(crate) const ROOT: u32 = 0;
const NONE: u32 = u32::MAX;
/// No prototype: an object index no object has.
pub(crate) const NO_PROTO: u32 = u32::MAX;
/// Up to this many properties a lookup walks the chain instead of building a table.
const WALK: u32 = 8;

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
    /// The property this structure added: the one in slot `len - 1`.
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
    /// On a root: the most properties any descendant has. New objects with this root
    /// start with room for that many, so a constructor fills them without growing.
    widest: u32,
    transitions: HashMap<(u32, u8), u32>,
    /// Name to slot and attributes, built on demand for structures with more than `WALK`
    /// properties.
    table: Option<HashMap<u32, (u32, u8)>>,
}

impl Shape {
    fn root(proto: u32, id: u32, extensible: bool) -> Shape {
        Shape {
            parent: NONE,
            atom: NONE,
            flags: 0,
            extensible,
            len: 0,
            proto,
            root: id,
            widest: 0,
            transitions: HashMap::default(),
            table: None,
        }
    }
}

pub(crate) struct Shapes {
    shapes: Vec<Shape>,
    /// The empty structure of each prototype, extensible or not.
    roots: HashMap<(u32, bool), u32>,
}

impl Default for Shapes {
    fn default() -> Self {
        Shapes {
            shapes: vec![Shape::root(NO_PROTO, ROOT, true)],
            roots: HashMap::default(),
        }
    }
}

impl Shapes {
    pub(crate) fn reset(&mut self) {
        self.shapes.clear();
        self.shapes.push(Shape::root(NO_PROTO, ROOT, true));
        self.roots.clear();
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
        let len = self.shapes.get(shape as usize)?.len;
        if len <= WALK {
            let mut id = shape;
            while self.shapes[id as usize].len > 0 {
                let s = &self.shapes[id as usize];
                if s.atom == atom {
                    return Some((s.len - 1, s.flags));
                }
                id = s.parent;
            }
            return None;
        }
        if self.shapes[shape as usize].table.is_none() {
            let table = self.build(shape);
            self.shapes[shape as usize].table = Some(table);
        }
        self.shapes[shape as usize]
            .table
            .as_ref()
            .and_then(|table| table.get(&atom).copied())
    }

    fn build(&self, shape: u32) -> HashMap<u32, (u32, u8)> {
        let mut table = HashMap::with_capacity_and_hasher(self.shapes[shape as usize].len as usize, Default::default());
        let mut id = shape;
        while self.shapes[id as usize].len > 0 {
            let s = &self.shapes[id as usize];
            table.insert(s.atom, (s.len - 1, s.flags));
            id = s.parent;
        }
        table
    }

    /// The structure after adding `atom`, which `shape` does not have, with attributes
    /// `flags`.
    pub(crate) fn add_with(&mut self, shape: u32, atom: u32, flags: u8) -> u32 {
        if let Some(&child) = self.shapes[shape as usize].transitions.get(&(atom, flags)) {
            return child;
        }
        let len = self.shapes[shape as usize].len + 1;
        let proto = self.shapes[shape as usize].proto;
        let root = self.shapes[shape as usize].root;
        let widest = &mut self.shapes[root as usize].widest;
        *widest = (*widest).max(len);
        let extensible = self.shapes[shape as usize].extensible;
        let table = self.shapes[shape as usize].table.take().map(|mut table| {
            table.insert(atom, (len - 1, flags));
            table
        });
        let child = self.shapes.len() as u32;
        self.shapes.push(Shape {
            parent: shape,
            atom,
            flags,
            extensible,
            len,
            proto,
            root,
            widest: 0,
            transitions: HashMap::default(),
            table,
        });
        self.shapes[shape as usize].transitions.insert((atom, flags), child);
        child
    }

    /// The property names and attributes of `shape`, in slot order.
    pub(crate) fn properties(&self, shape: u32) -> Vec<(u32, u8)> {
        let mut out = Vec::new();
        let mut id = shape;
        while (id as usize) < self.shapes.len() && self.shapes[id as usize].len > 0 {
            let s = &self.shapes[id as usize];
            out.push((s.atom, s.flags));
            id = s.parent;
        }
        out.reverse();
        out
    }

    /// The property names of `shape`, in slot order.
    pub(crate) fn names(&self, shape: u32) -> Vec<u32> {
        let mut names = Vec::new();
        let mut id = shape;
        while (id as usize) < self.shapes.len() && self.shapes[id as usize].len > 0 {
            let s = &self.shapes[id as usize];
            names.push(s.atom);
            id = s.parent;
        }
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
