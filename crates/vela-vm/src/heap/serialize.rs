//! V8's value serializer: the bytes of `v8.serialize`, of messages between processes and of
//! messages to workers, version 15 of its format.
//!
//! Writing and reading go straight between the heap and the bytes. Neither may call
//! JavaScript, which some values need (a getter, a host object, an error's `stack`): what is
//! being done is on a stack of frames, not the native one, so that both can stop, ask
//! `node:v8` for one thing (see [Ask]), and go on with the answer. A [Serial] is what a
//! `Serializer` or `Deserializer` carries, and keeps alive what it refers to.

use num_bigint::{BigInt, Sign};

use super::buffers::{BUFFER_TAG, DATA_VIEW, ElementKind, TAG_MASK, VIEW_TAG};
use super::{
    ARRAY_PROTO, BUFFER_MAX_BYTES, DATE_VALUE, GLOBAL_OBJECT, HOLEY, Heap, INDEX_PROPS, INTEGRITY, MAP_STORE,
    NO_CLASS_CALL, Kind, NO_OBJECT, OBJECT_PROTO, PLAIN_DATE, PLAIN_MAP, PLAIN_REGEXP,
    PLAIN_SET, SET_STORE, TO_STRING_TAG, WEAK_MAP_STORE, index_name,
};
use crate::shape::{self, NO_PROTO};
use crate::value::{Pool, Units, V, Val, View as Text, units};
use crate::{FastMap, Fault, RunError};

/// The format's version, and the oldest one read.
const VERSION: u32 = 15;
const OLDEST: u32 = 13;

/// V8's `SerializationTag`, where not the letter that says so.
mod tag {
    pub const VERSION: u8 = 0xFF;
    pub const PADDING: u8 = 0;
    pub const VERIFY_COUNT: u8 = b'?';
    pub const HOLE: u8 = b'-';
    pub const UNDEFINED: u8 = b'_';
    pub const NULL: u8 = b'0';
    pub const TRUE: u8 = b'T';
    pub const FALSE: u8 = b'F';
    pub const INT: u8 = b'I';
    pub const UINT: u8 = b'U';
    pub const DOUBLE: u8 = b'N';
    pub const BIGINT: u8 = b'Z';
    pub const UTF8: u8 = b'S';
    pub const ONE_BYTE: u8 = b'"';
    pub const TWO_BYTE: u8 = b'c';
    pub const REFERENCE: u8 = b'^';
    pub const OBJECT: u8 = b'o';
    pub const OBJECT_END: u8 = b'{';
    pub const SPARSE: u8 = b'a';
    pub const SPARSE_END: u8 = b'@';
    pub const DENSE: u8 = b'A';
    pub const DENSE_END: u8 = b'$';
    pub const DATE: u8 = b'D';
    pub const TRUE_OBJECT: u8 = b'y';
    pub const FALSE_OBJECT: u8 = b'x';
    pub const NUMBER_OBJECT: u8 = b'n';
    pub const BIGINT_OBJECT: u8 = b'z';
    pub const STRING_OBJECT: u8 = b's';
    pub const REGEXP: u8 = b'R';
    pub const MAP: u8 = b';';
    pub const MAP_END: u8 = b':';
    pub const SET: u8 = b'\'';
    pub const SET_END: u8 = b',';
    pub const BUFFER: u8 = b'B';
    pub const RESIZABLE: u8 = b'~';
    pub const TRANSFERRED: u8 = b't';
    pub const SHARED: u8 = b'u';
    pub const VIEW: u8 = b'V';
    pub const HOST: u8 = b'\\';
    pub const ERROR: u8 = b'r';
    pub const ERROR_MESSAGE: u8 = b'm';
    pub const ERROR_CAUSE: u8 = b'c';
    pub const ERROR_STACK: u8 = b's';
    pub const ERROR_END: u8 = b'.';
}

/// The tags of the classes of errors: `EvalError`, `RangeError`, `ReferenceError`,
/// `SyntaxError`, `TypeError` and `URIError`.
const ERROR_CLASSES: [u8; 6] = *b"ERFSTU";

/// Flags of a written view.
const TRACKS: u32 = 1;
const RESIZES: u32 = 2;

/// A view's tag, by [ElementKind::code].
const VIEW_TAGS: [u8; 12] = *b"bBCwWdDhfFqQ";
const DATA_VIEW_TAG: u8 = b'?';

/// What JavaScript is asked, as `node:v8` numbers it. The answer comes to `answer`.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Ask {
    /// Read `object[key]`.
    Get = 0,
    /// What a branded object is: see [Writer::known].
    Kind = 1,
    /// Write or read a host object.
    Host = 2,
    /// The number of a shared buffer, or the buffer of a number.
    Shared = 3,
    /// Refuse a value; without one, a detached buffer.
    Refuse = 4,
    /// Make a regular expression, a boxed value, a buffer that resizes, a view that follows
    /// its buffer's length, an error; or give an error its cause.
    RegExp = 5,
    Box = 6,
    Resizable = 7,
    Tracking = 8,
    Error = 9,
    Cause = 10,
}

/// Why writing or reading stops before its end.
enum Stop {
    /// JavaScript has to answer first.
    Ask(Ask, [Val; 3]),
    /// The bytes are not a value.
    Bad,
    Run(RunError),
}

impl From<RunError> for Stop {
    fn from(error: RunError) -> Self {
        Stop::Run(error)
    }
}

type Step<T> = Result<T, Stop>;

/// What a `Serializer` or a `Deserializer` carries.
pub(crate) enum Serial {
    Writer(Writer),
    Reader(Reader),
}

impl Serial {
    /// Every value it holds.
    pub(super) fn trace(&self, work: &mut Vec<Val>) {
        match self {
            Serial::Writer(writer) => {
                work.extend_from_slice(&writer.seen);
                work.extend(writer.transferred.values().map(|&(buffer, _)| buffer));
                for frame in &writer.frames {
                    match frame {
                        Writing::Entries { items, .. } => work.extend_from_slice(items),
                        // Its objects are among those seen.
                        _ => {}
                    }
                }
            }
            Serial::Reader(reader) => {
                work.push(reader.source);
                work.extend_from_slice(&reader.objects);
                work.extend_from_slice(&reader.values);
                work.extend(reader.transferred.values());
                for frame in &reader.frames {
                    match frame {
                        Reading::Map { store, key, .. } => work.extend([*store, *key]),
                        Reading::Error { cause, .. } => work.push(*cause),
                        _ => {}
                    }
                }
            }
        }
    }
}

/// How the objects of a structure are written; the same for all of them, so kept.
#[derive(Clone, Copy)]
struct Layout {
    /// Its members, in `Layouts::members`.
    first: u32,
    last: u32,
    brand: Brand,
}

/// Which built-in object a structure is of, with the slots of what it holds.
#[derive(Clone, Copy)]
enum Brand {
    /// None, unless a prototype says otherwise.
    Plain,
    Date(u32),
    Map(u32),
    Set(u32),
    RegExp(u32, u32),
    /// Only JavaScript knows.
    Other,
}

/// An enumerable property with a string for a key.
struct Member {
    atom: u32,
    slot: u32,
    flags: u8,
    /// Whether its name is an array index.
    index: bool,
    /// Its key as written, without the padding a two-byte one may need, in `Layouts::keys`.
    key: (u32, u32),
    wide: bool,
}

/// The layouts of the structures written so far: a structure's properties never change.
#[derive(Default)]
pub(crate) struct Layouts {
    of: FastMap<u32, Layout>,
    members: Vec<Member>,
    keys: Bytes,
}

/// Layouts are dropped from this many bytes of keys on.
const MAX_KEYS: usize = 1 << 20;

impl Layouts {
    pub(super) fn clear(&mut self) {
        *self = Layouts::default();
    }

    fn layout(&mut self, heap: &mut Heap, pool: Pool<'_>, shape: u32) -> Layout {
        if let Some(&layout) = self.of.get(&shape) {
            return layout;
        }
        let properties = heap.shapes.properties(shape);
        let mut brand = Brand::Plain;
        let (date, map, set) = (
            heap.intrinsic_symbol_atom(DATE_VALUE),
            heap.intrinsic_symbol_atom(MAP_STORE),
            heap.intrinsic_symbol_atom(SET_STORE),
        );
        let regexp = heap.regexp_atoms();
        for (slot, &(atom, flags)) in properties.iter().enumerate() {
            let slot = slot as u32;
            if !heap.is_private_atom(atom) {
                continue;
            }
            let found = if flags & shape::ACCESSOR != 0 {
                Brand::Other
            } else if date == Some(atom) {
                Brand::Date(slot)
            } else if map == Some(atom) {
                Brand::Map(slot)
            } else if set == Some(atom) {
                Brand::Set(slot)
            } else if let Some([matcher, source, flags]) = regexp
                && [matcher, source, flags].contains(&atom)
            {
                let place = |of| properties.iter().position(|&(atom, _)| atom == of).map(|at| at as u32);
                match (place(source), place(flags)) {
                    (Some(source), Some(flags)) => Brand::RegExp(source, flags),
                    _ => Brand::Other,
                }
            } else {
                Brand::Other
            };
            brand = match (brand, found) {
                (Brand::Plain, found) => found,
                (Brand::RegExp(..), Brand::RegExp(..)) => found,
                _ => Brand::Other,
            };
        }
        let first = self.members.len() as u32;
        for (atom, slot) in heap.key_order(pool, properties.iter().map(|&(atom, _)| atom)) {
            let flags = properties[slot].1;
            if flags & shape::ENUMERABLE == 0 || heap.is_symbol_atom(atom) {
                continue;
            }
            let name = heap.atoms.name(pool, atom);
            let index = index_name(name);
            let start = self.keys.len() as u32;
            let mut wide = false;
            match index {
                Some(index) => put_number(&mut self.keys, f64::from(index)),
                None => {
                    // At the start of nothing: the padding is put before it where it is used.
                    let mut key = Bytes::default();
                    wide = put_text(&mut key, Units::Two(name));
                    self.keys.put(key.bytes());
                }
            }
            let member = Member { atom, slot: slot as u32, flags, index: index.is_some(), key: (start, self.keys.len() as u32), wide };
            self.members.push(member);
        }
        let layout = Layout { first, last: self.members.len() as u32, brand };
        self.of.insert(shape, layout);
        layout
    }
}

