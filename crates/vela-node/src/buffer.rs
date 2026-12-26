//! Node's `internalBinding('buffer')` (src/node_buffer.cc and src/string_bytes.cc of Node
//! 26.12.1): the byte work under `node:buffer`, as host functions in `vela:node/buffer`.
//!
//! Each takes the bytes as a `Uint8Array` (the port views any other view or an
//! `ArrayBuffer` as one first) and reads or writes them in place. Strings come as their
//! UTF-16 code units, as V8 hands them to Node's C++. Node's checks that throw (an argument
//! of the wrong type, an index out of range) are made by the TypeScript that calls these,
//! which is given only arguments in range; out of range ones are clamped here, never read.

use vela_host::{Registry, Typed};
use vela_vm::{ArrayBuffer, Cx, JsString, JsValue, Kind, Throw, TypedArray, run_while, utf8_text};

/// Node's `enum encoding` (src/node.h), the numbers `encodingsMap` gives each name.
const ASCII: u8 = 0;
const UTF8: u8 = 1;
const BASE64: u8 = 2;
const UCS2: u8 = 3;
const LATIN1: u8 = 4;
const HEX: u8 = 5;
const BASE64URL: u8 = 7;

/// `n` as an index no greater than `max`: NaN and negatives are 0.
fn clamp(n: f64, max: usize) -> usize {
    if n > 0.0 { (n as usize).min(max) } else { 0 }
}

/// The bytes of `array` from `start` to `end` (clamped), copied.
fn bytes_of(cx: &Cx, array: TypedArray<u8>, start: f64, end: f64) -> Result<Vec<u8>, Throw> {
    let bytes = cx.slice(array)?;
    let end = clamp(end, bytes.len());
    let start = clamp(start, end);
    Ok(bytes[start..end].to_vec())
}

/// `value` as an index, `fallback` for undefined; `None` for what the binding has to
/// convert or refuse.
fn plain_index(cx: &Cx, value: JsValue, fallback: usize) -> Result<Option<usize>, Throw> {
    if cx.kind(value)? == Kind::Undefined {
        return Ok(Some(fallback));
    }
    let index = cx.as_number(value)?.filter(|n| (0.0..=f64::from(u32::MAX)).contains(n) && n.fract() == 0.0);
    Ok(index.map(|n| n as usize))
}

/// The bytes from `start` to `end` of `array`, for a string of at most `units` of their
/// count. `None` for arguments that Node's checks (vela/buffer_binding.ts) convert or refuse.
fn plain_range<'a>(cx: &'a Cx, array: JsValue, start: JsValue, end: JsValue, units: fn(usize) -> usize) -> Result<Option<&'a [u8]>, Throw> {
    let Some(array) = cx.as_typed_array::<u8>(array)? else { return Ok(None) };
    let bytes = cx.slice(array)?;
    if bytes.is_empty() {
        return Ok(Some(bytes));
    }
    let (Some(start), Some(end)) = (plain_index(cx, start, 0)?, plain_index(cx, end, bytes.len())?) else {
        return Ok(None);
    };
    Ok(bytes.get(start..end.max(start)).filter(|bytes| units(bytes.len()) <= MAX_STRING))
}

/// `buffer.constants.MAX_STRING_LENGTH`.
const MAX_STRING: usize = (1 << 29) - 24;

/// Writes `bytes` into `array` at `offset`, as far as it has room: the count written.
fn put(cx: &mut Cx, array: TypedArray<u8>, offset: f64, bytes: &[u8]) -> Result<f64, Throw> {
    let target = cx.slice_mut(array)?;
    let offset = clamp(offset, target.len());
    let count = bytes.len().min(target.len() - offset);
    target[offset..offset + count].copy_from_slice(&bytes[..count]);
    Ok(count as f64)
}

/// `string`'s code units, copied.
fn units_of(cx: &Cx, string: JsString) -> Result<Vec<u16>, Throw> {
    Ok(cx.units(string)?.to_vec())
}

/// The string's characters, a lone surrogate read as U+FFFD (V8's `Utf8Value`).
fn chars(units: &[u16]) -> impl Iterator<Item = char> + '_ {
    char::decode_utf16(units.iter().copied()).map(|c| c.unwrap_or('\u{FFFD}'))
}

/// V8's `String::Utf8Length`: a lone surrogate counts as U+FFFD (3 bytes).
fn utf8_length(units: &[u16]) -> usize {
    let bytes: usize = units.iter().map(|&unit| 1 + usize::from(unit >= 0x80) + usize::from(unit >= 0x800)).sum();
    // A surrogate pair is 4 bytes, not 3 for each half.
    let pair = |pair: &&[u16]| (0xD800..0xDC00).contains(&pair[0]) && (0xDC00..0xE000).contains(&pair[1]);
    bytes - 2 * units.windows(2).filter(pair).count()
}

