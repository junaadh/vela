//! Host functions backing `node:crypto` (`vela:node/crypto`).
//!
//! The hashes by name (their contexts are in `crypto_digest`), PBKDF2, HKDF, the system's
//! CSPRNG, constant-time equality and the public-key operations.

use crate::crypto_digest::{Hasher, Hmac};
use crate::crypto_ec::{Curve, PointForm};
use vela_host::{Registry, Resolver, Typed};
use vela_vm::{Cx, Throw, TypedArray};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HashAlg {
    Md5,
    Sha1,
    Sha224,
    Sha256,
    Sha384,
    Sha512,
    Sha512_224,
    Sha512_256,
    Sha3_224,
    Sha3_256,
    Sha3_384,
    Sha3_512,
    Shake128,
    Shake256,
    Blake2b512,
    Blake2s256,
}

impl HashAlg {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        let lower = name.trim().to_ascii_lowercase();
        let stripped = lower.strip_prefix("rsa-").unwrap_or(&lower);
        match stripped {
            "md5" => Some(Self::Md5),
            "sha1" | "sha-1" | "dss1" | "sha1withrsaencryption" => Some(Self::Sha1),
            "sha224" | "sha-224" => Some(Self::Sha224),
            "sha256" | "sha-256" => Some(Self::Sha256),
            "sha384" | "sha-384" => Some(Self::Sha384),
            "sha512" | "sha-512" => Some(Self::Sha512),
            "sha512-224" | "sha-512/224" | "sha512/224" => Some(Self::Sha512_224),
            "sha512-256" | "sha-512/256" | "sha512/256" => Some(Self::Sha512_256),
            "sha3-224" => Some(Self::Sha3_224),
            "sha3-256" => Some(Self::Sha3_256),
            "sha3-384" => Some(Self::Sha3_384),
            "sha3-512" => Some(Self::Sha3_512),
            "shake128" => Some(Self::Shake128),
            "shake256" => Some(Self::Shake256),
            "blake2b512" | "blake2b-512" => Some(Self::Blake2b512),
            "blake2s256" | "blake2s-256" => Some(Self::Blake2s256),
            _ => None,
        }
    }

    pub(crate) fn block_size(self) -> usize {
        match self {
            Self::Md5 | Self::Sha1 | Self::Sha224 | Self::Sha256 | Self::Blake2s256 => 64,
            Self::Sha384 | Self::Sha512 | Self::Sha512_224 | Self::Sha512_256 | Self::Blake2b512 => 128,
            Self::Sha3_224 => 144,
            Self::Sha3_256 => 136,
            Self::Sha3_384 => 104,
            Self::Sha3_512 => 72,
            Self::Shake128 => 168,
            Self::Shake256 => 136,
        }
    }

    pub(crate) fn is_xof(self) -> bool {
        matches!(self, Self::Shake128 | Self::Shake256)
    }

    pub(crate) fn digest_size(self) -> usize {
        match self {
            Self::Md5 | Self::Shake128 => 16,
            Self::Sha1 => 20,
            Self::Sha224 | Self::Sha512_224 | Self::Sha3_224 => 28,
            Self::Sha256 | Self::Sha512_256 | Self::Sha3_256 | Self::Shake256 | Self::Blake2s256 => 32,
            Self::Sha384 | Self::Sha3_384 => 48,
            Self::Sha512 | Self::Sha3_512 | Self::Blake2b512 => 64,
        }
    }

    fn digest_with_len(self, data: &[u8], out_len: Option<usize>) -> Vec<u8> {
        let mut hash = Hasher::new(self, out_len);
        hash.update(data);
        hash.finish()
    }

    pub(crate) fn digest(self, data: &[u8]) -> Vec<u8> {
        self.digest_with_len(data, None)
    }
}

// ---------------------------------------------------------------------------
// HMAC (RFC 2104), PBKDF2 (RFC 2898), HKDF (RFC 5869)
// ---------------------------------------------------------------------------

pub(crate) fn hmac(alg: HashAlg, key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::new(alg, key);
    mac.update(data);
    mac.finish()
}

pub(crate) fn pbkdf2(alg: HashAlg, password: &[u8], salt: &[u8], iterations: u32, keylen: usize) -> Vec<u8> {
    let hlen = alg.digest_size();
    let blocks = keylen.div_ceil(hlen);
    let mut out = Vec::with_capacity(blocks * hlen);
    // Keyed once: each HMAC below starts from a copy of it.
    let keyed = Hmac::new(alg, password);
    let mac = |data: &[u8]| {
        let mut mac = keyed.clone();
        mac.update(data);
        mac.finish()
    };

    for block_idx in 1..=(blocks as u32) {
        let mut salt_block = Vec::with_capacity(salt.len() + 4);
        salt_block.extend_from_slice(salt);
        salt_block.extend_from_slice(&block_idx.to_be_bytes());
        let mut u = mac(&salt_block);
        let mut t = u.clone();
        for _ in 1..iterations {
            u = mac(&u);
            for (ti, ui) in t.iter_mut().zip(u.iter()) {
                *ti ^= *ui;
            }
        }
        out.extend_from_slice(&t);
    }
    out.truncate(keylen);
    out
}

fn hkdf(alg: HashAlg, ikm: &[u8], salt: &[u8], info: &[u8], keylen: usize) -> Result<Vec<u8>, String> {
    let hlen = alg.digest_size();
    if keylen > 255 * hlen {
        return Err(format!("Cannot expand to more than 255 * {hlen} bytes"));
    }
    let zero_salt;
    let actual_salt = if salt.is_empty() {
        zero_salt = vec![0u8; hlen];
        &zero_salt[..]
    } else {
        salt
    };
    let prk = hmac(alg, actual_salt, ikm);
    let n = keylen.div_ceil(hlen);
    let mut okm = Vec::with_capacity(n * hlen);
    let mut prev: Vec<u8> = Vec::new();
    for i in 1..=(n as u8) {
        let mut input = Vec::with_capacity(prev.len() + info.len() + 1);
        input.extend_from_slice(&prev);
        input.extend_from_slice(info);
        input.push(i);
        prev = hmac(alg, &prk, &input);
        okm.extend_from_slice(&prev);
    }
    okm.truncate(keylen);
    Ok(okm)
}