/// Bytes being written, in words, as a buffer has them: it takes them over at the end.
#[derive(Default)]
struct Bytes {
    words: Vec<u64>,
    len: usize,
}

impl Bytes {
    fn len(&self) -> usize {
        self.len
    }

    #[inline]
    fn bytes(&self) -> &[u8] {
        &bytemuck::cast_slice(&self.words)[..self.len]
    }

    /// At least `most` bytes to write to, which are part of it once [Bytes::add] says so.
    #[inline]
    fn room(&mut self, most: usize) -> &mut [u8] {
        if self.len + most > self.words.len() * 8 {
            self.widen(most);
        }
        &mut bytemuck::cast_slice_mut(&mut self.words)[self.len..]
    }

    #[inline]
    fn add(&mut self, written: usize) {
        self.len += written;
    }

    #[cold]
    #[inline(never)]
    fn widen(&mut self, more: usize) {
        let words = (self.len + more).div_ceil(8).max(self.words.len() * 2).max(16);
        self.words.resize(words, 0);
    }

    #[inline]
    fn push(&mut self, byte: u8) {
        self.room(1)[0] = byte;
        self.add(1);
    }

    #[inline]
    fn put(&mut self, bytes: &[u8]) {
        super::copy_few(bytes, &mut self.room(bytes.len())[..bytes.len()]);
        self.add(bytes.len());
    }
}

#[inline]
fn put_varint(out: &mut Bytes, n: u64) {
    let used = varint(out.room(10), n);
    out.add(used);
}

/// Writes `n` at the start of `to`: seven bits a byte, the lowest first.
#[inline]
fn varint(to: &mut [u8], mut n: u64) -> usize {
    let mut used = 0;
    while n >= 0x80 {
        to[used] = n as u8 | 0x80;
        n >>= 7;
        used += 1;
    }
    to[used] = n as u8;
    used + 1
}

/// `n` if V8 has it as a small integer.
#[inline]
fn small(n: f64) -> Option<i32> {
    let int = n as i32;
    (f64::from(int).to_bits() == n.to_bits()).then_some(int)
}

fn put_number(out: &mut Bytes, n: f64) {
    match small(n) {
        Some(int) => {
            let to = out.room(6);
            to[0] = tag::INT;
            let used = varint(&mut to[1..], u64::from((int as u32) << 1 ^ (int >> 31) as u32));
            out.add(1 + used);
        }
        None => put_double(out, tag::DOUBLE, n),
    }
}

fn put_double(out: &mut Bytes, tag: u8, n: f64) {
    let to = out.room(9);
    to[0] = tag;
    to[1..9].copy_from_slice(&n.to_le_bytes());
    out.add(9);
}

fn varint_len(mut n: usize) -> usize {
    let mut len = 1;
    while n >= 0x80 {
        n >>= 7;
        len += 1;
    }
    len
}

/// Writes a string, and whether as units of two bytes, which start at an even place.
fn put_text(out: &mut Bytes, text: Units<'_>) -> bool {
    let narrow;
    let bytes = match text.view() {
        Text::One(bytes) => bytes,
        Text::Two(wide) if crate::value::is_narrow(wide) => {
            narrow = wide.iter().map(|&unit| unit as u8).collect::<Vec<u8>>();
            &narrow
        }
        Text::Two(wide) => {
            let len = wide.len() * 2;
            if (out.len() + 1 + varint_len(len)) & 1 != 0 {
                out.push(tag::PADDING);
            }
            out.push(tag::TWO_BYTE);
            put_varint(out, len as u64);
            for (to, unit) in out.room(len).chunks_exact_mut(2).zip(wide) {
                to.copy_from_slice(&unit.to_le_bytes());
            }
            out.add(len);
            return true;
        }
    };
    let to = out.room(11);
    to[0] = tag::ONE_BYTE;
    let used = varint(&mut to[1..], bytes.len() as u64);
    out.add(1 + used);
    out.put(bytes);
    false
}

/// What is being written, from the outside in.
enum Writing {
    /// Where a `writeValue` started.
    Start,
    /// The rest of an object's members, or of an array's named ones.
    Members {
        /// The object read from, and the record its properties are in.
        target: Val,
        holder: u32,
        shape: u32,
        at: u32,
        count: u32,
        end: End,
    },
    /// The rest of an array without holes, whose length was `len`.
    Dense { array: Val, at: u32, len: u32 },
    /// The rest of the elements of an array with holes, `count` of which are written.
    Sparse { array: Val, at: u32, len: u32, count: u32 },
    /// The rest of the keys and values of a `Map`, or of the values of a `Set`.
    Entries { items: Vec<Val>, at: usize, map: bool },
    /// A view, whose buffer comes first.
    View(Val),
    /// The end of an error, after its cause.
    ErrorEnd,
    /// Until JavaScript answers, about a value.
    Asked(Ask, Val),
}

/// How `Writing::Members` ends.
#[derive(Clone, Copy)]
enum End {
    Object,
    Dense(u32),
    Sparse(u32),
}

#[derive(Default)]
pub(crate) struct Writer {
    out: Bytes,
    /// The number of each object met, by its bits, and the objects by number.
    ids: FastMap<u64, u32>,
    seen: Vec<Val>,
    frames: Vec<Writing>,
    transferred: FastMap<u64, (Val, u32)>,
    /// Whether views are host objects.
    views_hosted: bool,
}

/// A [Writer] at work.
struct Write<'a, 'p> {
    heap: &'a mut Heap,
    pool: Pool<'p>,
    to: &'a mut Writer,
    layouts: Layouts,
    /// The prototype last found to brand nothing.
    plain_proto: u32,
}

impl Write<'_, '_> {
    /// Writes what is left up to the last `Writing::Start`.
    fn run(&mut self) -> Step<()> {
        loop {
            match self.to.frames.last_mut() {
                None => return Ok(()),
                Some(Writing::Start) => {
                    self.to.frames.pop();
                    return Ok(());
                }
                Some(Writing::Members { .. }) => self.members()?,
                Some(Writing::Dense { .. }) => self.dense()?,
                Some(Writing::Sparse { .. }) => self.sparse()?,
                Some(Writing::Entries { items, at, map }) => match items.get(*at) {
                    Some(&item) => {
                        *at += 1;
                        self.value(item)?;
                    }
                    None => {
                        let (tag, count) = (if *map { tag::MAP_END } else { tag::SET_END }, items.len());
                        self.to.frames.pop();
                        self.to.out.push(tag);
                        put_varint(&mut self.to.out, count as u64);
                    }
                },
                Some(&mut Writing::View(view)) => {
                    self.to.frames.pop();
                    self.view(view)?;
                }
                Some(Writing::ErrorEnd) => {
                    self.to.frames.pop();
                    self.to.out.push(tag::ERROR_END);
                }
                Some(Writing::Asked(..)) => return Err(RunError::Fault(Fault::NotObject).into()),
            }
        }
    }

    /// Stops to ask JavaScript about `value`.
    fn ask<T>(&mut self, ask: Ask, value: Val, second: Val) -> Step<T> {
        self.to.frames.push(Writing::Asked(ask, value));
        Err(Stop::Ask(ask, [value, second, Val::UNDEFINED]))
    }

    /// Goes on with what JavaScript answered.
    fn answer(&mut self, answer: Val) -> Step<()> {
        let Some(Writing::Asked(ask, value)) = self.to.frames.pop() else {
            return Err(RunError::Fault(Fault::NotObject).into());
        };
        match ask {
            Ask::Get => self.got(answer)?,
            Ask::Kind => self.known(value, answer)?,
            Ask::Shared => {
                self.to.out.push(tag::SHARED);
                put_varint(&mut self.to.out, u64::from(answer.as_num().map_or(0, crate::native::to_uint32)));
            }
            // The host object is written.
            _ => {}
        }
        self.run()
    }