/// V8's `WriteUtf8V2` with `kReplaceInvalidUtf8`: whole characters, at most `max` bytes.
fn utf8_encode(units: &[u16], max: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(max.min(units.len() * 3));
    let mut scratch = [0u8; 4];
    let mut rest = units;
    while !rest.is_empty() && out.len() < max {
        // ASCII as it is, then the characters up to the next ASCII one.
        let run = run_while(rest, |unit| unit < 0x80).min(max - out.len());
        out.extend(rest[..run].iter().map(|&unit| unit as u8));
        rest = &rest[run..];
        let other = rest.iter().position(|&unit| unit < 0x80).unwrap_or(rest.len());
        for c in chars(&rest[..other]) {
            let end = out.len() + c.encode_utf8(&mut scratch).len();
            if end > max {
                return out;
            }
            // Four bytes, cut to length: no call to copy one to three.
            out.extend_from_slice(&scratch);
            out.truncate(end);
        }
        rest = &rest[other..];
    }
    out
}

/// [`utf8_encode`] of a string stored as Latin-1.
fn utf8_from_latin1(text: &[u8], max: usize) -> Vec<u8> {
    if text.is_ascii() {
        return text[..text.len().min(max)].to_vec();
    }
    let mut out = Vec::with_capacity(max.min(text.len() * 2));
    for &byte in text {
        let two = [0xC0 | byte >> 6, 0x80 | byte & 0x3F];
        let encoded = if byte < 0x80 { &[byte][..] } else { &two[..] };
        if out.len() + encoded.len() > max {
            break;
        }
        out.extend_from_slice(encoded);
    }
    out
}

/// V8's `WriteOneByte`: each code unit's low byte (latin1, and ascii, which writes as it).
fn one_byte(units: &[u16], max: usize) -> Vec<u8> {
    units.iter().take(max).map(|&unit| unit as u8).collect()
}

/// UTF-16LE, whole code units, at most `max` bytes.
fn ucs2_encode(units: &[u16], max: usize) -> Vec<u8> {
    units.iter().take(max / 2).flat_map(|unit| unit.to_le_bytes()).collect()
}

/// Node's `unhex`: a hex digit's value, or 255.
fn unhex(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        b'A'..=b'F' => c - b'A' + 10,
        _ => 255,
    }
}

/// Node's `hex_decode`: pairs of digits, up to `max` bytes, stopping at the first pair that
/// is not two digits (or a lone last digit). A code unit is read by its low byte, as
/// Node's `static_cast<uint8_t>` reads it.
fn hex_decode(units: &[u16], max: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(max.min(units.len() / 2));
    let mut i = 0;
    while i < max && i * 2 + 1 < units.len() {
        let (a, b) = (unhex(units[i * 2] as u8), unhex(units[i * 2 + 1] as u8));
        if a == 255 || b == 255 {
            break;
        }
        out.push(a << 4 | b);
        i += 1;
    }
    out
}

/// Node's `unbase64`: a base64 or base64url character's value, or 255 (whitespace, `=`,
/// anything else).
fn unbase64(c: u8) -> u8 {
    match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' | b'-' => 62,
        b'/' | b'_' => 63,
        _ => 255,
    }
}

/// nbytes' `Base64DecodedSize`: the bytes `units` decodes to, without its padding.
fn base64_decoded_size(units: &[u16]) -> usize {
    let mut size = units.len();
    if size < 2 {
        return 0;
    }
    if units[size - 1] == u16::from(b'=') {
        size -= 1;
        if units[size - 1] == u16::from(b'=') {
            size -= 1;
        }
    }
    if size < 2 {
        return 0;
    }
    let remainder = size % 4;
    let mut decoded = size / 4 * 3;
    if remainder != 0 && !(decoded == 0 && remainder == 1) {
        decoded += 1 + usize::from(remainder == 3);
    }
    decoded
}

/// nbytes' `base64_decode_group_slow`: one group of four characters, skipping what is not
/// base64; false once decoding stops (at `=`, the input's end, or a full `out`).
fn base64_group_slow(out: &mut Vec<u8>, max: usize, units: &[u16], i: &mut usize) -> bool {
    let mut hi = 0u8;
    for step in 0..4 {
        let lo = loop {
            let c = units[*i] as u8;
            let value = unbase64(c);
            *i += 1;
            if value < 64 {
                break value;
            }
            if c == b'=' || *i >= units.len() {
                return false;
            }
        };
        match step {
            1 => out.push(((hi & 0x3F) << 2) | ((lo & 0x30) >> 4)),
            2 => out.push(((hi & 0x0F) << 4) | ((lo & 0x3C) >> 2)),
            3 => out.push(((hi & 0x03) << 6) | (lo & 0x3F)),
            _ => {}
        }
        if *i >= units.len() || out.len() >= max {
            return false;
        }
        hi = lo;
    }
    true
}

