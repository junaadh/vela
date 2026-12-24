//! Marking: finds what is reachable from the roots.
//!
//! Most values in slots are not references, or refer to something another slot did too. So
//! a value is looked at where it lies, and only what it marks for the first time goes on
//! the work list, to have its own values looked at.

use super::{COLLECTION, Heap, NO_HOST, NO_OBJECT, NO_PARENT, NO_PROMISE, NO_PROXY, NO_TASK};
use crate::value::{Big, S, V, Val};

impl Heap {
    /// Marks everything reachable from `roots`.
    pub(super) fn mark(&mut self, roots: &[Val]) {
        let mut work = std::mem::take(&mut self.work);
        for &root in roots {
            self.shade(root, &mut work);
        }
        while let Some(value) = work.pop() {
            self.trace(value, &mut work);
        }
        self.mark_ephemerons(&mut work);
        self.work = work;
    }

    /// Marks `value`, and lists it in `work` if it was not marked yet and refers to others.
    #[inline(always)]
    pub(super) fn shade(&mut self, value: Val, work: &mut Vec<Val>) {
        if !value.on_heap() {
            return;
        }
        let new = match value.unpack() {
            V::Object(index) => self.objects.mark(index),
            V::Array(index) => self.arrays.mark(index),
            V::Closure(index) => self.closures.mark(index),
            V::Cell(index) => self.cells.mark(index),
            V::Str(S::Heap { block, .. }) => {
                let mut block = block;
                while block != NO_PARENT && self.blocks.mark(block) {
                    block = self.blocks.items[block as usize].parent;
                }
                false
            }
            V::BigInt(Big::Heap(index)) => {
                self.mark_bigint(index);
                false
            }
            _ => false,
        };
        if new {
            work.push(value);
        }
    }

    /// Shades what `value`, just marked, refers to.
    pub(super) fn trace(&mut self, value: Val, work: &mut Vec<Val>) {
        let (start, len) = match value.unpack() {
            V::Object(index) => {
                let rec = self.objects.items[index as usize];
                self.shade(rec.call, work);
                if rec.task != NO_TASK || rec.promise != NO_PROMISE || rec.host != NO_HOST || rec.proxy != NO_PROXY {
                    self.trace_more(index, work);
                }
                (rec.start, self.shapes.len(rec.shape))
            }
            V::Array(index) => {
                let rec = self.arrays.items[index as usize];
                if rec.props != NO_OBJECT {
                    self.shade(Val::object(rec.props), work);
                }
                if rec.flags & COLLECTION != 0 && self.trace_weak(index, work) {
                    return;
                }
                (rec.start, rec.len)
            }
            V::Closure(index) => {
                let rec = self.closures.items[index as usize];
                if rec.props != NO_OBJECT {
                    self.shade(Val::object(rec.props), work);
                }
                for at in rec.caps_start..rec.caps_start + rec.caps_len {
                    self.shade(Val::cell(self.captured.data[at as usize]), work);
                }
                self.shade(rec.realm, work);
                return;
            }
            V::Cell(index) => return self.shade(self.cells.items[index as usize], work),
            _ => return,
        };
        for at in start as usize..start as usize + len as usize {
            self.shade(self.slots.data[at], work);
        }
    }

    /// What object `index` refers to besides its slots: a generator's, a promise's, a host
    /// object's or a proxy's values.
    #[cold]
    #[inline(never)]
    fn trace_more(&mut self, index: u32, work: &mut Vec<Val>) {
        let rec = self.objects.items[index as usize];
        let mut values = Vec::new();
        if rec.task != NO_TASK
            && let Some(task) = self.tasks.items.get(rec.task as usize)
        {
            values.extend_from_slice(task.live());
            values.push(task.data);
            values.push(task.realm);
            task.receiver.trace(&mut values);
        }
        if rec.promise != NO_PROMISE {
            self.promises.trace(rec.promise, &mut values);
        }
        if rec.host != NO_HOST {
            self.buffers.trace(rec.host, &mut values);
            if rec.host & super::buffers::TAG_MASK == 0 {
                self.hosted.trace(rec.host, &mut values);
            }
        }
        if rec.proxy != NO_PROXY
            && let Some(proxy) = self.proxies.get(rec.proxy as usize)
        {
            values.extend([proxy.target, proxy.handler]);
        }
        for value in values {
            self.shade(value, work);
        }
    }
}