    /// Writes `value`, all of it or, when it holds others, its start.
    fn value(&mut self, value: Val) -> Step<()> {
        let out = &mut self.to.out;
        match value.unpack() {
            V::Undefined => out.push(tag::UNDEFINED),
            V::Null => out.push(tag::NULL),
            V::Bool(true) => out.push(tag::TRUE),
            V::Bool(false) => out.push(tag::FALSE),
            V::Num(n) => put_number(out, n),
            V::Str(s) => {
                put_text(out, units(self.pool, self.heap, s));
            }
            V::BigInt(_) => {
                out.push(tag::BIGINT);
                self.bigint(value);
            }
            V::Array(_) | V::Object(_) => return self.object(value),
            _ => return self.ask(Ask::Refuse, value, Val::UNDEFINED),
        }
        Ok(())
    }

    fn text(&mut self, text: Val) {
        if let V::Str(s) = text.unpack() {
            put_text(&mut self.to.out, units(self.pool, self.heap, s));
        }
    }

    /// The sign and digits of a BigInt, in whole 64-bit words.
    fn bigint(&mut self, value: Val) {
        let Some(n) = self.heap.big(value) else {
            return;
        };
        let (sign, mut digits) = n.to_bytes_le();
        if sign == Sign::NoSign {
            digits.clear();
        }
        digits.resize(digits.len().next_multiple_of(8), 0);
        put_varint(&mut self.to.out, (digits.len() as u64) << 1 | u64::from(sign == Sign::Minus));
        self.to.out.put(&digits);
    }

    fn object(&mut self, value: Val) -> Step<()> {
        // A view's buffer comes before it, and is numbered first.
        let view = if self.to.views_hosted { None } else { self.heap.view(value) };
        if let Some(view) = view
            && !self.to.ids.contains_key(&value.raw_bits())
        {
            self.to.frames.push(Writing::View(value));
            return self.object(view.buffer);
        }
        let next = self.to.seen.len() as u32;
        let id = *self.to.ids.entry(value.raw_bits()).or_insert(next);
        if id != next {
            self.to.out.push(tag::REFERENCE);
            put_varint(&mut self.to.out, u64::from(id));
            return Ok(());
        }
        self.to.seen.push(value);
        match value.unpack() {
            V::Array(index) => self.array(value, index),
            V::Object(index) => {
                let rec = self.heap.object(index)?;
                if let Some(host) = self.heap.links.get(&rec, Kind::Host) {
                    return match host & TAG_MASK {
                        VIEW_TAG => self.host(value),
                        BUFFER_TAG => self.buffer(value),
                        0 => self.ask(Ask::Kind, value, Val::TRUE),
                        _ => self.ask(Ask::Shared, value, Val::UNDEFINED),
                    };
                }
                if rec.is_proxy()
                    || rec.is_generator()
                    || rec.is_promise()
                    || rec.is_class()
                    || rec.class_call != NO_CLASS_CALL
                    || value == self.heap.intrinsics[GLOBAL_OBJECT]
                    || value == self.heap.intrinsics[ARRAY_PROTO]
                {
                    return self.ask(Ask::Kind, value, Val::UNDEFINED);
                }
                let layout = self.layouts.layout(self.heap, self.pool, rec.shape);
                let held = |slot: u32| (rec.start + slot) as usize;
                match layout.brand {
                    Brand::Plain if self.unbranded(rec.shape) => {
                        self.plain(value, index, rec.shape);
                        Ok(())
                    }
                    Brand::Plain | Brand::Other => self.ask(Ask::Kind, value, Val::UNDEFINED),
                    Brand::Date(slot) => {
                        let time = self.heap.slots.data[held(slot)].as_num().unwrap_or(f64::NAN);
                        put_double(&mut self.to.out, tag::DATE, time);
                        Ok(())
                    }
                    Brand::RegExp(source, flags) => {
                        let (source, flags) = (self.heap.slots.data[held(source)], self.heap.slots.data[held(flags)]);
                        self.to.out.push(tag::REGEXP);
                        self.text(source);
                        let flags = match flags.unpack() {
                            V::Str(s) => regexp_bits(&units(self.pool, self.heap, s).wide()),
                            _ => 0,
                        };
                        put_varint(&mut self.to.out, flags);
                        Ok(())
                    }
                    Brand::Map(slot) => {
                        let store = self.heap.store_at(held(slot), MAP_STORE)?;
                        self.entries(store, true);
                        Ok(())
                    }
                    Brand::Set(slot) => {
                        let store = self.heap.store_at(held(slot), SET_STORE)?;
                        self.entries(store, false);
                        Ok(())
                    }
                }
            }
            _ => Ok(()),
        }
    }

    /// Whether no prototype of structure `shape` says that its objects are something else:
    /// those of iterators and the like have a `Symbol.toStringTag`.
    fn unbranded(&mut self, shape: u32) -> bool {
        let first = self.heap.shapes.proto(shape);
        if first == NO_PROTO || first == self.plain_proto {
            return true;
        }
        let root = self.heap.intrinsics[OBJECT_PROTO].as_object();
        let Some(tag) = self.heap.intrinsic_symbol_atom(TO_STRING_TAG) else {
            return false;
        };
        let mut at = first;
        while at != NO_PROTO && Some(at) != root {
            match self.heap.objects.get(at).copied() {
                Some(rec) if !rec.is_proxy() && self.heap.shapes.property(rec.shape, tag).is_none() => {
                    at = self.heap.shapes.proto(rec.shape);
                }
                _ => return false,
            }
        }
        self.plain_proto = first;
        true
    }

    fn plain(&mut self, value: Val, index: u32, shape: u32) {
        self.to.out.push(tag::OBJECT);
        self.to.frames.push(Writing::Members { target: value, holder: index, shape, at: 0, count: 0, end: End::Object });
    }

    /// Goes on with `value`, now that JavaScript has said what it is: undefined for a plain
    /// object, true for a host object, a list for an error (see [Write::error]), and what a
    /// boxed value holds in a list of one.
    fn known(&mut self, value: Val, kind: Val) -> Step<()> {
        match kind.unpack() {
            V::Array(index) => {
                if let &[class, message, stack, caused, cause] = self.heap.elements(index) {
                    return self.error([class, message, stack], (caused == Val::TRUE).then_some(cause));
                }
                let held = self.heap.elements(index).first().copied().unwrap_or(Val::UNDEFINED);
                match held.unpack() {
                    V::Bool(yes) => self.to.out.push(if yes { tag::TRUE_OBJECT } else { tag::FALSE_OBJECT }),
                    V::Num(n) => put_double(&mut self.to.out, tag::NUMBER_OBJECT, n),
                    V::BigInt(_) => {
                        self.to.out.push(tag::BIGINT_OBJECT);
                        self.bigint(held);
                    }
                    _ => {
                        self.to.out.push(tag::STRING_OBJECT);
                        self.text(held);
                    }
                }
            }
            V::Bool(true) => return self.host(value),
            _ => {
                if let V::Object(index) = value.unpack() {
                    let shape = self.heap.object(index)?.shape;
                    self.plain(value, index, shape);
                }
            }
        }
        Ok(())
    }

    fn host(&mut self, value: Val) -> Step<()> {
        self.to.out.push(tag::HOST);
        self.ask(Ask::Host, value, Val::UNDEFINED)
    }

    /// An error of class `class` (the tag of one, or 0), with a message and a stack if those
    /// are strings.
    fn error(&mut self, [class, message, stack]: [Val; 3], cause: Option<Val>) -> Step<()> {
        self.to.out.push(tag::ERROR);
        if let Some(class) = class.as_num().filter(|&class| class != 0.0) {
            self.to.out.push(class as u8);
        }
        if matches!(message.unpack(), V::Str(_)) {
            self.to.out.push(tag::ERROR_MESSAGE);
            self.text(message);
        }
        if matches!(stack.unpack(), V::Str(_)) {
            self.to.out.push(tag::ERROR_STACK);
            self.text(stack);
        }
        match cause {
            Some(cause) => {
                self.to.out.push(tag::ERROR_CAUSE);
                self.to.frames.push(Writing::ErrorEnd);
                self.value(cause)
            }
            None => {
                self.to.out.push(tag::ERROR_END);
                Ok(())
            }
        }
    }

    fn entries(&mut self, store: Val, map: bool) {
        self.to.out.push(if map { tag::MAP } else { tag::SET });
        let stride = if map { 2 } else { 1 };
        let items = match store.unpack() {
            // A deleted entry's key is a hole.
            V::Array(index) => {
                self.heap.elements(index).chunks_exact(stride).filter(|entry| entry[0] != Val::HOLE).flatten().copied().collect()
            }
            _ => Vec::new(),
        };
        self.to.frames.push(Writing::Entries { items, at: 0, map });
    }

