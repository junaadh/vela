//! What `new` and `super()` found to do for a class, so the next one is done in one step.

use super::{Heap, READY_SLOTS, Val, V};
use crate::cache::Chain;

/// The most fields a constructor may store to be done at once.
pub(crate) const FIELDS: usize = 16;

/// Where a field's value comes from.
#[derive(Clone, Copy)]
pub(crate) enum Source {
    Argument(u16),
    Value(Val),
    /// A `{}` and a `[]`, new each time.
    Object,
    Array,
}

#[derive(Clone, Copy)]
pub(crate) enum Does {
    /// Make the object and call `function` on it.
    Enter { function: Val, func: u32 },
    /// The constructor only stores: the object has structure `shape` once it did.
    Store { func: u32, shape: u32, chain: Chain, at: u32, len: u8 },
}

/// What is asked about: a class with the `prototype` read from it (`new`), or with the
/// structure of `this` (`super()`).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Key {
    New { class: Val, proto: Val },
    Super { class: Val, shape: u32 },
}

#[derive(Clone, Copy)]
struct Plan {
    key: Key,
    /// The structure without fields of the object `new` makes.
    root: u32,
    /// [`Heap::collections`] when it was found: a value freed since may be another by now.
    epoch: u64,
    does: Does,
}

const PLANS: usize = 64;

pub(crate) type Sources = [Source; FIELDS];
pub(crate) const NO_SOURCES: Sources = [Source::Argument(0); FIELDS];

/// A [Does::Store] that compiled code can do itself, with a ready object: the class asked
/// about with its `prototype`, and what the object then is. A record for each plan's place.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub(crate) struct Stored {
    class: u64,
    proto: u64,
    shape: u32,
    func: u32,
    chain_id: u32,
    chain_count: u32,
    /// One more than the fields, or 0: nothing for code here.
    fields: u32,
    /// A bit for each field whose value is the argument that `values` numbers.
    arguments: u32,
    values: [u64; READY_SLOTS],
}

/// Where a [Stored] has its parts, its size, and how many there are.
pub(crate) mod stored {
    use super::Stored;
    use std::mem::offset_of;
    pub const SIZE: usize = size_of::<Stored>();
    pub const CLASS: usize = offset_of!(Stored, class);
    pub const PROTO: usize = offset_of!(Stored, proto);
    pub const SHAPE: usize = offset_of!(Stored, shape);
    pub const FUNC: usize = offset_of!(Stored, func);
    pub const CHAIN_ID: usize = offset_of!(Stored, chain_id);
    pub const CHAIN_COUNT: usize = offset_of!(Stored, chain_count);
    pub const FIELDS: usize = offset_of!(Stored, fields);
    pub const ARGUMENTS: usize = offset_of!(Stored, arguments);
    pub const VALUES: usize = offset_of!(Stored, values);
    pub const COUNT: usize = super::PLANS;
    pub const VALUES_COUNT: usize = super::READY_SLOTS;
}

#[derive(Default)]
pub(crate) struct Plans {
    /// By place, once there; it stays there.
    stored: Vec<Stored>,
    plans: Vec<Option<Plan>>,
    /// The fields of each, apart: they are read one by one.
    sources: Vec<Sources>,
}

impl Plans {
    pub(crate) fn clear(&mut self) {
        self.plans.clear();
        self.stored.clear();
        self.stored.resize(PLANS, Stored::default());
    }

    /// What code may do goes by values, and a value freed may be another's.
    pub(crate) fn collected(&mut self) {
        self.stored.fill(Stored::default());
    }

    pub(crate) fn stored(&self) -> *const u8 {
        self.stored.as_ptr().cast()
    }

    #[inline(always)]
    fn place(key: Key) -> usize {
        let (a, b) = match key {
            Key::New { class, .. } => (class.raw_bits(), 0),
            Key::Super { class, shape } => (class.raw_bits(), u64::from(shape) + 1),
        };
        ((a ^ (a >> 32) ^ b) as usize) % PLANS
    }
}

