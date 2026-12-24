//! Pure safe Rust symmetric ciphers (AES-128/192/256 in ECB/CBC/CTR/CFB/OFB/GCM,
//! ChaCha20, ChaCha20-Poly1305) and Keccak/SHA-3/SHAKE for `vela:node/crypto`.

use crate::handles::Handles;
use std::cell::RefCell;

// ---------------------------------------------------------------------------
// Keccak-f[1600] -> SHA3-224/256/384/512 and SHAKE128/256
// ---------------------------------------------------------------------------

const KECCAK_RC: [u64; 24] = [
    0x0000_0000_0000_0001, 0x0000_0000_0000_8082, 0x8000_0000_0000_808a, 0x8000_0000_8000_8000,
    0x0000_0000_0000_808b, 0x0000_0000_8000_0001, 0x8000_0000_8000_8081, 0x8000_0000_0000_8009,
    0x0000_0000_0000_008a, 0x0000_0000_0000_0088, 0x0000_0000_8000_8009, 0x0000_0000_8000_000a,
    0x0000_0000_8000_808b, 0x8000_0000_0000_008b, 0x8000_0000_0000_8089, 0x8000_0000_0000_8003,
    0x8000_0000_0000_8002, 0x8000_0000_0000_0080, 0x0000_0000_0000_800a, 0x8000_0000_8000_000a,
    0x8000_0000_8000_8081, 0x8000_0000_0000_8080, 0x0000_0000_8000_0001, 0x8000_0000_8000_8008,
];

const KECCAK_ROTC: [u32; 24] = [
    1, 3, 6, 10, 15, 21, 28, 36, 45, 55, 2, 14, 27, 41, 56, 8, 25, 43, 62, 18, 39, 61, 20, 44,
];

const KECCAK_PILN: [usize; 24] = [
    10, 7, 11, 17, 18, 3, 5, 16, 8, 21, 24, 4, 15, 23, 19, 13, 12, 2, 20, 14, 22, 9, 6, 1,
];

/// The rounds of Keccak-f[1600] from `first` on: all 24 from 0.
fn keccak_f1600(st: &mut [u64; 25], first: usize) {
    for &rc in &KECCAK_RC[first..] {
        let mut bc = [0u64; 5];
        for i in 0..5 {
            bc[i] = st[i] ^ st[i + 5] ^ st[i + 10] ^ st[i + 15] ^ st[i + 20];
        }
        for i in 0..5 {
            let t = bc[(i + 4) % 5] ^ bc[(i + 1) % 5].rotate_left(1);
            for j in (0..25).step_by(5) {
                st[j + i] ^= t;
            }
        }
        let mut t = st[1];
        for i in 0..24 {
            let j = KECCAK_PILN[i];
            bc[0] = st[j];
            st[j] = t.rotate_left(KECCAK_ROTC[i]);
            t = bc[0];
        }
        for j in (0..25).step_by(5) {
            for i in 0..5 {
                bc[i] = st[j + i];
            }
            for i in 0..5 {
                st[j + i] ^= (!bc[(i + 1) % 5]) & bc[(i + 2) % 5];
            }
        }
        st[0] ^= rc;
    }
}

pub fn keccak_sponge(rate_bytes: usize, delim: u8, data: &[u8], out_len: usize) -> Vec<u8> {
    keccak(0, rate_bytes, delim, data, out_len)
}

