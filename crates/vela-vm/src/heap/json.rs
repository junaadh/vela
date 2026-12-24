//! JSON parsing, quoting and compact serialization of plain data. The prelude
//! (builtins/json.ts) handles revivers, replacers, toJSON and indentation.

use std::ops::Range;

use super::Heap;
use crate::shape;
use crate::value::{Pool, TO_JSON, Units, V, Val, View, is_narrow, run_while, units};
use crate::{FastMap, RunError};

/// Nesting deeper than this is a `RangeError` rather than a native stack overflow.
const MAX_DEPTH: usize = 5000;

/// What went wrong reading JSON text.
enum Problem {
    /// It is not JSON: [vela_ir::json::error] says why.
    Syntax,
    TooDeep,
}

/// A code unit of JSON text as the text's string stores it.
trait Unit: Copy + Into<u16> {
    fn units(text: &[Self]) -> Units<'_>;

    /// How many of `text`, from the first on, are written as they are: no control character,
    /// `"` or `\`, nor with `SURROGATES` half of a pair.
    fn plain<const SURROGATES: bool>(text: &[Self]) -> usize;
}

/// Every lane of `word` that is zero, as its highest bit. Exact up to the first one.
/// `ONES` is 1 in every lane.
const fn zeros<const ONES: u64>(word: u64) -> u64 {
    word.wrapping_sub(ONES) & !word & (ONES << (u64::BITS / ONES.count_ones() - 1))
}

/// Every lane of `word` that JSON text escapes, as `zeros` gives them.
const fn special<const ONES: u64>(word: u64) -> u64 {
    let control = word.wrapping_sub(ONES * 0x20) & !word & (ONES << (u64::BITS / ONES.count_ones() - 1));
    control | zeros::<ONES>(word ^ (ONES * 0x22)) | zeros::<ONES>(word ^ (ONES * 0x5C))
}

impl Unit for u8 {
    fn units(text: &[u8]) -> Units<'_> {
        Units::One(text)
    }

    #[inline]
    fn plain<const SURROGATES: bool>(text: &[u8]) -> usize {
        let holds = |unit: u8| unit >= 0x20 && unit != b'"' && unit != b'\\';
        let Some(first) = text.first_chunk() else {
            return text.iter().take_while(|&&unit| holds(unit)).count();
        };
        // Most runs are short.
        match special::<0x0101_0101_0101_0101>(u64::from_le_bytes(*first)) {
            0 => 8 + run_while(&text[8..], holds),
            found => found.trailing_zeros() as usize / 8,
        }
    }
}

impl Unit for u16 {
    fn units(text: &[u16]) -> Units<'_> {
        Units::Two(text)
    }

    #[inline]
    fn plain<const SURROGATES: bool>(text: &[u16]) -> usize {
        const ONES: u64 = 0x0001_0001_0001_0001;
        let holds = |unit: u16| unit >= 0x20 && unit != 0x22 && unit != 0x5C && !(SURROGATES && unit & 0xF800 == 0xD800);
        let mut at = 0;
        // Most runs are short.
        while at < 8
            && let Some(&[a, b, c, d]) = text[at..].first_chunk()
        {
            let word = u64::from(a) | u64::from(b) << 16 | u64::from(c) << 32 | u64::from(d) << 48;
            let half = if SURROGATES { zeros::<ONES>(word & (ONES * 0xF800) ^ (ONES * 0xD800)) } else { 0 };
            match special::<ONES>(word) | half {
                0 => at += 4,
                found => return at + found.trailing_zeros() as usize / 16,
            }
        }
        at + run_while(&text[at..], holds)
    }
}

/// What a string in JSON text says.
enum Text<'a, T> {
    Plain(&'a [T]),
    Escaped(Vec<u16>),
}

impl<T: Unit> Text<'_, T> {
    fn units(&self) -> Units<'_> {
        match self {
            Text::Plain(text) => T::units(text),
            Text::Escaped(text) => Units::Two(text),
        }
    }
}

struct Reader<'a, T> {
    units: &'a [T],
    at: usize,
    /// Whether to record each value's source text for a reviver's `context`.
    sources: bool,
    /// The items and property values so far of the arrays and objects it is inside.
    values: Vec<Val>,
    /// For the next string with escapes.
    unescaped: Vec<u16>,
}

impl<'a, T: Unit> Reader<'a, T> {
    fn peek(&self) -> Option<u16> {
        self.units.get(self.at).map(|&unit| unit.into())
    }

    fn white(&mut self) {
        while matches!(self.peek(), Some(0x20 | 0x09 | 0x0A | 0x0D)) {
            self.at += 1;
        }
    }

    fn expect(&mut self, unit: u8) -> Result<(), Problem> {
        if self.peek() == Some(u16::from(unit)) {
            self.at += 1;
            Ok(())
        } else {
            Err(Problem::Syntax)
        }
    }

    fn literal(&mut self, word: &str) -> Result<(), Problem> {
        for byte in word.bytes() {
            self.expect(byte)?;
        }
        Ok(())
    }

