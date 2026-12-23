//! Node's `internalBinding('http_parser')`: llhttp 9.4's state machine, with what
//! src/node_http_parser.cc keeps around it.
//!
//! llhttp calls back while it parses. This one stops: [Parser::run] gives the next [Event], and
//! goes on from there when it is called again, so no JavaScript runs inside it.

use crate::handles::Handles;
use std::cell::RefCell;
use std::time::{Duration, Instant};
use vela_host::{Module, RegistrationError, Registry};
use vela_vm::{Cx, JsValue, Key, Throw, TypedArray};

// `kLenient…` of the binding.
const LENIENT_HEADERS: u16 = 1;
const LENIENT_CHUNKED_LENGTH: u16 = 1 << 1;
const LENIENT_KEEP_ALIVE: u16 = 1 << 2;
const LENIENT_TRANSFER_ENCODING: u16 = 1 << 3;
const LENIENT_VERSION: u16 = 1 << 4;
const LENIENT_DATA_AFTER_CLOSE: u16 = 1 << 5;
const LENIENT_OPTIONAL_LF_AFTER_CR: u16 = 1 << 6;
const LENIENT_OPTIONAL_CRLF_AFTER_CHUNK: u16 = 1 << 7;
const LENIENT_OPTIONAL_CR_BEFORE_LF: u16 = 1 << 8;
const LENIENT_SPACES_AFTER_CHUNK_SIZE: u16 = 1 << 9;
const LENIENT_HEADER_VALUE_RELAXED: u16 = 1 << 10;

// What the headers said (`F_…` of llhttp).
const KEEP_ALIVE: u16 = 1;
const CLOSE: u16 = 1 << 1;
const CONNECTION_UPGRADE: u16 = 1 << 2;
const CHUNKED: u16 = 1 << 3;
const UPGRADE: u16 = 1 << 4;
const CONTENT_LENGTH: u16 = 1 << 5;
const SKIP_BODY: u16 = 1 << 6;
const TRAILING: u16 = 1 << 7;
const TRANSFER_ENCODING: u16 = 1 << 9;

/// A method's number is its place, in llhttp and in `allMethods`.
const METHODS: [&[u8]; 47] = [
    b"DELETE", b"GET", b"HEAD", b"POST", b"PUT", b"CONNECT", b"OPTIONS", b"TRACE", b"COPY", b"LOCK", b"MKCOL",
    b"MOVE", b"PROPFIND", b"PROPPATCH", b"SEARCH", b"UNLOCK", b"BIND", b"REBIND", b"UNBIND", b"ACL", b"REPORT",
    b"MKACTIVITY", b"CHECKOUT", b"MERGE", b"M-SEARCH", b"NOTIFY", b"SUBSCRIBE", b"UNSUBSCRIBE", b"PATCH", b"PURGE",
    b"MKCALENDAR", b"LINK", b"UNLINK", b"SOURCE", b"PRI", b"DESCRIBE", b"ANNOUNCE", b"SETUP", b"PLAY", b"PAUSE",
    b"TEARDOWN", b"GET_PARAMETER", b"SET_PARAMETER", b"REDIRECT", b"RECORD", b"FLUSH", b"QUERY",
];
const GET: u8 = 1;
const POST: u8 = 3;
const CONNECT: u8 = 5;
const OPTIONS: u8 = 6;
const SOURCE: u8 = 33;
const PRI: u8 = 34;
const FIRST_RTSP: u8 = 35;
const QUERY: u8 = 46;

const PROTOCOLS: [&[u8]; 3] = [b"HTTP", b"RTSP", b"ICE"];
const PREFACE: &[u8] = b"\r\n\r\nSM\r\n\r\n";
const TOKENS: [&[u8]; 3] = [b"close", b"upgrade", b"keep-alive"];

/// Any more fields than this are given to JavaScript at once.
const MAX_FIELDS: u8 = 32;
const MAX_CHUNK_EXTENSIONS: usize = 16384;

const TOKEN: u8 = 1;
const PATH: u8 = 2;
const SERVER: u8 = 4;
const VALUE: u8 = 8;
const QUOTED: u8 = 16;

/// What each byte may be part of.
const CLASS: [u8; 256] = {
    let mut class = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        let b = byte as u8;
        let alphanumeric = b.is_ascii_alphanumeric();
        if alphanumeric || in_set(b, b"!#$%&'*+-.^_`|~") {
            class[byte] |= TOKEN;
        }
        if b > 0x20 && b < 0x7f && b != b'?' && b != b'#' {
            class[byte] |= PATH;
        }
        if alphanumeric || in_set(b, b"!$%&'()*+,-.:;=_~[]") {
            class[byte] |= SERVER;
        }
        if b == b'\t' || b >= 0x20 && b != 0x7f {
            class[byte] |= VALUE;
            if b != b'"' && b != b'\\' {
                class[byte] |= QUOTED;
            }
        }
        byte += 1;
    }
    class
};

const fn in_set(byte: u8, set: &[u8]) -> bool {
    let mut at = 0;
    while at < set.len() {
        if set[at] == byte {
            return true;
        }
        at += 1;
    }
    false
}

fn is(byte: u8, class: u8) -> bool {
    CLASS[byte as usize] & class != 0
}

/// Where the bytes from `at` that are of `class` end.
fn skip(data: &[u8], at: usize, class: u8) -> usize {
    data[at..].iter().position(|&byte| !is(byte, class)).map_or(data.len(), |len| at + len)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Start,
    Method,
    AfterMethod,
    BeforeUrl,
    UrlStart,
    UrlSchema,
    UrlDelimiter,
    UrlServer,
    UrlServerAt,
    UrlPath,
    UrlQuery,
    UrlFragment,
    AfterUrl,
    Http09Cr,
    Http09,
    Protocol,
    Slash,
    Major,
    Dot,
    Minor,
    AfterVersion,
    AfterVersionCr,
    Preface,
    StatusCode,
    AfterStatusCode,
    StatusText,
    StatusCr,
    HeadersStart,
    FieldStart,
    Field,
    ValueSpace,
    ValueSpaceCr,
    ValueEmpty,
    ValueStart,
    Value,
    ValueLenient,
    Encoding,
    EncodingToken,
    EncodingTokenSpace,
    EncodingChunked,
    Length,
    LengthSpace,
    Connection,
    ConnectionSpace,
    ConnectionToken,
    ValueCr,
    AfterValue,
    HeadersCr,
    AfterHeaders,
    ChunkStart,
    ChunkSize,
    ChunkSizeEnd,
    ChunkCr,
    ExtensionStart,
    ExtensionName,
    ExtensionValue,
    ExtensionQuoted,
    ExtensionPair,
    ExtensionQuotedEnd,
    ChunkData,
    ChunkDataEnd,
    ChunkDataCr,
    Body,
    BodyToEnd,
    MessageDone,
    AfterMessage,
    AfterUpgrade,
    Cleanup,
    Closed,
}

/// What the value of the header being read is, or turned out to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Header {
    General,
    Connection,
    ContentLength,
    TransferEncoding,
    Upgrade,
    KeepAlive,
    Close,
    ConnectionUpgrade,
    Chunked,
}

