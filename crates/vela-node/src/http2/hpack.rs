//! HPACK (RFC 7541), as nghttp2's `nghttp2_hd.c` has it: what it indexes, when it uses the Huffman
//! code, and how the sizes of the tables change.

use std::collections::VecDeque;

/// The header table's size where nothing says another.
pub(super) const DEFAULT_TABLE_SIZE: usize = 4096;

/// What an entry of a table counts for besides its text.
const ENTRY_OVERHEAD: usize = 32;

/// The longest a name or value may be in a block; the Huffman code may make 8/5 of that of it.
const MAX_STRING: usize = 65536;

static STATIC: [(&[u8], &[u8]); 61] = [
    (b":authority", b""),
    (b":method", b"GET"),
    (b":method", b"POST"),
    (b":path", b"/"),
    (b":path", b"/index.html"),
    (b":scheme", b"http"),
    (b":scheme", b"https"),
    (b":status", b"200"),
    (b":status", b"204"),
    (b":status", b"206"),
    (b":status", b"304"),
    (b":status", b"400"),
    (b":status", b"404"),
    (b":status", b"500"),
    (b"accept-charset", b""),
    (b"accept-encoding", b"gzip, deflate"),
    (b"accept-language", b""),
    (b"accept-ranges", b""),
    (b"accept", b""),
    (b"access-control-allow-origin", b""),
    (b"age", b""),
    (b"allow", b""),
    (b"authorization", b""),
    (b"cache-control", b""),
    (b"content-disposition", b""),
    (b"content-encoding", b""),
    (b"content-language", b""),
    (b"content-length", b""),
    (b"content-location", b""),
    (b"content-range", b""),
    (b"content-type", b""),
    (b"cookie", b""),
    (b"date", b""),
    (b"etag", b""),
    (b"expect", b""),
    (b"expires", b""),
    (b"from", b""),
    (b"host", b""),
    (b"if-match", b""),
    (b"if-modified-since", b""),
    (b"if-none-match", b""),
    (b"if-range", b""),
    (b"if-unmodified-since", b""),
    (b"last-modified", b""),
    (b"link", b""),
    (b"location", b""),
    (b"max-forwards", b""),
    (b"proxy-authenticate", b""),
    (b"proxy-authorization", b""),
    (b"range", b""),
    (b"referer", b""),
    (b"refresh", b""),
    (b"retry-after", b""),
    (b"server", b""),
    (b"set-cookie", b""),
    (b"strict-transport-security", b""),
    (b"transfer-encoding", b""),
    (b"user-agent", b""),
    (b"vary", b""),
    (b"via", b""),
    (b"www-authenticate", b""),
];

/// How long the Huffman code of each byte is. The codes are canonical: they follow from it.
#[rustfmt::skip]
const LENGTHS: [u8; 256] = [
    13, 23, 28, 28, 28, 28, 28, 28, 28, 24, 30, 28, 28, 30, 28, 28, 28, 28, 28, 28, 28, 28, 30, 28, 28, 28, 28, 28, 28, 28, 28, 28,
    6, 10, 10, 12, 13, 6, 8, 11, 10, 10, 8, 11, 8, 6, 6, 6, 5, 5, 5, 6, 6, 6, 6, 6, 6, 6, 7, 8, 15, 6, 12, 10,
    13, 6, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 8, 7, 8, 13, 19, 13, 14, 6,
    15, 5, 6, 5, 6, 5, 6, 6, 6, 5, 7, 7, 6, 6, 6, 5, 6, 7, 6, 5, 5, 6, 7, 7, 7, 7, 7, 15, 11, 14, 13, 28,
    20, 22, 20, 20, 22, 22, 22, 23, 22, 23, 23, 23, 23, 23, 24, 23, 24, 24, 22, 23, 24, 23, 23, 23, 23, 21, 22, 23, 22, 23, 23, 24,
    22, 21, 20, 22, 22, 23, 23, 21, 23, 22, 22, 24, 21, 22, 23, 23, 21, 21, 22, 21, 23, 22, 23, 23, 20, 22, 22, 22, 23, 22, 22, 23,
    26, 26, 20, 19, 22, 23, 22, 25, 26, 26, 26, 27, 27, 26, 24, 25, 19, 21, 26, 27, 27, 26, 27, 24, 21, 21, 26, 26, 28, 27, 27, 27,
    20, 24, 20, 21, 22, 21, 21, 23, 22, 22, 25, 25, 24, 24, 26, 23, 26, 27, 26, 26, 27, 27, 27, 27, 27, 28, 27, 27, 27, 27, 27, 26,
];
const SHORTEST: usize = 5;
const LONGEST: usize = 30;

