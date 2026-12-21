//! HTTP/2 session for `node:http2` (`vela:node/http2`).
//!
//! Framing, flow control, and HPACK live here. The TypeScript module owns sockets and
//! the Node-shaped session and stream objects, and feeds bytes through these functions.
//! Connections sit in a `HashMap` (no `Arc`): each call locks, updates one session, and
//! returns the bytes to write plus a JSON list of events.

use crate::handles::Handles;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

use hpack::{Decoder, Encoder};
use vela_host::{Registry, Typed};
use vela_vm::{Cx, Throw, TypedArray};

const PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
const DEFAULT_WINDOW: i32 = 65_535;
const DEFAULT_MAX_FRAME: usize = 16_384;
const WINDOW_BUMP: u32 = 1_048_576;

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

const END_STREAM: u8 = 0x1;
const ACK: u8 = 0x1;
const END_HEADERS: u8 = 0x4;
const PADDED: u8 = 0x8;
const PRIORITY_FLAG: u8 = 0x20;

struct StreamState {
    send_window: i32,
    recv_window: i32,
}

struct PendingData {
    stream: u32,
    data: Vec<u8>,
    end: bool,
}

struct Conn {
    server: bool,
    decoder: Decoder<'static>,
    encoder: Encoder<'static>,
    next_stream: u32,
    buf: Vec<u8>,
    preface_done: bool,
    conn_send: i32,
    conn_recv: i32,
    peer_max_frame: usize,
    peer_initial_window: i32,
    local_initial_window: i32,
    streams: HashMap<u32, StreamState>,
    header_block: Option<(u32, Vec<u8>, bool)>,
    pending: VecDeque<PendingData>,
}

struct Outcome {
    write: Vec<u8>,
    events: Vec<String>,
    stream_id: Option<u32>,
    err: Option<String>,
}

impl Outcome {
    fn new() -> Self {
        Self { write: Vec::new(), events: Vec::new(), stream_id: None, err: None }
    }

    fn to_json(&self) -> String {
        let mut out = String::from("{\"w\":\"");
        out.push_str(&b64(&self.write));
        out.push_str("\",\"e\":[");
        for (i, event) in self.events.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(event);
        }
        out.push(']');
        if let Some(id) = self.stream_id {
            out.push_str(&format!(",\"id\":{id}"));
        }
        if let Some(err) = &self.err {
            out.push_str(",\"err\":");
            push_json_str(&mut out, err);
        }
        out.push('}');
        out
    }
}

impl Conn {
    fn new(server: bool) -> Self {
        Self {
            server,
            decoder: Decoder::new(),
            encoder: Encoder::new(),
            next_stream: if server { 2 } else { 1 },
            buf: Vec::new(),
            preface_done: !server,
            conn_send: DEFAULT_WINDOW,
            conn_recv: DEFAULT_WINDOW + WINDOW_BUMP as i32,
            peer_max_frame: DEFAULT_MAX_FRAME,
            peer_initial_window: DEFAULT_WINDOW,
            local_initial_window: DEFAULT_WINDOW,
            streams: HashMap::new(),
            header_block: None,
            pending: VecDeque::new(),
        }
    }

    fn preface(&mut self, settings: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        if !self.server {
            out.extend_from_slice(PREFACE);
        }
        out.extend_from_slice(&frame(SETTINGS, 0, 0, settings));
        out.extend_from_slice(&frame(WINDOW_UPDATE, 0, 0, &WINDOW_BUMP.to_be_bytes()));
        out
    }

    fn feed(&mut self, data: &[u8]) -> Outcome {
        self.buf.extend_from_slice(data);
        let mut out = Outcome::new();
        if self.server && !self.preface_done {
            if self.buf.len() < PREFACE.len() {
                return out;
            }
            if &self.buf[..PREFACE.len()] != PREFACE {
                out.err = Some("protocol error: missing HTTP/2 preface".to_string());
                self.buf.clear();
                return out;
            }
            self.buf.drain(..PREFACE.len());
            self.preface_done = true;
        }
        loop {
            let Some((_, ty, flags, id, payload)) = take_frame(&mut self.buf, 16_777_215) else {
                break;
            };
            if let Err(err) = self.on_frame(ty, flags, id, &payload, &mut out) {
                out.err = Some(err);
                break;
            }
        }
        let flushed = self.flush_pending();
        out.write.extend(flushed);
        out
    }