    /// Writes members until one holds others, or to the end.
    fn members(&mut self) -> Step<()> {
        let depth = self.to.frames.len();
        let Some(&mut Writing::Members { target, holder, shape, mut at, mut count, end }) = self.to.frames.last_mut() else {
            return Ok(());
        };
        let layout = self.layouts.layout(self.heap, self.pool, shape);
        while layout.first + at < layout.last {
            let Member { atom, mut slot, mut flags, index, key, wide } = self.layouts.members[(layout.first + at) as usize];
            // An array's elements are written already.
            if index && !matches!(end, End::Object) {
                at += 1;
                continue;
            }
            let rec = self.heap.object(holder)?;
            if rec.shape != shape {
                // A getter changed the object: V8 leaves out what is gone.
                match self.heap.shapes.property(rec.shape, atom) {
                    Some(now) => (slot, flags) = now,
                    None => {
                        at += 1;
                        continue;
                    }
                }
            }
            let value = self.heap.slots.data[(rec.start + slot) as usize];
            if flags & (shape::ACCESSOR | shape::EXPORT) != 0 || value == Val::UNINIT {
                self.set_members(at, count);
                let name = self.heap.atoms.name(self.pool, atom).to_vec();
                let name = self.heap.literal(&name)?;
                return self.ask(Ask::Get, target, name);
            }
            self.key(key, wide);
            at += 1;
            count += 1;
            // A value that holds others goes on top of this frame, which must be up to date.
            if matches!(value.unpack(), V::Array(_) | V::Object(_)) {
                self.set_members(at, count);
                self.value(value)?;
                if self.to.frames.len() != depth {
                    return Ok(());
                }
            } else if let Err(stop) = self.value(value) {
                // Refused: the frames are dropped.
                return Err(stop);
            }
        }
        self.to.frames.pop();
        let out = &mut self.to.out;
        out.push(match end {
            End::Object => tag::OBJECT_END,
            End::Dense(_) => tag::DENSE_END,
            End::Sparse(_) => tag::SPARSE_END,
        });
        put_varint(out, u64::from(count));
        if let End::Dense(len) | End::Sparse(len) = end {
            put_varint(out, u64::from(len));
        }
        Ok(())
    }

    fn set_members(&mut self, now: u32, written: u32) {
        if let Some(Writing::Members { at, count, .. }) = self.to.frames.last_mut() {
            (*at, *count) = (now, written);
        }
    }

    fn key(&mut self, (start, end): (u32, u32), wide: bool) {
        let key = &self.layouts.keys.bytes()[start as usize..end as usize];
        if wide {
            // Made at an even place: `key` is padded if its units are not at one there.
            let key = key.strip_prefix(&[tag::PADDING]).unwrap_or(key);
            let bytes = key.iter().skip(1).position(|&byte| byte < 0x80).map_or(0, |at| at + 2);
            if (self.to.out.len() + bytes) & 1 != 0 {
                self.to.out.push(tag::PADDING);
            }
            self.to.out.put(key);
        } else {
            self.to.out.put(key);
        }
    }

    /// Writes what a getter gave, for the member or element the top frame is at.
    fn got(&mut self, value: Val) -> Step<()> {
        match self.to.frames.last_mut() {
            Some(Writing::Members { shape, at, count, .. }) => {
                let shape = *shape;
                let member = *at;
                *at += 1;
                *count += 1;
                let layout = self.layouts.layout(self.heap, self.pool, shape);
                let Member { key, wide, .. } = self.layouts.members[(layout.first + member) as usize];
                self.key(key, wide);
            }
            Some(Writing::Dense { at, .. }) => *at += 1,
            Some(Writing::Sparse { at, count, .. }) => {
                put_number(&mut self.to.out, f64::from(*at));
                *at += 1;
                *count += 1;
            }
            _ => {}
        }
        self.value(value)
    }

    fn array(&mut self, value: Val, index: u32) -> Step<()> {
        let rec = self.heap.array(index)?;
        // V8 writes an array that ever had holes, or was frozen, by its keys.
        let dense = rec.flags & (HOLEY | INTEGRITY | INDEX_PROPS) == 0;
        self.to.out.push(if dense { tag::DENSE } else { tag::SPARSE });
        put_varint(&mut self.to.out, u64::from(rec.len));
        if !dense {
            self.to.frames.push(Writing::Sparse { array: value, at: 0, len: rec.len, count: 0 });
            return Ok(());
        }
        let mut at = 0;
        let elements = self.heap.elements(index);
        // An array of numbers that are not all small integers has doubles in V8.
        let mut doubles = false;
        if elements.iter().all(|item| item.as_num().is_some_and(|n| { doubles |= small(n).is_none(); true })) {
            for n in elements.iter().filter_map(|item| item.as_num()) {
                if doubles { put_double(&mut self.to.out, tag::DOUBLE, n) } else { put_number(&mut self.to.out, n) }
            }
            at = rec.len;
        }
        self.to.frames.push(Writing::Dense { array: value, at, len: rec.len });
        Ok(())
    }

    /// The accessor or value at index `at` of an array with such properties, if enumerable.
    fn index_property(&mut self, index: u32, at: u32) -> Step<Option<(Val, u8)>> {
        if self.heap.array(index)?.flags & INDEX_PROPS == 0 {
            return Ok(None);
        }
        let atom = self.heap.key(self.pool, Val::num(f64::from(at)))?;
        Ok(self.heap.index_prop(index, atom))
    }

    fn dense(&mut self) -> Step<()> {
        let depth = self.to.frames.len();
        while let Some(Writing::Dense { array, at, len }) = self.to.frames.last_mut()
            && let V::Array(index) = array.unpack()
        {
            let (array, i, len) = (*array, *at, *len);
            if i >= len {
                self.to.frames.pop();
                return self.array_end(array, index, 0, End::Dense(len));
            }
            *at += 1;
            match self.heap.elements(index).get(i as usize) {
                Some(&item) if item != Val::HOLE => self.value(item)?,
                // Changed by a getter since: an accessor, or nothing.
                _ => match self.index_property(index, i)? {
                    Some(_) => {
                        if let Some(Writing::Dense { at, .. }) = self.to.frames.last_mut() {
                            *at = i;
                        }
                        return self.ask(Ask::Get, array, Val::num(f64::from(i)));
                    }
                    None => self.to.out.push(tag::HOLE),
                },
            }
            if self.to.frames.len() != depth {
                return Ok(());
            }
        }
        Ok(())
    }

    fn sparse(&mut self) -> Step<()> {
        let depth = self.to.frames.len();
        while let Some(Writing::Sparse { array, at, len, count }) = self.to.frames.last_mut()
            && let V::Array(index) = array.unpack()
        {
            let array = *array;
            let elements = self.heap.elements(index);
            let end = (*len as usize).min(elements.len());
            let has_props = self.heap.arrays.get(index).is_some_and(|rec| rec.flags & INDEX_PROPS != 0);
            if !has_props {
                while (*at as usize) < end && elements[*at as usize] == Val::HOLE {
                    *at += 1;
                }
            }
            let (i, whole, written) = (*at, *len, *count);
            if i as usize >= end {
                self.to.frames.pop();
                return self.array_end(array, index, written, End::Sparse(whole));
            }
            let mut item = elements[i as usize];
            if item == Val::HOLE {
                match self.index_property(index, i)? {
                    Some((_, flags)) if flags & (shape::ENUMERABLE | shape::ACCESSOR) == shape::ENUMERABLE | shape::ACCESSOR => {
                        return self.ask(Ask::Get, array, Val::num(f64::from(i)));
                    }
                    Some((value, flags)) if flags & shape::ENUMERABLE != 0 => item = value,
                    _ => {}
                }
            }
            if let Some(Writing::Sparse { at, count, .. }) = self.to.frames.last_mut() {
                *at += 1;
                *count += u32::from(item != Val::HOLE);
            }
            if item != Val::HOLE {
                put_number(&mut self.to.out, f64::from(i));
                self.value(item)?;
            }
            if self.to.frames.len() != depth {
                return Ok(());
            }
        }
        Ok(())
    }

    /// The named properties of an array, and its end.
    fn array_end(&mut self, array: Val, index: u32, count: u32, end: End) -> Step<()> {
        let props = self.heap.array(index)?.props;
        if props != NO_OBJECT {
            let shape = self.heap.object(props)?.shape;
            self.to.frames.push(Writing::Members { target: array, holder: props, shape, at: 0, count, end });
            return Ok(());
        }
        let (tag, len) = match end {
            End::Dense(len) => (tag::DENSE_END, len),
            End::Sparse(len) => (tag::SPARSE_END, len),
            End::Object => (tag::OBJECT_END, 0),
        };
        self.to.out.push(tag);
        put_varint(&mut self.to.out, u64::from(count));
        put_varint(&mut self.to.out, u64::from(len));
        Ok(())
    }

    fn buffer(&mut self, value: Val) -> Step<()> {
        if let Some(&(_, id)) = self.to.transferred.get(&value.raw_bits()) {
            self.to.out.push(tag::TRANSFERRED);
            put_varint(&mut self.to.out, u64::from(id));
            return Ok(());
        }
        if self.heap.buffer_detached(value) != Some(false) {
            return self.ask(Ask::Refuse, Val::UNDEFINED, Val::UNDEFINED);
        }
        let most = self.heap.buffer_most(self.pool, value)?;
        let bytes = self.heap.buffer_bytes(value).unwrap_or(&[]);
        let out = &mut self.to.out;
        out.push(if most.is_some() { tag::RESIZABLE } else { tag::BUFFER });
        put_varint(out, bytes.len() as u64);
        if let Some(most) = most {
            put_varint(out, most as u64);
        }
        out.put(bytes);
        Ok(())
    }