struct Huffman {
    codes: [u32; 256],
    /// The bytes, those of shorter codes first.
    order: [u8; 256],
    /// For each length its first code, and where in `order` that is.
    first: [(u32, u32); LONGEST + 1],
    /// For each length the first 32 bits that are past its codes.
    limit: [u64; LONGEST + 1],
}

static HUFFMAN: Huffman = {
    let mut huffman =
        Huffman { codes: [0; 256], order: [0; 256], first: [(0, 0); LONGEST + 1], limit: [0; LONGEST + 1] };
    let (mut code, mut count, mut length) = (0u32, 0usize, 1usize);
    while length <= LONGEST {
        code <<= 1;
        huffman.first[length] = (code, count as u32);
        let mut byte = 0;
        while byte < 256 {
            if LENGTHS[byte] as usize == length {
                huffman.codes[byte] = code;
                huffman.order[count] = byte as u8;
                code += 1;
                count += 1;
            }
            byte += 1;
        }
        huffman.limit[length] = (code as u64) << (32 - length);
        length += 1;
    }
    huffman
};

/// Why the next header of a block cannot be read.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Unread {
    /// `NGHTTP2_ERR_HEADER_COMP`.
    Invalid,
    /// The rest of it did not come yet.
    Incomplete,
}
use Unread::{Incomplete, Invalid};

fn huffman_len(text: &[u8]) -> usize {
    text.iter().map(|&byte| LENGTHS[byte as usize] as usize).sum::<usize>().div_ceil(8)
}

fn huffman_encode(text: &[u8], out: &mut Vec<u8>) {
    let (mut bits, mut count) = (0u64, 0u32);
    for &byte in text {
        let length = u32::from(LENGTHS[byte as usize]);
        bits = bits << length | u64::from(HUFFMAN.codes[byte as usize]);
        count += length;
        while count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    if count > 0 {
        let padding = 8 - count;
        out.push((bits << padding) as u8 | ((1u16 << padding) - 1) as u8);
    }
}

fn huffman_decode(text: &[u8], out: &mut Vec<u8>) -> Result<(), Unread> {
    // The next bits, from the highest one.
    let (mut bits, mut count, mut at) = (0u64, 0usize, 0);
    loop {
        while count <= 56 && at < text.len() {
            bits |= u64::from(text[at]) << (56 - count);
            count += 8;
            at += 1;
        }
        let window = bits >> 32;
        let length = (SHORTEST..=LONGEST).find(|&length| window < HUFFMAN.limit[length]);
        match length {
            Some(length) if length <= count => {
                let (code, from) = HUFFMAN.first[length];
                out.push(HUFFMAN.order[(from + (window >> (32 - length)) as u32 - code) as usize]);
                bits <<= length;
                count -= length;
            }
            // What is left is padding: fewer than eight bits, all of them set.
            _ if count == 0 || count < 8 && bits >> (64 - count) == (1 << count) - 1 => return Ok(()),
            _ => return Err(Invalid),
        }
    }
}

fn encode_integer(value: usize, prefix: u32, first: u8, out: &mut Vec<u8>) {
    let most = (1usize << prefix) - 1;
    if value < most {
        out.push(first | value as u8);
        return;
    }
    out.push(first | most as u8);
    let mut rest = value - most;
    while rest >= 128 {
        out.push(rest as u8 | 128);
        rest >>= 7;
    }
    out.push(rest as u8);
}

fn encode_string(text: &[u8], out: &mut Vec<u8>) {
    let length = huffman_len(text);
    if length < text.len() {
        encode_integer(length, 7, 0x80, out);
        huffman_encode(text, out);
    } else {
        encode_integer(text.len(), 7, 0, out);
        out.extend_from_slice(text);
    }
}

/// One over `max` is invalid as soon as that shows.
fn decode_integer(block: &[u8], at: &mut usize, prefix: u32, max: usize) -> Result<usize, Unread> {
    let within = |value: u32| if value as usize > max { Err(Invalid) } else { Ok(value as usize) };
    let most = (1u32 << prefix) - 1;
    let first = u32::from(*block.get(*at).ok_or(Incomplete)?) & most;
    *at += 1;
    if first < most {
        return within(first);
    }
    let mut value = first;
    let mut shift = 0;
    loop {
        within(value)?;
        let byte = u32::from(*block.get(*at).ok_or(Incomplete)?);
        *at += 1;
        let part = byte & 127;
        if shift >= 32 || part << shift >> shift != part {
            return Err(Invalid);
        }
        value = value.checked_add(part << shift).ok_or(Invalid)?;
        if byte & 128 == 0 {
            return within(value);
        }
        shift += 7;
    }
}

fn decode_string(block: &[u8], at: &mut usize, out: &mut Vec<u8>) -> Result<(), Unread> {
    let packed = block.get(*at).ok_or(Incomplete)? & 0x80 != 0;
    let length = decode_integer(block, at, 7, MAX_STRING)?;
    let text = block.get(*at..).and_then(|rest| rest.get(..length)).ok_or(Incomplete)?;
    *at += length;
    if packed {
        return huffman_decode(text, out);
    }
    out.extend_from_slice(text);
    Ok(())
}

struct Entry {
    /// The name, and the value after it.
    text: Box<[u8]>,
    name: usize,
}

impl Entry {
    fn split(&self) -> (&[u8], &[u8]) {
        self.text.split_at(self.name)
    }

    fn size(&self) -> usize {
        self.text.len() + ENTRY_OVERHEAD
    }
}

/// A dynamic table.
struct Table {
    entries: VecDeque<Entry>,
    size: usize,
    max: usize,
}

impl Table {
    fn new(max: usize) -> Self {
        Self { entries: VecDeque::new(), size: 0, max }
    }

    fn resize(&mut self, max: usize) {
        self.max = max;
        self.shrink(max);
    }

    fn shrink(&mut self, size: usize) {
        while self.size > size
            && let Some(entry) = self.entries.pop_back()
        {
            self.size -= entry.size();
        }
    }

    fn add(&mut self, name: &[u8], value: &[u8]) {
        let size = name.len() + value.len() + ENTRY_OVERHEAD;
        self.shrink(self.max.saturating_sub(size));
        // One that is larger than the table only empties it.
        if size <= self.max {
            self.entries.push_front(Entry { text: [name, value].concat().into(), name: name.len() });
            self.size += size;
        }
    }

    fn last_index(&self) -> usize {
        STATIC.len() + self.entries.len()
    }

    /// The header of an index, which counts from 1.
    fn get(&self, index: usize) -> Result<(&[u8], &[u8]), Unread> {
        let at = index.checked_sub(1).ok_or(Invalid)?;
        match STATIC.get(at) {
            Some(&header) => Ok(header),
            None => self.entries.get(at - STATIC.len()).map(Entry::split).ok_or(Invalid),
        }
    }
}

/// What a header block has at a place.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Field {
    /// A header; `true` when it may never be indexed.
    Header(bool),
    End,
}

