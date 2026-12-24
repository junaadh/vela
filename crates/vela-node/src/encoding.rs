//! The decoders under `TextDecoder` but UTF-8's, as `vela:node/encoding`.
//!
//! The behaviour is Node's: its tables for the single-byte encodings
//! (`lib/internal/encoding/single-byte.js`) and ICU's converters for the rest, down to what
//! is left in a stream's state after an error. The tables are read off Node by
//! `tools/encoding-tables.cjs` and looked up where they lie in the binary.

use std::cell::RefCell;

use vela_host::Registry;
use vela_vm::{Cx, JsString, Throw, TypedArray};

use crate::handles::Handles;

/// The high halves, 128 units each.
static SINGLE_BYTE: &[u8] = include_bytes!("encoding/single-byte.bin");
static GB18030: &[u8] = include_bytes!("encoding/gb18030.bin");
static BIG5: &[u8] = include_bytes!("encoding/big5.bin");
static EUC_JP: &[u8] = include_bytes!("encoding/euc-jp.bin");
static EUC_KR: &[u8] = include_bytes!("encoding/euc-kr.bin");
static SHIFT_JIS: &[u8] = include_bytes!("encoding/shift_jis.bin");
static JIS0212: &[u8] = include_bytes!("encoding/jis0212.bin");
static JIS0208: &[u8] = include_bytes!("encoding/jis0208.bin");
/// gb18030's four-byte codes up to U+FFFF: see the script.
static GB18030_RUNS: &[u8] = include_bytes!("encoding/gb18030-runs.bin");

/// In the tables: an error, which takes both bytes of a pair.
const INVALID: u16 = 0xD800;
/// In a pair table: an error that takes the lead byte only.
const INVALID_LEAD: u16 = 0xD801;
const REPLACEMENT: u16 = 0xFFFD;

fn unit_at(table: &[u8], index: usize) -> u16 {
    u16::from_le_bytes([table[index * 2], table[index * 2 + 1]])
}

fn ascii_length(bytes: &[u8]) -> usize {
    let (words, _) = bytes.as_chunks::<16>();
    let whole = words.iter().take_while(|word| word.is_ascii()).count() * 16;
    whole + bytes[whole..].iter().take_while(|byte| byte.is_ascii()).count()
}

