//! Incremental hashes and HMACs, and the handles JavaScript holds for them. The one-shot
//! `HashAlg::digest` and `hmac` go through the same contexts.

use std::cell::RefCell;

use ring::digest as ring_digest;
use sha3::digest::{ExtendableOutput, Update, XofReader};
use vela_host::{Module, RegistrationError, Typed};
use vela_vm::{Cx, JsString, Throw, TypedArray};

use crate::crypto::HashAlg;
use crate::handles::Handles;

const MD5_S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
    5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
    4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
    6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

const MD5_K: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

/// MD5 (RFC 1321) over the message as it comes.
#[derive(Clone)]
pub(crate) struct Md5 {
    state: [u32; 4],
    pending: [u8; 64],
    filled: usize,
    length: u64,
}

impl Md5 {
    fn new() -> Self {
        Self { state: [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476], pending: [0; 64], filled: 0, length: 0 }
    }

    fn compress(state: &mut [u32; 4], block: &[u8; 64]) {
        let mut m = [0u32; 16];
        for (word, bytes) in m.iter_mut().zip(block.as_chunks::<4>().0) {
            *word = u32::from_le_bytes(*bytes);
        }
        let [mut a, mut b, mut c, mut d] = *state;
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(MD5_K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(MD5_S[i]));
        }
        for (word, add) in state.iter_mut().zip([a, b, c, d]) {
            *word = word.wrapping_add(add);
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);
        if self.filled > 0 {
            let take = data.len().min(64 - self.filled);
            self.pending[self.filled..self.filled + take].copy_from_slice(&data[..take]);
            self.filled += take;
            data = &data[take..];
            if self.filled < 64 {
                return;
            }
            Self::compress(&mut self.state, &self.pending);
            self.filled = 0;
        }
        let (blocks, rest) = data.as_chunks::<64>();
        for block in blocks {
            Self::compress(&mut self.state, block);
        }
        self.pending[..rest.len()].copy_from_slice(rest);
        self.filled = rest.len();
    }

    fn finish(mut self) -> [u8; 16] {
        let bits = self.length.wrapping_mul(8);
        let padding = (55usize.wrapping_sub(self.filled) % 64) + 1;
        let mut tail = [0u8; 72];
        tail[0] = 0x80;
        tail[padding..padding + 8].copy_from_slice(&bits.to_le_bytes());
        self.update(&tail[..padding + 8]);
        let mut out = [0u8; 16];
        for (bytes, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.state) {
            *bytes = word.to_le_bytes();
        }
        out
    }
}

/// A hash under way. ring has the ones with hardware behind them.
#[derive(Clone)]
pub(crate) enum Hasher {
    Md5(Md5),
    Ring(ring_digest::Context),
    Sha224(sha2::Sha224),
    Sha512_224(sha2::Sha512_224),
    Sha3_224(sha3::Sha3_224),
    Sha3_256(sha3::Sha3_256),
    Sha3_384(sha3::Sha3_384),
    Sha3_512(sha3::Sha3_512),
    /// With the length of the output.
    Shake128(sha3::Shake128, usize),
    Shake256(sha3::Shake256, usize),
    Blake2b512(blake2::Blake2b512),
    Blake2s256(blake2::Blake2s256),
}

impl Hasher {
    /// `out_len` is for the XOFs; the others have their own.
    pub(crate) fn new(alg: HashAlg, out_len: Option<usize>) -> Self {
        let ring = |algorithm| Self::Ring(ring_digest::Context::new(algorithm));
        match alg {
            HashAlg::Md5 => Self::Md5(Md5::new()),
            HashAlg::Sha1 => ring(&ring_digest::SHA1_FOR_LEGACY_USE_ONLY),
            HashAlg::Sha224 => Self::Sha224(Default::default()),
            HashAlg::Sha256 => ring(&ring_digest::SHA256),
            HashAlg::Sha384 => ring(&ring_digest::SHA384),
            HashAlg::Sha512 => ring(&ring_digest::SHA512),
            HashAlg::Sha512_224 => Self::Sha512_224(Default::default()),
            HashAlg::Sha512_256 => ring(&ring_digest::SHA512_256),
            HashAlg::Sha3_224 => Self::Sha3_224(Default::default()),
            HashAlg::Sha3_256 => Self::Sha3_256(Default::default()),
            HashAlg::Sha3_384 => Self::Sha3_384(Default::default()),
            HashAlg::Sha3_512 => Self::Sha3_512(Default::default()),
            HashAlg::Shake128 => Self::Shake128(Default::default(), out_len.unwrap_or(16)),
            HashAlg::Shake256 => Self::Shake256(Default::default(), out_len.unwrap_or(32)),
            HashAlg::Blake2b512 => Self::Blake2b512(Default::default()),
            HashAlg::Blake2s256 => Self::Blake2s256(Default::default()),
        }
    }

