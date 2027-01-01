//! The compression libraries of `node:zlib`, as streams: zlib (zlib-rs, which has zlib's
//! own interface), brotli and zstd at the versions Node 26 has, so their output is Node's.
//!
//! Every stream is given its input and output as slices for the length of one call and
//! keeps no pointer to them afterwards. The streams own their state, which no other thread
//! sees, so they can be sent to a pool thread for a call.

use std::ffi::{CStr, c_int};
use std::ptr;

/// What one call did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step<S> {
    pub status: S,
    pub read: usize,
    pub written: usize,
}

pub mod zlib {
    use super::{CStr, Step, c_int, ptr};
    use libz_rs_sys as z;

    pub const NO_FLUSH: i32 = z::Z_NO_FLUSH;
    pub const FINISH: i32 = z::Z_FINISH;
    pub const OK: i32 = z::Z_OK;
    pub const STREAM_END: i32 = z::Z_STREAM_END;
    pub const NEED_DICT: i32 = z::Z_NEED_DICT;
    pub const STREAM_ERROR: i32 = z::Z_STREAM_ERROR;
    pub const DATA_ERROR: i32 = z::Z_DATA_ERROR;
    pub const BUF_ERROR: i32 = z::Z_BUF_ERROR;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Direction {
        Deflate,
        Inflate,
    }

    /// A `z_stream`, boxed: zlib's state may point back at it.
    pub struct Stream {
        raw: Box<z::z_stream>,
        direction: Direction,
    }

    // SAFETY: the state behind the pointers is the stream's own (see the module's comment).
    unsafe impl Send for Stream {}

    impl Stream {
        /// `deflateInit2`; the error is zlib's status.
        pub fn deflate(level: i32, window_bits: i32, mem_level: i32, strategy: i32) -> Result<Self, i32> {
            let mut raw = Box::new(z::z_stream::default());
            // SAFETY: `raw` is a valid stream with the default allocator, the version and size are the library's.
            let status = unsafe {
                z::deflateInit2_(&mut *raw, level, z::Z_DEFLATED, window_bits, mem_level, strategy, z::zlibVersion(), size_of::<z::z_stream>() as c_int)
            };
            if status == z::Z_OK { Ok(Self { raw, direction: Direction::Deflate }) } else { Err(status) }
        }

        /// `inflateInit2`; the error is zlib's status.
        pub fn inflate(window_bits: i32) -> Result<Self, i32> {
            let mut raw = Box::new(z::z_stream::default());
            // SAFETY: as in `deflate`.
            let status = unsafe { z::inflateInit2_(&mut *raw, window_bits, z::zlibVersion(), size_of::<z::z_stream>() as c_int) };
            if status == z::Z_OK { Ok(Self { raw, direction: Direction::Inflate }) } else { Err(status) }
        }

        /// `deflate` or `inflate`, once. Slices longer than zlib can count are used in part.
        pub fn run(&mut self, input: &[u8], output: &mut [u8], flush: i32) -> Step<i32> {
            let given = input.len().min(u32::MAX as usize) as u32;
            let room = output.len().min(u32::MAX as usize) as u32;
            self.raw.next_in = input.as_ptr().cast_mut();
            self.raw.avail_in = given;
            self.raw.next_out = output.as_mut_ptr();
            self.raw.avail_out = room;
            // SAFETY: the stream is initialised, its two buffers are the slices (zlib only reads `next_in`),
            // which live through the call.
            let status = unsafe {
                match self.direction {
                    Direction::Deflate => z::deflate(&mut *self.raw, flush),
                    Direction::Inflate => z::inflate(&mut *self.raw, flush),
                }
            };
            let step = Step { status, read: (given - self.raw.avail_in) as usize, written: (room - self.raw.avail_out) as usize };
            self.let_go();
            step
        }

        /// Forgets the buffers of the last call.
        fn let_go(&mut self) {
            self.raw.next_in = ptr::null_mut();
            self.raw.avail_in = 0;
            self.raw.next_out = ptr::null_mut();
            self.raw.avail_out = 0;
        }