    fn string(&mut self) -> Result<Text<'a, T>, Problem> {
        self.expect(b'"')?;
        let start = self.at;
        let mut run = start;
        let mut out = std::mem::take(&mut self.unescaped);
        out.clear();
        // Text with escapes has one every few units: a short piece is eight, cut to length.
        let add = |out: &mut Vec<u16>, from: usize, to: usize| match self.units[from..].first_chunk::<8>() {
            Some(piece) if to - from <= 8 => {
                let len = out.len() + to - from;
                out.extend_from_slice(&piece.map(T::into));
                out.truncate(len);
            }
            _ => out.extend(self.units[from..to].iter().map(|&unit| -> u16 { unit.into() })),
        };
        loop {
            let Some(unit) = self.peek() else {
                return Err(Problem::Syntax);
            };
            match unit {
                0x22 => {
                    let end = self.at;
                    self.at += 1;
                    if run == start {
                        return Ok(Text::Plain(&self.units[run..end]));
                    }
                    add(&mut out, run, end);
                    return Ok(Text::Escaped(out));
                }
                0x5C => {
                    add(&mut out, run, self.at);
                    self.at += 1;
                    let Some(escape) = self.peek() else {
                        return Err(Problem::Syntax);
                    };
                    let decoded = match escape {
                        0x22 | 0x5C | 0x2F => escape,
                        0x62 => 0x08,
                        0x66 => 0x0C,
                        0x6E => 0x0A,
                        0x72 => 0x0D,
                        0x74 => 0x09,
                        0x75 => {
                            let mut value = 0u16;
                            for _ in 0..4 {
                                self.at += 1;
                                let digit = self
                                    .peek()
                                    .and_then(|d| char::from_u32(u32::from(d)))
                                    .and_then(|d| d.to_digit(16))
                                    .ok_or_else(|| Problem::Syntax)?;
                                value = value * 16 + digit as u16;
                            }
                            value
                        }
                        _ => return Err(Problem::Syntax),
                    };
                    out.push(decoded);
                    self.at += 1;
                    run = self.at;
                }
                // Control characters must be escaped.
                0x00..=0x1F => return Err(Problem::Syntax),
                _ => self.at += T::plain::<false>(&self.units[self.at..]),
            }
        }
    }

    fn number(&mut self) -> Result<f64, Problem> {
        let start = self.at;
        if self.peek() == Some(u16::from(b'-')) {
            self.at += 1;
        }
        let digits = |reader: &mut Self| {
            let from = reader.at;
            while matches!(reader.peek(), Some(0x30..=0x39)) {
                reader.at += 1;
            }
            reader.at - from
        };
        match self.peek() {
            Some(0x30) => self.at += 1,
            Some(0x31..=0x39) => {
                digits(self);
            }
            _ => return Err(Problem::Syntax),
        }
        if self.peek() == Some(u16::from(b'.')) {
            self.at += 1;
            if digits(self) == 0 {
                return Err(Problem::Syntax);
            }
        }
        if matches!(self.peek(), Some(0x65 | 0x45)) {
            self.at += 1;
            if matches!(self.peek(), Some(0x2B | 0x2D)) {
                self.at += 1;
            }
            if digits(self) == 0 {
                return Err(Problem::Syntax);
            }
        }
        // Short integer tokens fit exactly in a double, including negative zero.
        let token = &self.units[start..self.at];
        let unit = |&unit: &T| -> u16 { unit.into() };
        let negative = unit(&token[0]) == u16::from(b'-');
        let digits = &token[usize::from(negative)..];
        if digits.len() <= 15 && digits.iter().map(unit).all(|d| matches!(d, 0x30..=0x39)) {
            let n = digits.iter().map(unit).fold(0u64, |n, d| n * 10 + u64::from(d - 0x30)) as f64;
            return Ok(if negative { -n } else { n });
        }
        let text: String = token.iter().map(unit).map(|digit| digit as u8 as char).collect();
        Ok(text.parse().unwrap_or(f64::NAN))
    }
}

