//! The elliptic curves, one implementation for `node:crypto` and `subtle`: NIST P-256, P-384,
//! P-521 and secp256k1 from RustCrypto, and X25519. Keys are bare here (a scalar, a SEC1
//! point); `crypto_x509` has their DER.

use rand::RngCore;
use rand::rngs::OsRng;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Curve {
    P256,
    P384,
    P521,
    K256,
}

/// How a point is written, by the leading byte SEC1 gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PointForm {
    Compressed,
    Uncompressed,
    Hybrid,
}

macro_rules! curve {
    ($module:ident, $crate_:ident) => {
        mod $module {
            use rand::rngs::OsRng;
            use $crate_::ecdsa::signature::hazmat::{PrehashVerifier, RandomizedPrehashSigner};
            use $crate_::ecdsa::{Signature, SigningKey, VerifyingKey};
            use $crate_::elliptic_curve::sec1::ToEncodedPoint;
            use $crate_::{PublicKey, SecretKey};

            pub(super) fn generate() -> Vec<u8> {
                SecretKey::random(&mut OsRng).to_bytes().to_vec()
            }

            pub(super) fn point(bytes: &[u8], compressed: bool) -> Option<Vec<u8>> {
                let key = PublicKey::from_sec1_bytes(bytes).ok()?;
                Some(key.to_encoded_point(compressed).as_bytes().to_vec())
            }

            pub(super) fn public(scalar: &[u8], compressed: bool) -> Option<Vec<u8>> {
                let key = SecretKey::from_slice(scalar).ok()?.public_key();
                Some(key.to_encoded_point(compressed).as_bytes().to_vec())
            }

            pub(super) fn sign(scalar: &[u8], prehash: &[u8]) -> Option<Vec<u8>> {
                let key = SigningKey::from_slice(scalar).ok()?;
                let signature: Signature = key.sign_prehash_with_rng(&mut OsRng, prehash).ok()?;
                Some(signature.to_bytes().to_vec())
            }

            pub(super) fn verify(point: &[u8], prehash: &[u8], signature: &[u8]) -> bool {
                let Ok(key) = VerifyingKey::from_sec1_bytes(point) else { return false };
                let Ok(signature) = Signature::from_slice(signature) else { return false };
                // (r, s) and (r, n - s) sign the same: OpenSSL takes both, k256 only the low one.
                let signature = signature.normalize_s().unwrap_or(signature);
                key.verify_prehash(prehash, &signature).is_ok()
            }

            pub(super) fn shared(scalar: &[u8], point: &[u8]) -> Option<Vec<u8>> {
                let secret = SecretKey::from_slice(scalar).ok()?;
                let public = PublicKey::from_sec1_bytes(point).ok()?;
                let shared = $crate_::ecdh::diffie_hellman(secret.to_nonzero_scalar(), public.as_affine());
                Some(shared.raw_secret_bytes().to_vec())
            }
        }
    };
}

curve!(on_p256, p256);
curve!(on_p384, p384);
curve!(on_p521, p521);
curve!(on_k256, k256);

macro_rules! on {
    ($curve:expr, $function:ident($($argument:expr),*)) => {
        match $curve {
            Curve::P256 => on_p256::$function($($argument),*),
            Curve::P384 => on_p384::$function($($argument),*),
            Curve::P521 => on_p521::$function($($argument),*),
            Curve::K256 => on_k256::$function($($argument),*),
        }
    };
}

/// `bytes` as a number of `len` bytes: its leftmost ones if it is longer, as ECDSA takes a
/// hash, or zeros before it.
fn sized(bytes: &[u8], len: usize) -> Vec<u8> {
    let mut out = vec![0; len];
    let taken = bytes.len().min(len);
    out[len - taken..].copy_from_slice(&bytes[..taken]);
    out
}