        /// `deflateReset` or `inflateReset`.
        pub fn reset(&mut self) -> i32 {
            // SAFETY: the stream is initialised.
            unsafe {
                match self.direction {
                    Direction::Deflate => z::deflateReset(&mut *self.raw),
                    Direction::Inflate => z::inflateReset(&mut *self.raw),
                }
            }
        }

        /// `deflateParams`, with no room for output: call it after a flush. Not for `inflate`.
        pub fn params(&mut self, level: i32, strategy: i32) -> i32 {
            if self.direction == Direction::Inflate {
                return z::Z_OK;
            }
            let mut nothing = [0u8; 1];
            self.raw.next_out = nothing.as_mut_ptr();
            // SAFETY: the stream is initialised; it may write 0 bytes to `nothing`, which lives through the call.
            let status = unsafe { z::deflateParams(&mut *self.raw, level, strategy) };
            self.let_go();
            status
        }

        /// `deflateSetDictionary` or `inflateSetDictionary`.
        pub fn set_dictionary(&mut self, dictionary: &[u8]) -> i32 {
            let Ok(length) = u32::try_from(dictionary.len()) else { return z::Z_STREAM_ERROR };
            // SAFETY: the stream is initialised; zlib copies the dictionary.
            unsafe {
                match self.direction {
                    Direction::Deflate => z::deflateSetDictionary(&mut *self.raw, dictionary.as_ptr(), length),
                    Direction::Inflate => z::inflateSetDictionary(&mut *self.raw, dictionary.as_ptr(), length),
                }
            }
        }

        /// zlib's words for the last error.
        pub fn message(&self) -> Option<&'static str> {
            if self.raw.msg.is_null() {
                return None;
            }
            // SAFETY: zlib's messages are constants that end in NUL.
            unsafe { CStr::from_ptr(self.raw.msg) }.to_str().ok()
        }
    }

    impl Drop for Stream {
        fn drop(&mut self) {
            // SAFETY: the stream is initialised, and not used again.
            unsafe {
                match self.direction {
                    Direction::Deflate => z::deflateEnd(&mut *self.raw),
                    Direction::Inflate => z::inflateEnd(&mut *self.raw),
                }
            };
        }
    }

    /// The CRC-32 of `bytes`, going on from `start`.
    pub fn crc32(start: u32, bytes: &[u8]) -> u32 {
        // SAFETY: the pointer and length are a slice's.
        unsafe { z::crc32_z(start.into(), bytes.as_ptr(), bytes.len()) as u32 }
    }
}

pub mod brotli {
    use super::{CStr, Step, ptr};
    use compu_brotli_sys as b;
    use std::ptr::NonNull;

    /// What `BROTLI_SHARED_DICTIONARY_RAW` is.
    const RAW: b::BrotliSharedDictionaryType = 0;
    const MAX_QUALITY: i32 = 11;

    pub struct Encoder {
        state: NonNull<b::BrotliEncoderState>,
        /// The prepared dictionary, and the bytes it points into.
        dictionary: Option<(NonNull<b::BrotliEncoderPreparedDictionary>, Box<[u8]>)>,
    }

    // SAFETY: the state is the encoder's own (see the module's comment).
    unsafe impl Send for Encoder {}

    impl Encoder {
        pub fn new() -> Option<Self> {
            // SAFETY: no allocator is given, so brotli uses malloc.
            let state = unsafe { b::BrotliEncoderCreateInstance(None, None, ptr::null_mut()) };
            Some(Self { state: NonNull::new(state)?, dictionary: None })
        }

        /// Whether brotli took it. Once, before the first `run`.
        pub fn set_dictionary(&mut self, bytes: Box<[u8]>) -> bool {
            if self.dictionary.is_some() {
                return false;
            }
            // SAFETY: `bytes` is kept beside what points into it, and dropped after it.
            unsafe {
                let prepared = b::BrotliEncoderPrepareDictionary(RAW, bytes.len(), bytes.as_ptr(), MAX_QUALITY, None, None, ptr::null_mut());
                let Some(prepared) = NonNull::new(prepared) else { return false };
                self.dictionary = Some((prepared, bytes));
                b::BrotliEncoderAttachPreparedDictionary(self.state.as_ptr(), prepared.as_ptr()) != 0
            }
        }

