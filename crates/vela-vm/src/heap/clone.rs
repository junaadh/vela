//! Fast path for `structuredClone` over plain data graphs (primitives, plain/class/null-proto
//! objects, arrays with or without extra properties, `Date`, `RegExp`, `Map`, `Set`,
//! `ArrayBuffer`, typed arrays) with shared references and cycles. Any unsupported node
//! bails out cleanly by returning `Val::UNDEFINED` so the JS implementation runs instead.

use super::buffers::{BUFFER_TAG, DATA_VIEW, ElementKind, TAG_MASK, VIEW_TAG};
use super::{
    ARRAY_PROTO, BUFFER_MAX_BYTES, COLLECTION, CUSTOM_PROTO, DATE_VALUE, GLOBAL_OBJECT, HOLEY,
    Heap, SPARSE, sparse, MAP_STORE, NO_CLASS_CALL, Kind, NO_OBJECT,
    OBJECT_PROTO, PLAIN_DATE, PLAIN_MAP, PLAIN_REGEXP, PLAIN_SET, REGEXP_MATCHER,
    SET_STORE, TO_STRING_TAG, WEAK_MAP_STORE,
};
use crate::shape::{self, NO_PROTO};
use crate::value::{Pool, V, Val};
use crate::{FastMap, RunError};

/// Immutable VM-lifetime metadata for `structured_clone_plain`, computed once per heap and
/// cleared by `Heap::reset`.
#[derive(Clone, Copy)]
pub(super) struct CloneMeta {
    marks_bits: u64,
    msg_atoms: [u32; 3],
    x509_proto: Option<u32>,
    object_proto: Option<u32>,
    to_string_tag: Option<u32>,
    date_atom: Option<u32>,
    map_atom: Option<u32>,
    set_atom: Option<u32>,
    regexp_matcher_atom: Option<u32>,
    regexp_source_atom: Option<u32>,
    regexp_flags_atom: Option<u32>,
    plain_date_shape: Option<u32>,
    plain_map_shape: Option<u32>,
    plain_set_shape: Option<u32>,
    plain_regexp_shape: Option<u32>,
}

/// Per-call state: caches prototype checks only for the duration of one clone call so
/// prototype patches between calls are always observed.
struct CloneCx {
    meta: CloneMeta,
    /// What is being cloned: nothing refers back to it if it holds only primitives.
    root: Val,
    array_proto_ok: Option<bool>,
    /// Last prototype index that passed the chain check, and whether it also passed the
    /// stricter unbranded check (no `Symbol.toStringTag` outside `Object.prototype`, no
    /// `X509Certificate.prototype`).
    last_proto: Option<(u32, bool)>,
}

enum Work {
    /// Clones slots `0..len` of object `dst` in place.
    Object { dst: u32, len: usize },
    Array { src: u32, dst: u32, len: usize },
    Sparse { src: u32, dst: u32 },
    Collection { src_store: u32, dst_store: Val, stride: u32 },
}

enum Brand {
    None,
    Date(usize),
    Map(usize),
    Set(usize),
    RegExp {
        matcher: Option<usize>,
        source: Option<usize>,
        flags: Option<usize>,
    },
}

#[inline(always)]
fn is_cloneable_primitive(value: Val) -> bool {
    matches!(
        value.unpack(),
        V::Undefined | V::Null | V::Bool(_) | V::Num(_) | V::Str(_) | V::BigInt(_)
    )
}

