//! Node's `internalBinding('http2')`, the part under vela/http2.ts: one end of an HTTP/2 connection as
//! nghttp2 1.70 keeps it, with what src/node_http2.cc adds for each connection and stream.
//!
//! nghttp2 calls back while it reads and writes. This one stops: [Session::receive] and
//! [Session::send] give the next [Event], and go on from there when they are called again, so no
//! JavaScript runs inside them. A read comes in and a write goes out as one piece, however many
//! frames are in it.

mod hpack;

use crate::handles::Handles;
use hpack::{Decoder, Encoder, Field, Unread};
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;
use vela_host::{Module, RegistrationError, Registry};
use vela_vm::{Cx, JsString, JsValue, Throw, TypedArray};

const MAGIC: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
const HEAD: usize = 9;
const MAX_WINDOW: i32 = i32::MAX;
const DEFAULT_WINDOW: i32 = 65535;
const DEFAULT_FRAME: usize = 16384;
const MAX_FRAME: u32 = (1 << 24) - 1;
const MAX_HEADER_LIST: u32 = (1 << 24) - 1;
/// More than so many CONTINUATION frames, and acknowledgements that wait to be sent, are an attack.
const MAX_CONTINUATIONS: usize = 8;
const MAX_ACKS: usize = 1000;
/// How many suspicious frames there may be at once, and how many more each second.
const GLITCHES: (u64, u64) = (10_000, 330);
/// About what a stream takes, for `maxSessionMemory`.
const STREAM_MEMORY: usize = 1024;
/// How many settings besides nghttp2's a side may have.
const MAX_CUSTOM: usize = 10;

// The types of frames.
const DATA: u8 = 0;
const HEADERS: u8 = 1;
const PRIORITY: u8 = 2;
const RST_STREAM: u8 = 3;
const SETTINGS: u8 = 4;
const PUSH_PROMISE: u8 = 5;
const PING: u8 = 6;
const GOAWAY: u8 = 7;
const WINDOW_UPDATE: u8 = 8;
const CONTINUATION: u8 = 9;
const ALTSVC: u8 = 10;
const ORIGIN: u8 = 12;

// Their flags.
const END_STREAM: u8 = 1;
const ACK: u8 = 1;
const END_HEADERS: u8 = 4;
const PADDED: u8 = 8;
const WITH_PRIORITY: u8 = 32;

// `NGHTTP2_ERR_…`.
const INVALID_ARGUMENT: i32 = -501;
const PROTO: i32 = -505;
const STREAM_ID_NOT_AVAILABLE: i32 = -509;
const STREAM_CLOSED: i32 = -510;
const STREAM_CLOSING: i32 = -511;
const STREAM_SHUT_WR: i32 = -512;
const INVALID_STREAM_STATE: i32 = -514;
const START_STREAM_NOT_ALLOWED: i32 = -516;
const FRAME_SIZE: i32 = -522;
const FLOW_CONTROL: i32 = -524;
const PUSH_DISABLED: i32 = -528;
const DATA_EXIST: i32 = -529;
const SESSION_CLOSING: i32 = -530;
const HTTP_HEADER: i32 = -531;
const HTTP_MESSAGING: i32 = -532;
const REFUSED: i32 = -533;
const CALLBACK_FAILURE: i32 = -902;
const BAD_CLIENT_MAGIC: i32 = -903;
const FLOODED: i32 = -904;
const TOO_MANY_CONTINUATIONS: i32 = -905;

/// The codes of RST_STREAM and GOAWAY.
mod code {
    pub(super) const NO_ERROR: u32 = 0;
    pub(super) const PROTOCOL_ERROR: u32 = 1;
    pub(super) const INTERNAL_ERROR: u32 = 2;
    pub(super) const FLOW_CONTROL_ERROR: u32 = 3;
    pub(super) const STREAM_CLOSED: u32 = 5;
    pub(super) const FRAME_SIZE_ERROR: u32 = 6;
    pub(super) const REFUSED_STREAM: u32 = 7;
    pub(super) const CANCEL: u32 = 8;
    pub(super) const COMPRESSION_ERROR: u32 = 9;
    pub(super) const ENHANCE_YOUR_CALM: u32 = 11;
}

/// The code the peer is told for one of nghttp2's errors.
fn code_of(error: i32) -> u32 {
    match error {
        STREAM_CLOSED => code::STREAM_CLOSED,
        FRAME_SIZE => code::FRAME_SIZE_ERROR,
        FLOW_CONTROL => code::FLOW_CONTROL_ERROR,
        REFUSED => code::REFUSED_STREAM,
        PROTO | HTTP_HEADER | HTTP_MESSAGING => code::PROTOCOL_ERROR,
        _ => code::INTERNAL_ERROR,
    }
}

// Where `settingsBuffer` has which setting (`IDX_SETTINGS_…`).
const TABLE_SIZE: usize = 0;
const ENABLE_PUSH: usize = 1;
const INITIAL_WINDOW: usize = 2;
const FRAME_LIMIT: usize = 3;
const MAX_STREAMS: usize = 4;
const HEADER_LIST: usize = 5;
const CONNECT_PROTOCOL: usize = 6;
const SETTINGS_COUNT: usize = 7;
/// The number of each on the wire.
const SETTING_IDS: [u32; SETTINGS_COUNT] = [1, 2, 4, 5, 3, 6, 8];
const NO_PRIORITIES: u32 = 9;

fn setting_index(id: u32) -> Option<usize> {
    SETTING_IDS.iter().position(|&known| known == id)
}

type Settings = [u32; SETTINGS_COUNT];
const DEFAULT_SETTINGS: Settings =
    [hpack::DEFAULT_TABLE_SIZE as u32, 1, DEFAULT_WINDOW as u32, DEFAULT_FRAME as u32, u32::MAX, u32::MAX, 0];

/// Whether SETTINGS may have `value` for `id`.
fn is_valid_setting(id: u32, value: u32) -> bool {
    match id {
        2 | 8 | NO_PRIORITIES => value <= 1,
        4 => value <= MAX_WINDOW as u32,
        5 => (DEFAULT_FRAME as u32..=MAX_FRAME).contains(&value),
        _ => true,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Its HEADERS came or went; the other side did not answer.
    Opening,
    Opened,
    /// RST_STREAM is to be sent.
    Closing,
    /// Promised.
    Reserved,
}

// The sides of a stream that are over.
const READ: u8 = 1;
const WRITE: u8 = 2;

// Why a stream's data waits.
const FOR_WINDOW: u8 = 1;
const FOR_DATA: u8 = 2;

// What the headers of a stream had (`NGHTTP2_HTTP_FLAG_…`).
const HAS_AUTHORITY: u16 = 1;
const HAS_PATH: u16 = 1 << 1;
const HAS_METHOD: u16 = 1 << 2;
const HAS_SCHEME: u16 = 1 << 3;
const HAS_HOST: u16 = 1 << 4;
const HAS_STATUS: u16 = 1 << 5;
const HAS_PROTOCOL: u16 = 1 << 6;
const IS_CONNECT: u16 = 1 << 7;
const IS_HEAD: u16 = 1 << 8;
const IS_OPTIONS: u16 = 1 << 9;
const IS_HTTP: u16 = 1 << 10;
const PATH_IS_REGULAR: u16 = 1 << 11;
const PATH_IS_ASTERISK: u16 = 1 << 12;
const NO_MORE_PSEUDO: u16 = 1 << 13;
const EXPECTS_FINAL: u16 = 1 << 14;
const METHODS: u16 = IS_CONNECT | IS_HEAD | IS_OPTIONS;

/// What of its data an end lets the other one send.
struct Window {
    size: i32,
    /// What came since the last WINDOW_UPDATE, and how much of it was used.
    received: i32,
    consumed: i32,
    /// By how much the size went down without the peer knowing.
    reduced: i32,
    /// Whether a WINDOW_UPDATE is to be sent.
    queued: bool,
}

impl Window {
    fn new(size: i32) -> Self {
        Self { size, received: 0, consumed: 0, reduced: 0, queued: false }
    }

    /// `len` bytes came: false when that is more than there may be.
    fn receive(&mut self, len: usize) -> bool {
        let received = i64::from(self.received) + len as i64;
        if received > i64::from(self.size) {
            return false;
        }
        self.received = received as i32;
        true
    }

    /// `len` of the bytes were used: by how much WINDOW_UPDATE is to open the window, if by now it should.
    fn consume(&mut self, len: usize) -> Option<i32> {
        self.consumed = self.consumed.saturating_add(len as i32);
        let used = self.consumed.min(self.received);
        if self.queued || used <= 0 || used < self.size / 2 {
            return None;
        }
        self.queued = true;
        self.received -= used;
        self.consumed -= used;
        Some(used)
    }
}

/// A stream as nghttp2 has it, which is over once both sides ended or one reset it.
struct Stream {
    state: State,
    shut: u8,
    /// Promised, and without a response yet.
    is_push: bool,
    /// What the peer lets us send.
    remote_window: i32,
    window: Window,
    /// Whether data is to be sent, and why it waits.
    has_body: bool,
    waits: u8,
    http: u16,
    status: i32,
    content_length: Option<u64>,
    received: u64,
}

/// Bytes JavaScript wrote.
struct Chunk {
    bytes: Vec<u8>,
    /// Whether the write is over with them.
    is_last: bool,
}

/// What Node keeps for a stream, for as long as JavaScript has it.
struct Held {
    chunks: VecDeque<Chunk>,
    /// How much of the first chunk went out.
    sent_of_first: usize,
    /// How many bytes wait.
    available: usize,
    writable: bool,
    reading: bool,
    has_trailers: bool,
    destroyed: bool,
    peer_reset: bool,
    /// What came while JavaScript did not read.
    paused: usize,
    max_header_length: usize,
    /// What its headers count for.
    headers_length: usize,
    received_bytes: u64,
    sent_bytes: u64,
    began: Instant,
    /// How many milliseconds after that the first byte went out.
    first_sent: f64,
}

/// Headers to send: `name\0value\0` and a byte that is 1 for one never to be indexed, for each.
struct Fields(Vec<u8>);

impl Fields {
    fn iter(&self) -> impl Iterator<Item = (&[u8], &[u8], bool)> {
        let mut rest = self.0.as_slice();
        std::iter::from_fn(move || {
            let (name, after) = split_nul(rest)?;
            let (value, after) = split_nul(after)?;
            let (&flag, after) = after.split_first()?;
            rest = after;
            Some((name, value, flag != 0))
        })
    }

    /// `nghttp2_hd_deflate_bound`, and what a priority would add.
    fn bound(&self) -> usize {
        17 + self.iter().map(|(name, value, _)| 12 + name.len() + value.len()).sum::<usize>()
    }
}

/// What is before the first NUL, and after it.
fn split_nul(text: &[u8]) -> Option<(&[u8], &[u8])> {
    let at = text.iter().position(|&byte| byte == 0)?;
    Some((&text[..at], &text[at + 1..]))
}

/// `NGHTTP2_HCAT_…`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    Request = 0,
    Response = 1,
    PushResponse = 2,
    Headers = 3,
}

/// A frame to send, except DATA.
enum Frame {
    Headers {
        stream: i32,
        category: Category,
        fields: Fields,
        ends: bool,
        /// Whether data follows.
        body: bool,
        /// The code of the RST_STREAM that came before it was sent.
        canceled: Option<u32>,
    },
    Push { stream: i32, promised: i32, fields: Fields },
    Reset { stream: i32, code: u32 },
    Settings(Vec<(u32, u32)>),
    SettingsAck,
    Ping { ack: bool, payload: [u8; 8] },
    /// `ends` the connection.
    Goaway { last: i32, code: u32, data: Vec<u8>, ends: bool },
    WindowUpdate { stream: i32, by: i32 },
    AltSvc { stream: i32, origin: Vec<u8>, value: Vec<u8> },
    /// The payload.
    Origin(Vec<u8>),
}

impl Frame {
    fn kind(&self) -> u8 {
        match self {
            Frame::Headers { .. } => HEADERS,
            Frame::Push { .. } => PUSH_PROMISE,
            Frame::Reset { .. } => RST_STREAM,
            Frame::Settings(_) | Frame::SettingsAck => SETTINGS,
            Frame::Ping { .. } => PING,
            Frame::Goaway { .. } => GOAWAY,
            Frame::WindowUpdate { .. } => WINDOW_UPDATE,
            Frame::AltSvc { .. } => ALTSVC,
            Frame::Origin(_) => ORIGIN,
        }
    }

    fn stream(&self) -> i32 {
        match *self {
            Frame::Headers { stream, .. }
            | Frame::Push { stream, .. }
            | Frame::Reset { stream, .. }
            | Frame::WindowUpdate { stream, .. }
            | Frame::AltSvc { stream, .. } => stream,
            _ => 0,
        }
    }
}

/// What JavaScript is told.
#[derive(Debug, PartialEq, Eq)]
enum Event {
    /// Nothing is left to read or to send.
    Done,
    /// The connection cannot go on, for one of nghttp2's errors.
    Failed(i32),
    /// Headers are complete: `Session::complete` has them.
    Headers,
    /// Data of a stream, by where it is in what was read.
    Data { stream: i32, from: usize, to: usize },
    /// The peer sends no more data for a stream.
    End { stream: i32 },
    /// `reset` by the peer, or not.
    Closed { stream: i32, code: u32, reset: bool },
    Settings,
    SettingsAck,
    Ping { ack: bool, payload: [u8; 8] },
    Goaway { code: u32, last: i32, data: Vec<u8> },
    AltSvc { stream: i32, origin: Vec<u8>, value: Vec<u8> },
    Origins(Vec<Vec<u8>>),
    /// One of nghttp2's errors, after which the peer is told why the connection ends.
    Error(i32),
    /// A frame that was submitted cannot be sent.
    NotSent { stream: i32, kind: u8, code: u32 },
    /// All data of a stream was sent, and its trailers may be.
    Trailers { stream: i32 },
    /// So much waits that it should go out before more is read.
    Flush,
}

/// What is left to do for a frame that was read or sent. nghttp2 changes its state after a callback, so
/// what comes after an [Event] waits here until JavaScript heard of that.
enum Step {
    Tell(Event),
    /// Ends the connection.
    Terminate { code: u32, reason: &'static str },
    /// Data was given to JavaScript.
    Taken { stream: i32, len: usize },
    /// A whole DATA frame came.
    DataDone { stream: i32, ends: bool, is_empty: bool },
    /// The peer's side is over.
    EndRead { stream: i32 },
    Close { stream: i32, code: u32 },
    /// GOAWAY came, or was sent (`ours`): the streams after `last` are not processed.
    CloseAfter { last: i32, ours: bool },
}

/// Where in what the peer sends the next byte is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Input {
    Magic,
    Head,
    /// Of a frame that is kept until it is whole.
    Payload,
    /// The length of a DATA frame's padding.
    Padding,
    Data,
    /// Of a DATA frame for a stream that is over.
    IgnoredData,
    Skipped,
    /// The connection is over.
    Nothing,
}

#[derive(Clone, Copy, Default)]
struct FrameHead {
    length: usize,
    kind: u8,
    flags: u8,
    stream: i32,
}

/// The header block being read.
struct Block {
    head: FrameHead,
    /// The stream it is for: the promised one of PUSH_PROMISE.
    stream: i32,
    category: Category,
    /// It is only read because the header table depends on it.
    ignored: bool,
    /// What came of a header that is not all there.
    rest: Vec<u8>,
    continuations: usize,
    /// Names and values in turn, where each ends, and which headers are never to be indexed.
    text: Vec<u8>,
    ends: Vec<usize>,
    never: Vec<bool>,
    length: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Padding {
    None,
    Aligned,
    Max,
}

/// `nghttp2_option` and Node's `Http2Options`.
struct Options {
    max_deflate: usize,
    max_reserved: usize,
    max_send_block: usize,
    peer_max_streams: u32,
    padding: Padding,
    max_pairs: usize,
    max_memory: u64,
    max_settings: usize,
    window: i32,
    /// How many streams the peer may reset at once, and how many more each second.
    resets: (u64, u64),
    allows_outer_space: bool,
}

impl Options {
    /// From `optionsBuffer`: the values, and at its end which of them are given.
    fn new(server: bool, given: &[u32]) -> Self {
        let flags = given.get(14).copied().unwrap_or(0);
        let get = |at: usize| (flags & 1 << at != 0).then(|| given[at]);
        let least_pairs = if server { 4 } else { 1 };
        let resets = get(11).zip(get(10));
        Self {
            max_deflate: get(0).map_or(hpack::DEFAULT_TABLE_SIZE, |size| size as usize),
            max_reserved: get(1).map_or(200, |max| max as usize),
            max_send_block: get(2).map_or(65536, |max| max as usize),
            peer_max_streams: get(3).unwrap_or(100),
            padding: match get(4) {
                Some(1) => Padding::Aligned,
                Some(2) => Padding::Max,
                _ => Padding::None,
            },
            max_pairs: get(5).unwrap_or(128).max(least_pairs) as usize,
            max_memory: get(8).map_or(10_000_000, |megabytes| u64::from(megabytes) * 1_000_000),
            max_settings: get(9).map_or(32, |max| max as usize),
            allows_outer_space: get(12).is_some_and(|given| given != 0),
            window: get(13).map_or(DEFAULT_WINDOW, |size| size.min(MAX_WINDOW as u32) as i32),
            resets: resets.map_or((1000, 33), |(burst, rate)| (u64::from(burst), u64::from(rate))),
        }
    }
}

/// `nghttp2_ratelim`: tokens, of which each second gives some back.
struct RateLimit {
    burst: u64,
    rate: u64,
    tokens: u64,
    began: Instant,
    /// The seconds since `began` that gave tokens.
    seconds: u64,
}

impl RateLimit {
    fn new((burst, rate): (u64, u64)) -> Self {
        Self { burst, rate, tokens: burst, began: Instant::now(), seconds: 0 }
    }