/// A sponge over the rounds of Keccak-f from `first` on.
pub(crate) fn keccak(first: usize, rate_bytes: usize, delim: u8, data: &[u8], out_len: usize) -> Vec<u8> {
    let mut st = [0u64; 25];
    let mut offset = 0;
    while offset + rate_bytes <= data.len() {
        for i in 0..(rate_bytes / 8) {
            let w = u64::from_le_bytes(data[offset + i * 8..offset + i * 8 + 8].try_into().unwrap());
            st[i] ^= w;
        }
        keccak_f1600(&mut st, first);
        offset += rate_bytes;
    }
    let mut block = [0u8; 200];
    let rem = data.len() - offset;
    block[..rem].copy_from_slice(&data[offset..]);
    block[rem] = delim;
    block[rate_bytes - 1] |= 0x80;
    for i in 0..(rate_bytes / 8) {
        let w = u64::from_le_bytes(block[i * 8..i * 8 + 8].try_into().unwrap());
        st[i] ^= w;
    }
    keccak_f1600(&mut st, first);

    let mut out = Vec::with_capacity(out_len);
    while out.len() < out_len {
        let mut buf = [0u8; 200];
        for i in 0..(rate_bytes / 8) {
            buf[i * 8..i * 8 + 8].copy_from_slice(&st[i].to_le_bytes());
        }
        let take = (out_len - out.len()).min(rate_bytes);
        out.extend_from_slice(&buf[..take]);
        if out.len() < out_len {
            keccak_f1600(&mut st, first);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// AES-128 / AES-192 / AES-256 (FIPS 197)
// ---------------------------------------------------------------------------

const SBOX: [u8; 256] = [
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
    0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
    0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
    0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
    0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
    0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
    0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
    0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
    0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
    0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
    0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
    0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
    0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
    0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
    0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
    0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

const INV_SBOX: [u8; 256] = [
    0x52, 0x09, 0x6a, 0xd5, 0x30, 0x36, 0xa5, 0x38, 0xbf, 0x40, 0xa3, 0x9e, 0x81, 0xf3, 0xd7, 0xfb,
    0x7c, 0xe3, 0x39, 0x82, 0x9b, 0x2f, 0xff, 0x87, 0x34, 0x8e, 0x43, 0x44, 0xc4, 0xde, 0xe9, 0xcb,
    0x54, 0x7b, 0x94, 0x32, 0xa6, 0xc2, 0x23, 0x3d, 0xee, 0x4c, 0x95, 0x0b, 0x42, 0xfa, 0xc3, 0x4e,
    0x08, 0x2e, 0xa1, 0x66, 0x28, 0xd9, 0x24, 0xb2, 0x76, 0x5b, 0xa2, 0x49, 0x6d, 0x8b, 0xd1, 0x25,
    0x72, 0xf8, 0xf6, 0x64, 0x86, 0x68, 0x98, 0x16, 0xd4, 0xa4, 0x5c, 0xcc, 0x5d, 0x65, 0xb6, 0x92,
    0x6c, 0x70, 0x48, 0x50, 0xfd, 0xed, 0xb9, 0xda, 0x5e, 0x15, 0x46, 0x57, 0xa7, 0x8d, 0x9d, 0x84,
    0x90, 0xd8, 0xab, 0x00, 0x8c, 0xbc, 0xd3, 0x0a, 0xf7, 0xe4, 0x58, 0x05, 0xb8, 0xb3, 0x45, 0x06,
    0xd0, 0x2c, 0x1e, 0x8f, 0xca, 0x3f, 0x0f, 0x02, 0xc1, 0xaf, 0xbd, 0x03, 0x01, 0x13, 0x8a, 0x6b,
    0x3a, 0x91, 0x11, 0x41, 0x4f, 0x67, 0xdc, 0xea, 0x97, 0xf2, 0xcf, 0xce, 0xf0, 0xb4, 0xe6, 0x73,
    0x96, 0xac, 0x74, 0x22, 0xe7, 0xad, 0x35, 0x85, 0xe2, 0xf9, 0x37, 0xe8, 0x1c, 0x75, 0xdf, 0x6e,
    0x47, 0xf1, 0x1a, 0x71, 0x1d, 0x29, 0xc5, 0x89, 0x6f, 0xb7, 0x62, 0x0e, 0xaa, 0x18, 0xbe, 0x1b,
    0xfc, 0x56, 0x3e, 0x4b, 0xc6, 0xd2, 0x79, 0x20, 0x9a, 0xdb, 0xc0, 0xfe, 0x78, 0xcd, 0x5a, 0xf4,
    0x1f, 0xdd, 0xa8, 0x33, 0x88, 0x07, 0xc7, 0x31, 0xb1, 0x12, 0x10, 0x59, 0x27, 0x80, 0xec, 0x5f,
    0x60, 0x51, 0x7f, 0xa9, 0x19, 0xb5, 0x4a, 0x0d, 0x2d, 0xe5, 0x7a, 0x9f, 0x93, 0xc9, 0x9c, 0xef,
    0xa0, 0xe0, 0x3b, 0x4d, 0xae, 0x2a, 0xf5, 0xb0, 0xc8, 0xeb, 0xbb, 0x3c, 0x83, 0x53, 0x99, 0x61,
    0x17, 0x2b, 0x04, 0x7e, 0xba, 0x77, 0xd6, 0x26, 0xe1, 0x69, 0x14, 0x63, 0x55, 0x21, 0x0c, 0x7d,
];

const RCON: [u8; 11] = [0x00, 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36];

#[inline]
fn xtime(x: u8) -> u8 {
    (x << 1) ^ (if (x & 0x80) != 0 { 0x1b } else { 0 })
}

#[inline]
fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            p ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1b;
        }
        b >>= 1;
    }
    p
}

#[derive(Clone)]
struct AesKey {
    round_keys: Vec<[u8; 16]>,
}

impl AesKey {
    fn new(key: &[u8]) -> Option<Self> {
        let nk = match key.len() {
            16 => 4,
            24 => 6,
            32 => 8,
            _ => return None,
        };
        let nr = nk + 6;
        let total_words = 4 * (nr + 1);
        let mut w = vec![[0u8; 4]; total_words];
        for i in 0..nk {
            w[i].copy_from_slice(&key[i * 4..i * 4 + 4]);
        }
        for i in nk..total_words {
            let mut temp = w[i - 1];
            if i % nk == 0 {
                temp = [
                    SBOX[temp[1] as usize] ^ RCON[i / nk],
                    SBOX[temp[2] as usize],
                    SBOX[temp[3] as usize],
                    SBOX[temp[0] as usize],
                ];
            } else if nk > 6 && i % nk == 4 {
                temp = [
                    SBOX[temp[0] as usize],
                    SBOX[temp[1] as usize],
                    SBOX[temp[2] as usize],
                    SBOX[temp[3] as usize],
                ];
            }
            for j in 0..4 {
                w[i][j] = w[i - nk][j] ^ temp[j];
            }
        }
        let mut round_keys = Vec::with_capacity(nr + 1);
        for r in 0..=nr {
            let mut rk = [0u8; 16];
            for c in 0..4 {
                rk[c * 4..c * 4 + 4].copy_from_slice(&w[r * 4 + c]);
            }
            round_keys.push(rk);
        }
        Some(Self { round_keys })
    }

    fn encrypt_block(&self, input: &[u8; 16]) -> [u8; 16] {
        let mut s = *input;
        let nr = self.round_keys.len() - 1;
        for i in 0..16 {
            s[i] ^= self.round_keys[0][i];
        }
        for r in 1..=nr {
            // SubBytes
            for b in &mut s {
                *b = SBOX[*b as usize];
            }
            // ShiftRows
            let t = s;
            s[1] = t[5]; s[5] = t[9]; s[9] = t[13]; s[13] = t[1];
            s[2] = t[10]; s[6] = t[14]; s[10] = t[2]; s[14] = t[6];
            s[3] = t[15]; s[7] = t[3]; s[11] = t[7]; s[15] = t[11];
            // MixColumns (except last round)
            if r < nr {
                for c in 0..4 {
                    let i = c * 4;
                    let (a0, a1, a2, a3) = (s[i], s[i + 1], s[i + 2], s[i + 3]);
                    let u = a0 ^ a1 ^ a2 ^ a3;
                    s[i] = a0 ^ u ^ xtime(a0 ^ a1);
                    s[i + 1] = a1 ^ u ^ xtime(a1 ^ a2);
                    s[i + 2] = a2 ^ u ^ xtime(a2 ^ a3);
                    s[i + 3] = a3 ^ u ^ xtime(a3 ^ a0);
                }
            }
            // AddRoundKey
            let rk = &self.round_keys[r];
            for i in 0..16 {
                s[i] ^= rk[i];
            }
        }
        s
    }

    fn decrypt_block(&self, input: &[u8; 16]) -> [u8; 16] {
        let mut s = *input;
        let nr = self.round_keys.len() - 1;
        for i in 0..16 {
            s[i] ^= self.round_keys[nr][i];
        }
        for r in (0..nr).rev() {
            // InvShiftRows
            let t = s;
            s[1] = t[13]; s[5] = t[1]; s[9] = t[5]; s[13] = t[9];
            s[2] = t[10]; s[6] = t[14]; s[10] = t[2]; s[14] = t[6];
            s[3] = t[7]; s[7] = t[11]; s[11] = t[15]; s[15] = t[3];
            // InvSubBytes
            for b in &mut s {
                *b = INV_SBOX[*b as usize];
            }
            // AddRoundKey
            let rk = &self.round_keys[r];
            for i in 0..16 {
                s[i] ^= rk[i];
            }
            // InvMixColumns (except round 0)
            if r > 0 {
                for c in 0..4 {
                    let i = c * 4;
                    let (a0, a1, a2, a3) = (s[i], s[i + 1], s[i + 2], s[i + 3]);
                    s[i] = gmul(a0, 14) ^ gmul(a1, 11) ^ gmul(a2, 13) ^ gmul(a3, 9);
                    s[i + 1] = gmul(a0, 9) ^ gmul(a1, 14) ^ gmul(a2, 11) ^ gmul(a3, 13);
                    s[i + 2] = gmul(a0, 13) ^ gmul(a1, 9) ^ gmul(a2, 14) ^ gmul(a3, 11);
                    s[i + 3] = gmul(a0, 11) ^ gmul(a1, 13) ^ gmul(a2, 9) ^ gmul(a3, 14);
                }
            }
        }
        s
    }
}

// ---------------------------------------------------------------------------
// GHASH (GF(2^128)) for AES-GCM
// ---------------------------------------------------------------------------

fn ghash_mul(x: &[u8; 16], y: &[u8; 16]) -> [u8; 16] {
    let mut z = [0u8; 16];
    let mut v = *y;
    for i in 0..16 {
        for bit in (0..8).rev() {
            if ((x[i] >> bit) & 1) != 0 {
                for k in 0..16 {
                    z[k] ^= v[k];
                }
            }
            let lsb = v[15] & 1;
            for k in (1..16).rev() {
                v[k] = (v[k] >> 1) | ((v[k - 1] & 1) << 7);
            }
            v[0] >>= 1;
            if lsb != 0 {
                v[0] ^= 0xe1;
            }
        }
    }
    z
}

fn ghash(h: &[u8; 16], aad: &[u8], ct: &[u8]) -> [u8; 16] {
    let mut y = [0u8; 16];
    let mut feed = |data: &[u8]| {
        for chunk in data.chunks(16) {
            for (i, &b) in chunk.iter().enumerate() {
                y[i] ^= b;
            }
            y = ghash_mul(&y, h);
        }
    };
    feed(aad);
    feed(ct);
    let mut len_block = [0u8; 16];
    len_block[..8].copy_from_slice(&((aad.len() as u64) * 8).to_be_bytes());
    len_block[8..].copy_from_slice(&((ct.len() as u64) * 8).to_be_bytes());
    for i in 0..16 {
        y[i] ^= len_block[i];
    }
    ghash_mul(&y, h)
}

fn inc32(counter: &mut [u8; 16]) {
    let c = u32::from_be_bytes([counter[12], counter[13], counter[14], counter[15]]).wrapping_add(1);
    counter[12..16].copy_from_slice(&c.to_be_bytes());
}

fn inc128(counter: &mut [u8; 16]) {
    for i in (0..16).rev() {
        let (v, carry) = counter[i].overflowing_add(1);
        counter[i] = v;
        if !carry {
            break;
        }
    }
}

fn gcm_j0(h: &[u8; 16], iv: &[u8]) -> [u8; 16] {
    if iv.len() == 12 {
        let mut j0 = [0u8; 16];
        j0[..12].copy_from_slice(iv);
        j0[15] = 1;
        j0
    } else {
        ghash(h, &[], iv)
    }
}

// ---------------------------------------------------------------------------
// ChaCha20 + Poly1305 (RFC 8439)
// ---------------------------------------------------------------------------

#[inline]
fn qr(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]); s[d] ^= s[a]; s[d] = s[d].rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]); s[b] ^= s[c]; s[b] = s[b].rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]); s[d] ^= s[a]; s[d] = s[d].rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]); s[b] ^= s[c]; s[b] = s[b].rotate_left(7);
}