    fn on_frame(&mut self, ty: u8, flags: u8, id: u32, payload: &[u8], out: &mut Outcome) -> Result<(), String> {
        match ty {
            DATA => self.on_data(flags, id, payload, out),
            HEADERS => self.on_headers(flags, id, payload, false, out),
            CONTINUATION => self.on_headers(flags, id, payload, true, out),
            PRIORITY => Ok(()),
            RST_STREAM => {
                if payload.len() != 4 {
                    return Err("rst_stream length".to_string());
                }
                let code = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
                out.events.push(format!("{{\"t\":\"rst\",\"id\":{id},\"code\":{code}}}"));
                Ok(())
            }
            SETTINGS => self.on_settings(flags, payload, out),
            PUSH_PROMISE => self.on_push(flags, id, payload, out),
            PING => self.on_ping(flags, payload, out),
            GOAWAY => {
                if payload.len() < 8 {
                    return Err("goaway length".to_string());
                }
                let last = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) & 0x7fff_ffff;
                let code = u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]);
                out.events.push(format!("{{\"t\":\"goaway\",\"last\":{last},\"code\":{code}}}"));
                Ok(())
            }
            WINDOW_UPDATE => self.on_window(id, payload),
            _ => Ok(()),
        }
    }

    fn on_data(&mut self, flags: u8, id: u32, payload: &[u8], out: &mut Outcome) -> Result<(), String> {
        let body = unpad(flags, payload)?;
        let n = body.len() as i32;
        if n > 0 {
            if self.conn_recv < n {
                return Err("flow control".to_string());
            }
            self.conn_recv -= n;
            let fresh = self.fresh_stream();
            let stream = self.streams.entry(id).or_insert(fresh);
            if stream.recv_window < n {
                return Err("stream flow control".to_string());
            }
            stream.recv_window -= n;
            out.write.extend(frame(WINDOW_UPDATE, 0, 0, &(n as u32).to_be_bytes()));
            out.write.extend(frame(WINDOW_UPDATE, 0, id, &(n as u32).to_be_bytes()));
            self.conn_recv += n;
            if let Some(stream) = self.streams.get_mut(&id) {
                stream.recv_window += n;
            }
        }
        let end = flags & END_STREAM != 0;
        let mut event = format!("{{\"t\":\"data\",\"id\":{id},\"end\":{},\"d\":\"", if end { "true" } else { "false" });
        event.push_str(&b64(body));
        event.push_str("\"}");
        out.events.push(event);
        Ok(())
    }

    fn on_headers(&mut self, flags: u8, id: u32, payload: &[u8], continuation: bool, out: &mut Outcome) -> Result<(), String> {
        let owned = if continuation {
            payload.to_vec()
        } else {
            let mut bytes = unpad(flags, payload)?.to_vec();
            if flags & PRIORITY_FLAG != 0 {
                if bytes.len() < 5 {
                    return Err("priority block".to_string());
                }
                bytes.drain(..5);
            }
            bytes
        };
        let end_stream = if continuation {
            self.header_block.as_ref().is_some_and(|(_, _, end)| *end)
        } else {
            flags & END_STREAM != 0
        };
        let block = if flags & END_HEADERS != 0 && self.header_block.is_none() && !continuation {
            owned
        } else {
            let entry = self.header_block.get_or_insert_with(|| (id, Vec::new(), end_stream));
            if entry.0 != id {
                return Err("continuation stream".to_string());
            }
            entry.1.extend_from_slice(&owned);
            if flags & END_HEADERS == 0 {
                return Ok(());
            }
            match self.header_block.take() {
                Some((_, block, _)) => block,
                None => owned,
            }
        };
        let headers = self.decoder.decode(&block).map_err(|err| format!("hpack: {err:?}"))?;
        let fresh = self.fresh_stream();
        self.streams.entry(id).or_insert(fresh);
        let mut event = format!("{{\"t\":\"headers\",\"id\":{id},\"end\":{},\"h\":[", if end_stream { "true" } else { "false" });
        for (i, (name, value)) in headers.iter().enumerate() {
            if i > 0 {
                event.push(',');
            }
            event.push('[');
            push_json_str(&mut event, &String::from_utf8_lossy(name));
            event.push(',');
            push_json_str(&mut event, &String::from_utf8_lossy(value));
            event.push(']');
        }
        event.push_str("]}");
        out.events.push(event);
        Ok(())
    }

    fn on_settings(&mut self, flags: u8, payload: &[u8], out: &mut Outcome) -> Result<(), String> {
        if flags & ACK != 0 {
            if !payload.is_empty() {
                return Err("settings ack payload".to_string());
            }
            out.events.push("{\"t\":\"settings_ack\"}".to_string());
            return Ok(());
        }
        if payload.len() % 6 != 0 {
            return Err("settings length".to_string());
        }
        let mut i = 0;
        while i < payload.len() {
            let id = u16::from_be_bytes([payload[i], payload[i + 1]]);
            let value = u32::from_be_bytes([payload[i + 2], payload[i + 3], payload[i + 4], payload[i + 5]]);
            match id {
                4 => {
                    let new_window = value as i32;
                    let delta = new_window - self.peer_initial_window;
                    self.peer_initial_window = new_window;
                    for stream in self.streams.values_mut() {
                        stream.send_window += delta;
                    }
                }
                5 => {
                    if !(DEFAULT_MAX_FRAME as u32..=16_777_215).contains(&value) {
                        return Err("max frame size".to_string());
                    }
                    self.peer_max_frame = value as usize;
                }
                _ => {}
            }
            i += 6;
        }
        out.write.extend(frame(SETTINGS, ACK, 0, &[]));
        let mut event = String::from("{\"t\":\"settings\",\"d\":\"");
        event.push_str(&b64(payload));
        event.push_str("\"}");
        out.events.push(event);
        Ok(())
    }

    fn on_ping(&mut self, flags: u8, payload: &[u8], out: &mut Outcome) -> Result<(), String> {
        if payload.len() != 8 {
            return Err("ping length".to_string());
        }
        if flags & ACK != 0 {
            let mut event = String::from("{\"t\":\"ping_ack\",\"d\":\"");
            event.push_str(&b64(payload));
            event.push_str("\"}");
            out.events.push(event);
        } else {
            out.write.extend(frame(PING, ACK, 0, payload));
            let mut event = String::from("{\"t\":\"ping\",\"d\":\"");
            event.push_str(&b64(payload));
            event.push_str("\"}");
            out.events.push(event);
        }
        Ok(())
    }

    fn on_window(&mut self, id: u32, payload: &[u8]) -> Result<(), String> {
        if payload.len() != 4 {
            return Err("window update length".to_string());
        }
        let inc = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) & 0x7fff_ffff;
        if inc == 0 {
            return Err("window update 0".to_string());
        }
        if id == 0 {
            self.conn_send = self.conn_send.saturating_add(inc as i32);
        } else if let Some(stream) = self.streams.get_mut(&id) {
            stream.send_window = stream.send_window.saturating_add(inc as i32);
        }
        Ok(())
    }

    fn fresh_stream(&self) -> StreamState {
        StreamState { send_window: self.peer_initial_window, recv_window: self.local_initial_window }
    }

    fn on_push(&mut self, flags: u8, id: u32, payload: &[u8], out: &mut Outcome) -> Result<(), String> {
        let body = unpad(flags, payload)?;
        if body.len() < 4 {
            return Err("push_promise length".to_string());
        }
        let promised = u32::from_be_bytes([body[0], body[1], body[2], body[3]]) & 0x7fff_ffff;
        let block = &body[4..];
        let headers = self.decoder.decode(block).map_err(|err| format!("hpack: {err:?}"))?;
        let fresh = self.fresh_stream();
        self.streams.entry(promised).or_insert(fresh);
        let mut event = format!("{{\"t\":\"push\",\"id\":{promised},\"parent\":{id},\"h\":[");
        for (i, (name, value)) in headers.iter().enumerate() {
            if i > 0 {
                event.push(',');
            }
            event.push('[');
            push_json_str(&mut event, &String::from_utf8_lossy(name));
            event.push(',');
            push_json_str(&mut event, &String::from_utf8_lossy(value));
            event.push(']');
        }
        event.push_str("]}");
        out.events.push(event);
        Ok(())
    }

    fn push(&mut self, parent: u32, names: &[String], values: &[String]) -> Outcome {
        let mut out = Outcome::new();
        let id = self.next_stream;
        self.next_stream = self.next_stream.saturating_add(2);
        self.streams.insert(id, self.fresh_stream());
        out.stream_id = Some(id);
        match encode_block(&mut self.encoder, names, values) {
            Ok(block) => {
                let mut payload = Vec::with_capacity(4 + block.len());
                payload.extend_from_slice(&id.to_be_bytes());
                payload.extend_from_slice(&block);
                out.write.extend(frame(PUSH_PROMISE, END_HEADERS, parent, &payload));
            }
            Err(err) => out.err = Some(err),
        }
        out
    }

    fn request(&mut self, names: &[String], values: &[String], end: bool) -> Outcome {
        let mut out = Outcome::new();
        let id = self.next_stream;
        self.next_stream = self.next_stream.saturating_add(2);
        self.streams.insert(id, self.fresh_stream());
        out.stream_id = Some(id);
        match encode_block(&mut self.encoder, names, values) {
            Ok(block) => out.write.extend(headers_frame(id, &block, end, self.peer_max_frame)),
            Err(err) => out.err = Some(err),
        }
        out
    }

    fn respond(&mut self, id: u32, names: &[String], values: &[String], end: bool) -> Outcome {
        let mut out = Outcome::new();
        let fresh = self.fresh_stream();
        self.streams.entry(id).or_insert(fresh);
        match encode_block(&mut self.encoder, names, values) {
            Ok(block) => out.write.extend(headers_frame(id, &block, end, self.peer_max_frame)),
            Err(err) => out.err = Some(err),
        }
        out
    }

    fn data(&mut self, id: u32, bytes: &[u8], end: bool) -> Outcome {
        let fresh = self.fresh_stream();
        self.streams.entry(id).or_insert(fresh);
        self.pending.push_back(PendingData { stream: id, data: bytes.to_vec(), end });
        let mut out = Outcome::new();
        out.write = self.flush_pending();
        out
    }

    fn ping(&mut self, payload: &[u8]) -> Outcome {
        let mut out = Outcome::new();
        let mut body = [0u8; 8];
        let n = payload.len().min(8);
        body[..n].copy_from_slice(&payload[..n]);
        out.write.extend(frame(PING, 0, 0, &body));
        out
    }

    fn goaway(&mut self) -> Outcome {
        let mut payload = Vec::with_capacity(8);
        payload.extend_from_slice(&0u32.to_be_bytes());
        payload.extend_from_slice(&0u32.to_be_bytes());
        let mut out = Outcome::new();
        out.write.extend(frame(GOAWAY, 0, 0, &payload));
        out
    }

    fn stream_pending(&self, id: u32) -> bool {
        self.pending.iter().any(|item| item.stream == id)
    }

    fn rst(&mut self, id: u32, code: u32) -> Outcome {
        let mut out = Outcome::new();
        out.write.extend(frame(RST_STREAM, 0, id, &code.to_be_bytes()));
        out
    }

    fn flush_pending(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        while let Some(front) = self.pending.front() {
            let stream_window = self.streams.get(&front.stream).map(|s| s.send_window).unwrap_or(0);
            if front.data.is_empty() {
                let item = self.pending.pop_front().unwrap();
                if item.end {
                    out.extend(frame(DATA, END_STREAM, item.stream, &[]));
                }
                continue;
            }
            let n = front.data.len().min(stream_window.max(0) as usize).min(self.conn_send.max(0) as usize).min(self.peer_max_frame);
            if n == 0 {
                break;
            }
            let item = self.pending.pop_front().unwrap();
            let (chunk, rest) = item.data.split_at(n);
            let last = rest.is_empty() && item.end;
            let flags = if last { END_STREAM } else { 0 };
            out.extend(frame(DATA, flags, item.stream, chunk));
            self.conn_send -= n as i32;
            if let Some(stream) = self.streams.get_mut(&item.stream) {
                stream.send_window -= n as i32;
            }
            if !rest.is_empty() || (item.end && !last) {
                self.pending.push_front(PendingData { stream: item.stream, data: rest.to_vec(), end: item.end });
            }
        }
        out
    }
}

