//! Host functions of `node:zlib` (`vela:node/zlib`): the contexts of Node's node_zlib.cc
//! over the streams of `vela_sys::compress`.
//!
//! A stream is a handle. For a write on the pool its engine is taken out, sent there, and
//! put back when the result is delivered; `internal/zlib.ts` starts no second one meanwhile.

use crate::handles::Handles;
use std::cell::RefCell;
use vela_host::{Registry, Resolver, Threads, Typed};
use vela_sys::compress::{brotli, zlib, zstd};
use vela_vm::{Cx, JsValue, Throw, TypedArray};

const DEFLATE: i32 = 1;
const INFLATE: i32 = 2;
const GZIP: i32 = 3;
const GUNZIP: i32 = 4;
const DEFLATERAW: i32 = 5;
const INFLATERAW: i32 = 6;
const UNZIP: i32 = 7;
const BROTLI_DECODE: i32 = 8;
const BROTLI_ENCODE: i32 = 9;
const ZSTD_COMPRESS: i32 = 10;

/// `BROTLI_OPERATION_FINISH`.
const BROTLI_FINISH: i32 = 2;

/// Node's `CompressionError`: message, errno, code.
type Failure = (String, f64, String);

fn failure(message: &str, errno: i32, code: &str) -> Failure {
    (message.into(), errno.into(), code.into())
}

/// `ZlibContext`.
struct Zlib {
    mode: i32,
    level: i32,
    window_bits: i32,
    mem_level: i32,
    strategy: i32,
    dictionary: Vec<u8>,
    rejects_garbage: bool,
    /// Made by the first use.
    stream: Option<zlib::Stream>,
    status: i32,
    /// Of gzip's magic number, for `UNZIP`.
    magic_read: u8,
    /// Whether the last member was ended, and else whether some of it was written.
    complete: bool,
    emitted: bool,
}

impl Zlib {
    fn deflates(&self) -> bool {
        matches!(self.mode, DEFLATE | GZIP | DEFLATERAW)
    }

    /// The stream, made if this is its first use; without one the status says why.
    fn open(&mut self) -> bool {
        if self.stream.is_some() {
            return true;
        }
        let bits = match self.mode {
            GZIP | GUNZIP => self.window_bits + 16,
            UNZIP => self.window_bits + 32,
            DEFLATERAW | INFLATERAW => -self.window_bits,
            _ => self.window_bits,
        };
        let stream = if self.deflates() {
            zlib::Stream::deflate(self.level, bits, self.mem_level, self.strategy)
        } else {
            zlib::Stream::inflate(bits)
        };
        match stream {
            Ok(stream) => {
                self.stream = Some(stream);
                self.status = zlib::OK;
                self.set_dictionary();
                true
            }
            Err(status) => {
                self.status = status;
                false
            }
        }
    }

    /// The others are given theirs when `inflate` asks for it.
    fn set_dictionary(&mut self) -> Option<Failure> {
        if self.dictionary.is_empty() || !matches!(self.mode, DEFLATE | DEFLATERAW | INFLATERAW) {
            return None;
        }
        self.status = self.stream.as_mut()?.set_dictionary(&self.dictionary);
        (self.status != zlib::OK).then(|| self.error("Failed to set dictionary"))
    }

    fn error(&self, message: &'static str) -> Failure {
        let message = self.stream.as_ref().and_then(zlib::Stream::message).unwrap_or(message);
        let code = match self.status {
            zlib::OK => "Z_OK",
            zlib::STREAM_END => "Z_STREAM_END",
            zlib::NEED_DICT => "Z_NEED_DICT",
            -1 => "Z_ERRNO",
            zlib::STREAM_ERROR => "Z_STREAM_ERROR",
            zlib::DATA_ERROR => "Z_DATA_ERROR",
            -4 => "Z_MEM_ERROR",
            zlib::BUF_ERROR => "Z_BUF_ERROR",
            -6 => "Z_VERSION_ERROR",
            _ => "Z_UNKNOWN_ERROR",
        };
        failure(message, self.status, code)
    }

    /// Looks for gzip's magic number, which may come in two parts.
    fn unzip(&mut self, input: &[u8]) {
        for byte in input.iter().take(2) {
            let expected = if self.magic_read == 0 { 0x1f } else { 0x8b };
            if *byte != expected {
                self.mode = INFLATE;
                return;
            }
            self.magic_read += 1;
            if self.magic_read == 2 {
                self.mode = GUNZIP;
                return;
            }
        }
    }

