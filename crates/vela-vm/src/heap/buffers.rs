//! `ArrayBuffer` storage and the views over it (typed arrays and `DataView`s).
//!
//! An `ArrayBuffer` object's record names its bytes here (`ObjectRec::host` with
//! [BUFFER_TAG]); a view's names a [View] ([VIEW_TAG]): the buffer object, the element
//! kind, the byte offset and the length. A view keeps its buffer alive. Bytes are stored
//! as `u64` words, so that every offset a typed array may start at is aligned for its
//! element type, and the host can borrow them as `&[f32]` and the like.
//!
//! Typed arrays are integer-indexed: a property name that is a canonical number reads
//! and writes the element (or nothing, out of range), never the prototype chain. That is
//! decided here and by `Heap::get` and `Heap::set`, which ask [Heap::typed_index].

use super::{Heap, Kind, ObjectRec, V, Val, number_units};
use crate::{Fault, RunError};
use crate::value::{Pool, SMALL_MAX, SMALL_MIN, parse_number, to_number};
use bytemuck::AnyBitPattern;
use std::sync::Arc;
use std::time::{Duration, Instant};
use vela_sys::pages::Pages;
use vela_sys::region::Region;
use vela_sys::shared::{SharedBytes, Ticket, Update, update as atomics};

/// `ObjectRec::host` of an `ArrayBuffer`: its index in [Buffers::buffers].
pub(crate) const BUFFER_TAG: u32 = 0x4000_0000;
/// Of a `SharedArrayBuffer`: an index there too.
const SHARED_TAG: u32 = 0xC000_0000;
/// `ObjectRec::host` of a view: its index in [Buffers::views].
pub(crate) const VIEW_TAG: u32 = 0x8000_0000;
/// The bits that tell what `ObjectRec::host` names; host values have none set.
pub(crate) const TAG_MASK: u32 = 0xC000_0000;

/// The kind of a view that is a `DataView`: it has no elements.
pub(crate) const DATA_VIEW: u8 = 255;

/// Prototypes in [super::TYPED_PROTOS], where a typed array's is at its kind.
const BUFFER_PROTO: u8 = 12;
const SHARED_PROTO: u8 = 13;
const DATA_VIEW_PROTO: u8 = 14;

/// For how long `Atomics.wait` sleeps before the run looks whether the host has something for it:
/// it is woken at once all the same.
const WAIT_SLICE: Duration = Duration::from_millis(50);

/// An `Atomics.wait` under way.
pub(crate) struct Waiting {
    /// Its place in the queue; none when no other thread has the buffer.
    place: Option<(Arc<SharedBytes>, Ticket)>,
    end: Option<Instant>,
}

/// The largest buffer, in bytes.
const MAX_BYTES: usize = 1 << 31;
const _: () = assert!(MAX_BYTES <= u32::MAX as usize);

/// Element kinds, by the code the prelude uses: `Int8Array` is 0.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum ElementKind {
    Int8,
    Uint8,
    Uint8Clamped,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Float16,
    Float32,
    Float64,
    BigInt64,
    BigUint64,
}

/// An element as written: a number, or the low 64 bits of a BigInt.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Elem {
    Num(f64),
    Word(u64),
}

impl ElementKind {
    /// The code the prelude uses: `Int8` is 0.
    pub(crate) fn code(self) -> u8 {
        self as u8
    }

    pub(crate) fn from_code(code: u8) -> Option<ElementKind> {
        Some(match code {
            0 => ElementKind::Int8,
            1 => ElementKind::Uint8,
            2 => ElementKind::Uint8Clamped,
            3 => ElementKind::Int16,
            4 => ElementKind::Uint16,
            5 => ElementKind::Int32,
            6 => ElementKind::Uint32,
            7 => ElementKind::Float16,
            8 => ElementKind::Float32,
            9 => ElementKind::Float64,
            10 => ElementKind::BigInt64,
            11 => ElementKind::BigUint64,
            _ => return None,
        })
    }

    pub fn size(self) -> usize {
        match self {
            ElementKind::Int8 | ElementKind::Uint8 | ElementKind::Uint8Clamped => 1,
            ElementKind::Int16 | ElementKind::Uint16 | ElementKind::Float16 => 2,
            ElementKind::Int32 | ElementKind::Uint32 | ElementKind::Float32 => 4,
            ElementKind::Float64 | ElementKind::BigInt64 | ElementKind::BigUint64 => 8,
        }
    }

    /// The constructor's name: `"Uint8Array"`.
    pub fn name(self) -> &'static str {
        match self {
            ElementKind::Int8 => "Int8Array",
            ElementKind::Uint8 => "Uint8Array",
            ElementKind::Uint8Clamped => "Uint8ClampedArray",
            ElementKind::Int16 => "Int16Array",
            ElementKind::Uint16 => "Uint16Array",
            ElementKind::Int32 => "Int32Array",
            ElementKind::Uint32 => "Uint32Array",
            ElementKind::Float16 => "Float16Array",
            ElementKind::Float32 => "Float32Array",
            ElementKind::Float64 => "Float64Array",
            ElementKind::BigInt64 => "BigInt64Array",
            ElementKind::BigUint64 => "BigUint64Array",
        }
    }

    /// Whether its elements are BigInts.
    pub fn is_bigint(self) -> bool {
        matches!(self, ElementKind::BigInt64 | ElementKind::BigUint64)
    }

    /// A 64-bit element's bits, in the platform's byte order unless `little` says.
    pub(crate) fn word(bytes: &[u8], little: Option<bool>) -> u64 {
        let mut b = [0u8; 8];
        b.copy_from_slice(&bytes[..8]);
        match little {
            Some(true) => u64::from_le_bytes(b),
            Some(false) => u64::from_be_bytes(b),
            None => u64::from_ne_bytes(b),
        }
    }

    pub(crate) fn put_word(word: u64, out: &mut [u8], little: Option<bool>) {
        let b = match little {
            Some(true) => word.to_le_bytes(),
            Some(false) => word.to_be_bytes(),
            None => word.to_ne_bytes(),
        };
        out[..8].copy_from_slice(&b);
    }

    /// Writes `elem`, converted for this kind, into `out`.
    pub(crate) fn store(self, elem: Elem, out: &mut [u8], little: Option<bool>) {
        match elem {
            Elem::Word(word) if self.is_bigint() => ElementKind::put_word(word, out, little),
            Elem::Num(n) if !self.is_bigint() => self.encode(n, out, little),
            // The callers convert first: a mismatch writes nothing.
            _ => {}
        }
    }

    /// `elem`'s bits as this kind has them.
    pub(crate) fn bits(self, elem: Elem) -> u64 {
        let mut out = [0; 8];
        self.store(elem, &mut out[..self.size()], Some(true));
        u64::from_le_bytes(out)
    }

    /// The element in `bytes` (of its size), in the platform's byte order unless
    /// `little` says.
    /// A NaN comes back canonical (the bytes can hold any NaN, and Vela boxes values in
    /// the others).
    pub(crate) fn decode(self, bytes: &[u8], little: Option<bool>) -> f64 {
        let n = self.decode_raw(bytes, little);
        if n.is_nan() { f64::NAN } else { n }
    }

    fn decode_raw(self, bytes: &[u8], little: Option<bool>) -> f64 {
        // By size, so that no element is a call to copy it.
        fn take<const N: usize>(bytes: &[u8], little: Option<bool>) -> [u8; N] {
            let mut b = bytes.first_chunk::<N>().copied().unwrap_or([0; N]);
            if little.is_some_and(|little| little != cfg!(target_endian = "little")) {
                b.reverse();
            }
            b
        }
        match self {
            ElementKind::Int8 => f64::from(i8::from_ne_bytes(take(bytes, little))),
            ElementKind::Uint8 | ElementKind::Uint8Clamped => f64::from(u8::from_ne_bytes(take(bytes, little))),
            ElementKind::Int16 => f64::from(i16::from_ne_bytes(take(bytes, little))),
            ElementKind::Uint16 => f64::from(u16::from_ne_bytes(take(bytes, little))),
            ElementKind::Int32 => f64::from(i32::from_ne_bytes(take(bytes, little))),
            ElementKind::Uint32 => f64::from(u32::from_ne_bytes(take(bytes, little))),
            ElementKind::Float16 => f16_to_f64(u16::from_ne_bytes(take(bytes, little))),
            ElementKind::Float32 => f64::from(f32::from_ne_bytes(take(bytes, little))),
            ElementKind::Float64 => f64::from_ne_bytes(take(bytes, little)),
            // Read with `word`; as numbers only for completeness.
            ElementKind::BigInt64 => i64::from_ne_bytes(take(bytes, little)) as f64,
            ElementKind::BigUint64 => u64::from_ne_bytes(take(bytes, little)) as f64,
        }
    }

    /// Writes `value`, converted as JavaScript converts it for this kind, into `out`.
    pub(crate) fn encode(self, value: f64, out: &mut [u8], little: Option<bool>) {
        fn put<const N: usize>(mut b: [u8; N], out: &mut [u8], little: Option<bool>) {
            if little.is_some_and(|little| little != cfg!(target_endian = "little")) {
                b.reverse();
            }
            if let Some(out) = out.first_chunk_mut::<N>() {
                *out = b;
            }
        }
        match self {
            ElementKind::Int8 | ElementKind::Uint8 => put((modular(value, 8) as u8).to_ne_bytes(), out, little),
            ElementKind::Uint8Clamped => put([clamped(value)], out, little),
            ElementKind::Int16 | ElementKind::Uint16 => put((modular(value, 16) as u16).to_ne_bytes(), out, little),
            ElementKind::Int32 | ElementKind::Uint32 => put((modular(value, 32) as u32).to_ne_bytes(), out, little),
            ElementKind::Float16 => put(f64_to_f16(value).to_ne_bytes(), out, little),
            ElementKind::Float32 => put((value as f32).to_ne_bytes(), out, little),
            ElementKind::Float64 => put(value.to_ne_bytes(), out, little),
            ElementKind::BigInt64 | ElementKind::BigUint64 => put(modular(value, 64).to_ne_bytes(), out, little),
        }
    }
}

/// `value` modulo 2^`bits` (ToInt8, ToUint16 and the rest, before the sign), in the low
/// bits.
fn modular(value: f64, bits: u32) -> u64 {
    // What fits an `i64` has those bits there, truncated as they must be; a NaN is 0.
    if value.abs() < 9.2e18 || value.is_nan() {
        return value as i64 as u64;
    }
    if !value.is_finite() {
        return 0;
    }
    value.trunc().rem_euclid(2f64.powi(bits as i32)) as u64
}

/// ToUint8Clamp: clamped to 0..=255, halves to even.
fn clamped(value: f64) -> u8 {
    if value.is_nan() || value <= 0.0 {
        return 0;
    }
    if value >= 255.0 {
        return 255;
    }
    let floor = value.floor();
    let half = floor + 0.5;
    let rounded = if value < half {
        floor
    } else if value > half || floor % 2.0 != 0.0 {
        floor + 1.0
    } else {
        floor
    };
    rounded as u8
}

/// `value` as an IEEE half, rounded to nearest, ties to even, from the double directly.
pub(crate) fn f64_to_f16(value: f64) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 48) & 0x8000) as u16;
    if value.is_nan() {
        return 0x7E00;
    }
    let magnitude = value.abs();
    if magnitude == f64::INFINITY {
        return sign | 0x7C00;
    }
    // Halves: subnormals step by 2^-24, the largest finite is 65504.
    if magnitude >= 65520.0 {
        return sign | 0x7C00;
    }
    if magnitude < 2f64.powi(-14) {
        // Subnormal (or zero): a count of 2^-24 steps, rounded to even.
        let steps = magnitude / 2f64.powi(-24);
        return sign | round_even(steps) as u16;
    }
    let exponent = magnitude.log2().floor() as i32;
    // `log2` can be off by one at powers of two.
    let exponent = if 2f64.powi(exponent) > magnitude {
        exponent - 1
    } else if 2f64.powi(exponent + 1) <= magnitude {
        exponent + 1
    } else {
        exponent
    };
    let mantissa = magnitude / 2f64.powi(exponent) - 1.0;
    let mut fraction = round_even(mantissa * 1024.0) as u32;
    let mut biased = (exponent + 15) as u32;
    if fraction == 1024 {
        fraction = 0;
        biased += 1;
    }
    if biased >= 31 {
        return sign | 0x7C00;
    }
    sign | ((biased as u16) << 10) | fraction as u16
}

fn round_even(x: f64) -> f64 {
    let floor = x.floor();
    let diff = x - floor;
    if diff > 0.5 || (diff == 0.5 && floor % 2.0 != 0.0) {
        floor + 1.0
    } else {
        floor
    }
}