impl Heap {
    pub(crate) fn plan(&mut self, key: Key, root: u32, does: Does, sources: &Sources) {
        if self.plans.plans.is_empty() {
            self.plans.plans.resize(PLANS, None);
            self.plans.sources.resize(PLANS, NO_SOURCES);
        }
        let place = Plans::place(key);
        self.plans.plans[place] = Some(Plan { key, root, epoch: self.collections, does });
        self.plans.sources[place] = *sources;
        let stored = self.stored_of(key, root, does, sources).unwrap_or_default();
        if let Some(at) = self.plans.stored.get_mut(place) {
            *at = stored;
        }
    }

    /// The object has to be a ready one, and each value known or an argument.
    fn stored_of(&self, key: Key, root: u32, does: Does, sources: &Sources) -> Option<Stored> {
        let (Key::New { class, proto }, Does::Store { func, shape, chain, len, .. }) = (key, does) else { return None };
        if self.shapes.widest(root).max(len.into()) as usize > READY_SLOTS || matches!(class.unpack(), V::Num(_)) {
            return None;
        }
        let mut stored = Stored { class: class.raw_bits(), proto: proto.raw_bits(), shape, func, chain_id: chain.id, chain_count: chain.count, fields: u32::from(len) + 1, ..Stored::default() };
        for (field, source) in sources.iter().take(len.into()).enumerate() {
            stored.values[field] = match *source {
                Source::Argument(argument) => {
                    stored.arguments |= 1 << field;
                    argument.into()
                }
                Source::Value(value) => value.raw_bits(),
                Source::Object | Source::Array => return None,
            };
        }
        Some(stored)
    }

    #[inline(always)]
    fn planned(&self, key: Key) -> Option<(usize, u32, Does)> {
        let place = Plans::place(key);
        let plan = self.plans.plans.get(place)?.as_ref()?;
        (plan.key == key && plan.epoch == self.collections).then_some((place, plan.root, plan.does))
    }

    /// `new class(...args)` as planned: the object, and what is left to call on it, or
    /// `undefined` when it is done. None without a plan that still holds.
    #[inline(always)]
    pub(crate) fn new_planned(&mut self, class: Val, proto: Val, args: &[Val]) -> Option<(Val, Val)> {
        let (place, root, does) = self.planned(Key::New { class, proto })?;
        match does {
            Does::Enter { function, func } => {
                let object = self.try_new_object_with(root, self.shapes.widest(root), func)?;
                self.constructing = Some((object, class));
                Some((object, function))
            }
            Does::Store { func, shape, chain, len, .. } => {
                if len != 0 && !self.chains.holds(chain) {
                    return None;
                }
                let object = self.try_new_object_with(shape, self.shapes.widest(root).max(len.into()), func)?;
                if len != 0 {
                    let start = self.objects.get(object.as_object()?)?.start as usize;
                    self.put(place, start, len.into(), args)?;
                }
                Some((object, Val::UNDEFINED))
            }
        }
    }

    /// `super(...args)` on `this` as planned, when all it does is store.
    #[inline(always)]
    pub(crate) fn super_planned(&mut self, class: Val, this: Val, args: &[Val]) -> Option<()> {
        let index = this.as_object()?;
        let rec = self.objects.get(index)?;
        let (start, capacity, watched) = (rec.start as usize, rec.capacity as usize, rec.watched);
        let from = rec.shape;
        let (place, _, does) = self.planned(Key::Super { class, shape: from })?;
        let Does::Store { shape, chain, at, len, .. } = does else { return None };
        let (first, len) = (at as usize, usize::from(len));
        if len != 0 && (first + len > capacity || watched != 0 || !self.chains.holds(chain)) {
            return None;
        }
        self.put(place, start + first, len, args)?;
        self.objects.get_mut(index)?.shape = shape;
        Some(())
    }

    #[inline(always)]
    fn put(&mut self, place: usize, start: usize, len: usize, args: &[Val]) -> Option<()> {
        for field in 0..len {
            let value = match *self.plans.sources.get(place)?.get(field)? {
                Source::Argument(arg) => args.get(usize::from(arg)).copied().unwrap_or(Val::UNDEFINED),
                Source::Value(value) => value,
                Source::Object => self.try_new_object()?,
                Source::Array => self.try_new_array(0)?.0,
            };
            *self.slots.data.get_mut(start + field)? = value;
        }
        Some(())
    }
}