impl Heap {
    /// The next value, and with `reader.sources` its record: for a primitive
    /// `[source, value]`, for an array an array of its elements' records, for an object
    /// a null-prototype object of its properties'.
    fn json_value<T: Unit>(
        &mut self,
        pool: Pool<'_>,
        reader: &mut Reader<'_, T>,
        depth: usize,
    ) -> Result<Result<(Val, Val), Problem>, RunError> {
        if depth > MAX_DEPTH {
            return Ok(Err(Problem::TooDeep));
        }
        reader.white();
        let start = reader.at;
        let value = match reader.peek() {
            Some(0x7B) => {
                reader.at += 1;
                // Its structure grows by one property after another; the object itself is
                // made when all are there.
                let mut shape = self.object_root;
                let first = reader.values.len();
                let record = if reader.sources {
                    self.new_object_proto(Val::NULL)?
                } else {
                    Val::UNDEFINED
                };
                reader.white();
                if reader.peek() == Some(u16::from(b'}')) {
                    reader.at += 1;
                    return Ok(Ok((self.new_object(4)?, record)));
                }
                loop {
                    reader.white();
                    let key = match reader.string() {
                        Ok(key) => key,
                        Err(problem) => return Ok(Err(problem)),
                    };
                    reader.white();
                    if let Err(problem) = reader.expect(b':') {
                        return Ok(Err(problem));
                    }
                    let (item, item_record) = match self.json_value(pool, reader, depth + 1)? {
                        Ok(item) => item,
                        Err(problem) => return Ok(Err(problem)),
                    };
                    // CreateDataProperty: `__proto__` is an own property like any other,
                    // and a repeated key keeps its first place with the last value.
                    let expected = self.expected_key(pool, shape, key.units());
                    let atom = expected.unwrap_or_else(|| self.atom(pool, &key.units().wide()));
                    if let Text::Escaped(text) = key {
                        reader.unescaped = text;
                    }
                    match expected.map_or_else(|| self.shapes.property(shape, atom), |_| None) {
                        Some((slot, _)) => reader.values[first + slot as usize] = item,
                        None => {
                            shape = self.shapes.add_with(shape, atom, shape::DATA);
                            reader.values.push(item);
                        }
                    }
                    if reader.sources {
                        self.define(pool, record, atom, item_record, shape::DATA)?;
                    }
                    reader.white();
                    match reader.peek() {
                        Some(0x2C) => reader.at += 1,
                        Some(0x7D) => {
                            reader.at += 1;
                            break;
                        }
                        _ => return Ok(Err(Problem::Syntax)),
                    }
                }
                let object = self.object_of(shape, &reader.values[first..])?;
                reader.values.truncate(first);
                return Ok(Ok((object, record)));
            }
            Some(0x5B) => {
                reader.at += 1;
                let first = reader.values.len();
                let mut records = Vec::new();
                reader.white();
                if reader.peek() == Some(u16::from(b']')) {
                    reader.at += 1;
                } else {
                    loop {
                        match self.json_value(pool, reader, depth + 1)? {
                            Ok((item, record)) => {
                                reader.values.push(item);
                                if reader.sources {
                                    records.push(record);
                                }
                            }
                            Err(problem) => return Ok(Err(problem)),
                        }
                        reader.white();
                        match reader.peek() {
                            Some(0x2C) => reader.at += 1,
                            Some(0x5D) => {
                                reader.at += 1;
                                break;
                            }
                            _ => return Ok(Err(Problem::Syntax)),
                        }
                    }
                }
                let array = self.new_array(reader.values.drain(first..))?;
                let record = if reader.sources {
                    self.new_array(records.into_iter())?
                } else {
                    Val::UNDEFINED
                };
                return Ok(Ok((array, record)));
            }
            Some(0x22) => match reader.string() {
                Ok(text) => {
                    let value = self.alloc_units(text.units())?;
                    if let Text::Escaped(text) = text {
                        reader.unescaped = text;
                    }
                    value
                }
                Err(problem) => return Ok(Err(problem)),
            },
            Some(0x74) => match reader.literal("true") {
                Ok(()) => Val::TRUE,
                Err(problem) => return Ok(Err(problem)),
            },
            Some(0x66) => match reader.literal("false") {
                Ok(()) => Val::FALSE,
                Err(problem) => return Ok(Err(problem)),
            },
            Some(0x6E) => match reader.literal("null") {
                Ok(()) => Val::NULL,
                Err(problem) => return Ok(Err(problem)),
            },
            _ => match reader.number() {
                Ok(n) => Val::num(n),
                Err(problem) => return Ok(Err(problem)),
            },
        };
        let record = if reader.sources {
            let source = self.alloc_units(T::units(&reader.units[start..reader.at]))?;
            self.new_array([source, value].into_iter())?
        } else {
            Val::UNDEFINED
        };
        Ok(Ok((value, record)))
    }

    /// The atom of `key`, if it is what every earlier object with `object`'s structure
    /// gained next, as in a list of records alike: `object` lacks it, and neither its name
    /// nor its place has to be looked up.
    fn expected_key(&self, pool: Pool<'_>, shape: u32, key: Units<'_>) -> Option<u32> {
        // A symbol's atom is named by its description.
        self.shapes.only_next(shape).filter(|&atom| Units::Two(self.atoms.name(pool, atom)) == key && !self.is_symbol_atom(atom))
    }

    /// A new object with structure `shape`, whose properties have `values`.
    fn object_of(&mut self, shape: u32, values: &[Val]) -> Result<Val, RunError> {
        let object = self.new_object(values.len())?;
        if let V::Object(index) = object.unpack() {
            let start = self.object(index)?.start as usize;
            self.slots.data[start..start + values.len()].copy_from_slice(values);
            self.restructure(index, shape);
        }
        Ok(object)
    }

    /// `jsonParse(text, sources)`: `[value]`, with `sources` `[value, record]` (see
    /// `json_value`), or the message of the `SyntaxError` (or, for nesting too deep to
    /// read, `RangeError`) the text is.
    pub(crate) fn json_parse(
        &mut self,
        pool: Pool<'_>,
        text: Val,
        sources: Val,
    ) -> Result<Val, RunError> {
        // A copy: the heap the text is in grows as it is read.
        if let V::Str(s) = text.unpack() {
            let text = units(pool, self, s);
            if let Some(bytes) = text.latin1() {
                let bytes = bytes.to_vec();
                return self.json_read(pool, &bytes, sources.truthy());
            }
        }
        let text = self.to_units(pool, text)?;
        self.json_read(pool, &text, sources.truthy())
    }

