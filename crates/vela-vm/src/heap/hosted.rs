//! Rust values that host objects carry (see `api::Cx::attach`). An object's record
//! names its value's slot here (`ObjectRec::host`); the collector drops the value when
//! it frees the object, and a reset drops them all. A host call takes a value out while
//! it uses it and puts it back after, so two uses of one value at once are refused
//! instead of aliased.

use super::serialize::Serial;
use super::{ClosureRec, Heap, Kind, V, Val};
use crate::api::NativeFn;
use crate::quick::Quick;
use std::any::{Any, TypeId};

/// The slots of host values.
#[derive(Default)]
pub(crate) struct Hosted {
    slots: Vec<Slot>,
    free: Vec<u32>,
    /// What an object keeps alive besides, by its slot ([Heap::keep_beside]): only as long as any did.
    kept: Vec<Val>,
    /// Each class's prototype or wrapper template, rooted for the run.
    classes: Vec<(TypeId, Val, bool)>,
}

enum Slot {
    Free,
    /// Taken out by a host call in progress, of the type given.
    Taken(TypeId),
    Value(Box<dyn Any>),
    /// The body of a native function, and the code that is tried first.
    Body(NativeFn, Option<Quick>),
    /// What a `Serializer` or `Deserializer` is at; the only one that refers to the heap.
    Serial(Box<Serial>),
    /// Fast getter reading a primitive field from a hosted receiver without entering JS.
    Getter(FastGetter),
}

/// Result of a [FastGetter]: a primitive value, or `Miss` to run the JS getter body.
#[derive(Clone, Copy, Debug)]
pub enum FastGet {
    Number(f64),
    Bool(bool),
    Undefined,
    /// Short ASCII bytes inline on the stack (no heap `String` allocation).
    Bytes([u8; 16], u8),
    Miss,
}

impl FastGet {
    /// Packs `bytes` into `FastGet::Bytes` when ASCII/Latin-1 and at most 16 bytes, else `Miss`.
    #[inline]
    pub fn bytes(bytes: &[u8]) -> Self {
        if bytes.len() > 16 || !bytes.is_ascii() {
            return Self::Miss;
        }
        let mut buf = [0u8; 16];
        buf[..bytes.len()].copy_from_slice(bytes);
        Self::Bytes(buf, bytes.len() as u8)
    }
}

/// Reads a primitive field directly from a hosted value, with no host boundary or allocation.
pub type FastGetter = fn(&dyn Any) -> FastGet;

/// Why a host value could not be taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unhosted {
    /// The value is not an object carrying a value of the type asked for.
    Missing,
    /// It is, but a call in progress is using it.
    InUse,
}

impl Hosted {
    pub(crate) fn clear(&mut self) {
        self.slots.clear();
        self.free.clear();
        self.kept.clear();
        self.classes.clear();
    }

    fn alloc(&mut self, slot: Slot) -> u32 {
        match self.free.pop() {
            Some(index) => {
                self.slots[index as usize] = slot;
                index
            }
            None => {
                self.slots.push(slot);
                (self.slots.len() - 1) as u32
            }
        }
    }

    /// Drops the value in slot `index`, whose object was collected.
    pub(crate) fn release(&mut self, index: u32) {
        if let Some(slot) = self.slots.get_mut(index as usize) {
            *slot = Slot::Free;
            self.free.push(index);
        }
        if let Some(kept) = self.kept.get_mut(index as usize) {
            *kept = Val::UNDEFINED;
        }
    }

    pub(crate) fn roots(&self, work: &mut Vec<Val>) {
        work.extend(self.classes.iter().map(|&(_, proto, _)| proto));
    }

    /// The values that the one in slot `index` refers to.
    pub(super) fn trace(&self, index: u32, work: &mut Vec<Val>) {
        if let Some(Slot::Serial(serial)) = self.slots.get(index as usize) {
            serial.trace(work);
        }
        work.extend(self.kept.get(index as usize));
    }

    pub(crate) fn count(&self) -> usize {
        self.slots.len() - self.free.len()
    }
}

impl Heap {
    // Functions carry their native data on the same object as their properties.
    fn host_object(&self, object: Val) -> Option<u32> {
        match object.unpack() {
            V::Object(index) => Some(index),
            V::Fn(func) => self.fn_objects.get(func as usize).copied(),
            V::Closure(index) => Some(self.closure(index)?.props),
            _ => None,
        }.filter(|&index| index != super::NO_OBJECT)
    }