    /// Takes a token: false when there is none.
    fn take(&mut self) -> bool {
        let seconds = self.began.elapsed().as_secs();
        let regained = (seconds - self.seconds).saturating_mul(self.rate);
        self.seconds = seconds;
        self.tokens = self.tokens.saturating_add(regained).min(self.burst);
        let is_left = self.tokens > 0;
        self.tokens -= u64::from(is_left);
        is_left
    }
}

struct Session {
    is_server: bool,
    options: Options,

    // What is read.
    input: Input,
    /// What is there of the magic or of a frame's head.
    head: [u8; MAGIC.len()],
    head_len: usize,
    frame: FrameHead,
    /// What is left of the frame, and how much of that is padding.
    left: usize,
    padding: usize,
    payload: Vec<u8>,
    block: Option<Block>,
    /// The one JavaScript is told of.
    complete: Option<Block>,
    is_first: bool,
    received: VecDeque<Step>,
    decoder: Decoder,

    // What is sent.
    urgent: VecDeque<Frame>,
    regular: VecDeque<Frame>,
    requests: VecDeque<Frame>,
    /// The streams that have data, in their turn.
    ready: VecDeque<i32>,
    sent: VecDeque<Step>,
    out: Vec<u8>,
    /// Where the pieces of `out` end that nghttp2 gives one by one, for a socket that shows them.
    pieces: Option<Vec<f64>>,
    encoder: Encoder,
    magic_due: bool,
    /// Streams whose writes are over once `out` is written, once for each.
    finished: Vec<f64>,
    /// GOAWAY went out since JavaScript asked.
    goaway_told: bool,

    streams: BTreeMap<i32, Stream>,
    held: BTreeMap<i32, Held>,
    incoming: usize,
    outgoing: usize,
    reserved: usize,

    next_stream: i32,
    last_sent: i32,
    last_received: i32,
    last_processed: i32,
    /// The last streams each side said it will process.
    local_last: i32,
    remote_last: i32,
    goaway_sent: bool,
    goaway_received: bool,
    /// The connection ends with a GOAWAY that is to be sent, or was.
    ending: bool,
    ended: bool,

    window: Window,
    remote_window: i32,
    local: Settings,
    remote: Settings,
    has_remote: bool,
    /// The peer's `SETTINGS_NO_RFC7540_PRIORITIES`, which stays as its first SETTINGS had it.
    no_priorities: Option<u32>,
    /// Settings the peer did not acknowledge.
    unacknowledged: VecDeque<Vec<(u32, u32)>>,
    /// The most streams the peer may open, as of the settings it did not acknowledge.
    pending_max_streams: u32,
    local_custom: Vec<(u32, u32)>,
    /// Those JavaScript asked for; the value once there is one.
    remote_custom: Vec<(u32, Option<u32>)>,
    acks: usize,

    /// JavaScript closes the connection.
    closing: bool,
    invalid_frames: u32,
    max_invalid_frames: u32,
    rejected_streams: u32,
    max_rejected_streams: u32,
    /// Why it failed, when not for one of nghttp2's reasons: too many invalid frames.
    is_abused: bool,
    memory: usize,
    resets: RateLimit,
    glitches: RateLimit,

    frames_received: u32,
    frames_sent: u32,
}

/// A frame's outcome; an error ends the connection at once (nghttp2's fatal ones).
type Fatal<T = ()> = Result<T, i32>;

impl Session {
    fn new(is_server: bool, options: Options, custom: Vec<u32>) -> Self {
        let mut remote = DEFAULT_SETTINGS;
        remote[MAX_STREAMS] = options.peer_max_streams;
        let mut session = Self {
            is_server,
            input: if is_server { Input::Magic } else { Input::Head },
            head: [0; MAGIC.len()],
            head_len: 0,
            frame: FrameHead::default(),
            left: 0,
            padding: 0,
            payload: Vec::new(),
            block: None,
            complete: None,
            is_first: true,
            received: VecDeque::new(),
            decoder: Decoder::new(),
            urgent: VecDeque::new(),
            regular: VecDeque::new(),
            requests: VecDeque::new(),
            ready: VecDeque::new(),
            sent: VecDeque::new(),
            out: Vec::new(),
            pieces: None,
            encoder: Encoder::new(options.max_deflate),
            magic_due: !is_server,
            finished: Vec::new(),
            goaway_told: false,
            streams: BTreeMap::new(),
            held: BTreeMap::new(),
            incoming: 0,
            outgoing: 0,
            reserved: 0,
            next_stream: if is_server { 2 } else { 1 },
            last_sent: 0,
            last_received: 0,
            last_processed: 0,
            local_last: i32::MAX,
            remote_last: i32::MAX,
            goaway_sent: false,
            goaway_received: false,
            ending: false,
            ended: false,
            window: Window::new(DEFAULT_WINDOW),
            remote_window: DEFAULT_WINDOW,
            local: DEFAULT_SETTINGS,
            remote,
            has_remote: false,
            no_priorities: None,
            unacknowledged: VecDeque::new(),
            pending_max_streams: u32::MAX,
            local_custom: Vec::new(),
            remote_custom: custom.into_iter().map(|id| (id & 0xffff, None)).collect(),
            acks: 0,
            closing: false,
            invalid_frames: 0,
            max_invalid_frames: 1000,
            rejected_streams: 0,
            max_rejected_streams: 100,
            is_abused: false,
            memory: 0,
            resets: RateLimit::new(options.resets),
            glitches: RateLimit::new(GLITCHES),
            frames_received: 0,
            frames_sent: 0,
            options,
        };
        session.set_window(session.options.window);
        session
    }

    fn is_mine(&self, stream: i32) -> bool {
        stream != 0 && (stream % 2 == 0) == self.is_server
    }

    /// Whether no HEADERS of `stream`, which is not there, came or went yet.
    fn is_idle(&self, stream: i32) -> bool {
        if self.is_mine(stream) { self.last_sent < stream } else { self.last_received < stream }
    }

    fn wants_read(&self) -> bool {
        !self.ended && (!self.streams.is_empty() || !(self.goaway_sent || self.goaway_received))
    }

    fn wants_write(&self) -> bool {
        !self.ended
            && (!self.urgent.is_empty()
                || !self.regular.is_empty()
                || !self.ready.is_empty() && self.remote_window > 0
                || !self.requests.is_empty() && !self.is_full())
    }

    /// Whether the peer allows no more streams for now.
    fn is_full(&self) -> bool {
        self.outgoing >= self.remote[MAX_STREAMS] as usize
    }

    /// Whether nothing new may begin.
    fn is_closing(&self) -> bool {
        self.ending || !self.wants_read() && !self.wants_write()
    }

    /// Goes on with `data` at `at` until there is something to tell.
    fn receive(&mut self, data: &[u8], at: &mut usize) -> Event {
        loop {
            while let Some(step) = self.received.pop_front() {
                match self.step(step, true) {
                    Ok(Some(event)) => return event,
                    Ok(None) => {}
                    Err(error) => return self.fail(error),
                }
            }
            if self.input == Input::Nothing {
                *at = data.len();
            }
            match self.read(data, at) {
                Ok(true) => {}
                Ok(false) => return Event::Done,
                Err(error) => return self.fail(error),
            }
        }
    }

    fn fail(&mut self, error: i32) -> Event {
        self.input = Input::Nothing;
        self.received.clear();
        Event::Failed(error)
    }

    /// Does what was left for after an event; `reading` says for which queue more of it is.
    fn step(&mut self, step: Step, reading: bool) -> Fatal<Option<Event>> {
        match step {
            Step::Tell(event) => return Ok(Some(event)),
            Step::Terminate { code, reason } => self.terminate(code, reason),
            Step::Taken { stream, len } => return Ok(self.taken(stream, len)),
            Step::DataDone { stream, ends, is_empty } => self.data_done(stream, ends, is_empty)?,
            Step::EndRead { stream } => {
                if let Some(it) = self.streams.get_mut(&stream) {
                    it.shut |= READ;
                }
                return Ok(self.close_if_over(stream));
            }
            Step::Close { stream, code } => return Ok(self.close_stream(stream, code)),
            Step::CloseAfter { last, ours } => {
                // With our GOAWAY the peer's streams are refused, with its GOAWAY ours are.
                let refused: Vec<i32> =
                    self.streams.range(last.saturating_add(1)..).map(|(&id, _)| id).filter(|&id| self.is_mine(id) != ours).collect();
                let steps = if reading { &mut self.received } else { &mut self.sent };
                for stream in refused.into_iter().rev() {
                    steps.push_front(Step::Close { stream, code: code::REFUSED_STREAM });
                }
            }
        }
        Ok(None)
    }

    fn close_if_over(&mut self, stream: i32) -> Option<Event> {
        let over = self.streams.get(&stream).is_some_and(|it| it.shut == READ | WRITE);
        if over { self.close_stream(stream, code::NO_ERROR) } else { None }
    }

    fn close_stream(&mut self, stream: i32, code: u32) -> Option<Event> {
        let it = self.streams.remove(&stream)?;
        self.ready.retain(|&id| id != stream);
        if it.is_push {
            if !self.is_mine(stream) {
                self.reserved -= 1;
            }
        } else if self.is_mine(stream) {
            self.outgoing -= 1;
        } else {
            self.incoming -= 1;
        }
        let held = self.held.get(&stream).filter(|held| !held.destroyed)?;
        Some(Event::Closed { stream, code, reset: held.peer_reset })
    }

    fn open_stream(&mut self, stream: i32, state: State) {
        let mine = self.is_mine(stream);
        let is_push = state == State::Reserved;
        let shut = match state {
            State::Reserved if mine => READ,
            State::Reserved => WRITE,
            _ => 0,
        };
        if is_push {
            self.reserved += usize::from(!mine);
        } else if mine {
            self.outgoing += 1;
        } else {
            self.incoming += 1;
        }
        self.streams.insert(
            stream,
            Stream {
                state,
                shut,
                is_push,
                remote_window: self.remote[INITIAL_WINDOW] as i32,
                window: Window::new(self.local[INITIAL_WINDOW] as i32),
                has_body: false,
                waits: 0,
                http: 0,
                status: -1,
                content_length: None,
                received: 0,
            },
        );
    }

    /// Node has a stream for `stream` from now on.
    fn hold(&mut self, stream: i32, writable: bool, has_trailers: bool) {
        self.memory += STREAM_MEMORY;
        self.held.insert(
            stream,
            Held {
                chunks: VecDeque::new(),
                sent_of_first: 0,
                available: 0,
                writable,
                reading: false,
                has_trailers,
                destroyed: false,
                peer_reset: false,
                paused: 0,
                max_header_length: self.local[HEADER_LIST].min(MAX_HEADER_LIST) as usize,
                headers_length: 0,
                received_bytes: 0,
                sent_bytes: 0,
                began: Instant::now(),
                first_sent: 0.0,
            },
        );
    }

    fn forget(&mut self, stream: i32) {
        if let Some(held) = self.held.remove(&stream) {
            self.memory -= STREAM_MEMORY + held.headers_length + held.available;
        }
    }

    fn has_memory(&self, len: usize) -> bool {
        // A peer that reads nothing has the answers to its frames wait here.
        let queued = (self.urgent.len() + self.regular.len()) * size_of::<Frame>();
        (self.memory + queued + len) as u64 <= self.options.max_memory
    }

    // ---- What goes wrong ----

    /// The connection ends: the peer is told, and what it sends is ignored.
    fn terminate(&mut self, code: u32, reason: &'static str) {
        if self.ending {
            return;
        }
        self.input = Input::Nothing;
        self.goaway(self.last_processed, code, reason.as_bytes().to_vec(), true);
        self.ending = true;
    }

    /// The peer did something that is allowed, or ends a stream only, but is suspicious when it does it often.
    fn glitch(&mut self) {
        if !self.ending && !self.glitches.take() {
            self.terminate(code::ENHANCE_YOUR_CALM, "");
        }
    }

    /// A frame was wrong (`OnInvalidFrame`).
    fn invalid(&mut self, error: i32) -> Fatal {
        self.invalid_frames += 1;
        if self.invalid_frames - 1 > self.max_invalid_frames {
            self.is_abused = true;
            return Err(CALLBACK_FAILURE);
        }
        if matches!(error, STREAM_CLOSED | FLOW_CONTROL | PROTO) {
            self.received.push_back(Step::Tell(Event::Error(error)));
        }
        Ok(())
    }

    /// A frame is wrong in a way that ends the connection. JavaScript hears of it first.
    fn invalid_connection(&mut self, error: i32, reason: &'static str) -> Fatal {
        self.invalid(error)?;
        self.received.push_back(Step::Terminate { code: code_of(error), reason });
        Ok(())
    }

    /// A frame is wrong in a way that ends its stream.
    fn invalid_stream(&mut self, stream: i32, error: i32) -> Fatal {
        self.reset(stream, code_of(error));
        // The headers of a refused stream are ignored, which counts already.
        if error != REFUSED {
            self.glitch();
        }
        self.invalid(error)
    }

    // ---- What is read ----

    /// Reads as far as there is a step to do: false when more is needed.
    fn read(&mut self, data: &[u8], at: &mut usize) -> Fatal<bool> {
        match self.input {
            Input::Nothing => return Ok(false),
            Input::Magic => {
                let taken = (MAGIC.len() - self.head_len).min(data.len() - *at);
                if data[*at..*at + taken] != MAGIC[self.head_len..self.head_len + taken] {
                    return Err(BAD_CLIENT_MAGIC);
                }
                *at += taken;
                self.head_len += taken;
                if self.head_len < MAGIC.len() {
                    return Ok(false);
                }
                self.head_len = 0;
                self.input = Input::Head;
            }
            Input::Head => {
                let taken = (HEAD - self.head_len).min(data.len() - *at);
                self.head[self.head_len..self.head_len + taken].copy_from_slice(&data[*at..*at + taken]);
                *at += taken;
                self.head_len += taken;
                if self.head_len < HEAD {
                    return Ok(false);
                }
                self.head_len = 0;
                self.begin_frame()?;
            }
            Input::Payload => {
                let taken = self.left.min(data.len() - *at);
                self.payload.extend_from_slice(&data[*at..*at + taken]);
                *at += taken;
                self.left -= taken;
                if self.left > 0 {
                    return Ok(false);
                }
                self.input = Input::Head;
                let payload = std::mem::take(&mut self.payload);
                self.frame_done(&payload)?;
                self.payload = payload;
                self.payload.clear();
            }
            Input::Padding => {
                let Some(&padding) = data.get(*at) else { return Ok(false) };
                *at += 1;
                self.left -= 1;
                self.padding = usize::from(padding);
                if self.padding > self.left {
                    self.terminate(code::PROTOCOL_ERROR, "DATA: invalid padding");
                    return Ok(true);
                }
                self.input = Input::Data;
                self.data(1, 0, 0)?;
            }
            Input::Data | Input::IgnoredData if self.left == 0 => {
                let FrameHead { stream, flags, length, .. } = self.frame;
                if self.input == Input::Data {
                    self.received.push_back(Step::DataDone { stream, ends: flags & END_STREAM != 0, is_empty: length == 0 });
                }
                self.input = Input::Head;
            }
            Input::Data | Input::IgnoredData => {
                let taken = self.left.min(data.len() - *at);
                if taken == 0 {
                    return Ok(false);
                }
                let from = *at;
                *at += taken;
                let useful = taken.min(self.left - self.padding);
                self.left -= taken;
                self.padding = self.padding.min(self.left);
                if self.input == Input::Data {
                    self.data(taken, from, useful)?;
                } else if self.take_from_window(taken) {
                    self.consume(taken);
                }
            }
            Input::Skipped => {
                let taken = self.left.min(data.len() - *at);
                *at += taken;
                self.left -= taken;
                if self.left > 0 {
                    return Ok(false);
                }
                self.input = Input::Head;
                self.glitch();
            }
        }
        Ok(true)
    }

