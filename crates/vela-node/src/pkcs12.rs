//! Pure safe Rust PKCS#12 (PFX, RFC 7292) parser backing `node:tls` `pfx` option.
//!
//! Supports:
//! - Classic PKCS#12 MAC (SHA-1/SHA-256/SHA-384/SHA-512) and PBMAC1 (PBKDF2 + HMAC)
//! - `pbeWithSHA1And3-KeyTripleDES-CBC` / `pbeWithSHA1And2-KeyTripleDES-CBC`
//! - `PBES2` (`PBKDF2` + `AES-128/192/256-CBC` / `DES-EDE3-CBC`)
//! - `certBag` (X.509), `pkcs8ShroudedKeyBag`, and unencrypted `keyBag`
//! - Exact Node.js / OpenSSL 3 error semantics for legacy RC2/RC4 PFX and missing private keys.

use crate::crypto::{HashAlg, hmac, pbkdf2};
use crate::crypto_cipher::{cipher_create, cipher_final, cipher_update};
use crate::crypto_x509::{
    check_private_key, decode_oid, encode_pem, parse_cert_der, parse_private_key_and_spki,
    parse_tlv,
};

// ---------------------------------------------------------------------------
// Pure Rust DES / 3DES-CBC (FIPS 46-3) for PKCS#12 3DES-CBC bags
// ---------------------------------------------------------------------------

const IP: [u8; 64] = [
    58, 50, 42, 34, 26, 18, 10, 2, 60, 52, 44, 36, 28, 20, 12, 4,
    62, 54, 46, 38, 30, 22, 14, 6, 64, 56, 48, 40, 32, 24, 16, 8,
    57, 49, 41, 33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3,
    61, 53, 45, 37, 29, 21, 13, 5, 63, 55, 47, 39, 31, 23, 15, 7,
];

const FP: [u8; 64] = [
    40, 8, 48, 16, 56, 24, 64, 32, 39, 7, 47, 15, 55, 23, 63, 31,
    38, 6, 46, 14, 54, 22, 62, 30, 37, 5, 45, 13, 53, 21, 61, 29,
    36, 4, 44, 12, 52, 20, 60, 28, 35, 3, 43, 11, 51, 19, 59, 27,
    34, 2, 42, 10, 50, 18, 58, 26, 33, 1, 41, 9, 49, 17, 57, 25,
];

const E_BIT: [u8; 48] = [
    32, 1, 2, 3, 4, 5, 4, 5, 6, 7, 8, 9,
    8, 9, 10, 11, 12, 13, 12, 13, 14, 15, 16, 17,
    16, 17, 18, 19, 20, 21, 20, 21, 22, 23, 24, 25,
    24, 25, 26, 27, 28, 29, 28, 29, 30, 31, 32, 1,
];

const P_BOX: [u8; 32] = [
    16, 7, 20, 21, 29, 12, 28, 17, 1, 15, 23, 26, 5, 18, 31, 10,
    2, 8, 24, 14, 32, 27, 3, 9, 19, 13, 30, 6, 22, 11, 4, 25,
];

const PC1: [u8; 56] = [
    57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18,
    10, 2, 59, 51, 43, 35, 27, 19, 11, 3, 60, 52, 44, 36,
    63, 55, 47, 39, 31, 23, 15, 7, 62, 54, 46, 38, 30, 22,
    14, 6, 61, 53, 45, 37, 29, 21, 13, 5, 28, 20, 12, 4,
];

const PC2: [u8; 48] = [
    14, 17, 11, 24, 1, 5, 3, 28, 15, 6, 21, 10,
    23, 19, 12, 4, 26, 8, 16, 7, 27, 20, 13, 2,
    41, 52, 31, 37, 47, 55, 30, 40, 51, 45, 33, 48,
    44, 49, 39, 56, 34, 53, 46, 42, 50, 36, 29, 32,
];

const SHIFTS: [u32; 16] = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1];