/// nbytes' `Base64Decode` (Node's lenient decoder, for base64 and base64url alike): whole
/// groups fast; whitespace, other characters and missing padding by group; it stops at
/// `=` or after `max` bytes. A code unit is read by its low byte, as Node reads it.
fn base64_decode(units: &[u16], max: usize) -> Vec<u8> {
    let decoded_size = base64_decoded_size(units);
    let available = max.min(decoded_size);
    let max_k = available / 3 * 3;
    let mut max_i = units.len() / 4 * 4;
    let mut out = Vec::with_capacity(available);
    let mut i = 0;
    while i < max_i && out.len() < max_k {
        let txt = [unbase64(units[i] as u8), unbase64(units[i + 1] as u8), unbase64(units[i + 2] as u8), unbase64(units[i + 3] as u8)];
        let v = u32::from_be_bytes(txt);
        if v & 0x8080_8080 != 0 {
            if !base64_group_slow(&mut out, max, units, &mut i) {
                return out;
            }
            max_i = i + (units.len() - i) / 4 * 4;
        } else {
            out.push((((v >> 22) & 0xFC) | ((v >> 20) & 0x03)) as u8);
            out.push((((v >> 12) & 0xF0) | ((v >> 10) & 0x0F)) as u8);
            out.push((((v >> 2) & 0xC0) | (v & 0x3F)) as u8);
            i += 4;
        }
    }
    if i < units.len() && out.len() < max {
        base64_group_slow(&mut out, max, units, &mut i);
    }
    out
}

const BASE64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const BASE64URL_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64 with `=` padding, or base64url without it.
fn base64_encode(bytes: &[u8], url: bool) -> Vec<u8> {
    let table = if url { BASE64URL_TABLE } else { BASE64_TABLE };
    let digit = |n: u32, k: u32| table[(n >> (18 - 6 * k) & 0x3F) as usize];
    let mut out = vec![b'='; bytes.len().div_ceil(3) * 4];
    let (whole, rest) = bytes.as_chunks::<3>();
    for (to, &[a, b, c]) in out.as_chunks_mut::<4>().0.iter_mut().zip(whole) {
        let n = u32::from_be_bytes([0, a, b, c]);
        *to = [digit(n, 0), digit(n, 1), digit(n, 2), digit(n, 3)];
    }
    let written = whole.len() * 4;
    if let &[a, ref more @ ..] = rest {
        let n = u32::from_be_bytes([0, a, more.first().copied().unwrap_or(0), 0]);
        for (k, to) in (0..).zip(&mut out[written..written + rest.len() + 1]) {
            *to = digit(n, k);
        }
        if url {
            out.truncate(written + rest.len() + 1);
        }
    }
    out
}

/// `string` encoded as `encoding`, at most `max` bytes, as Node's `StringBytes::Write`.
fn encode(units: &[u16], encoding: u8, max: usize) -> Vec<u8> {
    match encoding {
        UTF8 => utf8_encode(units, max),
        UCS2 => ucs2_encode(units, max),
        HEX => hex_decode(units, max),
        BASE64 | BASE64URL => base64_decode(units, max),
        ASCII | LATIN1 => one_byte(units, max),
        // BUFFER: strings are not written as it; Node writes them as Latin-1.
        _ => one_byte(units, max),
    }
}

/// Node's `IndexOfOffset`: where a search starts (inside `[0, length)`), or -1 when no
/// search is needed.
fn index_of_offset(length: usize, offset: i64, needle_length: i64, forward: bool) -> i64 {
    let length = length as i64;
    if offset < 0 {
        if offset + length >= 0 {
            length + offset
        } else if forward || needle_length == 0 {
            0
        } else {
            -1
        }
    } else if offset + needle_length <= length {
        offset
    } else if needle_length == 0 {
        length
    } else if forward {
        -1
    } else {
        length - 1
    }
}

/// nbytes' `SearchString`: the first match at or after `start` (forward), or the last at
/// or before it; `haystack.len()` for none.
fn search<T: PartialEq>(haystack: &[T], needle: &[T], start: usize, forward: bool) -> usize {
    if haystack.len() < needle.len() {
        return haystack.len();
    }
    let last = haystack.len() - needle.len();
    let at = |i: usize| haystack[i..i + needle.len()] == *needle;
    let found = if forward {
        (start.min(last + 1)..=last).find(|&i| at(i))
    } else {
        (0..=start.min(last)).rev().find(|&i| at(i))
    };
    found.unwrap_or(haystack.len())
}

/// `offset` as V8's `Integer::Value` reads a number: truncated toward zero.
fn integer(offset: f64) -> i64 {
    if offset.is_nan() { 0 } else { offset as i64 }
}