    fn begin_frame(&mut self) -> Fatal {
        let head = &self.head;
        let length = u32::from_be_bytes([0, head[0], head[1], head[2]]) as usize;
        let stream = i32::from_be_bytes([head[5] & 0x7f, head[6], head[7], head[8]]);
        let kind = head[3];
        // Flags that a frame does not have are not there.
        let known = match kind {
            DATA => END_STREAM | PADDED,
            HEADERS => END_STREAM | END_HEADERS | PADDED | WITH_PRIORITY,
            PUSH_PROMISE => END_HEADERS | PADDED,
            _ => u8::MAX,
        };
        let flags = head[4] & known;
        self.frame = FrameHead { length, kind, flags, stream };
        self.left = length;
        self.padding = 0;
        if self.is_first && (kind != SETTINGS || flags & ACK != 0) {
            self.received.push_back(Step::Tell(Event::Error(PROTO)));
            self.received.push_back(Step::Terminate { code: code::PROTOCOL_ERROR, reason: "SETTINGS expected" });
            return Ok(());
        }
        self.is_first = false;
        if length > self.local[FRAME_LIMIT] as usize {
            self.terminate(code::FRAME_SIZE_ERROR, "too large frame size");
            return Ok(());
        }
        if let Some(block) = &self.block {
            if kind != CONTINUATION || stream != block.head.stream {
                self.terminate(code::PROTOCOL_ERROR, "unexpected non-CONTINUATION frame or stream_id is invalid");
                return Ok(());
            }
            if block.continuations == MAX_CONTINUATIONS {
                return Err(TOO_MANY_CONTINUATIONS);
            }
        }
        let is_right_size = match kind {
            PRIORITY => length == 5,
            RST_STREAM | WINDOW_UPDATE => length == 4,
            SETTINGS => length % 6 == 0 && (flags & ACK == 0 || length == 0),
            PUSH_PROMISE => length >= 4 + usize::from(flags & PADDED != 0),
            HEADERS => length >= usize::from(flags & PADDED != 0) + if flags & WITH_PRIORITY != 0 { 5 } else { 0 },
            PING => length == 8,
            GOAWAY => length >= 8,
            ALTSVC if !self.is_server => length >= 2,
            _ => true,
        };
        if !is_right_size {
            self.terminate(code::FRAME_SIZE_ERROR, "");
            return Ok(());
        }
        self.input = match kind {
            DATA => return self.begin_data(),
            CONTINUATION if self.block.is_none() => {
                self.terminate(code::PROTOCOL_ERROR, "CONTINUATION: unexpected");
                return Ok(());
            }
            SETTINGS if length / 6 > self.options.max_settings => {
                self.terminate(code::ENHANCE_YOUR_CALM, "SETTINGS: too many setting entries");
                return Ok(());
            }
            HEADERS | RST_STREAM | SETTINGS | PUSH_PROMISE | PING | GOAWAY | WINDOW_UPDATE | CONTINUATION => Input::Payload,
            ALTSVC | ORIGIN if !self.is_server => Input::Payload,
            // PRIORITY too: RFC 9113 has no priorities.
            _ => Input::Skipped,
        };
        Ok(())
    }

    fn begin_data(&mut self) -> Fatal {
        let FrameHead { flags, stream, length, .. } = self.frame;
        let refused = match self.streams.get(&stream) {
            _ if stream == 0 => Some((code::PROTOCOL_ERROR, "DATA: stream_id == 0")),
            None if self.is_idle(stream) => Some((code::PROTOCOL_ERROR, "DATA: stream in idle")),
            None => None,
            Some(it) if it.shut & READ != 0 => Some((code::STREAM_CLOSED, "DATA: stream in half-closed(remote)")),
            Some(it) if it.state == State::Reserved => Some((code::PROTOCOL_ERROR, "DATA: stream in reserved")),
            Some(it) if it.state == State::Opening && self.is_mine(stream) => {
                Some((code::PROTOCOL_ERROR, "DATA: stream not opened"))
            }
            Some(_) => None,
        };
        if let Some((code, reason)) = refused {
            self.terminate(code, reason);
            return Ok(());
        }
        let is_over = self.streams.get(&stream).is_none_or(|it| it.state == State::Closing);
        self.input = if is_over {
            Input::IgnoredData
        } else if flags & PADDED == 0 {
            Input::Data
        } else if length == 0 {
            self.terminate(code::PROTOCOL_ERROR, "DATA: insufficient padding space");
            return Ok(());
        } else {
            Input::Padding
        };
        Ok(())
    }

    /// The connection's window has `len` less: false when it had not as much.
    fn take_from_window(&mut self, len: usize) -> bool {
        let fits = self.window.receive(len);
        if !fits {
            self.terminate(code::FLOW_CONTROL_ERROR, "");
        }
        fits
    }

    /// `len` bytes of a DATA frame came, `useful` of them data.
    fn data(&mut self, len: usize, from: usize, useful: usize) -> Fatal {
        if !self.take_from_window(len) {
            return Ok(());
        }
        let stream = self.frame.stream;
        if let Some(it) = self.streams.get_mut(&stream)
            && !it.window.receive(len)
        {
            // Not only the stream's end: nghttp2 trusts such a peer no more.
            self.terminate(code::FLOW_CONTROL_ERROR, "");
            return Ok(());
        }
        if len > useful {
            self.consume(len - useful);
            self.consume_stream(stream, len - useful);
        }
        if useful == 0 {
            return Ok(());
        }
        if let Some(it) = self.streams.get_mut(&stream) {
            it.received += useful as u64;
            let is_wrong = it.http & EXPECTS_FINAL != 0 || it.content_length.is_some_and(|expected| it.received > expected);
            if is_wrong {
                self.consume(useful);
                self.input = Input::IgnoredData;
                self.padding = 0;
                return self.invalid_stream(stream, PROTO);
            }
        }
        self.consume(useful);
        if let Some(held) = self.held.get_mut(&stream).filter(|held| !held.destroyed) {
            held.received_bytes += useful as u64;
            self.received.push_back(Step::Tell(Event::Data { stream, from, to: from + useful }));
            self.received.push_back(Step::Taken { stream, len: useful });
        }
        Ok(())
    }

    /// JavaScript had `len` bytes of `stream`.
    fn taken(&mut self, stream: i32, len: usize) -> Option<Event> {
        let held = self.held.get_mut(&stream).filter(|held| !held.destroyed)?;
        let has_much = held.available > 4096;
        if held.reading {
            self.consume_stream(stream, len);
        } else {
            held.paused += len;
        }
        has_much.then_some(Event::Flush)
    }

    /// JavaScript reads `stream`, or no longer does.
    fn set_reading(&mut self, stream: i32, reading: bool) {
        let Some(held) = self.held.get_mut(&stream) else { return };
        held.reading = reading;
        if reading {
            let paused = std::mem::take(&mut held.paused);
            self.consume_stream(stream, paused);
        }
    }

    fn data_done(&mut self, stream: i32, ends: bool, is_empty: bool) -> Fatal {
        let Some(it) = self.streams.get(&stream) else { return Ok(()) };
        let is_short = ends
            && (it.http & EXPECTS_FINAL != 0 || it.content_length.is_some_and(|expected| it.received != expected));
        if is_short {
            self.reset(stream, code::PROTOCOL_ERROR);
        } else {
            self.frames_received = self.frames_received.wrapping_add(1);
            let is_held = self.held.get(&stream).is_some_and(|held| !held.destroyed);
            if ends && is_held {
                self.received.push_back(Step::Tell(Event::End { stream }));
            } else if is_empty {
                self.glitch();
                self.invalid_frames += 1;
                if self.invalid_frames - 1 > self.max_invalid_frames {
                    self.is_abused = true;
                    return Err(CALLBACK_FAILURE);
                }
            }
        }
        if ends {
            self.received.push_back(Step::EndRead { stream });
        }
        Ok(())
    }

    /// `len` of the bytes that came are used, so the peer may send as many more.
    fn consume(&mut self, len: usize) {
        if let Some(by) = self.window.consume(len) {
            self.regular.push_back(Frame::WindowUpdate { stream: 0, by });
        }
    }

    fn consume_stream(&mut self, stream: i32, len: usize) {
        if let Some(it) = self.streams.get_mut(&stream)
            && let Some(by) = it.window.consume(len)
        {
            self.regular.push_back(Frame::WindowUpdate { stream, by });
        }
    }

    /// A whole frame came, except DATA.
    fn frame_done(&mut self, payload: &[u8]) -> Fatal {
        let FrameHead { kind, flags, stream, .. } = self.frame;
        match kind {
            HEADERS | PUSH_PROMISE => self.begin_block(payload),
            CONTINUATION => {
                if let Some(block) = &mut self.block {
                    block.continuations += 1;
                    block.head.flags |= flags & END_HEADERS;
                    block.rest.extend_from_slice(payload);
                }
                self.block_came()
            }
            RST_STREAM => self.reset_came(stream, number(payload, 0)),
            SETTINGS if flags & ACK != 0 => self.settings_acknowledged(stream),
            SETTINGS => self.settings_came(stream, payload),
            PING => {
                if stream != 0 {
                    return self.invalid_connection(PROTO, "PING: stream_id != 0");
                }
                let mut opaque = [0; 8];
                opaque.copy_from_slice(payload);
                let ack = flags & ACK != 0;
                if !ack && !self.is_closing() {
                    self.count_ack()?;
                    self.urgent.push_back(Frame::Ping { ack: true, payload: opaque });
                }
                self.tell(Event::Ping { ack, payload: opaque });
                Ok(())
            }
            GOAWAY => {
                if stream != 0 {
                    return self.invalid_connection(PROTO, "GOAWAY: stream_id != 0");
                }
                let last = (number(payload, 0) & 0x7fff_ffff) as i32;
                if last > 0 && !self.is_mine(last) || self.remote_last < last {
                    return self.invalid_connection(PROTO, "GOAWAY: invalid last_stream_id");
                }
                self.goaway_received = true;
                self.remote_last = last;
                self.tell(Event::Goaway { code: number(payload, 4), last, data: payload[8..].to_vec() });
                self.received.push_back(Step::CloseAfter { last, ours: false });
                Ok(())
            }
            WINDOW_UPDATE => self.window_opened(stream, (number(payload, 0) & 0x7fff_ffff) as i32),
            ALTSVC => {
                let length = usize::from(payload[0]) << 8 | usize::from(payload[1]);
                let Some((origin, value)) = payload[2..].split_at_checked(length) else {
                    self.terminate(code::FRAME_SIZE_ERROR, "");
                    return Ok(());
                };
                // For the connection it has an origin, for a stream none.
                let is_known = stream == 0 || self.streams.get(&stream).is_some_and(|it| it.state != State::Closing);
                if (stream == 0) == origin.is_empty() || value.is_empty() {
                    return self.invalid(PROTO);
                }
                if is_known {
                    self.tell(Event::AltSvc { stream, origin: origin.to_vec(), value: value.to_vec() });
                }
                Ok(())
            }
            _ => {
                let mut origins = Vec::new();
                let mut rest = payload;
                while let [high, low, after @ ..] = rest {
                    let length = usize::from(*high) << 8 | usize::from(*low);
                    let Some((origin, after)) = after.split_at_checked(length) else { return Ok(()) };
                    if !origin.is_empty() {
                        origins.push(origin.to_vec());
                    }
                    rest = after;
                }
                if stream == 0 && flags & 0xf0 == 0 && rest.is_empty() {
                    self.tell(Event::Origins(origins));
                }
                Ok(())
            }
        }
    }

    /// A frame came that JavaScript is told of.
    fn tell(&mut self, event: Event) {
        self.frames_received = self.frames_received.wrapping_add(1);
        self.received.push_back(Step::Tell(event));
    }

    /// An acknowledgement is to be sent.
    fn count_ack(&mut self) -> Fatal {
        if self.acks >= MAX_ACKS {
            return Err(FLOODED);
        }
        self.acks += 1;
        Ok(())
    }

    fn reset_came(&mut self, stream: i32, code: u32) -> Fatal {
        if stream == 0 {
            return self.invalid_connection(PROTO, "RST_STREAM: stream_id == 0");
        }
        if !self.streams.contains_key(&stream) && self.is_idle(stream) {
            return self.invalid_connection(PROTO, "RST_STREAM: stream in idle");
        }
        self.frames_received = self.frames_received.wrapping_add(1);
        if let Some(held) = self.held.get_mut(&stream) {
            held.peer_reset = true;
        }
        self.received.push_back(Step::Close { stream, code });
        if self.is_server && !self.goaway_submitted() && !self.resets.take() {
            self.goaway(self.last_received, code::INTERNAL_ERROR, Vec::new(), false);
        }
        Ok(())
    }

    fn goaway_submitted(&self) -> bool {
        self.goaway_sent || self.ending || self.regular.iter().any(|frame| matches!(frame, Frame::Goaway { .. }))
    }

    fn settings_acknowledged(&mut self, stream: i32) -> Fatal {
        if stream != 0 {
            return self.invalid_connection(PROTO, "SETTINGS: stream_id != 0");
        }
        let Some(settings) = self.unacknowledged.pop_front() else {
            return self.invalid_connection(PROTO, "SETTINGS: unexpected ACK");
        };
        let before = self.local[INITIAL_WINDOW];
        for (id, value) in settings {
            if id == SETTING_IDS[TABLE_SIZE] {
                self.decoder.set_limit(value as usize);
            }
            if let Some(index) = setting_index(id) {
                self.local[index] = value;
            }
        }
        let by = i64::from(self.local[INITIAL_WINDOW]) - i64::from(before);
        if by != 0 {
            let open: Vec<i32> = self.streams.keys().copied().collect();
            for stream in open {
                let Some(it) = self.streams.get_mut(&stream) else { continue };
                match i32::try_from(i64::from(it.window.size) + by) {
                    Ok(size) => {
                        it.window.size = size;
                        self.consume_stream(stream, 0);
                    }
                    Err(_) => self.reset(stream, code::FLOW_CONTROL_ERROR),
                }
            }
        }
        self.pending_max_streams = u32::MAX;
        self.tell(Event::SettingsAck);
        Ok(())
    }

    fn settings_came(&mut self, stream: i32, payload: &[u8]) -> Fatal {
        if stream != 0 {
            return self.invalid_connection(PROTO, "SETTINGS: stream_id != 0");
        }
        if !self.has_remote {
            self.has_remote = true;
            self.remote[MAX_STREAMS] = u32::MAX;
        }
        // Of a setting that is there twice the last one counts, where it was first.
        let mut settings: Vec<(u32, u32)> = Vec::with_capacity(payload.len() / 6);
        for entry in payload.chunks_exact(6) {
            let (id, value) = (u32::from(entry[0]) << 8 | u32::from(entry[1]), number(entry, 2));
            match settings.iter_mut().find(|(known, _)| *known == id) {
                Some(known) => known.1 = value,
                None => settings.push((id, value)),
            }
        }
        let priorities = self.no_priorities;
        self.no_priorities.get_or_insert(0);
        for &(id, value) in &settings {
            if id == NO_PRIORITIES {
                if value > 1 {
                    return self.invalid_connection(PROTO, "SETTINGS: invalid SETTINGS_NO_RFC7540_PRIORITIES");
                }
                if priorities.is_some_and(|before| before != value) {
                    return self.invalid_connection(PROTO, "SETTINGS: SETTINGS_NO_RFC7540_PRIORITIES cannot be changed");
                }
                self.no_priorities = Some(value);
            }
            let Some(index) = setting_index(id) else { continue };
            match index {
                TABLE_SIZE => self.encoder.set_max(value as usize),
                ENABLE_PUSH if value > 1 => {
                    return self.invalid_connection(PROTO, "SETTINGS: invalid SETTINGS_ENBLE_PUSH");
                }
                ENABLE_PUSH if !self.is_server && value != 0 => {
                    return self.invalid_connection(PROTO, "SETTINGS: server attempted to enable push");
                }
                INITIAL_WINDOW if value > MAX_WINDOW as u32 => {
                    return self.invalid_connection(FLOW_CONTROL, "SETTINGS: too large SETTINGS_INITIAL_WINDOW_SIZE");
                }
                INITIAL_WINDOW => self.open_windows(i64::from(value) - i64::from(self.remote[INITIAL_WINDOW])),
                FRAME_LIMIT if !is_valid_setting(id, value) => {
                    return self.invalid_connection(PROTO, "SETTINGS: invalid SETTINGS_MAX_FRAME_SIZE");
                }
                CONNECT_PROTOCOL if value > 1 => {
                    return self.invalid_connection(PROTO, "SETTINGS: invalid SETTINGS_ENABLE_CONNECT_PROTOCOL");
                }
                CONNECT_PROTOCOL if !self.is_server && self.remote[index] == 1 && value == 0 => {
                    return self.invalid_connection(
                        PROTO,
                        "SETTINGS: server attempted to disable SETTINGS_ENABLE_CONNECT_PROTOCOL",
                    );
                }
                _ => {}
            }
            self.remote[index] = value;
        }
        if !self.is_closing() {
            self.count_ack()?;
            self.urgent.push_back(Frame::SettingsAck);
        }
        for &(id, value) in settings.iter().filter(|&&(id, _)| setting_index(id).is_none()) {
            if let Some(custom) = self.remote_custom.iter_mut().find(|(known, _)| *known == id) {
                custom.1 = Some(value);
            }
        }
        self.tell(Event::Settings);
        Ok(())
    }

    /// The peer's SETTINGS_INITIAL_WINDOW_SIZE changed.
    fn open_windows(&mut self, by: i64) {
        let open: Vec<i32> = self.streams.keys().copied().collect();
        for stream in open {
            let Some(it) = self.streams.get_mut(&stream) else { continue };
            match i32::try_from(i64::from(it.remote_window) + by) {
                Ok(size) => {
                    it.remote_window = size;
                    if size > 0 {
                        self.resume(stream, FOR_WINDOW);
                    }
                }
                Err(_) => self.reset(stream, code::FLOW_CONTROL_ERROR),
            }
        }
    }

