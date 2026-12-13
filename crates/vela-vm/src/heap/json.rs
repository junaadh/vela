//! `JSON.parse`'s reading of text into values, and `JSON.stringify`'s quoting of
//! strings. The rest of `JSON` (revivers, replacers, `toJSON`, indentation) is the
//! prelude's (builtins/json.ts).

use super::Heap;
use crate::RunError;
use crate::shape;
use crate::value::{Pool, Val};

/// Nesting deeper than this is a `RangeError` rather than a native stack overflow.
const MAX_DEPTH: usize = 5000;

/// What went wrong reading JSON text.
enum Problem {
    /// The text ended where a value or a token was due.
    End,
    /// The unit at this index cannot be there.
    At(usize),
    TooDeep,
}

struct Reader<'a> {
    units: &'a [u16],
    at: usize,
    /// Whether to record each value's source text for a reviver's `context`.
    sources: bool,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u16> {
        self.units.get(self.at).copied()
    }

    fn white(&mut self) {
        while matches!(self.peek(), Some(0x20 | 0x09 | 0x0A | 0x0D)) {
            self.at += 1;
        }
    }

    fn unexpected(&self) -> Problem {
        if self.at >= self.units.len() {
            Problem::End
        } else {
            Problem::At(self.at)
        }
    }

    fn expect(&mut self, unit: u8) -> Result<(), Problem> {
        if self.peek() == Some(u16::from(unit)) {
            self.at += 1;
            Ok(())
        } else {
            Err(self.unexpected())
        }
    }

    fn literal(&mut self, word: &str) -> Result<(), Problem> {
        for byte in word.bytes() {
            self.expect(byte)?;
        }
        Ok(())
    }

    fn string(&mut self) -> Result<Vec<u16>, Problem> {
        self.expect(b'"')?;
        let mut out = Vec::new();
        loop {
            let Some(unit) = self.peek() else {
                return Err(Problem::End);
            };
            match unit {
                0x22 => {
                    self.at += 1;
                    return Ok(out);
                }
                0x5C => {
                    self.at += 1;
                    let Some(escape) = self.peek() else {
                        return Err(Problem::End);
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
                                    .ok_or_else(|| self.unexpected())?;
                                value = value * 16 + digit as u16;
                            }
                            value
                        }
                        _ => return Err(Problem::At(self.at)),
                    };
                    out.push(decoded);
                    self.at += 1;
                }
                // Control characters must be escaped.
                0x00..=0x1F => return Err(Problem::At(self.at)),
                _ => {
                    out.push(unit);
                    self.at += 1;
                }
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
            _ => return Err(self.unexpected()),
        }
        if self.peek() == Some(u16::from(b'.')) {
            self.at += 1;
            if digits(self) == 0 {
                return Err(self.unexpected());
            }
        }
        if matches!(self.peek(), Some(0x65 | 0x45)) {
            self.at += 1;
            if matches!(self.peek(), Some(0x2B | 0x2D)) {
                self.at += 1;
            }
            if digits(self) == 0 {
                return Err(self.unexpected());
            }
        }
        let text: String = self.units[start..self.at]
            .iter()
            .map(|&u| u as u8 as char)
            .collect();
        Ok(text.parse().unwrap_or(f64::NAN))
    }
}

