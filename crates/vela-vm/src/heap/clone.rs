//! Fast path for `structuredClone` over plain data graphs (primitives, plain objects,
//! arrays, `Date`, `Map`, `Set`) with shared references and cycles. Any unsupported node
//! bails out cleanly by returning `Val::UNDEFINED` so the JS implementation runs instead.

use super::{
    COLLECTION, CUSTOM_PROTO, GLOBAL_OBJECT, HOLEY, Heap, INDEX_PROPS, NO_CLASS_CALL, NO_HOST,
    NO_OBJECT, NO_PROMISE, NO_PROXY, NO_TASK, PLAIN_DATE, PLAIN_MAP, PLAIN_SET,
};
use crate::value::{Pool, V, Val};
use crate::{FastMap, RunError};

struct SpecialShapes {
    date: Option<u32>,
    map: Option<u32>,
    set: Option<u32>,
}

enum Work {
    Object { src: u32, dst: u32, len: usize },
    Array { src: u32, dst: u32, len: usize },
    Collection { src_store: u32, dst_store: Val, stride: u32 },
}

impl Heap {
    /// Clones `root` if every reachable node is covered by the fast path, else returns
    /// `Val::UNDEFINED` with no observable side effects.
    pub(crate) fn structured_clone_plain(&mut self, pool: Pool<'_>, root: Val) -> Result<Val, RunError> {
        let shape_of = |val: Val| {
            val.as_object().and_then(|i| self.objects.get(i).map(|rec| rec.shape))
        };
        let shapes = SpecialShapes {
            date: shape_of(self.intrinsics[PLAIN_DATE]),
            map: shape_of(self.intrinsics[PLAIN_MAP]),
            set: shape_of(self.intrinsics[PLAIN_SET]),
        };
        let mut seen: FastMap<u64, Val> = FastMap::default();
        let mut work: Vec<Work> = Vec::new();
        let Some(cloned_root) = self.clone_node(pool, root, &mut seen, &mut work, &shapes)? else {
            return Ok(Val::UNDEFINED);
        };
        while let Some(item) = work.pop() {
            match item {
                Work::Object { src, dst, len } => {
                    for i in 0..len {
                        let val = self.slots.data[self.objects.items[src as usize].start as usize + i];
                        let Some(cloned) = self.clone_node(pool, val, &mut seen, &mut work, &shapes)? else {
                            return Ok(Val::UNDEFINED);
                        };
                        let dst_start = self.objects.items[dst as usize].start as usize;
                        self.slots.data[dst_start + i] = cloned;
                    }
                }
                Work::Array { src, dst, len } => {
                    let mut holey = false;
                    for i in 0..len {
                        let val = self.slots.data[self.arrays.items[src as usize].start as usize + i];
                        if val == Val::HOLE {
                            holey = true;
                            let dst_start = self.arrays.items[dst as usize].start as usize;
                            self.slots.data[dst_start + i] = Val::HOLE;
                        } else {
                            let Some(cloned) = self.clone_node(pool, val, &mut seen, &mut work, &shapes)? else {
                                return Ok(Val::UNDEFINED);
                            };
                            let dst_start = self.arrays.items[dst as usize].start as usize;
                            self.slots.data[dst_start + i] = cloned;
                        }
                    }
                    if holey {
                        self.arrays.items[dst as usize].flags |= HOLEY;
                    }
                }
                Work::Collection { src_store, dst_store, stride } => {
                    let total = self.arrays.items[src_store as usize].len as usize;
                    let step = stride as usize;
                    let mut at = 0;
                    while at + step <= total {
                        let src_start = self.arrays.items[src_store as usize].start as usize;
                        let key = self.slots.data[src_start + at];
                        if key != Val::HOLE {
                            let Some(ck) = self.clone_node(pool, key, &mut seen, &mut work, &shapes)? else {
                                return Ok(Val::UNDEFINED);
                            };
                            if stride == 2 {
                                let src_start = self.arrays.items[src_store as usize].start as usize;
                                let val = self.slots.data[src_start + at + 1];
                                let Some(cv) = self.clone_node(pool, val, &mut seen, &mut work, &shapes)? else {
                                    return Ok(Val::UNDEFINED);
                                };
                                self.collection_set(pool, dst_store, ck, cv)?;
                            } else {
                                self.collection_set(pool, dst_store, ck, ck)?;
                            }
                        }
                        at += step;
                    }
                }
            }
        }
        Ok(cloned_root)
    }