impl Curve {
    /// Web Crypto's name and OpenSSL's.
    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name {
            "P-256" | "prime256v1" => Some(Self::P256),
            "P-384" | "secp384r1" => Some(Self::P384),
            "P-521" | "secp521r1" => Some(Self::P521),
            "secp256k1" => Some(Self::K256),
            _ => None,
        }
    }

    pub(crate) fn from_oid(oid: &str) -> Option<Self> {
        match oid {
            "1.2.840.10045.3.1.7" => Some(Self::P256),
            "1.3.132.0.34" => Some(Self::P384),
            "1.3.132.0.35" => Some(Self::P521),
            "1.3.132.0.10" => Some(Self::K256),
            _ => None,
        }
    }

    pub(crate) fn oid(self) -> &'static str {
        match self {
            Self::P256 => "1.2.840.10045.3.1.7",
            Self::P384 => "1.3.132.0.34",
            Self::P521 => "1.3.132.0.35",
            Self::K256 => "1.3.132.0.10",
        }
    }

    /// The bytes of a coordinate, and of a scalar.
    pub(crate) fn field_len(self) -> usize {
        match self {
            Self::P256 | Self::K256 => 32,
            Self::P384 => 48,
            Self::P521 => 66,
        }
    }

    pub(crate) fn generate(self) -> Vec<u8> {
        on!(self, generate())
    }

    /// `point` in the form asked for, or `None` if it is not a point of the curve.
    pub(crate) fn point(self, point: &[u8], form: PointForm) -> Option<Vec<u8>> {
        let &first = point.first()?;
        let mut uncompressed;
        let point = if first == 6 || first == 7 {
            if point.last().map(|last| last & 1) != Some(first & 1) {
                return None;
            }
            uncompressed = point.to_vec();
            uncompressed[0] = 4;
            &uncompressed
        } else {
            point
        };
        let out = on!(self, point(point, form == PointForm::Compressed))?;
        Some(as_form(out, form))
    }

    /// The public point of the private scalar.
    pub(crate) fn public(self, scalar: &[u8], form: PointForm) -> Option<Vec<u8>> {
        let scalar = self.scalar(scalar)?;
        let out = on!(self, public(&scalar, form == PointForm::Compressed))?;
        Some(as_form(out, form))
    }

    /// ECDSA over a hash of any length: `r` and `s`, each of `field_len` bytes.
    pub(crate) fn sign(self, scalar: &[u8], hash: &[u8]) -> Option<Vec<u8>> {
        let scalar = self.scalar(scalar)?;
        let hash = sized(hash, self.field_len());
        on!(self, sign(&scalar, &hash))
    }

    pub(crate) fn verify(self, point: &[u8], hash: &[u8], signature: &[u8]) -> bool {
        let hash = sized(hash, self.field_len());
        on!(self, verify(point, &hash, signature))
    }

    /// ECDH: the x coordinate of the shared point.
    pub(crate) fn shared(self, scalar: &[u8], point: &[u8]) -> Option<Vec<u8>> {
        let scalar = self.scalar(scalar)?;
        on!(self, shared(&scalar, point))
    }

    /// The scalar at the curve's length. One with more bytes than that is no scalar of it.
    fn scalar(self, bytes: &[u8]) -> Option<Vec<u8>> {
        let start = bytes.iter().position(|&byte| byte != 0).unwrap_or(bytes.len());
        let digits = &bytes[start..];
        (digits.len() <= self.field_len()).then(|| sized(digits, self.field_len()))
    }
}

fn as_form(mut point: Vec<u8>, form: PointForm) -> Vec<u8> {
    if form == PointForm::Hybrid {
        let odd = point.last().map_or(0, |last| last & 1);
        point[0] = 6 | odd;
    }
    point
}

pub(crate) fn x25519_generate() -> [u8; 32] {
    let mut scalar = [0; 32];
    OsRng.fill_bytes(&mut scalar);
    scalar
}

pub(crate) fn x25519_public(scalar: &[u8]) -> Option<[u8; 32]> {
    let scalar = scalar.try_into().ok()?;
    Some(x25519_dalek::x25519(scalar, x25519_dalek::X25519_BASEPOINT_BYTES))
}