    /// `json_parse` of `text`.
    fn json_read<T: Unit>(&mut self, pool: Pool<'_>, text: &[T], sources: bool) -> Result<Val, RunError> {
        let mut reader = Reader { units: text, at: 0, sources, values: Vec::new(), unescaped: Vec::new() };
        let mut outcome = self.json_value(pool, &mut reader, 0)?;
        if outcome.is_ok() {
            reader.white();
            if reader.at < text.len() {
                outcome = Err(Problem::Syntax);
            }
        }
        let message = match outcome {
            Ok((value, record)) if reader.sources => {
                return self.new_array([value, record].into_iter());
            }
            Ok((value, _)) => return self.new_array([value].into_iter()),
            Err(Problem::TooDeep) => "RangeError: JSON nested too deeply".to_string(),
            // Read again, for why: what is not JSON is rare, and the words are long.
            Err(Problem::Syntax) => {
                let why = vela_ir::json::error(&T::units(text).wide())
                    .unwrap_or_else(|| "Unexpected end of JSON input".into());
                format!("SyntaxError: {why}")
            }
        };
        let message: Vec<u16> = message.encode_utf16().collect();
        self.alloc_str(&message)
    }

    /// JSON without calling user code, indented by `space` as `stringify` has it, with an
    /// optional plain property list `replacer`. On a miss the prelude starts from the
    /// original value, so no getter, proxy or toJSON may run here, except a `Date`'s own
    /// (guarded by `DATE_GUARD` / `DATE_VALUE`).
    pub(crate) fn json_plain(
        &mut self,
        pool: Pool<'_>,
        value: Val,
        replacer: Val,
        space: Val,
    ) -> Result<Option<Val>, RunError> {
        if let V::Object(index) = value.unpack()
            && let Some(rec) = self.objects.get(index)
            && self.shapes.property(rec.shape, TO_JSON).is_some()
        {
            return Ok(None);
        }
        let dates = self.intrinsics[super::DATE_GUARD];
        let time = self.intrinsics[super::DATE_VALUE];
        if dates == Val::UNDEFINED || time == Val::UNDEFINED {
            return Ok(None);
        }
        let (dates, time) = (self.untouched(dates), self.key(pool, time)?);
        let (V::Object(object), V::Object(array)) = (
            self.intrinsics[super::OBJECT_PROTO].unpack(),
            self.intrinsics[super::ARRAY_PROTO].unpack(),
        ) else {
            return Ok(None);
        };
        let prototype = self.object(object)?.shape;
        for (index, parent) in [(object, shape::NO_PROTO), (array, object)] {
            let shape = self.object(index)?.shape;
            if self.shapes.proto(shape) != parent || self.shapes.slot(shape, TO_JSON).is_some() {
                return Ok(None);
            }
        }
        let mut bufs = std::mem::take(&mut self.json_buffers);
        if let V::Array(index) = replacer.unpack() {
            bufs.has_list = true;
            let len = self.elements(index).len();
            for i in 0..len {
                let item = self.elements(index)[i];
                let atom = match self.key(pool, item) {
                    Ok(atom) => atom,
                    Err(error) => {
                        bufs.reset();
                        self.json_buffers = bufs;
                        return Err(error);
                    }
                };
                if bufs.list_keys.iter().any(|listed| listed.atom == atom) {
                    continue;
                }
                let start = bufs.list_names.len();
                bufs.list_names.quote(Units::Two(self.atoms.name(pool, atom)));
                bufs.list_names.byte(b':');
                let inherited = self.shapes.slot(prototype, atom).is_some();
                bufs.list_keys.push(Listed { atom, name: start..bufs.list_names.len(), inherited });
            }
        }
        bufs.init_space(self, pool, space);
        let mut writer = Writer {
            heap: self,
            pool,
            dates,
            time,
            bufs: &mut bufs,
        };
        let ok = writer.value(value).is_some();
        let result = if ok {
            self.alloc_units(bufs.out.units(0..bufs.out.len())).map(Some)
        } else {
            Ok(None)
        };
        bufs.reset();
        self.json_buffers = bufs;
        result
    }

    /// `jsonQuote(text)`: QuoteJSONString, `text` in double quotes with the escapes
    /// JSON needs (and lone surrogates as `\\u` escapes).
    pub(crate) fn json_quote(&mut self, pool: Pool<'_>, text: Val) -> Result<Val, RunError> {
        let V::Str(s) = text.unpack() else {
            return Ok(Val::UNDEFINED);
        };
        let input = units(pool, self, s);
        let mut out = Out::Narrow(Vec::with_capacity(input.len() + 2));
        out.quote(input);
        self.alloc_units(out.units(0..out.len()))
    }

    /// Copies `text` into a new string.
    fn alloc_units(&mut self, text: Units<'_>) -> Result<Val, RunError> {
        match text.latin1() {
            Some(bytes) => self.alloc_bytes(bytes),
            None => self.alloc_str(&text.wide()),
        }
    }