    pub(crate) fn update(&mut self, data: &[u8]) {
        match self {
            Self::Md5(hash) => hash.update(data),
            Self::Ring(hash) => hash.update(data),
            Self::Sha224(hash) => sha2::Digest::update(hash, data),
            Self::Sha512_224(hash) => sha2::Digest::update(hash, data),
            Self::Sha3_224(hash) => sha2::Digest::update(hash, data),
            Self::Sha3_256(hash) => sha2::Digest::update(hash, data),
            Self::Sha3_384(hash) => sha2::Digest::update(hash, data),
            Self::Sha3_512(hash) => sha2::Digest::update(hash, data),
            Self::Shake128(hash, _) => Update::update(hash, data),
            Self::Shake256(hash, _) => Update::update(hash, data),
            Self::Blake2b512(hash) => sha2::Digest::update(hash, data),
            Self::Blake2s256(hash) => sha2::Digest::update(hash, data),
        }
    }

    pub(crate) fn finish(self) -> Vec<u8> {
        fn xof(hash: impl ExtendableOutput, length: usize) -> Vec<u8> {
            let mut out = vec![0; length];
            hash.finalize_xof().read(&mut out);
            out
        }
        match self {
            Self::Md5(hash) => hash.finish().to_vec(),
            Self::Ring(hash) => hash.finish().as_ref().to_vec(),
            Self::Sha224(hash) => sha2::Digest::finalize(hash).to_vec(),
            Self::Sha512_224(hash) => sha2::Digest::finalize(hash).to_vec(),
            Self::Sha3_224(hash) => sha2::Digest::finalize(hash).to_vec(),
            Self::Sha3_256(hash) => sha2::Digest::finalize(hash).to_vec(),
            Self::Sha3_384(hash) => sha2::Digest::finalize(hash).to_vec(),
            Self::Sha3_512(hash) => sha2::Digest::finalize(hash).to_vec(),
            Self::Shake128(hash, length) => xof(hash, length),
            Self::Shake256(hash, length) => xof(hash, length),
            Self::Blake2b512(hash) => sha2::Digest::finalize(hash).to_vec(),
            Self::Blake2s256(hash) => sha2::Digest::finalize(hash).to_vec(),
        }
    }
}

/// HMAC (RFC 2104) over any of the hashes. Cloning a fresh one saves keying it again.
#[derive(Clone)]
pub(crate) struct Hmac {
    inner: Hasher,
    outer: Hasher,
}

impl Hmac {
    pub(crate) fn new(alg: HashAlg, key: &[u8]) -> Self {
        let size = alg.block_size();
        let mut block = if key.len() > size { alg.digest(key) } else { key.to_vec() };
        block.resize(size, 0);
        let keyed = |pad: u8| {
            let mut hash = Hasher::new(alg, None);
            hash.update(&block.iter().map(|byte| byte ^ pad).collect::<Vec<u8>>());
            hash
        };
        Self { inner: keyed(0x36), outer: keyed(0x5c) }
    }

    pub(crate) fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    pub(crate) fn finish(mut self) -> Vec<u8> {
        self.outer.update(&self.inner.finish());
        self.outer.finish()
    }
}

enum State {
    Hash(HashAlg, Hasher),
    Hmac(Hmac),
}

impl State {
    fn update(&mut self, data: &[u8]) {
        match self {
            Self::Hash(_, hash) => hash.update(data),
            Self::Hmac(mac) => mac.update(data),
        }
    }

    fn finish(self) -> Vec<u8> {
        match self {
            Self::Hash(_, hash) => hash.finish(),
            Self::Hmac(mac) => mac.finish(),
        }
    }
}

thread_local! {
    static DIGESTS: RefCell<Handles<State>> = const { RefCell::new(Handles::new()) };
}

fn keep(state: State) -> f64 {
    f64::from(DIGESTS.with_borrow_mut(|digests| digests.insert(state)))
}

/// Gives the bytes to the context `id`: whether there is one.
fn feed(id: f64, data: &[u8]) -> bool {
    DIGESTS.with_borrow_mut(|digests| digests.get(id as u32).map(|state| state.update(data)).is_some())
}

/// The digest of the context `id`, which is gone after it; empty when it was before.
fn finish(id: f64) -> Vec<u8> {
    DIGESTS.with_borrow_mut(|digests| digests.remove(id as u32)).map(State::finish).unwrap_or_default()
}

/// A hash of `out_len` bytes (-1 for its own length): 0 for an unknown one, -1 for a length
/// it cannot have.
fn new_hash(alg: HashAlg, out_len: f64) -> f64 {
    let length = (out_len >= 0.0).then_some(out_len as usize);
    if length.is_some_and(|length| !alg.is_xof() && length != alg.digest_size()) {
        return -1.0;
    }
    keep(State::Hash(alg, Hasher::new(alg, length)))
}