fn chacha20_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let mut state = [0u32; 16];
    state[0] = 0x6170_7865;
    state[1] = 0x3320_646e;
    state[2] = 0x7962_2d32;
    state[3] = 0x6b20_6574;
    for i in 0..8 {
        state[4 + i] = u32::from_le_bytes(key[i * 4..i * 4 + 4].try_into().unwrap());
    }
    state[12] = counter;
    for i in 0..3 {
        state[13 + i] = u32::from_le_bytes(nonce[i * 4..i * 4 + 4].try_into().unwrap());
    }
    let mut w = state;
    for _ in 0..10 {
        qr(&mut w, 0, 4, 8, 12);
        qr(&mut w, 1, 5, 9, 13);
        qr(&mut w, 2, 6, 10, 14);
        qr(&mut w, 3, 7, 11, 15);
        qr(&mut w, 0, 5, 10, 15);
        qr(&mut w, 1, 6, 11, 12);
        qr(&mut w, 2, 7, 8, 13);
        qr(&mut w, 3, 4, 9, 14);
    }
    let mut out = [0u8; 64];
    for i in 0..16 {
        let v = w[i].wrapping_add(state[i]);
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

#[allow(dead_code)]
fn chacha20_xor(key: &[u8; 32], mut counter: u32, nonce: &[u8; 12], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks(64) {
        let ks = chacha20_block(key, counter, nonce);
        counter = counter.wrapping_add(1);
        for (i, &b) in chunk.iter().enumerate() {
            out.push(b ^ ks[i]);
        }
    }
    out
}

/// SipHash-2-4 with a tag of 8 or 16 bytes, as OpenSSL's `SIPHASH` MAC.
pub(crate) fn siphash(key: &[u8; 16], msg: &[u8], out_len: usize) -> Vec<u8> {
    if out_len == 16 {
        siphasher::sip128::SipHasher24::new_with_key(key).hash(msg).as_bytes().to_vec()
    } else {
        siphasher::sip::SipHasher24::new_with_key(key).hash(msg).to_le_bytes().to_vec()
    }
}

/// The BLAKE2 MAC of `data`, `wide` for BLAKE2b and not BLAKE2s. The caller has checked the
/// lengths of the key, the salt, the customization and the tag.
pub(crate) fn blake2_mac(wide: bool, key: &[u8], data: &[u8], salt: &[u8], custom: &[u8], out_len: usize) -> Vec<u8> {
    use blake2::digest::block_buffer::LazyBuffer;
    use blake2::digest::core_api::{Block, UpdateCore, VariableOutputCore};
    use blake2::digest::typenum::{IsLess, Le, NonZero, U256};
    fn run<C: VariableOutputCore + UpdateCore>(mut core: C, key: &[u8], data: &[u8], out_len: usize) -> Vec<u8>
    where
        C: blake2::digest::core_api::BufferKindUser<BufferKind = blake2::digest::block_buffer::Lazy>,
        C::BlockSize: IsLess<U256>,
        Le<C::BlockSize, U256>: NonZero,
    {
        let mut first = Block::<C>::default();
        first[..key.len()].copy_from_slice(key);
        let mut buffer = LazyBuffer::new(&first);
        buffer.digest_blocks(data, |blocks| core.update_blocks(blocks));
        let mut out = Default::default();
        core.finalize_variable_core(&mut buffer, &mut out);
        out[..out_len].to_vec()
    }
    if wide {
        run(blake2::Blake2bVarCore::new_with_params(salt, custom, key.len(), out_len), key, data, out_len)
    } else {
        run(blake2::Blake2sVarCore::new_with_params(salt, custom, key.len(), out_len), key, data, out_len)
    }
}

pub(crate) fn poly1305_mac(key: &[u8; 32], msg: &[u8]) -> [u8; 16] {
    let mut r_bytes = [0u8; 16];
    r_bytes.copy_from_slice(&key[..16]);
    r_bytes[3] &= 15;
    r_bytes[7] &= 15;
    r_bytes[11] &= 15;
    r_bytes[15] &= 15;
    r_bytes[4] &= 252;
    r_bytes[8] &= 252;
    r_bytes[12] &= 252;

    // Use 5x 26-bit limbs (Donna style) for exact arithmetic mod 2^130 - 5
    let r0 = (u32::from_le_bytes(r_bytes[0..4].try_into().unwrap()) & 0x3ff_ffff) as u64;
    let r1 = ((u32::from_le_bytes(r_bytes[3..7].try_into().unwrap()) >> 2) & 0x3ff_ff03) as u64;
    let r2 = ((u32::from_le_bytes(r_bytes[6..10].try_into().unwrap()) >> 4) & 0x3ff_c0ff) as u64;
    let r3 = ((u32::from_le_bytes(r_bytes[9..13].try_into().unwrap()) >> 6) & 0x3f0_3fff) as u64;
    let r4 = ((u32::from_le_bytes(r_bytes[12..16].try_into().unwrap()) >> 8) & 0x00f_ffff) as u64;

    let s1 = r1 * 5;
    let s2 = r2 * 5;
    let s3 = r3 * 5;
    let s4 = r4 * 5;

    let (mut h0, mut h1, mut h2, mut h3, mut h4) = (0u64, 0u64, 0u64, 0u64, 0u64);

    for chunk in msg.chunks(16) {
        let mut block = [0u8; 17];
        block[..chunk.len()].copy_from_slice(chunk);
        block[chunk.len()] = 1;

        h0 += (u32::from_le_bytes(block[0..4].try_into().unwrap()) & 0x3ff_ffff) as u64;
        h1 += ((u32::from_le_bytes(block[3..7].try_into().unwrap()) >> 2) & 0x3ff_ffff) as u64;
        h2 += ((u32::from_le_bytes(block[6..10].try_into().unwrap()) >> 4) & 0x3ff_ffff) as u64;
        h3 += ((u32::from_le_bytes(block[9..13].try_into().unwrap()) >> 6) & 0x3ff_ffff) as u64;
        h4 += ((u32::from_le_bytes(block[12..16].try_into().unwrap()) >> 8) as u64) | ((block[16] as u64) << 24);

        let d0 = h0 * r0 + h1 * s4 + h2 * s3 + h3 * s2 + h4 * s1;
        let mut d1 = h0 * r1 + h1 * r0 + h2 * s4 + h3 * s3 + h4 * s2;
        let mut d2 = h0 * r2 + h1 * r1 + h2 * r0 + h3 * s4 + h4 * s3;
        let mut d3 = h0 * r3 + h1 * r2 + h2 * r1 + h3 * r0 + h4 * s4;
        let mut d4 = h0 * r4 + h1 * r3 + h2 * r2 + h3 * r1 + h4 * r0;

        let mut c = d0 >> 26; h0 = d0 & 0x3ff_ffff;
        d1 += c; c = d1 >> 26; h1 = d1 & 0x3ff_ffff;
        d2 += c; c = d2 >> 26; h2 = d2 & 0x3ff_ffff;
        d3 += c; c = d3 >> 26; h3 = d3 & 0x3ff_ffff;
        d4 += c; c = d4 >> 26; h4 = d4 & 0x3ff_ffff;
        h0 += c * 5; c = h0 >> 26; h0 &= 0x3ff_ffff;
        h1 += c;
    }

    let mut c = h1 >> 26; h1 &= 0x3ff_ffff;
    h2 += c; c = h2 >> 26; h2 &= 0x3ff_ffff;
    h3 += c; c = h3 >> 26; h3 &= 0x3ff_ffff;
    h4 += c; c = h4 >> 26; h4 &= 0x3ff_ffff;
    h0 += c * 5; c = h0 >> 26; h0 &= 0x3ff_ffff;
    h1 += c;

    let mut g0 = h0.wrapping_add(5); c = g0 >> 26; g0 &= 0x3ff_ffff;
    let mut g1 = h1.wrapping_add(c); c = g1 >> 26; g1 &= 0x3ff_ffff;
    let mut g2 = h2.wrapping_add(c); c = g2 >> 26; g2 &= 0x3ff_ffff;
    let mut g3 = h3.wrapping_add(c); c = g3 >> 26; g3 &= 0x3ff_ffff;
    let g4 = h4.wrapping_add(c).wrapping_sub(1 << 26);

    let mask = (g4 >> 63).wrapping_sub(1);
    g0 &= mask; g1 &= mask; g2 &= mask; g3 &= mask;
    let nmask = !mask;
    h0 = (h0 & nmask) | g0;
    h1 = (h1 & nmask) | g1;
    h2 = (h2 & nmask) | g2;
    h3 = (h3 & nmask) | g3;

    let f0 = ((h0) | (h1 << 26)) & 0xffff_ffff;
    let f1 = ((h1 >> 6) | (h2 << 20)) & 0xffff_ffff;
    let f2 = ((h2 >> 12) | (h3 << 14)) & 0xffff_ffff;
    let f3 = ((h3 >> 18) | (h4 << 8)) & 0xffff_ffff;

    let s0 = u32::from_le_bytes(key[16..20].try_into().unwrap()) as u64;
    let s1 = u32::from_le_bytes(key[20..24].try_into().unwrap()) as u64;
    let s2 = u32::from_le_bytes(key[24..28].try_into().unwrap()) as u64;
    let s3 = u32::from_le_bytes(key[28..32].try_into().unwrap()) as u64;

    let mut acc = f0 + s0; let w0 = acc as u32; acc >>= 32;
    acc += f1 + s1; let w1 = acc as u32; acc >>= 32;
    acc += f2 + s2; let w2 = acc as u32; acc >>= 32;
    acc += f3 + s3; let w3 = acc as u32;

    let mut tag = [0u8; 16];
    tag[0..4].copy_from_slice(&w0.to_le_bytes());
    tag[4..8].copy_from_slice(&w1.to_le_bytes());
    tag[8..12].copy_from_slice(&w2.to_le_bytes());
    tag[12..16].copy_from_slice(&w3.to_le_bytes());
    tag
}

fn chacha20_poly1305_tag(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], ct: &[u8]) -> [u8; 16] {
    let otk_block = chacha20_block(key, 0, nonce);
    let mut otk = [0u8; 32];
    otk.copy_from_slice(&otk_block[..32]);

    let mut mac_data = Vec::with_capacity(aad.len() + ct.len() + 48);
    mac_data.extend_from_slice(aad);
    while mac_data.len() % 16 != 0 {
        mac_data.push(0);
    }
    mac_data.extend_from_slice(ct);
    while mac_data.len() % 16 != 0 {
        mac_data.push(0);
    }
    mac_data.extend_from_slice(&(aad.len() as u64).to_le_bytes());
    mac_data.extend_from_slice(&(ct.len() as u64).to_le_bytes());

    poly1305_mac(&otk, &mac_data)
}