    /// The slot of the value `object` carries, if it is an object that carries one.
    fn host_slot(&self, object: Val) -> Option<u32> {
        let index = self.host_object(object)?;
        let rec = self.objects.get(index)?;
        // Buffers and views use the number too, with tag bits set.
        self.links.get(rec, Kind::Host).filter(|host| host & super::buffers::TAG_MASK == 0)
    }

    /// Gives `object` `value` to carry: false if it is not an object or already
    /// carries one.
    pub(crate) fn attach(&mut self, object: Val, value: Box<dyn Any>) -> bool {
        let size = std::mem::size_of_val(&*value);
        self.attach_slot(object, Slot::Value(value), size)
    }

    /// Gives `object` the body of a native function to carry, as [Heap::attach] does.
    pub(crate) fn attach_body(&mut self, object: Val, body: NativeFn, quick: Option<Quick>) -> bool {
        let size = std::mem::size_of_val(&*body);
        self.attach_slot(object, Slot::Body(body, quick), size)
    }

    /// Attaches a fast getter to a JS getter function, bypassing the JS body on hit.
    pub(crate) fn attach_getter(&mut self, object: Val, getter: FastGetter) -> bool {
        self.attach_slot(object, Slot::Getter(getter), 0)
    }

    /// Runs a fast getter attached to `getter` against hosted `receiver`, if both match.
    #[inline(always)]
    pub(crate) fn fast_getter(&mut self, getter: Val, receiver: Val) -> Result<Option<Val>, crate::RunError> {
        // The receiver first: its record was just read, and most carry nothing.
        let Some(Slot::Value(value)) = self.host_slot(receiver).and_then(|s| self.hosted.slots.get(s as usize)) else {
            return Ok(None);
        };
        let Some(&Slot::Getter(f)) = self.host_slot(getter).and_then(|s| self.hosted.slots.get(s as usize)) else {
            return Ok(None);
        };
        let got = f(&**value);
        match got {
            FastGet::Number(n) => Ok(Some(Val::num(n))),
            FastGet::Bool(b) => Ok(Some(Val::bool(b))),
            FastGet::Undefined => Ok(Some(Val::UNDEFINED)),
            FastGet::Bytes(buf, len) => self.alloc_bytes(&buf[..usize::from(len)]).map(Some),
            FastGet::Miss => Ok(None),
        }
    }

    fn attach_slot(&mut self, object: Val, slot: Slot, size: usize) -> bool {
        let Some(index) = self.host_object(object) else {
            return false;
        };
        match self.objects.get(index) {
            Some(rec) if !rec.is_host() => {}
            _ => return false,
        }
        self.allocated += size;
        let slot = self.hosted.alloc(slot);
        self.links.set(&mut self.objects.items[index as usize], Kind::Host, slot);
        true
    }

    pub(super) fn attach_serial(&mut self, object: Val, serial: Serial) -> bool {
        self.attach_slot(object, Slot::Serial(Box::new(serial)), size_of::<Serial>())
    }

    /// Takes out what serializer or deserializer `object` is at, for [Heap::put_serial].
    pub(super) fn take_serial(&mut self, object: Val) -> Option<Box<Serial>> {
        let slot = self.host_slot(object)?;
        let entry = self.hosted.slots.get_mut(slot as usize)?;
        match std::mem::replace(entry, Slot::Taken(TypeId::of::<Serial>())) {
            Slot::Serial(serial) => Some(serial),
            other => {
                *entry = other;
                None
            }
        }
    }

    pub(super) fn put_serial(&mut self, object: Val, serial: Box<Serial>) {
        if let Some(slot) = self.host_slot(object)
            && let Some(entry) = self.hosted.slots.get_mut(slot as usize)
        {
            *entry = Slot::Serial(serial);
        }
    }

    /// Has `object`, which carries a value, keep `kept` alive instead of what it kept before: false
    /// if it carries none.
    pub(crate) fn keep_beside(&mut self, object: Val, kept: Val) -> bool {
        let Some(slot) = self.host_slot(object).map(|slot| slot as usize) else { return false };
        if self.hosted.kept.len() <= slot {
            self.hosted.kept.resize(slot + 1, Val::UNDEFINED);
        }
        self.hosted.kept[slot] = kept;
        true
    }

    /// What [Heap::keep_beside] gave `object`.
    pub(crate) fn kept(&self, object: Val) -> Option<Val> {
        self.hosted.kept.get(self.host_slot(object)? as usize).copied()
    }

    /// The body of a native function `object` carries.
    #[inline(always)]
    pub(crate) fn body(&self, object: Val) -> Option<&NativeFn> {
        match self.hosted.slots.get(self.host_slot(object)? as usize)? {
            Slot::Body(body, _) => Some(body),
            _ => None,
        }
    }