    /// Whether `value` is guaranteed to have no callable `toJSON` and reading it has no side effects.
    pub(crate) fn json_no_to_json(&mut self, value: Val) -> bool {
        match value.unpack() {
            V::Null | V::Undefined | V::Bool(_) | V::Num(_) | V::Str(_) | V::Symbol(_) => true,
            V::Object(index) => {
                let Some(rec) = self.objects.get(index) else {
                    return false;
                };
                if rec.proxy != super::NO_PROXY
                    || rec.host != super::NO_HOST
                    || rec.call != Val::UNDEFINED
                    || self.shapes.property(rec.shape, TO_JSON).is_some()
                {
                    return false;
                }
                let proto = self.shapes.proto(rec.shape);
                if proto == shape::NO_PROTO {
                    return true;
                }
                let V::Object(obj_proto) = self.intrinsics[super::OBJECT_PROTO].unpack() else {
                    return false;
                };
                proto == obj_proto && self.proto_no_to_json(obj_proto, shape::NO_PROTO)
            }
            V::Array(index) => {
                let Some(rec) = self.arrays.get(index) else {
                    return false;
                };
                if rec.props != super::NO_OBJECT || rec.flags & super::CUSTOM_PROTO != 0 {
                    return false;
                }
                let (V::Object(arr_proto), V::Object(obj_proto)) = (
                    self.intrinsics[super::ARRAY_PROTO].unpack(),
                    self.intrinsics[super::OBJECT_PROTO].unpack(),
                ) else {
                    return false;
                };
                self.proto_no_to_json(arr_proto, obj_proto)
                    && self.proto_no_to_json(obj_proto, shape::NO_PROTO)
            }
            _ => false,
        }
    }

    #[inline]
    fn proto_no_to_json(&mut self, index: u32, expected_parent: u32) -> bool {
        let Some(rec) = self.objects.get(index) else {
            return false;
        };
        rec.proxy == super::NO_PROXY
            && self.shapes.proto(rec.shape) == expected_parent
            && self.shapes.property(rec.shape, TO_JSON).is_none()
    }

    /// Inner primitive of a boxed wrapper (`new Number`, `new String`, `new Boolean`, `Object(1n)`).
    #[inline]
    pub(crate) fn json_primitive_of(&mut self, value: Val, primitive_atom: u32) -> Option<Val> {
        let V::Object(index) = value.unpack() else {
            return None;
        };
        let rec = self.objects.get(index)?;
        if rec.proxy != super::NO_PROXY {
            return None;
        }
        let (slot, _) = self.shapes.property(rec.shape, primitive_atom)?;
        Some(self.slots.data[(rec.start + slot) as usize])
    }

    /// Whether `value` is a `JSON.rawJSON` object.
    #[inline]
    pub(crate) fn json_is_raw(&mut self, value: Val, raw_atom: u32) -> bool {
        let V::Object(index) = value.unpack() else {
            return false;
        };
        let Some(rec) = self.objects.get(index) else {
            return false;
        };
        rec.proxy == super::NO_PROXY
            && self
                .shapes
                .property(rec.shape, raw_atom)
                .is_some_and(|(slot, _)| self.slots.data[(rec.start + slot) as usize] == Val::TRUE)
    }

    /// Own non-accessor data property `atom` on a non-proxy, non-host object.
    #[inline]
    pub(crate) fn json_own_data(&mut self, value: Val, atom: u32) -> Option<Val> {
        let V::Object(index) = value.unpack() else {
            return None;
        };
        let rec = self.objects.get(index)?;
        let (shape, start) = (rec.shape, rec.start);
        // Some of a sloppy function's `arguments` are its parameters.
        if rec.proxy != super::NO_PROXY || rec.host != super::NO_HOST || !matches!(self.arguments_map(index), Ok(None)) {
            return None;
        }
        let (slot, flags) = self.shapes.property(shape, atom)?;
        if flags & (shape::ACCESSOR | shape::EXPORT) != 0 {
            return None;
        }
        let val = self.slots.data[(start + slot) as usize];
        (val != Val::UNINIT).then_some(val)
    }

    /// Pops the last element from an internal GC-rooting array.
    #[inline]
    pub(crate) fn json_pop(&mut self, array: Val) {
        if let V::Array(index) = array.unpack()
            && let Some(rec) = self.arrays.get_mut(index)
            && rec.len > 0
        {
            rec.len -= 1;
        }
    }
}

/// Text being written: a byte a unit until one does not fit.
enum Out {
    Narrow(Vec<u8>),
    Wide(Vec<u16>),
}

impl Default for Out {
    fn default() -> Self {
        Out::Narrow(Vec::new())
    }
}

/// Drop retained JSON buffers that grew larger than this (in bytes).
const MAX_RETAINED: usize = 64 * 1024;

/// Reusable scratch buffers for [`Heap::json_plain`] and [`crate::Vm::json_stringify_replacer`].
#[derive(Default)]
pub(crate) struct JsonBuffers {
    /// The objects and arrays `Writer` is inside.
    stack: Vec<Val>,
    /// By structure, which of `keys` are its, in order. Kept between calls, as a
    /// structure's properties never change.
    layouts: FastMap<u32, Range<usize>>,
    keys: Vec<Key>,
    names: Out,
    out: Out,
    /// Whether members get lines of their own, and what a level indents those by.
    lines: bool,
    gap: Out,
    /// The property list of the current call, if it has one.
    has_list: bool,
    list_keys: Vec<Listed>,
    list_names: Out,
}