    /// A view, after its buffer.
    fn view(&mut self, value: Val) -> Step<()> {
        let Some(view) = self.heap.view(value) else {
            return Ok(());
        };
        if self.heap.view_out_of_bounds(&view) {
            return self.ask(Ask::Refuse, value, Val::UNDEFINED);
        }
        self.to.ids.insert(value.raw_bits(), self.to.seen.len() as u32);
        self.to.seen.push(value);
        let tracks = self.heap.view_tracks(value);
        let resizes = !self.heap.is_shared_buffer(view.buffer) && self.heap.buffer_most(self.pool, view.buffer)?.is_some();
        let kind = ElementKind::from_code(view.kind);
        let len = if tracks { 0 } else { view.length as usize * kind.map_or(1, ElementKind::size) };
        let out = &mut self.to.out;
        out.put(&[tag::VIEW, kind.map_or(DATA_VIEW_TAG, |kind| VIEW_TAGS[usize::from(kind.code())])]);
        put_varint(out, view.offset.into());
        put_varint(out, len as u64);
        put_varint(out, u64::from(if tracks { TRACKS } else { 0 } | if resizes { RESIZES } else { 0 }));
        Ok(())
    }
}

/// The bits that stand for a regular expression's flags in V8.
const FLAG_BITS: [(u8, u64); 8] = [(b'g', 1), (b'i', 2), (b'm', 4), (b'y', 8), (b'u', 16), (b's', 32), (b'd', 128), (b'v', 256)];

fn regexp_bits(flags: &[u16]) -> u64 {
    FLAG_BITS.iter().filter(|(flag, _)| flags.contains(&u16::from(*flag))).map(|(_, bit)| bit).sum()
}

/// What is being read, from the outside in.
enum Reading {
    /// Where a `readValue` started.
    Start,
    /// An object with structure `shape` so far, whose values are in `Reader::values` from
    /// `first` on: written into it at its end.
    Object { object: Val, shape: u32, first: usize },
    /// An array without holes, but for those written as such.
    Dense { array: Val, at: u32, len: u32 },
    /// The keys and values of an array, after the elements of a dense one.
    Members { array: Val, key: u32, index: Option<u32>, count: u32, len: u32, dense: bool },
    /// A `Map`, with the key whose value is next (`HOLE` for none), or a `Set`.
    Map { object: Val, store: Val, key: Val, count: u32, map: bool },
    /// An error, object `id`, whose cause is next, or was read.
    Error { id: usize, cause: Val },
    /// Until JavaScript answers with object `id`, and for a buffer where its bytes are.
    Asked { ask: Ask, id: usize, from: usize, len: usize },
}

pub(crate) struct Reader {
    /// The view of the bytes, and how many are read.
    source: Val,
    at: usize,
    version: u32,
    /// By number; `HOLE` for one that JavaScript still has to make.
    objects: Vec<Val>,
    values: Vec<Val>,
    frames: Vec<Reading>,
    transferred: FastMap<u32, Val>,
}

impl Reader {
    fn new(source: Val) -> Reader {
        Reader {
            source,
            at: 0,
            version: 0,
            objects: Vec::new(),
            values: Vec::new(),
            frames: Vec::new(),
            transferred: FastMap::default(),
        }
    }
}

/// The bytes read from. While they are, the heap has lent them (see `Heap::lend`).
struct Input<'b> {
    bytes: &'b [u8],
    at: usize,
}

impl Input<'_> {
    #[inline]
    fn byte(&mut self) -> Option<u8> {
        let byte = *self.bytes.get(self.at)?;
        self.at += 1;
        Some(byte)
    }

    /// The next tag, without reading it.
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at..)?.iter().copied().find(|&byte| byte != tag::PADDING)
    }

    fn tag(&mut self) -> Option<u8> {
        loop {
            let byte = self.byte()?;
            if byte != tag::PADDING {
                return Some(byte);
            }
        }
    }

    /// Reads the next tag if it is `tag`.
    fn eat(&mut self, tag: u8) -> bool {
        let found = self.peek() == Some(tag);
        if found {
            self.tag();
        }
        found
    }

    fn varint(&mut self) -> Option<u32> {
        let mut n = 0u32;
        let mut shift = 0;
        loop {
            let byte = self.byte()?;
            if shift < 32 {
                n |= u32::from(byte & 0x7F) << shift;
                shift += 7;
            }
            if byte & 0x80 == 0 {
                return Some(n);
            }
        }
    }

    fn varint64(&mut self) -> Option<u64> {
        let mut n = 0u64;
        let mut shift = 0;
        loop {
            let byte = self.byte()?;
            if shift < 64 {
                n |= u64::from(byte & 0x7F) << shift;
                shift += 7;
            }
            if byte & 0x80 == 0 {
                return Some(n);
            }
        }
    }

    /// How many are not read. The program may have made the buffer shorter since.
    fn left(&self) -> usize {
        self.bytes.len().saturating_sub(self.at)
    }

    /// Where the next `len` bytes start, which are then read.
    fn raw(&mut self, len: usize) -> Option<usize> {
        let start = self.at;
        if len > self.left() {
            return None;
        }
        self.at += len;
        Some(start)
    }

    fn double(&mut self) -> Option<f64> {
        let start = self.raw(8)?;
        let n = f64::from_le_bytes(self.bytes[start..start + 8].try_into().ok()?);
        // Other bits of a NaN are not a number to the heap.
        Some(if n.is_nan() { f64::NAN } else { n })
    }

    fn bigint(&mut self) -> Option<BigInt> {
        let field = self.varint()?;
        let len = (field >> 1) as usize;
        let start = self.raw(len)?;
        let sign = if field & 1 != 0 { Sign::Minus } else { Sign::Plus };
        let n = BigInt::from_bytes_le(sign, &self.bytes[start..start + len]);
        // V8 has no negative zero of this kind either.
        (field & 1 == 0 || n.sign() != Sign::NoSign).then_some(n)
    }

    /// The version the bytes say they are of, or `known` when they do not.
    fn header(&mut self, known: u32) -> Option<u32> {
        let mut version = known;
        if self.bytes.get(self.at) == Some(&tag::VERSION) {
            self.at += 1;
            version = self.varint().filter(|&version| version <= VERSION)?;
        }
        Some(version)
    }
}

/// A [Reader] at work.
struct Read<'a, 'p> {
    heap: &'a mut Heap,
    pool: Pool<'p>,
    from: &'a mut Reader,
    input: Input<'a>,
}

impl Read<'_, '_> {
    /// Reads on until the value of the last `Reading::Start` is there, with `have` the value
    /// just read, if any.
    fn run(&mut self, mut have: Option<Val>) -> Step<Val> {
        loop {
            if let Some(value) = have.take() {
                if matches!(self.from.frames.last(), None | Some(Reading::Start)) {
                    self.from.frames.pop();
                    return Ok(value);
                }
                self.place(value)?;
            }
            have = self.advance()?;
        }
    }

    fn ask<T>(&mut self, ask: Ask, with: [Val; 3], id: usize, from: usize, len: usize) -> Step<T> {
        self.from.frames.push(Reading::Asked { ask, id, from, len });
        Err(Stop::Ask(ask, with))
    }

    fn answer(&mut self, answer: Val) -> Step<Val> {
        let Some(Reading::Asked { ask, id, from, len }) = self.from.frames.pop() else {
            return Err(Stop::Bad);
        };
        self.from.objects[id] = answer;
        match ask {
            Ask::Error if self.input.eat(tag::ERROR_CAUSE) => {
                self.from.frames.push(Reading::Error { id, cause: Val::HOLE });
                let have = self.open()?;
                return self.run(have);
            }
            Ask::Error if !self.input.eat(tag::ERROR_END) => return Err(Stop::Bad),
            Ask::Resizable => {
                if let Some(bytes) = self.heap.buffer_bytes_mut(answer) {
                    bytes[..len].copy_from_slice(&self.input.bytes[from..from + len]);
                }
            }
            _ => {}
        }
        let have = self.done(answer)?;
        self.run(have)
    }

    /// Gives `value`, just read, to what holds it.
    fn place(&mut self, value: Val) -> Step<()> {
        match self.from.frames.last_mut() {
            Some(Reading::Object { .. }) => self.from.values.push(value),
            Some(Reading::Dense { array, at, .. }) => {
                let (array, i) = (*array, *at);
                *at += 1;
                self.element(array, i, value)?;
            }
            Some(Reading::Members { array, key, index, count, .. }) => {
                *count += 1;
                let (array, key, index) = (*array, *key, *index);
                match index {
                    Some(i) => self.element(array, i, value)?,
                    None => {
                        self.heap.define_data(self.pool, array, key, value)?;
                    }
                }
            }
            Some(Reading::Map { store, key, count, map, .. }) => {
                if *map && *key == Val::HOLE {
                    *key = value;
                    return Ok(());
                }
                *count += 1;
                let (store, key) = (*store, if *map { std::mem::replace(key, Val::HOLE) } else { value });
                self.heap.collection_set(self.pool, store, key, value)?;
            }
            Some(Reading::Error { cause, .. }) => *cause = value,
            _ => return Err(Stop::Bad),
        }
        Ok(())
    }

    /// The structure so far of the object being read.
    fn set_shape(&mut self, now: u32) {
        if let Some(Reading::Object { shape, .. }) = self.from.frames.last_mut() {
            *shape = now;
        }
    }