        pub fn set(&mut self, key: u32, value: u32) -> bool {
            // SAFETY: the state is live; brotli checks the key and the value.
            unsafe { b::BrotliEncoderSetParameter(self.state.as_ptr(), key as _, value) != 0 }
        }

        /// The status is false when it failed.
        pub fn run(&mut self, input: &[u8], output: &mut [u8], operation: u32) -> Step<bool> {
            let (mut given, mut room) = (input.len(), output.len());
            let (mut next_in, mut next_out) = (input.as_ptr(), output.as_mut_ptr());
            // SAFETY: the pointers and lengths are the slices', which live through the call.
            let done = unsafe {
                b::BrotliEncoderCompressStream(self.state.as_ptr(), operation as _, &mut given, &mut next_in, &mut room, &mut next_out, ptr::null_mut())
            };
            Step { status: done != 0, read: input.len() - given, written: output.len() - room }
        }
    }

    impl Drop for Encoder {
        fn drop(&mut self) {
            // SAFETY: both are live and not used again; the state goes before the dictionary it uses.
            unsafe {
                b::BrotliEncoderDestroyInstance(self.state.as_ptr());
                if let Some((prepared, _)) = &self.dictionary {
                    b::BrotliEncoderDestroyPreparedDictionary(prepared.as_ptr());
                }
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Decoded {
        /// The stream is complete.
        Done,
        NeedsInput,
        NeedsOutput,
        /// `BrotliDecoderErrorCode`.
        Failed(i32),
    }

    pub struct Decoder {
        state: NonNull<b::BrotliDecoderState>,
        /// What the state points into.
        dictionary: Option<Box<[u8]>>,
    }

    // SAFETY: the state is the decoder's own (see the module's comment).
    unsafe impl Send for Decoder {}

    impl Decoder {
        pub fn new() -> Option<Self> {
            // SAFETY: no allocator is given, so brotli uses malloc.
            let state = unsafe { b::BrotliDecoderCreateInstance(None, None, ptr::null_mut()) };
            Some(Self { state: NonNull::new(state)?, dictionary: None })
        }

        /// Whether brotli took it. Once, before the first `run`.
        pub fn set_dictionary(&mut self, bytes: Box<[u8]>) -> bool {
            if self.dictionary.is_some() {
                return false;
            }
            let bytes = self.dictionary.insert(bytes);
            // SAFETY: the bytes are kept as long as the state that points into them.
            unsafe { b::BrotliDecoderAttachDictionary(self.state.as_ptr(), RAW, bytes.len(), bytes.as_ptr()) != 0 }
        }

        pub fn set(&mut self, key: u32, value: u32) -> bool {
            // SAFETY: the state is live; brotli checks the key and the value.
            unsafe { b::BrotliDecoderSetParameter(self.state.as_ptr(), key as _, value) != 0 }
        }

        pub fn run(&mut self, input: &[u8], output: &mut [u8]) -> Step<Decoded> {
            let (mut given, mut room) = (input.len(), output.len());
            let (mut next_in, mut next_out) = (input.as_ptr(), output.as_mut_ptr());
            // SAFETY: the pointers and lengths are the slices', which live through the call.
            let status = unsafe {
                match b::BrotliDecoderDecompressStream(self.state.as_ptr(), &mut given, &mut next_in, &mut room, &mut next_out, ptr::null_mut()) {
                    1 => Decoded::Done,
                    2 => Decoded::NeedsInput,
                    3 => Decoded::NeedsOutput,
                    _ => Decoded::Failed(b::BrotliDecoderGetErrorCode(self.state.as_ptr())),
                }
            };
            Step { status, read: input.len() - given, written: output.len() - room }
        }
    }

    impl Drop for Decoder {
        fn drop(&mut self) {
            // SAFETY: the state is live and not used again.
            unsafe { b::BrotliDecoderDestroyInstance(self.state.as_ptr()) };
        }
    }

    /// The end of the error's name, as in `_ERROR_FORMAT_PADDING_1`.
    pub fn error_name(code: i32) -> &'static str {
        // SAFETY: brotli's names are constants that end in NUL.
        unsafe { CStr::from_ptr(b::BrotliDecoderErrorString(code as _)) }.to_str().unwrap_or("")
    }
}

pub mod zstd {
    use super::{CStr, Step, c_int};
    use std::ptr::NonNull;
    use zstd_sys as z;