/// `None` also for a point of low order, whose secret is all zeros: OpenSSL refuses it.
pub(crate) fn x25519_shared(scalar: &[u8], point: &[u8]) -> Option<[u8; 32]> {
    let shared = x25519_dalek::x25519(scalar.try_into().ok()?, point.try_into().ok()?);
    (shared.iter().fold(0, |any, &byte| any | byte) != 0).then_some(shared)
}

/// An ECDSA signature's DER `SEQUENCE { r, s }` from the two numbers side by side.
pub(crate) fn signature_to_der(signature: &[u8]) -> Vec<u8> {
    use crate::crypto_x509::wrap_der_tlv;
    let (r, s) = signature.split_at(signature.len() / 2);
    let integer = |bytes: &[u8]| {
        let start = bytes.iter().position(|&byte| byte != 0).unwrap_or(bytes.len() - 1);
        let mut digits = Vec::with_capacity(bytes.len() - start + 1);
        if bytes[start] & 0x80 != 0 {
            digits.push(0);
        }
        digits.extend_from_slice(&bytes[start..]);
        wrap_der_tlv(0x02, &digits)
    };
    let mut body = integer(r);
    body.extend_from_slice(&integer(s));
    wrap_der_tlv(0x30, &body)
}

/// The two numbers of a DER signature side by side, each at the curve's length.
pub(crate) fn signature_from_der(curve: Curve, der: &[u8]) -> Option<Vec<u8>> {
    use crate::crypto_x509::parse_tlv;
    let (0x30, _, body, []) = parse_tlv(der)? else { return None };
    let (0x02, _, r, rest) = parse_tlv(body)? else { return None };
    let (0x02, _, s, []) = parse_tlv(rest)? else { return None };
    let mut out = curve.scalar(r)?;
    out.extend_from_slice(&curve.scalar(s)?);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
    }

    /// RFC 7748, section 6.1.
    #[test]
    fn x25519_agrees_with_rfc_7748() {
        let alice = hex("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
        let bob = hex("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
        let alice_public = x25519_public(&alice).unwrap();
        let bob_public = x25519_public(&bob).unwrap();
        assert_eq!(alice_public.to_vec(), hex("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a"));
        assert_eq!(bob_public.to_vec(), hex("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f"));
        let shared = hex("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
        assert_eq!(x25519_shared(&alice, &bob_public).unwrap().to_vec(), shared);
        assert_eq!(x25519_shared(&bob, &alice_public).unwrap().to_vec(), shared);
        assert_eq!(x25519_shared(&alice, &[0; 32]), None);
    }

    /// RFC 5903, section 8.1.
    #[test]
    fn ecdh_agrees_with_rfc_5903() {
        let i = hex("c88f01f510d9ac3f70a292daa2316de544e9aab8afe84049c62a9c57862d1433");
        let r = hex("c6ef9c5d78ae012a011164acb397ce2088685d8f06bf9be0b283ab46476bee53");
        let shared = hex("d6840f6b42f6edafd13116e0e12565202fef8e9ece7dce03812464d04b9442de");
        let gi = Curve::P256.public(&i, PointForm::Uncompressed).unwrap();
        let gr = Curve::P256.public(&r, PointForm::Uncompressed).unwrap();
        assert_eq!(Curve::P256.shared(&i, &gr).unwrap(), shared);
        assert_eq!(Curve::P256.shared(&r, &gi).unwrap(), shared);
    }

    #[test]
    fn signs_every_length_of_hash() {
        for curve in [Curve::P256, Curve::P384, Curve::P521, Curve::K256] {
            let key = curve.generate();
            let public = curve.public(&key, PointForm::Compressed).unwrap();
            for length in [20, 32, 48, 64] {
                let hash = vec![0xa5; length];
                let signature = curve.sign(&key, &hash).unwrap();
                assert_eq!(signature.len(), 2 * curve.field_len());
                assert!(curve.verify(&public, &hash, &signature), "{curve:?} {length}");
                assert_eq!(signature_from_der(curve, &signature_to_der(&signature)).unwrap(), signature);
            }
        }
    }
}