fn random_bytes(size: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; size];
    vela_sys::random::fill(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

/// How many UUIDs' random bytes are asked for at once, as Node's `kBatchSize`.
const UUIDS: usize = 128;

thread_local! {
    /// Random bytes for UUIDs, and how many of the UUIDs were given out.
    static UUID_BYTES: std::cell::RefCell<(Vec<[u8; 16]>, usize)> = const { std::cell::RefCell::new((Vec::new(), UUIDS)) };
}

/// An RFC 4122 version 4 UUID, from bytes of its own unless `cached` ones will do.
fn random_uuid(cached: bool) -> std::io::Result<String> {
    let mut bytes = if cached {
        UUID_BYTES.with_borrow_mut(|(batch, used)| {
            if *used == UUIDS {
                batch.resize(UUIDS, [0; 16]);
                vela_sys::random::fill(batch.as_flattened_mut())?;
                *used = 0;
            }
            // Taken out: nobody can read it again.
            let bytes = std::mem::take(&mut batch[*used]);
            *used += 1;
            std::io::Result::Ok(bytes)
        })?
    } else {
        let mut bytes = [0; 16];
        vela_sys::random::fill(&mut bytes)?;
        bytes
    };
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let mut out = String::with_capacity(36);
    for (at, byte) in bytes.into_iter().enumerate() {
        if matches!(at, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        for digit in [byte >> 4, byte & 15] {
            out.push(char::from(b"0123456789abcdef"[usize::from(digit)]));
        }
    }
    Ok(out)
}

fn timing_safe_equal(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/crypto")
        .function("getHashes", |_: &mut Cx| -> Vec<String> {
            [
                "RSA-MD5",
                "RSA-SHA1",
                "RSA-SHA224",
                "RSA-SHA256",
                "RSA-SHA384",
                "RSA-SHA512",
                "RSA-SHA512/224",
                "RSA-SHA512/256",
                "blake2b-512",
                "blake2b512",
                "blake2s-256",
                "blake2s256",
                "md5",
                "sha1",
                "sha224",
                "sha256",
                "sha384",
                "sha512",
                "sha512-224",
                "sha512-256",
                "sha3-224",
                "sha3-256",
                "sha3-384",
                "sha3-512",
                "shake128",
                "shake256",
            ]
            .into_iter()
            .map(String::from)
            .collect()
        })
        .and_then(|m| {
            crate::crypto_digest::register(m)?;
            Ok(m)
        })
        .and_then(|m| {
            m.function("hash", |cx: &mut Cx, alg: String, data: TypedArray<u8>, out_len: f64| -> Result<(bool, String, Typed<u8>), Throw> {
                let Some(parsed) = HashAlg::parse(&alg) else {
                    return Ok((false, format!("Digest method not supported: {alg}"), Typed(Vec::new())));
                };
                let bytes = cx.slice(data)?;
                let opt_len = if out_len >= 0.0 { Some(out_len as usize) } else { None };
                Ok((true, String::new(), Typed(parsed.digest_with_len(bytes, opt_len))))
            })
        })
        .and_then(|m| {
            m.function("getCiphers", |_: &mut Cx| -> Vec<String> {
                crate::crypto_cipher::supported_ciphers()
            })
        })
        .and_then(|m| {
            m.function("getCipherInfo", |_: &mut Cx, name: String| -> (bool, String, String, f64, f64, f64) {
                if let Some(spec) = crate::crypto_cipher::lookup_cipher(&name) {
                    let mode = match spec.mode {
                        crate::crypto_cipher::CipherMode::Ecb => "ecb",
                        crate::crypto_cipher::CipherMode::Cbc => "cbc",
                        crate::crypto_cipher::CipherMode::Ctr => "ctr",
                        crate::crypto_cipher::CipherMode::Cfb => "cfb",
                        crate::crypto_cipher::CipherMode::Ofb => "ofb",
                        crate::crypto_cipher::CipherMode::Gcm => "gcm",
                        crate::crypto_cipher::CipherMode::ChaCha20Poly1305 => "stream",
                        crate::crypto_cipher::CipherMode::ChaCha20 => "stream",
                    };
                    (true, spec.name.to_string(), mode.to_string(), spec.key_len as f64, spec.iv_len as f64, spec.block_size as f64)
                } else {
                    (false, String::new(), String::new(), 0.0, 0.0, 0.0)
                }
            })
        })
        .and_then(|m| {
            m.function(
                "cipherCreate",
                |cx: &mut Cx, alg: String, key: TypedArray<u8>, iv: TypedArray<u8>, encrypt: bool, auth_tag_len: f64| -> Result<(bool, String, String, f64), Throw> {
                    let key_bytes = cx.slice(key)?;
                    let iv_bytes = cx.slice(iv)?;
                    Ok(match crate::crypto_cipher::cipher_create(&alg, key_bytes, iv_bytes, encrypt, auth_tag_len as i32) {
                        Ok(id) => (true, String::new(), String::new(), f64::from(id)),
                        Err((code, msg)) => (false, code, msg, 0.0),
                    })
                },
            )
        })
        .and_then(|m| {
            m.function("cipherUpdate", |cx: &mut Cx, id: f64, data: TypedArray<u8>| -> Result<(bool, String, Typed<u8>), Throw> {
                let bytes = cx.slice(data)?;
                Ok(match crate::crypto_cipher::cipher_update(id as u32, bytes) {
                    Ok(out) => (true, String::new(), Typed(out)),
                    Err(e) => (false, e, Typed(Vec::new())),
                })
            })
        })
        .and_then(|m| {
            m.function("cipherFinal", |_: &mut Cx, id: f64| -> (bool, String, Typed<u8>) {
                match crate::crypto_cipher::cipher_final(id as u32) {
                    Ok(out) => (true, String::new(), Typed(out)),
                    Err(e) => (false, e, Typed(Vec::new())),
                }
            })
        })
        .and_then(|m| {
            m.function("cipherSetAutoPadding", |_: &mut Cx, id: f64, auto_pad: bool| -> (bool, String) {
                match crate::crypto_cipher::cipher_set_auto_padding(id as u32, auto_pad) {
                    Ok(()) => (true, String::new()),
                    Err(e) => (false, e),
                }
            })
        })
        .and_then(|m| {
            m.function("cipherSetAAD", |cx: &mut Cx, id: f64, aad: TypedArray<u8>| -> Result<(bool, String), Throw> {
                let bytes = cx.slice(aad)?;
                Ok(match crate::crypto_cipher::cipher_set_aad(id as u32, bytes) {
                    Ok(()) => (true, String::new()),
                    Err(e) => (false, e),
                })
            })
        })
        .and_then(|m| {
            m.function("cipherSetAuthTag", |cx: &mut Cx, id: f64, tag: TypedArray<u8>| -> Result<(bool, String, String), Throw> {
                let bytes = cx.slice(tag)?;
                Ok(match crate::crypto_cipher::cipher_set_auth_tag(id as u32, bytes) {
                    Ok(()) => (true, String::new(), String::new()),
                    Err((code, msg)) => (false, code, msg),
                })
            })
        })
        .and_then(|m| {
            m.function("cipherGetAuthTag", |_: &mut Cx, id: f64| -> (bool, String, Typed<u8>) {
                match crate::crypto_cipher::cipher_get_auth_tag(id as u32) {
                    Ok(tag) => (true, String::new(), Typed(tag)),
                    Err(e) => (false, e, Typed(Vec::new())),
                }
            })
        })
        .and_then(|m| {
            m.function(
                "hmac",
                |cx: &mut Cx, alg: String, key: TypedArray<u8>, data: TypedArray<u8>| -> Result<(bool, String, Typed<u8>), Throw> {
                    let Some(parsed) = HashAlg::parse(&alg) else {
                        return Ok((false, format!("Invalid digest: {alg}"), Typed(Vec::new())));
                    };
                    let key_bytes = cx.slice(key)?;
                    let data_bytes = cx.slice(data)?;
                    let out = hmac(parsed, key_bytes, data_bytes);
                    Ok((true, String::new(), Typed(out)))
                },
            )
        })
        .and_then(|m| {
            m.function("randomBytes", |_: &mut Cx, size: f64| -> (bool, String, Typed<u8>) {
                match random_bytes(size as usize) {
                    Ok(bytes) => (true, String::new(), Typed(bytes)),
                    Err(e) => (false, e, Typed(Vec::new())),
                }
            })
        })
        .and_then(|m| {
            m.function("randomUUID", |_: &mut Cx, cached: bool| -> Result<String, Throw> {
                random_uuid(cached).map_err(|error| Throw::error(error.to_string()))
            })
        })
        .and_then(|m| {
            m.function("timingSafeEqual", |cx: &mut Cx, a: TypedArray<u8>, b: TypedArray<u8>| -> Result<bool, Throw> {
                Ok(timing_safe_equal(cx.slice(a)?, cx.slice(b)?))
            })
        })
        .and_then(|m| {
            m.function(
                "pbkdf2Sync",
                |cx: &mut Cx,
                 password: TypedArray<u8>,
                 salt: TypedArray<u8>,
                 iterations: f64,
                 keylen: f64,
                 digest: String|
                 -> Result<(bool, String, Typed<u8>), Throw> {
                    let Some(alg) = HashAlg::parse(&digest) else {
                        return Ok((false, format!("Invalid digest: {digest}"), Typed(Vec::new())));
                    };
                    let out = pbkdf2(alg, cx.slice(password)?, cx.slice(salt)?, iterations as u32, keylen as usize);
                    Ok((true, String::new(), Typed(out)))
                },
            )
        })
        .and_then(|m| {
            m.async_function(
                "pbkdf2Async",
                |password: Typed<u8>,
                 salt: Typed<u8>,
                 iterations: f64,
                 keylen: f64,
                 digest: String,
                 resolver: Resolver<(bool, String, Typed<u8>)>| {
                    let pw = password.0;
                    let sl = salt.0;
                    let iters = iterations as u32;
                    let klen = keylen as usize;
                    resolver.spawn_blocking(move || {
                        let Some(alg) = HashAlg::parse(&digest) else {
                            return Ok::<_, String>((false, format!("Invalid digest: {digest}"), Typed(Vec::new())));
                        };
                        let out = pbkdf2(alg, &pw, &sl, iters, klen);
                        Ok((true, String::new(), Typed(out)))
                    })
                },
            )
        })
        .and_then(|m| {
            m.function(
                "hkdfSync",
                |cx: &mut Cx,
                 digest: String,
                 ikm: TypedArray<u8>,
                 salt: TypedArray<u8>,
                 info: TypedArray<u8>,
                 keylen: f64|
                 -> Result<(bool, String, Typed<u8>), Throw> {
                    let Some(alg) = HashAlg::parse(&digest) else {
                        return Ok((false, format!("Invalid digest: {digest}"), Typed(Vec::new())));
                    };
                    Ok(match hkdf(alg, cx.slice(ikm)?, cx.slice(salt)?, cx.slice(info)?, keylen as usize) {
                        Ok(out) => (true, String::new(), Typed(out)),
                        Err(e) => (false, e, Typed(Vec::new())),
                    })
                },
            )
        })
        .and_then(|m| {
            m.async_function(
                "hkdfAsync",
                |digest: String,
                 ikm: Typed<u8>,
                 salt: Typed<u8>,
                 info: Typed<u8>,
                 keylen: f64,
                 resolver: Resolver<(bool, String, Typed<u8>)>| {
                    let ikm = ikm.0;
                    let salt = salt.0;
                    let info = info.0;
                    let klen = keylen as usize;
                    resolver.spawn_blocking(move || {
                        let Some(alg) = HashAlg::parse(&digest) else {
                            return Ok::<_, String>((false, format!("Invalid digest: {digest}"), Typed(Vec::new())));
                        };
                        match hkdf(alg, &ikm, &salt, &info, klen) {
                            Ok(out) => Ok((true, String::new(), Typed(out))),
                            Err(e) => Ok((false, e, Typed(Vec::new()))),
                        }
                    })
                },
            )
        })
        .and_then(|m| {
            m.function(
                "x509Inspect",
                |cx: &mut Cx, data: TypedArray<u8>| -> Result<(bool, String, Typed<u8>, String), Throw> {
                    let bytes = cx.slice(data)?;
                    Ok(match crate::crypto_x509::inspect_cert_json(bytes) {
                        Ok((der, json)) => (true, String::new(), Typed(der), json),
                        Err(e) => (false, e, Typed(Vec::new()), String::new()),
                    })
                },
            )
        })
        .and_then(|m| {
            m.function(
                "x509ToLegacy",
                |cx: &mut Cx, der: TypedArray<u8>| -> Result<(bool, String, String), Throw> {
                    let bytes = cx.slice(der)?;
                    Ok(match crate::crypto_x509::legacy_cert_json(bytes) {
                        Ok(json) => (true, String::new(), json),
                        Err(e) => (false, e, String::new()),
                    })
                },
            )
        })
        .and_then(|m| {
            m.function(
                "x509Verify",
                |cx: &mut Cx, cert_der: TypedArray<u8>, spki_der: TypedArray<u8>| -> Result<bool, Throw> {
                    Ok(crate::crypto_x509::verify_cert_signature_with_spki(
                        cx.slice(cert_der)?,
                        cx.slice(spki_der)?,
                    ))
                },
            )
        })
        .and_then(|m| {
            m.function(
                "x509CheckIssued",
                |cx: &mut Cx, cert_der: TypedArray<u8>, issuer_der: TypedArray<u8>| -> Result<bool, Throw> {
                    Ok(crate::crypto_x509::check_issued(cx.slice(cert_der)?, cx.slice(issuer_der)?))
                },
            )
        })
        .and_then(|m| {
            m.function(
                "x509CheckPrivateKey",
                |cx: &mut Cx, cert_der: TypedArray<u8>, priv_spki_der: TypedArray<u8>| -> Result<bool, Throw> {
                    Ok(crate::crypto_x509::check_private_key(cx.slice(cert_der)?, cx.slice(priv_spki_der)?))
                },
            )
        })
        .and_then(|m| {
            m.function(
                "x509CheckHost",
                |cx: &mut Cx, cert_der: TypedArray<u8>, host: String, flags: f64| -> Result<(bool, String, String), Throw> {
                    Ok(match crate::crypto_x509::check_host(cx.slice(cert_der)?, &host, flags as u32) {
                        Ok(Some(matched)) => (true, String::new(), matched),
                        Ok(None) => (true, String::new(), String::new()),
                        Err(code) => (false, code, String::new()),
                    })
                },
            )
        })
        .and_then(|m| {
            m.function(
                "x509CheckEmail",
                |cx: &mut Cx, cert_der: TypedArray<u8>, email: String, flags: f64| -> Result<(bool, String, String), Throw> {
                    Ok(match crate::crypto_x509::check_email(cx.slice(cert_der)?, &email, flags as u32) {
                        Ok(Some(matched)) => (true, String::new(), matched),
                        Ok(None) => (true, String::new(), String::new()),
                        Err(code) => (false, code, String::new()),
                    })
                },
            )
        })
        .and_then(|m| {
            m.function(
                "x509CheckIP",
                |cx: &mut Cx, cert_der: TypedArray<u8>, ip: String| -> Result<(bool, String, String), Throw> {
                    Ok(match crate::crypto_x509::check_ip(cx.slice(cert_der)?, &ip) {
                        Ok(Some(matched)) => (true, String::new(), matched),
                        Ok(None) => (true, String::new(), String::new()),
                        Err(code) => (false, code, String::new()),
                    })
                },
            )
        })
        .and_then(|m| {
            m.function("generatePrivateKey", |kind: String| -> Option<Typed<u8>> { generate_private_key(&kind).map(Typed) })
        })
        .and_then(|m| {
            m.function("keySign", |cx: &mut Cx, algorithm: String, key: TypedArray<u8>, data: TypedArray<u8>, prehashed: bool| -> Result<Typed<u8>, Throw> {
                Ok(Typed(key_sign(&algorithm, cx.slice(key)?, cx.slice(data)?, prehashed).unwrap_or_default()))
            })
        })
        .and_then(|m| {
            m.function("keyVerify", |cx: &mut Cx, algorithm: String, key: TypedArray<u8>, data: TypedArray<u8>, signature: TypedArray<u8>, prehashed: bool| -> Result<bool, Throw> {
                Ok(key_verify(&algorithm, cx.slice(key)?, cx.slice(data)?, cx.slice(signature)?, prehashed).unwrap_or(false))
            })
        })
        // Web Crypto's AES-OCB: the ciphertext with its tag, or the plaintext of one;
        // `undefined` if the tag does not match.
        .and_then(|m| {
            m.function("aesOcb", |cx: &mut Cx, encrypt: bool, key: TypedArray<u8>, nonce: TypedArray<u8>, aad: TypedArray<u8>, data: TypedArray<u8>, tag_len: f64| -> Result<Option<Typed<u8>>, Throw> {
                let out = crate::crypto_cipher::aes_ocb(encrypt, cx.slice(key)?, cx.slice(nonce)?, cx.slice(aad)?, cx.slice(data)?, tag_len as usize);
                Ok(out.map(Typed))
            })
        })
        .and_then(|m| {
            m.function("cshake", |cx: &mut Cx, strength: f64, data: TypedArray<u8>, out_len: f64, name: TypedArray<u8>, custom: TypedArray<u8>| -> Result<Typed<u8>, Throw> {
                Ok(Typed(crate::crypto_xof::cshake(strength as u32, cx.slice(data)?, out_len as usize, cx.slice(name)?, cx.slice(custom)?)))
            })
        })
        .and_then(|m| {
            m.function("kmac", |cx: &mut Cx, strength: f64, key: TypedArray<u8>, data: TypedArray<u8>, custom: TypedArray<u8>, out_bits: f64| -> Result<Typed<u8>, Throw> {
                Ok(Typed(crate::crypto_xof::kmac(strength as u32, cx.slice(key)?, cx.slice(data)?, cx.slice(custom)?, out_bits as usize)))
            })
        })
        .and_then(|m| {
            m.function("blake2Mac", |cx: &mut Cx, wide: bool, key: TypedArray<u8>, data: TypedArray<u8>, salt: TypedArray<u8>, custom: TypedArray<u8>, out_len: f64| -> Result<Typed<u8>, Throw> {
                Ok(Typed(crate::crypto_cipher::blake2_mac(wide, cx.slice(key)?, cx.slice(data)?, cx.slice(salt)?, cx.slice(custom)?, out_len as usize)))
            })
        })
        .and_then(|m| {
            m.function("poly1305", |cx: &mut Cx, key: TypedArray<u8>, data: TypedArray<u8>| -> Result<Typed<u8>, Throw> {
                let key = <&[u8; 32]>::try_from(cx.slice(key)?).map_err(|_| Throw::error("a Poly1305 key is 32 bytes".to_string()))?;
                Ok(Typed(crate::crypto_cipher::poly1305_mac(key, cx.slice(data)?).to_vec()))
            })
        })
        .and_then(|m| {
            m.function("sipHash", |cx: &mut Cx, key: TypedArray<u8>, data: TypedArray<u8>, out_len: f64| -> Result<Typed<u8>, Throw> {
                let key = <&[u8; 16]>::try_from(cx.slice(key)?).map_err(|_| Throw::error("a SipHash key is 16 bytes".to_string()))?;
                Ok(Typed(crate::crypto_cipher::siphash(key, cx.slice(data)?, out_len as usize)))
            })
        })
        .and_then(|m| {
            m.function("turboShake", |cx: &mut Cx, strength: f64, domain: f64, data: TypedArray<u8>, out_len: f64| -> Result<Typed<u8>, Throw> {
                Ok(Typed(crate::crypto_xof::turbo_shake(strength as u32, domain as u8, cx.slice(data)?, out_len as usize)))
            })
        })
        .and_then(|m| {
            m.function("kangarooTwelve", |cx: &mut Cx, strength: f64, data: TypedArray<u8>, custom: TypedArray<u8>, out_len: f64| -> Result<Typed<u8>, Throw> {
                Ok(Typed(crate::crypto_xof::kangaroo_twelve(strength as u32, cx.slice(data)?, cx.slice(custom)?, out_len as usize)))
            })
        })
        .and_then(|m| {
            m.function("argon2d", |cx: &mut Cx, password: TypedArray<u8>, nonce: TypedArray<u8>, secret: TypedArray<u8>, data: TypedArray<u8>, parallelism: f64, length: f64, memory: f64, passes: f64| -> Result<Option<Typed<u8>>, Throw> {
                let cost = Argon2Cost { memory: memory as u32, passes: passes as u32, parallelism: parallelism as u32, length: length as usize };
                Ok(argon2_hash(argon2::Algorithm::Argon2d, cx.slice(password)?, cx.slice(nonce)?, cx.slice(secret)?, cx.slice(data)?, cost).map(Typed))
            })
        })
        .and_then(|m| {
            m.function("argon2i", |cx: &mut Cx, password: TypedArray<u8>, nonce: TypedArray<u8>, secret: TypedArray<u8>, data: TypedArray<u8>, parallelism: f64, length: f64, memory: f64, passes: f64| -> Result<Option<Typed<u8>>, Throw> {
                let cost = Argon2Cost { memory: memory as u32, passes: passes as u32, parallelism: parallelism as u32, length: length as usize };
                Ok(argon2_hash(argon2::Algorithm::Argon2i, cx.slice(password)?, cx.slice(nonce)?, cx.slice(secret)?, cx.slice(data)?, cost).map(Typed))
            })
        })
        .and_then(|m| {
            m.function("argon2id", |cx: &mut Cx, password: TypedArray<u8>, nonce: TypedArray<u8>, secret: TypedArray<u8>, data: TypedArray<u8>, parallelism: f64, length: f64, memory: f64, passes: f64| -> Result<Option<Typed<u8>>, Throw> {
                let cost = Argon2Cost { memory: memory as u32, passes: passes as u32, parallelism: parallelism as u32, length: length as usize };
                Ok(argon2_hash(argon2::Algorithm::Argon2id, cx.slice(password)?, cx.slice(nonce)?, cx.slice(secret)?, cx.slice(data)?, cost).map(Typed))
            })
        })
        // The ECDH secret of a scalar and a point of a named curve.
        .and_then(|m| {
            m.function("ecShared", |cx: &mut Cx, curve: String, scalar: TypedArray<u8>, point: TypedArray<u8>| -> Result<Option<Typed<u8>>, Throw> {
                let parsed = Curve::parse(&curve);
                let (scalar, point) = (cx.slice(scalar)?, cx.slice(point)?);
                Ok(parsed.and_then(|curve| curve.shared(scalar, point)).map(Typed))
            })
        })
        // The public point of a private scalar of a named curve.
        .and_then(|m| {
            m.function("ecPublic", |cx: &mut Cx, curve: String, scalar: TypedArray<u8>, form: f64| -> Result<Option<Typed<u8>>, Throw> {
                let parsed = Curve::parse(&curve).zip(point_form(form));
                let scalar = cx.slice(scalar)?;
                Ok(parsed.and_then(|(curve, form)| curve.public(scalar, form)).map(Typed))
            })
        })
        .and_then(|m| {
            m.function("keyAgreement", |cx: &mut Cx, private_key: TypedArray<u8>, public_key: TypedArray<u8>| -> Result<Option<Typed<u8>>, Throw> {
                Ok(crate::crypto_x509::key_agreement(cx.slice(private_key)?, cx.slice(public_key)?).map(Typed))
            })
        })
        // A point of a named curve, written in the SEC1 form whose leading byte is `form`;
        // `undefined` if it is not on the curve.
        .and_then(|m| {
            m.function("ecPoint", |cx: &mut Cx, curve: String, point: TypedArray<u8>, form: f64| -> Result<Option<Typed<u8>>, Throw> {
                let parsed = Curve::parse(&curve).zip(point_form(form));
                let point = cx.slice(point)?;
                Ok(parsed.and_then(|(curve, form)| curve.point(point, form)).map(Typed))
            })
        })
        .and_then(|m| {
            m.function(
                "keyParsePublic",
                |cx: &mut Cx, data: TypedArray<u8>| -> Result<(bool, String, Typed<u8>, String), Throw> {
                    Ok(match crate::crypto_x509::parse_public_key_to_spki(cx.slice(data)?) {
                        Ok((spki, meta)) => (true, String::new(), Typed(spki), meta),
                        Err(e) => (false, e, Typed(Vec::new()), String::new()),
                    })
                },
            )
        })
        .and_then(|m| {
            m.function(
                "keyParsePrivate",
                |cx: &mut Cx, data: TypedArray<u8>| -> Result<(bool, String, Typed<u8>, Typed<u8>, String), Throw> {
                    Ok(match crate::crypto_x509::parse_private_key_and_spki(cx.slice(data)?) {
                        Ok((pkcs8, spki, meta)) => (true, String::new(), Typed(pkcs8), Typed(spki), meta),
                        Err(e) => (false, e, Typed(Vec::new()), Typed(Vec::new()), String::new()),
                    })
                },
            )
        })
        .and_then(|m| {
            m.function("keyExportPem", |cx: &mut Cx, der: TypedArray<u8>, label: String| -> Result<String, Throw> {
                Ok(crate::crypto_x509::encode_pem(&label, cx.slice(der)?))
            })
        })
        .and_then(|m| {
            m.function("bnModPow", |cx: &mut Cx, base: TypedArray<u8>, exponent: TypedArray<u8>, modulus: TypedArray<u8>| -> Result<Option<Typed<u8>>, Throw> {
                Ok(crate::crypto_prime::mod_pow(cx.slice(base)?, cx.slice(exponent)?, cx.slice(modulus)?).map(Typed))
            })
        })
        .and_then(|m| {
            m.function("isPrime", |cx: &mut Cx, candidate: TypedArray<u8>, checks: f64| -> Result<bool, Throw> {
                Ok(crate::crypto_prime::is_prime(cx.slice(candidate)?, checks as u32))
            })
        })
        .and_then(|m| {
            m.function("generatePrime", |cx: &mut Cx, bits: f64, safe: bool, add: TypedArray<u8>, rem: TypedArray<u8>| -> Result<Typed<u8>, Throw> {
                let (add, rem) = (cx.slice(add)?.to_vec(), cx.slice(rem)?.to_vec());
                Ok(Typed(crate::crypto_prime::generate(bits as usize, safe, &add, &rem)))
            })
        })
        .and_then(|m| {
            m.function("generateRsaKey", |bits: f64, exponent: f64| -> Option<Typed<u8>> {
                generate_rsa(bits as usize, exponent as u64).map(Typed)
            })
        })
        .and_then(|m| {
            m.function("rsaDetails", |cx: &mut Cx, spki: TypedArray<u8>| -> Result<(bool, f64, String), Throw> {
                Ok(match rsa_details(cx.slice(spki)?) {
                    Some((bits, exponent)) => (true, bits as f64, exponent),
                    None => (false, 0.0, String::new()),
                })
            })
        })
        .and_then(|m| {
            m.function("rsaEncode", |cx: &mut Cx, der: TypedArray<u8>, public_key: bool, pkcs1: bool| -> Result<(bool, Typed<u8>), Throw> {
                Ok(match rsa_encode(cx.slice(der)?, public_key, pkcs1) {
                    Some(bytes) => (true, Typed(bytes)),
                    None => (false, Typed(Vec::new())),
                })
            })
        })
        .and_then(|m| {
            m.function("rsaSign", |cx: &mut Cx, hash: String, key: TypedArray<u8>, data: TypedArray<u8>, salt_len: f64, prehashed: bool| -> Result<Typed<u8>, Throw> {
                Ok(Typed(rsa_sign(&hash, cx.slice(key)?, cx.slice(data)?, salt_len as i32, prehashed).unwrap_or_default()))
            })
        })
        .and_then(|m| {
            m.function("rsaVerify", |cx: &mut Cx, hash: String, key: TypedArray<u8>, data: TypedArray<u8>, signature: TypedArray<u8>, salt_len: f64, prehashed: bool| -> Result<bool, Throw> {
                Ok(rsa_verify(&hash, cx.slice(key)?, cx.slice(data)?, cx.slice(signature)?, salt_len as i32, prehashed))
            })
        })
        .and_then(|m| {
            m.function("rsaCrypt", |cx: &mut Cx, key: TypedArray<u8>, data: TypedArray<u8>, public_key: bool, oaep: bool, hash: String, label: TypedArray<u8>, mgf_hash: String| -> Result<(bool, Typed<u8>), Throw> {
                Ok(match rsa_crypt(cx.slice(key)?, cx.slice(data)?, public_key, oaep, &hash, cx.slice(label)?, &mgf_hash) {
                    Some(bytes) => (true, Typed(bytes)),
                    None => (false, Typed(Vec::new())),
                })
            })
        })
        .and_then(|m| {
            m.function("ecCurve", |cx: &mut Cx, spki: TypedArray<u8>| -> Result<String, Throw> {
                Ok(crate::crypto_x509::ec_curve_name(cx.slice(spki)?).unwrap_or("").to_string())
            })
        })
        .and_then(|m| {
            m.function("ecSec1", |cx: &mut Cx, pkcs8: TypedArray<u8>| -> Result<(bool, Typed<u8>), Throw> {
                Ok(match crate::crypto_x509::ec_pkcs8_to_sec1(cx.slice(pkcs8)?) {
                    Some(bytes) => (true, Typed(bytes)),
                    None => (false, Typed(Vec::new())),
                })
            })
        })
        .expect("vela:node/crypto installs");
}

struct Argon2Cost {
    memory: u32,
    passes: u32,
    parallelism: u32,
    length: usize,
}

/// Argon2 version 1.3. `None` for parameters the library refuses; it takes at most
/// 32 bytes of associated data.
fn argon2_hash(algorithm: argon2::Algorithm, password: &[u8], nonce: &[u8], secret: &[u8], data: &[u8], cost: Argon2Cost) -> Option<Vec<u8>> {
    let mut params = argon2::ParamsBuilder::new();
    params.m_cost(cost.memory).t_cost(cost.passes).p_cost(cost.parallelism).output_len(cost.length);
    if !data.is_empty() {
        params.data(argon2::AssociatedData::new(data).ok()?);
    }
    let params = params.build().ok()?;
    let version = argon2::Version::V0x13;
    let context = if secret.is_empty() {
        argon2::Argon2::new(algorithm, version, params)
    } else {
        argon2::Argon2::new_with_secret(secret, algorithm, version, params).ok()?
    };
    let mut out = vec![0; cost.length];
    context.hash_password_into(password, nonce, &mut out).ok()?;
    Some(out)
}

fn point_form(leading: f64) -> Option<PointForm> {
    match leading as u8 {
        2 => Some(PointForm::Compressed),
        4 => Some(PointForm::Uncompressed),
        6 => Some(PointForm::Hybrid),
        _ => None,
    }
}

/// A new private key as PKCS#8. `kind` is `ed25519`, `x25519` or a curve's name.
fn generate_private_key(kind: &str) -> Option<Vec<u8>> {
    use ring::{rand::SecureRandom, rand::SystemRandom, signature::*};
    let rng = SystemRandom::new();
    let from_ring = |key: Result<ring::pkcs8::Document, ring::error::Unspecified>| key.ok().map(|key| key.as_ref().to_vec());
    match kind {
        // Version 1 around a random seed, as OpenSSL writes it; ring's own is version 2.
        "ed25519" => {
            let mut key = [0; 48];
            key[..16].copy_from_slice(&[
                0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
            ]);
            rng.fill(&mut key[16..]).ok()?;
            Some(key.to_vec())
        }
        "x25519" => crate::crypto_x509::x25519_private_pkcs8(&crate::crypto_ec::x25519_generate()),
        _ => match Curve::parse(kind)? {
            Curve::P256 => from_ring(EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng)),
            Curve::P384 => from_ring(EcdsaKeyPair::generate_pkcs8(&ECDSA_P384_SHA384_ASN1_SIGNING, &rng)),
            curve => crate::crypto_x509::ec_private_pkcs8(curve, &curve.generate()),
        },
    }
}

/// Ed25519, or ECDSA over any hash with a DER signature. ring does P-256 and P-384 with their
/// own hashes; the other pairs go through `crypto_ec`.
fn key_sign(digest: &str, pkcs8: &[u8], data: &[u8], prehashed: bool) -> Option<Vec<u8>> {
    use ring::{rand::SystemRandom, signature::*};
    if digest == "ed25519" {
        let pair = Ed25519KeyPair::from_pkcs8_maybe_unchecked(pkcs8).ok()?;
        return Some(pair.sign(data).as_ref().to_vec());
    }
    let hash = HashAlg::parse(digest)?;
    let (curve, scalar) = crate::crypto_x509::ec_private_scalar(pkcs8)?;
    let with_ring = match (curve, hash) {
        (Curve::P256, HashAlg::Sha256) => Some(&ECDSA_P256_SHA256_ASN1_SIGNING),
        (Curve::P384, HashAlg::Sha384) => Some(&ECDSA_P384_SHA384_ASN1_SIGNING),
        _ => None,
    };
    // ring signs a message only, not its digest.
    let with_ring = with_ring.filter(|_| !prehashed);
    let rng = SystemRandom::new();
    // ring wants the public point in the key; one without it falls through.
    if let Some(pair) = with_ring.and_then(|alg| EcdsaKeyPair::from_pkcs8(alg, pkcs8, &rng).ok()) {
        return Some(pair.sign(&rng, data).ok()?.as_ref().to_vec());
    }
    let signature = curve.sign(scalar, &digest_of(hash, data, prehashed))?;
    Some(crate::crypto_ec::signature_to_der(&signature))
}

/// The digest of `data`, which is it already when `prehashed`.
fn digest_of(hash: HashAlg, data: &[u8], prehashed: bool) -> Vec<u8> {
    if prehashed { data.to_vec() } else { hash.digest(data) }
}

fn key_verify(digest: &str, spki: &[u8], data: &[u8], signature: &[u8], prehashed: bool) -> Option<bool> {
    use ring::signature::*;
    if digest == "ed25519" {
        let info = crate::crypto_x509::parse_spki(spki).filter(|info| info.alg_oid == "1.3.101.112")?;
        return Some(UnparsedPublicKey::new(&ED25519, &info.bitstring_bytes).verify(data, signature).is_ok());
    }
    let hash = HashAlg::parse(digest)?;
    let (curve, point) = crate::crypto_x509::ec_public_point(spki)?;
    let with_ring: Option<&'static dyn VerificationAlgorithm> = match (curve, hash) {
        (Curve::P256, HashAlg::Sha256) => Some(&ECDSA_P256_SHA256_ASN1),
        (Curve::P256, HashAlg::Sha384) => Some(&ECDSA_P256_SHA384_ASN1),
        (Curve::P384, HashAlg::Sha256) => Some(&ECDSA_P384_SHA256_ASN1),
        (Curve::P384, HashAlg::Sha384) => Some(&ECDSA_P384_SHA384_ASN1),
        _ => None,
    };
    // ring takes only uncompressed points.
    if let Some(algorithm) = with_ring.filter(|_| !prehashed && point.first() == Some(&4)) {
        return Some(UnparsedPublicKey::new(algorithm, &point).verify(data, signature).is_ok());
    }
    let signature = crate::crypto_ec::signature_from_der(curve, signature)?;
    Some(curve.verify(&point, &digest_of(hash, data, prehashed), &signature))
}