    /// A `ZSTD_ErrorCode`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Error(pub i32);

    impl Error {
        pub const GENERIC: Self = Self(1);
        pub const STAGE_WRONG: Self = Self(60);
        pub const SRC_SIZE_WRONG: Self = Self(72);

        pub fn message(self) -> &'static str {
            macro_rules! codes {
                ($($name:ident)*) => { [$(z::ZSTD_ErrorCode::$name),*] };
            }
            let codes = codes! {
                ZSTD_error_GENERIC ZSTD_error_prefix_unknown ZSTD_error_version_unsupported ZSTD_error_frameParameter_unsupported
                ZSTD_error_frameParameter_windowTooLarge ZSTD_error_corruption_detected ZSTD_error_checksum_wrong
                ZSTD_error_literals_headerWrong ZSTD_error_dictionary_corrupted ZSTD_error_dictionary_wrong
                ZSTD_error_dictionaryCreation_failed ZSTD_error_parameter_unsupported ZSTD_error_parameter_combination_unsupported
                ZSTD_error_parameter_outOfBound ZSTD_error_tableLog_tooLarge ZSTD_error_maxSymbolValue_tooLarge
                ZSTD_error_maxSymbolValue_tooSmall ZSTD_error_stabilityCondition_notRespected ZSTD_error_stage_wrong
                ZSTD_error_init_missing ZSTD_error_memory_allocation ZSTD_error_workSpace_tooSmall ZSTD_error_dstSize_tooSmall
                ZSTD_error_srcSize_wrong ZSTD_error_dstBuffer_null ZSTD_error_noForwardProgress_destFull
                ZSTD_error_noForwardProgress_inputEmpty
            };
            let code = codes.into_iter().find(|code| *code as i32 == self.0).unwrap_or(z::ZSTD_ErrorCode::ZSTD_error_GENERIC);
            // SAFETY: zstd's messages are constants that end in NUL.
            unsafe { CStr::from_ptr(z::ZSTD_getErrorString(code)) }.to_str().unwrap_or("")
        }
    }

    fn check(result: usize) -> Result<usize, Error> {
        // SAFETY: both only look at the number.
        unsafe {
            if z::ZSTD_isError(result) == 0 { Ok(result) } else { Err(Error(z::ZSTD_getErrorCode(result) as i32)) }
        }
    }

    pub struct Encoder(NonNull<z::ZSTD_CCtx>);

    // SAFETY: the context is the encoder's own (see the module's comment).
    unsafe impl Send for Encoder {}

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum End {
        Continue,
        Flush,
        End,
    }

    impl Encoder {
        pub fn new() -> Option<Self> {
            // SAFETY: it takes nothing.
            NonNull::new(unsafe { z::ZSTD_createCCtx() }).map(Self)
        }

        /// A `ZSTD_cParameter` by its number.
        pub fn set(&mut self, key: i32, value: i32) -> Result<(), Error> {
            use z::ZSTD_cParameter::*;
            let keys = [
                ZSTD_c_compressionLevel, ZSTD_c_windowLog, ZSTD_c_hashLog, ZSTD_c_chainLog, ZSTD_c_searchLog, ZSTD_c_minMatch,
                ZSTD_c_targetLength, ZSTD_c_strategy, ZSTD_c_targetCBlockSize, ZSTD_c_enableLongDistanceMatching, ZSTD_c_ldmHashLog,
                ZSTD_c_ldmMinMatch, ZSTD_c_ldmBucketSizeLog, ZSTD_c_ldmHashRateLog, ZSTD_c_contentSizeFlag, ZSTD_c_checksumFlag,
                ZSTD_c_dictIDFlag, ZSTD_c_nbWorkers, ZSTD_c_jobSize, ZSTD_c_overlapLog,
            ];
            let key = keys.into_iter().find(|known| *known as i32 == key).ok_or(Error::GENERIC)?;
            // SAFETY: the context is live; zstd checks the value.
            check(unsafe { z::ZSTD_CCtx_setParameter(self.0.as_ptr(), key, value as c_int) }).map(drop)
        }