impl JsonBuffers {
    pub(super) fn clear(&mut self) {
        self.stack.clear();
        self.layouts.clear();
        self.keys.clear();
        self.names = Out::Narrow(Vec::new());
        self.out = Out::Narrow(Vec::new());
        self.gap = Out::Narrow(Vec::new());
        self.list_keys.clear();
        self.list_names = Out::Narrow(Vec::new());
        self.has_list = false;
    }

    /// Ends a call.
    pub(crate) fn reset(&mut self) {
        self.stack.clear();
        if self.stack.capacity() > 64 {
            self.stack = Vec::new();
        }
        if self.keys.len() > 1024 || self.layouts.len() > 256 || self.names.len() > MAX_RETAINED {
            self.layouts = FastMap::default();
            self.keys = Vec::new();
            self.names = Out::default();
        }
        self.out.clear_or_drop();
        self.gap.clear_or_drop();
        self.lines = false;
        self.list_keys.clear();
        if self.list_keys.capacity() > 64 {
            self.list_keys = Vec::new();
        }
        self.list_names.clear_or_drop();
        self.has_list = false;
    }

    /// Sets indentation from primitive `space`, matching `JSON.stringify`.
    pub(crate) fn init_space(&mut self, heap: &Heap, pool: Pool<'_>, space: Val) {
        match space.unpack() {
            V::Num(count) => {
                self.gap.bytes(&b"          "[..count.clamp(0.0, 10.0) as usize]);
                // V8 starts lines for a part of a space, which indents them by nothing.
                self.lines = count > 0.0;
            }
            V::Str(text) => {
                let text = units(pool, heap, text);
                self.lines = text.len() != 0;
                match text.view() {
                    View::One(text) => self.gap.add(Units::One(&text[..text.len().min(10)])),
                    View::Two(text) => self.gap.add(Units::Two(&text[..text.len().min(10)])),
                }
            }
            _ => {}
        }
    }

    #[inline]
    pub(crate) fn write_line(&mut self, depth: usize) {
        if self.lines {
            let len = self.gap.len();
            self.out.byte(b'\n');
            for _ in 0..depth {
                self.out.add(self.gap.units(0..len));
            }
        }
    }

    #[inline]
    pub(crate) fn write_byte(&mut self, b: u8) {
        self.out.byte(b);
    }

    #[inline]
    pub(crate) fn write_bytes(&mut self, b: &[u8]) {
        self.out.bytes(b);
    }

    #[inline]
    pub(crate) fn write_quote_units(&mut self, text: Units<'_>) {
        self.out.quote(text);
    }

    #[inline]
    pub(crate) fn write_raw_units(&mut self, text: Units<'_>) {
        self.out.add(text);
    }

    #[inline]
    pub(crate) fn write_number(&mut self, n: f64) {
        if n.is_finite() {
            super::number_bytes(n, |digits| self.out.bytes(digits));
        } else {
            self.out.bytes(b"null");
        }
    }

    #[inline]
    pub(crate) fn write_key(&mut self, key: Units<'_>) {
        self.out.quote(key);
        self.out.byte(b':');
        if self.lines {
            self.out.byte(b' ');
        }
    }

    pub(crate) fn finish(&self, heap: &mut Heap) -> Result<Val, RunError> {
        heap.alloc_units(self.out.units(0..self.out.len()))
    }
}

impl Out {
    fn clear_or_drop(&mut self) {
        let bytes = match self {
            Out::Narrow(text) => text.capacity(),
            Out::Wide(text) => text.capacity() * size_of::<u16>(),
        };
        if bytes > MAX_RETAINED || matches!(self, Out::Wide(_)) {
            *self = Out::Narrow(Vec::new());
        } else if let Out::Narrow(text) = self {
            text.clear();
        }
    }

    fn len(&self) -> usize {
        match self {
            Out::Narrow(text) => text.len(),
            Out::Wide(text) => text.len(),
        }
    }