    /// Reads and writes some: how much.
    fn run(&mut self, input: &[u8], output: &mut [u8], flush: i32) -> (usize, usize) {
        if !self.open() {
            return (0, 0);
        }
        if self.mode == UNZIP {
            self.unzip(input);
        }
        let deflates = self.deflates();
        let Some(stream) = self.stream.as_mut() else { return (0, 0) };
        let step = stream.run(input, output, flush);
        self.status = step.status;
        let (mut read, mut written) = (step.read, step.written);
        if deflates {
            self.emitted |= written > 0;
            match self.status {
                zlib::STREAM_END => (self.complete, self.emitted) = (true, false),
                zlib::OK | zlib::BUF_ERROR => self.complete = false,
                _ => {}
            }
            return (read, written);
        }
        if self.mode != INFLATERAW && self.status == zlib::NEED_DICT && !self.dictionary.is_empty() {
            self.status = match stream.set_dictionary(&self.dictionary) {
                zlib::OK => {
                    let step = stream.run(&input[read..], &mut output[written..], flush);
                    read += step.read;
                    written += step.written;
                    step.status
                }
                // Not the input's fault, which has the same status.
                zlib::DATA_ERROR => zlib::NEED_DICT,
                status => status,
            };
        }
        // Another member may follow, or zeros as padding.
        while self.mode == GUNZIP && self.status == zlib::STREAM_END && !self.rejects_garbage && input.get(read).is_some_and(|byte| *byte != 0) {
            stream.reset();
            let step = stream.run(&input[read..], &mut output[written..], flush);
            read += step.read;
            written += step.written;
            self.status = step.status;
        }
        (read, written)
    }

    fn outcome(&self, room_left: bool, flush: i32) -> Option<Failure> {
        match self.status {
            zlib::OK | zlib::BUF_ERROR if room_left && flush == zlib::FINISH => Some(self.error("unexpected end of file")),
            zlib::OK | zlib::BUF_ERROR | zlib::STREAM_END => None,
            zlib::NEED_DICT if self.dictionary.is_empty() => Some(self.error("Missing dictionary")),
            zlib::NEED_DICT => Some(self.error("Bad dictionary")),
            _ => Some(self.error("Zlib error")),
        }
    }

    fn reset(&mut self) -> Option<Failure> {
        if self.mode == GZIP && !self.complete && self.emitted {
            return Some(failure(
                "Cannot reset a gzip stream with an incomplete member; end the stream or start a new gzip compressor",
                zlib::STREAM_ERROR,
                "ERR_ZLIB_INCOMPLETE_FRAME",
            ));
        }
        if !self.open() {
            return Some(self.error("Failed to init stream before reset"));
        }
        self.status = if self.mode == UNZIP { zlib::OK } else { self.stream.as_mut()?.reset() };
        if self.status != zlib::OK {
            return Some(self.error("Failed to reset stream"));
        }
        (self.complete, self.emitted) = (true, false);
        self.set_dictionary()
    }

    fn params(&mut self, level: i32, strategy: i32) -> Option<Failure> {
        if !self.open() {
            return Some(self.error("Failed to init stream before set parameters"));
        }
        self.status = if matches!(self.mode, DEFLATE | DEFLATERAW) { self.stream.as_mut()?.params(level, strategy) } else { zlib::OK };
        (!matches!(self.status, zlib::OK | zlib::BUF_ERROR)).then(|| self.error("Failed to set parameters"))
    }
}

fn no_instance(library: &str) -> Failure {
    failure(&format!("Could not initialize {library} instance"), -1, "ERR_ZLIB_INITIALIZATION_FAILED")
}

/// What a brotli stream is made of, to make it again on `reset`.
struct BrotliSetup {
    /// By key; `u32::MAX` is one that was not given.
    params: Vec<u32>,
    dictionary: Vec<u8>,
}

impl BrotliSetup {
    fn given(&self) -> impl Iterator<Item = (u32, u32)> {
        (0..).zip(self.params.iter().copied()).filter(|(_, value)| *value != u32::MAX)
    }