    fn window_opened(&mut self, stream: i32, by: i32) -> Fatal {
        if stream == 0 {
            if by == 0 {
                return self.invalid_connection(PROTO, "WINDOW_UPDATE: window_size_increment == 0");
            }
            let Some(size) = self.remote_window.checked_add(by) else { return self.invalid_connection(FLOW_CONTROL, "") };
            self.remote_window = size;
        } else {
            let (is_idle, is_mine) = (self.is_idle(stream), self.is_mine(stream));
            match self.streams.get_mut(&stream) {
                None if is_idle => return self.invalid_connection(PROTO, "WINDOW_UPDATE to idle stream"),
                None => return Ok(()),
                Some(it) if it.state == State::Reserved && !is_mine => {
                    return self.invalid_connection(PROTO, "WINDOW_UPADATE to reserved stream");
                }
                Some(_) if by == 0 => {
                    return self.invalid_connection(PROTO, "WINDOW_UPDATE: window_size_increment == 0");
                }
                Some(it) => {
                    let Some(size) = it.remote_window.checked_add(by) else {
                        return self.invalid_connection(FLOW_CONTROL, "WINDOW_UPDATE: window size overflow");
                    };
                    it.remote_window = size;
                    if size > 0 {
                        self.resume(stream, FOR_WINDOW);
                    }
                }
            }
        }
        self.frames_received = self.frames_received.wrapping_add(1);
        Ok(())
    }

    // ---- Headers that are read ----

    /// HEADERS or PUSH_PROMISE came; more of the block may follow.
    fn begin_block(&mut self, payload: &[u8]) -> Fatal {
        let head = self.frame;
        let is_push = head.kind == PUSH_PROMISE;
        let mut rest = payload;
        let mut padding = 0;
        if head.flags & PADDED != 0 {
            padding = usize::from(rest[0]);
            rest = &rest[1..];
        }
        let mut depends_on = None;
        let mut promised = 0;
        if is_push {
            promised = (number(rest, 0) & 0x7fff_ffff) as i32;
            rest = &rest[4..];
        } else if head.flags & WITH_PRIORITY != 0 {
            depends_on = Some((number(rest, 0) & 0x7fff_ffff) as i32);
            rest = &rest[5..];
        }
        let Some(length) = rest.len().checked_sub(padding) else {
            let reason = if is_push { "PUSH_PROMISE: invalid padding" } else { "HEADERS: invalid padding" };
            self.terminate(code::PROTOCOL_ERROR, reason);
            return Ok(());
        };
        let category = if is_push { self.promise(head.stream, promised)? } else { self.headers_for(head.stream, depends_on)? };
        let stream = if is_push { promised } else { head.stream };
        // What is wrong ends the connection, once JavaScript heard of it.
        if !self.received.is_empty() || self.input == Input::Nothing {
            return Ok(());
        }
        let ignored = match category {
            Some(_) => !self.begin_headers(stream)?,
            None => {
                self.glitch();
                true
            }
        };
        self.block = Some(Block {
            head,
            stream,
            category: category.unwrap_or(Category::Headers),
            ignored,
            rest: rest[..length].to_vec(),
            continuations: 0,
            text: Vec::new(),
            ends: Vec::new(),
            never: Vec::new(),
            length: 0,
        });
        self.decoder.begin();
        self.block_came()
    }

    /// What the HEADERS for `stream` are; `None` for those that are ignored.
    fn headers_for(&mut self, stream: i32, depends_on: Option<i32>) -> Fatal<Option<Category>> {
        let is_mine = self.is_mine(stream);
        let Some(it) = self.streams.get(&stream) else {
            return self.request_headers(stream, depends_on);
        };
        let is_over = it.shut & READ != 0;
        match it.state {
            State::Reserved if is_mine => {
                self.invalid_connection(PROTO, "HEADERS: no HEADERS allowed from client in reserved state")?;
                Ok(None)
            }
            State::Reserved => {
                if self.incoming >= self.local[MAX_STREAMS] as usize {
                    self.invalid_connection(PROTO, "push response HEADERS: max concurrent streams exceeded")?;
                    return Ok(None);
                }
                if self.goaway_sent || self.ending {
                    return Ok(None);
                }
                if self.incoming >= self.pending_max_streams as usize {
                    self.invalid_stream(stream, REFUSED)?;
                    return Ok(None);
                }
                self.reserved -= 1;
                self.incoming += 1;
                if let Some(it) = self.streams.get_mut(&stream) {
                    it.is_push = false;
                    it.state = State::Opened;
                }
                Ok(Some(Category::PushResponse))
            }
            _ if is_over => {
                self.invalid_connection(STREAM_CLOSED, "HEADERS: stream closed")?;
                Ok(None)
            }
            State::Closing => Ok(None),
            State::Opening if is_mine => {
                if let Some(it) = self.streams.get_mut(&stream) {
                    it.state = State::Opened;
                }
                Ok(Some(Category::Response))
            }
            _ => Ok(Some(Category::Headers)),
        }
    }

    /// HEADERS for a stream that is not there.
    fn request_headers(&mut self, stream: i32, depends_on: Option<i32>) -> Fatal<Option<Category>> {
        if stream == 0 {
            self.invalid_connection(PROTO, "request HEADERS: stream_id == 0")?;
        } else if !self.is_server {
            if self.is_idle(stream) {
                self.invalid_connection(PROTO, "request HEADERS: client received request")?;
            }
        } else if self.is_mine(stream) {
            self.invalid_connection(PROTO, "request HEADERS: invalid stream_id")?;
        } else if self.last_received < stream {
            self.last_received = stream;
            if self.goaway_sent || self.ending {
                return Ok(None);
            }
            if depends_on == Some(stream) {
                self.invalid_connection(PROTO, "request HEADERS: depend on itself")?;
            } else if self.incoming >= self.local[MAX_STREAMS] as usize {
                self.invalid_connection(PROTO, "request HEADERS: max concurrent streams exceeded")?;
            } else if self.incoming >= self.pending_max_streams as usize {
                self.invalid_stream(stream, REFUSED)?;
            } else {
                self.open_stream(stream, State::Opening);
                self.last_processed = stream;
                return Ok(Some(Category::Request));
            }
        }
        Ok(None)
    }

    /// PUSH_PROMISE of `promised` came for `stream`.
    fn promise(&mut self, stream: i32, promised: i32) -> Fatal<Option<Category>> {
        let wrong = if stream == 0 {
            Some("PUSH_PROMISE: stream_id == 0")
        } else if self.is_server || self.local[ENABLE_PUSH] == 0 {
            Some("PUSH_PROMISE: push disabled")
        } else if !self.is_mine(stream) {
            Some("PUSH_PROMISE: invalid stream_id")
        } else if self.goaway_sent || self.ending {
            return Ok(None);
        } else if promised == 0 || self.is_mine(promised) || promised <= self.last_received {
            Some("PUSH_PROMISE: invalid promised_stream_id")
        } else if !self.streams.contains_key(&stream) && self.is_idle(stream) {
            Some("PUSH_PROMISE: stream in idle")
        } else {
            None
        };
        if let Some(reason) = wrong {
            self.invalid_connection(PROTO, reason)?;
            return Ok(None);
        }
        self.last_received = promised;
        let is_pushing = !self.unacknowledged.iter().flatten().any(|&setting| setting == (SETTING_IDS[ENABLE_PUSH], 0));
        match self.streams.get(&stream) {
            Some(it) if it.state != State::Closing && is_pushing && self.reserved < self.options.max_reserved => {
                if it.shut & READ != 0 {
                    self.invalid_connection(STREAM_CLOSED, "PUSH_PROMISE: stream closed")?;
                    return Ok(None);
                }
                self.open_stream(promised, State::Reserved);
                self.last_processed = promised;
                Ok(Some(Category::Request))
            }
            _ => {
                self.reset(promised, code::CANCEL);
                Ok(None)
            }
        }
    }

    /// Node's `OnBeginHeadersCallback`: false when it does not take the stream.
    fn begin_headers(&mut self, stream: i32) -> Fatal<bool> {
        if let Some(held) = self.held.get_mut(&stream) {
            return Ok(!held.destroyed);
        }
        if self.closing {
            self.reset(stream, code::REFUSED_STREAM);
            return Ok(false);
        }
        if self.held.len() >= self.local[MAX_STREAMS] as usize || !self.has_memory(STREAM_MEMORY) {
            self.rejected_streams += 1;
            if self.rejected_streams - 1 > self.max_rejected_streams {
                return Err(CALLBACK_FAILURE);
            }
            self.reset(stream, code::ENHANCE_YOUR_CALM);
            return Ok(false);
        }
        self.rejected_streams = 0;
        self.hold(stream, true, false);
        Ok(true)
    }

    /// More of the header block came: its headers count at once, whatever follows.
    fn block_came(&mut self) -> Fatal {
        let Some(mut block) = self.block.take() else { return Ok(()) };
        let is_whole = block.head.flags & END_HEADERS != 0;
        let mut rest = std::mem::take(&mut block.rest);
        let (mut at, mut name, mut value) = (0, Vec::new(), Vec::new());
        loop {
            let begin = at;
            match self.decoder.next(&rest, &mut at, block.ignored, &mut name, &mut value) {
                Ok(Field::Header(never)) if !block.ignored => self.header_came(&mut block, &name, &value, never)?,
                Ok(Field::Header(_)) => {}
                Ok(Field::End) if is_whole => break,
                Ok(Field::End) | Err(Unread::Incomplete) if !is_whole => {
                    rest.drain(..begin);
                    block.rest = rest;
                    self.block = Some(block);
                    return Ok(());
                }
                _ => {
                    self.memory -= if block.ignored { 0 } else { block.length };
                    self.received.clear();
                    self.reset(block.stream, code::COMPRESSION_ERROR);
                    self.terminate(code::COMPRESSION_ERROR, "");
                    return Ok(());
                }
            }
        }
        if block.ignored { Ok(()) } else { self.block_done(block) }
    }

    /// The header block is whole, and none of its headers was wrong.
    fn block_done(&mut self, block: Block) -> Fatal {
        let ends = block.head.kind == HEADERS && block.head.flags & END_STREAM != 0;
        let stream = block.stream;
        // It may have ended before all of the block came.
        let Some(it) = self.streams.get_mut(&stream) else {
            self.memory -= block.length;
            return Ok(());
        };
        let is_right = match block.category {
            Category::Request => it.is_whole_request(),
            Category::Response | Category::PushResponse => it.is_whole_response(),
            Category::Headers if it.http & EXPECTS_FINAL != 0 => it.is_whole_response(),
            // Trailers.
            Category::Headers => ends,
        };
        let is_short = ends
            && (it.http & EXPECTS_FINAL != 0 || it.content_length.is_some_and(|expected| it.received != expected));
        if !is_right || is_short {
            if ends {
                it.shut |= READ;
            }
            self.memory -= block.length;
            return self.invalid_stream(stream, HTTP_MESSAGING);
        }
        if let Some(held) = self.held.get_mut(&stream) {
            held.headers_length += block.length;
            self.complete = Some(block);
            self.tell(Event::Headers);
        } else {
            self.memory -= block.length;
        }
        if ends {
            self.received.push_back(Step::EndRead { stream });
        }
        Ok(())
    }

    /// A header of `block`, which is ignored from now on if it is wrong.
    fn header_came(&mut self, block: &mut Block, name: &[u8], value: &[u8], never: bool) -> Fatal {
        let Some(it) = self.streams.get_mut(&block.stream) else { return Ok(()) };
        let is_request = self.is_server || block.head.kind == PUSH_PROMISE;
        let is_trailer = block.category == Category::Headers && it.http & EXPECTS_FINAL == 0;
        let extended = self.is_server && self.local[CONNECT_PROTOCOL] == 1;
        let faults = faults_of_name(name);
        let verdict = if faults != 0 {
            it.http |= NO_MORE_PSEUDO;
            if name.first() == Some(&b':') || faults & UPPERCASE != 0 { Verdict::Wrong } else { Verdict::Ignored }
        } else if !is_valid_value(name, value, is_request, self.options.allows_outer_space) {
            if name[0] == b':' || is_of_connection(name) || matches!(name, b"content-length" | b"te") {
                Verdict::Wrong
            } else {
                it.http |= NO_MORE_PSEUDO;
                Verdict::Ignored
            }
        } else if is_request {
            it.request_header(name, value, is_trailer, extended && block.stream % 2 == 1)
        } else {
            it.response_header(name, value, is_trailer)
        };
        match verdict {
            Verdict::Ignored => return Ok(()),
            Verdict::Wrong => {
                block.ignored = true;
                self.memory -= block.length;
                return self.invalid_stream(block.stream, HTTP_HEADER);
            }
            Verdict::Right => {}
        }
        let Some(held) = self.held.get(&block.stream) else { return Ok(()) };
        let length = name.len() + value.len() + 32;
        let fits = block.never.len() < self.options.max_pairs && block.length + length <= held.max_header_length;
        if !fits || !self.has_memory(length) {
            block.ignored = true;
            self.memory -= block.length;
            self.reset(block.stream, code::ENHANCE_YOUR_CALM);
            return Ok(());
        }
        block.text.extend_from_slice(name);
        block.ends.push(block.text.len());
        block.text.extend_from_slice(value);
        block.ends.push(block.text.len());
        block.never.push(never);
        block.length += length;
        self.memory += length;
        Ok(())
    }

    // ---- What is submitted ----

    /// `nghttp2_submit_rst_stream`: a stream that is over is not reset.
    fn submit_reset(&mut self, stream: i32, code: u32) {
        let is_waiting = |frame: &Frame| matches!(frame, Frame::Headers { stream: its, .. } if *its == stream);
        if self.streams.contains_key(&stream) || self.requests.iter().any(is_waiting) {
            self.reset(stream, code);
        }
    }

    /// Sends RST_STREAM, unless one waits already.
    fn reset(&mut self, stream: i32, code: u32) {
        if let Some(it) = self.streams.get_mut(&stream) {
            if it.state == State::Closing {
                return;
            }
            it.state = State::Closing;
        } else if self.is_mine(stream) {
            // Of a request that was not sent nobody has to be told.
            for frame in &mut self.requests {
                if let Frame::Headers { stream: its, canceled, .. } = frame
                    && *its == stream
                {
                    *canceled = Some(code);
                    return;
                }
            }
        }
        self.regular.push_back(Frame::Reset { stream, code });
    }

    fn goaway(&mut self, last: i32, code: u32, data: Vec<u8>, ends: bool) {
        // One of ours is not a stream the peer could have opened.
        if self.ending || self.is_mine(last) {
            return;
        }
        self.regular.push_back(Frame::Goaway { last: last.min(self.local_last), code, data, ends });
    }

    fn submit_settings(&mut self, settings: Vec<(u32, u32)>) -> i32 {
        if !settings.iter().all(|&(id, value)| is_valid_setting(id, value)) {
            return INVALID_ARGUMENT;
        }
        for &(id, value) in &settings {
            if id == SETTING_IDS[MAX_STREAMS] {
                self.pending_max_streams = value;
            }
            if setting_index(id).is_some() {
                continue;
            }
            match self.local_custom.iter().position(|(known, _)| *known == id) {
                Some(at) => self.local_custom[at].1 = value,
                None if self.local_custom.len() < MAX_CUSTOM => self.local_custom.push((id, value)),
                None => {}
            }
        }
        self.unacknowledged.push_back(settings.clone());
        self.urgent.push_back(Frame::Settings(settings));
        0
    }

    /// A new stream for `fields`: its id, or an error.
    fn request(&mut self, fields: Fields, is_empty: bool, has_trailers: bool) -> i32 {
        if self.is_server {
            return PROTO;
        }
        let Some(stream) = self.new_stream() else { return STREAM_ID_NOT_AVAILABLE };
        self.requests.push_back(Frame::Headers {
            stream,
            category: Category::Request,
            fields,
            ends: is_empty,
            body: !is_empty,
            canceled: None,
        });
        self.hold(stream, !is_empty, has_trailers);
        stream
    }

    fn new_stream(&mut self) -> Option<i32> {
        let stream = self.next_stream;
        if stream < 0 {
            return None;
        }
        self.next_stream = stream.checked_add(2).unwrap_or(-1);
        Some(stream)
    }

    fn push(&mut self, stream: i32, fields: Fields, is_empty: bool, has_trailers: bool) -> i32 {
        if !self.is_server || self.is_mine(stream) {
            return PROTO;
        }
        let Some(promised) = self.new_stream() else { return STREAM_ID_NOT_AVAILABLE };
        self.regular.push_back(Frame::Push { stream, promised, fields });
        self.hold(promised, !is_empty, has_trailers);
        promised
    }

    /// Headers for a stream that is there: a response with its data, information or trailers.
    fn headers(&mut self, stream: i32, fields: Fields, ends: bool, body: bool) {
        let frame = Frame::Headers { stream, category: Category::Headers, fields, ends, body, canceled: None };
        // The response to a promise is a stream of ours, which there may be too many of.
        if self.streams.get(&stream).is_some_and(|it| it.state == State::Reserved) {
            self.requests.push_back(frame);
        } else {
            self.regular.push_back(frame);
        }
    }

    fn respond(&mut self, stream: i32, fields: Fields, is_empty: bool, has_trailers: bool) -> i32 {
        if !self.is_server {
            return PROTO;
        }
        let Some(held) = self.held.get_mut(&stream) else { return INVALID_ARGUMENT };
        held.has_trailers |= has_trailers;
        let is_empty = is_empty || !held.writable;
        self.headers(stream, fields, is_empty, !is_empty);
        0
    }

    fn trailers(&mut self, stream: i32, fields: Fields) -> i32 {
        if fields.0.is_empty() { self.submit_body(stream) } else {
            self.headers(stream, fields, true, false);
            0
        }
    }