    fn units(&self, range: Range<usize>) -> Units<'_> {
        match self {
            Out::Narrow(text) => Units::One(&text[range]),
            Out::Wide(text) => Units::Two(&text[range]),
        }
    }

    fn byte(&mut self, unit: u8) {
        match self {
            Out::Narrow(text) => text.push(unit),
            Out::Wide(text) => text.push(u16::from(unit)),
        }
    }

    fn bytes(&mut self, units: &[u8]) {
        match self {
            Out::Narrow(text) => text.extend_from_slice(units),
            Out::Wide(text) => text.extend(units.iter().map(|&unit| u16::from(unit))),
        }
    }

    fn wide(&mut self, units: &[u16]) {
        match self {
            Out::Wide(text) => text.extend_from_slice(units),
            Out::Narrow(text) if is_narrow(units) => text.extend(units.iter().map(|&unit| unit as u8)),
            Out::Narrow(text) => {
                let mut wide = Vec::with_capacity((text.len() + units.len()) * 2);
                wide.extend(text.iter().map(|&unit| u16::from(unit)));
                wide.extend_from_slice(units);
                *self = Out::Wide(wide);
            }
        }
    }

    fn add(&mut self, text: Units<'_>) {
        match text.latin1() {
            Some(bytes) => self.bytes(bytes),
            None => self.wide(&text.wide()),
        }
    }

    /// The first `len` units of `piece`, without a call, if they need not be copied one by one.
    #[inline]
    fn short<T: Unit>(&mut self, piece: &[T; 8], len: usize) -> bool {
        let piece = piece.map(T::into);
        match self {
            Out::Wide(text) => {
                let end = text.len() + len;
                text.extend_from_slice(&piece);
                text.truncate(end);
            }
            Out::Narrow(text) if is_narrow(&piece) => {
                let end = text.len() + len;
                text.extend_from_slice(&piece.map(|unit| unit as u8));
                text.truncate(end);
            }
            Out::Narrow(_) => return false,
        }
        true
    }

    /// QuoteJSONString.
    fn quote(&mut self, text: Units<'_>) {
        self.byte(b'"');
        match text.latin1() {
            Some(bytes) => self.escaped(bytes),
            None => self.escaped(&text.wide()),
        }
        self.byte(b'"');
    }

    fn escaped<T: Unit>(&mut self, text: &[T]) {
        let mut i = 0;
        loop {
            let run = T::plain::<true>(&text[i..]);
            match text[i..].first_chunk() {
                Some(piece) if run <= 8 && self.short(piece, run) => {}
                _ => self.add(T::units(&text[i..i + run])),
            }
            i += run;
            let Some(&unit) = text.get(i) else {
                break;
            };
            let next = text.get(i + 1).map(|&next| -> u16 { next.into() }).filter(|next| (0xDC00..=0xDFFF).contains(next));
            match (unit.into(), next) {
                (0x08, _) => self.bytes(b"\\b"),
                (0x09, _) => self.bytes(b"\\t"),
                (0x0A, _) => self.bytes(b"\\n"),
                (0x0C, _) => self.bytes(b"\\f"),
                (0x0D, _) => self.bytes(b"\\r"),
                (0x22, _) => self.bytes(b"\\\""),
                (0x5C, _) => self.bytes(b"\\\\"),
                (high @ 0xD800..=0xDBFF, Some(low)) => {
                    self.wide(&[high, low]);
                    i += 1;
                }
                // Only control characters and lone surrogates are left.
                (unit, _) => self.bytes(format!("\\u{unit:04x}").as_bytes()),
            }
            i += 1;
        }
    }
}

/// A property of every object with some structure.
struct Key {
    atom: u32,
    slot: usize,
    /// Its name, quoted and with its colon, in `Writer::names`.
    name: Range<usize>,
}

/// A name of the property list a call was given.
struct Listed {
    atom: u32,
    /// The name, quoted and with its colon, in `JsonBuffers::list_names`.
    name: Range<usize>,
    /// Whether `Object.prototype` has it: an object without its own gives that one.
    inherited: bool,
}

/// Writes values as JSON (`Heap::json_plain`).
struct Writer<'a> {
    heap: &'a Heap,
    pool: Pool<'a>,
    /// `Date.prototype`, if its methods are the original ones.
    dates: Option<u32>,
    /// The atom a `Date` has its time value under.
    time: u32,
    bufs: &'a mut JsonBuffers,
}