pub(crate) fn f16_to_f64(half: u16) -> f64 {
    let sign = if half & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((half >> 10) & 0x1F);
    let fraction = f64::from(half & 0x3FF);
    match exponent {
        0 => sign * fraction * 2f64.powi(-24),
        31 if fraction == 0.0 => sign * f64::INFINITY,
        31 => f64::NAN,
        _ => sign * (1.0 + fraction / 1024.0) * 2f64.powi(exponent - 15),
    }
}

/// Where a program may move a buffer's bytes: `bufferMoves` gives the prelude the number.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Moves {
    #[default]
    Anywhere,
    /// Memory of an addon: `transfer()` moves it, but no message does.
    Here,
    /// A `WebAssembly.Memory`'s, which only its owner detaches.
    Nowhere,
}

/// One buffer's bytes.
#[derive(Default)]
struct Buffer {
    words: Vec<u64>,
    /// Where the bytes are when the heap does not own them (`words` is empty then).
    region: Option<Region>,
    len: usize,
    /// Set by `buffer_detach`. A zero-length buffer that was never detached is not detached.
    detached: bool,
    moves: Moves,
    /// How much of an addon's memory it holds, which the collector should know of.
    outside: usize,
    /// How many `ArrayBuffer`/`SharedArrayBuffer` objects name this storage.
    refs: u32,
    /// The newest view of it, from which [Buffers::links] leads to the others.
    newest: Link,
}

/// A view by its place in [Buffers::views], counted from 1; 0 is none.
type Link = u32;

impl Buffer {
    #[inline]
    fn bytes(&self) -> &[u8] {
        if let Some(region) = &self.region {
            return region.bytes();
        }
        &bytemuck::cast_slice(&self.words)[..self.len]
    }

    #[inline]
    fn bytes_mut(&mut self) -> &mut [u8] {
        if let Some(region) = &mut self.region {
            return region.bytes_mut();
        }
        &mut bytemuck::cast_slice_mut(&mut self.words)[..self.len]
    }
}

/// The bytes of a buffer, out of the heap (see [Heap::lend]).
pub(super) struct Lent(Buffer);

impl Lent {
    pub(super) fn bytes(&self) -> &[u8] {
        self.0.bytes()
    }
}

/// A typed array or `DataView`.
#[derive(Clone, Copy)]
pub(crate) struct View {
    /// The `ArrayBuffer` object.
    pub buffer: Val,
    /// An [ElementKind] code, or [DATA_VIEW].
    pub kind: u8,
    /// Where it starts in the buffer, in bytes.
    pub offset: u32,
    /// Its elements (a `DataView`'s bytes). A length-tracking view recomputes this
    /// when its buffer is resized.
    pub length: u32,
    /// Which of [Buffers::buffers] its buffer names.
    store: u32,
    /// The length it was made with.
    made: u32,
    /// Whether it follows a resizable buffer's length instead.
    tracks: bool,
    /// Whether the program has seen its buffer: V8 makes a small typed array's only then.
    shown: bool,
}

// It is looked up for each element that is read.
const _: () = assert!(size_of::<Option<View>>() == 32);

/// Where a view's elements are, for compiled code, which reads and writes them with no call. It
/// says what `views` and `buffers` say, at all times ([Buffers::locate]).
#[repr(C)]
#[derive(Clone, Copy, AnyBitPattern)]
pub(crate) struct Elements {
    pub base: u64,
    /// In elements; 0 when the view is gone, detached or out of bounds.
    pub length: u32,
    /// An [ElementKind] code, or [DATA_VIEW].
    pub kind: u32,
}

/// The most views there is room for in [Buffers::elements].
const MOST_VIEWS: usize = 1 << 26;

#[derive(Default)]
pub(crate) struct Buffers {
    /// By view, in address space reserved once: it never moves.
    elements: Pages<Elements>,
    buffers: Vec<Option<Buffer>>,
    free_buffers: Vec<u32>,
    views: Vec<Option<View>>,
    /// For each of `views`, the next newer and the next older one of the same buffer.
    links: Vec<[Link; 2]>,
    free_views: Vec<u32>,
    /// Bytes held by live buffers.
    bytes: usize,
    /// Bytes of addons that live buffers keep.
    outside: usize,
    /// The most bytes one buffer may have: what the run's heap may ([crate::Limits]). More
    /// is refused before it is taken, not found by the next collection.
    pub(crate) most: usize,
}

impl Buffers {
    /// Copies `count` bytes at `from` of a buffer to `to` of another, or of the same one as
    /// `memmove` does. Nothing when either has fewer.
    fn copy(&mut self, [source, target]: [u32; 2], from: usize, to: usize, count: usize) -> Option<()> {
        let (read, written) = (from..from.checked_add(count)?, to..to.checked_add(count)?);
        if source == target {
            let bytes = self.buffers.get_mut(source as usize)?.as_mut()?.bytes_mut();
            if read.end > bytes.len() || written.end > bytes.len() {
                return None;
            }
            bytes.copy_within(read, to);
            return Some(());
        }
        let [Some(source), Some(target)] = self.buffers.get_disjoint_mut([source as usize, target as usize]).ok()? else {
            return None;
        };
        if source.region.is_some() && target.region.is_some() {
            // Memory that neither owns may be the same.
            let bytes = source.bytes().get(read)?.to_vec();
            target.bytes_mut().get_mut(written)?.copy_from_slice(&bytes);
        } else {
            target.bytes_mut().get_mut(written)?.copy_from_slice(source.bytes().get(read)?);
        }
        Some(())
    }

    /// Where [Self::elements] starts, which is where it stays.
    pub(crate) fn elements_start(&mut self) -> *const Elements {
        if self.elements.is_empty() {
            self.room(0);
        }
        self.elements.as_ptr()
    }

    /// Makes room in [Self::elements] for view `index`. Like a `Vec` that cannot grow, this ends
    /// the process when there is no memory.
    fn room(&mut self, index: usize) {
        if self.elements.is_empty() {
            self.elements = Pages::reserve(MOST_VIEWS, 1 << 12).expect("address space for the heap");
        }
        assert!(self.elements.grow(index + 1), "more views than there is address space for");
    }

    /// Writes down where the elements of view `index` are now: after anything that changes the
    /// view, or where its buffer's bytes are.
    fn locate(&mut self, index: usize) {
        self.room(index);
        let mut found = Elements { base: 0, length: 0, kind: u32::from(DATA_VIEW) };
        if let Some(Some(view)) = self.views.get(index) {
            let size = ElementKind::from_code(view.kind).map_or(1, ElementKind::size);
            let start = view.offset as usize;
            let buffer = self.buffers.get_mut(view.store as usize).and_then(Option::as_mut);
            let bytes = buffer.and_then(|buffer| buffer.bytes_mut().get_mut(start..start + view.length as usize * size));
            if let Some(bytes) = bytes {
                found = Elements { base: bytes.as_mut_ptr().addr() as u64, length: view.length, kind: u32::from(view.kind) };
            }
        }
        self.elements[index] = found;
    }

    /// Ends the program for a buffer of `len` bytes that alone passes its limit.
    fn allow(&self, len: usize) -> Result<(), RunError> {
        if len > self.most { Err(RunError::HeapLimit) } else { Ok(()) }
    }

    pub(crate) fn clear(&mut self) {
        for index in 0..self.views.len() {
            self.views[index] = None;
            self.locate(index);
        }
        self.buffers.clear();
        self.free_buffers.clear();
        self.views.clear();
        self.links.clear();
        self.free_views.clear();
        self.bytes = 0;
        self.outside = 0;
    }

    /// Frees what `host` (an object's `ObjectRec::host`) names, if it is a buffer or a
    /// view.
    pub(crate) fn release(&mut self, host: u32) {
        let index = host & !TAG_MASK;
        match host & TAG_MASK {
            BUFFER_TAG | SHARED_TAG => {
                let Some(slot) = self.buffers.get_mut(index as usize) else {
                    return;
                };
                let Some(buffer) = slot.as_mut() else {
                    return;
                };
                if buffer.refs > 1 {
                    buffer.refs -= 1;
                    return;
                }
                let Some(buffer) = slot.take() else {
                    return;
                };
                self.bytes -= buffer.words.len() * 8;
                self.outside -= buffer.outside;
                self.free_buffers.push(index);
            }
            VIEW_TAG => {
                if let Some(view) = self.views.get_mut(index as usize).and_then(Option::take) {
                    self.free_views.push(index);
                    self.unlink(index, view.store);
                    self.locate(index as usize);
                }
            }
            _ => {}
        }
    }

    /// Makes view `index` the newest of buffer `store`.
    fn link(&mut self, index: u32, store: u32) {
        let Some(Some(buffer)) = self.buffers.get_mut(store as usize) else { return };
        let older = std::mem::replace(&mut buffer.newest, index + 1);
        self.links[index as usize] = [0, older];
        if older != 0 {
            self.links[older as usize - 1][0] = index + 1;
        }
    }

    /// Takes view `index` out of those of buffer `store`.
    fn unlink(&mut self, index: u32, store: u32) {
        let [newer, older] = self.links[index as usize];
        if older != 0 {
            self.links[older as usize - 1][0] = newer;
        }
        if newer != 0 {
            self.links[newer as usize - 1][1] = older;
        } else if let Some(Some(buffer)) = self.buffers.get_mut(store as usize) {
            buffer.newest = older;
        }
    }

    /// The buffer a view (named by `host`) keeps alive.
    pub(crate) fn trace(&self, host: u32, work: &mut Vec<Val>) {
        if host & TAG_MASK == VIEW_TAG
            && let Some(Some(view)) = self.views.get((host & !TAG_MASK) as usize)
        {
            work.push(view.buffer);
        }
    }

    /// The bytes the buffer named by `host` owns; 0 when it names something else.
    pub(super) fn held_by(&self, host: u32) -> usize {
        if !matches!(host & TAG_MASK, BUFFER_TAG | SHARED_TAG) {
            return 0;
        }
        self.buffers.get((host & !TAG_MASK) as usize).and_then(Option::as_ref).map_or(0, |buffer| buffer.words.len() * size_of::<u64>())
    }

    /// Bytes of the buffers themselves.
    pub(crate) fn held(&self) -> usize {
        self.bytes
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes + self.outside + self.views.len() * (size_of::<View>() + size_of::<[Link; 2]>())
    }
}

/// A canonical numeric string as a number: `"1"`, `"-0"`, `"1.5"`, `"NaN"`, but not
/// `"01"` or `"1.50"`.
fn canonical_number(name: &[u16]) -> Option<f64> {
    if name == [u16::from(b'-'), u16::from(b'0')] {
        return Some(-0.0);
    }
    let n = parse_number(name);
    let mut text = Vec::new();
    number_units(n, &mut text);
    (text == name).then_some(n)
}

impl Heap {
    fn host_of(&self, value: Val) -> Option<u32> {
        let V::Object(index) = value.unpack() else {
            return None;
        };
        self.links.get(self.objects.get(index)?, Kind::Host)
    }

    /// Whether `rec` is a typed array's or a `DataView`'s.
    #[inline(always)]
    pub(super) fn is_view(&self, rec: &ObjectRec) -> bool {
        self.links.get(rec, Kind::Host).is_some_and(|host| host & TAG_MASK == VIEW_TAG)
    }

    fn buffer_index(&self, value: Val) -> Option<u32> {
        let host = self.host_of(value)?;
        matches!(host & TAG_MASK, BUFFER_TAG | SHARED_TAG).then_some(host & !TAG_MASK)
    }

    /// Whether `value` is a `SharedArrayBuffer`.
    pub(crate) fn is_shared_buffer(&self, value: Val) -> bool {
        self.host_of(value).is_some_and(|host| host & TAG_MASK == SHARED_TAG)
    }

    pub(crate) fn view(&self, value: Val) -> Option<View> {
        let host = self.host_of(value)?;
        if host & TAG_MASK != VIEW_TAG {
            return None;
        }
        *self.buffers.views.get((host & !TAG_MASK) as usize)?
    }

    /// The typed array `value` is (not a `DataView`).
    pub(crate) fn typed_array(&self, value: Val) -> Option<(View, ElementKind)> {
        let view = self.view(value)?;
        Some((view, ElementKind::from_code(view.kind)?))
    }