    fn apply(&self, set_dictionary: impl FnOnce(Box<[u8]>) -> bool, mut set: impl FnMut(u32, u32) -> bool) -> Result<(), Failure> {
        if !self.dictionary.is_empty() && !set_dictionary(self.dictionary.as_slice().into()) {
            return Err(failure("Failed to attach brotli dictionary", -1, "ERR_ZLIB_DICTIONARY_LOAD_FAILED"));
        }
        if self.given().all(|(key, value)| set(key, value)) {
            Ok(())
        } else {
            Err(failure("Setting parameter failed", -1, "ERR_BROTLI_PARAM_SET_FAILED"))
        }
    }

    fn encoder(&self) -> Result<brotli::Encoder, Failure> {
        let encoder = RefCell::new(brotli::Encoder::new().ok_or_else(|| no_instance("Brotli"))?);
        self.apply(|bytes| encoder.borrow_mut().set_dictionary(bytes), |key, value| encoder.borrow_mut().set(key, value))?;
        Ok(encoder.into_inner())
    }

    fn decoder(&self) -> Result<brotli::Decoder, Failure> {
        let decoder = RefCell::new(brotli::Decoder::new().ok_or_else(|| no_instance("Brotli"))?);
        self.apply(|bytes| decoder.borrow_mut().set_dictionary(bytes), |key, value| decoder.borrow_mut().set(key, value))?;
        Ok(decoder.into_inner())
    }
}

fn zstd_failure(error: zstd::Error) -> Failure {
    let code = match error.0 {
        10 => "ZSTD_error_prefix_unknown",
        12 => "ZSTD_error_version_unsupported",
        14 => "ZSTD_error_frameParameter_unsupported",
        16 => "ZSTD_error_frameParameter_windowTooLarge",
        20 => "ZSTD_error_corruption_detected",
        22 => "ZSTD_error_checksum_wrong",
        24 => "ZSTD_error_literals_headerWrong",
        30 => "ZSTD_error_dictionary_corrupted",
        32 => "ZSTD_error_dictionary_wrong",
        34 => "ZSTD_error_dictionaryCreation_failed",
        40 => "ZSTD_error_parameter_unsupported",
        41 => "ZSTD_error_parameter_combination_unsupported",
        42 => "ZSTD_error_parameter_outOfBound",
        44 => "ZSTD_error_tableLog_tooLarge",
        46 => "ZSTD_error_maxSymbolValue_tooLarge",
        48 => "ZSTD_error_maxSymbolValue_tooSmall",
        50 => "ZSTD_error_stabilityCondition_notRespected",
        60 => "ZSTD_error_stage_wrong",
        62 => "ZSTD_error_init_missing",
        64 => "ZSTD_error_memory_allocation",
        66 => "ZSTD_error_workSpace_tooSmall",
        70 => "ZSTD_error_dstSize_tooSmall",
        72 => "ZSTD_error_srcSize_wrong",
        74 => "ZSTD_error_dstBuffer_null",
        80 => "ZSTD_error_noForwardProgress_destFull",
        82 => "ZSTD_error_noForwardProgress_inputEmpty",
        _ => "ZSTD_error_GENERIC",
    };
    failure(error.message(), error.0, code)
}

const TRAILING_JUNK: &str = "ERR_TRAILING_JUNK_AFTER_STREAM_END";

fn trailing_junk(errno: i32) -> Failure {
    failure("Trailing junk found after the end of the compressed stream", errno, TRAILING_JUNK)
}

/// `ZstdCompressContext`.
struct ZstdEncoder {
    encoder: zstd::Encoder,
    /// How much input was announced, and how much of it came (until the frame ends).
    announced: Option<u64>,
    consumed: Option<u64>,
    complete: bool,
    emitted: bool,
    error: Option<Failure>,
}

impl ZstdEncoder {
    fn run(&mut self, input: &[u8], output: &mut [u8], flush: i32) -> (usize, usize) {
        let end = match flush {
            0 => zstd::End::Continue,
            1 => zstd::End::Flush,
            _ => zstd::End::End,
        };
        let step = self.encoder.run(input, output, end);
        if let Some(consumed) = &mut self.consumed {
            *consumed += step.read as u64;
        }
        self.emitted |= step.written > 0;
        self.complete = false;
        match step.status {
            Err(error) => self.error = Some(zstd_failure(error)),
            Ok(0) if end == zstd::End::End => {
                (self.complete, self.emitted) = (true, false);
                let consumed = self.consumed.take();
                if consumed.is_some() && consumed != self.announced {
                    self.error = Some(zstd_failure(zstd::Error::SRC_SIZE_WRONG));
                }
            }
            Ok(_) => {}
        }
        (step.read, step.written)
    }