impl Heap {
    #[cold]
    fn init_clone_meta(&mut self, pool: Pool<'_>, marks: Val) -> Result<Option<CloneMeta>, RunError> {
        let V::Array(marks_idx) = marks.unpack() else {
            return Ok(None);
        };
        if self.array(marks_idx)?.len < 4 {
            return Ok(None);
        }
        let mark_vals = {
            let elems = self.elements(marks_idx);
            [elems[0], elems[1], elems[2], elems[3]]
        };
        let mut msg_atoms = [0u32; 3];
        for i in 0..3 {
            if !matches!(mark_vals[i].unpack(), V::Symbol(_)) {
                return Ok(None);
            }
            msg_atoms[i] = self.key(pool, mark_vals[i])?;
        }
        let x509_proto = mark_vals[3].as_object();
        let object_proto = self.intrinsics[OBJECT_PROTO].as_object();
        let to_string_tag = self.intrinsic_symbol_atom(TO_STRING_TAG);
        let date_atom = self.intrinsic_symbol_atom(DATE_VALUE);
        let map_atom = self.intrinsic_symbol_atom(MAP_STORE);
        let set_atom = self.intrinsic_symbol_atom(SET_STORE);
        let regexp_matcher_atom = self.intrinsic_symbol_atom(REGEXP_MATCHER);

        let shape_of = |heap: &Heap, which: usize| {
            heap.intrinsics[which]
                .as_object()
                .and_then(|i| heap.objects.get(i).map(|rec| rec.shape))
        };
        let plain_date_shape = shape_of(self, PLAIN_DATE);
        let plain_map_shape = shape_of(self, PLAIN_MAP);
        let plain_set_shape = shape_of(self, PLAIN_SET);
        let plain_regexp_shape = shape_of(self, PLAIN_REGEXP);

        // `PLAIN_REGEXP` has `[lastIndex, regexpMatcher, regexpSource, regexpFlags]`.
        let (regexp_source_atom, regexp_flags_atom) = match (plain_regexp_shape, regexp_matcher_atom) {
            (Some(shape), Some(matcher_atom)) => {
                let props = self.shapes.properties(shape);
                if props.len() == 4 && props[1].0 == matcher_atom {
                    (Some(props[2].0), Some(props[3].0))
                } else {
                    (None, None)
                }
            }
            _ => (None, None),
        };

        let meta = CloneMeta {
            marks_bits: marks.raw_bits(),
            msg_atoms,
            x509_proto,
            object_proto,
            to_string_tag,
            date_atom,
            map_atom,
            set_atom,
            regexp_matcher_atom,
            regexp_source_atom,
            regexp_flags_atom,
            plain_date_shape,
            plain_map_shape,
            plain_set_shape,
            plain_regexp_shape,
        };
        self.clone_meta = Some(meta);
        Ok(Some(meta))
    }