    fn attach_host(&mut self, target: Val, host: u32) -> Result<(), RunError> {
        let V::Object(index) = target.unpack() else {
            return Err(RunError::Fault(Fault::NotObject));
        };
        let rec = self
            .objects
            .get_mut(index)
            .ok_or(Fault::NotObject)?;
        if rec.is_host() {
            return Err(RunError::Fault(Fault::AlreadyInitialized));
        }
        self.links.set(rec, Kind::Host, host);
        Ok(())
    }

    /// Makes `target` an `ArrayBuffer`, or a `SharedArrayBuffer`, of `len` zero bytes.
    pub(crate) fn buffer_new(&mut self, target: Val, len: f64, shared: bool) -> Result<(), RunError> {
        if !(0.0..=MAX_BYTES as f64).contains(&len) {
            return Err(RunError::Thrown {
                kind: crate::api::ErrorKind::RangeError,
                message: "Array buffer allocation failed".into(),
            });
        }
        let len = len as usize;
        self.buffers.allow(len)?;
        let mut words = Vec::new();
        if words.try_reserve_exact(len.div_ceil(8)).is_err() {
            return Err(RunError::Thrown {
                kind: crate::api::ErrorKind::RangeError,
                message: "Array buffer allocation failed".into(),
            });
        }
        words.resize(len.div_ceil(8), 0);
        self.buffer_own(target, words, len, shared)
    }

    /// Makes `target` an `ArrayBuffer`, or a `SharedArrayBuffer`, of the first `len` bytes of
    /// `words`, of which none is unused.
    fn buffer_own(&mut self, target: Val, words: Vec<u64>, len: usize, shared: bool) -> Result<(), RunError> {
        self.buffers.bytes += words.len() * 8;
        self.allocated += words.len() * 8;
        let buffer = Buffer { words, len, refs: 1, ..Buffer::default() };
        let index = match self.buffers.free_buffers.pop() {
            Some(index) => {
                self.buffers.buffers[index as usize] = Some(buffer);
                index
            }
            None => {
                self.buffers.buffers.push(Some(buffer));
                (self.buffers.buffers.len() - 1) as u32
            }
        };
        self.attach_host(target, if shared { SHARED_TAG } else { BUFFER_TAG } | index)
    }

    /// Resize a resizable `ArrayBuffer`. Length-tracking views follow the new length.
    /// A fixed view that no longer fits is empty until the buffer is large enough again.
    pub(crate) fn buffer_resize(&mut self, value: Val, len: f64) -> Result<(), RunError> {
        if !(0.0..=MAX_BYTES as f64).contains(&len) {
            return Err(RunError::Thrown {
                kind: crate::api::ErrorKind::RangeError,
                message: "Array buffer allocation failed".into(),
            });
        }
        let Some(index) = self.buffer_index(value) else {
            return Err(RunError::Fault(Fault::NotArrayBuffer));
        };
        let len = len as usize;
        self.buffers.allow(len)?;
        let words_len = len.div_ceil(8);
        {
            let Some(Some(buffer)) = self.buffers.buffers.get_mut(index as usize) else {
                return Err(RunError::Fault(Fault::NotArrayBuffer));
            };
            if buffer.detached {
                return Err(RunError::Thrown {
                    kind: crate::api::ErrorKind::TypeError,
                    message: "Cannot resize a detached ArrayBuffer".into(),
                });
            }
            // Its owner sizes it ([Heap::buffer_place]).
            if buffer.region.is_some() {
                return Err(RunError::Thrown {
                    kind: crate::api::ErrorKind::RangeError,
                    message: "ArrayBuffer.prototype.resize: Invalid length parameter".into(),
                });
            }
            let old_words = buffer.words.len();
            if words_len > old_words {
                if buffer.words.try_reserve_exact(words_len - old_words).is_err() {
                    return Err(RunError::Thrown {
                        kind: crate::api::ErrorKind::RangeError,
                        message: "Array buffer allocation failed".into(),
                    });
                }
                buffer.words.resize(words_len, 0);
                let added = (words_len - old_words) * 8;
                self.buffers.bytes += added;
                self.allocated += added;
            } else if words_len < old_words {
                buffer.words.truncate(words_len);
                buffer.words.shrink_to_fit();
                let freed = (old_words - words_len) * 8;
                self.buffers.bytes = self.buffers.bytes.saturating_sub(freed);
            }
            // The last word may still hold bytes that an earlier shrink cut off.
            let old = buffer.len;
            buffer.len = len;
            if len > old {
                buffer.bytes_mut()[old..].fill(0);
            }
        }
        self.views_fit(index, len);
        Ok(())
    }

    /// Runs `f` on each view of buffer `index`.
    fn views_of(&mut self, index: u32, mut f: impl FnMut(&mut View)) {
        let Some(Some(buffer)) = self.buffers.buffers.get(index as usize) else { return };
        let mut at = buffer.newest;
        while at != 0 {
            let place = at as usize - 1;
            if let Some(view) = &mut self.buffers.views[place] {
                f(view);
            }
            self.buffers.locate(place);
            at = self.buffers.links[place][1];
        }
    }

    /// The views of buffer `index`, which now has `len` bytes, get the length that fits.
    fn views_fit(&mut self, index: u32, len: usize) {
        self.views_of(index, |view| {
            let size = ElementKind::from_code(view.kind).map_or(1, ElementKind::size);
            let room = len.checked_sub(view.offset as usize).map(|bytes| bytes / size);
            view.length = match (view.tracks, room) {
                (false, Some(room)) if view.made as usize <= room => view.made,
                (true, Some(room)) => room as u32,
                _ => 0,
            };
        });
    }

    /// Puts `ArrayBuffer` `value` on `region` in place of the bytes it has; its views follow.
    pub(crate) fn buffer_place(&mut self, value: Val, region: Region) -> Result<(), RunError> {
        let index = self.buffer_index(value).ok_or(Fault::NotArrayBuffer)?;
        let len = region.len();
        // A view counts in 32 bits.
        if u32::try_from(len).is_err() {
            return Err(RunError::Thrown {
                kind: crate::api::ErrorKind::RangeError,
                message: "Array buffer allocation failed".into(),
            });
        }
        let buffer = self.buffers.buffers.get_mut(index as usize).and_then(Option::as_mut).ok_or(Fault::NotArrayBuffer)?;
        let freed = std::mem::take(&mut buffer.words).len() * 8;
        buffer.region = Some(region);
        buffer.len = len;
        self.buffers.bytes = self.buffers.bytes.saturating_sub(freed);
        self.views_fit(index, len);
        Ok(())
    }

    /// Says that the region `value` was placed on is an addon's memory, which goes when
    /// the buffer does.
    pub(crate) fn buffer_outside(&mut self, value: Val) {
        let shared = self.is_shared_buffer(value);
        let buffer = self.buffer_index(value).and_then(|index| self.buffers.buffers.get_mut(index as usize)?.as_mut());
        if let Some(buffer) = buffer {
            buffer.outside = buffer.len;
            buffer.moves = if shared { Moves::Anywhere } else { Moves::Here };
            self.buffers.outside += buffer.len;
            self.allocated += buffer.len;
        }
    }

    /// Detach `ArrayBuffer` `value`: its length becomes 0 and every view of it is empty.
    /// `structuredClone`'s transfer list does this after the copy is made. Not a buffer: nothing.
    pub(crate) fn buffer_detach(&mut self, value: Val) {
        let Some(index) = self.buffer_index(value) else {
            return;
        };
        let freed = match self.buffers.buffers.get_mut(index as usize) {
            Some(Some(buffer)) => {
                let words = buffer.words.len() * 8;
                buffer.words.clear();
                buffer.region = None;
                self.buffers.outside -= std::mem::take(&mut buffer.outside);
                buffer.len = 0;
                buffer.detached = true;
                words
            }
            _ => 0,
        };
        self.buffers.bytes = self.buffers.bytes.saturating_sub(freed);
        self.views_of(index, |view| view.length = 0);
    }

    /// Makes `target` name the same bytes as `source`. `structuredClone` of a
    /// `SharedArrayBuffer` shares memory this way. Both must already be buffers.
    pub(crate) fn buffer_share(&mut self, source: Val, target: Val) -> Result<(), RunError> {
        let source_index = self.buffer_index(source).ok_or(Fault::NotArrayBuffer)?;
        let target_index = self.buffer_index(target).ok_or(Fault::NotArrayBuffer)?;
        if source_index == target_index {
            return Ok(());
        }
        {
            let Some(Some(buffer)) = self.buffers.buffers.get_mut(source_index as usize) else {
                return Err(RunError::Fault(Fault::NotArrayBuffer));
            };
            buffer.refs = buffer.refs.saturating_add(1);
        }
        let mut at = self.buffers.buffers.get(target_index as usize).and_then(Option::as_ref).map_or(0, |buffer| buffer.newest);
        while at != 0 {
            let index = at - 1;
            at = self.buffers.links[index as usize][1];
            if let Some(view) = &mut self.buffers.views[index as usize]
                && view.buffer == target
            {
                view.store = source_index;
                self.buffers.unlink(index, target_index);
                self.buffers.link(index, source_index);
                self.buffers.locate(index as usize);
            }
        }
        self.buffers.release(BUFFER_TAG | target_index);
        let V::Object(object) = target.unpack() else {
            return Err(RunError::Fault(Fault::NotObject));
        };
        let rec = self.objects.get_mut(object).ok_or(Fault::NotObject)?;
        let host = self.links.get(rec, Kind::Host).ok_or(Fault::NotArrayBuffer)?;
        self.links.set(rec, Kind::Host, host & TAG_MASK | source_index);
        Ok(())
    }

    /// The [SharedBytes] that buffer `value` is on, if it is shared with another process.
    pub(crate) fn buffer_shared(&self, value: Val) -> Option<Arc<SharedBytes>> {
        let index = self.buffer_index(value)?;
        self.buffers.buffers.get(index as usize)?.as_ref()?.region.as_ref()?.owner()
    }

    /// Whether the bytes of buffer `value` are the heap's own.
    pub(crate) fn buffer_owned(&self, value: Val) -> bool {
        let buffer = self.buffer_index(value).and_then(|index| self.buffers.buffers.get(index as usize)?.as_ref());
        buffer.is_some_and(|buffer| buffer.region.is_none())
    }

    /// `Atomics.add` and the like (an [Update] by its number) on element `index` of typed
    /// array `array`: the element before. Undefined, with nothing done, unless the array has
    /// integers and the element, and the values it takes are whole numbers or BigInts.
    pub(crate) fn atomics_update(&mut self, array: Val, how: f64, index: Val, values: [Val; 2]) -> Val {
        const HOW: [(Update, usize); 9] = [
            (Update::Add, 1),
            (Update::And, 1),
            (Update::Exchange, 1),
            (Update::Load, 0),
            (Update::Or, 1),
            (Update::Store, 1),
            (Update::Sub, 1),
            (Update::Xor, 1),
            (Update::CompareExchange, 2),
        ];
        let plain = || {
            let (view, kind) = self.typed_array(array)?;
            if matches!(kind.code(), 2 | 7..=9) {
                return None;
            }
            let index = index.as_num().filter(|index| index.trunc() == *index && *index >= 0.0)?;
            let (how, takes) = *HOW.get(how as usize)?;
            let mut bits = [0; 2];
            for (bits, value) in bits.iter_mut().zip(&values[..takes]) {
                let elem = if kind.is_bigint() {
                    Elem::Word(self.bigint_word(*value)?)
                } else {
                    let whole = |n: &f64| n.trunc() == *n && !(*n == 0.0 && n.is_sign_negative());
                    Elem::Num(value.as_num().filter(whole)?)
                };
                *bits = kind.bits(elem);
            }
            Some((view, kind, index as usize, how, bits))
        };
        let Some((view, kind, index, how, bits)) = plain() else { return Val::UNDEFINED };
        let size = kind.size();
        let bytes = self.view_bytes_mut(&view).chunks_exact_mut(size).nth(index);
        let Some(before) = bytes.and_then(|bytes| atomics(bytes, how, bits[0], bits[1])) else {
            return Val::UNDEFINED;
        };
        if how == Update::Store {
            return values[0];
        }
        if kind.is_bigint() {
            return self.word_value(kind, before);
        }
        Val::num(kind.decode(&before.to_le_bytes()[..size], Some(true)))
    }

    /// Joins the queue of those that wait at element `index` of typed array `array`, on
    /// `shared`: `None` when the element is not `value`.
    pub(crate) fn atomics_enqueue(
        &mut self,
        pool: Pool<'_>,
        shared: &SharedBytes,
        array: Val,
        index: f64,
        value: Val,
    ) -> Result<Option<Ticket>, RunError> {
        let (view, kind) = self.typed_array(array).ok_or(Fault::NotArrayBuffer)?;
        let want = kind.bits(self.element_of(pool, kind, value)?);
        let place = index as usize * kind.size();
        let bytes = self.view_bytes_mut(&view).get_mut(place..place + kind.size()).ok_or(Fault::NotArrayBuffer)?;
        let equal = || atomics(bytes, Update::Load, 0, 0) == Some(want);
        shared.enqueue(view.offset as usize + place, equal).map_err(|error| RunError::Thrown {
            kind: crate::api::ErrorKind::RangeError,
            message: error.to_string(),
        })
    }

