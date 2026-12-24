//! The Keccak functions Web Crypto has beyond SHA-3 and SHAKE: cSHAKE and KMAC (NIST SP
//! 800-185), TurboSHAKE and KangarooTwelve (RFC 9861). `strength` is 128 or 256.

use crate::crypto_cipher::keccak;

const fn rate(strength: u32) -> usize {
    if strength == 128 {
        168
    } else {
        136
    }
}

/// `value` big-endian without leading zeros, `minimum` bytes at least.
fn digits(value: u64, minimum: usize) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let used = 8 - value.leading_zeros() as usize / 8;
    bytes[8 - used.max(minimum)..].to_vec()
}

fn left_encode(out: &mut Vec<u8>, value: u64) {
    let digits = digits(value, 1);
    out.push(digits.len() as u8);
    out.extend_from_slice(&digits);
}

fn right_encode(out: &mut Vec<u8>, value: u64) {
    let digits = digits(value, 1);
    out.extend_from_slice(&digits);
    out.push(digits.len() as u8);
}

fn encode_string(out: &mut Vec<u8>, text: &[u8]) {
    left_encode(out, text.len() as u64 * 8);
    out.extend_from_slice(text);
}

/// Appends SP 800-185's `bytepad` of `body` to `out`, whose length is a multiple of `width`.
fn byte_pad(out: &mut Vec<u8>, width: usize, body: impl FnOnce(&mut Vec<u8>)) {
    left_encode(out, width as u64);
    body(out);
    out.resize(out.len().next_multiple_of(width), 0);
}

pub(crate) fn cshake(strength: u32, data: &[u8], out_len: usize, name: &[u8], custom: &[u8]) -> Vec<u8> {
    let rate = rate(strength);
    if name.is_empty() && custom.is_empty() {
        return keccak(0, rate, 0x1f, data, out_len);
    }
    let mut input = Vec::new();
    byte_pad(&mut input, rate, |out| {
        encode_string(out, name);
        encode_string(out, custom);
    });
    input.extend_from_slice(data);
    keccak(0, rate, 0x04, &input, out_len)
}

pub(crate) fn kmac(strength: u32, key: &[u8], data: &[u8], custom: &[u8], out_bits: usize) -> Vec<u8> {
    let mut input = Vec::new();
    byte_pad(&mut input, rate(strength), |out| encode_string(out, key));
    input.extend_from_slice(data);
    right_encode(&mut input, out_bits as u64);
    cshake(strength, &input, out_bits / 8, b"KMAC", custom)
}

/// TurboSHAKE: the last twelve rounds of Keccak-f, with a domain byte of 0x01 to 0x7f.
pub(crate) fn turbo_shake(strength: u32, domain: u8, data: &[u8], out_len: usize) -> Vec<u8> {
    keccak(12, rate(strength), domain, data, out_len)
}

/// KT128 and KT256: a tree of TurboSHAKE over 8192-byte chunks.
pub(crate) fn kangaroo_twelve(strength: u32, message: &[u8], custom: &[u8], out_len: usize) -> Vec<u8> {
    const CHUNK: usize = 8192;
    // RFC 9861's `length_encode`, which writes zero as the count alone.
    fn length_encode(out: &mut Vec<u8>, value: u64) {
        let digits = digits(value, 0);
        out.extend_from_slice(&digits);
        out.push(digits.len() as u8);
    }
    let mut input = Vec::with_capacity(message.len() + custom.len() + 9);
    input.extend_from_slice(message);
    input.extend_from_slice(custom);
    length_encode(&mut input, custom.len() as u64);
    if input.len() <= CHUNK {
        return turbo_shake(strength, 0x07, &input, out_len);
    }
    let (first, rest) = input.split_at(CHUNK);
    let chaining = strength as usize / 4;
    let mut node = first.to_vec();
    node.extend_from_slice(&[3, 0, 0, 0, 0, 0, 0, 0]);
    let mut leaves = 0u64;
    for chunk in rest.chunks(CHUNK) {
        node.extend_from_slice(&turbo_shake(strength, 0x0b, chunk, chaining));
        leaves += 1;
    }
    length_encode(&mut node, leaves);
    node.extend_from_slice(&[0xff, 0xff]);
    turbo_shake(strength, 0x06, &node, out_len)
}