const SBOX: [[u8; 64]; 8] = [
    [
        14, 4, 13, 1, 2, 15, 11, 8, 3, 10, 6, 12, 5, 9, 0, 7,
        0, 15, 7, 4, 14, 2, 13, 1, 10, 6, 12, 11, 9, 5, 3, 8,
        4, 1, 14, 8, 13, 6, 2, 11, 15, 12, 9, 7, 3, 10, 5, 0,
        15, 12, 8, 2, 4, 9, 1, 7, 5, 11, 3, 14, 10, 0, 6, 13,
    ],
    [
        15, 1, 8, 14, 6, 11, 3, 4, 9, 7, 2, 13, 12, 0, 5, 10,
        3, 13, 4, 7, 15, 2, 8, 14, 12, 0, 1, 10, 6, 9, 11, 5,
        0, 14, 7, 11, 10, 4, 13, 1, 5, 8, 12, 6, 9, 3, 2, 15,
        13, 8, 10, 1, 3, 15, 4, 2, 11, 6, 7, 12, 0, 5, 14, 9,
    ],
    [
        10, 0, 9, 14, 6, 3, 15, 5, 1, 13, 12, 7, 11, 4, 2, 8,
        13, 7, 0, 9, 3, 4, 6, 10, 2, 8, 5, 14, 12, 11, 15, 1,
        13, 6, 4, 9, 8, 15, 3, 0, 11, 1, 2, 12, 5, 10, 14, 7,
        1, 10, 13, 0, 6, 9, 8, 7, 4, 15, 14, 3, 11, 5, 2, 12,
    ],
    [
        7, 13, 14, 3, 0, 6, 9, 10, 1, 2, 8, 5, 11, 12, 4, 15,
        13, 8, 11, 5, 6, 15, 0, 3, 4, 7, 2, 12, 1, 10, 14, 9,
        10, 6, 9, 0, 12, 11, 7, 13, 15, 1, 3, 14, 5, 2, 8, 4,
        3, 15, 0, 6, 10, 1, 13, 8, 9, 4, 5, 11, 12, 7, 2, 14,
    ],
    [
        2, 12, 4, 1, 7, 10, 11, 6, 8, 5, 3, 15, 13, 0, 14, 9,
        14, 11, 2, 12, 4, 7, 13, 1, 5, 0, 15, 10, 3, 9, 8, 6,
        4, 2, 1, 11, 10, 13, 7, 8, 15, 9, 12, 5, 6, 3, 0, 14,
        11, 8, 12, 7, 1, 14, 2, 13, 6, 15, 0, 9, 10, 4, 5, 3,
    ],
    [
        12, 1, 10, 15, 9, 2, 6, 8, 0, 13, 3, 4, 14, 7, 5, 11,
        10, 15, 4, 2, 7, 12, 9, 5, 6, 1, 13, 14, 0, 11, 3, 8,
        9, 14, 15, 5, 2, 8, 12, 3, 7, 0, 4, 10, 1, 13, 11, 6,
        4, 3, 2, 12, 9, 5, 15, 10, 11, 14, 1, 7, 6, 0, 8, 13,
    ],
    [
        4, 11, 2, 14, 15, 0, 8, 13, 3, 12, 9, 7, 5, 10, 6, 1,
        13, 0, 11, 7, 4, 9, 1, 10, 14, 3, 5, 12, 2, 15, 8, 6,
        1, 4, 11, 13, 12, 3, 7, 14, 10, 15, 6, 8, 0, 5, 9, 2,
        6, 11, 13, 8, 1, 4, 10, 7, 9, 5, 0, 15, 14, 2, 3, 12,
    ],
    [
        13, 2, 8, 4, 6, 15, 11, 1, 10, 9, 3, 14, 5, 0, 12, 7,
        1, 15, 13, 8, 10, 3, 7, 4, 12, 5, 6, 11, 0, 14, 9, 2,
        7, 11, 4, 1, 9, 12, 14, 2, 0, 6, 10, 13, 15, 3, 5, 8,
        2, 1, 14, 7, 4, 10, 8, 13, 15, 12, 9, 0, 3, 5, 6, 11,
    ],
];

fn permute(val: u64, in_bits: usize, table: &[u8]) -> u64 {
    let mut out = 0u64;
    for &pos in table {
        let bit = (val >> (in_bits - pos as usize)) & 1;
        out = (out << 1) | bit;
    }
    out
}

fn des_subkeys(key: [u8; 8]) -> [u64; 16] {
    let k64 = u64::from_be_bytes(key);
    let k56 = permute(k64, 64, &PC1);
    let mut c = ((k56 >> 28) & 0x0fff_ffff) as u32;
    let mut d = (k56 & 0x0fff_ffff) as u32;
    let mut subkeys = [0u64; 16];
    for i in 0..16 {
        let s = SHIFTS[i];
        c = ((c << s) | (c >> (28 - s))) & 0x0fff_ffff;
        d = ((d << s) | (d >> (28 - s))) & 0x0fff_ffff;
        let cd = ((c as u64) << 28) | (d as u64);
        subkeys[i] = permute(cd, 56, &PC2);
    }
    subkeys
}

fn des_block(block: u64, subkeys: &[u64; 16], decrypt: bool) -> u64 {
    let ip = permute(block, 64, &IP);
    let mut l = (ip >> 32) as u32;
    let mut r = ip as u32;
    for round in 0..16 {
        let k = if decrypt {
            subkeys[15 - round]
        } else {
            subkeys[round]
        };
        let er = permute(r as u64, 32, &E_BIT) ^ k;
        let mut s_out = 0u32;
        for box_idx in 0..8 {
            let chunk = ((er >> (42 - box_idx * 6)) & 0x3f) as usize;
            let row = ((chunk & 0x20) >> 4) | (chunk & 0x01);
            let col = (chunk >> 1) & 0x0f;
            let val = SBOX[box_idx][row * 16 + col] as u32;
            s_out = (s_out << 4) | val;
        }
        let f = permute(s_out as u64, 32, &P_BOX) as u32;
        let new_r = l ^ f;
        l = r;
        r = new_r;
    }
    let pre_fp = ((r as u64) << 32) | (l as u64);
    permute(pre_fp, 64, &FP)
}

fn des_ede3_cbc_decrypt(key24: &[u8], iv8: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    if key24.len() != 24 || iv8.len() != 8 || ciphertext.is_empty() || ciphertext.len() % 8 != 0 {
        return Err("Invalid 3DES-CBC parameters or ciphertext length".to_string());
    }
    let k1 = des_subkeys(key24[0..8].try_into().unwrap());
    let k2 = des_subkeys(key24[8..16].try_into().unwrap());
    let k3 = des_subkeys(key24[16..24].try_into().unwrap());
    let mut prev = u64::from_be_bytes(iv8.try_into().unwrap());
    let mut out = Vec::with_capacity(ciphertext.len());
    for chunk in ciphertext.chunks_exact(8) {
        let ct = u64::from_be_bytes(chunk.try_into().unwrap());
        let step1 = des_block(ct, &k3, true);
        let step2 = des_block(step1, &k2, false);
        let step3 = des_block(step2, &k1, true);
        let pt = step3 ^ prev;
        out.extend_from_slice(&pt.to_be_bytes());
        prev = ct;
    }
    pkcs7_unpad(&mut out, 8)?;
    Ok(out)
}

fn pkcs7_unpad(buf: &mut Vec<u8>, block_size: usize) -> Result<(), String> {
    let Some(&pad) = buf.last() else {
        return Err("Empty decrypted data".to_string());
    };
    let p = pad as usize;
    if p == 0 || p > block_size || p > buf.len() {
        return Err("Invalid PKCS#7 padding (wrong passphrase?)".to_string());
    }
    for &b in &buf[buf.len() - p..] {
        if b != pad {
            return Err("Invalid PKCS#7 padding (wrong passphrase?)".to_string());
        }
    }
    buf.truncate(buf.len() - p);
    Ok(())
}