    /// `Atomics.wait` for `ms`: 0 when it was woken, 1 when the element is not `value`, 2
    /// when the time was up. The prelude looked at the element first.
    ///
    /// It sleeps for [WAIT_SLICE] at most, and then gives [Fault::StillWaits]: the same call again
    /// goes on with the wait, or [Heap::stop_waiting] ends it.
    pub(crate) fn atomics_wait(&mut self, pool: Pool<'_>, array: Val, index: f64, value: Val, ms: f64) -> Result<f64, RunError> {
        let (view, _) = self.typed_array(array).ok_or(Fault::NotArrayBuffer)?;
        if cfg!(target_family = "wasm") {
            // As on a browser's main thread, which must not block either.
            return Err(RunError::Thrown {
                kind: crate::api::ErrorKind::TypeError,
                message: "Atomics.wait cannot be called in this context".into(),
            });
        }
        let waiting = match self.waiting.take() {
            Some(waiting) => waiting,
            None => {
                let timeout = Duration::try_from_secs_f64(ms / 1000.0).ok();
                let place = match self.buffer_shared(view.buffer) {
                    Some(shared) => match self.atomics_enqueue(pool, &shared, array, index, value)? {
                        Some(ticket) => Some((shared, ticket)),
                        None => return Ok(1.0),
                    },
                    // No other thread has it: nothing wakes this one, nor changes the element.
                    None => None,
                };
                Waiting { place, end: timeout.and_then(|timeout| Instant::now().checked_add(timeout)) }
            }
        };
        let slice = Instant::now() + WAIT_SLICE;
        let until = waiting.end.map_or(slice, |end| end.min(slice));
        let woken = match &waiting.place {
            Some((shared, ticket)) => shared.doze(ticket, Some(until)),
            None => {
                std::thread::sleep(until.saturating_duration_since(Instant::now()));
                false
            }
        };
        if !woken && waiting.end.is_none_or(|end| Instant::now() < end) {
            self.waiting = Some(waiting);
            return Err(Fault::StillWaits.into());
        }
        let picked = waiting.place.is_some_and(|(shared, ticket)| shared.leave(ticket));
        Ok(if picked { 0.0 } else { 2.0 })
    }

    /// Ends the `Atomics.wait` that was under way.
    pub(crate) fn stop_waiting(&mut self) {
        if let Some(Waiting { place: Some((shared, ticket)), .. }) = self.waiting.take() {
            shared.leave(ticket);
        }
    }

    /// `Atomics.notify`: how many it woke.
    pub(crate) fn atomics_notify(&mut self, array: Val, index: f64, count: f64) -> f64 {
        let Some((view, kind)) = self.typed_array(array) else { return 0.0 };
        let Some(shared) = self.buffer_shared(view.buffer) else { return 0.0 };
        shared.notify(view.offset as usize + index as usize * kind.size(), count as usize) as f64
    }

    /// Whether view `value` follows its buffer's length.
    pub(crate) fn view_tracks(&self, value: Val) -> bool {
        self.view(value).is_some_and(|view| view.tracks)
    }

    /// The program sees the buffer of view `value`.
    pub(crate) fn view_show(&mut self, value: Val) {
        if let Some(host) = self.host_of(value)
            && host & TAG_MASK == VIEW_TAG
            && let Some(Some(view)) = self.buffers.views.get_mut((host & !TAG_MASK) as usize)
        {
            view.shown = true;
        }
    }

    /// V8's `ArrayBufferView::HasBuffer`: a view of at most 64 bytes with storage of its own
    /// has no buffer until the program sees it.
    pub(crate) fn view_has_buffer(&self, value: Val) -> bool {
        self.view(value).is_some_and(|view| {
            view.shown || view.length as usize * ElementKind::from_code(view.kind).map_or(1, ElementKind::size) > 64
        })
    }

    /// The byte length of `ArrayBuffer` `value`.
    pub(crate) fn buffer_len(&self, value: Val) -> Option<usize> {
        let index = self.buffer_index(value)?;
        Some(self.buffers.buffers.get(index as usize)?.as_ref()?.len)
    }

    /// Whether `ArrayBuffer` `value` has been detached.
    pub(crate) fn buffer_detached(&self, value: Val) -> Option<bool> {
        let index = self.buffer_index(value)?;
        Some(self.buffers.buffers.get(index as usize)?.as_ref()?.detached)
    }

    /// Marks `ArrayBuffer` `value` so a program cannot detach it. Not a buffer: nothing.
    pub(crate) fn buffer_pin(&mut self, value: Val) {
        let Some(index) = self.buffer_index(value) else {
            return;
        };
        if let Some(Some(buffer)) = self.buffers.buffers.get_mut(index as usize) {
            buffer.moves = Moves::Nowhere;
        }
    }

    /// Where a program may move `ArrayBuffer` `value`.
    pub(crate) fn buffer_moves(&self, value: Val) -> Option<Moves> {
        let index = self.buffer_index(value)?;
        Some(self.buffers.buffers.get(index as usize)?.as_ref()?.moves)
    }

    /// The bytes of `ArrayBuffer` `value`.
    pub(crate) fn buffer_bytes(&self, value: Val) -> Option<&[u8]> {
        let index = self.buffer_index(value)?;
        Some(self.buffers.buffers.get(index as usize)?.as_ref()?.bytes())
    }

    pub(crate) fn buffer_bytes_mut(&mut self, value: Val) -> Option<&mut [u8]> {
        let index = self.buffer_index(value)?;
        Some(
            self.buffers
                .buffers
                .get_mut(index as usize)?
                .as_mut()?
                .bytes_mut(),
        )
    }

    /// Copies `count` bytes from `source` at `from` to `target` at `to` (buffers).
    pub(crate) fn buffer_copy(
        &mut self,
        source: Val,
        from: usize,
        target: Val,
        to: usize,
        count: usize,
    ) -> Result<(), RunError> {
        let bad = || RunError::Fault(Fault::BufferCopyRange);
        let source_index = self.buffer_index(source).ok_or_else(bad)?;
        let target_index = self.buffer_index(target).ok_or_else(bad)?;
        self.buffers.copy([source_index, target_index], from, to, count).ok_or_else(bad)
    }

    /// Moves or copies `source`'s bytes into `target` (`target` already has `new_len`
    /// bytes). Same length moves the words; otherwise the overlapping prefix is copied
    /// and the rest stays zero. Then `source` is detached.
    pub(crate) fn buffer_transfer(&mut self, source: Val, target: Val, new_len: f64) -> Result<(), RunError> {
        let bad = || RunError::Fault(Fault::NotArrayBuffer);
        let source_index = self.buffer_index(source).ok_or_else(bad)?;
        let target_index = self.buffer_index(target).ok_or_else(bad)?;
        if !(0.0..=MAX_BYTES as f64).contains(&new_len) {
            return Err(RunError::Thrown {
                kind: crate::api::ErrorKind::RangeError,
                message: "Array buffer allocation failed".into(),
            });
        }
        let new_len = new_len as usize;
        let old_len = self.buffer_len(source).unwrap_or(0);
        if source_index != target_index && new_len == old_len {
            let moved = {
                let Some(Some(src)) = self.buffers.buffers.get_mut(source_index as usize) else {
                    return Err(bad());
                };
                (std::mem::take(&mut src.words), src.region.take(), std::mem::take(&mut src.outside))
            };
            let Some(Some(dst)) = self.buffers.buffers.get_mut(target_index as usize) else {
                return Err(bad());
            };
            let dropped = dst.words.len() * 8;
            (dst.words, dst.region, dst.outside) = moved;
            dst.len = new_len;
            self.buffers.bytes = self.buffers.bytes.saturating_sub(dropped);
            self.views_of(target_index, |_| {});
        } else if source_index != target_index {
            let count = old_len.min(new_len);
            if count > 0 {
                self.buffer_copy(source, 0, target, 0, count)?;
            }
        }
        self.buffer_detach(source);
        Ok(())
    }

    /// `source.transfer()`: a new `ArrayBuffer` with its bytes, `source` then detached. `None`,
    /// with nothing done, for one that is not to be moved, may be resized, or is no plain buffer.
    pub(crate) fn buffer_move(&mut self, pool: Pool<'_>, source: Val) -> Result<Option<Val>, RunError> {
        if self.buffer_detached(source) != Some(false) || self.is_shared_buffer(source) || self.buffer_moves(source) == Some(Moves::Nowhere) {
            return Ok(None);
        }
        let Some(resizable) = self.intrinsic_weak_store(super::BUFFER_MAX_BYTES, super::WEAK_MAP_STORE)? else {
            return Ok(None);
        };
        if self.collection_has(pool, resizable, source)? {
            return Ok(None);
        }
        let (Some(len), Some(target)) = (self.buffer_len(source), self.host_buffer(0, false)?) else {
            return Ok(None);
        };
        self.buffer_transfer(source, target, len as f64)?;
        Ok(Some(target))
    }

    /// Whether a resize left `view` outside its buffer.
    pub(crate) fn view_out_of_bounds(&self, view: &View) -> bool {
        if self.buffer_detached(view.buffer) == Some(true) {
            return true;
        }
        if view.tracks {
            return self.buffer_len(view.buffer).is_none_or(|len| view.offset as usize > len);
        }
        view.length != view.made
    }

    /// Makes `target` a view of `kind` over `buffer`, checked by the prelude; with `track`,
    /// it follows its buffer's length.
    pub(crate) fn view_make(
        &mut self,
        target: Val,
        kind: u8,
        buffer: Val,
        offset: f64,
        length: f64,
        track: bool,
    ) -> Result<(), RunError> {
        if self.buffer_detached(buffer) == Some(true) {
            return Err(RunError::Thrown {
                kind: crate::api::ErrorKind::TypeError,
                message: "Cannot perform Construct on a detached ArrayBuffer".into(),
            });
        }
        self.view_place(target, kind, buffer, offset, length, track)
    }

    /// [Self::view_make], on a detached buffer too, as only a host does.
    fn view_place(&mut self, target: Val, kind: u8, buffer: Val, offset: f64, length: f64, track: bool) -> Result<(), RunError> {
        let size = ElementKind::from_code(kind).map_or(1, ElementKind::size);
        let total = self.buffer_len(buffer).ok_or(Fault::NotArrayBuffer)?;
        if offset < 0.0 || length < 0.0 || offset as usize + length as usize * size > total {
            return Err(RunError::Fault(Fault::ViewRange));
        }
        let store = self.buffer_index(buffer).ok_or(Fault::NotArrayBuffer)?;
        let view = View {
            buffer,
            store,
            kind,
            offset: offset as u32,
            length: length as u32,
            made: length as u32,
            tracks: track,
            shown: kind == DATA_VIEW,
        };
        let index = match self.buffers.free_views.pop() {
            Some(index) => {
                self.buffers.views[index as usize] = Some(view);
                index
            }
            None => {
                self.buffers.views.push(Some(view));
                self.buffers.links.push([0; 2]);
                (self.buffers.views.len() - 1) as u32
            }
        };
        self.buffers.link(index, store);
        self.buffers.locate(index as usize);
        self.allocated += size_of::<View>();
        self.attach_host(target, VIEW_TAG | index)
    }

    /// The bytes view `view` covers.
    pub(crate) fn view_bytes(&self, view: &View) -> &[u8] {
        let size = ElementKind::from_code(view.kind).map_or(1, ElementKind::size);
        let start = view.offset as usize;
        let end = start + view.length as usize * size;
        // The view names its buffer's store: no looking it up again for each element.
        self.buffers
            .buffers
            .get(view.store as usize)
            .and_then(Option::as_ref)
            .and_then(|buffer| buffer.bytes().get(start..end))
            .unwrap_or(&[])
    }

    pub(crate) fn view_bytes_mut(&mut self, view: &View) -> &mut [u8] {
        let size = ElementKind::from_code(view.kind).map_or(1, ElementKind::size);
        let start = view.offset as usize;
        let end = start + view.length as usize * size;
        self.buffers
            .buffers
            .get_mut(view.store as usize)
            .and_then(Option::as_mut)
            .and_then(|buffer| buffer.bytes_mut().get_mut(start..end))
            .unwrap_or(&mut [])
    }