fn generate_rsa(bits: usize, exponent: u64) -> Option<Vec<u8>> {
    use rsa::pkcs8::EncodePrivateKey;
    if !(512..=16384).contains(&bits) || exponent < 3 {
        return None;
    }
    let mut rng = rand::thread_rng();
    let key = rsa::RsaPrivateKey::new_with_exp(&mut rng, bits, &rsa::BigUint::from(exponent)).ok()?;
    Some(key.to_pkcs8_der().ok()?.as_bytes().to_vec())
}

fn rsa_private(der: &[u8]) -> Option<rsa::RsaPrivateKey> {
    use rsa::pkcs8::DecodePrivateKey;
    rsa::RsaPrivateKey::from_pkcs8_der(der).ok()
}

fn rsa_public(der: &[u8]) -> Option<rsa::RsaPublicKey> {
    use rsa::pkcs8::DecodePublicKey;
    rsa::RsaPublicKey::from_public_key_der(der).ok()
}

fn rsa_details(spki: &[u8]) -> Option<(usize, String)> {
    use rsa::traits::PublicKeyParts;
    let key = rsa_public(spki)?;
    Some((key.n().bits(), key.e().to_str_radix(10)))
}

fn rsa_encode(der: &[u8], public_key: bool, pkcs1: bool) -> Option<Vec<u8>> {
    use rsa::pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey};
    use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey};
    if public_key {
        let key = rsa_public(der)?;
        if pkcs1 {
            Some(key.to_pkcs1_der().ok()?.as_bytes().to_vec())
        } else {
            Some(key.to_public_key_der().ok()?.as_bytes().to_vec())
        }
    } else {
        let key = rsa_private(der)?;
        if pkcs1 {
            Some(key.to_pkcs1_der().ok()?.as_bytes().to_vec())
        } else {
            Some(key.to_pkcs8_der().ok()?.as_bytes().to_vec())
        }
    }
}