impl Writer<'_> {
    /// Starts a line, indented for what it is inside.
    #[inline]
    fn line(&mut self) {
        if self.bufs.lines {
            let len = self.bufs.gap.len();
            self.bufs.out.byte(b'\n');
            for _ in 0..self.bufs.stack.len() {
                self.bufs.out.add(self.bufs.gap.units(0..len));
            }
        }
    }

    /// Writes `value`. `None` when only the prelude can.
    fn value(&mut self, value: Val) -> Option<()> {
        // Bound speculative work and native stack use. The prelude handles
        // deep trees and reports cycles with the usual JavaScript error.
        const MAX_UNITS: usize = 8 * 1024 * 1024;
        if self.bufs.stack.len() >= 64 || self.bufs.out.len() >= MAX_UNITS {
            return None;
        }
        let heap = self.heap;
        match value.unpack() {
            V::Null => self.bufs.out.bytes(b"null"),
            V::Bool(b) => self.bufs.out.bytes(if b { b"true" } else { b"false" }),
            V::Num(n) if n.is_finite() => super::number_bytes(n, |digits| self.bufs.out.bytes(digits)),
            V::Num(_) => self.bufs.out.bytes(b"null"),
            V::Str(s) => {
                let text = units(self.pool, heap, s);
                if text.len() > MAX_UNITS - self.bufs.out.len() {
                    return None;
                }
                self.bufs.out.quote(text);
            }
            V::Array(index) => {
                let rec = heap.arrays.get(index)?;
                if rec.props != super::NO_OBJECT
                    || rec.flags & !(super::INTEGRITY | super::HOLEY) != 0
                    || self.bufs.stack.contains(&value)
                {
                    return None;
                }
                self.bufs.stack.push(value);
                self.bufs.out.byte(b'[');
                for (i, &item) in heap.elements(index).iter().enumerate() {
                    if item == Val::HOLE || self.bufs.out.len() >= MAX_UNITS {
                        return None;
                    }
                    if i != 0 {
                        self.bufs.out.byte(b',');
                    }
                    self.line();
                    if item == Val::UNDEFINED {
                        self.bufs.out.bytes(b"null");
                    } else {
                        self.value(item)?;
                    }
                }
                self.bufs.stack.pop();
                if !heap.elements(index).is_empty() {
                    self.line();
                }
                self.bufs.out.byte(b']');
            }
            V::Object(index) => {
                let rec = heap.objects.get(index)?;
                let start = rec.start as usize;
                let proto = heap.shapes.proto(rec.shape);
                if self.dates == Some(proto) {
                    let [(atom, _)] = heap.shapes.properties(rec.shape)[..] else {
                        return None;
                    };
                    let time = heap.slots.data[start].as_num().filter(|_| atom == self.time)?;
                    if time.is_finite() {
                        self.bufs.out.byte(b'"');
                        self.bufs.out.bytes(super::date::iso_text(time).as_bytes());
                        self.bufs.out.byte(b'"');
                    } else {
                        self.bufs.out.bytes(b"null");
                    }
                    return Some(());
                }
                if rec.proxy != super::NO_PROXY
                    || rec.host != super::NO_HOST
                    || rec.call != Val::UNDEFINED
                    || (proto != shape::NO_PROTO && Val::object(proto) != heap.intrinsics[super::OBJECT_PROTO])
                    || self.bufs.stack.contains(&value)
                {
                    return None;
                }
                let layout = match self.bufs.layouts.get(&rec.shape) {
                    Some(layout) => layout.clone(),
                    None => self.layout(rec.shape)?,
                };
                self.bufs.stack.push(value);
                self.bufs.out.byte(b'{');
                let mut comma = false;
                let listed = self.bufs.has_list;
                for i in 0..if listed { self.bufs.list_keys.len() } else { layout.len() } {
                    let (slot, name) = if listed {
                        let key = &self.bufs.list_keys[i];
                        match self.bufs.keys[layout.clone()].iter().find(|own| own.atom == key.atom) {
                            Some(own) => (own.slot, key.name.clone()),
                            None if key.inherited && proto != shape::NO_PROTO => return None,
                            None => continue,
                        }
                    } else {
                        let key = &self.bufs.keys[layout.start + i];
                        (key.slot, key.name.clone())
                    };
                    let item = heap.slots.data[start + slot];
                    if item == Val::UNDEFINED {
                        continue;
                    }
                    if self.bufs.out.len() + name.len() >= MAX_UNITS {
                        return None;
                    }
                    if comma {
                        self.bufs.out.byte(b',');
                    }
                    comma = true;
                    self.line();
                    let names = if listed { &self.bufs.list_names } else { &self.bufs.names };
                    self.bufs.out.add(names.units(name));
                    if self.bufs.lines {
                        self.bufs.out.byte(b' ');
                    }
                    self.value(item)?;
                }
                self.bufs.stack.pop();
                if comma {
                    self.line();
                }
                self.bufs.out.byte(b'}');
            }
            _ => return None,
        }
        Some(())
    }

    /// Which of `keys`, made here, are those of structure `shape`. `None` when one needs the
    /// prelude.
    fn layout(&mut self, shape: u32) -> Option<Range<usize>> {
        let (heap, pool) = (self.heap, self.pool);
        let properties = heap.shapes.properties(shape);
        if properties.iter().any(|&(atom, flags)| flags != shape::DATA || atom == TO_JSON || heap.is_symbol_atom(atom)) {
            return None;
        }
        let atoms = properties.iter().map(|&(atom, _)| atom);
        // Integer keys come first, in numeric order.
        let order: Vec<(u32, usize)> = if atoms.clone().any(|atom| super::index_name(heap.atoms.name(pool, atom)).is_some()) {
            heap.key_order(pool, atoms)
        } else {
            atoms.zip(0..).collect()
        };
        let first = self.bufs.keys.len();
        for (atom, slot) in order {
            let start = self.bufs.names.len();
            self.bufs.names.quote(Units::Two(heap.atoms.name(pool, atom)));
            self.bufs.names.byte(b':');
            self.bufs.keys.push(Key { atom, slot, name: start..self.bufs.names.len() });
        }
        let layout = first..self.bufs.keys.len();
        self.bufs.layouts.insert(shape, layout.clone());
        Some(layout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_runs_end_where_an_escape_is() {
        let units: Vec<u16> = (0..0x100).chain([0x2220, 0x5C5C, 0x7FFF, 0x8000, 0x8022, 0xD7FF, 0xD800, 0xDBFF, 0xDC00, 0xDFFF, 0xE000, 0xFFFF]).collect();
        for len in 0..40 {
            for at in 0..=len {
                for &unit in &units {
                    let mut text = vec![0x61; len];
                    text.extend([0x22; 3]);
                    text[at] = unit;
                    let special = unit < 0x20 || unit == 0x22 || unit == 0x5C;
                    let half = (0xD800..0xE000).contains(&unit);
                    assert_eq!(u16::plain::<false>(&text), if special { at } else { len.max(at + usize::from(at == len)) }, "{unit:x} at {at} of {len}");
                    assert_eq!(u16::plain::<true>(&text), if special || half { at } else { len.max(at + usize::from(at == len)) }, "{unit:x} at {at} of {len}");
                    if let Some(bytes) = text.iter().map(|&unit| u8::try_from(unit).ok()).collect::<Option<Vec<u8>>>() {
                        assert_eq!(u8::plain::<true>(&bytes), u16::plain::<true>(&text), "{unit:x} at {at} of {len}");
                    }
                }
            }
        }
    }
}