    /// Prototype `at` of [super::TYPED_PROTOS]: 0 for `ArrayBuffer`, then by kind.
    pub(super) fn typed_proto(&self, at: u8) -> Option<Val> {
        let protos = self.intrinsics[super::TYPED_PROTOS];
        self.element(protos, Val::num(f64::from(at)))
            .filter(|proto| matches!(proto.unpack(), V::Object(_)))
    }

    /// A new `ArrayBuffer`, or `SharedArrayBuffer`, of `len` zero bytes, for the host;
    /// `None` before the prelude has registered the classes.
    pub(crate) fn host_buffer(&mut self, len: usize, shared: bool) -> Result<Option<Val>, RunError> {
        let Some(proto) = self.typed_proto(if shared { SHARED_PROTO } else { BUFFER_PROTO }) else {
            return Ok(None);
        };
        let buffer = self.new_object_proto(proto)?;
        self.buffer_new(buffer, len as f64, shared)?;
        Ok(Some(buffer))
    }

    /// `host_buffer` of the first `len` bytes of `words`.
    pub(super) fn host_buffer_of(&mut self, words: Vec<u64>, len: usize) -> Result<Option<Val>, RunError> {
        let Some(proto) = self.typed_proto(BUFFER_PROTO) else {
            return Ok(None);
        };
        self.buffers.allow(len)?;
        let buffer = self.new_object_proto(proto)?;
        self.buffer_own(buffer, words, len, false)?;
        Ok(Some(buffer))
    }

    /// Takes the bytes of `ArrayBuffer` `value` out of the heap, to be read while it changes.
    /// Nothing may use the buffer until [Heap::give_back].
    pub(super) fn lend(&mut self, value: Val) -> Lent {
        let buffer = self.buffer_index(value).and_then(|index| self.buffers.buffers.get_mut(index as usize)?.as_mut());
        Lent(buffer.map_or_else(Buffer::default, |buffer| Buffer {
            words: std::mem::take(&mut buffer.words),
            region: buffer.region.take(),
            len: buffer.len,
            ..Buffer::default()
        }))
    }

    pub(super) fn give_back(&mut self, value: Val, lent: Lent) {
        if let Some(buffer) = self.buffer_index(value).and_then(|index| self.buffers.buffers.get_mut(index as usize)?.as_mut()) {
            (buffer.words, buffer.region) = (lent.0.words, lent.0.region);
        }
    }

    /// A new typed array of `kind`, or `DataView`, of `length` elements at `offset` in
    /// `buffer`, for the host. It inherits from `proto`, or as its class says.
    pub(crate) fn host_view(
        &mut self,
        kind: Option<ElementKind>,
        buffer: Val,
        offset: usize,
        length: usize,
        proto: Option<Val>,
    ) -> Result<Option<Val>, RunError> {
        let Some(proto) = proto.or_else(|| self.typed_proto(kind.map_or(DATA_VIEW_PROTO, ElementKind::code))) else {
            return Ok(None);
        };
        let view = self.new_object_proto(proto)?;
        self.view_place(view, kind.map_or(DATA_VIEW, ElementKind::code), buffer, offset as f64, length as f64, false)?;
        Ok(Some(view))
    }

    /// [Heap::array_pass] over a typed array that [Heap::typed_reads_by_index] answered for. The
    /// end of one with no elements, which may be detached, is the slow way's.
    pub(crate) fn typed_pass(&self, target: Val, key: Val) -> Result<Option<(Val, Val)>, ()> {
        let i = key.as_num().filter(|&i| i >= 0.0 && i < f64::from(i32::MAX) && i.fract() == 0.0).ok_or(())? as u32;
        match self.typed_get(target, i).ok_or(())? {
            Some(value) => Ok(Some((value, Val::int(i as i32 + 1)))),
            None if self.typed_array(target).is_some_and(|(view, _)| view.length > 0) => Ok(None),
            None => Err(()),
        }
    }

    /// The length of typed array `value`, when its `length` is the built-in getter's.
    pub(crate) fn plain_typed_length(&mut self, value: Val) -> Option<u32> {
        let (view, _) = self.typed_array(value)?;
        self.has_plain_getter(value, crate::value::LENGTH, super::direct::Direct::TypedLength).then_some(view.length)
    }

    /// The property `atom` that object `value` has or inherits: its flags and what its slot holds.
    /// Nothing of the program's runs; `None` also where that takes a proxy's trap.
    fn found_on(&mut self, value: Val, atom: u32) -> Option<(u8, Val)> {
        let V::Object(mut holder) = value.unpack() else {
            return None;
        };
        while holder != crate::shape::NO_PROTO {
            let rec = self.objects.get(holder).copied()?;
            if rec.is_proxy() {
                return None;
            }
            if let Some((slot, flags)) = self.shapes.property(rec.shape, atom) {
                if flags & crate::shape::EXPORT != 0 {
                    return None;
                }
                return Some((flags, self.slots.data[(rec.start + slot) as usize]));
            }
            holder = self.shapes.proto(rec.shape);
        }
        None
    }

    /// Whether the method of `view` that `like` is named for is the built-in.
    pub(crate) fn has_plain_method(&mut self, view: Val, like: usize) -> bool {
        let gets = crate::value::DATA_KINDS.iter().map(|&kind| crate::tier::Like::Get(kind));
        let sets = crate::value::DATA_KINDS.iter().map(|&kind| crate::tier::Like::Set(kind));
        let Some(at) = gets.chain(sets).position(|of| of.code() == like) else { return false };
        let Some((flags, method)) = self.found_on(view, crate::value::DATA_GETS + at as u32) else { return false };
        let func = match method.unpack() {
            V::Fn(func) => Some(func),
            V::Closure(index) => self.closure(index).map(|rec| rec.func),
            _ => None,
        };
        let found = func.and_then(|func| self.direct(func)).and_then(|entry| super::targets::like_of(entry.direct));
        flags & crate::shape::ACCESSOR == 0 && found.is_some_and(|found| found.code() == like)
    }

    /// Whether the property `atom` of object `value` is the accessor whose getter the VM does
    /// itself as `direct`.
    fn has_plain_getter(&mut self, value: Val, atom: u32, direct: super::direct::Direct) -> bool {
        let Some((flags, found)) = self.found_on(value, atom) else { return false };
        if flags & crate::shape::ACCESSOR == 0 {
            return false;
        }
        let V::Array(pair) = found.unpack() else {
            return false;
        };
        let func = match self.elements(pair).first().map(|getter| getter.unpack()) {
            Some(V::Fn(func)) => func,
            Some(V::Closure(index)) => match self.closure(index) {
                Some(rec) => rec.func,
                None => return false,
            },
            _ => return false,
        };
        self.direct(func).is_some_and(|entry| entry.direct == direct)
    }

    /// Element `i` of typed array `value`, if it is one and `i` is in range. `None` too
    /// for a BigInt element too big for a value, which needs [Heap::typed_read].
    #[inline]
    pub(crate) fn typed_get(&self, value: Val, i: u32) -> Option<Option<Val>> {
        let (view, kind) = self.typed_array(value)?;
        if i >= view.length {
            return Some(None);
        }
        let size = kind.size();
        let at = i as usize * size;
        let bytes = self.view_bytes(&view).get(at..at + size)?;
        if kind.is_bigint() {
            let n = word_integer(kind, ElementKind::word(bytes, None));
            let small = i64::try_from(n).ok().filter(|n| (SMALL_MIN..=SMALL_MAX).contains(n))?;
            return Some(Some(Val::small_bigint(small)));
        }
        Some(Some(Val::num(kind.decode(bytes, None))))
    }

    /// A 64-bit BigInt element as a value.
    fn word_value(&mut self, kind: ElementKind, word: u64) -> Val {
        self.bigint_wide(word_integer(kind, word).into())
    }

    /// Converts primitive `value` for an element of `kind`: ToNumber, or for the BigInt
    /// kinds ToBigInt, which refuses numbers. (Strings go to the prelude, which throws
    /// the `SyntaxError` for one that is no BigInt.)
    pub(crate) fn element_of(&mut self, pool: Pool<'_>, kind: ElementKind, value: Val) -> Result<Elem, RunError> {
        if !kind.is_bigint() {
            return Ok(Elem::Num(to_number(pool, self, value)?));
        }
        if let Some(word) = self.bigint_word(value) {
            return Ok(Elem::Word(word));
        }
        match self.bigint_from(pool, value, false) {
            Some(n) => Ok(Elem::Word(self.bigint_word(n).unwrap_or(0))),
            None => Err(self.not_bigint(pool, value)),
        }
    }

    /// `value[i] = given` on a typed array of numbers; `None`, with nothing done, when
    /// `given` needs converting or `value` holds BigInts.
    #[inline]
    pub(crate) fn typed_put_num(&mut self, value: Val, i: u32, given: Val) -> Option<()> {
        let n = given.as_num()?;
        let (view, kind) = self.typed_array(value).filter(|(_, kind)| !kind.is_bigint())?;
        self.put_element(view, kind, i, Elem::Num(n));
        Some(())
    }

    /// Writes element `i` of typed array `value` (nothing out of range): false if
    /// `value` is not a typed array.
    pub(crate) fn typed_put(&mut self, value: Val, i: f64, elem: Elem) -> bool {
        let Some((view, kind)) = self.typed_array(value) else {
            return false;
        };
        if i.fract() == 0.0
            && !(i == 0.0 && i.is_sign_negative())
            && i >= 0.0
            && i < f64::from(view.length)
        {
            self.put_element(view, kind, i as u32, elem);
        }
        true
    }

    /// Writes element `i` of `view`, nothing out of its range.
    #[inline(always)]
    fn put_element(&mut self, view: View, kind: ElementKind, i: u32, elem: Elem) {
        let size = kind.size();
        let at = i as usize * size;
        if let Some(bytes) = self.view_bytes_mut(&view).get_mut(at..at + size) {
            kind.store(elem, bytes, None);
        }
    }

    /// For a typed array, what property name `atom` is as a canonical number, which no
    /// prototype answers; `None` for anything else.
    pub(crate) fn typed_index(&self, pool: Pool<'_>, target: Val, atom: u32) -> Option<f64> {
        self.typed_array(target)?;
        if self.atom_symbol(atom).is_some() {
            return None;
        }
        canonical_number(self.atoms.name(pool, atom))
    }

    /// Element `n` (a canonical number) of typed array `target`: `undefined` when it
    /// is not a valid index.
    pub(crate) fn typed_read(&mut self, target: Val, n: f64) -> Val {
        if !self.typed_has(target, n) {
            return Val::UNDEFINED;
        }
        if let Some(Some(value)) = self.typed_get(target, n as u32) {
            return value;
        }
        // A BigInt too big for a value.
        let Some((view, kind)) = self.typed_array(target) else {
            return Val::UNDEFINED;
        };
        let at = n as usize * kind.size();
        let word = ElementKind::word(&self.view_bytes(&view)[at..at + 8], None);
        self.word_value(kind, word)
    }

    /// Whether `n` (a canonical number) is an element of typed array `target`.
    pub(crate) fn typed_has(&self, target: Val, n: f64) -> bool {
        n.fract() == 0.0
            && n >= 0.0
            && !(n == 0.0 && n.is_sign_negative())
            && self.typed_array(target).is_some_and(|(view, _)| n < f64::from(view.length))
    }

    /// `target[n] = value` on a typed array: the number written, or for an object, the
    /// prelude's call that converts it (in `pending`).
    pub(crate) fn typed_write(
        &mut self,
        pool: Pool<'_>,
        target: Val,
        n: f64,
        value: Val,
    ) -> Result<(), RunError> {
        let bigints = self.typed_array(target).is_some_and(|(_, kind)| kind.is_bigint());
        if matches!(value.unpack(), V::Object(_) | V::Fn(_) | V::Closure(_)) || (bigints && matches!(value.unpack(), V::Str(_))) {
            let function = self.intrinsics[super::TYPED_SET];
            let pair = self.new_array([Val::num(n), value].into_iter())?;
            self.pending = Some(super::Pending::setter(function, target, pair));
            return Err(RunError::Fault(Fault::AccessorCall));
        }
        let Some((_, kind)) = self.typed_array(target) else {
            return Ok(());
        };
        let elem = self.element_of(pool, kind, value)?;
        self.typed_put(target, n, elem);
        Ok(())
    }