pub(super) struct Decoder {
    table: Table,
    /// How large the peer may make the table.
    limit: usize,
    /// The table became smaller, which the next block has to begin with.
    due: Option<usize>,
    /// A block begins, where alone the table's size may change.
    begins: bool,
}

impl Decoder {
    pub(super) fn new() -> Self {
        Self { table: Table::new(DEFAULT_TABLE_SIZE), limit: DEFAULT_TABLE_SIZE, due: None, begins: true }
    }

    pub(super) fn table_size(&self) -> usize {
        self.table.size
    }

    /// The peer has our `SETTINGS_HEADER_TABLE_SIZE`.
    pub(super) fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        if limit < self.table.max {
            self.due = Some(self.due.map_or(limit, |due| due.min(limit)));
            self.table.resize(limit);
        }
    }

    /// A header block begins.
    pub(super) fn begin(&mut self) {
        self.begins = true;
    }

    /// Reads the next header of `block` into `name` and `value`. When it is not all there, it is read from
    /// the same `at` once it is.
    /// One that is `ignored` is only read as far as the table needs it: a byte may stand for a long header.
    pub(super) fn next(
        &mut self, block: &[u8], at: &mut usize, ignored: bool, name: &mut Vec<u8>, value: &mut Vec<u8>,
    ) -> Result<Field, Unread> {
        name.clear();
        value.clear();
        if self.begins {
            while block.get(*at).is_some_and(|byte| byte & 0xe0 == 0x20) {
                let size = decode_integer(block, at, 5, self.due.unwrap_or(self.limit))?;
                self.due = None;
                self.table.resize(size);
            }
        }
        let Some(&first) = block.get(*at) else { return Ok(Field::End) };
        if self.due.is_some() {
            return Err(Invalid);
        }
        self.begins = false;
        let last = self.table.last_index();
        if first & 0x80 != 0 {
            let (known, text) = self.table.get(decode_integer(block, at, 7, last)?)?;
            if !ignored {
                name.extend_from_slice(known);
                value.extend_from_slice(text);
            }
            return Ok(Field::Header(false));
        }
        let index = match first & 0xf0 {
            // A new size of the table is only allowed at the beginning.
            0x20 | 0x30 => return Err(Invalid),
            0x00 | 0x10 => decode_integer(block, at, 4, last)?,
            _ => decode_integer(block, at, 6, last)?,
        };
        if index == 0 {
            decode_string(block, at, name)?;
        } else {
            name.extend_from_slice(self.table.get(index)?.0);
        }
        decode_string(block, at, value)?;
        if first & 0x40 != 0 {
            self.table.add(name, value);
        }
        Ok(Field::Header(first & 0xf0 == 0x10))
    }
}