/// A table of one or two bytes: 256 units for a byte alone, the row of each lead byte, the rows.
#[derive(Clone, Copy)]
struct Pairs(&'static [u8]);

impl Pairs {
    fn alone(self, byte: u8) -> u16 {
        unit_at(self.0, usize::from(byte))
    }

    fn pair(self, lead: u8, second: u8) -> Option<u16> {
        let row = self.0[512 + usize::from(lead)];
        (row != 255).then(|| unit_at(&self.0[768 + usize::from(row) * 512..], usize::from(second)))
    }
}

/// By the numbers lib/internal/encoding.ts gives them.
#[derive(Clone, Copy, PartialEq)]
enum Encoding {
    Gb18030,
    Big5,
    EucJp,
    Iso2022Jp,
    ShiftJis,
    EucKr,
    Utf16Le,
    Utf16Be,
}

impl Encoding {
    fn from_number(number: f64) -> Self {
        const ALL: [Encoding; 8] = [
            Encoding::Gb18030,
            Encoding::Big5,
            Encoding::EucJp,
            Encoding::Iso2022Jp,
            Encoding::ShiftJis,
            Encoding::EucKr,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
        ];
        ALL[number as usize]
    }
}

/// The set ISO-2022-JP's bytes are read in.
#[derive(Clone, Copy, PartialEq)]
enum Set {
    Ascii,
    Roman,
    Katakana,
    Jis0208,
}

/// What an escape sequence asks for. `None`: a set ICU knows and this converter has not.
const ESCAPES: &[(&[u8], Option<Set>)] = &[
    (b"(B", Some(Set::Ascii)),
    (b"(J", Some(Set::Roman)),
    (b"(H", Some(Set::Roman)),
    (b"(I", Some(Set::Katakana)),
    (b"$@", Some(Set::Jis0208)),
    (b"$B", Some(Set::Jis0208)),
    (b"&@", Some(Set::Jis0208)),
    (b"O", None),
    (b".A", None),
    (b".F", None),
    (b"$A", None),
    (b"(@", None),
    (b"(A", None),
    (b"(C", None),
    (b"(D", None),
    (b"(E", None),
    (b"(F", None),
    (b"(G", None),
    (b"(K", None),
    (b"(R", None),
    (b"$(@", None),
    (b"$(A", None),
    (b"$(B", None),
    (b"$(C", None),
    (b"$(D", None),
    (b"$(E", None),
    (b"$(G", None),
    (b"$(H", None),
    (b"$(I", None),
    (b"$(J", None),
    (b"$(K", None),
    (b"$(L", None),
    (b"$(M", None),
    (b"$)A", None),
    (b"$)C", None),
    (b"$)E", None),
    (b"$)G", None),
    (b"$*H", None),
    (b"$+I", None),
    (b"$+J", None),
    (b"$+K", None),
    (b"$+L", None),
    (b"$+M", None),
    (b"%B", None),
    (b"%/@", None),
    (b"%/A", None),
    (b"%/C", None),
    (b"%/D", None),
    (b"%/E", None),
    (b"%/F", None),
];

/// What the bytes at the front are, and how many of them.
enum Step {
    /// The start of something: more bytes are needed to tell.
    More,
    Unit(u16, usize),
    Point(char, usize),
    /// An escape sequence, which decodes to nothing.
    Nothing(usize),
    Invalid(usize),
}

/// A converter and what it keeps between the chunks of a stream.
struct Decoder {
    encoding: Encoding,
    fatal: bool,
    ignore_bom: bool,
    /// Whether the stream has given text, after which U+FEFF is text.
    started: bool,
    /// The bytes not decoded yet.
    pending: Vec<u8>,
    /// Whether ICU has yet to read `pending`, as after an error: it stops short of them
    /// when there is no more room, where the start of a code it has read waits.
    unread: bool,
    set: Set,
    /// ISO-2022-JP: whether nothing followed the last escape sequence.
    escaped: bool,
}

impl Decoder {
    fn new(encoding: Encoding, fatal: bool, ignore_bom: bool) -> Self {
        Self { encoding, fatal, ignore_bom, started: false, pending: Vec::new(), unread: false, set: Set::Ascii, escaped: false }
    }

    /// Whether `byte` decodes to itself, whatever comes after it.
    fn is_plain(&self, byte: u8) -> bool {
        byte.is_ascii()
            && match self.encoding {
                Encoding::Utf16Le | Encoding::Utf16Be => false,
                Encoding::ShiftJis => !matches!(byte, 0x1A | 0x1C | 0x7F),
                Encoding::Iso2022Jp => self.set == Set::Ascii && !matches!(byte, 0x0E | 0x0F | 0x1B),
                _ => true,
            }
    }

    /// How many bytes at the front decode to themselves.
    fn plain_length(&self, bytes: &[u8]) -> usize {
        match self.encoding {
            Encoding::Gb18030 | Encoding::Big5 | Encoding::EucJp | Encoding::EucKr => ascii_length(bytes),
            _ => bytes.iter().take_while(|&&byte| self.is_plain(byte)).count(),
        }
    }

    fn step(&mut self, bytes: &[u8]) -> Step {
        match self.encoding {
            Encoding::Gb18030 => gb18030(bytes),
            Encoding::Big5 => pairs(Pairs(BIG5), bytes),
            Encoding::EucKr => pairs(Pairs(EUC_KR), bytes),
            Encoding::ShiftJis => pairs(Pairs(SHIFT_JIS), bytes),
            Encoding::EucJp => euc_jp(bytes),
            Encoding::Iso2022Jp => self.iso_2022_jp(bytes),
            Encoding::Utf16Le => utf_16(bytes, u16::from_le_bytes),
            Encoding::Utf16Be => utf_16(bytes, u16::from_be_bytes),
        }
    }

    fn iso_2022_jp(&mut self, bytes: &[u8]) -> Step {
        let byte = bytes[0];
        if byte == 0x1B {
            return self.escape(&bytes[1..]);
        }
        // A line ends in ASCII, or in JIS-Roman if it was in it.
        if matches!(byte, b'\r' | b'\n') && matches!(self.set, Set::Katakana | Set::Jis0208) {
            self.set = Set::Ascii;
        }
        let graphic = |byte: u8| (0x21..=0x7E).contains(&byte);
        let shift = |byte: u8| matches!(byte, 0x0E | 0x0F);
        let step = match self.set {
            _ if shift(byte) => Step::Invalid(1),
            Set::Ascii if byte.is_ascii() => Step::Unit(u16::from(byte), 1),
            Set::Roman if byte.is_ascii() => {
                let unit = match byte {
                    b'\\' => 0xA5,
                    b'~' => 0x203E,
                    _ => u16::from(byte),
                };
                Step::Unit(unit, 1)
            }
            Set::Katakana if (0x21..=0x5F).contains(&byte) => Step::Unit(0xFF61 + u16::from(byte - 0x21), 1),
            Set::Ascii | Set::Roman | Set::Katakana => Step::Invalid(1),
            Set::Jis0208 => {
                let Some(&second) = bytes.get(1) else { return Step::More };
                if graphic(byte) && graphic(second) {
                    square(JIS0208, byte - 0x21, second - 0x21, 2)
                } else if graphic(second) || shift(second) || second == 0x1B {
                    Step::Invalid(1)
                } else {
                    Step::Invalid(2)
                }
            }
        };
        self.escaped = false;
        step
    }

    /// `rest` follows an ESC.
    fn escape(&mut self, rest: &[u8]) -> Step {
        for &(sequence, set) in ESCAPES {
            if rest.starts_with(sequence) {
                let length = 1 + sequence.len();
                let Some(set) = set else {
                    self.escaped = false;
                    return Step::Invalid(length);
                };
                self.set = set;
                // One escape sequence straight after another is an error too, after which
                // the next is not.
                self.escaped = !self.escaped;
                return if self.escaped { Step::Nothing(length) } else { Step::Invalid(length) };
            }
            if sequence.starts_with(rest) {
                return Step::More;
            }
        }
        // ESC alone is the error; what follows it is read again.
        self.escaped = false;
        Step::Invalid(1)
    }

    /// The text of `input` after what was kept, `flush` at the end of the stream. `None`:
    /// an error of a fatal decoder, or text that does not fit the room Node gives it.
    fn decode(&mut self, input: &[u8], flush: bool) -> Option<Vec<u16>> {
        // Node makes room for two units a byte, but at the end of a stream for all there is.
        // A chunk that completes much of what was kept can need more, and then it throws.
        let room = if flush { usize::MAX } else { input.len() * 2 };
        let mut out = Vec::with_capacity(input.len() + self.pending.len());
        // Bytes of earlier chunks still at the front of `pending`; an error keeps only those.
        let mut kept = self.pending.len();
        let mut next = 0;
        let mut unread = std::mem::take(&mut self.unread);
        while kept > 0 {
            // With no more room, ICU stops before whatever it has not read.
            if out.len() >= room && (unread || next < input.len()) {
                self.pending.truncate(kept);
                self.unread = unread;
                return None;
            }
            let mut bytes = std::mem::take(&mut self.pending);
            let step = self.step(&bytes);
            let used = match step {
                Step::More if next < input.len() => {
                    bytes.push(input[next]);
                    next += 1;
                    self.pending = bytes;
                    continue;
                }
                Step::More if !flush => {
                    self.pending = bytes;
                    return Some(out);
                }
                Step::More if self.fatal => return None,
                Step::More => {
                    out.push(REPLACEMENT);
                    return Some(out);
                }
                Step::Unit(_, used) | Step::Point(_, used) | Step::Nothing(used) | Step::Invalid(used) => used,
            };
            if !self.emit(&step, &mut out, room) {
                // ICU keeps the first byte of what followed an unpaired surrogate of an
                // earlier chunk, wherever that byte came from.
                let lone = self.fatal && matches!(self.encoding, Encoding::Utf16Le | Encoding::Utf16Be) && matches!(step, Step::Invalid(2));
                if lone && bytes.len() > used {
                    bytes.truncate(used + kept.saturating_sub(used).max(1));
                    bytes.drain(..used);
                } else if self.fatal && matches!(step, Step::Invalid(_)) {
                    bytes.truncate(kept.max(used));
                    bytes.drain(..used);
                } else {
                    // Out of room: nothing of this step was read.
                    bytes.truncate(kept);
                }
                // What UTF-16 keeps is the start of its next unit, which it has read.
                self.unread = !bytes.is_empty() && !matches!(self.encoding, Encoding::Utf16Le | Encoding::Utf16Be);
                self.pending = bytes;
                return None;
            }
            bytes.drain(..used);
            kept = kept.saturating_sub(used);
            unread = true;
            if kept == 0 {
                next -= bytes.len();
            } else {
                self.pending = bytes;
            }
        }
        let mut at = next;
        while at < input.len() {
            if out.len() >= room {
                return None;
            }
            // UTF-16 up to a surrogate is copied as it is, and fits: a byte has room for two units.
            let utf_16 = match self.encoding {
                Encoding::Utf16Le => Some(u16::from_le_bytes as fn([u8; 2]) -> u16),
                Encoding::Utf16Be => Some(u16::from_be_bytes as fn([u8; 2]) -> u16),
                _ => None,
            };
            if let Some(unit) = utf_16 {
                let (units, _) = input[at..].as_chunks::<2>();
                let before = out.len();
                out.extend(units.iter().map(|&pair| unit(pair)).take_while(|unit| !(0xD800..=0xDFFF).contains(unit)));
                if out.len() > before {
                    at += (out.len() - before) * 2;
                    continue;
                }
            }
            let plain = if input[at].is_ascii() { self.plain_length(&input[at..]) } else { 0 };
            if plain > 0 {
                if out.len() + plain > room {
                    return None;
                }
                out.extend(input[at..at + plain].iter().map(|&byte| u16::from(byte)));
                self.escaped = false;
                at += plain;
                continue;
            }
            let step = self.step(&input[at..]);
            match step {
                Step::More if !flush => {
                    self.pending.extend_from_slice(&input[at..]);
                    break;
                }
                Step::More if self.fatal => return None,
                Step::More => {
                    out.push(REPLACEMENT);
                    break;
                }
                Step::Unit(_, used) | Step::Point(_, used) | Step::Nothing(used) | Step::Invalid(used) => {
                    if !self.emit(&step, &mut out, room) {
                        return None;
                    }
                    at += used;
                }
            }
        }
        Some(out)
    }

    /// Adds what `step` decodes to: false when it may not.
    fn emit(&self, step: &Step, out: &mut Vec<u16>, room: usize) -> bool {
        let unit = match *step {
            Step::Unit(unit, _) => unit,
            Step::Invalid(_) if !self.fatal => REPLACEMENT,
            Step::Point(point, _) => {
                let mut units = [0; 2];
                let units = point.encode_utf16(&mut units);
                if out.len() + units.len() > room {
                    return false;
                }
                out.extend_from_slice(units);
                return true;
            }
            Step::Nothing(_) => return true,
            Step::Invalid(_) | Step::More => return false,
        };
        if out.len() >= room {
            return false;
        }
        out.push(unit);
        true
    }

    /// One call of `decode`: the chunk, and the byte order mark of UTF-16 taken off.
    fn chunk(&mut self, input: &[u8], flush: bool) -> Option<Vec<u16>> {
        let mut out = self.decode(input, flush)?;
        if !out.is_empty() {
            let utf16 = matches!(self.encoding, Encoding::Utf16Le | Encoding::Utf16Be);
            if utf16 && !self.ignore_bom && !self.started && out[0] == 0xFEFF {
                out.remove(0);
            }
            self.started = true;
        }
        Some(out)
    }
}

fn entry(unit: u16, length: usize) -> Step {
    match unit {
        INVALID => Step::Invalid(length),
        INVALID_LEAD => Step::Invalid(1),
        _ => Step::Unit(unit, length),
    }
}

fn pairs(table: Pairs, bytes: &[u8]) -> Step {
    let lead = bytes[0];
    match bytes.get(1) {
        Some(&second) => match table.pair(lead, second) {
            Some(unit) => entry(unit, 2),
            None => entry(table.alone(lead), 1),
        },
        // A second byte of 0 tells whether `lead` is one.
        None if table.pair(lead, 0).is_some() => Step::More,
        None => entry(table.alone(lead), 1),
    }
}

/// A code of a table of 94 rows of 94.
fn square(table: &[u8], row: u8, column: u8, length: usize) -> Step {
    match unit_at(table, usize::from(row) * 94 + usize::from(column)) {
        INVALID => Step::Invalid(length),
        unit => Step::Unit(unit, length),
    }
}

fn utf_16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Step {
    let (units, _) = bytes.as_chunks::<2>();
    match units {
        [] => Step::More,
        [first, rest @ ..] => match (unit(*first), rest) {
            (0xD800..=0xDBFF, []) => Step::More,
            (high @ 0xD800..=0xDBFF, [second, ..]) => match char::decode_utf16([high, unit(*second)]).next() {
                Some(Ok(point)) => Step::Point(point, 4),
                _ => Step::Invalid(2),
            },
            (0xDC00..=0xDFFF, _) => Step::Invalid(2),
            (unit, _) => Step::Unit(unit, 2),
        },
    }
}

fn euc_jp(bytes: &[u8]) -> Step {
    // Three bytes after SS3: JIS X 0212.
    if bytes[0] != 0x8F {
        return pairs(Pairs(EUC_JP), bytes);
    }
    match bytes.get(1) {
        None => Step::More,
        Some(&row @ 0xA1..=0xFE) => match bytes.get(2) {
            None => Step::More,
            Some(&column @ 0xA1..=0xFE) => square(JIS0212, row - 0xA1, column - 0xA1, 3),
            Some(_) => Step::Invalid(1),
        },
        Some(0xA0 | 0xFF) => Step::Invalid(2),
        Some(_) => Step::Invalid(1),
    }
}

fn gb18030(bytes: &[u8]) -> Step {
    let table = Pairs(GB18030);
    let (lead @ 0x81..=0xFE, Some(&second @ 0x30..=0x39)) = (bytes[0], bytes.get(1)) else {
        return pairs(table, bytes);
    };
    let Some(&third) = bytes.get(2) else { return Step::More };
    if !(0x81..=0xFE).contains(&third) {
        return Step::Invalid(1);
    }
    let Some(&fourth) = bytes.get(3) else { return Step::More };
    if !fourth.is_ascii_digit() {
        return Step::Invalid(1);
    }
    let linear = u32::from(lead - 0x81) * 12600
        + u32::from(second - 0x30) * 1260
        + u32::from(third - 0x81) * 10
        + u32::from(fourth - 0x30);
    let point = gb18030_point(linear).and_then(char::from_u32);
    match point {
        Some(point) => Step::Point(point, 4),
        None => Step::Invalid(4),
    }
}

/// The code point of the four-byte code at `linear` among all of them.
fn gb18030_point(linear: u32) -> Option<u32> {
    const SUPPLEMENTARY: u32 = 189_000;
    if linear >= SUPPLEMENTARY {
        let past = linear - SUPPLEMENTARY;
        return (past < 0x10_0000).then(|| 0x1_0000 + past);
    }
    let (runs, _) = GB18030_RUNS.as_chunks::<8>();
    let field = |run: &[u8; 8], at: usize| u32::from_le_bytes([run[at], run[at + 1], run[at + 2], run[at + 3]]);
    // The first run starts at 0.
    let run = &runs[runs.partition_point(|run| field(run, 0) <= linear) - 1];
    let first = field(run, 4);
    (first != u32::MAX).then(|| first + (linear - field(run, 0)))
}

/// A whole input in the single-byte encoding `table`; `None` for a byte it has not, if `fatal`.
fn single_byte(table: usize, mut bytes: &[u8], fatal: bool) -> Option<Vec<u16>> {
    let high = &SINGLE_BYTE[table * 256..][..256];
    let mut out = Vec::with_capacity(bytes.len());
    while !bytes.is_empty() {
        let plain = ascii_length(bytes);
        out.extend(bytes[..plain].iter().map(|&byte| u16::from(byte)));
        bytes = &bytes[plain..];
        let others = bytes.iter().take_while(|byte| !byte.is_ascii()).count();
        for &byte in &bytes[..others] {
            let unit = unit_at(high, usize::from(byte - 0x80));
            if unit == REPLACEMENT && fatal {
                return None;
            }
            out.push(unit);
        }
        bytes = &bytes[others..];
    }
    Some(out)
}

/// What a whole input decodes to: ASCII is copied as it is.
enum Text {
    Ascii(Vec<u8>),
    Units(Vec<u16>),
}

impl Text {
    fn string(self, cx: &mut Cx) -> Result<JsString, Throw> {
        match self {
            Text::Ascii(bytes) => cx.string_from_latin1(&bytes),
            Text::Units(units) => cx.string_from_units(&units),
        }
    }
}

thread_local! {
    static DECODERS: RefCell<Handles<Decoder>> = const { RefCell::new(Handles::new()) };
}

/// Registers `vela:node/encoding`.
pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/encoding")
        .function(
            "decodeSingleByte",
            |cx: &mut Cx, table: f64, view: TypedArray<u8>, fatal: bool| -> Result<Option<JsString>, Throw> {
                let bytes = cx.slice(view)?;
                let text = if bytes.is_ascii() {
                    Some(Text::Ascii(bytes.to_vec()))
                } else {
                    single_byte(table as usize, bytes, fatal).map(Text::Units)
                };
                text.map(|text| text.string(cx)).transpose()
            },
        )
        .and_then(|module| {
            // All of an input at once, with no state to keep.
            module.function(
                "decodeAll",
                |cx: &mut Cx, encoding: f64, view: TypedArray<u8>, fatal: bool, ignore_bom: bool| -> Result<Option<JsString>, Throw> {
                    let mut decoder = Decoder::new(Encoding::from_number(encoding), fatal, ignore_bom);
                    let bytes = cx.slice(view)?;
                    let text = if decoder.plain_length(bytes) == bytes.len() {
                        Some(Text::Ascii(bytes.to_vec()))
                    } else {
                        decoder.chunk(bytes, true).map(Text::Units)
                    };
                    text.map(|text| text.string(cx)).transpose()
                },
            )
        })
        .and_then(|module| {
            // A decoder for a stream: the number `decodeChunk` knows it by.
            module.function("openDecoder", |_: &mut Cx, encoding: f64, fatal: bool, ignore_bom: bool| -> Result<f64, Throw> {
                let decoder = Decoder::new(Encoding::from_number(encoding), fatal, ignore_bom);
                Ok(f64::from(DECODERS.with_borrow_mut(|decoders| decoders.insert(decoder))))
            })
        })
        .and_then(|module| {
            // The next chunk of a stream; `flush` ends it and lets the decoder go.
            module.function(
                "decodeChunk",
                |cx: &mut Cx, handle: f64, view: TypedArray<u8>, flush: bool| -> Result<Option<JsString>, Throw> {
                    let handle = handle as u32;
                    let bytes = cx.slice(view)?;
                    let text = DECODERS.with_borrow_mut(|decoders| {
                        if flush {
                            decoders.remove(handle)?.chunk(bytes, true)
                        } else {
                            decoders.get(handle)?.chunk(bytes, false)
                        }
                    });
                    text.map(|text| cx.string_from_units(&text)).transpose()
                },
            )
        })
        .expect("vela:node/encoding registers once");
}