    fn clone_node(
        &mut self,
        pool: Pool<'_>,
        value: Val,
        seen: &mut FastMap<u64, Val>,
        work: &mut Vec<Work>,
        shapes: &SpecialShapes,
    ) -> Result<Option<Val>, RunError> {
        match value.unpack() {
            V::Undefined | V::Null | V::Bool(_) | V::Num(_) | V::Str(_) | V::BigInt(_) => {
                return Ok(Some(value));
            }
            V::Fn(_) | V::Closure(_) | V::Symbol(_) | V::Uninit | V::Cell(_) => {
                return Ok(None);
            }
            V::Object(_) | V::Array(_) => {}
        }
        let bits = value.raw_bits();
        if let Some(&existing) = seen.get(&bits) {
            return Ok(Some(existing));
        }
        match value.unpack() {
            V::Array(index) => {
                let rec = self.array(index)?;
                if rec.props != NO_OBJECT || rec.flags & (CUSTOM_PROTO | INDEX_PROPS | COLLECTION) != 0 {
                    return Ok(None);
                }
                let len = rec.len as usize;
                let out = self.new_array((0..len).map(|_| Val::UNDEFINED))?;
                let V::Array(out_index) = out.unpack() else {
                    return Ok(None);
                };
                seen.insert(bits, out);
                work.push(Work::Array { src: index, dst: out_index, len });
                Ok(Some(out))
            }
            V::Object(index) => {
                let rec = self.object(index)?;
                if rec.proxy != NO_PROXY
                    || rec.host != NO_HOST
                    || rec.task != NO_TASK
                    || rec.promise != NO_PROMISE
                    || rec.call != Val::UNDEFINED
                    || rec.class_call != NO_CLASS_CALL
                    || value == self.intrinsics[GLOBAL_OBJECT]
                {
                    return Ok(None);
                }
                if Some(rec.shape) == shapes.date {
                    let time = self.slots.data[rec.start as usize];
                    let out = self.new_object(1)?;
                    let V::Object(out_index) = out.unpack() else {
                        return Ok(None);
                    };
                    let out_start = self.objects.items[out_index as usize].start as usize;
                    self.slots.data[out_start] = time;
                    self.restructure(out_index, rec.shape);
                    seen.insert(bits, out);
                    return Ok(Some(out));
                }
                if Some(rec.shape) == shapes.map || Some(rec.shape) == shapes.set {
                    let stride = if Some(rec.shape) == shapes.map { 2 } else { 1 };
                    let src_store = self.slots.data[rec.start as usize];
                    let V::Array(store_idx) = src_store.unpack() else {
                        return Ok(None);
                    };
                    let Ok(live) = self.collection_size(src_store) else {
                        return Ok(None);
                    };
                    let dst_store = self.collection_new_with(stride, live as usize)?;
                    let out = self.new_object(1)?;
                    let V::Object(out_index) = out.unpack() else {
                        return Ok(None);
                    };
                    let out_start = self.objects.items[out_index as usize].start as usize;
                    self.slots.data[out_start] = dst_store;
                    self.restructure(out_index, rec.shape);
                    seen.insert(bits, out);
                    work.push(Work::Collection { src_store: store_idx, dst_store, stride });
                    return Ok(Some(out));
                }
                if self.shapes.root_of(rec.shape) != self.object_root || !self.shapes.all_data(rec.shape) {
                    return Ok(None);
                }
                let Some((rec, listing)) = self.listed(pool, value)? else {
                    return Ok(None);
                };
                let (plain, count) = (listing.plain, listing.keys.len());
                let len = self.shapes.len(rec.shape) as usize;
                if !plain || count != len {
                    return Ok(None);
                }
                let start = rec.start as usize;
                if self.slots.data[start..start + len].contains(&Val::UNINIT) {
                    return Ok(None);
                }
                let shape = rec.shape;
                let out = self.new_object(len)?;
                let V::Object(out_index) = out.unpack() else {
                    return Ok(None);
                };
                self.restructure(out_index, shape);
                seen.insert(bits, out);
                work.push(Work::Object { src: index, dst: out_index, len });
                Ok(Some(out))
            }
            _ => Ok(None),
        }
    }
}