pub(crate) fn register(module: &mut Module<'_>) -> Result<(), RegistrationError> {
    module
        .function("hashNew", |_: &mut Cx, alg: String, out_len: f64| -> f64 {
            HashAlg::parse(&alg).map_or(0.0, |alg| new_hash(alg, out_len))
        })?
        .function("hmacNew", |cx: &mut Cx, alg: String, key: TypedArray<u8>| -> Result<f64, Throw> {
            let Some(alg) = HashAlg::parse(&alg) else { return Ok(0.0) };
            Ok(keep(State::Hmac(Hmac::new(alg, cx.slice(key)?))))
        })?
        .function("hashUpdate", |cx: &mut Cx, id: f64, data: TypedArray<u8>| -> Result<bool, Throw> {
            Ok(feed(id, cx.slice(data)?))
        })?
        // The string as UTF-8, read where the VM keeps it.
        .function("hashUpdateUtf8", |cx: &mut Cx, id: f64, data: JsString| -> Result<bool, Throw> {
            match cx.with_str(data, |text| feed(id, text.as_bytes()))? {
                Some(fed) => Ok(fed),
                // A lone surrogate, which is U+FFFD in UTF-8.
                None => Ok(feed(id, cx.to_rust_string(data)?.as_bytes())),
            }
        })?
        .function("hashUpdateLatin1", |cx: &mut Cx, id: f64, data: JsString| -> Result<bool, Throw> {
            match cx.with_latin1(data, |bytes| feed(id, bytes))? {
                Some(fed) => Ok(fed),
                None => {
                    let low: Vec<u8> = cx.units(data)?.iter().map(|&unit| unit as u8).collect();
                    Ok(feed(id, &low))
                }
            }
        })?
        .function("hashCopy", |_: &mut Cx, id: f64, out_len: f64| -> f64 {
            let source = DIGESTS.with_borrow_mut(|digests| match digests.get(id as u32) {
                Some(State::Hash(alg, hash)) => Some((*alg, hash.clone())),
                _ => None,
            });
            let Some((alg, mut hash)) = source else { return 0.0 };
            let length = (out_len >= 0.0).then_some(out_len as usize);
            if length.is_some_and(|length| !alg.is_xof() && length != alg.digest_size()) {
                return -1.0;
            }
            // The copy has a length of its own, not the source's.
            match &mut hash {
                Hasher::Shake128(_, size) => *size = length.unwrap_or(16),
                Hasher::Shake256(_, size) => *size = length.unwrap_or(32),
                _ => {}
            }
            keep(State::Hash(alg, hash))
        })?
        .function("hashDigest", |_: &mut Cx, id: f64| -> Typed<u8> { Typed(finish(id)) })?
        .function("hashDigestHex", |_: &mut Cx, id: f64| -> String { hex(&finish(id)) })?
        .function("hashFree", |_: &mut Cx, id: f64| -> bool {
            DIGESTS.with_borrow_mut(|digests| digests.remove(id as u32)).is_some()
        })?;
    Ok(())
}

/// The bytes that `text` is the hex of; nothing if it is not.
pub(crate) fn unhex(text: &str) -> Vec<u8> {
    let digits: Option<Vec<u8>> = text.chars().map(|digit| digit.to_digit(16).map(|digit| digit as u8)).collect();
    digits.filter(|digits| digits.len() % 2 == 0).unwrap_or_default().chunks(2).map(|pair| pair[0] << 4 | pair[1]).collect()
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(DIGITS[usize::from(byte >> 4)] as char);
        out.push(DIGITS[usize::from(byte & 15)] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Hasher, hex};
    use crate::crypto::HashAlg;

    /// However the message is cut up, its digest is the one of the whole.
    #[test]
    fn pieces_hash_as_the_whole_does() {
        let message: Vec<u8> = (0..1000u32).map(|i| i as u8).collect();
        for alg in [HashAlg::Md5, HashAlg::Sha1, HashAlg::Sha256, HashAlg::Sha3_256, HashAlg::Blake2b512] {
            for size in [1, 55, 56, 63, 64, 65, 200] {
                let mut hash = Hasher::new(alg, None);
                message.chunks(size).for_each(|piece| hash.update(piece));
                assert_eq!(hex(&hash.finish()), hex(&alg.digest(&message)), "{alg:?} {size}");
            }
        }
    }

    #[test]
    fn md5_agrees_with_rfc_1321() {
        let text = "1234567890".repeat(8);
        assert_eq!(hex(&HashAlg::Md5.digest(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(&HashAlg::Md5.digest(text.as_bytes())), "57edf4a22be3c955ac49da2e2107b67a");
    }
}