fn encode_block(encoder: &mut Encoder, names: &[String], values: &[String]) -> Result<Vec<u8>, String> {
    let pairs: Vec<(&[u8], &[u8])> = names.iter().zip(values.iter()).map(|(n, v)| (n.as_bytes(), v.as_bytes())).collect();
    Ok(encoder.encode(pairs))
}

fn headers_frame(stream: u32, block: &[u8], end_stream: bool, max_frame: usize) -> Vec<u8> {
    let max_frame = max_frame.max(1);
    if block.len() <= max_frame {
        let flags = END_HEADERS | if end_stream { END_STREAM } else { 0 };
        return frame(HEADERS, flags, stream, block);
    }
    let mut out = frame(HEADERS, if end_stream { END_STREAM } else { 0 }, stream, &block[..max_frame]);
    let mut offset = max_frame;
    while offset < block.len() {
        let end = (offset + max_frame).min(block.len());
        let flags = if end == block.len() { END_HEADERS } else { 0 };
        out.extend(frame(CONTINUATION, flags, stream, &block[offset..end]));
        offset = end;
    }
    out
}

fn frame(ty: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let len = payload.len() as u32;
    let mut out = Vec::with_capacity(9 + payload.len());
    out.push((len >> 16) as u8);
    out.push((len >> 8) as u8);
    out.push(len as u8);
    out.push(ty);
    out.push(flags);
    out.extend_from_slice(&(stream & 0x7fff_ffff).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn take_frame(buf: &mut Vec<u8>, max_len: usize) -> Option<(usize, u8, u8, u32, Vec<u8>)> {
    if buf.len() < 9 {
        return None;
    }
    let len = ((buf[0] as usize) << 16) | ((buf[1] as usize) << 8) | buf[2] as usize;
    if len > max_len {
        buf.clear();
        return None;
    }
    if buf.len() < 9 + len {
        return None;
    }
    let ty = buf[3];
    let flags = buf[4];
    let id = u32::from_be_bytes([buf[5], buf[6], buf[7], buf[8]]) & 0x7fff_ffff;
    let payload = buf[9..9 + len].to_vec();
    buf.drain(..9 + len);
    Some((len, ty, flags, id, payload))
}

fn unpad(flags: u8, payload: &[u8]) -> Result<&[u8], String> {
    if flags & PADDED == 0 {
        return Ok(payload);
    }
    if payload.is_empty() {
        return Err("padding".to_string());
    }
    let pad = payload[0] as usize;
    if payload.len() < 1 + pad {
        return Err("padding length".to_string());
    }
    Ok(&payload[1..payload.len() - pad])
}

fn b64(data: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        let n = ((data[i] as u32) << 16) | ((data[i + 1] as u32) << 8) | data[i + 2] as u32;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push(TABLE[(n & 63) as usize] as char);
        i += 3;
    }
    if i < data.len() {
        let b0 = data[i] as u32;
        let b1 = if i + 1 < data.len() { data[i + 1] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if i + 1 < data.len() {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
            out.push('=');
        } else {
            out.push('=');
            out.push('=');
        }
    }
    out
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

thread_local! {
    static CONNS: RefCell<Handles<Conn>> = const { RefCell::new(Handles::new()) };
}

fn with_conn(id: f64, f: impl FnOnce(&mut Conn) -> Outcome) -> String {
    let outcome = CONNS.with_borrow_mut(|conns| conns.get(id as u32).map(f));
    outcome.unwrap_or_else(|| Outcome { err: Some("invalid http2 session".to_string()), ..Outcome::new() }).to_json()
}

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/http2")
        .function("http2Open", |_: &mut Cx, server: bool| -> f64 {
            f64::from(CONNS.with_borrow_mut(|conns| conns.insert(Conn::new(server))))
        })
        .and_then(|m| {
            m.function("http2Preface", |cx: &mut Cx, id: f64, settings: TypedArray<u8>| -> Result<Typed<u8>, Throw> {
                let bytes = cx.slice(settings)?;
                Ok(Typed(
                    CONNS.with_borrow_mut(|conns| conns.get(id as u32).map(|conn| conn.preface(bytes))).unwrap_or_default(),
                ))
            })
        })
        .and_then(|m| {
            m.function("http2Feed", |cx: &mut Cx, id: f64, data: TypedArray<u8>| -> Result<String, Throw> {
                let bytes = cx.slice(data)?;
                Ok(with_conn(id, |conn| conn.feed(bytes)))
            })
        })
        .and_then(|m| {
            m.function("http2Request", |_: &mut Cx, id: f64, names: Vec<String>, values: Vec<String>, end: bool| -> String {
                with_conn(id, |conn| conn.request(&names, &values, end))
            })
        })
        .and_then(|m| {
            m.function("http2Push", |_: &mut Cx, id: f64, parent: f64, names: Vec<String>, values: Vec<String>| -> String {
                with_conn(id, |conn| conn.push(parent as u32, &names, &values))
            })
        })
        .and_then(|m| {
            m.function("http2Respond", |_: &mut Cx, id: f64, stream: f64, names: Vec<String>, values: Vec<String>, end: bool| -> String {
                with_conn(id, |conn| conn.respond(stream as u32, &names, &values, end))
            })
        })
        .and_then(|m| {
            m.function("http2Data", |cx: &mut Cx, id: f64, stream: f64, data: TypedArray<u8>, end: bool| -> Result<String, Throw> {
                let bytes = cx.slice(data)?;
                Ok(with_conn(id, |conn| conn.data(stream as u32, bytes, end)))
            })
        })
        .and_then(|m| {
            m.function("http2Ping", |cx: &mut Cx, id: f64, payload: TypedArray<u8>| -> Result<String, Throw> {
                let bytes = cx.slice(payload)?;
                Ok(with_conn(id, |conn| conn.ping(bytes)))
            })
        })
        .and_then(|m| {
            m.function("http2Goaway", |_: &mut Cx, id: f64| -> String {
                with_conn(id, |conn| conn.goaway())
            })
        })
        .and_then(|m| {
            m.function("http2Rst", |_: &mut Cx, id: f64, stream: f64, code: f64| -> String {
                with_conn(id, |conn| conn.rst(stream as u32, code as u32))
            })
        })
        .and_then(|m| {
            m.function("http2Pending", |_: &mut Cx, id: f64, stream: f64| -> bool {
                CONNS.with_borrow_mut(|conns| {
                    conns.get(id as u32).is_some_and(|conn| conn.stream_pending(stream as u32))
                })
            })
        })
        .and_then(|m| {
            m.function("http2Close", |_: &mut Cx, id: f64| {
                CONNS.with_borrow_mut(|conns| conns.remove(id as u32));
            })
        })
        .expect("vela:node/http2 installs");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_and_server_exchange_a_request() {
        let mut client = Conn::new(false);
        let mut server = Conn::new(true);
        let client_hello = client.preface(&[]);
        let server_hello = server.preface(&[]);
        let to_client = server.feed(&client_hello);
        assert!(to_client.err.is_none(), "{:?}", to_client.err);
        assert!(to_client.events.iter().any(|e| e.contains("settings")));
        let to_server = client.feed(&server_hello);
        assert!(to_server.err.is_none(), "{:?}", to_server.err);
        let _ = server.feed(&to_server.write);
        let _ = client.feed(&to_client.write);

        let names = [":method".to_string(), ":path".to_string(), ":scheme".to_string(), ":authority".to_string()];
        let values = ["GET".to_string(), "/".to_string(), "http".to_string(), "localhost".to_string()];
        let req = client.request(&names, &values, true);
        assert_eq!(req.stream_id, Some(1));
        let got = server.feed(&req.write);
        assert!(got.err.is_none(), "{:?}", got.err);
        assert!(got.events.iter().any(|e| e.contains("\":GET\"") || e.contains(":method")), "{:?}", got.events);

        let rn = [":status".to_string(), "content-type".to_string()];
        let rv = ["200".to_string(), "text/plain".to_string()];
        let resp = server.respond(1, &rn, &rv, false);
        let body = server.data(1, b"test", true);
        let mut bytes = resp.write;
        bytes.extend(body.write);
        let back = client.feed(&bytes);
        assert!(back.err.is_none(), "{:?}", back.err);
        let joined = back.events.join("\n");
        assert!(joined.contains("200"), "{joined}");
        assert!(joined.contains("text/plain"), "{joined}");
        assert!(joined.contains(&b64(b"test")), "{joined}");
    }
}