    fn reset(&mut self) -> Option<Failure> {
        if !self.complete && self.emitted {
            return Some(failure(
                "Cannot reset a zstd stream with an incomplete frame; end the frame or discard the output produced so far",
                zstd::Error::STAGE_WRONG.0,
                "ERR_ZLIB_INCOMPLETE_FRAME",
            ));
        }
        if let Err(error) = self.encoder.reset().and_then(|()| self.encoder.set_size(self.announced)) {
            return Some(zstd_failure(error));
        }
        self.consumed = self.announced.map(|_| 0);
        (self.complete, self.emitted, self.error) = (true, false, None);
        None
    }
}

/// `ZstdDecompressContext`.
struct ZstdDecoder {
    decoder: zstd::Decoder,
    rejects_garbage: bool,
    frame: Frame,
    error: Option<Failure>,
}

/// Where in the input a `ZstdDecoder` is.
#[derive(Clone, Copy, Default)]
struct Frame {
    complete: bool,
    /// In what may be a frame after the first.
    after_first: bool,
    /// Of its magic number.
    magic_read: usize,
    /// What the magic number can still be: a frame, a skippable one.
    maybe: (bool, bool),
    /// What follows is not a frame, and nobody minds.
    ignores_rest: bool,
}

const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];
const SKIPPABLE_MAGIC: [u8; 4] = [0x50, 0x2a, 0x4d, 0x18];

impl ZstdDecoder {
    fn run(&mut self, input: &[u8], output: &mut [u8]) -> (usize, usize) {
        let (mut read, mut written) = (0, 0);
        let frame = &mut self.frame;
        // With no input this is about output that had no room, not about a new frame.
        if frame.ignores_rest || frame.complete && input.is_empty() {
            return (0, 0);
        }
        loop {
            if frame.complete {
                (frame.after_first, frame.magic_read, frame.maybe) = (true, 0, (true, true));
            }
            if frame.after_first && frame.magic_read < 4 {
                for byte in input[read..].iter().take(4 - frame.magic_read) {
                    let at = frame.magic_read;
                    let skippable = if at == 0 { byte & 0xf0 } else { *byte };
                    frame.maybe.0 &= *byte == ZSTD_MAGIC[at];
                    frame.maybe.1 &= skippable == SKIPPABLE_MAGIC[at];
                    frame.magic_read += 1;
                }
                if frame.maybe == (false, false) {
                    (frame.complete, frame.after_first) = (true, false);
                    if self.rejects_garbage {
                        self.error = Some(trailing_junk(zstd::Error::GENERIC.0));
                    } else {
                        frame.ignores_rest = true;
                    }
                    return (read, written);
                }
            }
            let step = self.decoder.run(&input[read..], &mut output[written..]);
            read += step.read;
            written += step.written;
            match step.status {
                Err(error) => {
                    frame.complete = false;
                    self.error = Some(zstd_failure(error));
                    return (read, written);
                }
                Ok(more) => {
                    frame.complete = more == 0;
                    frame.after_first &= more != 0;
                }
            }
            if !frame.complete || read == input.len() || written == output.len() {
                return (read, written);
            }
        }
    }

    fn outcome(&self, input_left: bool, room_left: bool, flush: i32) -> Option<Failure> {
        if self.error.is_some() {
            return self.error.clone();
        }
        if flush != 2 || self.frame.complete || input_left || !room_left {
            return None;
        }
        if self.frame.after_first && self.frame.magic_read < 4 {
            return self.rejects_garbage.then(|| trailing_junk(-1));
        }
        Some(failure("unexpected end of file", zlib::BUF_ERROR, "Z_BUF_ERROR"))
    }

    fn reset(&mut self) -> Option<Failure> {
        if let Err(error) = self.decoder.reset() {
            return Some(zstd_failure(error));
        }
        (self.frame, self.error) = (Frame::default(), None);
        None
    }
}

enum Context {
    Zlib(Zlib),
    BrotliEncoder(brotli::Encoder, BrotliSetup, bool),
    BrotliDecoder(brotli::Decoder, BrotliSetup, brotli::Decoded),
    ZstdEncoder(ZstdEncoder),
    ZstdDecoder(ZstdDecoder),
}