    /// The names of a typed array's elements, for `Object.keys` and the rest.
    pub(crate) fn typed_names(&mut self, target: Val, keys: &mut Vec<Val>) -> Result<(), RunError> {
        let Some((view, _)) = self.typed_array(target) else {
            return Ok(());
        };
        for i in 0..view.length {
            let mut name = Vec::new();
            number_units(f64::from(i), &mut name);
            keys.push(self.alloc_str(&name)?);
        }
        Ok(())
    }

    /// `DataView` get: the `kind` element at byte `offset` of view `value`.
    pub(crate) fn data_view_get(
        &mut self,
        value: Val,
        kind: u8,
        offset: f64,
        little: bool,
    ) -> Result<Val, RunError> {
        let (view, kind, at) = self.data_place(value, kind, offset)?;
        let bytes = &self.view_bytes(&view)[at..at + kind.size()];
        if kind.is_bigint() {
            let word = ElementKind::word(bytes, Some(little));
            return Ok(self.word_value(kind, word));
        }
        Ok(Val::num(kind.decode(bytes, Some(little))))
    }

    /// Direct `DataView.prototype.get*` when receiver, offset, bounds and buffer state are
    /// plain. `None`, with nothing done, when only the prelude can tell or throw.
    pub(crate) fn direct_data_view_get(
        &mut self,
        target: Val,
        kind: u8,
        offset: Val,
        little: Val,
    ) -> Option<Val> {
        let view = self.view(target).filter(|v| v.kind == DATA_VIEW)?;
        let element = ElementKind::from_code(kind)?;
        let at = data_view_offset(offset)?;
        let little = little.truthy();
        if self.view_out_of_bounds(&view) {
            return None;
        }
        let size = element.size();
        let end = at.checked_add(size)?;
        if end > view.length as usize {
            return None;
        }
        let bytes = self.view_bytes(&view).get(at..end)?;
        if element.is_bigint() {
            let word = ElementKind::word(bytes, Some(little));
            return Some(self.word_value(element, word));
        }
        Some(Val::num(element.decode(bytes, Some(little))))
    }

    /// Direct `DataView.prototype.set*` when receiver, offset, value, bounds and buffer
    /// state are plain. `None`, with nothing done, when only the prelude can tell or throw.
    pub(crate) fn direct_data_view_set(
        &mut self,
        target: Val,
        kind: u8,
        offset: Val,
        value: Val,
        little: Val,
    ) -> Option<Val> {
        let view = self.view(target).filter(|v| v.kind == DATA_VIEW)?;
        let element = ElementKind::from_code(kind)?;
        let at = data_view_offset(offset)?;
        let elem = if element.is_bigint() {
            match value.unpack() {
                V::BigInt(_) => Elem::Word(self.bigint_word(value)?),
                V::Bool(b) => Elem::Word(u64::from(b)),
                _ => return None,
            }
        } else {
            match value.unpack() {
                V::Num(n) => Elem::Num(n),
                V::Bool(b) => Elem::Num(if b { 1.0 } else { 0.0 }),
                V::Null => Elem::Num(0.0),
                V::Undefined => Elem::Num(f64::NAN),
                _ => return None,
            }
        };
        let little = little.truthy();
        if self.view_out_of_bounds(&view) {
            return None;
        }
        let size = element.size();
        let end = at.checked_add(size)?;
        if end > view.length as usize {
            return None;
        }
        let bytes = self.view_bytes_mut(&view).get_mut(at..end)?;
        element.store(elem, bytes, Some(little));
        Some(Val::UNDEFINED)
    }

    /// Checks whether all elements of array `src` can be stored into `element` without
    /// running JS or throwing. Returns `Some(all_nums)` on success (`all_nums` is true when
    /// `!element.is_bigint()` and every element is already a number).
    fn array_elements_plain(&self, src: u32, element: ElementKind) -> Option<bool> {
        let src_rec = self.arrays.get(src)?;
        let src_start = src_rec.start as usize;
        let count = src_rec.len as usize;
        let items = &self.slots.data[src_start..src_start + count];
        if element.is_bigint() {
            for &item in items {
                if !matches!(item.unpack(), V::BigInt(_) | V::Bool(_)) {
                    return None;
                }
            }
            return Some(false);
        }
        let mut all_nums = true;
        for &item in items {
            match item.unpack() {
                V::Num(_) => {}
                V::Bool(_) | V::Null | V::Undefined | V::Str(_) => all_nums = false,
                _ => return None,
            }
        }
        Some(all_nums)
    }

    /// Writes `src`'s elements (already verified by `array_elements_plain`) into buffer
    /// `buf_index` starting at `byte_offset`.
    fn write_array_to_buffer(
        &mut self,
        pool: Pool<'_>,
        src: u32,
        buf_index: u32,
        byte_offset: usize,
        element: ElementKind,
        all_nums: bool,
    ) -> Result<(), RunError> {
        let src_rec = self.array(src)?;
        let src_start = src_rec.start as usize;
        let count = src_rec.len as usize;
        let size = element.size();
        if element.is_bigint() {
            for i in 0..count {
                let item = self.slots.data[src_start + i];
                let word = match item.unpack() {
                    V::Bool(b) => u64::from(b),
                    _ => self.bigint_word(item).unwrap_or(0),
                };
                if let Some(Some(buf)) = self.buffers.buffers.get_mut(buf_index as usize) {
                    let at = byte_offset + i * 8;
                    ElementKind::put_word(word, &mut buf.bytes_mut()[at..at + 8], None);
                }
            }
        } else if all_nums {
            if let Some(Some(buf)) = self.buffers.buffers.get_mut(buf_index as usize) {
                let items = &self.slots.data[src_start..src_start + count];
                let bytes = &mut buf.bytes_mut()[byte_offset..byte_offset + count * size];
                for (chunk, &item) in bytes.chunks_exact_mut(size).zip(items) {
                    element.encode(item.as_num().unwrap_or(f64::NAN), chunk, None);
                }
            }
        } else {
            for i in 0..count {
                let item = self.slots.data[src_start + i];
                let n = match item.unpack() {
                    V::Num(n) => n,
                    V::Bool(b) => if b { 1.0 } else { 0.0 },
                    V::Null => 0.0,
                    V::Undefined => f64::NAN,
                    _ => to_number(pool, self, item)?,
                };
                if let Some(Some(buf)) = self.buffers.buffers.get_mut(buf_index as usize) {
                    let at = byte_offset + i * size;
                    element.encode(n, &mut buf.bytes_mut()[at..at + size], None);
                }
            }
        }
        Ok(())
    }

    /// Direct `TypedArray.prototype.set(source, offset)` when `target` is a live typed
    /// array, `offset` is a non-negative integer (or `undefined`/`NaN`), and `source` is
    /// either a live typed array of compatible kind or a packed plain array of plain values.
    pub(crate) fn direct_typed_set(
        &mut self,
        pool: Pool<'_>,
        target: Val,
        source: Val,
        offset: Val,
    ) -> Result<Option<Val>, RunError> {
        let Some((tv, tk)) = self.typed_array(target) else {
            return Ok(None);
        };
        if self.view_out_of_bounds(&tv) {
            return Ok(None);
        }
        let Some(at) = data_view_offset(offset) else {
            return Ok(None);
        };
        if let Some((sv, sk)) = self.typed_array(source) {
            if self.view_out_of_bounds(&sv) || sk.is_bigint() != tk.is_bigint() {
                return Ok(None);
            }
            let count = sv.length as usize;
            if at.checked_add(count).is_none_or(|end| end > tv.length as usize) {
                return Ok(None);
            }
            if count > 0 {
                self.typed_copy(source, 0, target, at as u32, sv.length)?;
            }
            return Ok(Some(Val::UNDEFINED));
        }
        let V::Array(src) = source.unpack() else {
            return Ok(None);
        };
        let src_rec = self.array(src)?;
        if src_rec.flags & (super::HOLEY | super::INDEX_PROPS) != 0 {
            return Ok(None);
        }
        let count = src_rec.len as usize;
        if at.checked_add(count).is_none_or(|end| end > tv.length as usize) {
            return Ok(None);
        }
        let Some(all_nums) = self.array_elements_plain(src, tk) else {
            return Ok(None);
        };
        if count > 0 {
            let byte_offset = tv.offset as usize + at * tk.size();
            self.write_array_to_buffer(pool, src, tv.store, byte_offset, tk, all_nums)?;
        }
        Ok(Some(Val::UNDEFINED))
    }

    /// Relative index `arg` clamped to `0..=len` (`missing` when `arg` is `undefined`).
    /// `None` when converting `arg` could run JS or throw.
    fn typed_relative(&self, pool: Pool<'_>, arg: Val, len: usize, missing: usize) -> Result<Option<usize>, RunError> {
        let n = match arg.unpack() {
            V::Undefined => return Ok(Some(missing)),
            V::Num(n) => n,
            V::Bool(_) | V::Null | V::Str(_) => to_number(pool, self, arg)?,
            _ => return Ok(None),
        };
        let n = if n.is_nan() { 0.0 } else { n.trunc() };
        Ok(Some(if n < 0.0 {
            (len as f64 + n).max(0.0) as usize
        } else {
            n.min(len as f64) as usize
        }))
    }

    /// Whether `TypedArraySpeciesCreate(target, count)` makes a plain typed array of
    /// `kind` without running user code (`constructor` and `Symbol.species` untouched).
    fn plain_typed_species(&self, target: Val, kind: ElementKind) -> bool {
        let Some((ctor_atom, species_atom)) = self.promises.species_atoms() else {
            return false;
        };
        let V::Object(index) = target.unpack() else {
            return false;
        };
        let Some(rec) = self.objects.get(index) else {
            return false;
        };
        if rec.is_proxy() {
            return false;
        }
        let Some(proto) = self.typed_proto(kind.code()) else {
            return false;
        };
        let V::Object(proto_idx) = proto.unpack() else {
            return false;
        };
        if self.shapes.proto(rec.shape) != proto_idx || self.shapes.peek(rec.shape, ctor_atom).is_some() {
            return false;
        }
        let Some(proto_rec) = self.objects.get(proto_idx) else {
            return false;
        };
        if proto_rec.is_proxy() {
            return false;
        }
        let Some((slot, flags)) = self.shapes.peek(proto_rec.shape, ctor_atom) else {
            return false;
        };
        if flags & (crate::shape::ACCESSOR | crate::shape::EXPORT) != 0 {
            return false;
        }
        let ctor = self.slots.data[(proto_rec.start + slot) as usize];
        if !self
            .ctor_func(ctor)
            .and_then(|func| self.direct(func))
            .is_some_and(|entry| entry.direct == super::direct::Direct::NewTyped(kind.code()))
        {
            return false;
        }
        let V::Object(ctor_idx) = ctor.unpack() else {
            return false;
        };
        let Some(ctor_rec) = self.objects.get(ctor_idx) else {
            return false;
        };
        if ctor_rec.is_proxy() || self.shapes.peek(ctor_rec.shape, species_atom).is_some() {
            return false;
        }
        let parent_idx = self.shapes.proto(ctor_rec.shape);
        if parent_idx == crate::shape::NO_PROTO {
            return false;
        }
        let Some(parent_rec) = self.objects.get(parent_idx) else {
            return false;
        };
        if parent_rec.is_proxy() {
            return false;
        }
        let Some((s_slot, s_flags)) = self.shapes.peek(parent_rec.shape, species_atom) else {
            return false;
        };
        if s_flags & crate::shape::ACCESSOR == 0 {
            return false;
        }
        let V::Array(pair) = self.slots.data[(parent_rec.start + s_slot) as usize].unpack() else {
            return false;
        };
        let expected = self.intrinsics[super::TYPED_SPECIES_GETTER];
        expected != Val::UNDEFINED && self.elements(pair).first() == Some(&expected)
    }

