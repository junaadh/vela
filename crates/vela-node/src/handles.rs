//! What host functions keep between calls, by the number JavaScript holds for it.
//!
//! Each thread has its own tables and only the thread its program runs on uses them, so
//! there is nothing to lock. What a pool thread needs (a pipe to read) is taken out, sent
//! to it, and put back when its result is delivered.

/// A slab. An id is a slot and how often it was used before, so the id of what is gone
/// does not find what came after it.
pub(crate) struct Handles<T> {
    slots: Vec<Slot<T>>,
    free: Vec<u32>,
}

struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

const SLOT_BITS: u32 = 20;
const MAX_GENERATION: u32 = (1 << (32 - SLOT_BITS)) - 1;

impl<T> Handles<T> {
    pub(crate) const fn new() -> Self {
        Self { slots: Vec::new(), free: Vec::new() }
    }

    /// Each kept value.
    pub(crate) fn for_each_mut(&mut self, mut each: impl FnMut(&mut T)) {
        for slot in &mut self.slots {
            if let Some(value) = slot.value.as_mut() {
                each(value);
            }
        }
    }

    /// Each kept value, with its id.
    pub(crate) fn for_each_with_id(&mut self, mut each: impl FnMut(u32, &mut T)) {
        for (at, slot) in self.slots.iter_mut().enumerate() {
            if let Some(value) = slot.value.as_mut() {
                each(slot.generation << SLOT_BITS | at as u32, value);
            }
        }
    }

    /// Keeps `value`: its id, which is never 0.
    pub(crate) fn insert(&mut self, value: T) -> u32 {
        let id = self.reserve();
        self.put(id, value);
        id
    }

    /// An id whose value is [`put`](Self::put) later.
    pub(crate) fn reserve(&mut self) -> u32 {
        let slot = self.free.pop().unwrap_or_else(|| {
            self.slots.push(Slot { generation: 1, value: None });
            self.slots.len() as u32 - 1
        });
        assert!(slot < 1 << SLOT_BITS, "more than a million handles are open");
        self.slots[slot as usize].generation << SLOT_BITS | slot
    }

    fn slot(&mut self, id: u32) -> Option<&mut Slot<T>> {
        let slot = self.slots.get_mut((id & ((1 << SLOT_BITS) - 1)) as usize)?;
        (slot.generation == id >> SLOT_BITS).then_some(slot)
    }

    pub(crate) fn get(&mut self, id: u32) -> Option<&mut T> {
        self.slot(id)?.value.as_mut()
    }

    /// Takes the value out, its id still its own: [`put`](Self::put) it back.
    pub(crate) fn take(&mut self, id: u32) -> Option<T> {
        self.slot(id)?.value.take()
    }

    pub(crate) fn put(&mut self, id: u32, value: T) {
        if let Some(slot) = self.slot(id) {
            slot.value = Some(value);
        }
    }

    /// Takes the value out for good.
    pub(crate) fn remove(&mut self, id: u32) -> Option<T> {
        let slot = self.slot(id)?;
        let value = slot.value.take()?;
        // Worn out: an id of it would be one that was given before.
        if slot.generation < MAX_GENERATION {
            slot.generation += 1;
            self.free.push(id & ((1 << SLOT_BITS) - 1));
        } else {
            slot.generation = 0;
        }
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::Handles;

    #[test]
    fn an_id_is_of_one_value() {
        let mut handles = Handles::new();
        let a = handles.insert("a");
        assert_ne!(a, 0);
        assert_eq!(handles.remove(a), Some("a"));
        let b = handles.insert("b");
        assert_ne!(a, b);
        assert_eq!((handles.get(a).copied(), handles.remove(a), handles.get(b).copied()), (None, None, Some("b")));
        assert_eq!(handles.take(b), Some("b"));
        assert_eq!(handles.get(b), None);
        handles.put(b, "back");
        assert_eq!(handles.get(b).copied(), Some("back"));
    }

    #[test]
    fn a_slot_used_up_is_left() {
        let mut handles = Handles::new();
        let mut seen = std::collections::HashSet::new();
        for i in 0..10_000 {
            let id = handles.insert(i);
            assert!(seen.insert(id));
            handles.remove(id);
        }
    }
}