impl Context {
    fn run(&mut self, input: &[u8], output: &mut [u8], flush: i32) -> (usize, usize) {
        match self {
            Self::Zlib(zlib) => zlib.run(input, output, flush),
            Self::BrotliEncoder(encoder, _, ok) => {
                let step = encoder.run(input, output, flush as u32);
                *ok = step.status;
                (step.read, step.written)
            }
            Self::BrotliDecoder(decoder, _, last) => {
                let step = decoder.run(input, output);
                *last = step.status;
                (step.read, step.written)
            }
            Self::ZstdEncoder(encoder) => encoder.run(input, output, flush),
            Self::ZstdDecoder(decoder) => decoder.run(input, output),
        }
    }

    /// What was wrong with the last `run`.
    fn outcome(&self, input_left: bool, room_left: bool, flush: i32) -> Option<Failure> {
        match self {
            Self::Zlib(zlib) => zlib.outcome(room_left, flush),
            Self::BrotliEncoder(_, _, ok) => (!ok).then(|| failure("Compression failed", -1, "ERR_BROTLI_COMPRESSION_FAILED")),
            Self::BrotliDecoder(_, _, brotli::Decoded::Failed(code)) => {
                Some(failure("Decompression failed", *code, &format!("ERR_{}", brotli::error_name(*code))))
            }
            Self::BrotliDecoder(_, _, brotli::Decoded::NeedsInput) if flush == BROTLI_FINISH => {
                Some(failure("unexpected end of file", zlib::BUF_ERROR, "Z_BUF_ERROR"))
            }
            Self::BrotliDecoder(..) => None,
            Self::ZstdEncoder(encoder) => encoder.error.clone(),
            Self::ZstdDecoder(decoder) => decoder.outcome(input_left, room_left, flush),
        }
    }

    fn reset(&mut self) -> Option<Failure> {
        match self {
            Self::Zlib(zlib) => zlib.reset(),
            Self::BrotliEncoder(encoder, setup, _) => setup.encoder().map(|new| *encoder = new).err(),
            Self::BrotliDecoder(decoder, setup, _) => setup.decoder().map(|new| *decoder = new).err(),
            Self::ZstdEncoder(encoder) => encoder.reset(),
            Self::ZstdDecoder(decoder) => decoder.reset(),
        }
    }
}

struct Engine {
    context: Context,
    /// The input of the write that is going on, and how much of it was read.
    input: Vec<u8>,
    read: usize,
    /// Room for a synchronous write.
    output: Vec<u8>,
}

/// Input that was not read, output, error.
type Written = (f64, Typed<u8>, Option<Failure>);

impl Engine {
    fn write(&mut self, flush: i32, room: usize) -> Written {
        let mut output = vec![0; room];
        let (read, written) = self.context.run(&self.input[self.read..], &mut output, flush);
        self.read += read;
        let left = self.input.len() - self.read;
        let failure = self.context.outcome(left > 0, written < room, flush);
        if left == 0 {
            (self.input, self.read) = (Vec::new(), 0);
        }
        output.truncate(written);
        if written < room / 2 {
            output.shrink_to_fit();
        }
        (left as f64, Typed(output), failure)
    }
}

/// Input up to this long is worked on at once: less than a trip to the pool costs. Not to
/// compress with brotli or zstd, which may think long about little.
const SMALL: usize = 1024;

impl Engine {
    fn is_quick(&self) -> bool {
        self.input.len() - self.read <= SMALL && !matches!(self.context, Context::BrotliEncoder(..) | Context::ZstdEncoder(_))
    }
}

/// All of `input` at once. The output stops one byte past `limit`.
fn write_all(context: &mut Context, input: &[u8], flush: i32, limit: usize) -> Written {
    let mut output = Vec::new();
    let (mut read, mut written) = (0, 0);
    let mut room = input.len().clamp(1 << 10, 1 << 20);
    loop {
        room = room.min(limit.saturating_add(1) - written);
        output.resize(written + room, 0);
        let step = context.run(&input[read..], &mut output[written..], flush);
        read += step.0;
        written += step.1;
        let room_left = step.1 < room;
        let failure = context.outcome(read < input.len(), room_left, flush);
        if room_left || failure.is_some() || written > limit {
            output.truncate(written);
            output.shrink_to_fit();
            return ((input.len() - read) as f64, Typed(output), failure);
        }
        room = written.min(1 << 26);
    }
}

/// Closes a stream that nobody closed: its object carries this, which is dropped with it.
struct Owner(u32);