    /// Sets element `i` of an array made here, which a host object may have changed since.
    fn element(&mut self, array: Val, i: u32, value: Val) -> Step<()> {
        if let V::Array(index) = array.unpack()
            && let Some(rec) = self.heap.arrays.get(index).copied()
            && i < rec.len
        {
            self.heap.slots.data[(rec.start + i) as usize] = value;
            return Ok(());
        }
        let key = self.heap.key(self.pool, Val::num(f64::from(i)))?;
        self.heap.define_data(self.pool, array, key, value)?;
        Ok(())
    }

    /// Goes on with the innermost value being read: itself when that was all, else the next
    /// one it holds, if that is there at once.
    fn advance(&mut self) -> Step<Option<Val>> {
        let Some(frame) = self.from.frames.last() else {
            return Err(Stop::Bad);
        };
        match *frame {
            Reading::Object { object, mut shape, first } => {
                while let Some(atom) = self.expected(shape) {
                    shape = self.heap.shapes.add_with(shape, atom, shape::DATA);
                    match self.simple()? {
                        Some(value) => self.from.values.push(value),
                        None => {
                            self.set_shape(shape);
                            return self.open();
                        }
                    }
                }
                self.set_shape(shape);
                if self.input.eat(tag::OBJECT_END) {
                    self.from.frames.pop();
                    if self.input.varint() != Some((self.from.values.len() - first) as u32) {
                        return Err(Stop::Bad);
                    }
                    self.heap.fill_object(object, shape, &self.from.values[first..])?;
                    self.from.values.truncate(first);
                    return Ok(Some(object));
                }
                let (atom, _) = self.key()?;
                if self.heap.shapes.property(shape, atom).is_some() {
                    return Err(Stop::Bad);
                }
                let next = self.heap.shapes.add_with(shape, atom, shape::DATA);
                self.set_shape(next);
                self.open()
            }
            Reading::Dense { array, mut at, len } => {
                while at < len {
                    let value = match self.simple()? {
                        Some(value) => value,
                        None if self.input.eat(tag::HOLE) => {
                            if let V::Array(index) = array.unpack() {
                                self.heap.arrays.items[index as usize].flags |= HOLEY;
                            }
                            Val::HOLE
                        }
                        None => break,
                    };
                    self.element(array, at, value)?;
                    at += 1;
                }
                if at < len {
                    if let Some(Reading::Dense { at: place, .. }) = self.from.frames.last_mut() {
                        *place = at;
                    }
                    return self.open();
                }
                self.from.frames.pop();
                self.from.frames.push(Reading::Members { array, key: 0, index: None, count: 0, len, dense: true });
                Ok(None)
            }
            Reading::Members { array, count, len, dense, .. } => {
                if self.input.eat(if dense { tag::DENSE_END } else { tag::SPARSE_END }) {
                    self.from.frames.pop();
                    let (members, length) = (self.input.varint(), self.input.varint());
                    return if members == Some(count) && length == Some(len) { Ok(Some(array)) } else { Err(Stop::Bad) };
                }
                let (atom, place) = self.key()?;
                let place = place.filter(|&place| place < len);
                let taken = match (place, array.unpack()) {
                    (Some(place), V::Array(index)) => {
                        self.heap.elements(index).get(place as usize).is_some_and(|&item| item != Val::HOLE)
                    }
                    _ => self.heap.own_flags(self.pool, array, atom)?.is_some(),
                };
                if taken {
                    return Err(Stop::Bad);
                }
                if let Some(Reading::Members { key, index, .. }) = self.from.frames.last_mut() {
                    (*key, *index) = (atom, place);
                }
                self.open()
            }
            Reading::Map { object, key, count, map, .. } => {
                if key == Val::HOLE && self.input.eat(if map { tag::MAP_END } else { tag::SET_END }) {
                    self.from.frames.pop();
                    let written = if map { count.wrapping_mul(2) } else { count };
                    return if self.input.varint() == Some(written) { Ok(Some(object)) } else { Err(Stop::Bad) };
                }
                self.open()
            }
            Reading::Error { id, cause } => {
                self.from.frames.pop();
                if !self.input.eat(tag::ERROR_END) {
                    return Err(Stop::Bad);
                }
                self.ask(Ask::Cause, [self.from.objects[id], cause, Val::UNDEFINED], id, 0, 0)
            }
            Reading::Start | Reading::Asked { .. } => Err(Stop::Bad),
        }
    }

    /// The atom of the next key, if it is what every earlier object with structure `shape`
    /// gained next: then neither its name nor its place has to be looked up.
    fn expected(&mut self, shape: u32) -> Option<u32> {
        let atom = self.heap.shapes.only_next(shape)?;
        let name = self.heap.atoms.name(self.pool, atom);
        let bytes = self.input.bytes.get(self.input.at..)?;
        if name.len() >= 0x80 || bytes.first() != Some(&tag::ONE_BYTE) || bytes.get(1) != Some(&(name.len() as u8)) {
            return None;
        }
        let text = bytes.get(2..2 + name.len())?;
        if !text.iter().zip(name).all(|(&byte, &unit)| u16::from(byte) == unit) || self.heap.is_symbol_atom(atom) {
            return None;
        }
        self.input.at += 2 + name.len();
        Some(atom)
    }

    /// A key: a string or a number, as an atom and, when it is one, an array index.
    fn key(&mut self) -> Step<(u32, Option<u32>)> {
        if !matches!(
            self.input.peek(),
            Some(tag::INT | tag::UINT | tag::DOUBLE | tag::ONE_BYTE | tag::TWO_BYTE | tag::UTF8)
        ) {
            return Err(Stop::Bad);
        }
        let key = self.open()?.ok_or(Stop::Bad)?;
        let atom = self.heap.key(self.pool, key)?;
        let index = match key.as_num() {
            Some(n) => Some(n as u32).filter(|&i| f64::from(i) == n && i != u32::MAX),
            None => index_name(self.heap.atoms.name(self.pool, atom)),
        };
        Ok((atom, index))
    }

    /// The string whose tag is `tag`, if it is one's.
    fn text(&mut self, tag: u8) -> Step<Val> {
        let len = self.input.varint().ok_or(Stop::Bad)? as usize;
        if tag == tag::TWO_BYTE && len % 2 != 0 {
            return Err(Stop::Bad);
        }
        let start = self.input.raw(len).ok_or(Stop::Bad)?;
        let bytes = &self.input.bytes[start..start + len];
        Ok(match tag {
            tag::ONE_BYTE => self.heap.alloc_bytes(bytes)?,
            tag::TWO_BYTE => {
                let text: Vec<u16> = bytes.chunks_exact(2).map(|unit| u16::from_le_bytes([unit[0], unit[1]])).collect();
                self.heap.alloc_str(&text)?
            }
            tag::UTF8 if bytes.is_ascii() => self.heap.alloc_bytes(bytes)?,
            tag::UTF8 => {
                let text: Vec<u16> = String::from_utf8_lossy(bytes).encode_utf16().collect();
                self.heap.alloc_str(&text)?
            }
            _ => return Err(Stop::Bad),
        })
    }

    fn string(&mut self) -> Step<Val> {
        let tag = self.input.tag().ok_or(Stop::Bad)?;
        self.text(tag)
    }

    /// Numbers a new object.
    fn number(&mut self, object: Val) -> usize {
        self.from.objects.push(object);
        self.from.objects.len() - 1
    }

    /// Reads the next value if it is one of the plain ones that lists are mostly made of.
    #[inline]
    fn simple(&mut self) -> Step<Option<Val>> {
        let start = self.input.at;
        let value = match self.input.byte() {
            Some(tag::INT) => match self.input.varint() {
                Some(n) => Val::num(f64::from((n >> 1) as i32 ^ -((n & 1) as i32))),
                None => return Err(Stop::Bad),
            },
            Some(tag::DOUBLE) => Val::num(self.input.double().ok_or(Stop::Bad)?),
            Some(tag::ONE_BYTE) => self.text(tag::ONE_BYTE)?,
            Some(tag::TRUE) => Val::TRUE,
            Some(tag::FALSE) => Val::FALSE,
            _ => {
                self.input.at = start;
                return Ok(None);
            }
        };
        Ok(Some(value))
    }