    /// Direct `TypedArray.prototype.fill(value, start, end)` when `target` is a live typed
    /// array and `value`, `start` and `end` convert without running JS or throwing.
    pub(crate) fn direct_typed_fill(
        &mut self,
        pool: Pool<'_>,
        target: Val,
        args: &[Val],
    ) -> Result<Option<Val>, RunError> {
        let Some((view, kind)) = self.typed_array(target) else {
            return Ok(None);
        };
        if self.view_out_of_bounds(&view) {
            return Ok(None);
        }
        let arg = |i: usize| args.get(i).copied().unwrap_or(Val::UNDEFINED);
        let value = arg(0);
        // Spec order: convert `value` before `start` and `end`.
        let elem = if kind.is_bigint() {
            match value.unpack() {
                V::BigInt(_) => match self.bigint_word(value) {
                    Some(word) => Elem::Word(word),
                    None => return Ok(None),
                },
                V::Bool(b) => Elem::Word(u64::from(b)),
                _ => return Ok(None),
            }
        } else {
            match value.unpack() {
                V::Num(n) => Elem::Num(n),
                V::Bool(b) => Elem::Num(if b { 1.0 } else { 0.0 }),
                V::Null => Elem::Num(0.0),
                V::Undefined => Elem::Num(f64::NAN),
                V::Str(_) => Elem::Num(to_number(pool, self, value)?),
                _ => return Ok(None),
            }
        };
        let len = view.length as usize;
        let Some(first) = self.typed_relative(pool, arg(1), len, 0)? else {
            return Ok(None);
        };
        let Some(last) = self.typed_relative(pool, arg(2), len, len)? else {
            return Ok(None);
        };
        if first < last {
            let size = kind.size();
            let mut one = [0u8; 8];
            kind.store(elem, &mut one[..size], None);
            let bytes = self.view_bytes_mut(&view);
            if size == 1 {
                bytes[first..last].fill(one[0]);
            } else {
                for chunk in bytes[first * size..last * size].chunks_exact_mut(size) {
                    chunk.copy_from_slice(&one[..size]);
                }
            }
        }
        Ok(Some(target))
    }

    /// Direct `TypedArray.prototype.slice(start, end)` when `target` is a live typed array
    /// with untouched `constructor` and `Symbol.species`, and `start`/`end` are plain.
    pub(crate) fn direct_typed_slice(
        &mut self,
        pool: Pool<'_>,
        target: Val,
        args: &[Val],
    ) -> Result<Option<Val>, RunError> {
        let Some((view, kind)) = self.typed_array(target) else {
            return Ok(None);
        };
        if self.view_out_of_bounds(&view) {
            return Ok(None);
        }
        let arg = |i: usize| args.get(i).copied().unwrap_or(Val::UNDEFINED);
        let len = view.length as usize;
        let Some(first) = self.typed_relative(pool, arg(0), len, 0)? else {
            return Ok(None);
        };
        let Some(last) = self.typed_relative(pool, arg(1), len, len)? else {
            return Ok(None);
        };
        if !self.plain_typed_species(target, kind) {
            return Ok(None);
        }
        let count = last.saturating_sub(first);
        let size = kind.size();
        if count > (1 << 30) / size {
            return Ok(None);
        }
        let bytes_len = count * size;
        let Some(buffer) = self.host_buffer(bytes_len, false)? else {
            return Ok(None);
        };
        let Some(out) = self.host_view(Some(kind), buffer, 0, count, None)? else {
            return Ok(None);
        };
        if let Some(made) = self.buffer_index(buffer) {
            let from = view.offset as usize + first * size;
            self.buffers.copy([view.store, made], from, 0, bytes_len).ok_or(Fault::TypedCopyRange)?;
        }
        Ok(Some(out))
    }

    /// Direct `TypedArray.prototype.subarray(start, end)`, on the same terms.
    pub(crate) fn direct_typed_subarray(&mut self, pool: Pool<'_>, target: Val, args: &[Val]) -> Result<Option<Val>, RunError> {
        let Some((view, kind)) = self.typed_array(target) else {
            return Ok(None);
        };
        // One that follows its buffer's length may give one that does.
        if view.tracks || self.view_out_of_bounds(&view) {
            return Ok(None);
        }
        let arg = |i: usize| args.get(i).copied().unwrap_or(Val::UNDEFINED);
        let len = view.length as usize;
        let Some(first) = self.typed_relative(pool, arg(0), len, 0)? else {
            return Ok(None);
        };
        let Some(last) = self.typed_relative(pool, arg(1), len, len)? else {
            return Ok(None);
        };
        if !self.plain_typed_species(target, kind) {
            return Ok(None);
        }
        let offset = view.offset as usize + first * kind.size();
        self.host_view(Some(kind), view.buffer, offset, last.saturating_sub(first), None)
    }

    /// Constructs typed array `this` of `kind`/`element` from plain array `src` (already
    /// verified to spread plainly). Returns `Ok(false)` with nothing done if any element
    /// requires JS conversion or throws, or if the length exceeds the fast limit.
    pub(crate) fn construct_typed_from_array(
        &mut self,
        pool: Pool<'_>,
        this: Val,
        kind: u8,
        element: ElementKind,
        src: u32,
    ) -> Result<bool, RunError> {
        if self.host_of(this).is_some() {
            return Ok(false);
        }
        let size = element.size();
        let count = self.array(src)?.len as usize;
        if count > (1 << 30) / size {
            return Ok(false);
        }
        let Some(all_nums) = self.array_elements_plain(src, element) else {
            return Ok(false);
        };
        let Some(buffer) = self.host_buffer(count * size, false)? else {
            return Ok(false);
        };
        self.view_make(this, kind, buffer, 0.0, count as f64, false)?;
        if count == 0 {
            return Ok(true);
        }
        if let Some(buf_index) = self.buffer_index(buffer) {
            self.write_array_to_buffer(pool, src, buf_index, 0, element, all_nums)?;
        }
        Ok(true)
    }

    /// Constructs typed array `this` of `kind`/`element` from another typed array `source`.
    /// Returns `Ok(false)` with nothing done on out-of-bounds, BigInt mismatch, or overflow.
    pub(crate) fn construct_typed_from_typed(
        &mut self,
        this: Val,
        kind: u8,
        element: ElementKind,
        source: Val,
    ) -> Result<bool, RunError> {
        if self.host_of(this).is_some() {
            return Ok(false);
        }
        let Some((sv, sk)) = self.typed_array(source) else {
            return Ok(false);
        };
        if self.view_out_of_bounds(&sv) || sk.is_bigint() != element.is_bigint() {
            return Ok(false);
        }
        let size = element.size();
        let count = sv.length as usize;
        if count > (1 << 30) / size {
            return Ok(false);
        }
        let Some(buffer) = self.host_buffer(count * size, false)? else {
            return Ok(false);
        };
        self.view_make(this, kind, buffer, 0.0, f64::from(sv.length), false)?;
        if sv.length > 0 {
            self.typed_copy(source, 0, this, 0, sv.length)?;
        }
        Ok(true)
    }

    /// Copies `count` bytes from `(src_store, src_off)` to `(dst_store, dst_off)` without
    /// allocating; overlapping ranges in the same buffer use `copy_within`.
    fn copy_buffer_bytes(
        &mut self,
        src_store: u32,
        src_off: usize,
        dst_store: u32,
        dst_off: usize,
        count: usize,
    ) {
        if count == 0 {
            return;
        }
        let src_idx = src_store as usize;
        let dst_idx = dst_store as usize;
        if src_idx == dst_idx {
            if let Some(Some(buf)) = self.buffers.buffers.get_mut(src_idx) {
                buf.bytes_mut().copy_within(src_off..src_off + count, dst_off);
            }
        } else if src_idx < dst_idx {
            let (left, right) = self.buffers.buffers.split_at_mut(dst_idx);
            if let (Some(src), Some(dst)) = (left[src_idx].as_ref(), right[0].as_mut()) {
                dst.bytes_mut()[dst_off..dst_off + count]
                    .copy_from_slice(&src.bytes()[src_off..src_off + count]);
            }
        } else {
            let (left, right) = self.buffers.buffers.split_at_mut(src_idx);
            if let (Some(dst), Some(src)) = (left[dst_idx].as_mut(), right[0].as_ref()) {
                dst.bytes_mut()[dst_off..dst_off + count]
                    .copy_from_slice(&src.bytes()[src_off..src_off + count]);
            }
        }
    }

    /// Whether `value.byteLength` resolves to the unpatched `TypedArray.prototype` getter.
    fn has_plain_byte_length(&mut self, pool: Pool<'_>, value: Val) -> bool {
        const BYTE_LENGTH: [u16; 10] = [
            b'b' as u16, b'y' as u16, b't' as u16, b'e' as u16, b'L' as u16,
            b'e' as u16, b'n' as u16, b'g' as u16, b't' as u16, b'h' as u16,
        ];
        let atom = self.atom(pool, &BYTE_LENGTH);
        self.has_plain_getter(value, atom, super::direct::Direct::TypedByteLength)
    }

    /// Reads `Buffer.poolSize >>> 1` when `Buffer.poolSize` is an own plain numeric data
    /// property on `Buffer` (no proxy, no accessor).
    fn buffer_half_pool(&mut self, pool: Pool<'_>) -> Option<usize> {
        const POOL_SIZE: [u16; 8] = [
            b'p' as u16, b'o' as u16, b'o' as u16, b'l' as u16,
            b'S' as u16, b'i' as u16, b'z' as u16, b'e' as u16,
        ];
        let ctor = self.intrinsics[super::BUFFER_CTOR];
        let props = match ctor.unpack() {
            V::Object(index) => index,
            V::Fn(_) | V::Closure(_) => self.function_props(ctor)?,
            _ => return None,
        };
        let rec = self.objects.get(props).copied()?;
        if rec.is_proxy() {
            return None;
        }
        let atom = self.atom(pool, &POOL_SIZE);
        let (slot, flags) = self.shapes.property(rec.shape, atom)?;
        if flags & (crate::shape::ACCESSOR | crate::shape::EXPORT) != 0 {
            return None;
        }
        let n = self.slots.data[(rec.start + slot) as usize].as_num()?;
        Some((crate::native::to_uint32(n) >> 1) as usize)
    }

    /// Creates a `FastBuffer` view over `buffer` at `offset` with `length` bytes.
    fn new_fast_buffer(
        &mut self,
        buffer: Val,
        offset: usize,
        length: usize,
        shown: bool,
    ) -> Result<Option<Val>, RunError> {
        let proto = self.intrinsics[super::FAST_BUFFER_PROTO];
        if !matches!(proto.unpack(), V::Object(_)) {
            return Ok(None);
        }
        let Some(out) = self.host_view(Some(ElementKind::Uint8), buffer, offset, length, Some(proto))? else {
            return Ok(None);
        };
        if shown {
            self.view_show(out);
        }
        if let Some(func) = self.ctor_func(self.intrinsics[super::FAST_BUFFER_CTOR])
            && let V::Object(obj_idx) = out.unpack()
            && let Some(rec) = self.objects.get_mut(obj_idx)
        {
            rec.made_func = func;
        }
        Ok(Some(out))
    }

    /// Direct `Buffer.prototype.equals(otherBuffer)` for two live, non-tracking `Uint8Array`s.
    pub(crate) fn direct_buffer_equals(&self, target: Val, other: Val) -> Option<Val> {
        let (ov, ok) = self.typed_array(other)?;
        if ok != ElementKind::Uint8 {
            return None;
        }
        if target == other {
            return Some(Val::TRUE);
        }
        let (tv, tk) = self.typed_array(target)?;
        if tk != ElementKind::Uint8
            || tv.tracks
            || ov.tracks
            || self.view_out_of_bounds(&tv)
            || self.view_out_of_bounds(&ov)
        {
            return None;
        }
        Some(Val::bool(self.view_bytes(&tv) == self.view_bytes(&ov)))
    }

    /// Direct `Buffer.prototype.copy(target, targetStart, sourceStart, sourceEnd)` for live,
    /// non-tracking `Uint8Array`s with plain `byteLength` and non-negative safe-integer indices.
    pub(crate) fn direct_buffer_copy(
        &mut self,
        pool: Pool<'_>,
        source: Val,
        args: &[Val],
    ) -> Option<Val> {
        let target = args.first().copied().unwrap_or(Val::UNDEFINED);
        let (sv, sk) = self.typed_array(source)?;
        let (tv, tk) = self.typed_array(target)?;
        if sk != ElementKind::Uint8
            || tk != ElementKind::Uint8
            || sv.tracks
            || tv.tracks
            || self.view_out_of_bounds(&sv)
            || self.view_out_of_bounds(&tv)
        {
            return None;
        }
        if !self.has_plain_byte_length(pool, source) || !self.has_plain_byte_length(pool, target) {
            return None;
        }
        let source_len = sv.length as usize;
        let target_len = tv.length as usize;
        let arg = |i: usize| args.get(i).copied().unwrap_or(Val::UNDEFINED);
        let safe_nonneg = |v: Val| -> Option<u64> {
            let n = v.as_num()?;
            (n.is_finite() && n.fract() == 0.0 && (0.0..=9007199254740991.0).contains(&n)).then_some(n as u64)
        };
        let target_start = match arg(1) {
            v if v == Val::UNDEFINED => 0u64,
            v => safe_nonneg(v)?,
        };
        let source_start = match arg(2) {
            v if v == Val::UNDEFINED => 0usize,
            v => {
                let n = safe_nonneg(v)?;
                if n > source_len as u64 {
                    return None;
                }
                n as usize
            }
        };
        let source_end = match arg(3) {
            v if v == Val::UNDEFINED => source_len,
            v => safe_nonneg(v)?.min(source_len as u64) as usize,
        };
        if target_start >= target_len as u64 || source_start >= source_end {
            return Some(Val::int(0));
        }
        let target_start = target_start as usize;
        let nb = (source_end - source_start).min(target_len - target_start);
        self.copy_buffer_bytes(
            sv.store,
            sv.offset as usize + source_start,
            tv.store,
            tv.offset as usize + target_start,
            nb,
        );
        Some(Val::count(nb as u32))
    }