    /// Clones `root` if every reachable node is covered by the fast path, else returns
    /// `Val::UNDEFINED` with no observable side effects.
    pub(crate) fn structured_clone_plain(&mut self, pool: Pool<'_>, root: Val, marks: Val) -> Result<Val, RunError> {
        let meta = match self.clone_meta {
            Some(meta) if meta.marks_bits == marks.raw_bits() => meta,
            _ => match self.init_clone_meta(pool, marks)? {
                Some(meta) => meta,
                None => return Ok(Val::UNDEFINED),
            },
        };
        let mut cx = CloneCx {
            meta,
            root,
            array_proto_ok: None,
            last_proto: None,
        };

        let mut seen: FastMap<u64, Val> = FastMap::default();
        let mut work: Vec<Work> = Vec::new();
        let Some(cloned_root) = self.clone_node(pool, root, &mut seen, &mut work, &mut cx)? else {
            return Ok(Val::UNDEFINED);
        };
        while let Some(item) = work.pop() {
            match item {
                Work::Object { dst, len } => {
                    for i in 0..len {
                        let val = self.slots.data[self.objects.items[dst as usize].start as usize + i];
                        let Some(cloned) = self.clone_node(pool, val, &mut seen, &mut work, &mut cx)? else {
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
                            let Some(cloned) = self.clone_node(pool, val, &mut seen, &mut work, &mut cx)? else {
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
                Work::Sparse { src, dst } => {
                    for (i, item) in self.held_items(src) {
                        let Some(cloned) = self.clone_node(pool, item, &mut seen, &mut work, &mut cx)? else {
                            return Ok(Val::UNDEFINED);
                        };
                        self.put_held(dst, i, cloned);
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
                            let Some(ck) = self.clone_node(pool, key, &mut seen, &mut work, &mut cx)? else {
                                return Ok(Val::UNDEFINED);
                            };
                            if stride == 2 {
                                let src_start = self.arrays.items[src_store as usize].start as usize;
                                let val = self.slots.data[src_start + at + 1];
                                let Some(cv) = self.clone_node(pool, val, &mut seen, &mut work, &mut cx)? else {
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

    pub(super) fn intrinsic_weak_store(&mut self, obj_which: usize, slot_which: usize) -> Result<Option<Val>, RunError> {
        let obj = self.intrinsics[obj_which];
        let Some(atom) = self.intrinsic_symbol_atom(slot_which) else {
            return Ok(None);
        };
        let V::Object(index) = obj.unpack() else {
            return Ok(None);
        };
        let rec = self.object(index)?;
        let Some((slot, flags)) = self.shapes.property(rec.shape, atom) else {
            return Ok(None);
        };
        if flags & shape::ACCESSOR != 0 {
            return Ok(None);
        }
        Ok(Some(self.slots.data[(rec.start + slot) as usize]))
    }

    /// Walks prototypes starting at `proto`: rejects proxies, messaging symbols, and (when
    /// `unbranded`) `X509Certificate.prototype` or `Symbol.toStringTag` outside `Object.prototype`.
    fn check_proto_chain(&mut self, proto: u32, unbranded: bool, meta: &CloneMeta) -> bool {
        let mut at = proto;
        while at != NO_PROTO {
            let Some(rec) = self.objects.get(at).copied() else {
                return false;
            };
            if rec.is_proxy() {
                return false;
            }
            for &atom in &meta.msg_atoms {
                if self.shapes.property(rec.shape, atom).is_some() {
                    return false;
                }
            }
            if unbranded {
                if meta.x509_proto == Some(at) {
                    return false;
                }
                if meta.object_proto != Some(at)
                    && let Some(tag) = meta.to_string_tag
                    && self.shapes.property(rec.shape, tag).is_some()
                {
                    return false;
                }
            }
            at = self.shapes.proto(rec.shape);
        }
        true
    }

    /// Cached prototype-chain check for an object's `shape`.
    fn check_proto(&mut self, shape: u32, unbranded: bool, cx: &mut CloneCx) -> bool {
        let proto = self.shapes.proto(shape);
        if proto == NO_PROTO {
            return true;
        }
        if let Some((cached, unbranded_ok)) = cx.last_proto
            && cached == proto
            && (!unbranded || unbranded_ok)
        {
            return true;
        }
        if !self.check_proto_chain(proto, unbranded, &cx.meta) {
            return false;
        }
        if unbranded || cx.last_proto.map(|(p, _)| p) != Some(proto) {
            cx.last_proto = Some((proto, unbranded));
        }
        true
    }

    /// Lazy per-call check of `Array.prototype` (computed only when an array is met).
    fn array_proto_ok(&mut self, cx: &mut CloneCx) -> bool {
        if let Some(ok) = cx.array_proto_ok {
            return ok;
        }
        let ok = match self.intrinsics[ARRAY_PROTO].unpack() {
            V::Object(proto) => self.check_proto_chain(proto, false, &cx.meta),
            _ => false,
        };
        cx.array_proto_ok = Some(ok);
        ok
    }

    fn clone_node(
        &mut self,
        pool: Pool<'_>,
        value: Val,
        seen: &mut FastMap<u64, Val>,
        work: &mut Vec<Work>,
        cx: &mut CloneCx,
    ) -> Result<Option<Val>, RunError> {
        if is_cloneable_primitive(value) {
            return Ok(Some(value));
        }
        if !matches!(value.unpack(), V::Object(_) | V::Array(_)) {
            return Ok(None);
        }
        let bits = value.raw_bits();
        if let Some(&existing) = seen.get(&bits) {
            return Ok(Some(existing));
        }
        match value.unpack() {
            V::Array(index) => self.clone_array(pool, index, bits, seen, work, cx),
            V::Object(index) => self.clone_object(pool, value, index, bits, seen, work, cx),
            _ => Ok(None),
        }
    }

    fn clone_array(
        &mut self,
        pool: Pool<'_>,
        index: u32,
        bits: u64,
        seen: &mut FastMap<u64, Val>,
        work: &mut Vec<Work>,
        cx: &mut CloneCx,
    ) -> Result<Option<Val>, RunError> {
        let rec = self.array(index)?;
        if !self.array_proto_ok(cx) || rec.flags & (CUSTOM_PROTO | COLLECTION) != 0 || self.describes(index, &rec) {
            return Ok(None);
        }
        let len = rec.len as usize;
        let props_idx = rec.props;
        let extra: Vec<(u32, Val)> = if props_idx == NO_OBJECT {
            Vec::new()
        } else {
            let prec = self.object(props_idx)?;
            let pstart = prec.start as usize;
            let props = self.shapes.properties(prec.shape);
            let mut kept = Vec::new();
            for (slot, &(atom, flags)) in props.iter().enumerate() {
                if cx.meta.msg_atoms.contains(&atom) || self.private_atoms.contains(&atom) {
                    return Ok(None);
                }
                if flags & shape::ENUMERABLE == 0 || self.is_symbol_atom(atom) {
                    continue;
                }
                if flags & shape::ACCESSOR != 0 {
                    return Ok(None);
                }
                let v = self.slots.data[pstart + slot];
                if v == Val::UNINIT {
                    return Ok(None);
                }
                kept.push((atom, v));
            }
            let ordered = self.key_order(pool, kept.iter().map(|&(atom, _)| atom));
            ordered.into_iter().map(|(atom, at)| (atom, kept[at].1)).collect()
        };
        let out = self.new_array((0..len).map(|_| Val::UNDEFINED))?;
        let V::Array(out_index) = out.unpack() else {
            return Ok(None);
        };
        seen.insert(bits, out);
        if rec.flags & SPARSE == 0 {
            work.push(Work::Array { src: index, dst: out_index, len });
        } else {
            self.stretch(out_index, self.len_of(index, &rec), sparse::GAP)?;
            work.push(Work::Sparse { src: index, dst: out_index });
        }
        if !extra.is_empty() {
            let out_props = self.array_props(pool, out_index)?;
            let extra_len = extra.len();
            for (atom, v) in extra {
                self.add_property(out_props, atom, v, shape::DATA)?;
            }
            work.push(Work::Object { dst: out_props, len: extra_len });
        }
        Ok(Some(out))
    }

    fn clone_object(
        &mut self,
        pool: Pool<'_>,
        value: Val,
        index: u32,
        bits: u64,
        seen: &mut FastMap<u64, Val>,
        work: &mut Vec<Work>,
        cx: &mut CloneCx,
    ) -> Result<Option<Val>, RunError> {
        let rec = self.object(index)?;
        if rec.is_proxy()
            || rec.is_generator()
            || rec.is_promise()
            || rec.is_class()
            || rec.class_call != NO_CLASS_CALL
            || value == self.intrinsics[GLOBAL_OBJECT]
            // An array, though an object here.
            || value == self.intrinsics[ARRAY_PROTO]
        {
            return Ok(None);
        }

        // ArrayBuffer and typed array views.
        if let Some(host) = self.links.get(&rec, Kind::Host) {
            for &atom in &cx.meta.msg_atoms {
                if self.shapes.property(rec.shape, atom).is_some() {
                    return Ok(None);
                }
            }
            if !self.check_proto(rec.shape, false, cx) {
                return Ok(None);
            }
            return match host & TAG_MASK {
                BUFFER_TAG => self.clone_buffer(pool, value, bits, seen),
                VIEW_TAG => self.clone_view(pool, value, bits, seen, work, cx),
                _ => Ok(None),
            };
        }

        // Fast path: plain object with `Object.prototype`, all enumerable string data properties
        // in insertion order (so no symbols, no private brands, no accessors, no out-of-order keys).
        if self.shapes.root_of(rec.shape) == self.object_root && self.shapes.all_data(rec.shape) {
            if self.check_proto(rec.shape, true, cx)
                && let Some((rec, listing)) = self.listed(pool, value)?
            {
                let (plain, count) = (listing.plain, listing.keys.len());
                let len = self.shapes.len(rec.shape) as usize;
                if plain && count == len {
                    let start = rec.start as usize;
                    if self.slots.data[start..start + len].contains(&Val::UNINIT) {
                        return Ok(None);
                    }
                    let shape = rec.shape;
                    let out = self.new_object(len)?;
                    let V::Object(out_index) = out.unpack() else {
                        return Ok(None);
                    };
                    let out_start = self.objects.items[out_index as usize].start as usize;
                    let src_start = self.objects.items[index as usize].start as usize;
                    self.slots.data.copy_within(src_start..src_start + len, out_start);
                    self.restructure(out_index, shape);
                    // A root of primitives needs neither `seen` nor `work`, so neither allocates.
                    let leaf = self.slots.data[out_start..out_start + len].iter().all(|&v| is_cloneable_primitive(v));
                    if !leaf || value != cx.root {
                        seen.insert(bits, out);
                    }
                    if !leaf {
                        work.push(Work::Object { dst: out_index, len });
                    }
                    return Ok(Some(out));
                }
            }
        }

        let props = self.shapes.properties(rec.shape);
        let mut brand = Brand::None;
        let mut has_tag = false;
        let meta = cx.meta;
        for (slot, &(atom, flags)) in props.iter().enumerate() {
            if meta.msg_atoms.contains(&atom) {
                return Ok(None);
            }
            if meta.to_string_tag == Some(atom) {
                has_tag = true;
            }
            if self.private_atoms.contains(&atom) {
                if flags & shape::ACCESSOR != 0 {
                    return Ok(None);
                }
                if meta.date_atom == Some(atom) {
                    if !matches!(brand, Brand::None) {
                        return Ok(None);
                    }
                    brand = Brand::Date(slot);
                } else if meta.map_atom == Some(atom) {
                    if !matches!(brand, Brand::None) {
                        return Ok(None);
                    }
                    brand = Brand::Map(slot);
                } else if meta.set_atom == Some(atom) {
                    if !matches!(brand, Brand::None) {
                        return Ok(None);
                    }
                    brand = Brand::Set(slot);
                } else if meta.regexp_matcher_atom == Some(atom) {
                    match &mut brand {
                        Brand::None => brand = Brand::RegExp { matcher: Some(slot), source: None, flags: None },
                        Brand::RegExp { matcher, .. } if matcher.is_none() => *matcher = Some(slot),
                        _ => return Ok(None),
                    }
                } else if meta.regexp_source_atom == Some(atom) {
                    match &mut brand {
                        Brand::None => brand = Brand::RegExp { matcher: None, source: Some(slot), flags: None },
                        Brand::RegExp { source, .. } if source.is_none() => *source = Some(slot),
                        _ => return Ok(None),
                    }
                } else if meta.regexp_flags_atom == Some(atom) {
                    match &mut brand {
                        Brand::None => brand = Brand::RegExp { matcher: None, source: None, flags: Some(slot) },
                        Brand::RegExp { flags: rf, .. } if rf.is_none() => *rf = Some(slot),
                        _ => return Ok(None),
                    }
                } else {
                    return Ok(None);
                }
            }
        }

        let start = rec.start as usize;
        match brand {
            Brand::Date(slot) => {
                if !self.check_proto(rec.shape, false, cx) {
                    return Ok(None);
                }
                let Some(shape) = meta.plain_date_shape else {
                    return Ok(None);
                };
                let time = self.slots.data[start + slot];
                let out = self.new_object(1)?;
                let V::Object(out_index) = out.unpack() else {
                    return Ok(None);
                };
                let out_start = self.objects.items[out_index as usize].start as usize;
                self.slots.data[out_start] = time;
                self.restructure(out_index, shape);
                seen.insert(bits, out);
                Ok(Some(out))
            }
            Brand::Map(slot) | Brand::Set(slot) => {
                if !self.check_proto(rec.shape, false, cx) {
                    return Ok(None);
                }
                let (stride, shape) = match brand {
                    Brand::Map(_) => (2, meta.plain_map_shape),
                    _ => (1, meta.plain_set_shape),
                };
                let Some(shape) = shape else {
                    return Ok(None);
                };
                let kind = if stride == 2 { MAP_STORE } else { SET_STORE };
                let src_store = self.store_at(start + slot, kind)?;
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
                self.restructure(out_index, shape);
                seen.insert(bits, out);
                work.push(Work::Collection { src_store: store_idx, dst_store, stride });
                Ok(Some(out))
            }
            Brand::RegExp { matcher: Some(m), source: Some(s), flags: Some(f) } => {
                if !self.check_proto(rec.shape, false, cx) {
                    return Ok(None);
                }
                let Some(shape) = meta.plain_regexp_shape else {
                    return Ok(None);
                };
                let matcher = self.slots.data[start + m];
                let source = self.slots.data[start + s];
                let flags = self.slots.data[start + f];
                if !matcher.is_num() || !matches!(source.unpack(), V::Str(_)) || !matches!(flags.unpack(), V::Str(_)) {
                    return Ok(None);
                }
                let out = self.new_object(4)?;
                let V::Object(out_index) = out.unpack() else {
                    return Ok(None);
                };
                let out_start = self.objects.items[out_index as usize].start as usize;
                self.slots.data[out_start..out_start + 4]
                    .copy_from_slice(&[Val::num(0.0), matcher, source, flags]);
                self.restructure(out_index, shape);
                seen.insert(bits, out);
                Ok(Some(out))
            }
            Brand::RegExp { .. } => Ok(None),
            Brand::None => {
                if has_tag || !self.check_proto(rec.shape, true, cx) {
                    return Ok(None);
                }
                let mut kept: Vec<(u32, Val)> = Vec::new();
                for (slot, &(atom, flags)) in props.iter().enumerate() {
                    if flags & shape::ENUMERABLE == 0 || self.is_symbol_atom(atom) {
                        continue;
                    }
                    if flags & shape::ACCESSOR != 0 {
                        return Ok(None);
                    }
                    let v = self.slots.data[start + slot];
                    if v == Val::UNINIT {
                        return Ok(None);
                    }
                    kept.push((atom, v));
                }
                let ordered = self.key_order(pool, kept.iter().map(|&(atom, _)| atom));
                let len = ordered.len();
                let out = self.new_object(len)?;
                let V::Object(out_index) = out.unpack() else {
                    return Ok(None);
                };
                let mut shape = self.object_root;
                let out_start = self.objects.items[out_index as usize].start as usize;
                for (dst_slot, (atom, at)) in ordered.into_iter().enumerate() {
                    shape = self.shapes.add_with(shape, atom, shape::DATA);
                    self.slots.data[out_start + dst_slot] = kept[at].1;
                }
                self.restructure(out_index, shape);
                seen.insert(bits, out);
                if len > 0 {
                    work.push(Work::Object { dst: out_index, len });
                }
                Ok(Some(out))
            }
        }
    }

    fn clone_buffer(
        &mut self,
        pool: Pool<'_>,
        value: Val,
        bits: u64,
        seen: &mut FastMap<u64, Val>,
    ) -> Result<Option<Val>, RunError> {
        if self.buffer_detached(value) != Some(false) {
            return Ok(None);
        }
        let Some(max_store) = self.intrinsic_weak_store(BUFFER_MAX_BYTES, WEAK_MAP_STORE)? else {
            return Ok(None);
        };
        if self.is_shared_buffer(value) || self.collection_has(pool, max_store, value)? {
            return Ok(None);
        }
        let Some(len) = self.buffer_len(value) else {
            return Ok(None);
        };
        let Some(out) = self.host_buffer(len, false)? else {
            return Ok(None);
        };
        if len > 0 {
            self.buffer_copy(value, 0, out, 0, len)?;
        }
        seen.insert(bits, out);
        Ok(Some(out))
    }

    fn clone_view(
        &mut self,
        pool: Pool<'_>,
        value: Val,
        bits: u64,
        seen: &mut FastMap<u64, Val>,
        work: &mut Vec<Work>,
        cx: &mut CloneCx,
    ) -> Result<Option<Val>, RunError> {
        let Some(view) = self.view(value) else {
            return Ok(None);
        };
        if view.kind == DATA_VIEW || self.view_tracks(value) || self.view_out_of_bounds(&view) {
            return Ok(None);
        }
        let Some(kind) = ElementKind::from_code(view.kind) else {
            return Ok(None);
        };
        let Some(cloned_buf) = self.clone_node(pool, view.buffer, seen, work, cx)? else {
            return Ok(None);
        };
        let Some(out) = self.host_view(Some(kind), cloned_buf, view.offset as usize, view.length as usize, None)? else {
            return Ok(None);
        };
        seen.insert(bits, out);
        Ok(Some(out))
    }
}