impl Drop for Owner {
    fn drop(&mut self) {
        // The table is gone when the thread ends.
        let _ = ENGINES.try_with(|engines| engines.borrow_mut().remove(self.0));
    }
}

/// `length` of `bytes` from `offset`, or Node's error.
fn part(bytes: &[u8], offset: f64, length: f64) -> Option<&[u8]> {
    bytes.get(offset as usize..)?.get(..length as usize)
}

thread_local! {
    static ENGINES: RefCell<Handles<Engine>> = const { RefCell::new(Handles::new()) };
}

fn keep(context: Context) -> f64 {
    ENGINES.with_borrow_mut(|engines| engines.insert(Engine { context, input: Vec::new(), read: 0, output: Vec::new() })).into()
}

/// What `f` does with engine `id`; `None` when it is closed.
fn with_engine<R>(id: f64, f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
    ENGINES.with_borrow_mut(|engines| engines.get(id as u32).map(f))
}

/// A brotli or zstd stream: `params` by key, where `u32::MAX` is one that was not given.
fn open(mode: i32, params: Vec<u32>, size: Option<f64>, dictionary: Vec<u8>, rejects_garbage: bool) -> Result<Context, Failure> {
    if mode == BROTLI_ENCODE || mode == BROTLI_DECODE {
        let setup = BrotliSetup { params, dictionary };
        return Ok(if mode == BROTLI_ENCODE {
            Context::BrotliEncoder(setup.encoder()?, setup, true)
        } else {
            Context::BrotliDecoder(setup.decoder()?, setup, brotli::Decoded::Done)
        });
    }
    let bad_dictionary = |_| failure("Failed to load zstd dictionary", -1, "ERR_ZLIB_DICTIONARY_LOAD_FAILED");
    let bad_param = |_| failure("Setting parameter failed", -1, "ERR_ZSTD_PARAM_SET_FAILED");
    let given = (0..).zip(params).filter(|(_, value)| *value != u32::MAX);
    if mode == ZSTD_COMPRESS {
        let mut encoder = zstd::Encoder::new().ok_or_else(|| no_instance("zstd"))?;
        if !dictionary.is_empty() {
            encoder.set_dictionary(&dictionary).map_err(bad_dictionary)?;
        }
        let announced = size.map(|size| size as u64);
        encoder.set_size(announced).map_err(|_| failure("Could not set pledged src size", -1, "ERR_ZLIB_INITIALIZATION_FAILED"))?;
        for (key, value) in given {
            encoder.set(key, value as i32).map_err(bad_param)?;
        }
        let consumed = announced.map(|_| 0);
        return Ok(Context::ZstdEncoder(ZstdEncoder { encoder, announced, consumed, complete: true, emitted: false, error: None }));
    }
    let mut decoder = zstd::Decoder::new().ok_or_else(|| no_instance("zstd"))?;
    if !dictionary.is_empty() {
        decoder.set_dictionary(&dictionary).map_err(bad_dictionary)?;
    }
    for (key, value) in given {
        decoder.set(key, value as i32).map_err(bad_param)?;
    }
    Ok(Context::ZstdDecoder(ZstdDecoder { decoder, rejects_garbage, frame: Frame::default(), error: None }))
}