/// The piece being read that is kept: llhttp's spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Span {
    None,
    Url,
    Status,
    Field,
    Value,
    Extension,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Finish {
    Safe,
    /// The body goes on until the end.
    Completes,
    Unsafe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Failure {
    code: &'static str,
    reason: &'static str,
}

/// What [Parser::run] stopped for.
#[derive(Debug, PartialEq, Eq)]
enum Event {
    /// All was read.
    End,
    Begin,
    /// Headers, before all of them are there.
    Flush,
    /// A request's headers begin, and how many pairs there may be is not known.
    Limit,
    /// All headers; JavaScript's answer says what comes ([Parser::answer]).
    Headers,
    Body(usize, usize),
    Complete,
    /// What follows is another protocol's.
    Upgrade,
    Failed,
}

struct Parser {
    state: State,
    is_request: bool,
    lenient: u16,
    /// How much of a word was read, and the word when it can be one of several.
    index: u8,
    word: [u8; 16],
    method: u8,
    major: u8,
    minor: u8,
    status: u16,
    upgrade: bool,
    flags: u16,
    header: Header,
    /// Of the body or the chunk: how much is left.
    length: u64,
    span: Span,
    finish: Finish,
    failure: Option<Failure>,
    answer: i32,

    // What the C++ around llhttp has.
    url: Vec<u8>,
    message: Vec<u8>,
    /// Names and values, one after the other, and where each ends.
    text: Vec<u8>,
    ends: Vec<u32>,
    fields: u8,
    values: u8,
    flushed: bool,
    max_header: usize,
    header_read: usize,
    extensions_read: usize,
    pairs: f64,
    /// As JavaScript gave it, or when the headers began.
    max_pairs: Option<f64>,
    wants_begin: bool,
    wants_flush: bool,
    /// The connections it is among, and its turn there.
    list: u32,
    joined: u64,
    active: bool,
    received: bool,
    headers_completed: bool,
    /// When its message began, if it is in one.
    began: Option<Instant>,
}

type Step<T = ()> = Result<T, Failure>;

fn fail<T>(code: &'static str, reason: &'static str) -> Step<T> {
    Err(Failure { code, reason })
}

const TOKEN_ERROR: &str = "HPE_INVALID_HEADER_TOKEN";
const URL_ERROR: &str = "HPE_INVALID_URL";
const VERSION_ERROR: &str = "HPE_INVALID_VERSION";
const LENGTH_ERROR: &str = "HPE_INVALID_CONTENT_LENGTH";
const TWO_LENGTHS: &str = "HPE_UNEXPECTED_CONTENT_LENGTH";
const ENCODING_ERROR: &str = "HPE_INVALID_TRANSFER_ENCODING";
const CHUNK_ERROR: &str = "HPE_INVALID_CHUNK_SIZE";
const CR_EXPECTED: &str = "HPE_CR_EXPECTED";
const STRICT: &str = "HPE_STRICT";

impl Parser {
    fn new() -> Self {
        Self {
            state: State::Start,
            is_request: true,
            lenient: 0,
            index: 0,
            word: [0; 16],
            method: 0,
            major: 0,
            minor: 0,
            status: 0,
            upgrade: false,
            flags: 0,
            header: Header::General,
            length: 0,
            span: Span::None,
            finish: Finish::Safe,
            failure: None,
            answer: 0,
            url: Vec::new(),
            message: Vec::new(),
            text: Vec::new(),
            ends: Vec::new(),
            fields: 0,
            values: 0,
            flushed: false,
            max_header: 0,
            header_read: 0,
            extensions_read: 0,
            pairs: 0.0,
            max_pairs: None,
            wants_begin: false,
            wants_flush: false,
            list: 0,
            joined: 0,
            active: false,
            received: false,
            headers_completed: false,
            began: None,
        }
    }

    /// Ready for another connection. The memory it has stays.
    fn reset(&mut self, is_request: bool, max_header: usize, lenient: u16) {
        let take = |bytes: &mut Vec<u8>| {
            bytes.clear();
            std::mem::take(bytes)
        };
        self.ends.clear();
        *self = Self {
            is_request,
            lenient,
            max_header,
            url: take(&mut self.url),
            message: take(&mut self.message),
            text: take(&mut self.text),
            ends: std::mem::take(&mut self.ends),
            ..Self::new()
        };
    }

    fn allows(&self, lenient: u16) -> bool {
        self.lenient & lenient != 0
    }

    fn has(&self, flags: u16) -> bool {
        self.flags & flags != 0
    }

    fn needs_eof(&self) -> bool {
        if self.is_request || self.status / 100 == 1 || matches!(self.status, 204 | 304) || self.has(SKIP_BODY) {
            return false;
        }
        if self.has(TRANSFER_ENCODING) && !self.has(CHUNKED) {
            return true;
        }
        !self.has(CHUNKED | CONTENT_LENGTH)
    }

    fn keeps_alive(&self) -> bool {
        let wanted = if self.major > 0 && self.minor > 0 { !self.has(CLOSE) } else { self.has(KEEP_ALIVE) };
        wanted && !self.needs_eof()
    }

    /// Counts `len` more bytes of the headers.
    fn track(&mut self, len: usize) -> Step {
        self.header_read += len;
        if self.header_read >= self.max_header {
            return fail("HPE_HEADER_OVERFLOW", "Header overflow");
        }
        Ok(())
    }

    /// Whether the name of `len` bytes that begins here is one too many to keep, so that JavaScript
    /// has to take the others first. When it does not want them they are lost.
    fn is_full(&mut self, len: usize) -> bool {
        if self.fields != self.values || self.fields + 1 != MAX_FIELDS {
            return false;
        }
        if !self.wants_flush {
            self.forget_headers();
            return false;
        }
        let max = self.max_pairs();
        self.header_read + len < self.max_header && !(self.is_request && max > 0.0 && self.pairs + 2.0 > max)
    }

    fn max_pairs(&self) -> f64 {
        self.max_pairs.unwrap_or(0.0)
    }

    /// Keeps a piece of what is being read.
    fn keep(&mut self, piece: &[u8]) -> Step {
        match self.span {
            Span::None => {}
            Span::Url => {
                self.track(piece.len())?;
                self.url.extend_from_slice(piece);
            }
            Span::Status => {
                self.track(piece.len())?;
                self.message.extend_from_slice(piece);
            }
            Span::Field => {
                self.track(piece.len())?;
                if self.fields == self.values {
                    self.track_pair()?;
                    self.fields += 1;
                    self.ends.push(0);
                }
                self.keep_text(piece);
            }
            Span::Value => {
                self.track(piece.len())?;
                if self.values != self.fields {
                    self.values += 1;
                    self.ends.push(0);
                }
                self.keep_text(piece);
            }
            Span::Extension => {
                self.extensions_read += piece.len();
                if self.extensions_read > MAX_CHUNK_EXTENSIONS {
                    return fail("HPE_CHUNK_EXTENSIONS_OVERFLOW", "Chunk extensions overflow");
                }
            }
        }
        Ok(())
    }

    fn keep_text(&mut self, piece: &[u8]) {
        self.text.extend_from_slice(piece);
        if let Some(end) = self.ends.last_mut() {
            *end = self.text.len() as u32;
        }
    }

    fn track_pair(&mut self) -> Step {
        if !self.is_request {
            return Ok(());
        }
        self.pairs += 2.0;
        let max = self.max_pairs();
        if max > 0.0 && self.pairs > max {
            return fail("HPE_HEADER_OVERFLOW", "Header overflow");
        }
        Ok(())
    }

    /// The headers were given to JavaScript.
    fn forget_headers(&mut self) {
        self.text.clear();
        self.ends.clear();
        self.fields = 0;
        self.values = 0;
    }

    /// Reads one more byte of a word that is one of `words`: whether it goes on or is over, or
    /// `None` when it is none of them.
    fn word(&mut self, byte: u8, words: &[&[u8]]) -> Option<Option<usize>> {
        let len = self.index as usize;
        *self.word.get_mut(len)? = byte;
        let read = &self.word[..=len];
        let mut found = None;
        let mut goes_on = false;
        for (at, word) in words.iter().enumerate() {
            if word.starts_with(read) {
                if word.len() == read.len() {
                    found = Some(at);
                } else {
                    goes_on = true;
                }
            }
        }
        if found.is_none() && !goes_on {
            return None;
        }
        self.index += 1;
        Some(if goes_on { None } else { found })
    }

    fn allows_method(&self, protocol: usize) -> Step {
        let method = self.method;
        match protocol {
            0 if method < SOURCE || method == PRI || method == SOURCE || method == QUERY => Ok(()),
            0 => fail("HPE_INVALID_CONSTANT", "Invalid method for HTTP/x.x request"),
            1 if matches!(method, GET | POST | OPTIONS) || (FIRST_RTSP..QUERY).contains(&method) => Ok(()),
            1 => fail("HPE_INVALID_CONSTANT", "Invalid method for RTSP/x.x request"),
            _ if method == SOURCE => Ok(()),
            _ => fail("HPE_INVALID_CONSTANT", "Expected SOURCE method for ICE/x.x request"),
        }
    }

    /// Whether the name read so far, of which `piece` is the end, is one llhttp knows, with nothing
    /// but spaces after it.
    fn is_known(&self, piece: &[u8]) -> bool {
        let begun = if self.fields == self.values { 0 } else { self.text.len() };
        let from = if begun == 0 { 0 } else { self.name_start() };
        let mut name = self.text[from..begun].to_vec();
        name.extend_from_slice(piece);
        Self::meaning(&name) != Header::General
    }

    /// Where the last name begins.
    fn name_start(&self) -> usize {
        self.ends.len().checked_sub(2).map_or(0, |at| self.ends[at] as usize)
    }

    /// The header's name is read: what its value means.
    fn named(&mut self) {
        self.header = Self::meaning(&self.text[self.name_start()..]);
    }

    fn meaning(name: &[u8]) -> Header {
        let mut name = name;
        while let [rest @ .., b' '] = name {
            name = rest;
        }
        match name.len() {
            7 if name.eq_ignore_ascii_case(b"upgrade") => Header::Upgrade,
            10 if name.eq_ignore_ascii_case(b"connection") => Header::Connection,
            14 if name.eq_ignore_ascii_case(b"content-length") => Header::ContentLength,
            16 if name.eq_ignore_ascii_case(b"proxy-connection") => Header::Connection,
            17 if name.eq_ignore_ascii_case(b"transfer-encoding") => Header::TransferEncoding,
            _ => Header::General,
        }
    }

    /// The header's value is over: what it said.
    fn settle_header(&mut self) {
        self.flags |= match self.header {
            Header::KeepAlive => KEEP_ALIVE,
            Header::Close => CLOSE,
            Header::ConnectionUpgrade => CONNECTION_UPGRADE,
            Header::Chunked => CHUNKED,
            _ => 0,
        };
    }

    fn begin_value(&mut self) -> Step<State> {
        Ok(match self.header {
            Header::Upgrade => {
                self.flags |= UPGRADE;
                self.header = Header::General;
                State::Value
            }
            Header::TransferEncoding => {
                self.flags = (self.flags | TRANSFER_ENCODING) & !CHUNKED;
                self.index = 0;
                State::Encoding
            }
            Header::ContentLength => {
                if self.has(CONTENT_LENGTH) {
                    return fail(TWO_LENGTHS, "Duplicate Content-Length");
                }
                State::Length
            }
            Header::Connection => {
                self.index = 0;
                State::Connection
            }
            _ => State::Value,
        })
    }

    /// The empty line after the headers was read.
    fn headers_done(&mut self) -> Option<Event> {
        if self.has(TRAILING) {
            self.header_read = 0;
            self.state = State::MessageDone;
            return None;
        }
        self.upgrade = if self.has(UPGRADE) && self.has(CONNECTION_UPGRADE) {
            self.is_request || self.status == 101
        } else {
            self.is_request && self.method == CONNECT
        };
        self.headers_completed = true;
        self.header_read = 0;
        self.state = State::AfterHeaders;
        Some(Event::Headers)
    }

    /// What comes after the headers, now that JavaScript answered.
    fn after_headers(&mut self) -> Step {
        self.forget_headers();
        self.pairs = 0.0;
        self.max_pairs = None;
        match self.answer {
            0 => {}
            1 => self.flags |= SKIP_BODY,
            2 => {
                self.upgrade = true;
                self.flags |= SKIP_BODY;
            }
            _ => return fail("HPE_CB_HEADERS_COMPLETE", "User callback error"),
        }
        let has_body = self.has(CHUNKED) || self.length > 0;
        let is_response = !self.is_request;
        let status = self.status;
        self.state = if self.upgrade && (self.is_request && self.method == CONNECT || self.has(SKIP_BODY) || !has_body)
            || is_response && status == 101
        {
            State::AfterUpgrade
        } else if is_response && matches!(status, 100 | 102 | 103 | 204 | 304) || self.has(SKIP_BODY) {
            State::MessageDone
        } else if self.has(CHUNKED) {
            State::ChunkStart
        } else if self.has(TRANSFER_ENCODING) {
            if self.is_request && !self.allows(LENIENT_CHUNKED_LENGTH | LENIENT_TRANSFER_ENCODING) {
                return fail(ENCODING_ERROR, "Request has invalid `Transfer-Encoding`");
            }
            self.finish = Finish::Completes;
            State::BodyToEnd
        } else if !self.has(CONTENT_LENGTH) && self.needs_eof() {
            self.finish = Finish::Completes;
            State::BodyToEnd
        } else if self.has(CONTENT_LENGTH) && self.length > 0 {
            State::Body
        } else {
            State::MessageDone
        };
        Ok(())
    }

    /// The line with the chunk's size was read.
    fn chunk_begins(&mut self) {
        self.header_read = 0;
        self.extensions_read = 0;
        self.state = if self.length == 0 {
            self.flags |= TRAILING;
            State::FieldStart
        } else {
            State::ChunkData
        };
    }

    fn chunk_over(&mut self) {
        self.header_read = 0;
        self.state = State::ChunkStart;
    }

    fn begin_message(&mut self) {
        self.finish = Finish::Unsafe;
        self.forget_headers();
        self.headers_completed = false;
        self.extensions_read = 0;
        self.received = true;
        self.began = Some(Instant::now());
        self.url.clear();
        self.message.clear();
        self.max_pairs = None;
        self.active = self.list != 0;
        self.index = 0;
        self.state = if self.is_request { State::Method } else { State::Protocol };
    }

    /// After a message, for the next one.
    fn clean_up(&mut self) {
        let keeps_alive = self.keeps_alive();
        let goes_on = keeps_alive || self.allows(LENIENT_KEEP_ALIVE);
        // llhttp leaves the length of a message it did not read when only leniency goes on.
        if keeps_alive {
            self.length = 0;
        }
        self.finish = Finish::Safe;
        self.flags = 0;
        self.state = if goes_on { State::Start } else { State::Closed };
    }

    /// Goes on in `data` from `pos`, until there is something to tell. `pos` is then where it is, or
    /// where it went wrong.
    fn run(&mut self, data: &[u8], pos: &mut usize) -> Event {
        match self.advance(data, pos) {
            Ok(event) => event,
            Err(failure) => {
                self.failure = Some(failure);
                Event::Failed
            }
        }
    }

    fn advance(&mut self, data: &[u8], pos: &mut usize) -> Step<Event> {
        // Where the piece that is kept begins.
        let mut mark = *pos;
        // Ends the piece at the current byte, which is skipped.
        macro_rules! end_piece {
            ($next:expr) => {{
                let piece = &data[mark..*pos];
                *pos += 1;
                self.keep(piece)?;
                self.span = Span::None;
                self.state = $next;
            }};
        }
        macro_rules! next {
            ($next:expr) => {{
                *pos += 1;
                self.state = $next;
            }};
        }
        // An error after the current byte.
        macro_rules! fail_after {
            ($code:expr, $reason:expr) => {{
                *pos += 1;
                return fail($code, $reason);
            }};
        }
        loop {
            // What needs no byte.
            match self.state {
                State::AfterHeaders => {
                    self.after_headers()?;
                    continue;
                }
                State::MessageDone | State::AfterUpgrade => {
                    self.active = false;
                    self.began = None;
                    if self.fields != 0 && self.wants_flush {
                        return Ok(Event::Flush);
                    }
                    self.pairs = 0.0;
                    self.state = if self.state == State::AfterUpgrade || self.upgrade { State::AfterMessage } else { State::Cleanup };
                    return Ok(Event::Complete);
                }
                State::AfterMessage => {
                    self.state = State::Cleanup;
                    return Ok(Event::Upgrade);
                }
                State::Cleanup => {
                    self.clean_up();
                    continue;
                }
                _ => {}
            }
            let Some(&byte) = data.get(*pos) else { break };
            match self.state {
                State::Start => match byte {
                    b'\r' | b'\n' => *pos += 1,
                    _ => {
                        self.begin_message();
                        if self.wants_begin {
                            return Ok(Event::Begin);
                        }
                    }
                },
                State::Method => {
                    if self.index == 0 {
                        let rest = &data[*pos..];
                        let common = if rest.starts_with(b"GET ") {
                            Some(GET)
                        } else if rest.starts_with(b"POST ") {
                            Some(POST)
                        } else {
                            None
                        };
                        if let Some(method) = common {
                            self.method = method;
                            *pos += METHODS[method as usize].len() + 1;
                            self.state = State::BeforeUrl;
                            continue;
                        }
                    }
                    let len = self.index as usize;
                    match self.word(byte, &METHODS) {
                        Some(None) => *pos += 1,
                        Some(Some(method)) => {
                            self.method = method as u8;
                            next!(State::AfterMethod);
                        }
                        None => match METHODS.iter().position(|method| *method == &self.word[..len]) {
                            Some(method) => {
                                self.method = method as u8;
                                self.state = State::AfterMethod;
                            }
                            None => return fail("HPE_INVALID_METHOD", "Invalid method encountered"),
                        },
                    }
                }
                State::AfterMethod => match byte {
                    b' ' => next!(State::BeforeUrl),
                    _ => return fail("HPE_INVALID_METHOD", "Expected space after method"),
                },
                State::BeforeUrl => match byte {
                    b' ' => *pos += 1,
                    _ => {
                        self.span = Span::Url;
                        mark = *pos;
                        self.state = if self.method == CONNECT { State::UrlServer } else { State::UrlStart };
                    }
                },
                State::UrlStart => match byte {
                    b'/' | b'*' => next!(State::UrlPath),
                    b'a'..=b'z' | b'A'..=b'Z' => next!(State::UrlSchema),
                    b'\t' | b'\n' | b'\x0c' | b'\r' | b' ' => fail_after!(URL_ERROR, "Invalid characters in url"),
                    _ => return fail(URL_ERROR, "Unexpected start char in url"),
                },
                State::UrlSchema => match byte {
                    b'a'..=b'z' | b'A'..=b'Z' => *pos += 1,
                    b':' => {
                        self.index = 0;
                        next!(State::UrlDelimiter);
                    }
                    b'\t' | b'\n' | b'\x0c' | b'\r' | b' ' => fail_after!(URL_ERROR, "Invalid characters in url"),
                    _ => return fail(URL_ERROR, "Unexpected char in url schema"),
                },
                State::UrlDelimiter => match byte {
                    b'/' if self.index == 1 => next!(State::UrlServer),
                    b'/' => {
                        self.index = 1;
                        *pos += 1;
                    }
                    b'\t' | b'\n' | b'\x0c' | b'\r' | b' ' if self.index == 0 => {
                        fail_after!(URL_ERROR, "Invalid characters in url")
                    }
                    _ => return fail(URL_ERROR, "Unexpected char in url schema"),
                },
                State::UrlServer | State::UrlServerAt => match byte {
                    b'/' => next!(State::UrlPath),
                    b'?' => next!(State::UrlQuery),
                    b'@' if self.state == State::UrlServerAt => fail_after!(URL_ERROR, "Double @ in url"),
                    b'@' => next!(State::UrlServerAt),
                    _ if is(byte, SERVER) => next!(State::UrlServer),
                    b' ' => end_piece!(State::AfterUrl),
                    b'\r' | b'\n' => {
                        self.keep(&data[mark..*pos])?;
                        self.span = Span::None;
                        next!(if byte == b'\r' { State::Http09Cr } else { State::Http09 });
                    }
                    b'\t' | b'\x0c' => fail_after!(URL_ERROR, "Invalid characters in url"),
                    _ => return fail(URL_ERROR, "Unexpected char in url server"),
                },
                State::UrlPath | State::UrlQuery | State::UrlFragment => {
                    *pos = skip(data, *pos, PATH);
                    let Some(&byte) = data.get(*pos) else { continue };
                    match byte {
                        b'?' => {
                            *pos += 1;
                            if self.state == State::UrlPath {
                                self.state = State::UrlQuery;
                            }
                        }
                        b'#' => next!(State::UrlFragment),
                        b' ' => end_piece!(State::AfterUrl),
                        b'\r' | b'\n' => {
                        self.keep(&data[mark..*pos])?;
                        self.span = Span::None;
                        next!(if byte == b'\r' { State::Http09Cr } else { State::Http09 });
                    }
                        b'\t' | b'\x0c' => fail_after!(URL_ERROR, "Invalid characters in url"),
                        _ => {
                            return fail(URL_ERROR, match self.state {
                                State::UrlPath => "Invalid char in url path",
                                State::UrlQuery => "Invalid char in url query",
                                _ => "Invalid char in url fragment start",
                            });
                        }
                    }
                }
                State::AfterUrl => {
                    if matches!(byte, b'\t' | b'\x0c') {
                        fail_after!(URL_ERROR, "Invalid characters in url");
                    }
                    self.index = 0;
                    self.state = State::Protocol;
                }
                State::Http09Cr => match byte {
                    b'\n' => next!(State::Http09),
                    _ => return fail(URL_ERROR, "Expected CRLF"),
                },
                State::Http09 => {
                    if matches!(byte, b'\t' | b'\x0c') {
                        fail_after!(URL_ERROR, "Invalid characters in url");
                    }
                    self.major = 0;
                    self.minor = 9;
                    self.state = State::HeadersStart;
                }
                State::Protocol => {
                    if byte == b' ' && self.index == 0 && self.is_request {
                        *pos += 1;
                        continue;
                    }
                    match self.word(byte, &PROTOCOLS) {
                        Some(None) => *pos += 1,
                        Some(Some(protocol)) => {
                            *pos += 1;
                            if self.is_request {
                                self.allows_method(protocol)?;
                            }
                            self.state = State::Slash;
                        }
                        None => return fail("HPE_INVALID_CONSTANT", "Expected HTTP/, RTSP/ or ICE/"),
                    }
                }
                State::Slash => match byte {
                    b'/' => next!(State::Major),
                    _ => return fail("HPE_INVALID_CONSTANT", "Expected HTTP/, RTSP/ or ICE/"),
                },
                State::Major => match byte {
                    b'0'..=b'9' => {
                        self.major = byte - b'0';
                        next!(State::Dot);
                    }
                    _ => return fail(VERSION_ERROR, "Invalid major version"),
                },
                State::Dot => match byte {
                    b'.' => next!(State::Minor),
                    _ => return fail(VERSION_ERROR, "Expected dot"),
                },
                State::Minor => match byte {
                    b'0'..=b'9' => {
                        self.minor = byte - b'0';
                        *pos += 1;
                        let known = matches!((self.major, self.minor), (0, 9) | (1, 0 | 1) | (2, 0));
                        if !known && !self.allows(LENIENT_VERSION) {
                            return fail(VERSION_ERROR, "Invalid HTTP version");
                        }
                        self.index = 0;
                        self.state =
                            if self.is_request && self.method == PRI { State::Preface } else { State::AfterVersion };
                    }
                    _ => return fail(VERSION_ERROR, "Invalid minor version"),
                },
                State::AfterVersion if self.is_request => match byte {
                    b'\r' => next!(State::AfterVersionCr),
                    // As in llhttp, there it still wants its LF.
                    b'\n' if self.allows(LENIENT_OPTIONAL_CR_BEFORE_LF) => next!(State::AfterVersionCr),
                    b'\n' => fail_after!(VERSION_ERROR, "Expected CRLF after version"),
                    _ => return fail(VERSION_ERROR, "Expected CRLF after version"),
                },
                State::AfterVersion => match byte {
                    b' ' => {
                        self.status = 0;
                        next!(State::StatusCode);
                    }
                    _ => return fail(VERSION_ERROR, "Expected space after version"),
                },
                State::AfterVersionCr => match byte {
                    b'\n' => next!(State::HeadersStart),
                    _ if self.allows(LENIENT_OPTIONAL_LF_AFTER_CR) => self.state = State::HeadersStart,
                    _ => return fail(STRICT, "Expected CRLF after version"),
                },
                State::Preface => {
                    if byte != PREFACE[self.index as usize] {
                        return fail(VERSION_ERROR, "Expected HTTP/2 Connection Preface");
                    }
                    self.index += 1;
                    *pos += 1;
                    if self.index as usize == PREFACE.len() {
                        return fail("HPE_PAUSED_H2_UPGRADE", "Pause on PRI/Upgrade");
                    }
                }
                State::StatusCode => match byte {
                    b'0'..=b'9' => {
                        self.status = self.status * 10 + u16::from(byte - b'0');
                        self.index += 1;
                        *pos += 1;
                        if self.index == 3 {
                            self.state = State::AfterStatusCode;
                        }
                    }
                    _ => return fail("HPE_INVALID_STATUS", "Invalid status code"),
                },
                State::AfterStatusCode => match byte {
                    b' ' => {
                        next!(State::StatusText);
                        self.span = Span::Status;
                        mark = *pos;
                    }
                    b'\r' => next!(State::StatusCr),
                    b'\n' if self.allows(LENIENT_OPTIONAL_CR_BEFORE_LF) => next!(State::HeadersStart),
                    b'\n' => fail_after!("HPE_INVALID_STATUS", "Invalid response status"),
                    _ => return fail("HPE_INVALID_STATUS", "Invalid response status"),
                },
                State::StatusText => match byte {
                    b'\r' => end_piece!(State::StatusCr),
                    b'\n' => {
                        end_piece!(State::HeadersStart);
                        if !self.allows(LENIENT_OPTIONAL_CR_BEFORE_LF) {
                            return fail(CR_EXPECTED, "Missing expected CR after response line");
                        }
                    }
                    _ => *pos += 1,
                },
                State::StatusCr => match byte {
                    b'\n' => next!(State::HeadersStart),
                    _ if self.allows(LENIENT_OPTIONAL_LF_AFTER_CR) => self.state = State::HeadersStart,
                    _ => return fail(STRICT, "Expected LF after CR"),
                },
                State::HeadersStart => match byte {
                    b' ' if self.allows(LENIENT_HEADERS) => *pos += 1,
                    b' ' => fail_after!("HPE_UNEXPECTED_SPACE", "Unexpected space after start line"),
                    _ => self.state = State::FieldStart,
                },
                State::FieldStart => match byte {
                    b'\r' => next!(State::HeadersCr),
                    b'\n' if self.allows(LENIENT_OPTIONAL_CR_BEFORE_LF) => {
                        *pos += 1;
                        if let Some(event) = self.headers_done() {
                            return Ok(event);
                        }
                    }
                    b'\n' => fail_after!(TOKEN_ERROR, "Invalid header field char"),
                    _ if is(byte, TOKEN) => {
                        if self.is_request && self.max_pairs.is_none() {
                            return Ok(Event::Limit);
                        }
                        self.span = Span::Field;
                        mark = *pos;
                        self.state = State::Field;
                    }
                    _ => return fail(TOKEN_ERROR, "Invalid header token"),
                },
                State::Field => {
                    *pos = skip(data, *pos, TOKEN);
                    let Some(&byte) = data.get(*pos) else { continue };
                    if byte == b' ' && self.is_known(&data[mark..*pos]) {
                        *pos += 1;
                        if self.allows(LENIENT_HEADERS) {
                            continue;
                        }
                        self.keep(&data[mark..*pos])?;
                        return fail(TOKEN_ERROR, "Invalid header field char");
                    }
                    if byte != b':' {
                        return fail(TOKEN_ERROR, "Invalid header token");
                    }
                    if self.is_full(*pos - mark) {
                        *pos = mark;
                        return Ok(Event::Flush);
                    }
                    end_piece!(State::ValueSpace);
                    self.named();
                    if !self.allows(LENIENT_CHUNKED_LENGTH) {
                        if self.header == Header::ContentLength && self.has(TRANSFER_ENCODING) {
                            return fail(LENGTH_ERROR, "Content-Length can't be present with Transfer-Encoding");
                        }
                        if self.header == Header::TransferEncoding && self.has(CONTENT_LENGTH) {
                            return fail(ENCODING_ERROR, "Transfer-Encoding can't be present with Content-Length");
                        }
                    }
                }
                State::ValueSpace => match byte {
                    b' ' | b'\t' => *pos += 1,
                    b'\r' => next!(State::ValueSpaceCr),
                    b'\n' if self.allows(LENIENT_OPTIONAL_CR_BEFORE_LF) => next!(State::ValueEmpty),
                    b'\n' => fail_after!(TOKEN_ERROR, "Invalid header value char"),
                    _ => self.state = State::ValueStart,
                },
                State::ValueSpaceCr => match byte {
                    b'\n' => next!(State::ValueEmpty),
                    _ if self.allows(LENIENT_HEADERS) => self.state = State::ValueEmpty,
                    _ => return fail(STRICT, "Expected LF after CR"),
                },
                State::ValueEmpty => match byte {
                    b' ' | b'\t' if self.allows(LENIENT_HEADERS) => next!(State::ValueSpace),
                    b' ' | b'\t' => fail_after!(TOKEN_ERROR, "Invalid header value char"),
                    _ => {
                        self.span = Span::Value;
                        self.keep(b"")?;
                        self.span = Span::None;
                        if self.header == Header::ContentLength {
                            return fail(LENGTH_ERROR, "Empty Content-Length");
                        }
                        if self.header == Header::TransferEncoding {
                            return fail(ENCODING_ERROR, "Empty Transfer-Encoding");
                        }
                        self.settle_header();
                        self.state = State::FieldStart;
                    }
                },
                State::ValueStart => {
                    self.span = Span::Value;
                    mark = *pos;
                    if self.header == Header::TransferEncoding
                        && self.is_request
                        && self.has(CHUNKED)
                        && !self.allows(LENIENT_TRANSFER_ENCODING)
                    {
                        fail_after!(ENCODING_ERROR, "Invalid `Transfer-Encoding` header value");
                    }
                    self.state = self.begin_value()?;
                }
                State::Value | State::ValueLenient => {
                    let end = data[*pos..].iter().position(|&byte| match byte {
                        b'\r' | b'\n' => true,
                        _ if self.state == State::ValueLenient => false,
                        0 => true,
                        _ => !is(byte, VALUE) && !self.allows(LENIENT_HEADER_VALUE_RELAXED),
                    });
                    *pos = end.map_or(data.len(), |len| *pos + len);
                    let Some(&byte) = data.get(*pos) else { continue };
                    let bare = byte == b'\n' && self.allows(LENIENT_OPTIONAL_CR_BEFORE_LF);
                    if bare || byte == b'\n' && self.state == State::ValueLenient {
                        self.keep(&data[mark..*pos])?;
                        self.span = Span::None;
                        next!(State::AfterValue);
                        continue;
                    }
                    match byte {
                        b'\r' => end_piece!(State::ValueCr),
                        _ if byte != b'\n' && self.allows(LENIENT_HEADERS) => self.state = State::ValueLenient,
                        _ => {
                            self.keep(&data[mark..*pos])?;
                            return match byte {
                                b'\n' => fail(CR_EXPECTED, "Missing expected CR after header value"),
                                _ => fail(TOKEN_ERROR, "Invalid header value char"),
                            };
                        }
                    }
                }
                State::Encoding => match byte {
                    b' ' | b'\t' if self.index == 0 => *pos += 1,
                    _ => match self.word(byte.to_ascii_lowercase(), &[b"chunked"]) {
                        Some(None) => *pos += 1,
                        Some(Some(_)) => next!(State::EncodingChunked),
                        None => self.state = State::EncodingToken,
                    },
                },
                State::EncodingToken => match byte {
                    b',' => next!(State::EncodingTokenSpace),
                    _ if is(byte, VALUE) => *pos += 1,
                    _ => self.state = State::Value,
                },
                State::EncodingTokenSpace => match byte {
                    b' ' | b'\t' => *pos += 1,
                    _ => {
                        self.index = 0;
                        self.state = State::Encoding;
                    }
                },
                State::EncodingChunked => match byte {
                    b' ' => *pos += 1,
                    b'\r' | b'\n' => {
                        self.header = Header::Chunked;
                        self.state = State::Value;
                    }
                    b',' if self.is_request && !self.allows(LENIENT_TRANSFER_ENCODING) => {
                        *pos += 1;
                        self.keep(&data[mark..*pos])?;
                        return fail(ENCODING_ERROR, "Invalid `Transfer-Encoding` header value");
                    }
                    _ => self.state = State::EncodingToken,
                },
                State::Length => match byte {
                    b'0'..=b'9' => {
                        let length = self.length.checked_mul(10).and_then(|length| length.checked_add(u64::from(byte - b'0')));
                        let Some(length) = length else {
                            *pos += 1;
                            self.keep(&data[mark..*pos])?;
                            return fail(LENGTH_ERROR, "Content-Length overflow");
                        };
                        self.length = length;
                        *pos += 1;
                    }
                    _ => self.state = State::LengthSpace,
                },
                State::LengthSpace => match byte {
                    b' ' | b'\t' => *pos += 1,
                    b'\r' | b'\n' => {
                        self.flags |= CONTENT_LENGTH;
                        self.state = State::Value;
                    }
                    _ => {
                        self.keep(&data[mark..*pos])?;
                        return fail(LENGTH_ERROR, "Invalid character in Content-Length");
                    }
                },
                State::Connection => match byte {
                    b' ' | b'\t' if self.index == 0 => *pos += 1,
                    _ => match self.word(byte.to_ascii_lowercase(), &TOKENS) {
                        Some(None) => *pos += 1,
                        Some(Some(token)) => {
                            self.header = [Header::Close, Header::ConnectionUpgrade, Header::KeepAlive][token];
                            next!(State::ConnectionSpace);
                        }
                        None => self.state = State::ConnectionToken,
                    },
                },
                State::ConnectionSpace => match byte {
                    b' ' => *pos += 1,
                    b',' => {
                        self.settle_header();
                        self.header = Header::Connection;
                        self.index = 0;
                        next!(State::Connection);
                    }
                    b'\r' | b'\n' => self.state = State::Value,
                    _ => {
                        self.header = Header::Connection;
                        self.state = State::ConnectionToken;
                    }
                },
                State::ConnectionToken => match byte {
                    b',' => {
                        self.index = 0;
                        next!(State::Connection);
                    }
                    _ if is(byte, VALUE) => *pos += 1,
                    _ => self.state = State::Value,
                },
                State::ValueCr => match byte {
                    b'\n' => next!(State::AfterValue),
                    _ => return fail("HPE_LF_EXPECTED", "Missing expected LF after header value"),
                },
                State::AfterValue => match byte {
                    b' ' | b'\t' if self.allows(LENIENT_HEADERS) => {
                        if self.header == Header::ContentLength {
                            return fail(TWO_LENGTHS, "Duplicate Content-Length");
                        }
                        if self.header == Header::Chunked {
                            self.header = Header::General;
                        }
                        self.state = State::ValueStart;
                    }
                    b' ' | b'\t' => return fail(TOKEN_ERROR, "Unexpected whitespace after header value"),
                    _ => {
                        self.settle_header();
                        self.state = State::FieldStart;
                    }
                },
                State::HeadersCr => {
                    match byte {
                        b'\n' => *pos += 1,
                        _ if self.allows(LENIENT_OPTIONAL_LF_AFTER_CR) => {}
                        _ => return fail(STRICT, "Expected LF after headers"),
                    }
                    if let Some(event) = self.headers_done() {
                        return Ok(event);
                    }
                }
                State::ChunkStart => {
                    self.length = 0;
                    if !byte.is_ascii_hexdigit() {
                        return fail(CHUNK_ERROR, "Invalid character in chunk size");
                    }
                    self.state = State::ChunkSize;
                }
                State::ChunkSize => match (byte as char).to_digit(16) {
                    Some(digit) => {
                        if self.length >> 60 != 0 {
                            fail_after!(CHUNK_ERROR, "Chunk size overflow");
                        }
                        self.length = self.length << 4 | u64::from(digit);
                        *pos += 1;
                    }
                    None => self.state = State::ChunkSizeEnd,
                },
                State::ChunkSizeEnd => match byte {
                    b'\r' => next!(State::ChunkCr),
                    b'\n' if self.allows(LENIENT_OPTIONAL_CR_BEFORE_LF) => {
                        *pos += 1;
                        self.chunk_begins();
                    }
                    b'\n' => fail_after!(CR_EXPECTED, "Missing expected CR after chunk size"),
                    b';' => next!(State::ExtensionStart),
                    b' ' | b'\t' if self.allows(LENIENT_SPACES_AFTER_CHUNK_SIZE) => *pos += 1,
                    b' ' | b'\t' => fail_after!(CHUNK_ERROR, "Invalid character in chunk size"),
                    _ => return fail(CHUNK_ERROR, "Invalid character in chunk size"),
                },
                State::ChunkCr => {
                    match byte {
                        b'\n' => *pos += 1,
                        _ if self.allows(LENIENT_OPTIONAL_LF_AFTER_CR) => {}
                        _ => return fail(STRICT, "Expected LF after chunk size"),
                    }
                    self.chunk_begins();
                }
                State::ExtensionStart => match byte {
                    b' ' | b'\r' => fail_after!(STRICT, "Invalid character in chunk extensions"),
                    _ => {
                        self.span = Span::Extension;
                        mark = *pos;
                        self.state = State::ExtensionName;
                    }
                },
                State::ExtensionName | State::ExtensionValue => {
                    let is_name = self.state == State::ExtensionName;
                    match byte {
                        b'=' if is_name => {
                            end_piece!(State::ExtensionValue);
                            self.span = Span::Extension;
                            mark = *pos;
                        }
                        b'"' if !is_name => next!(State::ExtensionQuoted),
                        b';' => end_piece!(State::ExtensionStart),
                        b'\r' => end_piece!(State::ChunkCr),
                        b'\n' if self.allows(LENIENT_OPTIONAL_CR_BEFORE_LF) => {
                            end_piece!(State::ChunkCr);
                            self.chunk_begins();
                        }
                        b'\n' => {
                            return fail(CR_EXPECTED, match is_name {
                                true => "Missing expected CR after chunk extension name",
                                false => "Missing expected CR after chunk extension value",
                            });
                        }
                        _ if is(byte, TOKEN) => *pos += 1,
                        _ if is_name => fail_after!(STRICT, "Invalid character in chunk extensions name"),
                        _ => fail_after!(STRICT, "Invalid character in chunk extensions value"),
                    }
                }
                State::ExtensionQuoted => match byte {
                    b'"' => end_piece!(State::ExtensionQuotedEnd),
                    b'\\' => next!(State::ExtensionPair),
                    _ if is(byte, QUOTED) => *pos += 1,
                    _ => fail_after!(STRICT, "Invalid character in chunk extensions quoted value"),
                },
                State::ExtensionPair => match byte {
                    _ if is(byte, VALUE) => next!(State::ExtensionQuoted),
                    _ => fail_after!(STRICT, "Invalid quoted-pair in chunk extensions quoted value"),
                },
                State::ExtensionQuotedEnd => match byte {
                    b';' => next!(State::ExtensionStart),
                    b'\r' => next!(State::ChunkCr),
                    b'\n' if self.allows(LENIENT_OPTIONAL_CR_BEFORE_LF) => {
                        *pos += 1;
                        self.chunk_begins();
                    }
                    b'\n' => return fail(CR_EXPECTED, "Missing expected CR after chunk extension value"),
                    _ => return fail(STRICT, "Invalid character in chunk extensions quote value"),
                },
                State::ChunkData | State::Body => {
                    let from = *pos;
                    let len = ((data.len() - from) as u64).min(self.length);
                    self.length -= len;
                    *pos += len as usize;
                    if self.length == 0 {
                        self.state =
                            if self.state == State::Body { State::MessageDone } else { State::ChunkDataEnd };
                    }
                    return Ok(Event::Body(from, *pos));
                }
                State::ChunkDataEnd => match byte {
                    b'\r' => next!(State::ChunkDataCr),
                    b'\n' if self.allows(LENIENT_OPTIONAL_CR_BEFORE_LF) => {
                        *pos += 1;
                        self.chunk_over();
                    }
                    b'\n' => fail_after!(CR_EXPECTED, "Missing expected CR after chunk data"),
                    _ if self.allows(LENIENT_OPTIONAL_CRLF_AFTER_CHUNK) => self.chunk_over(),
                    _ => return fail(STRICT, "Expected LF after chunk data"),
                },
                State::ChunkDataCr => {
                    match byte {
                        b'\n' => *pos += 1,
                        _ if self.allows(LENIENT_OPTIONAL_CRLF_AFTER_CHUNK) => {}
                        _ => return fail(STRICT, "Expected LF after chunk data"),
                    }
                    self.chunk_over();
                }
                State::BodyToEnd => {
                    let from = *pos;
                    *pos = data.len();
                    return Ok(Event::Body(from, *pos));
                }
                State::Closed => match byte {
                    b'\r' | b'\n' => *pos += 1,
                    _ if self.allows(LENIENT_DATA_AFTER_CLOSE) => *pos += 1,
                    _ => fail_after!("HPE_CLOSED_CONNECTION", "Data after `Connection: close`"),
                },
                State::AfterHeaders | State::MessageDone | State::AfterUpgrade | State::AfterMessage | State::Cleanup => {}
            }
        }
        // The piece goes on in the next data.
        if self.span != Span::None && mark < data.len() {
            if self.span == Span::Field && self.is_full(data.len() - mark) {
                *pos = mark;
                return Ok(Event::Flush);
            }
            self.keep(&data[mark..])?;
        }
        Ok(Event::End)
    }

    /// The connection ended: whether the message may.
    fn finish(&mut self) -> Event {
        if self.failure.is_some() {
            return Event::End;
        }
        match self.finish {
            Finish::Safe => Event::End,
            Finish::Completes => {
                self.finish = Finish::Safe;
                self.active = false;
                self.began = None;
                Event::Complete
            }
            Finish::Unsafe => {
                self.failure = Some(Failure { code: "HPE_INVALID_EOF_STATE", reason: "Invalid EOF state" });
                Event::Failed
            }
        }
    }
}

struct Parsers {
    all: Handles<Parser>,
    lists: u32,
    joined: u64,
}

thread_local! {
    static PARSERS: RefCell<Parsers> = const { RefCell::new(Parsers { all: Handles::new(), lists: 0, joined: 0 }) };
}

fn with<R>(id: f64, f: impl FnOnce(&mut Parser) -> R) -> Option<R> {
    PARSERS.with_borrow_mut(|parsers| parsers.all.get(id as u32).map(f))
}

// The kinds `run` gives (`kEvent…` in vela/http_parser.ts).
const END: i32 = 0;
const BEGIN: i32 = 1;
const FLUSH: i32 = 2;
const HEADERS: i32 = 3;
const BODY: i32 = 4;
const COMPLETE: i32 = 5;
const FAILED: i32 = 6;
const LIMIT: i32 = 7;

/// How many numbers go each way.
const INFO: usize = 7;

fn string(cx: &mut Cx, bytes: &[u8]) -> Result<JsValue, Throw> {
    cx.string_from_latin1(bytes).map(JsValue::from)
}

/// The headers kept, name and value in turn, and then the URL or the status's message.
fn headers(cx: &mut Cx, parser: &Parser) -> Result<JsValue, Throw> {
    let values = parser.values as usize;
    let mut list = Vec::with_capacity(values * 2 + 1);
    let mut from = 0;
    for (at, &end) in parser.ends[..values * 2].iter().enumerate() {
        let mut piece = &parser.text[from..end as usize];
        if at % 2 == 1 {
            while let [rest @ .., b' ' | b'\t'] = piece {
                piece = rest;
            }
        }
        list.push(string(cx, piece)?);
        from = end as usize;
    }
    list.push(string(cx, if parser.is_request { &parser.url } else { &parser.message })?);
    cx.array_of(&list).map(JsValue::from)
}

/// What is parsed.
enum Data<'a> {
    View(TypedArray<u8>),
    /// What the event loop read last.
    Read(&'a [u8]),
    /// The connection's end.
    Finish,
}

/// How JavaScript wants a parser to go on.
struct Asked {
    /// Where in the data.
    at: usize,
    /// Whether it wants to hear of messages' begins (1) and of headers that are many (2), and the data
    /// is new (4).
    wants: u8,
    /// Its answer to the last headers, or how many header pairs there may be, when `wants` has 8.
    answer: i32,
}

impl Asked {
    fn new(at: f64, wants: f64, answer: f64) -> Self {
        Self { at: at as usize, wants: wants as u8, answer: answer as i32 }
    }
}

static MAX_PAIRS: Key = Key::new("maxHeaderPairs");

/// Goes on with the parser of `owner` until it has something to tell; `info` is what was found and where.
fn run(cx: &mut Cx, id: f64, owner: JsValue, info: TypedArray<i32>, asked: Asked, data: Data<'_>) -> Result<JsValue, Throw> {
    let Some(mut parser) = PARSERS.with_borrow_mut(|parsers| parsers.all.take(id as u32)) else {
        return Ok(cx.boolean(false));
    };
    let result = tell(cx, &mut parser, owner, info, asked, data);
    PARSERS.with_borrow_mut(|parsers| parsers.all.put(id as u32, parser));
    result
}

fn tell(cx: &mut Cx, parser: &mut Parser, owner: JsValue, info: TypedArray<i32>, asked: Asked, data: Data<'_>) -> Result<JsValue, Throw> {
    let mut told = [0; INFO];
    let mut pos = asked.at;
    parser.wants_begin = asked.wants & 1 != 0;
    parser.wants_flush = asked.wants & 2 != 0;
    if asked.wants & 8 != 0 {
        parser.max_pairs = Some(f64::from(asked.answer));
    } else {
        parser.answer = asked.answer;
    }
    let mut len = 0;
    let event = loop {
        let event = match data {
            Data::Finish => parser.finish(),
            // An error stays, and so does a pause, which lets the data it came in be read to its end.
            _ if asked.wants & 4 != 0 && parser.failure.is_some() => Event::Failed,
            Data::View(view) => {
                let bytes = cx.slice(view)?;
                len = bytes.len();
                parser.run(bytes, &mut pos)
            }
            Data::Read(bytes) => {
                len = bytes.len();
                parser.run(bytes, &mut pos)
            }
        };
        // A getter is JavaScript's to call.
        let Event::Limit = event else { break event };
        let Ok(max) = cx.get_key(owner, &MAX_PAIRS) else { break event };
        parser.max_pairs = Some(cx.as_number(max)?.filter(|&max| max > 0.0).unwrap_or(0.0));
    };
    let mut result = cx.undefined();
    told[0] = match event {
        Event::End | Event::Upgrade => END,
        Event::Begin => BEGIN,
        Event::Flush => {
            result = headers(cx, parser)?;
            parser.forget_headers();
            parser.url.clear();
            parser.flushed = true;
            FLUSH
        }
        Event::Headers => {
            result = headers(cx, parser)?;
            HEADERS
        }
        Event::Body(from, to) => {
            told[2] = from as i32;
            if let Data::Read(bytes) = data {
                result = cx.new_array_buffer(&bytes[from..to])?.into();
            }
            BODY
        }
        Event::Limit => LIMIT,
        Event::Complete => {
            // Nothing comes after it, so JavaScript need not ask.
            if len != 0 && pos == len && parser.state == State::Cleanup {
                parser.clean_up();
                told[2] = 1;
            }
            COMPLETE
        }
        Event::Failed if parser.upgrade => END,
        Event::Failed => {
            let failure = parser.failure.unwrap_or(Failure { code: "", reason: "" });
            let parts = [string(cx, failure.code.as_bytes())?, string(cx, failure.reason.as_bytes())?];
            result = cx.array_of(&parts)?.into();
            FAILED
        }
    };
    told[1] = pos as i32;
    if told[0] == HEADERS {
        told[2] = i32::from(parser.major);
        told[3] = i32::from(parser.minor);
        told[4] = if parser.is_request { i32::from(parser.method) } else { i32::from(parser.status) };
        told[5] = i32::from(parser.upgrade) | i32::from(parser.keeps_alive()) << 1;
        told[6] = i32::from(parser.flushed);
    }
    if let Some(info) = cx.slice_mut(info)?.first_chunk_mut::<INFO>() {
        *info = told;
    }
    Ok(result)
}

/// The parsers of `list` that `wanted` is true for, in the order they came.
fn listed(list: f64, mut wanted: impl FnMut(&mut Parser) -> Option<u64>) -> Vec<f64> {
    PARSERS.with_borrow_mut(|parsers| {
        let mut found = Vec::new();
        parsers.all.for_each_with_id(|id, parser| {
            if parser.list == list as u32
                && let Some(turn) = wanted(parser)
            {
                found.push((turn, f64::from(id)));
            }
        });
        found.sort_by_key(|&(turn, _)| turn);
        found.into_iter().map(|(_, id)| id).collect()
    })
}

pub(crate) fn install(registry: &mut Registry) {
    register(&mut registry.module("vela:node/llhttp")).expect("vela:node/llhttp registers once");
}

fn register(module: &mut Module<'_>) -> Result<(), RegistrationError> {
    module.function("create", |_: &mut Cx| -> f64 {
        f64::from(PARSERS.with_borrow_mut(|parsers| parsers.all.insert(Parser::new())))
    })?;
    // For a connection of `list`, unless that is 0.
    module.function("initialize", |_: &mut Cx, id: f64, is_request: bool, max_header: f64, lenient: f64, list: f64| {
        PARSERS.with_borrow_mut(|parsers| {
            parsers.joined += 1;
            let joined = parsers.joined;
            if let Some(parser) = parsers.all.get(id as u32) {
                parser.reset(is_request, max_header as usize, lenient as u16);
                if list != 0.0 {
                    parser.list = list as u32;
                    parser.joined = joined;
                    parser.active = true;
                    parser.began = Some(Instant::now());
                }
            }
        });
    })?;
    module.function("run", |cx: &mut Cx, id: f64, owner: JsValue, info: TypedArray<i32>, at: f64, asks: f64, answer: f64, data: TypedArray<u8>| {
        run(cx, id, owner, info, Asked::new(at, asks, answer), Data::View(data))
    })?;
    module.function("runRead", |cx: &mut Cx, id: f64, owner: JsValue, info: TypedArray<i32>, at: f64, asks: f64, answer: f64| {
        crate::net::with_read(|bytes| run(cx, id, owner, info, Asked::new(at, asks, answer), Data::Read(bytes)))
    })?;
    module.function("finish", |cx: &mut Cx, id: f64, owner: JsValue, info: TypedArray<i32>, asks: f64, answer: f64| {
        run(cx, id, owner, info, Asked::new(0.0, asks, answer), Data::Finish)
    })?;
    // A callback threw: 0 one of data, 1 the headers', 2 the message's end.
    module.function("fail", |_: &mut Cx, id: f64, callback: f64| {
        with(id, |parser| {
            parser.failure = Some(match callback as u8 {
                0 => Failure { code: "HPE_JS_EXCEPTION", reason: "JS Exception" },
                1 => Failure { code: "HPE_CB_HEADERS_COMPLETE", reason: "User callback error" },
                _ => Failure { code: "HPE_CB_MESSAGE_COMPLETE", reason: "`on_message_complete` callback error" },
            });
        });
    })?;
    // Out of its list.
    module.function("remove", |_: &mut Cx, id: f64| {
        with(id, |parser| {
            parser.list = 0;
            parser.active = false;
        });
    })?;
    module.function("pause", |_: &mut Cx, id: f64, pauses: bool| {
        with(id, |parser| match parser.failure {
            None if pauses => parser.failure = Some(Failure { code: PAUSED, reason: "Paused" }),
            Some(Failure { code: PAUSED, .. }) if !pauses => parser.failure = None,
            _ => {}
        });
    })?;
    module.function("close", |_: &mut Cx, id: f64| {
        PARSERS.with_borrow_mut(|parsers| parsers.all.remove(id as u32));
    })?;
    module.function("createList", |_: &mut Cx| -> f64 {
        PARSERS.with_borrow_mut(|parsers| {
            parsers.lists += 1;
            f64::from(parsers.lists)
        })
    })?;
    module.function("listAll", |_: &mut Cx, list: f64| -> Vec<f64> { listed(list, |parser| Some(parser.joined)) })?;
    module.function("listIdle", |_: &mut Cx, list: f64| -> Vec<f64> {
        listed(list, |parser| (parser.began.is_none() || !parser.received).then_some(parser.joined))
    })?;
    module.function("listActive", |_: &mut Cx, list: f64| -> Vec<f64> { listed(list, |parser| turn(parser)) })?;
    // Those whose headers or whole message take longer than so many milliseconds, which are then
    // active no more.
    module.function("listExpired", |_: &mut Cx, list: f64, headers: f64, request: f64| -> Vec<f64> {
        let (headers, request) = if request > 0.0 && headers > request { (request, headers) } else { (headers, request) };
        let limit = |ms: f64| (ms > 0.0).then(|| Duration::from_millis(ms as u64));
        let (headers, request) = (limit(headers), limit(request));
        let now = Instant::now();
        listed(list, |parser| {
            let turn = turn(parser)?;
            let took = now - parser.began?;
            let expired = !parser.headers_completed && headers.is_some_and(|limit| took > limit)
                || request.is_some_and(|limit| took > limit);
            expired.then(|| {
                parser.active = false;
                turn
            })
        })
    })?;
    Ok(())
}

const PAUSED: &str = "HPE_PAUSED";

/// When the message of a parser in one began, for those of a list to be in that order.
fn turn(parser: &Parser) -> Option<u64> {
    thread_local! {
        static FIRST: Instant = Instant::now();
    }
    let began = parser.began.filter(|_| parser.active)?;
    Some(FIRST.with(|&first| began.saturating_duration_since(first).as_nanos() as u64))
}
