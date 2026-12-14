//! Host functions backing `node:zlib` (`vela:node/zlib`).
//!
//! Pure safe Rust over `flate2` (`miniz_oxide` backend).

use flate2::read::{DeflateDecoder, MultiGzDecoder, ZlibDecoder};
use flate2::write::{DeflateEncoder, GzEncoder, ZlibEncoder};
use flate2::{Compression, Crc};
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

const Z_DATA_ERROR: f64 = -3.0;
const Z_BUF_ERROR: f64 = -5.0;

fn to_compression(level: f64) -> Compression {
    let l = level as i32;
    if l < 0 {
        Compression::default()
    } else {
        Compression::new((l as u32).min(9))
    }
}

fn run_zlib(mode: i32, input: &[u8], level: f64) -> (f64, String, Vec<f64>) {
    let result: Result<Vec<u8>, std::io::Error> = match mode {
        MODE_DEFLATE => {
            let mut enc = ZlibEncoder::new(Vec::new(), to_compression(level));
            enc.write_all(input).and_then(|()| enc.finish())
        }
        MODE_INFLATE => {
            let mut dec = ZlibDecoder::new(input);
            let mut out = Vec::new();
            dec.read_to_end(&mut out).map(|_| out)
        }
        MODE_GZIP => {
            let mut enc = GzEncoder::new(Vec::new(), to_compression(level));
            enc.write_all(input).and_then(|()| enc.finish())
        }
        MODE_GUNZIP => {
            let mut dec = MultiGzDecoder::new(input);
            let mut out = Vec::new();
            dec.read_to_end(&mut out).map(|_| out)
        }
        MODE_DEFLATERAW => {
            let mut enc = DeflateEncoder::new(Vec::new(), to_compression(level));
            enc.write_all(input).and_then(|()| enc.finish())
        }
        MODE_INFLATERAW => {
            let mut dec = DeflateDecoder::new(input);
            let mut out = Vec::new();
            dec.read_to_end(&mut out).map(|_| out)
        }
        MODE_UNZIP => {
            if input.len() >= 2 && input[0] == 0x1f && input[1] == 0x8b {
                let mut dec = MultiGzDecoder::new(input);
                let mut out = Vec::new();
                dec.read_to_end(&mut out).map(|_| out)
            } else {
                let mut dec = ZlibDecoder::new(input);
                let mut out = Vec::new();
                dec.read_to_end(&mut out).map(|_| out)
            }
        }
        _ => return (Z_DATA_ERROR, "invalid zlib mode".into(), Vec::new()),
    };

    match result {
        Ok(bytes) => (0.0, String::new(), bytes.into_iter().map(f64::from).collect()),
        Err(err) => {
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
            |_: &mut Cx, mode: f64, data: Vec<f64>, level: f64| -> (f64, String, Vec<f64>) {
                let bytes: Vec<u8> = data.into_iter().map(|b| (b as u32 & 0xff) as u8).collect();
                run_zlib(mode as i32, &bytes, level)
            },
        )
        .and_then(|module| {
            module.async_function(
                "processAsync",
                |mode: f64, data: Vec<f64>, level: f64, resolver: Resolver<(f64, String, Vec<f64>)>| {
                    let bytes: Vec<u8> = data.into_iter().map(|b| (b as u32 & 0xff) as u8).collect();
                    let m = mode as i32;
                    resolver.spawn_blocking(move || Ok::<_, String>(run_zlib(m, &bytes, level)))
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