    /// Reads the next value: itself, or nothing when it holds others, which are then next.
    fn open(&mut self) -> Step<Option<Val>> {
        let mut tag = self.input.tag().ok_or(Stop::Bad)?;
        // How many objects there are, which V8 ignores too.
        while tag == tag::VERIFY_COUNT {
            self.input.varint().ok_or(Stop::Bad)?;
            tag = self.input.tag().ok_or(Stop::Bad)?;
        }
        Ok(Some(match tag {
            tag::UNDEFINED => Val::UNDEFINED,
            tag::NULL => Val::NULL,
            tag::TRUE => Val::TRUE,
            tag::FALSE => Val::FALSE,
            tag::INT => {
                let n = self.input.varint().ok_or(Stop::Bad)?;
                Val::num(f64::from((n >> 1) as i32 ^ -((n & 1) as i32)))
            }
            tag::UINT => Val::num(f64::from(self.input.varint().ok_or(Stop::Bad)?)),
            tag::DOUBLE => Val::num(self.input.double().ok_or(Stop::Bad)?),
            tag::BIGINT => {
                let n = self.input.bigint().ok_or(Stop::Bad)?;
                self.heap.bigint(n)
            }
            tag::ONE_BYTE | tag::TWO_BYTE | tag::UTF8 => self.text(tag)?,
            tag::REFERENCE => {
                let id = self.input.varint().ok_or(Stop::Bad)?;
                let known = self.from.objects.get(id as usize).copied().filter(|&object| object != Val::HOLE);
                return self.done(known.ok_or(Stop::Bad)?);
            }
            tag::OBJECT => {
                let object = self.heap.new_object(0)?;
                self.number(object);
                let (shape, first) = (self.heap.object_root, self.from.values.len());
                self.from.frames.push(Reading::Object { object, shape, first });
                return Ok(None);
            }
            tag::DENSE | tag::SPARSE => {
                let dense = tag == tag::DENSE;
                let len = self.input.varint().ok_or(Stop::Bad)?;
                if len > super::MAX_ARRAY || dense && len as usize > self.input.left() {
                    return Err(Stop::Bad);
                }
                let blank = if dense { Val::UNDEFINED } else { Val::HOLE };
                let array = self.heap.new_array((0..len as usize).map(|_| blank))?;
                if !dense && len != 0 && let V::Array(index) = array.unpack() {
                    self.heap.arrays.items[index as usize].flags |= HOLEY;
                }
                self.number(array);
                self.from.frames.push(if dense {
                    Reading::Dense { array, at: 0, len }
                } else {
                    Reading::Members { array, key: 0, index: None, count: 0, len, dense }
                });
                return Ok(None);
            }
            tag::MAP | tag::SET => {
                let map = tag == tag::MAP;
                let store = self.heap.collection_new(if map { 2 } else { 1 })?;
                let object = self.heap.made_as(if map { PLAIN_MAP } else { PLAIN_SET }, store)?;
                self.number(object);
                self.from.frames.push(Reading::Map { object, store, key: Val::HOLE, count: 0, map });
                return Ok(None);
            }
            tag::DATE => {
                // TimeClip.
                let time = self.input.double().ok_or(Stop::Bad)?.trunc() + 0.0;
                let time = if time.abs() > 8.64e15 { f64::NAN } else { time };
                let date = self.heap.made_as(PLAIN_DATE, Val::num(time))?;
                self.number(date);
                date
            }
            tag::TRUE_OBJECT | tag::FALSE_OBJECT | tag::NUMBER_OBJECT | tag::BIGINT_OBJECT | tag::STRING_OBJECT => {
                let held = match tag {
                    tag::TRUE_OBJECT => Val::TRUE,
                    tag::FALSE_OBJECT => Val::FALSE,
                    tag::NUMBER_OBJECT => Val::num(self.input.double().ok_or(Stop::Bad)?),
                    tag::BIGINT_OBJECT => {
                        let n = self.input.bigint().ok_or(Stop::Bad)?;
                        self.heap.bigint(n)
                    }
                    _ => self.string()?,
                };
                let id = self.number(Val::HOLE);
                return self.ask(Ask::Box, [held, Val::UNDEFINED, Val::UNDEFINED], id, 0, 0);
            }
            tag::REGEXP => {
                let source = self.string()?;
                let bits = u64::from(self.input.varint().ok_or(Stop::Bad)?);
                if bits & !FLAG_BITS.iter().map(|(_, bit)| bit).sum::<u64>() != 0 {
                    return Err(Stop::Bad);
                }
                let mut flags: Vec<u8> = FLAG_BITS.iter().filter(|(_, bit)| bits & bit != 0).map(|&(flag, _)| flag).collect();
                flags.sort_unstable();
                let flags = self.heap.alloc_bytes(&flags)?;
                let id = self.number(Val::HOLE);
                return self.ask(Ask::RegExp, [source, flags, Val::UNDEFINED], id, 0, 0);
            }
            tag::BUFFER => {
                let len = self.input.varint().ok_or(Stop::Bad)? as usize;
                let start = self.input.raw(len).ok_or(Stop::Bad)?;
                let buffer = self.heap.host_buffer(len, false)?.ok_or(Stop::Bad)?;
                if let Some(bytes) = self.heap.buffer_bytes_mut(buffer) {
                    bytes[..len].copy_from_slice(&self.input.bytes[start..start + len]);
                }
                self.number(buffer);
                return self.done(buffer);
            }
            tag::RESIZABLE => {
                let len = self.input.varint().ok_or(Stop::Bad)? as usize;
                let most = self.input.varint().ok_or(Stop::Bad)? as usize;
                if len > most {
                    return Err(Stop::Bad);
                }
                let start = self.input.raw(len).ok_or(Stop::Bad)?;
                let id = self.number(Val::HOLE);
                return self.ask(Ask::Resizable, [Val::num(len as f64), Val::num(most as f64), Val::UNDEFINED], id, start, len);
            }
            tag::TRANSFERRED => {
                let id = self.input.varint().ok_or(Stop::Bad)?;
                let buffer = self.from.transferred.get(&id).copied().ok_or(Stop::Bad)?;
                self.number(buffer);
                return self.done(buffer);
            }
            tag::SHARED => {
                let shared = self.input.varint().ok_or(Stop::Bad)?;
                let id = self.number(Val::HOLE);
                return self.ask(Ask::Shared, [Val::num(f64::from(shared)), Val::UNDEFINED, Val::UNDEFINED], id, 0, 0);
            }
            tag::HOST => {
                let id = self.number(Val::HOLE);
                return self.ask(Ask::Host, [Val::UNDEFINED; 3], id, 0, 0);
            }
            tag::ERROR => {
                // Its parts have an order, and any may be missing.
                let id = self.number(Val::HOLE);
                let class = self.input.peek().filter(|tag| ERROR_CLASSES.contains(tag)).unwrap_or(0);
                if class != 0 {
                    self.input.tag();
                }
                let message = if self.input.eat(tag::ERROR_MESSAGE) { self.string()? } else { Val::UNDEFINED };
                let stack = if self.input.eat(tag::ERROR_STACK) { self.string()? } else { Val::UNDEFINED };
                return self.ask(Ask::Error, [Val::num(f64::from(class)), message, stack], id, 0, 0);
            }
            _ => return Err(Stop::Bad),
        }))
    }

    /// `value`, or the view over it that follows when it is a buffer.
    fn done(&mut self, value: Val) -> Step<Option<Val>> {
        let Some(size) = self.heap.buffer_len(value).filter(|_| self.input.peek() == Some(tag::VIEW)) else {
            return Ok(Some(value));
        };
        self.input.tag();
        let kind = self.input.varint().ok_or(Stop::Bad)?;
        let offset = self.input.varint().ok_or(Stop::Bad)? as usize;
        let len = self.input.varint().ok_or(Stop::Bad)? as usize;
        let flags = if self.from.version >= 14 { self.input.varint().ok_or(Stop::Bad)? } else { 0 };
        let kind = match VIEW_TAGS.iter().position(|&tag| u32::from(tag) == kind) {
            Some(code) => ElementKind::from_code(code as u8),
            None if kind == u32::from(DATA_VIEW_TAG) => None,
            None => return Err(Stop::Bad),
        };
        let each = kind.map_or(1, ElementKind::size);
        let resizes = self.heap.buffer_most(self.pool, value)?.is_some();
        if offset > size
            || len > size - offset
            || offset % each != 0
            || len % each != 0
            || (flags & RESIZES != 0) != resizes
            || flags & TRACKS != 0 && !resizes
        {
            return Err(Stop::Bad);
        }
        if flags & TRACKS != 0 {
            let id = self.number(Val::HOLE);
            let code = f64::from(kind.map_or(DATA_VIEW, ElementKind::code));
            return self.ask(Ask::Tracking, [Val::num(code), value, Val::num(offset as f64)], id, 0, 0);
        }
        let view = self.heap.host_view(kind, value, offset, len / each, None)?.ok_or(Stop::Bad)?;
        self.number(view);
        Ok(Some(view))
    }
}

/// What `serialize(op, serializer, a, b)` does, as `node:v8` numbers it.
mod write_op {
    pub const ATTACH: u32 = 0;
    /// `a`: the value; `b`: where to put a question (see [super::Heap::asked]).
    pub const VALUE: u32 = 1;
    /// `a`: the answer; `b` as before.
    pub const ANSWER: u32 = 2;
    pub const DROP: u32 = 3;
    pub const HEADER: u32 = 4;
    pub const UINT32: u32 = 5;
    pub const UINT64: u32 = 6;
    pub const DOUBLE: u32 = 7;
    pub const BYTES: u32 = 8;
    pub const HOST_VIEWS: u32 = 9;
    pub const TRANSFER: u32 = 10;
    /// `a`: the prototype of the buffer.
    pub const RELEASE: u32 = 11;
}

/// What `deserialize(op, deserializer, a, b)` does.
mod read_op {
    /// `a`: a view of the bytes.
    pub const ATTACH: u32 = 0;
    pub const VALUE: u32 = 1;
    pub const ANSWER: u32 = 2;
    pub const DROP: u32 = 3;
    pub const HEADER: u32 = 4;
    pub const UINT32: u32 = 5;
    pub const UINT64: u32 = 6;
    pub const DOUBLE: u32 = 7;
    pub const BYTES: u32 = 8;
    pub const VERSION: u32 = 9;
    pub const TRANSFER: u32 = 10;
}