// ---------------------------------------------------------------------------
// PKCS#12 KDF (RFC 7292 Appendix B)
// ---------------------------------------------------------------------------

fn encode_bmp_password(pass: &str, empty_as_null: bool) -> Vec<u8> {
    if pass.is_empty() && empty_as_null {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(pass.len() * 2 + 2);
    for u in pass.encode_utf16() {
        out.extend_from_slice(&u.to_be_bytes());
    }
    out.push(0);
    out.push(0);
    out
}

fn add_be_in_place(a: &mut [u8], b: &[u8]) {
    let mut carry = 1u16; // B + 1
    for i in (0..a.len()).rev() {
        let sum = a[i] as u16 + b[i] as u16 + carry;
        a[i] = (sum & 0xff) as u8;
        carry = sum >> 8;
    }
}

fn pkcs12_kdf(
    alg: HashAlg,
    id: u8,
    pass_bmp: &[u8],
    salt: &[u8],
    iterations: u32,
    out_len: usize,
) -> Vec<u8> {
    let v = alg.block_size();
    let d = vec![id; v];

    let s_len = if salt.is_empty() {
        0
    } else {
        salt.len().div_ceil(v) * v
    };
    let mut s = Vec::with_capacity(s_len);
    for i in 0..s_len {
        s.push(salt[i % salt.len()]);
    }

    let p_len = if pass_bmp.is_empty() {
        0
    } else {
        pass_bmp.len().div_ceil(v) * v
    };
    let mut p = Vec::with_capacity(p_len);
    for i in 0..p_len {
        p.push(pass_bmp[i % pass_bmp.len()]);
    }

    let mut i_buf = Vec::with_capacity(s.len() + p.len());
    i_buf.extend_from_slice(&s);
    i_buf.extend_from_slice(&p);

    let mut out = Vec::with_capacity(out_len);
    while out.len() < out_len {
        let mut msg = Vec::with_capacity(d.len() + i_buf.len());
        msg.extend_from_slice(&d);
        msg.extend_from_slice(&i_buf);
        let mut a = alg.digest(&msg);
        for _ in 1..iterations.max(1) {
            a = alg.digest(&a);
        }
        out.extend_from_slice(&a);
        if out.len() >= out_len {
            break;
        }
        let mut b = Vec::with_capacity(v);
        for j in 0..v {
            b.push(a[j % a.len()]);
        }
        for chunk in i_buf.chunks_exact_mut(v) {
            add_be_in_place(chunk, &b);
        }
    }
    out.truncate(out_len);
    out
}

// ---------------------------------------------------------------------------
// ASN.1 / BER OCTET STRING helper (handles both primitive and constructed)
// ---------------------------------------------------------------------------

fn parse_octet_string_value(input: &[u8]) -> Option<Vec<u8>> {
    let (tag, _, content, _) = parse_tlv(input)?;
    if tag == 0x04 {
        return Some(content.to_vec());
    }
    if tag == 0x24 {
        // Constructed OCTET STRING: concatenate inner OCTET STRING chunks
        let mut out = Vec::new();
        let mut cur = content;
        while !cur.is_empty() {
            let (itag, _, icontent, rest) = parse_tlv(cur)?;
            cur = rest;
            if itag == 0x04 {
                out.extend_from_slice(icontent);
            }
        }
        return Some(out);
    }
    None
}

fn parse_uint(bytes: &[u8]) -> Option<u32> {
    let mut val = 0u64;
    for &b in bytes {
        val = val.checked_shl(8)?.checked_add(b as u64)?;
    }
    u32::try_from(val).ok()
}

fn hash_alg_from_oid(oid: &str) -> Option<HashAlg> {
    match oid {
        "1.3.14.3.2.26" => Some(HashAlg::Sha1),
        "2.16.840.1.101.3.4.2.1" => Some(HashAlg::Sha256),
        "2.16.840.1.101.3.4.2.2" => Some(HashAlg::Sha384),
        "2.16.840.1.101.3.4.2.3" => Some(HashAlg::Sha512),
        "1.2.840.113549.2.7" => Some(HashAlg::Sha1),    // hmacWithSHA1
        "1.2.840.113549.2.9" => Some(HashAlg::Sha256),  // hmacWithSHA256
        "1.2.840.113549.2.10" => Some(HashAlg::Sha384), // hmacWithSHA384
        "1.2.840.113549.2.11" => Some(HashAlg::Sha512), // hmacWithSHA512
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Decryption of PKCS#12 PBE & PBES2
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub(crate) struct PfxError {
    pub(crate) code: String,
    pub(crate) message: String,
}

impl PfxError {
    fn unsupported() -> Self {
        Self {
            code: "ERR_CRYPTO_UNSUPPORTED_OPERATION".to_string(),
            message: "Unsupported PKCS12 PFX data".to_string(),
        }
    }
    fn msg(message: impl Into<String>) -> Self {
        Self {
            code: String::new(),
            message: message.into(),
        }
    }
}

fn decrypt_algorithm(
    alg_seq: &[u8],
    ciphertext: &[u8],
    passphrase: &str,
) -> Result<Vec<u8>, PfxError> {
    let (0x06, _, oid_bytes, params) =
        parse_tlv(alg_seq).ok_or_else(|| PfxError::msg("Invalid encryption AlgorithmIdentifier"))?
    else {
        return Err(PfxError::msg("Invalid encryption AlgorithmIdentifier"));
    };
    let oid = decode_oid(oid_bytes).ok_or_else(|| PfxError::msg("Invalid encryption OID"))?;

    match oid.as_str() {
        // pbeWithSHA1And3-KeyTripleDES-CBC
        "1.2.840.113549.1.12.1.3" => {
            let (salt, iter) = parse_pkcs12_pbe_params(params)?;
            let bmp = encode_bmp_password(passphrase, false);
            let key = pkcs12_kdf(HashAlg::Sha1, 1, &bmp, &salt, iter, 24);
            let iv = pkcs12_kdf(HashAlg::Sha1, 2, &bmp, &salt, iter, 8);
            match des_ede3_cbc_decrypt(&key, &iv, ciphertext) {
                Ok(pt) => Ok(pt),
                Err(_) if passphrase.is_empty() => {
                    let bmp_null = encode_bmp_password(passphrase, true);
                    let key = pkcs12_kdf(HashAlg::Sha1, 1, &bmp_null, &salt, iter, 24);
                    let iv = pkcs12_kdf(HashAlg::Sha1, 2, &bmp_null, &salt, iter, 8);
                    des_ede3_cbc_decrypt(&key, &iv, ciphertext).map_err(PfxError::msg)
                }
                Err(e) => Err(PfxError::msg(e)),
            }
        }
        // pbeWithSHA1And2-KeyTripleDES-CBC
        "1.2.840.113549.1.12.1.4" => {
            let (salt, iter) = parse_pkcs12_pbe_params(params)?;
            let bmp = encode_bmp_password(passphrase, false);
            let k16 = pkcs12_kdf(HashAlg::Sha1, 1, &bmp, &salt, iter, 16);
            let mut key24 = Vec::with_capacity(24);
            key24.extend_from_slice(&k16);
            key24.extend_from_slice(&k16[0..8]);
            let iv = pkcs12_kdf(HashAlg::Sha1, 2, &bmp, &salt, iter, 8);
            des_ede3_cbc_decrypt(&key24, &iv, ciphertext).map_err(PfxError::msg)
        }
        // Legacy RC2 / RC4 PKCS#12 PBE algorithms -> OpenSSL 3 rejects as unsupported
        "1.2.840.113549.1.12.1.1"
        | "1.2.840.113549.1.12.1.2"
        | "1.2.840.113549.1.12.1.5"
        | "1.2.840.113549.1.12.1.6" => Err(PfxError::unsupported()),
        // PBES2 (RFC 8018)
        "1.2.840.113549.1.5.13" => decrypt_pbes2(params, ciphertext, passphrase),
        _ => Err(PfxError::unsupported()),
    }
}

fn parse_pkcs12_pbe_params(params: &[u8]) -> Result<(Vec<u8>, u32), PfxError> {
    let (0x30, _, seq, _) =
        parse_tlv(params).ok_or_else(|| PfxError::msg("Invalid pkcs12PbeParams"))?
    else {
        return Err(PfxError::msg("Invalid pkcs12PbeParams"));
    };
    let (0x04, _, salt, rest) =
        parse_tlv(seq).ok_or_else(|| PfxError::msg("Invalid PBE salt"))?
    else {
        return Err(PfxError::msg("Invalid PBE salt"));
    };
    let iter = if let Some((0x02, _, iter_bytes, _)) = parse_tlv(rest) {
        parse_uint(iter_bytes).unwrap_or(1)
    } else {
        1
    };
    Ok((salt.to_vec(), iter))
}

fn decrypt_pbes2(params: &[u8], ciphertext: &[u8], passphrase: &str) -> Result<Vec<u8>, PfxError> {
    let (0x30, _, seq, _) = parse_tlv(params).ok_or_else(|| PfxError::msg("Invalid PBES2 params"))?
    else {
        return Err(PfxError::msg("Invalid PBES2 params"));
    };
    let (0x30, _, kdf_seq, after_kdf) =
        parse_tlv(seq).ok_or_else(|| PfxError::msg("Invalid PBES2 KDF"))?
    else {
        return Err(PfxError::msg("Invalid PBES2 KDF"));
    };
    let (0x30, _, enc_seq, _) =
        parse_tlv(after_kdf).ok_or_else(|| PfxError::msg("Invalid PBES2 encScheme"))?
    else {
        return Err(PfxError::msg("Invalid PBES2 encScheme"));
    };

    // Parse encScheme first so we know key length
    let (0x06, _, enc_oid_bytes, enc_params) =
        parse_tlv(enc_seq).ok_or_else(|| PfxError::msg("Invalid PBES2 enc OID"))?
    else {
        return Err(PfxError::msg("Invalid PBES2 enc OID"));
    };
    let enc_oid = decode_oid(enc_oid_bytes).ok_or_else(|| PfxError::msg("Invalid enc OID"))?;
    let (cipher_name, key_len): (&str, usize) = match enc_oid.as_str() {
        "2.16.840.1.101.3.4.1.2" => ("aes-128-cbc", 16),
        "2.16.840.1.101.3.4.1.22" => ("aes-192-cbc", 24),
        "2.16.840.1.101.3.4.1.42" => ("aes-256-cbc", 32),
        "1.2.840.113549.3.7" => ("des-ede3-cbc", 24),
        _ => return Err(PfxError::unsupported()),
    };
    let (0x04, _, iv, _) = parse_tlv(enc_params).ok_or_else(|| PfxError::msg("Invalid PBES2 IV"))?
    else {
        return Err(PfxError::msg("Invalid PBES2 IV"));
    };

    // Parse PBKDF2
    let (0x06, _, kdf_oid_bytes, kdf_params) =
        parse_tlv(kdf_seq).ok_or_else(|| PfxError::msg("Invalid PBES2 KDF OID"))?
    else {
        return Err(PfxError::msg("Invalid PBES2 KDF OID"));
    };
    let kdf_oid = decode_oid(kdf_oid_bytes).ok_or_else(|| PfxError::msg("Invalid KDF OID"))?;
    if kdf_oid != "1.2.840.113549.1.5.12" {
        return Err(PfxError::unsupported());
    }
    let (salt, iter, prf_alg, explicit_klen) = parse_pbkdf2_params(kdf_params)?;
    let derived = pbkdf2(
        prf_alg,
        passphrase.as_bytes(),
        &salt,
        iter,
        explicit_klen.unwrap_or(key_len),
    );

    if cipher_name == "des-ede3-cbc" {
        return des_ede3_cbc_decrypt(&derived[..24], iv, ciphertext).map_err(PfxError::msg);
    }

    let id = cipher_create(cipher_name, &derived[..key_len], iv, false, -1)
        .map_err(|(_, m)| PfxError::msg(m))?;
    let mut pt = cipher_update(id, ciphertext).map_err(PfxError::msg)?;
    let tail = cipher_final(id).map_err(PfxError::msg)?;
    pt.extend_from_slice(&tail);
    Ok(pt)
}

fn parse_pbkdf2_params(params: &[u8]) -> Result<(Vec<u8>, u32, HashAlg, Option<usize>), PfxError> {
    let (0x30, _, seq, _) =
        parse_tlv(params).ok_or_else(|| PfxError::msg("Invalid PBKDF2 params"))?
    else {
        return Err(PfxError::msg("Invalid PBKDF2 params"));
    };
    let (0x04, _, salt, mut rest) =
        parse_tlv(seq).ok_or_else(|| PfxError::msg("Invalid PBKDF2 salt"))?
    else {
        return Err(PfxError::msg("Invalid PBKDF2 salt"));
    };
    let (0x02, _, iter_bytes, next) =
        parse_tlv(rest).ok_or_else(|| PfxError::msg("Invalid PBKDF2 iterations"))?
    else {
        return Err(PfxError::msg("Invalid PBKDF2 iterations"));
    };
    let iter = parse_uint(iter_bytes).ok_or_else(|| PfxError::msg("Invalid PBKDF2 iterations"))?;
    rest = next;

    let mut key_len: Option<usize> = None;
    let mut prf_alg = HashAlg::Sha1; // RFC 8018 default PRF is hmacWithSHA1
    if let Some((0x02, _, klen_bytes, next)) = parse_tlv(rest) {
        key_len = parse_uint(klen_bytes).map(|v| v as usize);
        rest = next;
    }
    if let Some((0x30, _, prf_seq, _)) = parse_tlv(rest)
        && let Some((0x06, _, prf_oid_bytes, _)) = parse_tlv(prf_seq)
        && let Some(prf_oid) = decode_oid(prf_oid_bytes)
        && let Some(alg) = hash_alg_from_oid(&prf_oid)
    {
        prf_alg = alg;
    }
    Ok((salt.to_vec(), iter, prf_alg, key_len))
}

// ---------------------------------------------------------------------------
// MAC Verification (Classic PKCS#12 MAC + PBMAC1)
// ---------------------------------------------------------------------------

fn verify_mac(mac_data_seq: &[u8], auth_safe_bytes: &[u8], passphrase: &str) -> Result<(), PfxError> {
    // MacData ::= SEQUENCE { mac DigestInfo, macSalt OCTET STRING, iterations INTEGER DEFAULT 1 }
    let (0x30, _, digest_info, rest) =
        parse_tlv(mac_data_seq).ok_or_else(|| PfxError::msg("Invalid MacData DigestInfo"))?
    else {
        return Err(PfxError::msg("Invalid MacData DigestInfo"));
    };
    let (0x04, _, mac_salt, rest) =
        parse_tlv(rest).ok_or_else(|| PfxError::msg("Invalid MacData salt"))?
    else {
        return Err(PfxError::msg("Invalid MacData salt"));
    };
    let iterations = if let Some((0x02, _, iter_bytes, _)) = parse_tlv(rest) {
        parse_uint(iter_bytes).unwrap_or(1)
    } else {
        1
    };

    // DigestInfo ::= SEQUENCE { digestAlgorithm AlgorithmIdentifier, digest OCTET STRING }
    let (0x30, _, alg_seq, after_alg) =
        parse_tlv(digest_info).ok_or_else(|| PfxError::msg("Invalid MAC digestAlgorithm"))?
    else {
        return Err(PfxError::msg("Invalid MAC digestAlgorithm"));
    };
    let (0x04, _, expected_mac, _) =
        parse_tlv(after_alg).ok_or_else(|| PfxError::msg("Invalid MAC digest"))?
    else {
        return Err(PfxError::msg("Invalid MAC digest"));
    };
    let (0x06, _, alg_oid_bytes, alg_params) =
        parse_tlv(alg_seq).ok_or_else(|| PfxError::msg("Invalid MAC algorithm OID"))?
    else {
        return Err(PfxError::msg("Invalid MAC algorithm OID"));
    };
    let alg_oid = decode_oid(alg_oid_bytes).ok_or_else(|| PfxError::msg("Invalid MAC OID"))?;

    if alg_oid == "1.2.840.113549.1.5.14" {
        // PBMAC1 (RFC 8018 / RFC 9579)
        let (0x30, _, pbmac_seq, _) =
            parse_tlv(alg_params).ok_or_else(|| PfxError::msg("Invalid PBMAC1 params"))?
        else {
            return Err(PfxError::msg("Invalid PBMAC1 params"));
        };
        let (0x30, _, kdf_seq, after_kdf) =
            parse_tlv(pbmac_seq).ok_or_else(|| PfxError::msg("Invalid PBMAC1 KDF"))?
        else {
            return Err(PfxError::msg("Invalid PBMAC1 KDF"));
        };
        let (0x30, _, auth_seq, _) =
            parse_tlv(after_kdf).ok_or_else(|| PfxError::msg("Invalid PBMAC1 authScheme"))?
        else {
            return Err(PfxError::msg("Invalid PBMAC1 authScheme"));
        };
        let (0x06, _, kdf_oid_bytes, kdf_params) =
            parse_tlv(kdf_seq).ok_or_else(|| PfxError::msg("Invalid PBMAC1 KDF OID"))?
        else {
            return Err(PfxError::msg("Invalid PBMAC1 KDF OID"));
        };
        if decode_oid(kdf_oid_bytes).as_deref() != Some("1.2.840.113549.1.5.12") {
            return Err(PfxError::unsupported());
        }
        let (salt, iter, prf_alg, klen) = parse_pbkdf2_params(kdf_params)?;
        let (0x06, _, auth_oid_bytes, _) =
            parse_tlv(auth_seq).ok_or_else(|| PfxError::msg("Invalid PBMAC1 auth OID"))?
        else {
            return Err(PfxError::msg("Invalid PBMAC1 auth OID"));
        };
        let auth_oid =
            decode_oid(auth_oid_bytes).ok_or_else(|| PfxError::msg("Invalid PBMAC1 auth OID"))?;
        let mac_alg = hash_alg_from_oid(&auth_oid).ok_or_else(PfxError::unsupported)?;
        let key_len = klen.unwrap_or(expected_mac.len());
        let key = pbkdf2(prf_alg, passphrase.as_bytes(), &salt, iter, key_len);
        let computed = hmac(mac_alg, &key, auth_safe_bytes);
        if computed.as_slice() != expected_mac {
            return Err(PfxError::msg("mac verify failure"));
        }
        return Ok(());
    }

    let mac_alg = hash_alg_from_oid(&alg_oid).ok_or_else(PfxError::unsupported)?;
    let bmp = encode_bmp_password(passphrase, false);
    let mac_key = pkcs12_kdf(mac_alg, 3, &bmp, mac_salt, iterations, expected_mac.len());
    let computed = hmac(mac_alg, &mac_key, auth_safe_bytes);
    if computed.as_slice() == expected_mac {
        return Ok(());
    }
    if passphrase.is_empty() {
        let bmp_null = encode_bmp_password(passphrase, true);
        let mac_key = pkcs12_kdf(mac_alg, 3, &bmp_null, mac_salt, iterations, expected_mac.len());
        let computed = hmac(mac_alg, &mac_key, auth_safe_bytes);
        if computed.as_slice() == expected_mac {
            return Ok(());
        }
    }
    Err(PfxError::msg("mac verify failure"))
}

// ---------------------------------------------------------------------------
// SafeBag extraction & PFX assembly
// ---------------------------------------------------------------------------

struct BagCert {
    der: Vec<u8>,
    local_key_id: Option<Vec<u8>>,
}

struct BagKey {
    pkcs8_der: Vec<u8>,
    local_key_id: Option<Vec<u8>>,
}

fn parse_bag_local_key_id(attrs_rest: &[u8]) -> Option<Vec<u8>> {
    if attrs_rest.is_empty() {
        return None;
    }
    let (0x31, _, mut set_content, _) = parse_tlv(attrs_rest)? else {
        return None;
    };
    while !set_content.is_empty() {
        let (0x30, _, attr_seq, rest) = parse_tlv(set_content)? else {
            break;
        };
        set_content = rest;
        let (0x06, _, oid_bytes, after_oid) = parse_tlv(attr_seq)? else {
            continue;
        };
        if decode_oid(oid_bytes).as_deref() == Some("1.2.840.113549.1.9.21") {
            // localKeyId: SET OF OCTET STRING
            if let Some((0x31, _, set_val, _)) = parse_tlv(after_oid)
                && let Some((0x04, _, id_bytes, _)) = parse_tlv(set_val)
            {
                return Some(id_bytes.to_vec());
            }
        }
    }
    None
}

fn parse_safe_bags(
    safe_contents_der: &[u8],
    passphrase: &str,
    certs: &mut Vec<BagCert>,
    keys: &mut Vec<BagKey>,
) -> Result<(), PfxError> {
    let (0x30, _, mut bags, _) =
        parse_tlv(safe_contents_der).ok_or_else(|| PfxError::msg("Invalid SafeContents"))?
    else {
        return Err(PfxError::msg("Invalid SafeContents"));
    };
    while !bags.is_empty() {
        let (0x30, _, bag_seq, rest) =
            parse_tlv(bags).ok_or_else(|| PfxError::msg("Invalid SafeBag"))?
        else {
            return Err(PfxError::msg("Invalid SafeBag"));
        };
        bags = rest;
        let (0x06, _, bag_oid_bytes, after_oid) =
            parse_tlv(bag_seq).ok_or_else(|| PfxError::msg("Invalid SafeBag OID"))?
        else {
            return Err(PfxError::msg("Invalid SafeBag OID"));
        };
        let bag_oid = decode_oid(bag_oid_bytes).ok_or_else(|| PfxError::msg("Invalid bag OID"))?;
        let (0xA0, _, bag_val, after_val) =
            parse_tlv(after_oid).ok_or_else(|| PfxError::msg("Invalid SafeBag value"))?
        else {
            return Err(PfxError::msg("Invalid SafeBag value"));
        };
        let local_key_id = parse_bag_local_key_id(after_val);

        match bag_oid.as_str() {
            // keyBag: unencrypted PKCS#8 PrivateKeyInfo
            "1.2.840.113549.1.12.10.1.1" => {
                keys.push(BagKey {
                    pkcs8_der: bag_val.to_vec(),
                    local_key_id,
                });
            }
            // pkcs8ShroudedKeyBag: EncryptedPrivateKeyInfo
            "1.2.840.113549.1.12.10.1.2" => {
                let (0x30, _, epki_seq, _) = parse_tlv(bag_val)
                    .ok_or_else(|| PfxError::msg("Invalid EncryptedPrivateKeyInfo"))?
                else {
                    return Err(PfxError::msg("Invalid EncryptedPrivateKeyInfo"));
                };
                let (0x30, _, alg_seq, after_alg) = parse_tlv(epki_seq)
                    .ok_or_else(|| PfxError::msg("Invalid EncryptedPrivateKeyInfo alg"))?
                else {
                    return Err(PfxError::msg("Invalid EncryptedPrivateKeyInfo alg"));
                };
                let ct = parse_octet_string_value(after_alg)
                    .ok_or_else(|| PfxError::msg("Invalid EncryptedPrivateKeyInfo data"))?;
                let pkcs8 = decrypt_algorithm(alg_seq, &ct, passphrase)?;
                keys.push(BagKey {
                    pkcs8_der: pkcs8,
                    local_key_id,
                });
            }
            // certBag: SEQUENCE { certId OID, [0] EXPLICIT certValue }
            "1.2.840.113549.1.12.10.1.3" => {
                let (0x30, _, cb_seq, _) =
                    parse_tlv(bag_val).ok_or_else(|| PfxError::msg("Invalid CertBag"))?
                else {
                    return Err(PfxError::msg("Invalid CertBag"));
                };
                let (0x06, _, cert_type_oid, after_ct) =
                    parse_tlv(cb_seq).ok_or_else(|| PfxError::msg("Invalid CertBag OID"))?
                else {
                    return Err(PfxError::msg("Invalid CertBag OID"));
                };
                if decode_oid(cert_type_oid).as_deref() == Some("1.2.840.113549.1.9.22.1")
                    && let Some((0xA0, _, cert_oct_tlv, _)) = parse_tlv(after_ct)
                    && let Some(cert_der) = parse_octet_string_value(cert_oct_tlv)
                {
                    certs.push(BagCert {
                        der: cert_der,
                        local_key_id,
                    });
                }
            }
            // safeContentsBag: nested SafeContents
            "1.2.840.113549.1.12.10.1.6" => {
                parse_safe_bags(bag_val, passphrase, certs, keys)?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub(crate) struct ParsedPfx {
    pub(crate) cert_pem: String,
    pub(crate) key_pem: String,
    pub(crate) ca_pem: String,
}

pub(crate) fn parse_pfx(der: &[u8], passphrase: &str) -> Result<ParsedPfx, PfxError> {
    // PFX ::= SEQUENCE { version INTEGER(3), authSafe ContentInfo, macData MacData OPTIONAL }
    let (0x30, _, pfx_seq, _) =
        parse_tlv(der).ok_or_else(|| PfxError::msg("Unable to parse PFX data"))?
    else {
        return Err(PfxError::msg("Unable to parse PFX data"));
    };
    let (0x02, _, ver_bytes, rest) =
        parse_tlv(pfx_seq).ok_or_else(|| PfxError::msg("Invalid PFX version"))?
    else {
        return Err(PfxError::msg("Invalid PFX version"));
    };
    if parse_uint(ver_bytes) != Some(3) {
        return Err(PfxError::msg("Unsupported PFX version"));
    }
    let (0x30, _, auth_safe_ci, after_auth_safe) =
        parse_tlv(rest).ok_or_else(|| PfxError::msg("Invalid PFX authSafe"))?
    else {
        return Err(PfxError::msg("Invalid PFX authSafe"));
    };
    // authSafe ContentInfo ::= SEQUENCE { contentType OID(pkcs7-data), [0] EXPLICIT OCTET STRING }
    let (0x06, _, ci_oid, after_ci_oid) =
        parse_tlv(auth_safe_ci).ok_or_else(|| PfxError::msg("Invalid authSafe OID"))?
    else {
        return Err(PfxError::msg("Invalid authSafe OID"));
    };
    if decode_oid(ci_oid).as_deref() != Some("1.2.840.113549.1.7.1") {
        return Err(PfxError::msg("authSafe must be pkcs7-data"));
    }
    let (0xA0, _, auth_safe_oct_tlv, _) =
        parse_tlv(after_ci_oid).ok_or_else(|| PfxError::msg("Invalid authSafe content"))?
    else {
        return Err(PfxError::msg("Invalid authSafe content"));
    };
    let auth_safe_bytes = parse_octet_string_value(auth_safe_oct_tlv)
        .ok_or_else(|| PfxError::msg("Invalid authSafe OCTET STRING"))?;

    // Verify MacData if present
    if !after_auth_safe.is_empty()
        && let Some((0x30, _, mac_data_seq, _)) = parse_tlv(after_auth_safe)
    {
        verify_mac(mac_data_seq, &auth_safe_bytes, passphrase)?;
    }

    // AuthenticatedSafe ::= SEQUENCE OF ContentInfo
    let (0x30, _, mut cis, _) = parse_tlv(&auth_safe_bytes)
        .ok_or_else(|| PfxError::msg("Invalid AuthenticatedSafe"))?
    else {
        return Err(PfxError::msg("Invalid AuthenticatedSafe"));
    };

    let mut certs: Vec<BagCert> = Vec::new();
    let mut keys: Vec<BagKey> = Vec::new();

    while !cis.is_empty() {
        let (0x30, _, ci_seq, rest) =
            parse_tlv(cis).ok_or_else(|| PfxError::msg("Invalid ContentInfo"))?
        else {
            return Err(PfxError::msg("Invalid ContentInfo"));
        };
        cis = rest;
        let (0x06, _, oid_bytes, after_oid) =
            parse_tlv(ci_seq).ok_or_else(|| PfxError::msg("Invalid ContentInfo OID"))?
        else {
            return Err(PfxError::msg("Invalid ContentInfo OID"));
        };
        let oid = decode_oid(oid_bytes).ok_or_else(|| PfxError::msg("Invalid ContentInfo OID"))?;
        let (0xA0, _, ci_content, _) =
            parse_tlv(after_oid).ok_or_else(|| PfxError::msg("Invalid ContentInfo content"))?
        else {
            return Err(PfxError::msg("Invalid ContentInfo content"));
        };

        match oid.as_str() {
            // pkcs7-data: unencrypted SafeContents
            "1.2.840.113549.1.7.1" => {
                let sc = parse_octet_string_value(ci_content)
                    .ok_or_else(|| PfxError::msg("Invalid pkcs7-data OCTET STRING"))?;
                parse_safe_bags(&sc, passphrase, &mut certs, &mut keys)?;
            }
            // pkcs7-encryptedData
            "1.2.840.113549.1.7.6" => {
                // EncryptedData ::= SEQUENCE { version INTEGER, encryptedContentInfo SEQUENCE { contentType OID, alg AlgorithmIdentifier, [0] IMPLICIT encryptedContent } }
                let (0x30, _, ed_seq, _) = parse_tlv(ci_content)
                    .ok_or_else(|| PfxError::msg("Invalid EncryptedData"))?
                else {
                    return Err(PfxError::msg("Invalid EncryptedData"));
                };
                let (0x02, _, _, after_ver) = parse_tlv(ed_seq)
                    .ok_or_else(|| PfxError::msg("Invalid EncryptedData version"))?
                else {
                    return Err(PfxError::msg("Invalid EncryptedData version"));
                };
                let (0x30, _, eci_seq, _) = parse_tlv(after_ver)
                    .ok_or_else(|| PfxError::msg("Invalid EncryptedContentInfo"))?
                else {
                    return Err(PfxError::msg("Invalid EncryptedContentInfo"));
                };
                let (0x06, _, _, after_ct_oid) = parse_tlv(eci_seq)
                    .ok_or_else(|| PfxError::msg("Invalid EncryptedContentInfo OID"))?
                else {
                    return Err(PfxError::msg("Invalid EncryptedContentInfo OID"));
                };
                let (0x30, _, alg_seq, after_alg) = parse_tlv(after_ct_oid)
                    .ok_or_else(|| PfxError::msg("Invalid EncryptedContentInfo alg"))?
                else {
                    return Err(PfxError::msg("Invalid EncryptedContentInfo alg"));
                };
                let (enc_tag, _, enc_val, _) = parse_tlv(after_alg)
                    .ok_or_else(|| PfxError::msg("Invalid encryptedContent"))?;
                let ciphertext = if enc_tag == 0x80 {
                    enc_val.to_vec()
                } else if enc_tag == 0xA0 {
                    // Constructed implicit [0] OCTET STRING chunks
                    let mut ct = Vec::new();
                    let mut cur = enc_val;
                    while !cur.is_empty() {
                        let (_, _, chunk, r) = parse_tlv(cur)
                            .ok_or_else(|| PfxError::msg("Invalid constructed encryptedContent"))?;
                        cur = r;
                        ct.extend_from_slice(chunk);
                    }
                    ct
                } else {
                    return Err(PfxError::msg("Invalid encryptedContent tag"));
                };
                let pt = decrypt_algorithm(alg_seq, &ciphertext, passphrase)?;
                parse_safe_bags(&pt, passphrase, &mut certs, &mut keys)?;
            }
            _ => {}
        }
    }

    let key = keys
        .first()
        .ok_or_else(|| PfxError::msg("Unable to load private key from PFX data"))?;
    let key_pem = encode_pem("PRIVATE KEY", &key.pkcs8_der);
    let key_spki = parse_private_key_and_spki(&key.pkcs8_der)
        .ok()
        .map(|(_, spki, _)| spki);

    // Pick leaf certificate matching the private key (by public key match or localKeyId)
    let leaf_idx = certs
        .iter()
        .position(|c| {
            if let Some(ref spki) = key_spki
                && check_private_key(&c.der, spki)
            {
                return true;
            }
            if let (Some(kl), Some(cl)) = (&key.local_key_id, &c.local_key_id)
                && kl == cl
            {
                return true;
            }
            false
        })
        .or(if !certs.is_empty() { Some(0) } else { None });

    let mut cert_pems = Vec::new();
    let mut ca_pems = Vec::new();

    if let Some(li) = leaf_idx {
        cert_pems.push(encode_pem("CERTIFICATE", &certs[li].der));
        // Order remaining certs: intermediates first in cert chain, and also put all non-leaf CA certs into ca_pem
        let mut remaining: Vec<&BagCert> = certs
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != li)
            .map(|(_, c)| c)
            .collect();

        // Walk issuer chain from leaf
        let mut cur_issuer = parse_cert_der(&certs[li].der)
            .ok()
            .map(|c| c.issuer_raw.to_vec());
        while let Some(ref issuer_dn) = cur_issuer {
            let next_pos = remaining.iter().position(|c| {
                parse_cert_der(&c.der)
                    .map(|p| p.subject_raw == issuer_dn.as_slice())
                    .unwrap_or(false)
            });
            let Some(pos) = next_pos else {
                break;
            };
            let next_cert = remaining.remove(pos);
            let pem = encode_pem("CERTIFICATE", &next_cert.der);
            let is_self_signed = parse_cert_der(&next_cert.der)
                .map(|p| p.issuer_raw == p.subject_raw)
                .unwrap_or(false);
            if is_self_signed {
                // Root CA goes into ca_pem (and not required in leaf chain)
                ca_pems.push(pem);
                break;
            } else {
                // Intermediate goes into both cert_pems chain and ca_pems
                cert_pems.push(pem.clone());
                ca_pems.push(pem);
                cur_issuer = parse_cert_der(&next_cert.der)
                    .ok()
                    .map(|c| c.issuer_raw.to_vec());
            }
        }
        for leftover in remaining {
            ca_pems.push(encode_pem("CERTIFICATE", &leftover.der));
        }
    }

    Ok(ParsedPfx {
        cert_pem: cert_pems.join("\n"),
        key_pem,
        ca_pem: ca_pems.join("\n"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn des_single_block_known_vector() {
        // FIPS 46-3 / NIST known answer test
        let key = [0x13, 0x34, 0x57, 0x79, 0x9b, 0xbc, 0xdf, 0xf1];
        let pt = 0x0123_4567_89ab_cdefu64;
        let sk = des_subkeys(key);
        let ct = des_block(pt, &sk, false);
        assert_eq!(ct, 0x85e8_1354_0f0a_b405u64);
        let back = des_block(ct, &sk, true);
        assert_eq!(back, pt);
    }
}