    /// The data JavaScript writes is to be sent.
    fn submit_body(&mut self, stream: i32) -> i32 {
        let Some(it) = self.streams.get_mut(&stream) else { return 0 };
        if it.has_body {
            return DATA_EXIST;
        }
        it.has_body = true;
        it.waits = 0;
        self.ready.push_back(stream);
        0
    }

    /// The data of `stream` waits no longer `for_what` it did.
    fn resume(&mut self, stream: i32, for_what: u8) {
        if let Some(it) = self.streams.get_mut(&stream)
            && it.waits & for_what != 0
        {
            it.waits &= !for_what;
            if it.waits == 0 {
                self.ready.push_back(stream);
            }
        }
    }

    fn write(&mut self, stream: i32, bytes: &[u8], is_last: bool) {
        let Some(held) = self.held.get_mut(&stream) else { return };
        held.chunks.push_back(Chunk { bytes: bytes.to_vec(), is_last });
        held.available += bytes.len();
        self.memory += bytes.len();
        self.resume(stream, FOR_DATA);
    }

    fn end_writes(&mut self, stream: i32) {
        if let Some(held) = self.held.get_mut(&stream) {
            held.writable = false;
        }
        self.resume(stream, FOR_DATA);
    }

    /// `nghttp2_session_set_local_window_size` of the connection.
    fn set_window(&mut self, size: i32) {
        let window = &mut self.window;
        let by = size - window.size;
        window.size = size;
        if by < 0 {
            window.received += by;
            window.reduced -= by;
            return;
        }
        let known = by.min(window.reduced);
        window.reduced -= known;
        window.received += known;
        if by > known {
            self.regular.push_back(Frame::WindowUpdate { stream: 0, by: by - known });
        }
    }

    fn set_next_stream(&mut self, stream: i32) -> bool {
        let is_right = stream > 0 && self.next_stream <= stream && self.is_mine(stream);
        if is_right {
            self.next_stream = stream;
        }
        is_right
    }

    // ---- What is sent ----

    /// Writes frames into `out` until none is left or there is something to tell.
    fn send(&mut self) -> Event {
        if std::mem::take(&mut self.magic_due) {
            self.out.extend_from_slice(MAGIC);
            self.cut(self.out.len());
        }
        loop {
            while let Some(step) = self.sent.pop_front() {
                match self.step(step, false) {
                    Ok(Some(event)) => return event,
                    Ok(None) => {}
                    Err(error) => {
                        self.sent.clear();
                        return Event::Failed(error);
                    }
                }
            }
            let next = self.urgent.pop_front().or_else(|| self.regular.pop_front());
            let next = if next.is_none() && !self.is_full() { self.requests.pop_front() } else { next };
            if let Some(mut frame) = next {
                match self.send_frame(&mut frame) {
                    Ok(()) => {
                        self.frames_sent = self.frames_sent.wrapping_add(1);
                        self.cut(self.out.len());
                    }
                    Err(error) => self.not_sent(&frame, error),
                }
            } else if self.remote_window > 0
                && let Some(&stream) = self.ready.front()
            {
                if !self.send_data(stream) {
                    self.ready.retain(|&id| id != stream);
                }
            } else {
                return Event::Done;
            }
        }
    }

    /// A piece of `out` ends at `at`.
    fn cut(&mut self, at: usize) {
        if let Some(pieces) = &mut self.pieces {
            pieces.push(at as f64);
        }
    }

    fn not_sent(&mut self, frame: &Frame, error: i32) {
        let is_expected = matches!(error, SESSION_CLOSING | STREAM_CLOSED | STREAM_CLOSING);
        if !is_expected || matches!(frame, Frame::Goaway { .. }) {
            self.sent.push_back(Step::Tell(Event::NotSent { stream: frame.stream(), kind: frame.kind(), code: code_of(error) }));
        }
        // The stream it would have opened.
        match *frame {
            Frame::Headers { stream, category: Category::Request, canceled, .. } => {
                self.sent.push_back(Step::Close { stream, code: canceled.unwrap_or(code::REFUSED_STREAM) });
            }
            Frame::Push { promised, .. } => self.sent.push_back(Step::Close { stream: promised, code: code::INTERNAL_ERROR }),
            _ => {}
        }
    }

    /// Whether something may be sent for `stream`, which is then there.
    fn sendable(&self, stream: i32) -> Result<&Stream, i32> {
        let it = self.streams.get(&stream).ok_or(STREAM_CLOSED)?;
        if self.is_closing() {
            Err(SESSION_CLOSING)
        } else if it.shut & WRITE != 0 {
            Err(STREAM_SHUT_WR)
        } else {
            Ok(it)
        }
    }

    fn send_frame(&mut self, frame: &mut Frame) -> Result<(), i32> {
        match frame {
            Frame::Headers { stream, category, fields, ends, body, canceled } => {
                self.send_headers(*stream, category, fields, *ends, *body, canceled.is_some())
            }
            Frame::Push { stream, promised, fields } => self.send_push(*stream, *promised, fields),
            &mut Frame::Reset { stream, code } => {
                if self.is_closing() {
                    return Err(SESSION_CLOSING);
                }
                self.head(4, RST_STREAM, 0, stream);
                self.out.extend_from_slice(&code.to_be_bytes());
                self.sent.push_back(Step::Close { stream, code });
                Ok(())
            }
            Frame::Settings(settings) => {
                self.head(settings.len() * 6, SETTINGS, 0, 0);
                for (id, value) in settings {
                    self.out.extend_from_slice(&(*id as u16).to_be_bytes());
                    self.out.extend_from_slice(&value.to_be_bytes());
                }
                Ok(())
            }
            Frame::SettingsAck => {
                self.acks -= 1;
                if self.is_closing() {
                    return Err(SESSION_CLOSING);
                }
                self.head(0, SETTINGS, ACK, 0);
                Ok(())
            }
            Frame::Ping { ack, payload } => {
                self.acks -= usize::from(*ack);
                if self.ending {
                    return Err(SESSION_CLOSING);
                }
                self.head(8, PING, if *ack { ACK } else { 0 }, 0);
                self.out.extend_from_slice(payload);
                Ok(())
            }
            Frame::Goaway { last, code, data, ends } => {
                self.local_last = *last;
                self.head(8 + data.len(), GOAWAY, 0, 0);
                self.out.extend_from_slice(&last.to_be_bytes());
                self.out.extend_from_slice(&code.to_be_bytes());
                self.out.extend_from_slice(data);
                self.goaway_sent = true;
                self.ended |= *ends;
                self.goaway_told = true;
                self.sent.push_back(Step::CloseAfter { last: *last, ours: true });
                Ok(())
            }
            &mut Frame::WindowUpdate { stream, by } => {
                if stream == 0 {
                    self.window.queued = false;
                } else {
                    let is_closing = self.is_closing();
                    let is_mine = self.is_mine(stream);
                    let it = self.streams.get_mut(&stream).ok_or(STREAM_CLOSED)?;
                    if is_closing {
                        return Err(SESSION_CLOSING);
                    }
                    if it.state == State::Reserved && is_mine {
                        return Err(INVALID_STREAM_STATE);
                    }
                    it.window.queued = false;
                }
                self.head(4, WINDOW_UPDATE, 0, stream);
                self.out.extend_from_slice(&by.to_be_bytes());
                // More may have been used while it waited, which matters unless the peer sent its last.
                if stream == 0 {
                    self.consume(0);
                } else if self.streams.get(&stream).is_some_and(|it| it.shut & READ == 0) {
                    self.consume_stream(stream, 0);
                }
                Ok(())
            }
            Frame::AltSvc { stream, origin, value } => {
                if *stream != 0 && self.streams.get(stream).ok_or(STREAM_CLOSED)?.state == State::Closing {
                    return Err(STREAM_CLOSING);
                }
                self.head(2 + origin.len() + value.len(), ALTSVC, 0, *stream);
                self.out.extend_from_slice(&(origin.len() as u16).to_be_bytes());
                self.out.extend_from_slice(origin);
                self.out.extend_from_slice(value);
                Ok(())
            }
            Frame::Origin(payload) => {
                if self.is_closing() {
                    return Err(SESSION_CLOSING);
                }
                self.head(payload.len(), ORIGIN, 0, 0);
                self.out.extend_from_slice(payload);
                Ok(())
            }
        }
    }

    fn head(&mut self, length: usize, kind: u8, flags: u8, stream: i32) {
        self.out.extend_from_slice(&(length as u32).to_be_bytes()[1..]);
        self.out.extend_from_slice(&[kind, flags]);
        self.out.extend_from_slice(&stream.to_be_bytes());
    }

    fn send_headers(
        &mut self,
        stream: i32,
        category: &mut Category,
        fields: &Fields,
        ends: bool,
        body: bool,
        canceled: bool,
    ) -> Result<(), i32> {
        let is_mine = self.is_mine(stream);
        if *category == Category::Request {
            let may_start = !self.goaway_received && !self.is_closing();
            self.last_sent = stream;
            self.open_stream(stream, State::Opening);
            if canceled {
                return Err(STREAM_CLOSING);
            }
            if !may_start {
                return Err(START_STREAM_NOT_ALLOWED);
            }
        } else {
            let state = self.sendable(stream)?.state;
            *category = match state {
                State::Closing => return Err(STREAM_CLOSING),
                State::Reserved if !is_mine => return Err(INVALID_STREAM_STATE),
                State::Reserved if self.goaway_received => return Err(START_STREAM_NOT_ALLOWED),
                State::Reserved => Category::PushResponse,
                State::Opening if !is_mine => Category::Response,
                _ => Category::Headers,
            };
        }
        // Only now: a request that is too long has a stream, which is then closed.
        if fields.bound() > self.options.max_send_block {
            return Err(FRAME_SIZE);
        }
        self.header_block(HEADERS, if ends { END_STREAM } else { 0 }, stream, None, fields);
        if *category == Category::PushResponse {
            self.outgoing += 1;
        }
        let Some(it) = self.streams.get_mut(&stream) else { return Ok(()) };
        match category {
            Category::Request => it.record_method(fields),
            Category::PushResponse => {
                it.is_push = false;
                it.state = State::Opened;
            }
            Category::Response => it.state = State::Opened,
            Category::Headers => {}
        }
        if ends {
            it.shut |= WRITE;
            if it.shut == READ | WRITE {
                self.sent.push_back(Step::Close { stream, code: code::NO_ERROR });
            }
        }
        if body {
            self.submit_body(stream);
        }
        Ok(())
    }

    fn send_push(&mut self, stream: i32, promised: i32, fields: &Fields) -> Result<(), i32> {
        let state = self.sendable(stream)?.state;
        if self.remote[ENABLE_PUSH] == 0 {
            return Err(PUSH_DISABLED);
        }
        if state == State::Closing {
            return Err(STREAM_CLOSING);
        }
        if self.goaway_received {
            return Err(START_STREAM_NOT_ALLOWED);
        }
        self.last_sent = promised;
        self.open_stream(promised, State::Reserved);
        if fields.bound() > self.options.max_send_block {
            return Err(FRAME_SIZE);
        }
        self.header_block(PUSH_PROMISE, 0, stream, Some(promised), fields);
        if let Some(it) = self.streams.get_mut(&promised) {
            it.record_method(fields);
        }
        Ok(())
    }

    /// A HEADERS or PUSH_PROMISE frame, and what of the block does not fit into it in CONTINUATION frames.
    fn header_block(&mut self, kind: u8, flags: u8, stream: i32, promised: Option<i32>, fields: &Fields) {
        let start = self.out.len();
        self.head(0, kind, 0, stream);
        if let Some(promised) = promised {
            self.out.extend_from_slice(&promised.to_be_bytes());
        }
        self.encoder.begin(&mut self.out);
        for (name, value, never) in fields.iter() {
            self.encoder.encode(name, value, never, &mut self.out);
        }
        let payload = start + HEAD;
        let mut length = self.out.len() - payload;
        let mut flags = flags;
        if length > DEFAULT_FRAME {
            let rest = self.out.split_off(payload + DEFAULT_FRAME);
            length = DEFAULT_FRAME;
            let mut pieces = rest.chunks(DEFAULT_FRAME).peekable();
            while let Some(piece) = pieces.next() {
                self.cut(self.out.len());
                let flags = if pieces.peek().is_none() { END_HEADERS } else { 0 };
                self.head(piece.len(), CONTINUATION, flags, stream);
                self.out.extend_from_slice(piece);
            }
        } else {
            flags |= END_HEADERS;
            let padded = self.padded(length, DEFAULT_FRAME.min(length + 256));
            if padded > length {
                flags |= PADDED;
                self.out.insert(payload, (padded - length - 1) as u8);
                self.out.resize(payload + padded, 0);
                length = padded;
            }
        }
        self.out[start..start + 3].copy_from_slice(&(length as u32).to_be_bytes()[1..]);
        self.out[start + 4] = flags;
    }

    /// How long a payload of `length` is with its padding, and at most.
    fn padded(&self, length: usize, max: usize) -> usize {
        match self.options.padding {
            Padding::None => length,
            _ if length >= max => length,
            Padding::Aligned => match (length + HEAD) % 8 {
                0 => length,
                over => max.min(length + 8 - over),
            },
            Padding::Max => max,
        }
    }

    /// Sends one DATA frame of `stream`: whether it is still its turn.
    fn send_data(&mut self, stream: i32) -> bool {
        let is_closing = self.is_closing();
        let is_mine = self.is_mine(stream);
        let frame_limit = self.remote[FRAME_LIMIT] as usize;
        let connection = self.remote_window;
        let (Some(it), Some(held)) = (self.streams.get_mut(&stream), self.held.get_mut(&stream)) else { return false };
        let may_send = match it.state {
            _ if is_closing || it.shut & WRITE != 0 => false,
            State::Opened => true,
            State::Opening => is_mine,
            State::Closing | State::Reserved => false,
        };
        if !may_send {
            it.has_body = false;
            return false;
        }
        if it.remote_window <= 0 {
            it.waits |= FOR_WINDOW;
            return false;
        }
        let max = DEFAULT_FRAME.min(frame_limit).min(connection.min(it.remote_window) as usize);
        // A write of nothing is over once it is its turn.
        while held.chunks.front().is_some_and(|chunk| chunk.bytes.is_empty()) {
            if held.chunks.pop_front().is_some_and(|chunk| chunk.is_last) {
                self.finished.push(f64::from(stream));
            }
        }
        let length = held.available.min(max);
        if length == 0 && held.writable {
            it.waits |= FOR_DATA;
            return false;
        }
        let ends = held.available == length && !held.writable;
        let trailers = ends && held.has_trailers;
        if trailers {
            held.has_trailers = false;
        }
        let ends_stream = ends && !trailers;
        if ends {
            it.has_body = false;
        }
        if trailers {
            self.sent.push_back(Step::Tell(Event::Trailers { stream }));
            if length == 0 {
                return false;
            }
        }
        if held.first_sent == 0.0 {
            held.first_sent = held.began.elapsed().as_secs_f64() * 1000.0;
        }
        held.available -= length;
        held.sent_bytes += length as u64;
        self.memory -= length;
        let padded = if self.options.padding == Padding::None { length } else { self.padded(length, max.min(length + 256)) };
        let flags = if ends_stream { END_STREAM } else { 0 } | if padded > length { PADDED } else { 0 };
        self.head(padded, DATA, flags, stream);
        self.cut(self.out.len());
        let end = self.out.len() + padded;
        if padded > length {
            self.out.push((padded - length - 1) as u8);
            self.cut(self.out.len());
        }
        let mut left = length;
        // Both are there: they were a moment ago.
        let (Some(it), Some(held)) = (self.streams.get_mut(&stream), self.held.get_mut(&stream)) else { return false };
        while let Some(chunk) = held.chunks.front() {
            // After the last byte the writes of nothing are over too.
            if left == 0 && !chunk.bytes.is_empty() {
                break;
            }
            let rest = &chunk.bytes[held.sent_of_first..];
            let taken = rest.len().min(left);
            self.out.extend_from_slice(&rest[..taken]);
            if taken > 0
                && let Some(pieces) = &mut self.pieces
            {
                pieces.push(self.out.len() as f64);
            }
            left -= taken;
            if taken < rest.len() {
                held.sent_of_first += taken;
                break;
            }
            held.sent_of_first = 0;
            if chunk.is_last {
                self.finished.push(f64::from(stream));
            }
            held.chunks.pop_front();
        }
        self.out.resize(end, 0);
        if padded > length
            && let Some(pieces) = &mut self.pieces
        {
            pieces.push(end as f64);
        }
        it.remote_window -= padded as i32;
        self.remote_window -= padded as i32;
        self.frames_sent = self.frames_sent.wrapping_add(1);
        if ends_stream {
            it.shut |= WRITE;
            if it.shut == READ | WRITE {
                self.sent.push_back(Step::Close { stream, code: code::NO_ERROR });
            }
        }
        !ends
    }
}

/// What a header is.
enum Verdict {
    Right,
    /// As if it was not there.
    Ignored,
    /// Its stream is reset.
    Wrong,
}

impl Stream {
    /// A pseudo header that may be there once, and not empty.
    fn once(&mut self, flag: u16, value: &[u8]) -> bool {
        let is_right = self.http & flag == 0 && !value.is_empty();
        self.http |= flag;
        is_right
    }

    fn may_be_pseudo(&self, is_trailer: bool) -> bool {
        !is_trailer && self.http & NO_MORE_PSEUDO == 0
    }