impl Heap {
    /// The atoms of a `RegExp`'s matcher, source and flags.
    fn regexp_atoms(&self) -> Option<[u32; 3]> {
        let made = self.intrinsics[PLAIN_REGEXP].as_object()?;
        let properties = self.shapes.properties(self.objects.get(made)?.shape);
        // The first is `lastIndex`.
        match properties[..] {
            [_, (matcher, _), (source, _), (flags, _)] => Some([matcher, source, flags]),
            _ => None,
        }
    }

    /// A new object like intrinsic `which`, which holds one value: a `Date`, `Map` or `Set`.
    fn made_as(&mut self, which: usize, held: Val) -> Result<Val, RunError> {
        let object = self.new_object(1)?;
        if !self.fill(object, self.intrinsics[which], &[held])? {
            return Err(RunError::Fault(Fault::NotObject));
        }
        Ok(object)
    }

    /// How long `ArrayBuffer` `value` may become, if it resizes.
    fn buffer_most(&mut self, pool: Pool<'_>, value: Val) -> Result<Option<usize>, RunError> {
        let Some(store) = self.intrinsic_weak_store(BUFFER_MAX_BYTES, WEAK_MAP_STORE)? else {
            return Ok(None);
        };
        Ok(self.collection_get(pool, store, value)?.as_num().map(|most| most as usize))
    }

    /// Gives the empty object `object` structure `shape`, whose properties have `values`.
    fn fill_object(&mut self, object: Val, shape: u32, values: &[Val]) -> Result<(), RunError> {
        let V::Object(index) = object.unpack() else {
            return Err(RunError::Fault(Fault::NotObject));
        };
        let mut rec = self.object(index)?;
        if (rec.capacity as usize) < values.len() {
            rec = self.widen(index, rec, 0, values.len())?;
        }
        self.slots.data[rec.start as usize..rec.start as usize + values.len()].copy_from_slice(values);
        self.restructure(index, shape);
        Ok(())
    }

    /// What a stopped run gives: `into`, with the question in it.
    fn asked(&mut self, into: Val, ask: Ask, with: [Val; 3]) -> Result<Val, RunError> {
        if let V::Array(index) = into.unpack()
            && self.elements(index).len() == 4
        {
            let [a, b, c] = with;
            self.put_elements(index, &[Val::num(f64::from(ask as u8)), a, b, c]);
        }
        Ok(into)
    }

    /// `serialize(op, serializer, a, b)`. A value gives undefined once it is written, and
    /// `false` is for a `serializer` that is none.
    pub(crate) fn serialize(&mut self, pool: Pool<'_>, op: u32, holder: Val, a: Val, b: Val) -> Result<Val, RunError> {
        if op == write_op::ATTACH {
            return Ok(Val::bool(self.attach_serial(holder, Serial::Writer(Writer::default()))));
        }
        let Some(mut serial) = self.take_serial(holder) else {
            return Ok(Val::FALSE);
        };
        let result = match &mut *serial {
            Serial::Writer(writer) => self.write_op(pool, op, writer, a, b),
            Serial::Reader(_) => Ok(Val::FALSE),
        };
        self.put_serial(holder, serial);
        result
    }

    fn write_op(&mut self, pool: Pool<'_>, op: u32, writer: &mut Writer, a: Val, b: Val) -> Result<Val, RunError> {
        let word = |value: Val| value.as_num().map_or(0, crate::native::to_uint32);
        match op {
            write_op::VALUE | write_op::ANSWER => {
                let mut layouts = std::mem::take(&mut self.layouts);
                if layouts.keys.len() > MAX_KEYS {
                    layouts.clear();
                }
                let mut write = Write { heap: self, pool, to: writer, layouts, plain_proto: NO_PROTO };
                let done = if op == write_op::VALUE {
                    write.to.frames.push(Writing::Start);
                    write.value(a).and_then(|()| write.run())
                } else {
                    write.answer(a)
                };
                self.layouts = write.layouts;
                return match done {
                    Ok(()) => Ok(Val::UNDEFINED),
                    Err(Stop::Ask(ask, with)) => self.asked(b, ask, with),
                    Err(Stop::Run(error)) => Err(error),
                    Err(Stop::Bad) => Ok(Val::FALSE),
                };
            }
            write_op::DROP => while writer.frames.pop().is_some_and(|frame| !matches!(frame, Writing::Start)) {},
            write_op::HEADER => writer.out.put(&[tag::VERSION, VERSION as u8]),
            write_op::UINT32 => put_varint(&mut writer.out, word(a).into()),
            write_op::UINT64 => put_varint(&mut writer.out, u64::from(word(a)) << 32 | u64::from(word(b))),
            write_op::DOUBLE => writer.out.put(&a.as_num().unwrap_or(f64::NAN).to_le_bytes()),
            write_op::BYTES => {
                if let Some(view) = self.view(a) {
                    writer.out.put(self.view_bytes(&view));
                }
            }
            write_op::HOST_VIEWS => writer.views_hosted = a.truthy(),
            write_op::TRANSFER => {
                writer.transferred.insert(b.raw_bits(), (b, word(a)));
            }
            write_op::RELEASE => {
                let Bytes { mut words, len } = std::mem::take(&mut writer.out);
                words.truncate(len.div_ceil(8));
                let buffer = self.host_buffer_of(words, len)?.unwrap_or(Val::UNDEFINED);
                return Ok(self.host_view(Some(ElementKind::Uint8), buffer, 0, len, Some(a))?.unwrap_or(Val::UNDEFINED));
            }
            _ => return Err(RunError::Fault(Fault::UnknownNativeId)),
        }
        Ok(Val::UNDEFINED)
    }

    /// `deserialize(op, deserializer, a, b)`: what was read, or undefined when it is not
    /// there. A value that is not one gives `deserializer` itself.
    pub(crate) fn deserialize(&mut self, pool: Pool<'_>, op: u32, holder: Val, a: Val, b: Val) -> Result<Val, RunError> {
        if op == read_op::ATTACH {
            return Ok(Val::bool(self.attach_serial(holder, Serial::Reader(Reader::new(a)))));
        }
        let Some(mut serial) = self.take_serial(holder) else {
            return Ok(Val::UNDEFINED);
        };
        let result = match &mut *serial {
            Serial::Reader(reader) => match self.view(reader.source) {
                Some(view) => {
                    // Taken out of the heap, which grows as they are read.
                    let lent = self.lend(view.buffer);
                    let start = view.offset as usize;
                    let end = start + view.length as usize * ElementKind::from_code(view.kind).map_or(1, ElementKind::size);
                    let input = Input { bytes: lent.bytes().get(start..end).unwrap_or(&[]), at: reader.at };
                    let result = self.read_op(pool, op, (reader, input), holder, a, b);
                    self.give_back(view.buffer, lent);
                    result
                }
                None => Ok(Val::UNDEFINED),
            },
            Serial::Writer(_) => Ok(Val::UNDEFINED),
        };
        self.put_serial(holder, serial);
        result
    }

    fn read_op(
        &mut self,
        pool: Pool<'_>,
        op: u32,
        (reader, mut input): (&mut Reader, Input<'_>),
        holder: Val,
        a: Val,
        b: Val,
    ) -> Result<Val, RunError> {
        let read = match op {
            read_op::VALUE | read_op::ANSWER => {
                let mut read = Read { heap: self, pool, from: reader, input };
                let done = if op == read_op::VALUE {
                    read.from.frames.push(Reading::Start);
                    match read.open() {
                        Ok(have) => read.run(have),
                        Err(stop) => Err(stop),
                    }
                } else {
                    read.answer(a)
                };
                read.from.at = read.input.at;
                return match done {
                    Ok(value) => Ok(value),
                    Err(Stop::Ask(ask, with)) => self.asked(b, ask, with),
                    Err(Stop::Run(error)) => Err(error),
                    Err(Stop::Bad) => Ok(holder),
                };
            }
            read_op::DROP => {
                while let Some(frame) = reader.frames.pop() {
                    match frame {
                        Reading::Start => break,
                        Reading::Object { first, .. } => reader.values.truncate(first),
                        _ => {}
                    }
                }
                None
            }
            read_op::HEADER => match input.header(reader.version) {
                Some(version) => {
                    reader.version = version;
                    (version >= OLDEST).then_some(Val::TRUE)
                }
                None => None,
            },
            read_op::UINT32 => input.varint().map(|n| Val::num(f64::from(n))),
            read_op::UINT64 => match input.varint64() {
                Some(n) => Some(self.new_array([(n >> 32) as u32, n as u32].map(|half| Val::num(f64::from(half))).into_iter())?),
                None => None,
            },
            read_op::DOUBLE => input.double().map(Val::num),
            read_op::BYTES => {
                let len = a.as_num().filter(|&len| len >= 0.0);
                len.and_then(|len| input.raw(len as usize)).map(|start| Val::num(start as f64))
            }
            read_op::VERSION => Some(Val::num(f64::from(reader.version))),
            read_op::TRANSFER => {
                reader.transferred.insert(a.as_num().map_or(0, crate::native::to_uint32), b);
                None
            }
            _ => return Err(RunError::Fault(Fault::UnknownNativeId)),
        };
        reader.at = input.at;
        Ok(read.unwrap_or(Val::UNDEFINED))
    }
}