        pub fn set_dictionary(&mut self, bytes: &[u8]) -> Result<(), Error> {
            // SAFETY: the context is live; zstd copies the bytes.
            check(unsafe { z::ZSTD_CCtx_loadDictionary(self.0.as_ptr(), bytes.as_ptr().cast(), bytes.len()) }).map(drop)
        }

        /// How much input the next frame gets, when that is known.
        pub fn set_size(&mut self, size: Option<u64>) -> Result<(), Error> {
            // SAFETY: the context is live. zstd's word for "unknown" is u64::MAX (0 - 1).
            check(unsafe { z::ZSTD_CCtx_setPledgedSrcSize(self.0.as_ptr(), size.unwrap_or(u64::MAX)) }).map(drop)
        }

        /// Drops the frame that was begun.
        pub fn reset(&mut self) -> Result<(), Error> {
            // SAFETY: the context is live.
            check(unsafe { z::ZSTD_CCtx_reset(self.0.as_ptr(), z::ZSTD_ResetDirective::ZSTD_reset_session_only) }).map(drop)
        }

        /// The status is how much is still to be written, at least.
        pub fn run(&mut self, input: &[u8], output: &mut [u8], end: End) -> Step<Result<usize, Error>> {
            let mut from = z::ZSTD_inBuffer { src: input.as_ptr().cast(), size: input.len(), pos: 0 };
            let mut to = z::ZSTD_outBuffer { dst: output.as_mut_ptr().cast(), size: output.len(), pos: 0 };
            let end = match end {
                End::Continue => z::ZSTD_EndDirective::ZSTD_e_continue,
                End::Flush => z::ZSTD_EndDirective::ZSTD_e_flush,
                End::End => z::ZSTD_EndDirective::ZSTD_e_end,
            };
            // SAFETY: the buffers are the slices, which live through the call. (Worker threads copy their input.)
            let status = check(unsafe { z::ZSTD_compressStream2(self.0.as_ptr(), &mut to, &mut from, end) });
            Step { status, read: from.pos, written: to.pos }
        }
    }

    impl Drop for Encoder {
        fn drop(&mut self) {
            // SAFETY: the context is live and not used again.
            unsafe { z::ZSTD_freeCCtx(self.0.as_ptr()) };
        }
    }

    pub struct Decoder(NonNull<z::ZSTD_DCtx>);

    // SAFETY: the context is the decoder's own (see the module's comment).
    unsafe impl Send for Decoder {}

    impl Decoder {
        pub fn new() -> Option<Self> {
            // SAFETY: it takes nothing.
            NonNull::new(unsafe { z::ZSTD_createDCtx() }).map(Self)
        }

        /// A `ZSTD_dParameter` by its number.
        pub fn set(&mut self, key: i32, value: i32) -> Result<(), Error> {
            let window_log_max = z::ZSTD_dParameter::ZSTD_d_windowLogMax;
            if key != window_log_max as i32 {
                return Err(Error::GENERIC);
            }
            // SAFETY: the context is live; zstd checks the value.
            check(unsafe { z::ZSTD_DCtx_setParameter(self.0.as_ptr(), window_log_max, value as c_int) }).map(drop)
        }

        pub fn set_dictionary(&mut self, bytes: &[u8]) -> Result<(), Error> {
            // SAFETY: the context is live; zstd copies the bytes.
            check(unsafe { z::ZSTD_DCtx_loadDictionary(self.0.as_ptr(), bytes.as_ptr().cast(), bytes.len()) }).map(drop)
        }

        pub fn reset(&mut self) -> Result<(), Error> {
            // SAFETY: the context is live.
            check(unsafe { z::ZSTD_DCtx_reset(self.0.as_ptr(), z::ZSTD_ResetDirective::ZSTD_reset_session_only) }).map(drop)
        }

        /// The status is 0 at the end of a frame.
        pub fn run(&mut self, input: &[u8], output: &mut [u8]) -> Step<Result<usize, Error>> {
            let mut from = z::ZSTD_inBuffer { src: input.as_ptr().cast(), size: input.len(), pos: 0 };
            let mut to = z::ZSTD_outBuffer { dst: output.as_mut_ptr().cast(), size: output.len(), pos: 0 };
            // SAFETY: the buffers are the slices, which live through the call.
            let status = check(unsafe { z::ZSTD_decompressStream(self.0.as_ptr(), &mut to, &mut from) });
            Step { status, read: from.pos, written: to.pos }
        }
    }