fn pss_salt_len(key_bits: usize, hash_len: usize, salt_len: i32) -> Option<usize> {
    let em_len = (key_bits.saturating_sub(1) + 7) / 8;
    let max = em_len.checked_sub(hash_len + 2)?;
    match salt_len {
        -1 => Some(hash_len),
        -2 => Some(max),
        n if n >= 0 && (n as usize) <= max => Some(n as usize),
        _ => None,
    }
}

/// Calls `$op` with the type of the hash named `$hash`, and yields the default (nothing,
/// or a refusal) for a hash RSA is not used with.
macro_rules! with_rsa_digest {
    ($hash:expr, $op:ident($($arg:expr),*)) => {
        match HashAlg::parse($hash) {
            Some(HashAlg::Sha1) => $op::<sha1::Sha1>($($arg),*),
            Some(HashAlg::Sha224) => $op::<sha2::Sha224>($($arg),*),
            Some(HashAlg::Sha256) => $op::<sha2::Sha256>($($arg),*),
            Some(HashAlg::Sha384) => $op::<sha2::Sha384>($($arg),*),
            Some(HashAlg::Sha512) => $op::<sha2::Sha512>($($arg),*),
            Some(HashAlg::Sha3_224) => $op::<sha3::Sha3_224>($($arg),*),
            Some(HashAlg::Sha3_256) => $op::<sha3::Sha3_256>($($arg),*),
            Some(HashAlg::Sha3_384) => $op::<sha3::Sha3_384>($($arg),*),
            Some(HashAlg::Sha3_512) => $op::<sha3::Sha3_512>($($arg),*),
            _ => Default::default(),
        }
    };
}