// ---------------------------------------------------------------------------
// Cipher registry & stateful streaming cipher handles
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CipherMode {
    Ecb,
    Cbc,
    Ctr,
    Cfb,
    Ofb,
    Gcm,
    ChaCha20Poly1305,
    ChaCha20,
}

#[derive(Clone, Copy, Debug)]
pub struct CipherSpec {
    pub name: &'static str,
    pub mode: CipherMode,
    pub key_len: usize,
    pub iv_len: usize, // 0 for ECB; default 12 for GCM/ChaCha20-Poly1305; 16 for CBC/CTR/CFB/OFB
    pub block_size: usize,
    pub is_aead: bool,
}

pub fn lookup_cipher(name: &str) -> Option<CipherSpec> {
    let lower = name.trim().to_ascii_lowercase();
    match lower.as_str() {
        "aes-128-ecb" => Some(CipherSpec { name: "aes-128-ecb", mode: CipherMode::Ecb, key_len: 16, iv_len: 0, block_size: 16, is_aead: false }),
        "aes-192-ecb" => Some(CipherSpec { name: "aes-192-ecb", mode: CipherMode::Ecb, key_len: 24, iv_len: 0, block_size: 16, is_aead: false }),
        "aes-256-ecb" => Some(CipherSpec { name: "aes-256-ecb", mode: CipherMode::Ecb, key_len: 32, iv_len: 0, block_size: 16, is_aead: false }),
        "aes-128-cbc" | "aes128" => Some(CipherSpec { name: "aes-128-cbc", mode: CipherMode::Cbc, key_len: 16, iv_len: 16, block_size: 16, is_aead: false }),
        "aes-192-cbc" | "aes192" => Some(CipherSpec { name: "aes-192-cbc", mode: CipherMode::Cbc, key_len: 24, iv_len: 16, block_size: 16, is_aead: false }),
        "aes-256-cbc" | "aes256" => Some(CipherSpec { name: "aes-256-cbc", mode: CipherMode::Cbc, key_len: 32, iv_len: 16, block_size: 16, is_aead: false }),
        "aes-128-ctr" => Some(CipherSpec { name: "aes-128-ctr", mode: CipherMode::Ctr, key_len: 16, iv_len: 16, block_size: 1, is_aead: false }),
        "aes-192-ctr" => Some(CipherSpec { name: "aes-192-ctr", mode: CipherMode::Ctr, key_len: 24, iv_len: 16, block_size: 1, is_aead: false }),
        "aes-256-ctr" => Some(CipherSpec { name: "aes-256-ctr", mode: CipherMode::Ctr, key_len: 32, iv_len: 16, block_size: 1, is_aead: false }),
        "aes-128-cfb" => Some(CipherSpec { name: "aes-128-cfb", mode: CipherMode::Cfb, key_len: 16, iv_len: 16, block_size: 1, is_aead: false }),
        "aes-192-cfb" => Some(CipherSpec { name: "aes-192-cfb", mode: CipherMode::Cfb, key_len: 24, iv_len: 16, block_size: 1, is_aead: false }),
        "aes-256-cfb" => Some(CipherSpec { name: "aes-256-cfb", mode: CipherMode::Cfb, key_len: 32, iv_len: 16, block_size: 1, is_aead: false }),
        "aes-128-ofb" => Some(CipherSpec { name: "aes-128-ofb", mode: CipherMode::Ofb, key_len: 16, iv_len: 16, block_size: 1, is_aead: false }),
        "aes-192-ofb" => Some(CipherSpec { name: "aes-192-ofb", mode: CipherMode::Ofb, key_len: 24, iv_len: 16, block_size: 1, is_aead: false }),
        "aes-256-ofb" => Some(CipherSpec { name: "aes-256-ofb", mode: CipherMode::Ofb, key_len: 32, iv_len: 16, block_size: 1, is_aead: false }),
        "aes-128-gcm" | "id-aes128-gcm" => Some(CipherSpec { name: "aes-128-gcm", mode: CipherMode::Gcm, key_len: 16, iv_len: 12, block_size: 1, is_aead: true }),
        "aes-192-gcm" | "id-aes192-gcm" => Some(CipherSpec { name: "aes-192-gcm", mode: CipherMode::Gcm, key_len: 24, iv_len: 12, block_size: 1, is_aead: true }),
        "aes-256-gcm" | "id-aes256-gcm" => Some(CipherSpec { name: "aes-256-gcm", mode: CipherMode::Gcm, key_len: 32, iv_len: 12, block_size: 1, is_aead: true }),
        "chacha20-poly1305" => Some(CipherSpec { name: "chacha20-poly1305", mode: CipherMode::ChaCha20Poly1305, key_len: 32, iv_len: 12, block_size: 1, is_aead: true }),
        "chacha20" => Some(CipherSpec { name: "chacha20", mode: CipherMode::ChaCha20, key_len: 32, iv_len: 16, block_size: 1, is_aead: false }),
        _ => None,
    }
}