impl Heap {
    /// The next value, and with `reader.sources` its record: for a primitive
    /// `[source, value]`, for an array an array of its elements' records, for an object
    /// a null-prototype object of its properties'.
    fn json_value(
        &mut self,
        pool: Pool<'_>,
        reader: &mut Reader<'_>,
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
                let object = self.new_object(4)?;
                let record = if reader.sources {
                    self.new_object_proto(Val::NULL)?
                } else {
                    Val::UNDEFINED
                };
                reader.white();
                if reader.peek() == Some(u16::from(b'}')) {
                    reader.at += 1;
                    return Ok(Ok((object, record)));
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
                    let atom = self.atom(pool, &key);
                    self.define(pool, object, atom, item, shape::DATA)?;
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
                        _ => return Ok(Err(reader.unexpected())),
                    }
                }
                return Ok(Ok((object, record)));
            }
            Some(0x5B) => {
                reader.at += 1;
                let mut items = Vec::new();
                let mut records = Vec::new();
                reader.white();
                if reader.peek() == Some(u16::from(b']')) {
                    reader.at += 1;
                } else {
                    loop {
                        match self.json_value(pool, reader, depth + 1)? {
                            Ok((item, record)) => {
                                items.push(item);
                                records.push(record);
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
                            _ => return Ok(Err(reader.unexpected())),
                        }
                    }
                }
                let array = self.new_array(items.into_iter())?;
                let record = if reader.sources {
                    self.new_array(records.into_iter())?
                } else {
                    Val::UNDEFINED
                };
                return Ok(Ok((array, record)));
            }
            Some(0x22) => match reader.string() {
                Ok(units) => self.alloc_str(&units)?,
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
            let source = self.alloc_str(&reader.units[start..reader.at])?;
            self.new_array([source, value].into_iter())?
        } else {
            Val::UNDEFINED
        };
        Ok(Ok((value, record)))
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
        let units = self.to_units(pool, text)?;
        let mut reader = Reader {
            units: &units,
            at: 0,
            sources: sources.truthy(),
        };
        let mut outcome = self.json_value(pool, &mut reader, 0)?;
        if outcome.is_ok() {
            reader.white();
            if reader.at < units.len() {
                outcome = Err(Problem::At(reader.at));
            }
        }
        let message = match outcome {
            Ok((value, record)) if reader.sources => {
                return self.new_array([value, record].into_iter());
            }
            Ok((value, _)) => return self.new_array([value].into_iter()),
            Err(Problem::End) => "SyntaxError: Unexpected end of JSON input".to_string(),
            Err(Problem::TooDeep) => "RangeError: JSON nested too deeply".to_string(),
            Err(Problem::At(at)) => {
                let shown = String::from_utf16_lossy(&units[at..at + 1]);
                let context = String::from_utf16_lossy(
                    &units[at.saturating_sub(10)..(at + 10).min(units.len())],
                );
                format!(
                    "SyntaxError: Unexpected token '{shown}' at position {at} in JSON: ...{context}..."
                )
            }
        };
        let message: Vec<u16> = message.encode_utf16().collect();
        self.alloc_str(&message)
    }

    /// `jsonQuote(text)`: QuoteJSONString, `text` in double quotes with the escapes
    /// JSON needs (and lone surrogates as `\\u` escapes).
    pub(crate) fn json_quote(&mut self, pool: Pool<'_>, text: Val) -> Result<Val, RunError> {
        let units = self.to_units(pool, text)?;
        let mut out: Vec<u16> = Vec::with_capacity(units.len() + 2);
        out.push(u16::from(b'"'));
        let hex = |out: &mut Vec<u16>, unit: u16| {
            out.extend("\\u".encode_utf16());
            out.extend(format!("{unit:04x}").encode_utf16());
        };
        let mut i = 0;
        while i < units.len() {
            let unit = units[i];
            match unit {
                0x08 => out.extend("\\b".encode_utf16()),
                0x09 => out.extend("\\t".encode_utf16()),
                0x0A => out.extend("\\n".encode_utf16()),
                0x0C => out.extend("\\f".encode_utf16()),
                0x0D => out.extend("\\r".encode_utf16()),
                0x22 => out.extend("\\\"".encode_utf16()),
                0x5C => out.extend("\\\\".encode_utf16()),
                0x00..=0x1F => hex(&mut out, unit),
                0xD800..=0xDBFF
                    if units
                        .get(i + 1)
                        .is_some_and(|next| (0xDC00..=0xDFFF).contains(next)) =>
                {
                    out.push(unit);
                    out.push(units[i + 1]);
                    i += 1;
                }
                0xD800..=0xDFFF => hex(&mut out, unit),
                _ => out.push(unit),
            }
            i += 1;
        }
        out.push(u16::from(b'"'));
        self.alloc_str(&out)
    }
}