    /// The code that is tried before the body `object` carries.
    #[inline(always)]
    pub(crate) fn quick(&self, object: Val) -> Option<Quick> {
        match self.hosted.slots.get(self.host_slot(object)? as usize)? {
            Slot::Body(_, quick) => *quick,
            _ => None,
        }
    }

    /// The code to try before the body of the native function whose closure is `rec`.
    #[inline(always)]
    pub(crate) fn quick_of(&self, rec: ClosureRec) -> Option<Quick> {
        let &[carrier, _] = self.captures(rec)? else { return None };
        self.quick(*self.cells.get(carrier)?)
    }

    /// Takes out the `T` `object` carries, for [Heap::put_back].
    pub(crate) fn take_hosted<T: Any>(&mut self, object: Val) -> Result<Box<T>, Unhosted> {
        let slot = self.host_slot(object).ok_or(Unhosted::Missing)?;
        let entry = &mut self.hosted.slots[slot as usize];
        match entry {
            Slot::Value(value) if value.is::<T>() => {}
            Slot::Taken(id) if *id == TypeId::of::<T>() => return Err(Unhosted::InUse),
            _ => return Err(Unhosted::Missing),
        }
        let Slot::Value(value) = std::mem::replace(entry, Slot::Taken(TypeId::of::<T>())) else {
            unreachable!("checked above")
        };
        Ok(value.downcast().expect("checked above"))
    }

    /// Puts back what [Heap::take_hosted] took from `object`.
    pub(crate) fn put_back<T: Any>(&mut self, object: Val, value: Box<T>) {
        if let Some(slot) = self.host_slot(object)
            && let Some(entry) = self.hosted.slots.get_mut(slot as usize)
            && matches!(entry, Slot::Taken(_))
        {
            *entry = Slot::Value(value);
        }
    }

    /// The `T` that `object` carries, in place; none also while a call has taken it out.
    pub(crate) fn hosted<T: Any>(&self, object: Val) -> Option<&T> {
        match self.hosted.slots.get(self.host_slot(object)? as usize)? {
            Slot::Value(value) => value.downcast_ref(),
            _ => None,
        }
    }

    /// Whether `object` carries a `T`, in use or not.
    pub(crate) fn hosts<T: Any>(&self, object: Val) -> bool {
        self.host_slot(object).is_some_and(|slot| match &self.hosted.slots[slot as usize] {
            Slot::Value(value) => value.is::<T>(),
            Slot::Taken(id) => *id == TypeId::of::<T>(),
            Slot::Free | Slot::Body(..) | Slot::Getter(_) | Slot::Serial(_) => false,
        })
    }

    /// The `TypeId` of the host value `object` carries, in use or not.
    pub(crate) fn host_type(&self, object: Val) -> Option<TypeId> {
        let slot = self.host_slot(object)?;
        match &self.hosted.slots[slot as usize] {
            Slot::Value(value) => Some((**value).type_id()),
            Slot::Taken(id) => Some(*id),
            Slot::Free | Slot::Body(..) | Slot::Getter(_) | Slot::Serial(_) => None,
        }
    }

    pub(crate) fn set_class(&mut self, id: TypeId, object: Val, template: bool) {
        let binding = (id, object, template);
        match self.hosted.classes.iter_mut().find(|(class, ..)| *class == id) {
            Some(entry) => *entry = binding,
            None => self.hosted.classes.push(binding),
        }
    }

    /// Generated wrappers contain only shared methods and accessor pairs. Copy
    /// their shape and slots, including private brands, without running JS or
    /// duplicating the constructor's Rust state. Each instance has its own slots.
    pub(crate) fn new_class_instance(&mut self, id: TypeId) -> Result<Option<Val>, crate::RunError> {
        let Some(&(_, object, template)) = self.hosted.classes.iter().find(|(class, ..)| *class == id) else {
            return Ok(None);
        };
        if !template {
            return self.new_object_proto(object).map(Some);
        }
        let V::Object(index) = object.unpack() else { unreachable!() };
        let source = self.object(index)?;
        let len = self.shapes.len(source.shape) as usize;
        let value = self.new_object(len)?;
        let V::Object(index) = value.unpack() else { unreachable!() };
        let dest = &mut self.objects.items[index as usize];
        dest.shape = source.shape;
        let start = source.start as usize;
        self.slots.data.copy_within(start..start + len, dest.start as usize);
        Ok(Some(value))
    }
}