    fn request_header(&mut self, name: &[u8], value: &[u8], is_trailer: bool, extended: bool) -> Verdict {
        if name[0] != b':' {
            return self.regular_header(name, value);
        }
        let is_right = self.may_be_pseudo(is_trailer)
            && match name {
                b":authority" => self.once(HAS_AUTHORITY, value),
                b":method" => {
                    self.set_method(value);
                    // A tunnel cannot be promised.
                    let is_allowed = self.state != State::Reserved || self.http & IS_CONNECT == 0;
                    is_allowed && self.once(HAS_METHOD, value)
                }
                b":path" => {
                    match value {
                        [b'/', ..] => self.http |= PATH_IS_REGULAR,
                        b"*" => self.http |= PATH_IS_ASTERISK,
                        _ => {}
                    }
                    self.once(HAS_PATH, value)
                }
                b":scheme" => {
                    if value.eq_ignore_ascii_case(b"http") || value.eq_ignore_ascii_case(b"https") {
                        self.http |= IS_HTTP;
                    }
                    self.once(HAS_SCHEME, value)
                }
                b":protocol" => extended && self.once(HAS_PROTOCOL, value),
                _ => false,
            };
        if is_right { Verdict::Right } else { Verdict::Wrong }
    }

    fn response_header(&mut self, name: &[u8], value: &[u8], is_trailer: bool) -> Verdict {
        if name[0] == b':' {
            let is_right = self.may_be_pseudo(is_trailer) && name == b":status" && value.len() == 3 && self.once(HAS_STATUS, value);
            let status = parse(value).filter(|&status| is_right && status != 101);
            self.status = status.map_or(-1, |status| status as i32);
            return if status.is_some() { Verdict::Right } else { Verdict::Wrong };
        }
        if name == b"content-length" {
            let status = self.status;
            if status == 204 {
                // It should not be there, and some send it.
                self.http |= NO_MORE_PSEUDO;
                if self.content_length.is_some() || value != b"0" {
                    return Verdict::Wrong;
                }
                self.content_length = Some(0);
                return Verdict::Ignored;
            }
            if status / 100 == 1 && status > 0 {
                return Verdict::Wrong;
            }
            if status / 100 == 2 && self.http & IS_CONNECT != 0 {
                self.http |= NO_MORE_PSEUDO;
                return Verdict::Ignored;
            }
        }
        self.regular_header(name, value)
    }

    fn regular_header(&mut self, name: &[u8], value: &[u8]) -> Verdict {
        let is_right = match name {
            b"host" => self.once(HAS_HOST, value),
            b"content-length" => match (self.content_length, parse(value)) {
                (None, Some(length)) => {
                    self.content_length = Some(length);
                    true
                }
                _ => false,
            },
            _ if is_of_connection(name) => false,
            b"te" => value.eq_ignore_ascii_case(b"trailers"),
            _ => true,
        };
        self.http |= NO_MORE_PSEUDO;
        if is_right { Verdict::Right } else { Verdict::Wrong }
    }

    fn set_method(&mut self, method: &[u8]) {
        self.http |= match method {
            b"HEAD" => IS_HEAD,
            b"CONNECT" => IS_CONNECT,
            b"OPTIONS" => IS_OPTIONS,
            _ => 0,
        };
    }

    /// The method of a request that is sent decides what its response may be.
    fn record_method(&mut self, fields: &Fields) {
        if let Some((_, method, _)) = fields.iter().find(|(name, ..)| *name == b":method") {
            self.set_method(method);
        }
    }

    fn is_whole_request(&mut self) -> bool {
        let has = |flags: u16| self.http & flags == flags;
        let is_right = if has(IS_CONNECT) && !has(HAS_PROTOCOL) {
            self.content_length = None;
            has(HAS_AUTHORITY) && self.http & (HAS_SCHEME | HAS_PATH) == 0
        } else {
            has(HAS_METHOD | HAS_PATH | HAS_SCHEME)
                && self.http & (HAS_AUTHORITY | HAS_HOST) != 0
                && (!has(HAS_PROTOCOL) || has(IS_CONNECT | HAS_AUTHORITY))
                && (!has(IS_HTTP) || has(PATH_IS_REGULAR) || has(IS_OPTIONS | PATH_IS_ASTERISK))
        };
        if self.state == State::Reserved {
            // What follows are the headers of the response.
            self.http &= METHODS;
            self.content_length = None;
        }
        is_right
    }

    fn is_whole_response(&mut self) -> bool {
        if self.http & HAS_STATUS == 0 {
            return false;
        }
        if self.status / 100 == 1 {
            self.http = self.http & METHODS | EXPECTS_FINAL;
            self.content_length = None;
            self.status = -1;
            return true;
        }
        self.http &= !EXPECTS_FINAL;
        if self.http & IS_HEAD != 0 || matches!(self.status, 204 | 304) {
            self.content_length = Some(0);
        } else if self.http & IS_CONNECT != 0 {
            self.content_length = None;
        }
        true
    }
}

/// A big-endian number in a payload, which has it: its length was checked.
fn number(payload: &[u8], at: usize) -> u32 {
    payload[at..at + 4].iter().fold(0, |number, &byte| number << 8 | u32::from(byte))
}

/// Decimal digits, and nothing else.
fn parse(digits: &[u8]) -> Option<u64> {
    if digits.is_empty() {
        return None;
    }
    digits.iter().try_fold(0u64, |number, digit| {
        let digit = digit.is_ascii_digit().then(|| u64::from(digit - b'0'))?;
        number.checked_mul(10)?.checked_add(digit).filter(|&number| number <= i64::MAX as u64)
    })
}

const fn is_token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(byte, b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~')
}

/// Whether a header is one of HTTP/1's about the connection, which no message may have.
fn is_of_connection(name: &[u8]) -> bool {
    matches!(name, b"connection" | b"keep-alive" | b"proxy-connection" | b"transfer-encoding" | b"upgrade")
}

const NO_TOKEN: u8 = 1;
const UPPERCASE: u8 = 2;
/// What is wrong with each byte in a header's name.
static IN_NAME: [u8; 256] = {
    let mut table = [0; 256];
    let mut at = 0;
    while at < 256 {
        let byte = at as u8;
        table[at] = if byte.is_ascii_uppercase() {
            UPPERCASE
        } else if is_token(byte) {
            0
        } else {
            NO_TOKEN
        };
        at += 1;
    }
    table
};

/// What is wrong with a name: 0 when nothing is. It does not stop at the first byte that is wrong, as a
/// byte of a block may stand for a long name: one pass has to do.
fn faults_of_name(name: &[u8]) -> u8 {
    let name = name.strip_prefix(b":").unwrap_or(name);
    if name.is_empty() { NO_TOKEN } else { name.iter().fold(0, |faults, &byte| faults | IN_NAME[usize::from(byte)]) }
}

fn is_valid_value(name: &[u8], value: &[u8], is_request: bool, allows_outer_space: bool) -> bool {
    match name {
        b":method" => value.iter().copied().all(is_token),
        b":path" => value.iter().all(|&byte| byte > b' ' && byte != 0x7f),
        b":scheme" => {
            value.first().is_none_or(u8::is_ascii_alphabetic)
                && value.iter().all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(byte))
        }
        b":authority" | b"host" if is_request => value.iter().all(|byte| byte.is_ascii_alphanumeric() || b"!$%&'()*+,-.:;=@[]_~".contains(byte)),
        _ => {
            let is_space = |byte: Option<&u8>| matches!(byte, Some(b' ' | b'\t'));
            (allows_outer_space || !is_space(value.first()) && !is_space(value.last()))
                && value.iter().fold(true, |is_right, &byte| is_right & (byte == b'\t' || byte >= b' ' && byte != 0x7f))
        }
    }
}

// ---- What JavaScript calls ----

thread_local! {
    static SESSIONS: RefCell<Handles<Session>> = const { RefCell::new(Handles::new()) };
}

fn with<R>(id: f64, f: impl FnOnce(&mut Session) -> R) -> Option<R> {
    SESSIONS.with_borrow_mut(|sessions| sessions.get(id as u32).map(f))
}

// Where in `info` is what: how far the input was read, the event, what it says, and what may follow.
const AT: usize = 0;
const EVENT: usize = 1;
const ABOUT: usize = 2;
/// Bits: more is to be read, more can be sent, GOAWAY went out, writes are over.
const WANTS: usize = 6;
const INFO: usize = 8;

// The events' numbers, as in vela/http2.ts.
const EVENT_DONE: u32 = 0;
const EVENT_FAILED: u32 = 1;
const EVENT_HEADERS: u32 = 2;
const EVENT_DATA: u32 = 3;
const EVENT_END: u32 = 4;
const EVENT_CLOSED: u32 = 5;
const EVENT_SETTINGS: u32 = 6;
const EVENT_SETTINGS_ACK: u32 = 7;
const EVENT_PING: u32 = 8;
const EVENT_GOAWAY: u32 = 9;
const EVENT_ALTSVC: u32 = 10;
const EVENT_ORIGIN: u32 = 11;
const EVENT_ERROR: u32 = 12;
const EVENT_NOT_SENT: u32 = 13;
const EVENT_TRAILERS: u32 = 14;
const EVENT_FLUSH: u32 = 15;

/// Writes the numbers of `event` to `told`; the rest of it is the result.
fn tell(cx: &mut Cx, session: &mut Session, event: Event, told: &mut [u32; INFO]) -> Result<JsValue, Throw> {
    let mut result = cx.undefined();
    let mut say = |event: u32, about: [u32; 3]| {
        told[EVENT] = event;
        told[ABOUT..ABOUT + 3].copy_from_slice(&about);
    };
    match event {
        Event::Done => say(EVENT_DONE, [0; 3]),
        // The one error that is Node's own, not nghttp2's.
        Event::Failed(error) => say(EVENT_FAILED, [error as u32, u32::from(session.is_abused), 0]),
        Event::Headers => {
            let Some(block) = session.complete.take() else { return Ok(result) };
            say(EVENT_HEADERS, [block.stream as u32, block.category as u32, u32::from(block.head.flags)]);
            told[5] = block.never.len() as u32;
            // Names and values in turn, then the names of those that are never to be indexed.
            let mut list = Vec::with_capacity(block.ends.len());
            let mut from = 0;
            for &end in &block.ends {
                list.push(cx.string_from_latin1(&block.text[from..end])?.into());
                from = end;
            }
            for (at, _) in block.never.iter().enumerate().filter(|&(_, &never)| never) {
                list.push(list[at * 2]);
            }
            result = cx.array_of(&list)?.into();
        }
        Event::Data { stream, from, to } => say(EVENT_DATA, [stream as u32, from as u32, to as u32]),
        Event::End { stream } => say(EVENT_END, [stream as u32, 0, 0]),
        Event::Closed { stream, code, reset } => say(EVENT_CLOSED, [stream as u32, code, u32::from(reset)]),
        Event::Settings => say(EVENT_SETTINGS, [0; 3]),
        Event::SettingsAck => say(EVENT_SETTINGS_ACK, [0; 3]),
        Event::Ping { ack, payload } => {
            say(EVENT_PING, [u32::from(ack), 0, 0]);
            result = cx.new_array_buffer(&payload)?.into();
        }
        Event::Goaway { code, last, data } => {
            say(EVENT_GOAWAY, [code, last as u32, 0]);
            if !data.is_empty() {
                result = cx.new_array_buffer(&data)?.into();
            }
        }
        Event::AltSvc { stream, origin, value } => {
            say(EVENT_ALTSVC, [stream as u32, 0, 0]);
            let parts = [cx.string_from_latin1(&origin)?.into(), cx.string_from_latin1(&value)?.into()];
            result = cx.array_of(&parts)?.into();
        }
        Event::Origins(origins) => {
            say(EVENT_ORIGIN, [0; 3]);
            let mut list = Vec::with_capacity(origins.len());
            for origin in &origins {
                list.push(cx.string_from_latin1(origin)?.into());
            }
            result = cx.array_of(&list)?.into();
        }
        Event::Error(error) => say(EVENT_ERROR, [error as u32, 0, 0]),
        Event::NotSent { stream, kind, code } => say(EVENT_NOT_SENT, [stream as u32, u32::from(kind), code]),
        Event::Trailers { stream } => say(EVENT_TRAILERS, [stream as u32, 0, 0]),
        Event::Flush => say(EVENT_FLUSH, [0; 3]),
    }
    Ok(result)
}

/// What is read.
enum Data<'a> {
    View(TypedArray<u8>),
    /// What the event loop read last.
    Read(&'a [u8]),
}

/// Goes on with a session while it is out of the table.
fn run(
    cx: &mut Cx,
    id: f64,
    info: TypedArray<u32>,
    f: impl FnOnce(&mut Cx, &mut Session, &mut [u32; INFO]) -> Result<JsValue, Throw>,
) -> Result<JsValue, Throw> {
    let Some(mut told) = cx.slice(info)?.first_chunk::<INFO>().copied() else { return Ok(cx.undefined()) };
    let Some(mut session) = SESSIONS.with_borrow_mut(|sessions| sessions.take(id as u32)) else {
        told[EVENT] = EVENT_DONE;
        told[WANTS] = 0;
        cx.slice_mut(info)?[..INFO].copy_from_slice(&told);
        return Ok(cx.undefined());
    };
    let result = f(cx, &mut session, &mut told);
    told[WANTS] = u32::from(session.wants_read())
        | u32::from(session.wants_write()) << 1
        | u32::from(std::mem::take(&mut session.goaway_told)) << 2
        | u32::from(!session.finished.is_empty()) << 3;
    SESSIONS.with_borrow_mut(|sessions| sessions.put(id as u32, session));
    let result = result?;
    cx.slice_mut(info)?[..INFO].copy_from_slice(&told);
    Ok(result)
}

fn receive(cx: &mut Cx, id: f64, info: TypedArray<u32>, data: Data<'_>) -> Result<JsValue, Throw> {
    run(cx, id, info, |cx, session, told| {
        // JavaScript may set the limits at any time.
        [session.max_invalid_frames, session.max_rejected_streams] = [told[ABOUT], told[ABOUT + 1]];
        let mut at = told[AT] as usize;
        let (event, piece) = match data {
            Data::View(view) => {
                let bytes = cx.slice(view)?;
                let event = session.receive(bytes, &mut at);
                let piece = match event {
                    Event::Data { from, to, .. } => Some(bytes[from..to].to_vec()),
                    _ => None,
                };
                (event, piece)
            }
            Data::Read(bytes) => (session.receive(bytes, &mut at), None),
        };
        told[AT] = at as u32;
        let range = match event {
            Event::Data { from, to, .. } => Some(from..to),
            _ => None,
        };
        let result = tell(cx, session, event, told)?;
        match (data, piece, range) {
            (_, Some(piece), _) => Ok(cx.new_array_buffer(&piece)?.into()),
            (Data::Read(bytes), _, Some(range)) => Ok(cx.new_array_buffer(&bytes[range])?.into()),
            _ => Ok(result),
        }
    })
}

/// A string of bytes, as WriteOneByte writes it.
fn bytes_of(cx: &Cx, string: JsString) -> Result<Vec<u8>, Throw> {
    if let Some(bytes) = cx.with_latin1(string, <[u8]>::to_vec)? {
        return Ok(bytes);
    }
    Ok(cx.units(string)?.iter().map(|&unit| unit as u8).collect())
}

/// The number and the value of settings, in turn.
fn pairs(cx: &Cx, settings: TypedArray<u32>) -> Result<Vec<(u32, u32)>, Throw> {
    Ok(cx.slice(settings)?.chunks_exact(2).map(|pair| (pair[0], pair[1])).collect())
}

pub(crate) fn install(registry: &mut Registry) {
    register(&mut registry.module("vela:node/nghttp2")).expect("vela:node/nghttp2 registers once");
}