/// What `IndexOfString` and `IndexOfBuffer` share once the needle is bytes (or, for UCS2,
/// code units): -1, or the match's byte index. `haystack_length` is what Node takes as
/// the haystack's length (for `IndexOfString` in UCS2, rounded down to whole units),
/// `end` the search's exclusive bound; `align` is `IndexOfString`'s rounding of a UCS2
/// forward search's start up to a whole unit.
fn index_of(haystack: &[u8], haystack_length: usize, needle: Needle, offset: f64, forward: bool, end: f64, align: bool) -> f64 {
    let needle_length = needle.byte_length();
    let ucs2 = matches!(needle, Needle::Units(_));
    // search_end is the exclusive upper bound of the search range.
    let mut search_end = integer(end).clamp(0, haystack_length as i64) as usize;
    if ucs2 {
        search_end &= !1;
    }
    let opt_offset = index_of_offset(haystack_length, integer(offset), needle_length as i64, forward);
    if needle_length == 0 {
        // String#indexOf() and String#lastIndexOf(), clamped to search_end.
        return opt_offset.min(search_end as i64) as f64;
    }
    if haystack_length == 0 || opt_offset <= -1 {
        return -1.0;
    }
    let mut offset = opt_offset as usize;
    // A backward search starts within the search range.
    if !forward && offset >= search_end {
        if search_end == 0 {
            return -1.0;
        }
        offset = search_end - 1;
    } else if forward && offset >= search_end {
        return -1.0;
    }
    if align && ucs2 && forward {
        offset += offset % 2;
        if offset >= search_end {
            return -1.0;
        }
    }
    if (forward && needle_length + offset > search_end) || needle_length > search_end {
        return -1.0;
    }
    let result = match needle {
        Needle::Units(units) => {
            if search_end < 2 || units.is_empty() {
                return -1.0;
            }
            let decoded: Vec<u16> = haystack[..search_end].as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
            search(&decoded, &units, offset / 2, forward) * 2
        }
        Needle::Bytes(bytes) => search(&haystack[..search_end], &bytes, offset, forward),
    };
    if result >= search_end { -1.0 } else { result as f64 }
}

/// A search's needle: bytes, or (for UCS2) UTF-16 code units.
enum Needle {
    Bytes(Vec<u8>),
    Units(Vec<u16>),
}

impl Needle {
    fn byte_length(&self) -> usize {
        match self {
            Needle::Bytes(bytes) => bytes.len(),
            Needle::Units(units) => units.len() * 2,
        }
    }
}

/// Fills `target` from `start` to `end` with `pattern` repeated, as Node's `Fill` does
/// after its first copy: the count of the pattern's bytes, or -1 for an empty pattern
/// (the fill value is invalid).
fn fill_with(cx: &mut Cx, buf: TypedArray<u8>, pattern: &[u8], start: f64, end: f64) -> Result<f64, Throw> {
    let target = cx.slice_mut(buf)?;
    let end = clamp(end, target.len());
    let start = clamp(start, end);
    let region = &mut target[start..end];
    if region.is_empty() {
        return Ok(0.0);
    }
    if pattern.is_empty() {
        return Ok(-1.0);
    }
    for (i, byte) in region.iter_mut().enumerate() {
        *byte = pattern[i % pattern.len()];
    }
    Ok(pattern.len() as f64)
}