fn rsa_sign(hash: &str, pkcs8: &[u8], data: &[u8], salt_len: i32, prehashed: bool) -> Option<Vec<u8>> {
    let key = rsa_private(pkcs8)?;
    // `privateEncrypt`: the bytes themselves under the private key, padded as a signature is.
    if hash == "raw" {
        return key.sign(rsa::Pkcs1v15Sign::new_unprefixed(), data).ok();
    }
    let (pss, hash) = hash.strip_prefix("pss-").map_or((false, hash), |hash| (true, hash));
    let hashed = digest_of(HashAlg::parse(hash)?, data, prehashed);
    if pss {
        with_rsa_digest!(hash, rsa_sign_pss(&key, &hashed, salt_len))
    } else {
        with_rsa_digest!(hash, rsa_sign_pkcs1(&key, &hashed))
    }
}

fn rsa_sign_pkcs1<D>(key: &rsa::RsaPrivateKey, hashed: &[u8]) -> Option<Vec<u8>>
where
    D: sha2::Digest + sha2::digest::const_oid::AssociatedOid,
{
    key.sign(rsa::Pkcs1v15Sign::new::<D>(), hashed).ok()
}

fn rsa_sign_pss<D>(key: &rsa::RsaPrivateKey, hashed: &[u8], salt_len: i32) -> Option<Vec<u8>>
where
    D: 'static + sha2::Digest + sha2::digest::DynDigest + Send + Sync,
{
    use rsa::traits::PublicKeyParts;
    let salt = pss_salt_len(key.n().bits(), <D as sha2::Digest>::output_size(), salt_len)?;
    let mut rng = rand::thread_rng();
    key.sign_with_rng(&mut rng, rsa::Pss::new_with_salt::<D>(salt), hashed).ok()
}