fn register(module: &mut Module<'_>) -> Result<(), RegistrationError> {
    module.function("create", |cx: &mut Cx, server: bool, options: TypedArray<u32>, custom: TypedArray<u32>| -> Result<f64, Throw> {
        let options = Options::new(server, cx.slice(options)?);
        let session = Session::new(server, options, cx.slice(custom)?.to_vec());
        Ok(f64::from(SESSIONS.with_borrow_mut(|sessions| sessions.insert(session))))
    })?;
    module.function("close", |_: &mut Cx, id: f64| {
        SESSIONS.with_borrow_mut(|sessions| sessions.remove(id as u32));
    })?;
    // Goes on with `data`, or with what the event loop read last, until there is an event.
    module.function("receive", |cx: &mut Cx, id: f64, info: TypedArray<u32>, data: TypedArray<u8>| {
        receive(cx, id, info, Data::View(data))
    })?;
    module.function("receiveRead", |cx: &mut Cx, id: f64, info: TypedArray<u32>| {
        crate::net::with_read(|bytes| receive(cx, id, info, Data::Read(bytes)))
    })?;
    // Goes on with what is to be sent; with the last event come the bytes.
    module.function("send", |cx: &mut Cx, id: f64, info: TypedArray<u32>| {
        run(cx, id, info, |cx, session, told| {
            let event = session.send();
            if event != Event::Done || session.out.is_empty() {
                return tell(cx, session, event, told);
            }
            told[EVENT] = EVENT_DONE;
            let bytes = cx.new_array_buffer(&session.out)?.into();
            // One big write should not keep its memory for as long as the connection is there.
            session.out.clear();
            session.out.shrink_to(1 << 16);
            Ok(bytes)
        })
    })?;
    // From now on it is known where the pieces of the bytes end.
    module.function("cutPieces", |_: &mut Cx, id: f64| {
        with(id, |session| {
            session.pieces.get_or_insert_default();
        });
    })?;
    module.function("pieces", |_: &mut Cx, id: f64| -> Vec<f64> {
        with(id, |session| session.pieces.as_mut().map(std::mem::take)).flatten().unwrap_or_default()
    })?;
    // The streams whose writes went out with the bytes, once for each write.
    module.function("finished", |_: &mut Cx, id: f64| -> Vec<f64> {
        with(id, |session| std::mem::take(&mut session.finished)).unwrap_or_default()
    })?;
    module.function("wants", |_: &mut Cx, id: f64| -> f64 {
        with(id, |session| f64::from(u8::from(session.wants_read()) | u8::from(session.wants_write()) << 1)).unwrap_or(0.0)
    })?;
    // New streams are refused from now on, or not any more.
    module.function("setClosing", |_: &mut Cx, id: f64, closing: bool| {
        with(id, |session| session.closing = closing);
    })?;
    module.function("request", |cx: &mut Cx, id: f64, headers: JsString, is_empty: bool, trailers: bool| -> Result<f64, Throw> {
        let fields = Fields(bytes_of(cx, headers)?);
        Ok(with(id, |session| f64::from(session.request(fields, is_empty, trailers))).unwrap_or(0.0))
    })?;
    module.function(
        "respond",
        |cx: &mut Cx, id: f64, stream: f64, headers: JsString, is_empty: bool, trailers: bool| -> Result<f64, Throw> {
            let fields = Fields(bytes_of(cx, headers)?);
            Ok(with(id, |session| f64::from(session.respond(stream as i32, fields, is_empty, trailers))).unwrap_or(0.0))
        },
    )?;
    module.function("inform", |cx: &mut Cx, id: f64, stream: f64, headers: JsString| -> Result<(), Throw> {
        let fields = Fields(bytes_of(cx, headers)?);
        with(id, |session| session.headers(stream as i32, fields, false, false));
        Ok(())
    })?;
    module.function("sendTrailers", |cx: &mut Cx, id: f64, stream: f64, headers: JsString| -> Result<f64, Throw> {
        let fields = Fields(bytes_of(cx, headers)?);
        Ok(with(id, |session| f64::from(session.trailers(stream as i32, fields))).unwrap_or(0.0))
    })?;
    module.function(
        "push",
        |cx: &mut Cx, id: f64, stream: f64, headers: JsString, is_empty: bool, trailers: bool| -> Result<f64, Throw> {
            let fields = Fields(bytes_of(cx, headers)?);
            Ok(with(id, |session| f64::from(session.push(stream as i32, fields, is_empty, trailers))).unwrap_or(0.0))
        },
    )?;
    module.function("write", |cx: &mut Cx, id: f64, stream: f64, data: TypedArray<u8>, is_last: bool| -> Result<(), Throw> {
        let bytes = cx.slice(data)?;
        with(id, |session| session.write(stream as i32, bytes, is_last));
        Ok(())
    })?;
    module.function("endWrites", |_: &mut Cx, id: f64, stream: f64| {
        with(id, |session| session.end_writes(stream as i32));
    })?;
    module.function("setReading", |_: &mut Cx, id: f64, stream: f64, reading: bool| {
        with(id, |session| {
            session.set_reading(stream as i32, reading);
        });
    })?;
    module.function("reset", |_: &mut Cx, id: f64, stream: f64, code: f64| {
        with(id, |session| session.submit_reset(stream as i32, code as u32));
    })?;
    // JavaScript hears no more of a stream; it is forgotten once nothing of it is to be sent.
    module.function("destroyStream", |_: &mut Cx, id: f64, stream: f64| {
        with(id, |session| {
            if let Some(held) = session.held.get_mut(&(stream as i32)) {
                held.destroyed = true;
            }
        });
    })?;
    module.function("forgetStream", |_: &mut Cx, id: f64, stream: f64| {
        with(id, |session| session.forget(stream as i32));
    })?;
    module.function("goaway", |cx: &mut Cx, id: f64, code: f64, last: f64, data: Option<TypedArray<u8>>| -> Result<(), Throw> {
        let data = match data {
            Some(data) => cx.slice(data)?.to_vec(),
            None => Vec::new(),
        };
        with(id, |session| {
            let last = if last > 0.0 { last as i32 } else { session.last_processed };
            session.goaway(last, code as u32, data, false);
        });
        Ok(())
    })?;
    // Ends the connection, as nghttp2 does on an error.
    module.function("terminate", |_: &mut Cx, id: f64, code: f64| {
        with(id, |session| session.terminate(code as u32, ""));
    })?;
    module.function("settings", |cx: &mut Cx, id: f64, settings: TypedArray<u32>| -> Result<f64, Throw> {
        let settings = pairs(cx, settings)?;
        Ok(with(id, |session| f64::from(session.submit_settings(settings))).unwrap_or(0.0))
    })?;
    // The payload of a SETTINGS frame, unless a value is wrong.
    module.function("packSettings", |cx: &mut Cx, settings: TypedArray<u32>| -> Result<JsValue, Throw> {
        let settings = pairs(cx, settings)?;
        if !settings.iter().all(|&(id, value)| is_valid_setting(id, value)) {
            return Ok(cx.undefined());
        }
        let mut payload = Vec::with_capacity(settings.len() * 6);
        for (id, value) in settings {
            payload.extend_from_slice(&(id as u16).to_be_bytes());
            payload.extend_from_slice(&value.to_be_bytes());
        }
        Ok(cx.new_array_buffer(&payload)?.into())
    })?;
    module.function("ping", |cx: &mut Cx, id: f64, payload: TypedArray<u8>| -> Result<(), Throw> {
        if let Some(&payload) = cx.slice(payload)?.first_chunk::<8>() {
            with(id, |session| session.urgent.push_back(Frame::Ping { ack: false, payload }));
        }
        Ok(())
    })?;
    module.function("altsvc", |cx: &mut Cx, id: f64, stream: f64, origin: JsString, value: JsString| -> Result<(), Throw> {
        let (origin, value) = (bytes_of(cx, origin)?, bytes_of(cx, value)?);
        with(id, |session| session.regular.push_back(Frame::AltSvc { stream: stream as i32, origin, value }));
        Ok(())
    })?;
    // Origins, each with a NUL after it.
    module.function("origin", |cx: &mut Cx, id: f64, origins: JsString| -> Result<(), Throw> {
        let text = bytes_of(cx, origins)?;
        let mut payload = Vec::with_capacity(text.len() * 2);
        let mut rest = text.as_slice();
        while let Some((origin, after)) = split_nul(rest) {
            payload.extend_from_slice(&(origin.len() as u16).to_be_bytes());
            payload.extend_from_slice(origin);
            rest = after;
        }
        with(id, |session| session.regular.push_back(Frame::Origin(payload)));
        Ok(())
    })?;
    module.function("setWindow", |_: &mut Cx, id: f64, size: f64| -> f64 {
        if size < 0.0 {
            return f64::from(INVALID_ARGUMENT);
        }
        with(id, |session| session.set_window(size as i32));
        0.0
    })?;
    module.function("setNextStream", |_: &mut Cx, id: f64, stream: f64| -> bool {
        with(id, |session| session.set_next_stream(stream as i32)).unwrap_or(false)
    })?;
    // Writes `sessionState`.
    module.function("state", |cx: &mut Cx, id: f64, state: TypedArray<f64>| -> Result<(), Throw> {
        let values = with(id, |session| {
            [
                f64::from(session.window.size),
                f64::from(session.window.received.max(0)),
                f64::from(session.next_stream as u32),
                f64::from(session.window.size - session.window.received),
                f64::from(session.last_processed),
                f64::from(session.remote_window),
                (session.urgent.len() + session.regular.len() + session.requests.len()) as f64,
                session.encoder.table_size() as f64,
                session.decoder.table_size() as f64,
            ]
        });
        fill(cx, state, values)
    })?;
    // Writes `streamState`.
    module.function("streamState", |cx: &mut Cx, id: f64, stream: f64, state: TypedArray<f64>| -> Result<(), Throw> {
        let values = with(id, |session| match session.streams.get(&(stream as i32)) {
            None => [1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            Some(it) => {
                let (reads, writes) = (it.shut & READ == 0, it.shut & WRITE == 0);
                // `NGHTTP2_STREAM_STATE_…`.
                let state = match (it.is_push, reads, writes) {
                    (true, false, _) => 3.0,
                    (true, true, _) => 4.0,
                    (false, false, false) => 7.0,
                    (false, false, true) => 6.0,
                    (false, true, false) => 5.0,
                    (false, true, true) => 2.0,
                };
                let window = f64::from(it.window.size - it.window.received);
                [state, 16.0, 0.0, f64::from(u8::from(!writes)), f64::from(u8::from(!reads)), window]
            }
        });
        fill(cx, state, values)
    })?;
    // Bytes received and sent, milliseconds until the first was sent, and how many wait.
    module.function("streamStats", |cx: &mut Cx, id: f64, stream: f64, stats: TypedArray<f64>| -> Result<(), Throw> {
        let values = with(id, |session| {
            session.held.get(&(stream as i32)).map(|held| {
                [held.received_bytes as f64, held.sent_bytes as f64, held.first_sent, held.available as f64]
            })
        });
        fill(cx, stats, values.flatten())
    })?;
    module.function("frames", |_: &mut Cx, id: f64| -> Vec<f64> {
        with(id, |session| vec![f64::from(session.frames_received), f64::from(session.frames_sent)]).unwrap_or_default()
    })?;
    // Writes one side's settings as `settingsBuffer` has them.
    module.function("readSettings", |cx: &mut Cx, id: f64, local: bool, buffer: TypedArray<u32>| -> Result<(), Throw> {
        let found = with(id, |session| {
            let custom: Vec<(u32, u32)> = if local {
                session.local_custom.clone()
            } else {
                session.remote_custom.iter().filter_map(|&(id, value)| Some((id, value?))).collect()
            };
            (if local { session.local } else { session.remote }, custom)
        });
        let Some((settings, custom)) = found else { return Ok(()) };
        let buffer = cx.slice_mut(buffer)?;
        let custom = &custom[..custom.len().min(MAX_CUSTOM)];
        if buffer.len() < SETTINGS_COUNT + 2 + custom.len() * 2 {
            return Ok(());
        }
        buffer[..SETTINGS_COUNT].copy_from_slice(&settings);
        buffer[SETTINGS_COUNT + 1] = custom.len() as u32;
        for (pair, &(id, value)) in buffer[SETTINGS_COUNT + 2..].chunks_exact_mut(2).zip(custom) {
            pair.copy_from_slice(&[id, value]);
        }
        Ok(())
    })?;
    Ok(())
}

fn fill<const N: usize>(cx: &mut Cx, array: TypedArray<f64>, values: Option<[f64; N]>) -> Result<(), Throw> {
    if let Some(values) = values
        && let Some(array) = cx.slice_mut(array)?.first_chunk_mut::<N>()
    {
        *array = values;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_OPTIONS: [u32; 15] = [0; 15];

    fn session(server: bool) -> Session {
        Session::new(server, Options::new(server, &NO_OPTIONS), Vec::new())
    }

    fn fields(list: &[(&str, &str)]) -> Fields {
        let mut text = Vec::new();
        for (name, value) in list {
            text.extend_from_slice(format!("{name}\0{value}\0\0").as_bytes());
        }
        Fields(text)
    }

    /// Everything `session` sends now, and what it tells.
    fn sent(session: &mut Session) -> (Vec<u8>, Vec<Event>) {
        let mut events = Vec::new();
        loop {
            match session.send() {
                Event::Done => return (std::mem::take(&mut session.out), events),
                event => events.push(event),
            }
        }
    }

    fn received(session: &mut Session, bytes: &[u8]) -> Vec<Event> {
        let (mut at, mut events) = (0, Vec::new());
        loop {
            match session.receive(bytes, &mut at) {
                Event::Done => return events,
                event => {
                    let is_last = matches!(event, Event::Failed(_));
                    events.push(event);
                    if is_last {
                        return events;
                    }
                }
            }
        }
    }

    fn frame(kind: u8, flags: u8, stream: u8, payload: &[u8]) -> Vec<u8> {
        let mut bytes = (payload.len() as u32).to_be_bytes()[1..].to_vec();
        bytes.extend_from_slice(&[kind, flags, 0, 0, 0, stream]);
        bytes.extend_from_slice(payload);
        bytes
    }

    fn literal(list: &[(&str, &str)]) -> Vec<u8> {
        let mut block = Vec::new();
        for (name, value) in list {
            block.extend_from_slice(&[0, name.len() as u8]);
            block.extend_from_slice(name.as_bytes());
            block.push(value.len() as u8);
            block.extend_from_slice(value.as_bytes());
        }
        block
    }

    const REQUEST: [(&str, &str); 4] = [(":method", "POST"), (":path", "/"), (":scheme", "http"), (":authority", "a")];

    /// A server that had the magic, SETTINGS and `frames`: what it told, and its frames after its SETTINGS.
    fn served(frames: &[Vec<u8>]) -> (Vec<Event>, Vec<u8>) {
        let mut server = session(true);
        assert_eq!(server.submit_settings(Vec::new()), 0);
        let mut bytes = [MAGIC, &frame(SETTINGS, 0, 0, &[])].concat();
        bytes.extend(frames.concat());
        let mut events = received(&mut server, &bytes);
        assert_eq!(events.remove(0), Event::Settings);
        let (out, _) = sent(&mut server);
        assert_eq!(out[..9], frame(SETTINGS, 0, 0, &[]));
        (events, out[9..].to_vec())
    }

    fn goaway(last: u8, code: u8, reason: &str) -> Vec<u8> {
        frame(GOAWAY, 0, 0, &[&[0, 0, 0, last, 0, 0, 0, code], reason.as_bytes()].concat())
    }

    fn ack() -> Vec<u8> {
        frame(SETTINGS, ACK, 0, &[])
    }

    #[test]
    fn a_request_has_its_answer_and_trailers() {
        let (mut client, mut server) = (session(false), session(true));
        client.submit_settings(Vec::new());
        server.submit_settings(Vec::new());
        assert_eq!(client.request(fields(&REQUEST), false, false), 1);
        client.write(1, b"hello", true);
        client.end_writes(1);
        let (bytes, events) = sent(&mut client);
        assert!(bytes.starts_with(MAGIC));
        assert_eq!(events, []);
        assert_eq!(client.finished, [1.0]);

        // In any pieces.
        let mut events = Vec::new();
        for byte in bytes.chunks(1) {
            events.extend(received(&mut server, byte));
        }
        assert_eq!(events[..2], [Event::Settings, Event::Headers]);
        assert_eq!(events.iter().filter(|event| matches!(event, Event::Data { stream: 1, .. })).count(), 5);
        assert_eq!(events.last(), Some(&Event::End { stream: 1 }));

        assert_eq!(server.respond(1, fields(&[(":status", "200")]), false, true), 0);
        server.write(1, b"answer", true);
        server.end_writes(1);
        let (bytes, events) = sent(&mut server);
        assert_eq!(events, [Event::Trailers { stream: 1 }]);
        let events = received(&mut client, &bytes);
        assert_eq!(events[..3], [Event::Settings, Event::SettingsAck, Event::Headers]);
        assert!(matches!(events[3], Event::Data { stream: 1, from, to } if to - from == 6));

        assert_eq!(server.trailers(1, fields(&[("a", "b")])), 0);
        let (bytes, events) = sent(&mut server);
        assert_eq!(events, [Event::Closed { stream: 1, code: 0, reset: false }]);
        let events = received(&mut client, &bytes);
        assert_eq!(events, [Event::Headers, Event::Closed { stream: 1, code: 0, reset: false }]);
        assert!(client.streams.is_empty() && server.streams.is_empty());
    }

    #[test]
    fn data_waits_for_the_window() {
        let (mut client, mut server) = (session(false), session(true));
        client.submit_settings(Vec::new());
        server.submit_settings(Vec::new());
        client.request(fields(&REQUEST), false, false);
        client.write(1, &[7; 100_000], true);
        client.end_writes(1);
        let (mut bytes, _) = sent(&mut client);
        assert_eq!(client.held[&1].available, 100_000 - 65535);
        assert!(client.finished.is_empty());
        let mut length = 0;
        loop {
            for event in received(&mut server, &bytes) {
                match event {
                    Event::Headers => server.set_reading(1, true),
                    Event::Data { from, to, .. } => length += to - from,
                    _ => {}
                }
            }
            let (back, _) = sent(&mut server);
            received(&mut client, &back);
            bytes = sent(&mut client).0;
            if bytes.is_empty() {
                break;
            }
        }
        assert_eq!(length, 100_000);
        assert_eq!(client.finished, [1.0]);
    }

    /// As Node 26 answers the same frames.
    #[test]
    fn wrong_frames_end_the_connection() {
        let error = |error| vec![Event::Error(error)];
        let ping = |stream, length| frame(PING, 0, stream, &b"12345678"[..length]);
        let headers = |stream| frame(HEADERS, END_HEADERS | END_STREAM, stream, &literal(&REQUEST));
        for (frames, events, reason) in [
            (vec![headers(2)], error(PROTO), goaway(0, 1, "request HEADERS: invalid stream_id")),
            (vec![frame(DATA, 0, 0, &[])], vec![], goaway(0, 1, "DATA: stream_id == 0")),
            (vec![frame(RST_STREAM, 0, 1, &[0; 4])], error(PROTO), goaway(0, 1, "RST_STREAM: stream in idle")),
            (vec![ping(1, 8)], error(PROTO), goaway(0, 1, "PING: stream_id != 0")),
            (vec![ping(0, 7)], vec![], goaway(0, 6, "")),
            (vec![frame(CONTINUATION, 4, 1, &[])], vec![], goaway(0, 1, "CONTINUATION: unexpected")),
            (vec![frame(DATA, 0, 1, &[0; 16385])], vec![], goaway(0, 6, "too large frame size")),
            (vec![frame(WINDOW_UPDATE, 0, 0, &[127, 255, 255, 255])], error(FLOW_CONTROL), goaway(0, 3, "")),
            (vec![frame(SETTINGS, 0, 1, &[])], error(PROTO), goaway(0, 1, "SETTINGS: stream_id != 0")),
            (vec![frame(SETTINGS, 0, 0, &[0; 6 * 33])], vec![], goaway(0, 11, "SETTINGS: too many setting entries")),
        ] {
            let (told, out) = served(&frames);
            assert_eq!(told, events, "{}", String::from_utf8_lossy(&reason));
            assert_eq!(out, reason, "{}", String::from_utf8_lossy(&reason));
        }
    }

    #[test]
    fn wrong_headers_reset_their_stream() {
        let with = |extra: &[(&str, &str)]| [literal(&REQUEST), literal(extra)].concat();
        let reset = |code| [ack(), frame(RST_STREAM, 0, 1, &[0, 0, 0, code])].concat();
        for extra in [("Foo", "x"), ("connection", "close"), ("te", "gzip"), (":path", "/"), ("content-length", "3")] {
            let (told, out) = served(&[frame(HEADERS, END_HEADERS | END_STREAM, 1, &with(&[extra]))]);
            assert_eq!((told, out), (vec![], reset(1)), "{extra:?}");
        }
        let many: Vec<(&str, &str)> = vec![("a", "b"); 130];
        assert_eq!(served(&[frame(HEADERS, END_HEADERS, 1, &with(&many))]), (vec![], reset(11)));
        // What cannot be a header is left out.
        for extra in [("f oo", "x"), ("foo", "x\x01"), ("foo", " x"), ("", "x")] {
            let (told, out) = served(&[frame(HEADERS, END_HEADERS, 1, &with(&[extra]))]);
            assert_eq!((told, out), (vec![Event::Headers], ack()), "{extra:?}");
        }
    }

    #[test]
    fn a_connection_begins_with_magic_and_settings() {
        let mut server = session(true);
        assert_eq!(received(&mut server, b"GET / HTTP/1.1\r\n\r\n"), [Event::Failed(BAD_CLIENT_MAGIC)]);
        let mut server = session(true);
        let bytes = [MAGIC, &frame(PING, 0, 0, b"12345678")].concat();
        assert_eq!(received(&mut server, &bytes), [Event::Error(PROTO)]);
        assert_eq!(sent(&mut server).0, goaway(0, 1, "SETTINGS expected"));
    }

    #[test]
    fn too_many_continuations_are_an_attack() {
        let mut frames = vec![frame(HEADERS, END_STREAM, 1, &literal(&REQUEST))];
        frames.extend((0..9).map(|_| frame(CONTINUATION, 0, 1, &[])));
        assert_eq!(served(&frames).0, [Event::Failed(TOO_MANY_CONTINUATIONS)]);
    }

    #[test]
    fn long_header_blocks_are_split() {
        let (mut client, mut server) = (session(false), session(true));
        client.submit_settings(Vec::new());
        let long = "~".repeat(40_000);
        let mut list = REQUEST.to_vec();
        list.push(("long", &long));
        client.request(fields(&list), true, false);
        let (bytes, _) = sent(&mut client);
        assert_eq!(received(&mut server, &bytes), [Event::Settings, Event::Headers, Event::End { stream: 1 }][..2]);
        assert_eq!(server.complete.as_ref().map(|block| block.text.len()), Some(40_000 + 4 + 39));
        // More than `maxSendHeaderBlockLength` is not sent.
        let long = "~".repeat(70_000);
        assert_eq!(client.request(fields(&[(":method", "GET"), ("long", &long)]), true, false), 3);
        let events = sent(&mut client).1;
        assert_eq!(
            events,
            [
                Event::NotSent { stream: 3, kind: HEADERS, code: 6 },
                Event::Closed { stream: 3, code: code::REFUSED_STREAM, reset: false },
            ]
        );
    }

    #[test]
    fn more_data_than_the_window_ends_the_connection() {
        let mut server = session(true);
        server.submit_settings(vec![(4, 18)]);
        let bytes = [MAGIC, &frame(SETTINGS, 0, 0, &[]), &frame(SETTINGS, ACK, 0, &[])].concat();
        received(&mut server, &bytes);
        received(&mut server, &frame(HEADERS, END_HEADERS, 1, &literal(&REQUEST)));
        sent(&mut server);
        server.set_reading(1, true);
        let events = received(&mut server, &[frame(DATA, 0, 1, &[0; 18]), frame(DATA, 0, 1, &[0; 40])].concat());
        assert!(matches!(events[..], [Event::Data { stream: 1, .. }]));
        assert_eq!(sent(&mut server).0, goaway(1, 3, ""));
    }

    #[test]
    fn pieces_are_nghttp2s() {
        let mut given = NO_OPTIONS;
        (given[4], given[14]) = (1, 1 << 4);
        let mut client = Session::new(false, Options::new(false, &given), Vec::new());
        client.pieces = Some(Vec::new());
        client.submit_settings(Vec::new());
        client.request(fields(&REQUEST), false, false);
        client.write(1, b"abc", true);
        client.end_writes(1);
        let length = sent(&mut client).0.len() as f64;
        let pieces = client.pieces.take().unwrap();
        // The magic, SETTINGS, HEADERS, and of DATA the head, the length of the padding, the data and the padding.
        assert_eq!(pieces, [24.0, 33.0, length - 16.0, length - 7.0, length - 6.0, length - 3.0, length]);
    }

    #[test]
    fn padding_aligns_frames() {
        let mut given = NO_OPTIONS;
        (given[4], given[14]) = (1, 1 << 4);
        let mut client = Session::new(false, Options::new(false, &given), Vec::new());
        client.request(fields(&REQUEST), false, false);
        client.write(1, b"abc", true);
        client.end_writes(1);
        let (bytes, _) = sent(&mut client);
        let data = &bytes[bytes.len() - 16..];
        assert_eq!(data, frame(DATA, END_STREAM | PADDED, 1, b"\x03abc\0\0\0"));
        let mut server = session(true);
        let events = received(&mut server, &[MAGIC, &frame(SETTINGS, 0, 0, &[]), &bytes[MAGIC.len()..]].concat());
        assert!(matches!(events[2], Event::Data { from, to, .. } if to - from == 3));
    }

    #[test]
    fn goaway_refuses_later_streams() {
        let mut client = session(false);
        client.submit_settings(Vec::new());
        client.request(fields(&REQUEST), true, false);
        client.request(fields(&REQUEST), true, false);
        sent(&mut client);
        let bytes = [frame(SETTINGS, 0, 0, &[]), goaway(1, 0, "")].concat();
        assert_eq!(
            received(&mut client, &bytes),
            [
                Event::Settings,
                Event::Goaway { code: 0, last: 1, data: Vec::new() },
                Event::Closed { stream: 3, code: code::REFUSED_STREAM, reset: false },
            ]
        );
        assert!(client.wants_read());
    }

    #[test]
    fn a_stream_that_is_over_is_not_reset() {
        let (_, mut server) = (session(false), session(true));
        server.submit_settings(Vec::new());
        let request = frame(HEADERS, END_HEADERS | END_STREAM, 1, &literal(&REQUEST));
        received(&mut server, &[MAGIC, &frame(SETTINGS, 0, 0, &[]), &request].concat());
        server.respond(1, fields(&[(":status", "200")]), true, false);
        sent(&mut server);
        server.submit_reset(1, code::NO_ERROR);
        assert_eq!(sent(&mut server).0, []);
    }

    #[test]
    fn the_window_stays_once_the_peer_sent_its_last() {
        let mut server = session(true);
        server.submit_settings(vec![(4, 18)]);
        received(&mut server, &[MAGIC, &frame(SETTINGS, 0, 0, &[]), &frame(SETTINGS, ACK, 0, &[])].concat());
        received(&mut server, &frame(HEADERS, END_HEADERS, 1, &literal(&REQUEST)));
        sent(&mut server);
        received(&mut server, &frame(DATA, 0, 1, &[0; 18]));
        server.set_reading(1, true);
        received(&mut server, &frame(DATA, END_STREAM, 1, &[0; 18]));
        assert_eq!(sent(&mut server).0, frame(WINDOW_UPDATE, 0, 1, &[0, 0, 0, 18]));
    }

    #[test]
    fn what_a_server_may_send() {
        let taken = |frames: &[u8]| {
            let mut client = session(false);
            client.submit_settings(Vec::new());
            client.request(fields(&REQUEST), true, false);
            sent(&mut client);
            let told = received(&mut client, &[&frame(SETTINGS, 0, 0, &[]), frames].concat());
            (told[1..].len(), sent(&mut client).0[HEAD..].to_vec())
        };
        let promise = |method| [&[0, 0, 0, 2][..], &literal(&[(":method", method)]), &literal(&REQUEST[1..])].concat();
        let reset = |stream| frame(RST_STREAM, 0, stream, &[0, 0, 0, 1]);
        assert_eq!(taken(&frame(PUSH_PROMISE, END_HEADERS, 1, &promise("GET"))), (1, vec![]));
        // It is wrong before all of the block is there.
        assert_eq!(taken(&frame(PUSH_PROMISE, 0, 1, &promise("CONNECT"))), (0, reset(2)));
        assert_eq!(taken(&frame(HEADERS, 0, 1, &literal(&[(":st tus", "200")]))), (0, reset(1)));
        // Only a request's host has to be one.
        assert_eq!(taken(&frame(HEADERS, END_HEADERS, 1, &literal(&[(":status", "200"), ("host", "a b")]))), (1, vec![]));
    }

    /// Node 26 with nghttp2 1.70 ends the same connections after as many frames.
    #[test]
    fn too_many_glitches_end_the_connection() {
        let open = frame(HEADERS, END_HEADERS, 1, &literal(&REQUEST));
        let over = frame(RST_STREAM, 0, 1, &[0, 0, 0, 8]);
        let calm = |last| goaway(last, 11, "");
        for (before, glitch, last) in [
            (vec![], frame(PRIORITY, 0, 1, &[0, 0, 0, 0, 9]), 0),
            (vec![], frame(0x42, 0, 0, b"abc"), 0),
            (vec![], frame(ALTSVC, 0, 0, b"0001"), 0),
            (vec![open.clone(), over.clone()], open.clone(), 1),
        ] {
            let mut frames = before;
            frames.extend(vec![glitch; GLITCHES.0 as usize]);
            let ends = |out: &[u8]| out.ends_with(&calm(last));
            assert!(!ends(&served(&frames).1), "{last}");
            // A token may come back in the meantime.
            frames.extend(vec![frames[frames.len() - 1].clone(); 20 * GLITCHES.1 as usize]);
            assert!(ends(&served(&frames).1), "{last}");
        }
        // What comes late for a stream that is over is none.
        let mut frames = vec![open, over];
        frames.extend(vec![frame(WINDOW_UPDATE, 0, 1, &[0, 0, 0, 1]); 2 * GLITCHES.0 as usize]);
        assert_eq!(served(&frames).1, ack());
    }

    /// The answers to a peer that reads nothing do not pile up.
    #[test]
    fn what_waits_for_the_peer_counts_as_memory() {
        let mut given = NO_OPTIONS;
        (given[8], given[14]) = (1, 1 << 8);
        let mut server = Session::new(true, Options::new(true, &given), Vec::new());
        received(&mut server, &[MAGIC, &frame(SETTINGS, 0, 0, &[])].concat());
        // More headers than a stream may have: it is reset, which is no error of the connection.
        let block = [literal(&REQUEST), vec![0x90; 130]].concat();
        let failed = (0..100_000).any(|at| {
            let mut bytes = frame(HEADERS, END_HEADERS, 0, &block);
            bytes[5..9].copy_from_slice(&(2 * at + 1u32).to_be_bytes());
            received(&mut server, &bytes) == [Event::Failed(CALLBACK_FAILURE)]
        });
        assert!(failed);
        assert!((server.urgent.len() + server.regular.len()) * size_of::<Frame>() <= 1_100_000);
    }

    /// Numbers that look random (xorshift).
    struct Random(u64);

    impl Random {
        fn below(&mut self, end: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 16) as usize % end
        }

        /// A frame that is right, or nearly so.
        fn frame(&mut self) -> Vec<u8> {
            const KINDS: [u8; 14] = [0, 0, 1, 1, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
            let kind = if self.below(30) == 0 { self.below(256) as u8 } else { KINDS[self.below(14)] };
            let (small, stream) = (self.below(4) as u8, [0, 1, 1, 2, 3, 5][self.below(6)]);
            let mut payload = match kind {
                HEADERS if self.below(3) == 0 => literal(&[(":status", ["200", "100", "x"][self.below(3)])]),
                HEADERS | CONTINUATION => literal(&REQUEST[self.below(2)..]),
                PUSH_PROMISE => [&[0, 0, 0, 2 * small][..], &literal(&REQUEST)].concat(),
                PRIORITY => vec![0, 0, 0, small, 9],
                RST_STREAM | WINDOW_UPDATE => vec![if self.below(9) == 0 { 0x7f } else { 0 }, 0, 0, small],
                SETTINGS => vec![0, 1 + self.below(8) as u8, 0, 0, [0, 0x40][self.below(2)], small],
                PING => vec![small; 8],
                GOAWAY => vec![0, 0, 0, small, 0, 0, 0, small],
                _ => vec![small; self.below(40)],
            };
            for _ in 0..self.below(12).saturating_sub(9) {
                let at = self.below(payload.len() + 1);
                match self.below(3) {
                    0 => payload.truncate(at),
                    1 => payload.insert(at, self.below(256) as u8),
                    _ if at < payload.len() => payload[at] = self.below(256) as u8,
                    _ => {}
                }
            }
            let flags = [0, END_STREAM, END_HEADERS, END_HEADERS, END_HEADERS | END_STREAM, self.below(256) as u8][self.below(6)];
            let mut bytes = frame(kind, flags, stream, &payload);
            if self.below(40) == 0 {
                let at = self.below(HEAD);
                bytes[at] = self.below(256) as u8;
            }
            bytes
        }
    }

    /// Takes `bytes` in pieces, as JavaScript would: what was told and sent. The memory that is counted has to be what is there.
    fn taken_in_pieces(server: bool, bytes: &[u8], mut cut: impl FnMut() -> usize) -> (Vec<Event>, Vec<u8>) {
        let mut session = session(server);
        session.submit_settings(vec![(4, 50)]);
        if !server {
            session.request(fields(&REQUEST), true, false);
            session.request(fields(&REQUEST), false, true);
        }
        let (mut out, _) = sent(&mut session);
        let (mut told, mut rest) = (Vec::new(), bytes);
        while !rest.is_empty() {
            let (piece, after) = rest.split_at(cut().clamp(1, rest.len()));
            rest = after;
            let mut at = 0;
            loop {
                let event = session.receive(piece, &mut at);
                match event {
                    Event::Done => break,
                    // Where the bytes are, and in how many pieces they come, is up to who sends them.
                    Event::Data { .. } => continue,
                    Event::Headers => {
                        let stream = session.complete.take().unwrap().stream;
                        session.set_reading(stream, true);
                        if session.is_server && session.streams.get(&stream).is_some_and(|it| !it.has_body && it.shut & WRITE == 0) {
                            session.respond(stream, fields(&[(":status", "200")]), true, false);
                        }
                    }
                    Event::Closed { stream, .. } => session.forget(stream),
                    _ => {}
                }
                let is_last = matches!(event, Event::Failed(_));
                told.push(event);
                if is_last {
                    rest = &[];
                    break;
                }
            }
            let held: usize = session.held.values().map(|held| STREAM_MEMORY + held.headers_length + held.available).sum();
            let block = session.block.as_ref().filter(|block| !block.ignored).map_or(0, |block| block.length);
            assert_eq!(session.memory, held + block);
            assert!(session.payload.capacity() <= 4 * DEFAULT_FRAME && session.received.is_empty());
        }
        out.extend(sent(&mut session).0);
        (told, out)
    }

    #[test]
    fn frames_at_random_do_no_harm() {
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        for round in 0..60_000 {
            let server = round % 2 == 0;
            let mut bytes = [if server { MAGIC } else { &[] }, &frame(SETTINGS, 0, 0, &[])].concat();
            for _ in 0..1 + random.below(12) {
                bytes.extend(random.frame());
            }
            let whole = taken_in_pieces(server, &bytes, || usize::MAX);
            let most = 1 + random.below(30);
            assert_eq!(taken_in_pieces(server, &bytes, || 1 + random.below(most)), whole, "{round}: {bytes:02x?}");
        }
    }
}