/// The forgiving-base64 decode of WHATWG's `atob` (ASCII whitespace ignored, padding only
/// at the end): the bytes, or Node's error number: -2 for a character that does not
/// belong, -1 for one character left over.
fn forgiving_base64(units: &[u16]) -> Result<Vec<u8>, f64> {
    let mut data: Vec<u8> = Vec::with_capacity(units.len());
    for &unit in units {
        match unit {
            0x09 | 0x0A | 0x0C | 0x0D | 0x20 => {}
            0x80.. => return Err(-2.0),
            _ => data.push(unit as u8),
        }
    }
    if data.len() % 4 == 0 {
        for _ in 0..2 {
            if data.last() == Some(&b'=') {
                data.pop();
            }
        }
    }
    if data.iter().any(|&c| c == b'-' || c == b'_' || unbase64(c) == 255) {
        return Err(-2.0);
    }
    if data.len() % 4 == 1 {
        return Err(-1.0);
    }
    let mut out = Vec::with_capacity(data.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0;
    for &c in &data {
        buffer = buffer << 6 | u32::from(unbase64(c));
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Ok(out)
}

/// Registers `vela:node/buffer`.
pub fn install(registry: &mut Registry) {
    registry
        .module("vela:node/buffer")
        .function("byteLengthUtf8", |cx: &mut Cx, string: JsString| -> Result<f64, Throw> {
            let latin1 = cx.with_latin1(string, |text| text.len() + text.iter().filter(|&&byte| byte >= 0x80).count())?;
            Ok(match latin1 {
                Some(length) => length,
                None => utf8_length(&cx.units(string)?),
            } as f64)
        })
        .and_then(|module| {
            // Node's EncodeUtf8String: the string's UTF-8 in an array of its own.
            module.function("encodeUtf8", |cx: &mut Cx, string: JsString| -> Result<Typed<u8>, Throw> {
                let latin1 = cx.with_latin1(string, |text| utf8_from_latin1(text, usize::MAX))?;
                Ok(Typed(match latin1 {
                    Some(bytes) => bytes,
                    None => utf8_encode(&cx.units(string)?, usize::MAX),
                }))
            })
        })
        .and_then(|module| {
            // memcmp over the shorter length, then the lengths: -1, 0 or 1.
            module.function("compare", |cx: &mut Cx, a: TypedArray<u8>, b: TypedArray<u8>| -> Result<f64, Throw> {
                let (a, b) = (cx.slice(a)?, cx.slice(b)?);
                Ok(match a.cmp(b) {
                    std::cmp::Ordering::Less => -1.0,
                    std::cmp::Ordering::Equal => 0.0,
                    std::cmp::Ordering::Greater => 1.0,
                })
            })
        })
        .and_then(|module| {
            // Node's CompareOffset, its indices checked by the caller.
            module.function(
                "compareOffset",
                |cx: &mut Cx,
                 source: TypedArray<u8>,
                 target: TypedArray<u8>,
                 target_start: f64,
                 source_start: f64,
                 target_end: f64,
                 source_end: f64|
                 -> Result<f64, Throw> {
                    let (source, target) = (cx.slice(source)?, cx.slice(target)?);
                    let source_end = clamp(source_end, usize::MAX);
                    let target_end = clamp(target_end, usize::MAX);
                    let source_start = clamp(source_start, source.len()).min(source_end);
                    let target_start = clamp(target_start, target.len()).min(target_end);
                    let source_length = source_end - source_start;
                    let target_length = target_end - target_start;
                    let to_cmp = source_length.min(target_length).min(source.len() - source_start).min(target.len() - target_start);
                    let order = source[source_start..source_start + to_cmp].cmp(&target[target_start..target_start + to_cmp]);
                    let order = order.then(source_length.cmp(&target_length));
                    Ok(match order {
                        std::cmp::Ordering::Less => -1.0,
                        std::cmp::Ordering::Equal => 0.0,
                        std::cmp::Ordering::Greater => 1.0,
                    })
                },
            )
        })
        .and_then(|module| {
            // memmove of `count` bytes: the count copied.
            module.function(
                "copy",
                |cx: &mut Cx, source: TypedArray<u8>, target: TypedArray<u8>, target_start: f64, source_start: f64, count: f64| -> Result<f64, Throw> {
                    let bytes = bytes_of(cx, source, source_start, source_start + count.max(0.0))?;
                    put(cx, target, target_start, &bytes)
                },
            )
        })
        .and_then(|module| {
            // Node's Fill with a string: -2 out of bounds, -1 when the string encodes to no
            // bytes, else the bytes one copy of it takes.
            module.function(
                "fillString",
                |cx: &mut Cx, buf: TypedArray<u8>, value: JsString, start: f64, end: f64, encoding: f64| -> Result<f64, Throw> {
                    let length = cx.slice(buf)?.len() as f64;
                    if start > end || end > length {
                        return Ok(-2.0);
                    }
                    let units = units_of(cx, value)?;
                    let fill_length = clamp(end - start, usize::MAX);
                    // UTF-8 and UCS-2 copy the whole string's encoding (as much as fits);
                    // the others write only what fits.
                    let pattern = match encoding as u8 {
                        UTF8 => utf8_encode(&units, usize::MAX),
                        UCS2 => ucs2_encode(&units, usize::MAX),
                        other => encode(&units, other, fill_length),
                    };
                    fill_with(cx, buf, &pattern, start, end)
                },
            )
        })
        .and_then(|module| {
            // Node's Fill with a view: its bytes repeated.
            module.function(
                "fillBuffer",
                |cx: &mut Cx, buf: TypedArray<u8>, value: TypedArray<u8>, start: f64, end: f64| -> Result<f64, Throw> {
                    let length = cx.slice(buf)?.len() as f64;
                    if start > end || end > length {
                        return Ok(-2.0);
                    }
                    let pattern = cx.slice(value)?.to_vec();
                    fill_with(cx, buf, &pattern, start, end)
                },
            )
        })
        .and_then(|module| {
            // A WebSocket's mask, its first byte the lowest of `key`, over `view` in place.
            module.function("mask", |cx: &mut Cx, view: TypedArray<u8>, key: f64| -> Result<(), Throw> {
                let mask = (key as u32).to_le_bytes();
                let whole = u32::from_ne_bytes(mask);
                let (words, rest) = cx.slice_mut(view)?.as_chunks_mut::<4>();
                for word in words {
                    *word = (u32::from_ne_bytes(*word) ^ whole).to_ne_bytes();
                }
                for (byte, mask) in rest.iter_mut().zip(mask) {
                    *byte ^= mask;
                }
                Ok(())
            })
        })
        .and_then(|module| {
            module.function("isAscii", |cx: &mut Cx, view: TypedArray<u8>| -> Result<bool, Throw> {
                Ok(cx.slice(view)?.is_ascii())
            })
        })
        .and_then(|module| {
            module.function("isUtf8", |cx: &mut Cx, view: TypedArray<u8>| -> Result<bool, Throw> {
                Ok(std::str::from_utf8(cx.slice(view)?).is_ok())
            })
        })
        .and_then(|module| {
            module.function("decodeUtf8", |cx: &mut Cx, view: JsValue, keep_bom: bool, fatal: bool| -> Result<Option<String>, Throw> {
                let Some(view) = cx.as_typed_array::<u8>(view)? else { return Ok(None) };
                let bytes = cx.slice(view)?;
                if bytes.len() > MAX_STRING || fatal && std::str::from_utf8(bytes).is_err() {
                    return Ok(None);
                }
                let text = if keep_bom { bytes } else { bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes) };
                Ok(Some(utf8_text(text).into_owned()))
            })
        })
        .and_then(|module| {
            module.function("isLatin1", |cx: &mut Cx, string: JsString| -> Result<bool, Throw> {
                Ok(cx.units(string)?.iter().all(|&unit| unit <= 0xFF))
            })
        })
        .and_then(|module| {
            // The UTF-16 length of the bytes decoded as `utf8Slice` decodes them.
            module.function("stringLengthUtf8", |cx: &mut Cx, view: TypedArray<u8>| -> Result<f64, Throw> {
                Ok(utf8_text(cx.slice(view)?).chars().map(char::len_utf16).sum::<usize>() as f64)
            })
        })
        .and_then(|module| {
            module.function(
                "indexOfString",
                |cx: &mut Cx, buf: TypedArray<u8>, needle: JsString, offset: f64, encoding: f64, forward: bool, end: f64| -> Result<f64, Throw> {
                    let encoding = encoding as u8;
                    let units = cx.units(needle)?;
                    let needle = match encoding {
                        UCS2 => Needle::Units(units.to_vec()),
                        UTF8 => Needle::Bytes(utf8_encode(&units, usize::MAX)),
                        _ => Needle::Bytes(one_byte(&units, usize::MAX)),
                    };
                    let haystack = cx.slice(buf)?;
                    // Rounded down to whole code units in UCS2.
                    let length = if encoding == UCS2 { haystack.len() & !1 } else { haystack.len() };
                    Ok(index_of(haystack, length, needle, offset, forward, end, true))
                },
            )
        })
        .and_then(|module| {
            module.function(
                "indexOfBuffer",
                |cx: &mut Cx, buf: TypedArray<u8>, needle: TypedArray<u8>, offset: f64, encoding: f64, forward: bool, end: f64| -> Result<f64, Throw> {
                    let haystack = cx.slice(buf)?.to_vec();
                    let needle = cx.slice(needle)?;
                    let needle = if encoding as u8 == UCS2 {
                        // Whole code units of the needle; one byte alone is no match.
                        if needle.len() == 1 {
                            return Ok(-1.0);
                        }
                        Needle::Units(needle.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes([p[0], p[1]])).collect())
                    } else {
                        Needle::Bytes(needle.to_vec())
                    };
                    Ok(index_of(&haystack, haystack.len(), needle, offset, forward, end, false))
                },
            )
        })
        .and_then(|module| {
            module.function(
                "indexOfNumber",
                |cx: &mut Cx, buf: TypedArray<u8>, needle: f64, offset: f64, forward: bool, end: f64| -> Result<f64, Throw> {
                    let bytes = cx.slice(buf)?;
                    let opt_offset = index_of_offset(bytes.len(), integer(offset), 1, forward);
                    if opt_offset <= -1 || bytes.is_empty() {
                        return Ok(-1.0);
                    }
                    let offset = opt_offset as usize;
                    // search_end is the exclusive upper bound of the search range.
                    let search_end = integer(end).clamp(0, bytes.len() as i64) as usize;
                    let needle = needle as u32 as u8;
                    let found = if forward {
                        if offset >= search_end {
                            return Ok(-1.0);
                        }
                        bytes[offset..search_end].iter().position(|&b| b == needle).map(|i| i + offset)
                    } else {
                        bytes[..(offset + 1).min(search_end)].iter().rposition(|&b| b == needle)
                    };
                    Ok(found.map_or(-1.0, |i| i as f64))
                },
            )
        })
        .and_then(|module| {
            module.function("swap16", |cx: &mut Cx, buf: TypedArray<u8>| -> Result<(), Throw> {
                cx.slice_mut(buf)?.as_chunks_mut::<2>().0.iter_mut().for_each(|chunk| chunk.reverse());
                Ok(())
            })
        })
        .and_then(|module| {
            module.function("swap32", |cx: &mut Cx, buf: TypedArray<u8>| -> Result<(), Throw> {
                cx.slice_mut(buf)?.as_chunks_mut::<4>().0.iter_mut().for_each(|chunk| chunk.reverse());
                Ok(())
            })
        })
        .and_then(|module| {
            module.function("swap64", |cx: &mut Cx, buf: TypedArray<u8>| -> Result<(), Throw> {
                cx.slice_mut(buf)?.as_chunks_mut::<8>().0.iter_mut().for_each(|chunk| chunk.reverse());
                Ok(())
            })
        })
        .and_then(|module| {
            // The decoded string (its bytes as latin1), or -2 or -1 (see [forgiving_base64]).
            module.function("atob", |cx: &mut Cx, input: JsString| -> Result<JsValue, Throw> {
                match forgiving_base64(&cx.units(input)?) {
                    Ok(bytes) => {
                        Ok(cx.string_from_latin1(&bytes)?.value())
                    }
                    Err(code) => Ok(cx.number(code)),
                }
            })
        })
        .and_then(|module| {
            // Base64 of the string's latin1 bytes, or -1 when a character is past U+00FF.
            module.function("btoa", |cx: &mut Cx, input: JsString| -> Result<JsValue, Throw> {
                let units = cx.units(input)?;
                if units.iter().any(|&unit| unit > 0xFF) {
                    return Ok(cx.number(-1.0));
                }
                let bytes: Vec<u8> = units.iter().map(|&unit| unit as u8).collect();
                Ok(cx.string_from_latin1(&base64_encode(&bytes, false))?.value())
            })
        })
        .and_then(|module| {
            module.function("asciiSlice", |cx: &mut Cx, buf: JsValue, start: JsValue, end: JsValue| -> Result<Option<JsString>, Throw> {
                let Some(bytes) = plain_range(cx, buf, start, end, |n| n)? else { return Ok(None) };
                let bytes: Vec<u8> = bytes.iter().map(|b| b & 0x7F).collect();
                cx.string_from_latin1(&bytes).map(Some)
            })
        })
        .and_then(|module| {
            module.function("latin1Slice", |cx: &mut Cx, buf: JsValue, start: JsValue, end: JsValue| -> Result<Option<JsString>, Throw> {
                let Some(bytes) = plain_range(cx, buf, start, end, |n| n)? else { return Ok(None) };
                let bytes = bytes.to_vec();
                cx.string_from_latin1(&bytes).map(Some)
            })
        })
        .and_then(|module| {
            // An odd last byte is left out.
            module.function("ucs2Slice", |cx: &mut Cx, buf: JsValue, start: JsValue, end: JsValue| -> Result<Option<JsString>, Throw> {
                let Some(bytes) = plain_range(cx, buf, start, end, |n| n / 2)? else { return Ok(None) };
                let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
                cx.string_from_units(&units).map(Some)
            })
        })
        .and_then(|module| {
            // Invalid UTF-8 decodes to U+FFFD, one for each maximal subpart (WHATWG's
            // decoder, as V8's).
            module.function("utf8Slice", |cx: &mut Cx, buf: JsValue, start: JsValue, end: JsValue| -> Result<Option<JsString>, Throw> {
                let Some(bytes) = plain_range(cx, buf, start, end, |n| n)? else { return Ok(None) };
                if bytes.is_ascii() {
                    let bytes = bytes.to_vec();
                    return cx.string_from_latin1(&bytes).map(Some);
                }
                let text = utf8_text(bytes).into_owned();
                cx.string(&text).map(Some)
            })
        })
        .and_then(|module| {
            module.function("hexSlice", |cx: &mut Cx, buf: JsValue, start: JsValue, end: JsValue| -> Result<Option<JsString>, Throw> {
                let Some(bytes) = plain_range(cx, buf, start, end, |n| n * 2)? else { return Ok(None) };
                const DIGITS: &[u8; 16] = b"0123456789abcdef";
                let mut out = vec![0; bytes.len() * 2];
                for (to, &byte) in out.as_chunks_mut::<2>().0.iter_mut().zip(bytes) {
                    *to = [DIGITS[usize::from(byte >> 4)], DIGITS[usize::from(byte & 15)]];
                }
                cx.string_from_latin1(&out).map(Some)
            })
        })
        .and_then(|module| {
            module.function("base64Slice", |cx: &mut Cx, buf: JsValue, start: JsValue, end: JsValue| -> Result<Option<JsString>, Throw> {
                let Some(bytes) = plain_range(cx, buf, start, end, |n| n.div_ceil(3) * 4)? else { return Ok(None) };
                let out = base64_encode(bytes, false);
                cx.string_from_latin1(&out).map(Some)
            })
        })
        .and_then(|module| {
            module.function("base64urlSlice", |cx: &mut Cx, buf: JsValue, start: JsValue, end: JsValue| -> Result<Option<JsString>, Throw> {
                let Some(bytes) = plain_range(cx, buf, start, end, |n| (n * 4).div_ceil(3))? else { return Ok(None) };
                let out = base64_encode(bytes, true);
                cx.string_from_latin1(&out).map(Some)
            })
        })
        .and_then(|module| {
            // Node's StringBytes::Write: `string` as `encoding` into `buf` at `offset`, at
            // most `length` bytes: the count written, or -1 for arguments to check or convert
            // first (see [plain_range]).
            module.function(
                "write",
                |cx: &mut Cx, buf: JsValue, string: JsValue, offset: JsValue, length: JsValue, encoding: f64| -> Result<f64, Throw> {
                    let (Some(buf), Some(string)) = (cx.as_typed_array::<u8>(buf)?, cx.as_string(string)?) else {
                        return Ok(-1.0);
                    };
                    let total = cx.slice(buf)?.len();
                    let Some(offset) = plain_index(cx, offset, 0)?.filter(|&offset| offset <= total) else {
                        return Ok(-1.0);
                    };
                    let room = total - offset;
                    let Some(length) = plain_index(cx, length, room)? else {
                        return Ok(-1.0);
                    };
                    let (encoding, max) = (encoding as u8, length.min(room));
                    let latin1 = match encoding {
                        UTF8 => cx.with_latin1(string, |text| utf8_from_latin1(text, max))?,
                        _ => None,
                    };
                    let bytes = match latin1 {
                        Some(bytes) => bytes,
                        None => encode(&cx.units(string)?, encoding, max),
                    };
                    put(cx, buf, offset as f64, &bytes)
                },
            )
        })
        .and_then(|module| {
            // How far into `buffer` its bytes start at a multiple of `alignment` (a power
            // of two): in `[0, alignment)`.
            module.function("arrayBufferAlignedOffset", |cx: &mut Cx, buffer: ArrayBuffer, alignment: f64| -> Result<f64, Throw> {
                let address = cx.bytes(buffer)?.as_ptr() as usize;
                let alignment = (alignment as usize).max(1);
                Ok(((alignment - address % alignment) % alignment) as f64)
            })
        })
        .expect("vela:node/buffer registers once");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn base64_is_lenient_as_nodes() {
        assert_eq!(base64_decode(&units("aGVsbG8="), 100), b"hello");
        assert_eq!(base64_decode(&units("aGVsbG8"), 100), b"hello");
        assert_eq!(base64_decode(&units("aGV sbG\n8"), 100), b"hello");
        assert_eq!(base64_decode(&units("aGVs=bG8"), 100), b"hel");
        assert_eq!(base64_decode(&units("_-_-"), 100), [0xFF, 0xEF, 0xFE]);
        assert_eq!(base64_decode(&units("aGVsbG8="), 2), b"he");
        assert_eq!(base64_encode(b"hello", false), b"aGVsbG8=");
        assert_eq!(base64_encode(b"hello", true), b"aGVsbG8");
    }

    #[test]
    fn hex_stops_at_the_first_bad_pair() {
        assert_eq!(hex_decode(&units("abcdxx12"), 100), [0xAB, 0xCD]);
        assert_eq!(hex_decode(&units("abc"), 100), [0xAB]);
    }

    #[test]
    fn utf8_agrees_with_rust() {
        let long = "plain text, then ".repeat(5);
        let mixed = format!("{long}€{long}é\u{1F600}{long}");
        for text in ["", "a", "é", "ހެލޯ ވޯލްޑް", "a\u{1F600}b", &long, &mixed] {
            for lone in [None, Some(0xD800), Some(0xDC00)] {
                let mut all = units(text);
                all.extend(lone);
                let expected = String::from_utf16_lossy(&all).into_bytes();
                assert_eq!(utf8_length(&all), expected.len(), "{text}");
                for max in 0..expected.len() + 2 {
                    let whole = (0..=max.min(expected.len()))
                        .rev()
                        .find(|&end| std::str::from_utf8(&expected[..end]).is_ok())
                        .unwrap_or(0);
                    assert_eq!(utf8_encode(&all, max), &expected[..whole], "{text} {max}");
                    if all.iter().all(|&unit| unit < 256) {
                        let latin1: Vec<u8> = all.iter().map(|&unit| unit as u8).collect();
                        assert_eq!(utf8_from_latin1(&latin1, max), &expected[..whole], "{text} {max}");
                    }
                }
            }
        }
    }

    #[test]
    fn utf8_writes_whole_characters() {
        assert_eq!(utf8_encode(&units("a\u{20AC}"), 3), b"a");
        assert_eq!(utf8_encode(&[0xD800], 10), [0xEF, 0xBF, 0xBD]);
    }

    #[test]
    fn atob_is_forgiving() {
        assert_eq!(forgiving_base64(&units(" aGVs bG8= ")), Ok(b"hello".to_vec()));
        assert_eq!(forgiving_base64(&units("a")), Err(-1.0));
        assert_eq!(forgiving_base64(&units("ab=")), Err(-2.0));
        assert_eq!(forgiving_base64(&units("ab==")), Ok(vec![0x69]));
    }
}