fn install_streams(registry: &mut Registry) -> Result<(), vela_host::RegistrationError> {
    registry
        .module("vela:node/zlib")
        .function(
            "openZlib",
            |mode: f64, window_bits: f64, level: f64, mem_level: f64, strategy: f64, dictionary: Option<Typed<u8>>, rejects_garbage: bool| {
                keep(Context::Zlib(Zlib {
                    mode: mode as i32,
                    level: level as i32,
                    window_bits: window_bits as i32,
                    mem_level: mem_level as i32,
                    strategy: strategy as i32,
                    dictionary: dictionary.map(|bytes| bytes.0).unwrap_or_default(),
                    rejects_garbage,
                    stream: None,
                    status: zlib::OK,
                    magic_read: 0,
                    complete: true,
                    emitted: false,
                }))
            },
        )?
        .function(
            "open",
            |cx: &mut Cx, mode: f64, params: TypedArray<u32>, size: Option<f64>, dictionary: Option<Typed<u8>>, rejects_garbage: bool| -> Result<(f64, Option<Failure>), Throw> {
                let params = cx.slice(params)?.to_vec();
                let dictionary = dictionary.map(|bytes| bytes.0).unwrap_or_default();
                Ok(match open(mode as i32, params, size, dictionary, rejects_garbage) {
                    Ok(context) => (keep(context), None),
                    Err(failure) => (0.0, Some(failure)),
                })
            },
        )?
        .function("params", |id: f64, level: f64, strategy: f64| -> Option<Failure> {
            with_engine(id, |engine| match &mut engine.context {
                Context::Zlib(zlib) => zlib.params(level as i32, strategy as i32),
                _ => None,
            })?
        })?
        .function("reset", |id: f64| -> Option<Failure> { with_engine(id, |engine| engine.context.reset())? })?
        .function("close", |id: f64| {
            ENGINES.with_borrow_mut(|engines| engines.remove(id as u32));
        })?
        .function("closeWith", |cx: &mut Cx, id: f64, object: JsValue| -> Result<(), Throw> { cx.attach(object, Owner(id as u32)) })?
        .function(
            "writeAll",
            |cx: &mut Cx, id: f64, flush: f64, input: TypedArray<u8>, limit: f64| -> Result<Written, Throw> {
                let input = cx.slice(input)?;
                with_engine(id, |engine| write_all(&mut engine.context, input, flush as i32, limit as usize))
                    .ok_or_else(|| Throw::error("zlib binding closed"))
            },
        )?
        .function(
            "writeSync",
            |cx: &mut Cx,
             id: f64,
             flush: f64,
             input: TypedArray<u8>,
             in_offset: f64,
             in_length: f64,
             output: TypedArray<u8>,
             out_offset: f64,
             state: TypedArray<u32>|
             -> Result<Option<Failure>, Throw> {
                let out_of_bounds = |which| Throw::range_error(format!("{which} buffer is out of bounds"));
                let input = part(cx.slice(input)?, in_offset, in_length).ok_or_else(|| out_of_bounds("input"))?;
                let Some(&room) = cx.slice(state)?.first() else { return Err(out_of_bounds("state")) };
                part(cx.slice(output)?, out_offset, room.into()).ok_or_else(|| out_of_bounds("output"))?;
                let (room, flush) = (room as usize, flush as i32);
                // Beside JavaScript's buffer: the input is borrowed from the same heap.
                let ran = with_engine(id, |engine| {
                    let mut written = std::mem::take(&mut engine.output);
                    if written.len() < room {
                        written.resize(room, 0);
                    }
                    let (read, wrote) = engine.context.run(input, &mut written[..room], flush);
                    let left = input.len() - read;
                    (written, wrote, left, engine.context.outcome(left > 0, wrote < room, flush))
                });
                let Some((written, wrote, left, failure)) = ran else {
                    return Err(Throw::error("zlib binding closed"));
                };
                cx.slice_mut(output)?[out_offset as usize..][..wrote].copy_from_slice(&written[..wrote]);
                if let [room_left, input_left, ..] = cx.slice_mut(state)? {
                    (*room_left, *input_left) = ((room - wrote) as u32, left as u32);
                }
                with_engine(id, |engine| engine.output = written);
                Ok(failure)
            },
        )?
        // Without input it goes on with what is left of the last.
        .async_function(
            "write",
            |id: f64, flush: f64, input: Option<Typed<u8>>, room: f64, resolver: Resolver<Written>| {
                let id = id as u32;
                let Some(mut engine) = ENGINES.with_borrow_mut(|engines| engines.take(id)) else {
                    return resolver.reject("zlib binding closed");
                };
                if let Some(input) = input {
                    (engine.input, engine.read) = (input.0, 0);
                }
                if engine.is_quick() {
                    let written = engine.write(flush as i32, room as usize);
                    ENGINES.with_borrow_mut(|engines| engines.put(id, engine));
                    return resolver.resolve(written);
                }
                resolver.spawn_blocking_map(
                    Threads::Few,
                    move || {
                        let written = engine.write(flush as i32, room as usize);
                        (engine, written)
                    },
                    move |(engine, written)| {
                        ENGINES.with_borrow_mut(|engines| engines.put(id, engine));
                        written
                    },
                );
            },
        )?
        .function("crc32", |cx: &mut Cx, data: TypedArray<u8>, initial: f64| -> Result<f64, Throw> {
            Ok(zlib::crc32(initial as u32, cx.slice(data)?).into())
        })?;
    Ok(())
}

pub(crate) fn install(registry: &mut Registry) {
    install_streams(registry).expect("vela:node/zlib installs");
}