pub fn supported_ciphers() -> Vec<String> {
    [
        "aes-128-cbc", "aes-128-cfb", "aes-128-ctr", "aes-128-ecb", "aes-128-gcm", "aes-128-ofb",
        "aes-192-cbc", "aes-192-cfb", "aes-192-ctr", "aes-192-ecb", "aes-192-gcm", "aes-192-ofb",
        "aes-256-cbc", "aes-256-cfb", "aes-256-ctr", "aes-256-ecb", "aes-256-gcm", "aes-256-ofb",
        "aes128", "aes192", "aes256",
        "chacha20", "chacha20-poly1305",
        "id-aes128-GCM", "id-aes192-GCM", "id-aes256-GCM",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect()
}

struct CipherState {
    spec: CipherSpec,
    encrypt: bool,
    aes: Option<AesKey>,
    raw_key: Vec<u8>,
    iv: Vec<u8>,
    auto_padding: bool,
    buf: Vec<u8>,
    // Streaming state for CTR/CFB/OFB/GCM/ChaCha
    counter: [u8; 16],
    keystream: [u8; 16],
    ks_pos: usize,
    // AEAD state
    aad: Vec<u8>,
    auth_tag_len: usize,
    expected_tag: Option<Vec<u8>>,
    computed_tag: Option<Vec<u8>>,
    aead_ct: Vec<u8>,
    gcm_h: [u8; 16],
    gcm_j0: [u8; 16],
    chacha_pos: usize,
    finalized: bool,
}

thread_local! {
    static CIPHERS: RefCell<Handles<CipherState>> = const { RefCell::new(Handles::new()) };
}

/// What `f` does with cipher `id`; `None` when it is done and gone.
fn with_cipher<R>(id: u32, f: impl FnOnce(&mut CipherState) -> R) -> Option<R> {
    CIPHERS.with_borrow_mut(|ciphers| ciphers.get(id).map(f))
}

pub fn cipher_create(
    alg: &str,
    key: &[u8],
    iv: &[u8],
    encrypt: bool,
    auth_tag_len: i32,
) -> Result<u32, (String, String)> {
    let Some(spec) = lookup_cipher(alg) else {
        return Err(("ERR_CRYPTO_UNKNOWN_CIPHER".into(), format!("Unknown cipher: {alg}")));
    };
    if key.len() != spec.key_len {
        return Err(("ERR_CRYPTO_INVALID_KEYLEN".into(), "Invalid key length".into()));
    }
    match spec.mode {
        CipherMode::Ecb => {
            if !iv.is_empty() {
                return Err(("ERR_CRYPTO_INVALID_IV".into(), "Invalid initialization vector".into()));
            }
        }
        CipherMode::Gcm => {
            if iv.is_empty() {
                return Err(("ERR_CRYPTO_INVALID_IV".into(), "Invalid initialization vector".into()));
            }
        }
        CipherMode::ChaCha20Poly1305 => {
            if iv.len() != 12 {
                return Err(("ERR_CRYPTO_INVALID_IV".into(), "Invalid initialization vector".into()));
            }
        }
        _ => {
            if iv.len() != spec.iv_len {
                return Err(("ERR_CRYPTO_INVALID_IV".into(), "Invalid initialization vector".into()));
            }
        }
    }

    let tag_len = if spec.is_aead {
        if auth_tag_len < 0 {
            16
        } else {
            let l = auth_tag_len as usize;
            if spec.mode == CipherMode::Gcm {
                if !matches!(l, 4 | 8 | 12 | 13 | 14 | 15 | 16) {
                    return Err(("ERR_CRYPTO_INVALID_AUTH_TAG".into(), format!("Invalid authentication tag length: {l}")));
                }
            } else if l == 0 || l > 16 {
                return Err(("ERR_CRYPTO_INVALID_AUTH_TAG".into(), format!("Invalid authentication tag length: {l}")));
            }
            l
        }
    } else {
        0
    };

    let aes = match spec.mode {
        CipherMode::ChaCha20Poly1305 | CipherMode::ChaCha20 => None,
        _ => AesKey::new(key),
    };

    let mut counter = [0u8; 16];
    let mut gcm_h = [0u8; 16];
    let mut gcm_j0 = [0u8; 16];
    if spec.mode == CipherMode::Gcm {
        gcm_h = aes.as_ref().unwrap().encrypt_block(&[0u8; 16]);
        gcm_j0 = gcm_j0_init(&gcm_h, iv);
        counter = gcm_j0;
        inc32(&mut counter);
    } else if iv.len() == 16 {
        counter.copy_from_slice(iv);
    }

    let state = CipherState {
        spec,
        encrypt,
        aes,
        raw_key: key.to_vec(),
        iv: iv.to_vec(),
        auto_padding: true,
        buf: Vec::new(),
        counter,
        keystream: [0u8; 16],
        ks_pos: 16,
        aad: Vec::new(),
        auth_tag_len: tag_len,
        expected_tag: None,
        computed_tag: None,
        aead_ct: Vec::new(),
        gcm_h,
        gcm_j0,
        chacha_pos: 0,
        finalized: false,
    };
    Ok(CIPHERS.with_borrow_mut(|ciphers| ciphers.insert(state)))
}

fn gcm_j0_init(h: &[u8; 16], iv: &[u8]) -> [u8; 16] {
    gcm_j0(h, iv)
}

pub fn cipher_set_auto_padding(id: u32, auto_pad: bool) -> Result<(), String> {
    with_cipher(id, |st| set_auto_padding(st, auto_pad)).unwrap_or_else(|| Err("Cipher already finalized".into()))
}

fn set_auto_padding(st: &mut CipherState, auto_pad: bool) -> Result<(), String> {
    if st.finalized {
        return Err("Cipher already finalized".into());
    }
    st.auto_padding = auto_pad;
    Ok(())
}

pub fn cipher_set_aad(id: u32, aad: &[u8]) -> Result<(), String> {
    with_cipher(id, |st| set_aad(st, aad)).unwrap_or_else(|| Err("Cipher already finalized".into()))
}

fn set_aad(st: &mut CipherState, aad: &[u8]) -> Result<(), String> {
    if !st.spec.is_aead {
        return Err("Attempting to set AAD in unsupported state".into());
    }
    st.aad.extend_from_slice(aad);
    Ok(())
}

pub fn cipher_set_auth_tag(id: u32, tag: &[u8]) -> Result<(), (String, String)> {
    with_cipher(id, |st| set_auth_tag(st, tag)).unwrap_or_else(|| Err(("ERR_CRYPTO_INVALID_STATE".into(), "Cipher already finalized".into())))
}

fn set_auth_tag(st: &mut CipherState, tag: &[u8]) -> Result<(), (String, String)> {
    if !st.spec.is_aead || st.encrypt {
        return Err(("ERR_CRYPTO_INVALID_STATE".into(), "Attempting to set auth tag in unsupported state".into()));
    }
    if tag.len() != st.auth_tag_len && !(st.spec.mode == CipherMode::Gcm && matches!(tag.len(), 4 | 8 | 12 | 13 | 14 | 15 | 16)) {
        return Err(("ERR_CRYPTO_INVALID_AUTH_TAG".into(), format!("Invalid authentication tag length: {}", tag.len())));
    }
    st.auth_tag_len = tag.len();
    st.expected_tag = Some(tag.to_vec());
    Ok(())
}

pub fn cipher_get_auth_tag(id: u32) -> Result<Vec<u8>, String> {
    with_cipher(id, |st| get_auth_tag(st)).unwrap_or_else(|| Err("Attempting to get auth tag in unsupported state".into()))
}

fn get_auth_tag(st: &mut CipherState) -> Result<Vec<u8>, String> {
    if !st.spec.is_aead || !st.encrypt || !st.finalized {
        return Err("Attempting to get auth tag in unsupported state".into());
    }
    st.computed_tag.clone().ok_or_else(|| "Attempting to get auth tag in unsupported state".into())
}

pub fn cipher_update(id: u32, data: &[u8]) -> Result<Vec<u8>, String> {
    with_cipher(id, |st| update(st, data)).unwrap_or_else(|| Err("Cipher already finalized".into()))
}

fn update(st: &mut CipherState, data: &[u8]) -> Result<Vec<u8>, String> {
    if st.finalized {
        return Err("Cipher already finalized".into());
    }
    match st.spec.mode {
        CipherMode::Ecb => {
            let aes = st.aes.as_ref().unwrap();
            st.buf.extend_from_slice(data);
            let mut out = Vec::new();
            let keep = if !st.encrypt && st.auto_padding && st.buf.len() >= 16 && st.buf.len() % 16 == 0 {
                16
            } else {
                0
            };
            let full = (st.buf.len().saturating_sub(keep) / 16) * 16;
            for chunk in st.buf[..full].chunks_exact(16) {
                let blk: [u8; 16] = chunk.try_into().unwrap();
                let res = if st.encrypt { aes.encrypt_block(&blk) } else { aes.decrypt_block(&blk) };
                out.extend_from_slice(&res);
            }
            st.buf.drain(..full);
            Ok(out)
        }
        CipherMode::Cbc => {
            let aes = st.aes.as_ref().unwrap();
            st.buf.extend_from_slice(data);
            let mut out = Vec::new();
            let keep = if !st.encrypt && st.auto_padding && st.buf.len() >= 16 && st.buf.len() % 16 == 0 {
                16
            } else {
                0
            };
            let full = (st.buf.len().saturating_sub(keep) / 16) * 16;
            for chunk in st.buf[..full].chunks_exact(16) {
                let mut blk: [u8; 16] = chunk.try_into().unwrap();
                if st.encrypt {
                    for i in 0..16 {
                        blk[i] ^= st.counter[i];
                    }
                    let ct = aes.encrypt_block(&blk);
                    st.counter = ct;
                    out.extend_from_slice(&ct);
                } else {
                    let pt_raw = aes.decrypt_block(&blk);
                    let mut pt = [0u8; 16];
                    for i in 0..16 {
                        pt[i] = pt_raw[i] ^ st.counter[i];
                    }
                    st.counter = blk;
                    out.extend_from_slice(&pt);
                }
            }
            st.buf.drain(..full);
            Ok(out)
        }
        CipherMode::Ctr => {
            let aes = st.aes.as_ref().unwrap();
            let mut out = Vec::with_capacity(data.len());
            for &b in data {
                if st.ks_pos == 16 {
                    st.keystream = aes.encrypt_block(&st.counter);
                    inc128(&mut st.counter);
                    st.ks_pos = 0;
                }
                out.push(b ^ st.keystream[st.ks_pos]);
                st.ks_pos += 1;
            }
            Ok(out)
        }
        CipherMode::Ofb => {
            let aes = st.aes.as_ref().unwrap();
            let mut out = Vec::with_capacity(data.len());
            for &b in data {
                if st.ks_pos == 16 {
                    st.counter = aes.encrypt_block(&st.counter);
                    st.keystream = st.counter;
                    st.ks_pos = 0;
                }
                out.push(b ^ st.keystream[st.ks_pos]);
                st.ks_pos += 1;
            }
            Ok(out)
        }
        CipherMode::Cfb => {
            let aes = st.aes.as_ref().unwrap();
            let mut out = Vec::with_capacity(data.len());
            for &b in data {
                if st.ks_pos == 16 {
                    st.keystream = aes.encrypt_block(&st.counter);
                    st.ks_pos = 0;
                }
                let o = b ^ st.keystream[st.ks_pos];
                st.counter[st.ks_pos] = if st.encrypt { o } else { b };
                st.ks_pos += 1;
                out.push(o);
            }
            Ok(out)
        }
        CipherMode::Gcm => {
            let aes = st.aes.as_ref().unwrap();
            let mut out = Vec::with_capacity(data.len());
            for &b in data {
                if st.ks_pos == 16 {
                    st.keystream = aes.encrypt_block(&st.counter);
                    inc32(&mut st.counter);
                    st.ks_pos = 0;
                }
                let o = b ^ st.keystream[st.ks_pos];
                st.ks_pos += 1;
                out.push(o);
            }
            if st.encrypt {
                st.aead_ct.extend_from_slice(&out);
            } else {
                st.aead_ct.extend_from_slice(data);
            }
            Ok(out)
        }
        CipherMode::ChaCha20Poly1305 => {
            let key: [u8; 32] = st.raw_key.as_slice().try_into().unwrap();
            let nonce: [u8; 12] = st.iv.as_slice().try_into().unwrap();
            let mut out = Vec::with_capacity(data.len());
            for &b in data {
                let blk_idx = (st.chacha_pos / 64) as u32 + 1;
                let byte_idx = st.chacha_pos % 64;
                let ks = chacha20_block(&key, blk_idx, &nonce);
                out.push(b ^ ks[byte_idx]);
                st.chacha_pos += 1;
            }
            if st.encrypt {
                st.aead_ct.extend_from_slice(&out);
            } else {
                st.aead_ct.extend_from_slice(data);
            }
            Ok(out)
        }
        CipherMode::ChaCha20 => {
            let key: [u8; 32] = st.raw_key.as_slice().try_into().unwrap();
            let init_ctr = u32::from_le_bytes(st.iv[0..4].try_into().unwrap());
            let nonce: [u8; 12] = st.iv[4..16].try_into().unwrap();
            let mut out = Vec::with_capacity(data.len());
            for &b in data {
                let blk_idx = init_ctr.wrapping_add((st.chacha_pos / 64) as u32);
                let byte_idx = st.chacha_pos % 64;
                let ks = chacha20_block(&key, blk_idx, &nonce);
                out.push(b ^ ks[byte_idx]);
                st.chacha_pos += 1;
            }
            Ok(out)
        }
    }
}

pub fn cipher_final(id: u32) -> Result<Vec<u8>, String> {
    let done = with_cipher(id, |st| final_block(st)).unwrap_or_else(|| Err("Cipher already finalized".into()));
    // Only a tag is asked for after this.
    CIPHERS.with_borrow_mut(|ciphers| {
        if ciphers.get(id).is_some_and(|st| st.computed_tag.is_none()) {
            ciphers.remove(id);
        }
    });
    done
}

fn final_block(st: &mut CipherState) -> Result<Vec<u8>, String> {
    if st.finalized {
        return Err("Cipher already finalized".into());
    }
    st.finalized = true;

    match st.spec.mode {
        CipherMode::Ecb | CipherMode::Cbc => {
            let aes = st.aes.as_ref().unwrap();
            if st.encrypt {
                if st.auto_padding {
                    let pad_len = 16 - (st.buf.len() % 16);
                    st.buf.resize(st.buf.len() + pad_len, pad_len as u8);
                } else if st.buf.len() % 16 != 0 {
                    return Err("wrong final block length".into());
                }
                let mut out = Vec::new();
                for chunk in st.buf.chunks_exact(16) {
                    let mut blk: [u8; 16] = chunk.try_into().unwrap();
                    if st.spec.mode == CipherMode::Cbc {
                        for i in 0..16 {
                            blk[i] ^= st.counter[i];
                        }
                    }
                    let ct = aes.encrypt_block(&blk);
                    if st.spec.mode == CipherMode::Cbc {
                        st.counter = ct;
                    }
                    out.extend_from_slice(&ct);
                }
                st.buf.clear();
                Ok(out)
            } else {
                if st.buf.len() % 16 != 0 {
                    return Err("wrong final block length".into());
                }
                let mut out = Vec::new();
                for chunk in st.buf.chunks_exact(16) {
                    let blk: [u8; 16] = chunk.try_into().unwrap();
                    let mut pt = aes.decrypt_block(&blk);
                    if st.spec.mode == CipherMode::Cbc {
                        for i in 0..16 {
                            pt[i] ^= st.counter[i];
                        }
                        st.counter = blk;
                    }
                    out.extend_from_slice(&pt);
                }
                st.buf.clear();
                if st.auto_padding {
                    if out.is_empty() {
                        return Err("bad decrypt".into());
                    }
                    let pad = *out.last().unwrap() as usize;
                    if pad == 0 || pad > 16 || pad > out.len() {
                        return Err("bad decrypt".into());
                    }
                    for &b in &out[out.len() - pad..] {
                        if b as usize != pad {
                            return Err("bad decrypt".into());
                        }
                    }
                    out.truncate(out.len() - pad);
                }
                Ok(out)
            }
        }
        CipherMode::Gcm => {
            let aes = st.aes.as_ref().unwrap();
            let s = ghash(&st.gcm_h, &st.aad, &st.aead_ct);
            let e_j0 = aes.encrypt_block(&st.gcm_j0);
            let mut full_tag = [0u8; 16];
            for i in 0..16 {
                full_tag[i] = s[i] ^ e_j0[i];
            }
            let tag = full_tag[..st.auth_tag_len].to_vec();
            if st.encrypt {
                st.computed_tag = Some(tag);
                Ok(Vec::new())
            } else {
                let Some(exp) = &st.expected_tag else {
                    return Err("Unsupported state or unable to authenticate data".into());
                };
                if exp.len() != tag.len() {
                    return Err("Unsupported state or unable to authenticate data".into());
                }
                let mut diff = 0u8;
                for (a, b) in exp.iter().zip(tag.iter()) {
                    diff |= a ^ b;
                }
                if diff != 0 {
                    return Err("Unsupported state or unable to authenticate data".into());
                }
                Ok(Vec::new())
            }
        }
        CipherMode::ChaCha20Poly1305 => {
            let key: [u8; 32] = st.raw_key.as_slice().try_into().unwrap();
            let nonce: [u8; 12] = st.iv.as_slice().try_into().unwrap();
            let full_tag = chacha20_poly1305_tag(&key, &nonce, &st.aad, &st.aead_ct);
            let tag = full_tag[..st.auth_tag_len].to_vec();
            if st.encrypt {
                st.computed_tag = Some(tag);
                Ok(Vec::new())
            } else {
                let Some(exp) = &st.expected_tag else {
                    return Err("Unsupported state or unable to authenticate data".into());
                };
                if exp.len() != tag.len() {
                    return Err("Unsupported state or unable to authenticate data".into());
                }
                let mut diff = 0u8;
                for (a, b) in exp.iter().zip(tag.iter()) {
                    diff |= a ^ b;
                }
                if diff != 0 {
                    return Err("Unsupported state or unable to authenticate data".into());
                }
                Ok(Vec::new())
            }
        }
        CipherMode::Ctr | CipherMode::Cfb | CipherMode::Ofb | CipherMode::ChaCha20 => Ok(Vec::new()),
    }
}

// ---------------------------------------------------------------------------
// AES-OCB (RFC 7253)
// ---------------------------------------------------------------------------

fn double(block: &[u8; 16]) -> [u8; 16] {
    let value = u128::from_be_bytes(*block);
    ((value << 1) ^ (0x87 * (value >> 127))).to_be_bytes()
}

fn xor_block(a: &[u8; 16], b: &[u8; 16]) -> [u8; 16] {
    std::array::from_fn(|i| a[i] ^ b[i])
}

/// The last, short block of `data` followed by a one bit.
fn pad_block(data: &[u8]) -> [u8; 16] {
    let mut block = [0u8; 16];
    block[..data.len()].copy_from_slice(data);
    block[data.len()] = 0x80;
    block
}

/// Encrypts `data` and appends the tag, or checks the tag at its end and decrypts.
/// `None` for a key, nonce or tag length OCB has not, and for a tag that does not match.
pub(crate) fn aes_ocb(encrypt: bool, key: &[u8], nonce: &[u8], aad: &[u8], data: &[u8], tag_len: usize) -> Option<Vec<u8>> {
    if nonce.is_empty() || nonce.len() > 15 || tag_len == 0 || tag_len > 16 {
        return None;
    }
    let aes = AesKey::new(key)?;
    let (text, tag) = if encrypt {
        (data, &[][..])
    } else {
        data.split_at(data.len().checked_sub(tag_len)?)
    };

    let l_star = aes.encrypt_block(&[0; 16]);
    let l_dollar = double(&l_star);
    // L_i for every number of trailing zeros a block index can have.
    let mut l = vec![double(&l_dollar)];
    for i in 1..(usize::BITS as usize) {
        let next = double(&l[i - 1]);
        l.push(next);
    }

    let mut first = [0u8; 16];
    first[0] = ((tag_len * 8 % 128) << 1) as u8;
    first[15 - nonce.len()] |= 1;
    first[16 - nonce.len()..].copy_from_slice(nonce);
    let bottom = u32::from(first[15] & 0x3f);
    first[15] &= 0xc0;
    let top = aes.encrypt_block(&first);
    let high = u128::from_be_bytes(top);
    // Bits 1 to 64 of Ktop xored with bits 9 to 72.
    let low = ((high >> 64) as u64) ^ ((high >> 56) as u64);
    let mut offset = if bottom == 0 {
        high
    } else {
        (high << bottom) | u128::from(low >> (64 - bottom))
    }
    .to_be_bytes();

    let mut checksum = [0u8; 16];
    let mut out = Vec::with_capacity(text.len() + tag_len);
    let mut blocks = text.chunks_exact(16);
    for (index, block) in blocks.by_ref().enumerate() {
        let block: [u8; 16] = block.try_into().ok()?;
        offset = xor_block(&offset, &l[(index + 1).trailing_zeros() as usize]);
        let input = xor_block(&block, &offset);
        let result = if encrypt { aes.encrypt_block(&input) } else { aes.decrypt_block(&input) };
        let result = xor_block(&result, &offset);
        checksum = xor_block(&checksum, if encrypt { &block } else { &result });
        out.extend_from_slice(&result);
    }
    let rest = blocks.remainder();
    if !rest.is_empty() {
        offset = xor_block(&offset, &l_star);
        let pad = aes.encrypt_block(&offset);
        let start = out.len();
        out.extend(rest.iter().zip(pad).map(|(byte, pad)| byte ^ pad));
        let plain = if encrypt { rest } else { &out[start..] };
        checksum = xor_block(&checksum, &pad_block(plain));
    }

    // The hash of the associated data.
    let mut sum = [0u8; 16];
    let mut aad_offset = [0u8; 16];
    let mut blocks = aad.chunks_exact(16);
    for (index, block) in blocks.by_ref().enumerate() {
        let block: [u8; 16] = block.try_into().ok()?;
        aad_offset = xor_block(&aad_offset, &l[(index + 1).trailing_zeros() as usize]);
        sum = xor_block(&sum, &aes.encrypt_block(&xor_block(&block, &aad_offset)));
    }
    let rest = blocks.remainder();
    if !rest.is_empty() {
        aad_offset = xor_block(&aad_offset, &l_star);
        sum = xor_block(&sum, &aes.encrypt_block(&xor_block(&pad_block(rest), &aad_offset)));
    }

    let full = xor_block(&aes.encrypt_block(&xor_block(&xor_block(&checksum, &offset), &l_dollar)), &sum);
    if encrypt {
        out.extend_from_slice(&full[..tag_len]);
    } else if full[..tag_len].iter().zip(tag).fold(0, |difference, (a, b)| difference | (a ^ b)) != 0 {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn aes128_nist_vector() {
        let key = [
            0x2b, 0x7e, 0x15, 0x16, 0x28, 0xae, 0xd2, 0xa6,
            0xab, 0xf7, 0x15, 0x88, 0x09, 0xcf, 0x4f, 0x3c,
        ];
        let pt = [
            0x32, 0x43, 0xf6, 0xa8, 0x88, 0x5a, 0x30, 0x8d,
            0x31, 0x31, 0x98, 0xa2, 0xe0, 0x37, 0x07, 0x34,
        ];
        let aes = AesKey::new(&key).unwrap();
        let ct = aes.encrypt_block(&pt);
        assert_eq!(hex(&ct), "3925841d02dc09fbdc118597196a0b32");
        assert_eq!(aes.decrypt_block(&ct), pt);
    }

    #[test]
    fn sha3_and_shake_vectors() {
        assert_eq!(
            hex(&keccak_sponge(136, 0x06, b"abc", 32)),
            "3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532"
        );
        assert_eq!(
            hex(&keccak_sponge(168, 0x1f, b"", 16)),
            "7f9c2ba4e88f827d616045507605853e"
        );
    }

    #[test]
    fn aes_ocb_agrees_with_rfc_7253() {
        let bytes = |text: &str| -> Vec<u8> {
            (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
        };
        let key = bytes("000102030405060708090a0b0c0d0e0f");
        let empty = aes_ocb(true, &key, &bytes("bbaa99887766554433221100"), b"", b"", 16).unwrap();
        assert_eq!(hex(&empty), "785407bfffc8ad9edcc5520ac9111ee6");
        let nonce = bytes("bbaa99887766554433221101");
        let data = bytes("0001020304050607");
        let sealed = aes_ocb(true, &key, &nonce, &data, &data, 16).unwrap();
        assert_eq!(hex(&sealed), "6820b3657b6f615a5725bda0d3b4eb3a257c9af1f8f03009");
        assert_eq!(aes_ocb(false, &key, &nonce, &data, &sealed, 16), Some(data));
        assert_eq!(aes_ocb(false, &key, &nonce, b"", &sealed, 16), None);
    }

    #[test]
    fn chacha20_poly1305_roundtrip() {
        let key = [0x42u8; 32];
        let iv = [0x24u8; 12];
        let enc = cipher_create("chacha20-poly1305", &key, &iv, true, 16).unwrap();
        cipher_set_aad(enc, b"header").unwrap();
        let mut ct = cipher_update(enc, b"hello vela crypto!").unwrap();
        ct.extend_from_slice(&cipher_final(enc).unwrap());
        let tag = cipher_get_auth_tag(enc).unwrap();

        let dec = cipher_create("chacha20-poly1305", &key, &iv, false, 16).unwrap();
        cipher_set_aad(dec, b"header").unwrap();
        cipher_set_auth_tag(dec, &tag).unwrap();
        let mut pt = cipher_update(dec, &ct).unwrap();
        pt.extend_from_slice(&cipher_final(dec).unwrap());
        assert_eq!(pt, b"hello vela crypto!");
    }
}