/// How a header that is not in the table is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Indexing {
    Add,
    Without,
    Never,
}

pub(super) struct Encoder {
    table: Table,
    /// How large the table may be, whatever the peer allows.
    limit: usize,
    /// The table's size changed: the smallest it was since the last block.
    changed: Option<usize>,
}

impl Encoder {
    pub(super) fn new(limit: usize) -> Self {
        let max = limit.min(DEFAULT_TABLE_SIZE);
        Self { table: Table::new(max), limit, changed: (max < DEFAULT_TABLE_SIZE).then_some(max) }
    }

    pub(super) fn table_size(&self) -> usize {
        self.table.size
    }

    /// The peer's `SETTINGS_HEADER_TABLE_SIZE`.
    pub(super) fn set_max(&mut self, max: usize) {
        let max = max.min(self.limit);
        self.changed = Some(self.changed.map_or(max, |least| least.min(max)));
        self.table.resize(max);
    }

    /// Begins a header block.
    pub(super) fn begin(&mut self, out: &mut Vec<u8>) {
        if let Some(least) = self.changed.take() {
            if least < self.table.max {
                encode_integer(least, 5, 0x20, out);
            }
            encode_integer(self.table.max, 5, 0x20, out);
        }
    }

    fn indexing(&self, name: &[u8], value: &[u8], never: bool) -> Indexing {
        match name {
            _ if never => Indexing::Never,
            b"authorization" => Indexing::Never,
            b"cookie" if value.len() < 20 => Indexing::Never,
            b":path" | b"age" | b"content-length" | b"etag" | b"if-modified-since" | b"if-none-match" | b"location"
            | b"set-cookie" => Indexing::Without,
            _ if name.len() + value.len() + ENTRY_OVERHEAD > self.table.max * 3 / 4 => Indexing::Without,
            _ => Indexing::Add,
        }
    }

