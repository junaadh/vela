//! Host functions backing `node:zlib` (`vela:node/zlib`).
//!
//! Pure safe Rust over `flate2` (`miniz_oxide` backend), `brotli`, and `ruzstd`.

use brotli::{CompressorWriter, Decompressor as BrotliDecompressor};
use flate2::read::{DeflateDecoder, MultiGzDecoder, ZlibDecoder};
use flate2::write::{DeflateEncoder, GzEncoder, ZlibEncoder};
use flate2::{Compression, Crc};
use ruzstd::decoding::StreamingDecoder as ZstdDecoder;
use ruzstd::encoding::{CompressionLevel as ZstdLevel, compress_to_vec as zstd_compress_to_vec};
use std::io::{Read, Write};
use vela_host::{Registry, Resolver};
use vela_vm::Cx;

const MODE_DEFLATE: i32 = 1;
const MODE_INFLATE: i32 = 2;
const MODE_GZIP: i32 = 3;
const MODE_GUNZIP: i32 = 4;
const MODE_DEFLATERAW: i32 = 5;
const MODE_INFLATERAW: i32 = 6;
const MODE_UNZIP: i32 = 7;
const MODE_BROTLI_ENCODE: i32 = 8;
const MODE_BROTLI_DECODE: i32 = 9;
const MODE_ZSTD_COMPRESS: i32 = 10;
const MODE_ZSTD_DECOMPRESS: i32 = 11;

const Z_DATA_ERROR: f64 = -3.0;
const Z_BUF_ERROR: f64 = -5.0;
const Z_BUF_TOO_LARGE: f64 = -7.0;

/// Hard safety cap on a single decompression output buffer (32 MiB) so zip/brotli
/// bombs (e.g. `test-zlib-brotli-16GB.js`) abort immediately instead of exhausting RAM.
const HARD_MAX_OUTPUT: usize = 32 * 1024 * 1024;

enum BoundedError {
    TooLarge,
    Io(std::io::Error),
}

fn effective_limit(max_output: f64) -> usize {
    if !max_output.is_finite() || max_output < 0.0 {
        return HARD_MAX_OUTPUT;
    }
    if max_output >= HARD_MAX_OUTPUT as f64 {
        HARD_MAX_OUTPUT
    } else {
        max_output as usize
    }
}

fn read_to_end_bounded<R: Read>(reader: &mut R, limit: usize) -> Result<Vec<u8>, BoundedError> {
    let mut out = Vec::new();
    let mut buf = [0u8; 16384];
    loop {
        let n = reader.read(&mut buf).map_err(BoundedError::Io)?;
        if n == 0 {
            return Ok(out);
        }
        if out.len().saturating_add(n) > limit {
            return Err(BoundedError::TooLarge);
        }
        out.extend_from_slice(&buf[..n]);
    }
}

fn to_compression(level: f64) -> Compression {
    let l = level as i32;
    if l < 0 {
        Compression::default()
    } else {
        Compression::new((l as u32).min(9))
    }
}

fn to_brotli_quality(level: f64) -> u32 {
    let l = level as i32;
    if l < 0 { 11 } else { (l as u32).min(11) }
}

fn to_zstd_level(_level: f64) -> ZstdLevel {
    ZstdLevel::Fastest
}

fn decompress_zstd_all(mut input: &[u8], limit: usize) -> Result<Vec<u8>, BoundedError> {
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut buf = [0u8; 16384];
    while !input.is_empty() {
        let mut cursor = std::io::Cursor::new(input);
        let mut dec = ZstdDecoder::new(&mut cursor)
            .map_err(|e| BoundedError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string())))?;
        loop {
            let n = dec.read(&mut buf).map_err(BoundedError::Io)?;
            if n == 0 {
                break;
            }
            if out.len().saturating_add(n) > limit {
                return Err(BoundedError::TooLarge);
            }
            out.extend_from_slice(&buf[..n]);
        }
        let consumed = cursor.position() as usize;
        if consumed == 0 {
            break;
        }
        input = &input[consumed..];
    }
    Ok(out)
}