fn rsa_verify(hash: &str, spki: &[u8], data: &[u8], signature: &[u8], salt_len: i32, prehashed: bool) -> bool {
    let Some(key) = rsa_public(spki) else { return false };
    let (pss, hash) = hash.strip_prefix("pss-").map_or((false, hash), |hash| (true, hash));
    let Some(hashed) = HashAlg::parse(hash).map(|alg| digest_of(alg, data, prehashed)) else { return false };
    if pss {
        with_rsa_digest!(hash, rsa_verify_pss(&key, &hashed, signature, salt_len))
    } else {
        with_rsa_digest!(hash, rsa_verify_pkcs1(&key, &hashed, signature))
    }
}

fn rsa_verify_pkcs1<D>(key: &rsa::RsaPublicKey, hashed: &[u8], signature: &[u8]) -> bool
where
    D: sha2::Digest + sha2::digest::const_oid::AssociatedOid,
{
    key.verify(rsa::Pkcs1v15Sign::new::<D>(), hashed, signature).is_ok()
}

fn rsa_verify_pss<D>(key: &rsa::RsaPublicKey, hashed: &[u8], signature: &[u8], salt_len: i32) -> bool
where
    D: 'static + sha2::Digest + sha2::digest::DynDigest + Send + Sync,
{
    use rsa::traits::PublicKeyParts;
    let bits = key.n().bits();
    let hash_len = <D as sha2::Digest>::output_size();
    let check = |salt: usize| key.verify(rsa::Pss::new_with_salt::<D>(salt), hashed, signature).is_ok();
    if salt_len == -2 {
        let em_len = (bits.saturating_sub(1) + 7) / 8;
        let Some(max) = em_len.checked_sub(hash_len + 2) else { return false };
        return (0..=max).any(check);
    }
    pss_salt_len(bits, hash_len, salt_len).is_some_and(check)
}