    impl Drop for Decoder {
        fn drop(&mut self) {
            // SAFETY: the context is live and not used again.
            unsafe { z::ZSTD_freeDCtx(self.0.as_ptr()) };
        }
    }

    /// `bytes` as one frame. Level 9: a build script packs with it, whose zstd is not optimized.
    pub fn pack(bytes: &[u8]) -> Option<Vec<u8>> {
        // SAFETY: it only looks at the number.
        let mut out = vec![0; unsafe { z::ZSTD_compressBound(bytes.len()) }];
        let mut encoder = Encoder::new()?;
        encoder.set(z::ZSTD_cParameter::ZSTD_c_compressionLevel as i32, 9).ok()?;
        let step = encoder.run(bytes, &mut out, End::End);
        out.truncate(step.written);
        (step.status == Ok(0)).then_some(out)
    }

    /// What [pack] was given, `len` bytes.
    pub fn unpack(packed: &[u8], len: usize) -> Option<Vec<u8>> {
        let mut out = vec![0; len];
        let step = Decoder::new()?.run(packed, &mut out);
        (step.status == Ok(0) && step.written == len).then_some(out)
    }

    const _: () = assert!(z::ZSTD_CONTENTSIZE_UNKNOWN as i64 == -1);
}

#[cfg(test)]
mod tests {
    use super::{brotli, zlib, zstd};

    #[test]
    fn a_flushed_part_can_be_read_before_the_end() {
        let mut deflate = zlib::Stream::deflate(-1, -15, 8, 0).unwrap();
        let mut packed = [0; 200];
        let step = deflate.run(b"hello hello hello", &mut packed, 2);
        assert_eq!((step.status, step.read), (zlib::OK, 17));
        let mut inflate = zlib::Stream::inflate(-15).unwrap();
        let mut plain = [0; 100];
        let back = inflate.run(&packed[..step.written], &mut plain, zlib::NO_FLUSH);
        assert_eq!(&plain[..back.written], b"hello hello hello");
        assert_eq!(deflate.params(1, 0), zlib::OK);
    }

    #[test]
    fn zlib_says_what_is_wrong() {
        let mut inflate = zlib::Stream::inflate(15).unwrap();
        assert_eq!(inflate.run(b"abc", &mut [0; 10], zlib::FINISH).status, zlib::DATA_ERROR);
        assert_eq!(inflate.message(), Some("incorrect header check"));
        assert_eq!(zlib::crc32(0, b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn brotli_uses_its_dictionary() {
        let words: Box<[u8]> = (0..=255).collect();
        let pack = |dictionary: bool| {
            let mut encoder = brotli::Encoder::new().unwrap();
            assert!(!dictionary || encoder.set_dictionary(words.clone()));
            let mut packed = vec![0; 1000];
            let step = encoder.run(&words, &mut packed, 2);
            assert!(step.status);
            packed.truncate(step.written);
            packed
        };
        let packed = pack(true);
        assert!(packed.len() < pack(false).len() / 2);
        let mut decoder = brotli::Decoder::new().unwrap();
        assert!(decoder.set_dictionary(words.clone()));
        let mut plain = [0; 1000];
        let step = decoder.run(&packed, &mut plain);
        assert_eq!((step.status, &plain[..step.written]), (brotli::Decoded::Done, &words[..]));
    }

    #[test]
    fn zstd_ends_a_frame() {
        let mut encoder = zstd::Encoder::new().unwrap();
        encoder.set(100, 19).unwrap();
        assert!(encoder.set(5000, 1).is_err());
        let mut packed = [0; 200];
        let step = encoder.run(b"zstd zstd zstd", &mut packed, zstd::End::End);
        assert_eq!(step.status, Ok(0));
        let mut decoder = zstd::Decoder::new().unwrap();
        let mut plain = [0; 100];
        let back = decoder.run(&packed[..step.written], &mut plain);
        assert_eq!((back.status, &plain[..back.written]), (Ok(0), &b"zstd zstd zstd"[..]));
        assert_eq!(decoder.run(b"nonsense", &mut plain).status.unwrap_err().message(), "Unknown frame descriptor");
    }
}