    /// Writes a header; one with `never` is not indexed here nor by who passes it on.
    pub(super) fn encode(&mut self, name: &[u8], value: &[u8], never: bool, out: &mut Vec<u8>) {
        let indexing = self.indexing(name, value, never);
        let mut named = 0;
        let known = STATIC.iter().copied().chain(self.table.entries.iter().map(Entry::split));
        for (at, (its_name, its_value)) in known.enumerate() {
            if its_name != name {
                continue;
            }
            if indexing != Indexing::Never && its_value == value {
                encode_integer(at + 1, 7, 0x80, out);
                return;
            }
            if named == 0 {
                named = at + 1;
            }
        }
        let (prefix, first) = match indexing {
            Indexing::Add => (6, 0x40),
            Indexing::Without => (4, 0),
            Indexing::Never => (4, 0x10),
        };
        encode_integer(named, prefix, first, out);
        if named == 0 {
            encode_string(name, out);
        }
        encode_string(value, out);
        if indexing == Indexing::Add {
            self.table.add(name, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(decoder: &mut Decoder, block: &[u8]) -> Result<Vec<(String, String, bool)>, Unread> {
        decoder.begin();
        let (mut at, mut name, mut value, mut headers) = (0, Vec::new(), Vec::new(), Vec::new());
        while let Field::Header(never) = decoder.next(block, &mut at, false, &mut name, &mut value)? {
            let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
            headers.push((text(&name), text(&value), never));
        }
        Ok(headers)
    }

    fn hex(text: &str) -> Vec<u8> {
        text.as_bytes().chunks(2).map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap()).collect()
    }

    fn encode(encoder: &mut Encoder, headers: &[(&str, &str)]) -> Vec<u8> {
        let mut out = Vec::new();
        encoder.begin(&mut out);
        for (name, value) in headers {
            encoder.encode(name.as_bytes(), value.as_bytes(), false, &mut out);
        }
        out
    }

    /// RFC 7541, C.4: requests with the Huffman code.
    #[test]
    fn the_rfcs_requests() {
        let mut decoder = Decoder::new();
        let first = decode(&mut decoder, &hex("828684418cf1e3c2e5f23a6ba0ab90f4ff")).unwrap();
        assert_eq!(first[3], (":authority".into(), "www.example.com".into(), false));
        assert_eq!(decoder.table_size(), 57);
        let second = decode(&mut decoder, &hex("828684be5886a8eb10649cbf")).unwrap();
        assert_eq!(second[4], ("cache-control".into(), "no-cache".into(), false));
        let third = decode(&mut decoder, &hex("828785bf408825a849e95ba97d7f8925a849e95bb8e8b4bf")).unwrap();
        assert_eq!(third[4], ("custom-key".into(), "custom-value".into(), false));
        assert_eq!(decoder.table_size(), 164);
    }

    /// RFC 7541, C.6: a table of 256 bytes, from which entries are evicted.
    #[test]
    fn entries_are_evicted() {
        let mut decoder = Decoder::new();
        decoder.table.resize(256);
        decode(
            &mut decoder,
            &hex("488264025885aec3771a4b6196d07abe941054d444a8200595040b8166e082a62d1bff6e919d29ad171863c78f0b97c8e9ae82ae43d3"),
        )
        .unwrap();
        assert_eq!(decoder.table_size(), 222);
        let second = decode(&mut decoder, &hex("4883640effc1c0bf")).unwrap();
        assert_eq!(second[0], (":status".into(), "307".into(), false));
        assert_eq!(second[3].1, "https://www.example.com");
        assert_eq!(decoder.table_size(), 222);
    }

    #[test]
    fn every_byte_has_its_code() {
        let all: Vec<u8> = (0..=255).collect();
        let mut packed = Vec::new();
        huffman_encode(&all, &mut packed);
        assert_eq!(packed.len(), huffman_len(&all));
        let mut back = Vec::new();
        huffman_decode(&packed, &mut back).unwrap();
        assert_eq!(back, all);
        // Padding that is too long, or not of ones.
        assert_eq!(huffman_decode(&[0x1f, 0xff], &mut Vec::new()), Err(Invalid));
        assert_eq!(huffman_decode(&[0x18], &mut Vec::new()), Err(Invalid));
        assert_eq!(huffman_decode(&[0x1f], &mut Vec::new()), Ok(()));
    }

    /// The headers a Node server answers with, up to the date.
    #[test]
    fn writes_what_nghttp2_does() {
        let mut encoder = Encoder::new(DEFAULT_TABLE_SIZE);
        assert_eq!(encode(&mut encoder, &[(":status", "200"), ("x-a", "b")]), hex("884003782d610162"));
        assert_eq!(encoder.table_size(), 36);
        assert_eq!(encode(&mut encoder, &[("x-a", "b"), ("etag", "1"), ("etag", "1")]), hex("be0f1301310f130131"));
        assert_eq!(encode(&mut encoder, &[("authorization", "x")]), hex("1f080178"));
    }

    #[test]
    fn blocks_that_are_wrong() {
        for block in ["80", "fe", "ff", "7f", "ffffffffff", "7f8f01", "3fe21f", "8220", "0001617f82ff03"] {
            assert_eq!(decode(&mut Decoder::new(), &hex(block)), Err(Invalid), "{block}");
        }
        for block in ["1f", "0005", "3fe1", "0001617f81ff03"] {
            assert_eq!(decode(&mut Decoder::new(), &hex(block)), Err(Incomplete), "{block}");
        }
        assert_eq!(decode(&mut Decoder::new(), &hex("10036162630178")), Ok(vec![("abc".into(), "x".into(), true)]));
    }

    #[test]
    fn tables_change_their_size() {
        let mut encoder = Encoder::new(DEFAULT_TABLE_SIZE);
        encoder.set_max(0);
        encoder.set_max(100);
        assert_eq!(encode(&mut encoder, &[]), hex("203f45"));
        let mut decoder = Decoder::new();
        decoder.set_limit(100);
        assert_eq!(decode(&mut decoder, &hex("82")), Err(Invalid));
        assert_eq!(decode(&mut decoder, &hex("3f4582")).map(|headers| headers.len()), Ok(1));
        assert_eq!(decode(&mut decoder, &hex("82")).map(|headers| headers.len()), Ok(1));
    }
}