fn run_zlib(mode: i32, input: &[u8], level: f64, max_output: f64) -> (f64, String, Vec<f64>) {
    let limit = effective_limit(max_output);
    let result: Result<Vec<u8>, BoundedError> = match mode {
        MODE_DEFLATE => {
            let mut enc = ZlibEncoder::new(Vec::new(), to_compression(level));
            enc.write_all(input).and_then(|()| enc.finish()).map_err(BoundedError::Io)
        }
        MODE_INFLATE => {
            let mut dec = ZlibDecoder::new(input);
            read_to_end_bounded(&mut dec, limit)
        }
        MODE_GZIP => {
            let mut enc = GzEncoder::new(Vec::new(), to_compression(level));
            enc.write_all(input).and_then(|()| enc.finish()).map_err(BoundedError::Io)
        }
        MODE_GUNZIP => {
            let mut dec = MultiGzDecoder::new(input);
            read_to_end_bounded(&mut dec, limit)
        }
        MODE_DEFLATERAW => {
            let mut enc = DeflateEncoder::new(Vec::new(), to_compression(level));
            enc.write_all(input).and_then(|()| enc.finish()).map_err(BoundedError::Io)
        }
        MODE_INFLATERAW => {
            let mut dec = DeflateDecoder::new(input);
            read_to_end_bounded(&mut dec, limit)
        }
        MODE_UNZIP => {
            if input.len() >= 2 && input[0] == 0x1f && input[1] == 0x8b {
                let mut dec = MultiGzDecoder::new(input);
                read_to_end_bounded(&mut dec, limit)
            } else {
                let mut dec = ZlibDecoder::new(input);
                read_to_end_bounded(&mut dec, limit)
            }
        }
        MODE_BROTLI_ENCODE => {
            let mut out = Vec::new();
            let res = {
                let mut enc = CompressorWriter::new(&mut out, 4096, to_brotli_quality(level), 22);
                enc.write_all(input)
            };
            res.map(|()| out).map_err(BoundedError::Io)
        }
        MODE_BROTLI_DECODE => {
            let mut dec = BrotliDecompressor::new(input, 4096);
            read_to_end_bounded(&mut dec, limit)
        }
        MODE_ZSTD_COMPRESS => Ok(zstd_compress_to_vec(input, to_zstd_level(level))),
        MODE_ZSTD_DECOMPRESS => decompress_zstd_all(input, limit),
        _ => return (Z_DATA_ERROR, "invalid zlib mode".into(), Vec::new()),
    };

    match result {
        Ok(bytes) => {
            if bytes.len() > limit {
                return (Z_BUF_TOO_LARGE, "output exceeds maxOutputLength".into(), Vec::new());
            }
            (0.0, String::new(), bytes.into_iter().map(f64::from).collect())
        }
        Err(BoundedError::TooLarge) => (Z_BUF_TOO_LARGE, "output exceeds maxOutputLength".into(), Vec::new()),
        Err(BoundedError::Io(err)) => {
            let code = if err.kind() == std::io::ErrorKind::UnexpectedEof {
                Z_BUF_ERROR
            } else {
                Z_DATA_ERROR
            };
            (code, err.to_string(), Vec::new())
        }
    }
}

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/zlib")
        .function(
            "process",
            |_: &mut Cx, mode: f64, data: Vec<f64>, level: f64, max_output: f64| -> (f64, String, Vec<f64>) {
                let bytes: Vec<u8> = data.into_iter().map(|b| (b as u32 & 0xff) as u8).collect();
                run_zlib(mode as i32, &bytes, level, max_output)
            },
        )
        .and_then(|module| {
            module.async_function(
                "processAsync",
                |mode: f64, data: Vec<f64>, level: f64, max_output: f64, resolver: Resolver<(f64, String, Vec<f64>)>| {
                    let bytes: Vec<u8> = data.into_iter().map(|b| (b as u32 & 0xff) as u8).collect();
                    let m = mode as i32;
                    resolver.spawn_blocking(move || Ok::<_, String>(run_zlib(m, &bytes, level, max_output)))
                },
            )
        })
        .and_then(|module| {
            module.function("crc32", |_: &mut Cx, data: Vec<f64>, initial: f64| -> f64 {
                let bytes: Vec<u8> = data.into_iter().map(|b| (b as u32 & 0xff) as u8).collect();
                let mut crc = Crc::new();
                if initial != 0.0 {
                    // flate2::Crc doesn't expose with_initial directly; combine via update on empty or use standard table.
                    let mut state = (initial as u32) ^ 0xffff_ffff;
                    for &b in &bytes {
                        state ^= u32::from(b);
                        for _ in 0..8 {
                            let mask = (state & 1).wrapping_neg();
                            state = (state >> 1) ^ (0xedb8_8320 & mask);
                        }
                    }
                    return f64::from(state ^ 0xffff_ffff);
                }
                crc.update(&bytes);
                f64::from(crc.sum())
            })
        })
        .expect("vela:node/zlib installs");
}