    /// Direct `Buffer.concat(list, totalLength)` for a packed plain array of live,
    /// non-tracking `Uint8Array`s. Shares `buffer.ts`'s `poolState` and declines pool
    /// refills, truncating lengths (`totalLength < sum`), and any unusual input to JS.
    pub(crate) fn direct_buffer_concat(
        &mut self,
        pool: Pool<'_>,
        args: &[Val],
    ) -> Result<Option<Val>, RunError> {
        let list = args.first().copied().unwrap_or(Val::UNDEFINED);
        let V::Array(list_idx) = list.unpack() else {
            return Ok(None);
        };
        let list_rec = self.array(list_idx)?;
        if list_rec.flags & (super::HOLEY | super::INDEX_PROPS) != 0 {
            return Ok(None);
        }
        let count = list_rec.len as usize;
        if count == 0 {
            let Some(buffer) = self.host_buffer(0, false)? else {
                return Ok(None);
            };
            return self.new_fast_buffer(buffer, 0, 0, false);
        }
        let len_arg = args.get(1).copied().unwrap_or(Val::UNDEFINED);
        let explicit_len = if len_arg == Val::UNDEFINED {
            None
        } else {
            let Some(n) = len_arg.as_num() else {
                return Ok(None);
            };
            if !n.is_finite() || n.fract() != 0.0 || !(0.0..=(1u32 << 30) as f64).contains(&n) {
                return Ok(None);
            }
            Some(n as usize)
        };
        let list_start = list_rec.start as usize;
        let mut sum: usize = 0;
        for i in 0..count {
            let item = self.slots.data[list_start + i];
            let Some((v, k)) = self.typed_array(item) else {
                return Ok(None);
            };
            if k != ElementKind::Uint8 || v.tracks || self.view_out_of_bounds(&v) {
                return Ok(None);
            }
            let Some(next) = sum.checked_add(v.length as usize) else {
                return Ok(None);
            };
            if next > (1 << 30) {
                return Ok(None);
            }
            sum = next;
        }
        let total_len = match explicit_len {
            Some(len) => {
                // Truncating concat invokes `TypedArrayPrototypeSubarray` (reads Symbol.species).
                if len < sum {
                    return Ok(None);
                }
                len
            }
            None => sum,
        };
        if total_len == 0 {
            let Some(buffer) = self.host_buffer(0, false)? else {
                return Ok(None);
            };
            return self.new_fast_buffer(buffer, 0, 0, false);
        }
        let Some(half_pool) = self.buffer_half_pool(pool) else {
            return Ok(None);
        };
        let (dst_store, dst_base, out) = if total_len < half_pool {
            let V::Array(pool_idx) = self.intrinsics[super::BUFFER_POOL_STATE].unpack() else {
                return Ok(None);
            };
            let pool_rec = self.array(pool_idx)?;
            if pool_rec.len < 4 {
                return Ok(None);
            }
            let p_start = pool_rec.start as usize;
            let nonneg = |v: Val| v.as_num().filter(|&n| (0.0..=MAX_BYTES as f64).contains(&n)).map(|n| n as usize);
            let alloc_pool = self.slots.data[p_start];
            let (Some(pool_size), Some(pool_base), Some(pool_offset)) = (
                nonneg(self.slots.data[p_start + 1]),
                nonneg(self.slots.data[p_start + 2]),
                nonneg(self.slots.data[p_start + 3]),
            ) else {
                return Ok(None);
            };
            if pool_offset > pool_size || total_len > pool_size - pool_offset {
                return Ok(None);
            }
            let Some(store) = self.buffer_index(alloc_pool) else {
                return Ok(None);
            };
            if self.buffer_detached(alloc_pool) != Some(false) {
                return Ok(None);
            }
            let offset = pool_base + pool_offset;
            if self.buffer_len(alloc_pool).is_none_or(|len| offset + total_len > len) {
                return Ok(None);
            }
            let Some(out) = self.new_fast_buffer(alloc_pool, offset, total_len, true)? else {
                return Ok(None);
            };
            let mut next_offset = pool_offset + total_len;
            if next_offset & 7 != 0 {
                next_offset = (next_offset | 7) + 1;
            }
            self.slots.data[p_start + 3] = Val::count(next_offset as u32);
            (store, offset, out)
        } else {
            let Some(buffer) = self.host_buffer(total_len, false)? else {
                return Ok(None);
            };
            let Some(store) = self.buffer_index(buffer) else {
                return Ok(None);
            };
            let Some(out) = self.new_fast_buffer(buffer, 0, total_len, total_len > 64)? else {
                return Ok(None);
            };
            (store, 0, out)
        };
        let mut pos = 0usize;
        for i in 0..count {
            let item = self.slots.data[list_start + i];
            let Some((v, _)) = self.typed_array(item) else {
                break;
            };
            let len = v.length as usize;
            if len > 0 {
                self.copy_buffer_bytes(v.store, v.offset as usize, dst_store, dst_base + pos, len);
                pos += len;
            }
        }
        if pos < total_len
            && let Some(Some(dst)) = self.buffers.buffers.get_mut(dst_store as usize)
        {
            dst.bytes_mut()[dst_base + pos..dst_base + total_len].fill(0);
        }
        Ok(Some(out))
    }

    /// `DataView` set of `element`, which the prelude converted for the kind.
    pub(crate) fn data_view_set(
        &mut self,
        pool: Pool<'_>,
        value: Val,
        kind: u8,
        offset: f64,
        element: Val,
        little: bool,
    ) -> Result<(), RunError> {
        let (view, kind, at) = self.data_place(value, kind, offset)?;
        let elem = self.element_of(pool, kind, element)?;
        let bytes = self.view_bytes_mut(&view);
        kind.store(elem, &mut bytes[at..at + kind.size()], Some(little));
        Ok(())
    }

    fn data_place(
        &self,
        value: Val,
        kind: u8,
        offset: f64,
    ) -> Result<(View, ElementKind, usize), RunError> {
        let view = self
            .view(value)
            .filter(|view| view.kind == DATA_VIEW)
            .ok_or(Fault::NotDataView)?;
        let kind =
            ElementKind::from_code(kind).ok_or(Fault::BadElementKind)?;
        if offset < 0.0 || offset + kind.size() as f64 > f64::from(view.length) {
            return Err(RunError::Thrown {
                kind: crate::api::ErrorKind::RangeError,
                message: "Offset is outside the bounds of the DataView".into(),
            });
        }
        Ok((view, kind, offset as usize))
    }

    /// Copies `count` elements of typed array `source` from `from` into typed array
    /// `target` at `to`, converting them; overlapping storage is read first.
    pub(crate) fn typed_copy(
        &mut self,
        source: Val,
        from: u32,
        target: Val,
        to: u32,
        count: u32,
    ) -> Result<(), RunError> {
        let bad = || RunError::Fault(Fault::TypedCopyRange);
        let (sv, sk) = self.typed_array(source).ok_or_else(bad)?;
        let (tv, tk) = self.typed_array(target).ok_or_else(bad)?;
        if from + count > sv.length || to + count > tv.length {
            return Err(bad());
        }
        if sk.is_bigint() != tk.is_bigint() {
            return Err(RunError::Fault(Fault::BigIntMix));
        }
        let (ss, ts) = (sk.size(), tk.size());
        // The two BigInt kinds hold the same bits.
        if sk == tk || sk.is_bigint() {
            let from = sv.offset as usize + from as usize * ss;
            let to = tv.offset as usize + to as usize * ts;
            return self.buffers.copy([sv.store, tv.store], from, to, count as usize * ss).ok_or_else(bad);
        }
        let chunk = self.view_bytes(&sv)[from as usize * ss..(from + count) as usize * ss].to_vec();
        let out = &mut self.view_bytes_mut(&tv)[to as usize * ts..(to + count) as usize * ts];
        for i in 0..count as usize {
            let value = sk.decode(&chunk[i * ss..(i + 1) * ss], None);
            tk.encode(value, &mut out[i * ts..(i + 1) * ts], None);
        }
        Ok(())
    }

    /// Fills elements `start..end` of typed array `target` with `number`.
    pub(crate) fn typed_fill(
        &mut self,
        pool: Pool<'_>,
        target: Val,
        value: Val,
        start: u32,
        end: u32,
    ) -> Result<(), RunError> {
        let (view, kind) = self
            .typed_array(target)
            .ok_or(Fault::NotTypedArray)?;
        let end = end.min(view.length);
        if start >= end {
            return Ok(());
        }
        let elem = self.element_of(pool, kind, value)?;
        let size = kind.size();
        let mut one = [0u8; 8];
        kind.store(elem, &mut one[..size], None);
        let bytes = self.view_bytes_mut(&view);
        for chunk in bytes[start as usize * size..end as usize * size].chunks_exact_mut(size) {
            chunk.copy_from_slice(&one[..size]);
        }
        Ok(())
    }

    /// Sorts typed array `target` numerically: `-0` before `+0`, `NaN` last.
    pub(crate) fn typed_sort(&mut self, target: Val) -> Result<(), RunError> {
        let (view, kind) = self
            .typed_array(target)
            .ok_or(Fault::NotTypedArray)?;
        let size = kind.size();
        let bytes = self.view_bytes_mut(&view);
        if kind.is_bigint() {
            let mut words: Vec<u64> = bytes.as_chunks::<8>().0.iter().map(|&chunk| u64::from_ne_bytes(chunk)).collect();
            words.sort_by_key(|&word| word_integer(kind, word));
            for (chunk, word) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(words) {
                *chunk = word.to_ne_bytes();
            }
            return Ok(());
        }
        let mut values: Vec<f64> = bytes
            .chunks_exact(size)
            .map(|chunk| kind.decode(chunk, None))
            .collect();
        values.sort_by(|a, b| a.total_cmp(b));
        // `total_cmp` puts negative NaNs first; JavaScript puts every NaN last.
        let nans = values.iter().filter(|v| v.is_nan()).count();
        values.retain(|v| !v.is_nan());
        values.extend(std::iter::repeat_n(f64::NAN, nans));
        for (chunk, value) in bytes.chunks_exact_mut(size).zip(values) {
            kind.encode(value, chunk, None);
        }
        Ok(())
    }
}

/// A 64-bit element's integer: signed for `BigInt64`.
fn word_integer(kind: ElementKind, word: u64) -> i128 {
    if kind == ElementKind::BigInt64 { i128::from(word as i64) } else { i128::from(word) }
}

/// `ToIndex` of a plain `DataView` byte offset: `undefined` and `NaN` are `0`, finite
/// numbers whose truncation is in `0..=u32::MAX` are that index, everything else is `None`.
fn data_view_offset(value: Val) -> Option<usize> {
    match value.unpack() {
        V::Undefined => Some(0),
        V::Num(n) if n.is_nan() => Some(0),
        V::Num(n) if n.is_finite() => {
            let t = n.trunc();
            (0.0..=f64::from(u32::MAX)).contains(&t).then_some(t as usize)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_round_to_even() {
        for (value, bits) in [
            (1.0, 0x3C00),
            (-2.0, 0xC000),
            (65504.0, 0x7BFF),
            (65519.99, 0x7BFF),
            (65520.0, 0x7C00),
            (0.1, 0x2E66),
            (2f64.powi(-24), 0x0001),
            (2f64.powi(-25), 0x0000),
            (3.0 * 2f64.powi(-25), 0x0002),
            (1.0 + 2f64.powi(-11), 0x3C00),
            (1.0 + 3.0 * 2f64.powi(-11), 0x3C02),
        ] {
            assert_eq!(f64_to_f16(value), bits, "{value}");
        }
        assert_eq!(f16_to_f64(0x2E66), 0.0999755859375);
        assert!(f16_to_f64(0x7E00).is_nan());
    }

    #[test]
    fn clamping_rounds_halves_to_even() {
        assert_eq!(
            [
                clamped(0.5),
                clamped(1.5),
                clamped(2.5),
                clamped(254.5),
                clamped(-3.0),
                clamped(300.0)
            ],
            [0, 2, 2, 254, 0, 255]
        );
    }
}