fn oaep<D>(label: &str) -> Option<rsa::Oaep>
where
    D: 'static + sha2::Digest + sha2::digest::DynDigest + Send + Sync,
{
    Some(if label.is_empty() { rsa::Oaep::new::<D>() } else { rsa::Oaep::new_with_label::<D, _>(label) })
}

fn mgf_digest<D>() -> Option<Box<dyn sha2::digest::DynDigest + Send + Sync>>
where
    D: 'static + sha2::Digest + sha2::digest::DynDigest + Send + Sync,
{
    Some(Box::new(D::new()))
}

fn rsa_crypt(
    key: &[u8],
    data: &[u8],
    public_key: bool,
    oaep_padding: bool,
    hash: &str,
    label: &[u8],
    mgf_hash: &str,
) -> Option<Vec<u8>> {
    use rsa::Pkcs1v15Encrypt;
    let mut rng = rand::thread_rng();
    // The library's label is text, so one that is not UTF-8 is refused.
    let label = std::str::from_utf8(label).ok()?;
    let padding = || -> Option<rsa::Oaep> {
        let mut padding: rsa::Oaep = with_rsa_digest!(hash, oaep(label))?;
        padding.mgf_digest = with_rsa_digest!(mgf_hash, mgf_digest())?;
        Some(padding)
    };
    if public_key {
        let public = rsa_public(key)?;
        if oaep_padding {
            public.encrypt(&mut rng, padding()?, data).ok()
        } else {
            public.encrypt(&mut rng, Pkcs1v15Encrypt, data).ok()
        }
    } else {
        let private = rsa_private(key)?;
        if oaep_padding {
            private.decrypt(padding()?, data).ok()
        } else {
            private.decrypt(Pkcs1v15Encrypt, data).ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn test_vectors() {
        assert_eq!(hex(&HashAlg::Md5.digest(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hex(&HashAlg::Sha1.digest(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            hex(&HashAlg::Sha256.digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(&HashAlg::Sha384.digest(b"abc")),
            "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7"
        );
        assert_eq!(
            hex(&HashAlg::Sha512.digest(b"abc")),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
        assert_eq!(
            hex(&hmac(HashAlg::Sha256, b"key", b"The quick brown fox jumps over the lazy dog")),
            "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
        // RFC 6070 / PBKDF2-HMAC-SHA1
        assert_eq!(
            hex(&pbkdf2(HashAlg::Sha1, b"password", b"salt", 1, 20)),
            "0c60c80f961f0e71f3a9b524af6012062fe037a6"
        );
        // RFC 5869 Test Case 1
        let ikm = [0x0bu8; 22];
        let salt = [0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c];
        let info = [0xf0, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9];
        assert_eq!(
            hex(&hkdf(HashAlg::Sha256, &ikm, &salt, &info, 42).unwrap()),
            "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
        );
    }
}
