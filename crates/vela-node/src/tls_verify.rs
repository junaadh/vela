//! Whether the certificates of a peer are trusted, by the rules of OpenSSL's
//! `X509_verify_cert` as Node calls it: every rule is looked at, and what the last one
//! that fails says is the error. The signatures are `ring`'s to check.
//!
//! `webpki` alone decides over the bundled roots, of which only the names and keys are
//! known. It cannot over a program's own: it takes any certificate as an anchor, never
//! looks at the dates of a root, and knows no X.509 v1.

use std::sync::{Arc, OnceLock};

use rustls::pki_types::{CertificateDer, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::server::danger::ClientCertVerifier;
use rustls::{RootCertStore, server::WebPkiClientVerifier};
use x509_parser::certificate::X509Certificate;
use x509_parser::extensions::{GeneralName, KeyUsage, NSCertType, NameConstraints, ParsedExtension};
use x509_parser::prelude::FromDer;
use x509_parser::revocation_list::CertificateRevocationList;
use x509_parser::x509::{SubjectPublicKeyInfo, X509Version};

use crate::crypto_x509::{parse_spki, verify_signature};

/// OpenSSL's limit on the length of a chain.
const MAX_CHAIN: usize = 100;
/// How many issuers are tried before a chain is given up.
const MAX_TRIES: usize = 1000;

/// Node's security level: no key or signature of less than 112 bits.
pub(crate) const DEFAULT_LEVEL: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    Server,
    Client,
}

/// What a peer's certificates are checked against.
#[derive(Debug, Default)]
pub(crate) struct TrustStore {
    /// The program's own, in DER.
    pub(crate) certificates: Vec<Vec<u8>>,
    /// Whether the bundled roots are trusted too.
    pub(crate) bundled: bool,
    /// Revocation lists in DER: with any, every certificate of a chain needs one.
    pub(crate) crls: Vec<Vec<u8>>,
    /// Whether a certificate of the program's is trusted although it did not sign itself.
    pub(crate) partial_chain: bool,
    /// OpenSSL's security level.
    pub(crate) level: u8,
    /// SHA-256 of more keys no chain may hold, in hex: what Node's tests block.
    pub(crate) blocked: Vec<String>,
    /// Whether `--use-system-ca` was given, which an error otherwise advises.
    pub(crate) system_ca: bool,
}

/// OpenSSL's `X509_V_ERR_` codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChainError {
    NoCertificate,
    UnableToGetIssuer,
    UnableToGetIssuerLocally,
    UnableToVerifyLeaf,
    DepthZeroSelfSigned,
    SelfSignedInChain,
    ChainTooLong,
    SignatureFailure,
    NotYetValid,
    Expired,
    InvalidCa,
    PathLengthExceeded,
    InvalidPurpose,
    Revoked,
    UnableToGetCrl,
    CrlSignatureFailure,
    CrlNotYetValid,
    CrlExpired,
    NoCrlSign,
    NoCertificateSign,
    UnhandledCriticalCrlExtension,
    UnhandledCriticalExtension,
    InvalidExtension,
    ProxyCertificate,
    LeafKeyTooSmall,
    CaKeyTooSmall,
    CaDigestTooWeak,
    PermittedViolation,
    ExcludedViolation,
    Malformed,
}

impl ChainError {
    /// The `code` Node gives the error.
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::NoCertificate | Self::UnableToGetIssuer => "UNABLE_TO_GET_ISSUER_CERT",
            Self::UnableToGetIssuerLocally => "UNABLE_TO_GET_ISSUER_CERT_LOCALLY",
            Self::UnableToVerifyLeaf => "UNABLE_TO_VERIFY_LEAF_SIGNATURE",
            Self::DepthZeroSelfSigned => "DEPTH_ZERO_SELF_SIGNED_CERT",
            Self::SelfSignedInChain => "SELF_SIGNED_CERT_IN_CHAIN",
            Self::ChainTooLong => "CERT_CHAIN_TOO_LONG",
            Self::SignatureFailure => "CERT_SIGNATURE_FAILURE",
            Self::NotYetValid => "CERT_NOT_YET_VALID",
            Self::Expired => "CERT_HAS_EXPIRED",
            Self::InvalidCa => "INVALID_CA",
            Self::PathLengthExceeded => "PATH_LENGTH_EXCEEDED",
            Self::InvalidPurpose => "INVALID_PURPOSE",
            Self::Revoked => "CERT_REVOKED",
            Self::UnableToGetCrl => "UNABLE_TO_GET_CRL",
            Self::CrlSignatureFailure => "CRL_SIGNATURE_FAILURE",
            Self::CrlNotYetValid => "CRL_NOT_YET_VALID",
            Self::CrlExpired => "CRL_HAS_EXPIRED",
            _ => "UNSPECIFIED",
        }
    }

    /// What `X509_verify_cert_error_string` says, with Node's advice.
    pub(crate) fn message(self, system_ca: bool) -> String {
        let reason = match self {
            Self::NoCertificate | Self::UnableToGetIssuer => "unable to get issuer certificate",
            Self::UnableToGetIssuerLocally => "unable to get local issuer certificate",
            Self::UnableToVerifyLeaf => "unable to verify the first certificate",
            Self::DepthZeroSelfSigned => "self-signed certificate",
            Self::SelfSignedInChain => "self-signed certificate in certificate chain",
            Self::ChainTooLong => "certificate chain too long",
            Self::SignatureFailure => "certificate signature failure",
            Self::NotYetValid => "certificate is not yet valid or the system clock is incorrect",
            Self::Expired => "certificate has expired",
            Self::InvalidCa => "invalid CA certificate",
            Self::PathLengthExceeded => "path length constraint exceeded",
            Self::InvalidPurpose => "unsuitable certificate purpose",
            Self::Revoked => "certificate revoked",
            Self::UnableToGetCrl => "unable to get certificate CRL",
            Self::CrlSignatureFailure => "CRL signature failure",
            Self::CrlNotYetValid => "CRL is not yet valid",
            Self::CrlExpired => "CRL has expired",
            Self::NoCrlSign => "key usage does not include CRL signing",
            Self::NoCertificateSign => "key usage does not include certificate signing",
            Self::UnhandledCriticalCrlExtension => "unhandled critical CRL extension",
            Self::UnhandledCriticalExtension => "unhandled critical extension",
            Self::InvalidExtension => "invalid or inconsistent certificate extension",
            Self::ProxyCertificate => "proxy certificates not allowed, please set the appropriate flag",
            Self::LeafKeyTooSmall => "EE certificate key too weak",
            Self::CaKeyTooSmall => "CA certificate key too weak",
            Self::CaDigestTooWeak => "CA signature digest algorithm too weak",
            Self::PermittedViolation => "permitted subtree violation",
            Self::ExcludedViolation => "excluded subtree violation",
            Self::Malformed => "unspecified certificate verification error",
        };
        let advise = matches!(self, Self::UnableToVerifyLeaf | Self::DepthZeroSelfSigned)
            || matches!(self, Self::NoCertificate | Self::UnableToGetIssuer) && !system_ca;
        if advise {
            format!("{reason}; if the root CA is installed locally, try running Node.js with --use-system-ca")
        } else {
            reason.to_string()
        }
    }
}

/// SHA-256 of the public keys no chain may hold, whoever signed it: intermediates whose
/// private keys got out in October 2026. The list is Node's (src/crypto/crypto_context.cc).
const BLOCKED_KEYS: [[u8; 32]; 8] = [
    // C=US, O=eMudhra Inc, CN=EM DV TLS CA - G3C
    [
        0x49, 0xdd, 0x35, 0x3d, 0xc2, 0xb9, 0x19, 0xa3, 0x77, 0x06, 0x45, 0x11, 0x7d, 0x0e, 0x60, 0xc1,
        0x61, 0x15, 0xe7, 0xd1, 0xbc, 0x25, 0x9e, 0xef, 0xe7, 0x34, 0xb0, 0x0e, 0xa4, 0x34, 0xfe, 0x5f,
    ],
    // C=US, O=eMudhra Inc, CN=EM EV TLS CA - G3C
    [
        0x5c, 0x06, 0x60, 0xa2, 0xb1, 0x64, 0x91, 0x0d, 0x8f, 0xf5, 0x89, 0xc1, 0x8e, 0x14, 0x55, 0x2e,
        0x9e, 0x0e, 0xc2, 0x37, 0xdc, 0xef, 0xe2, 0xcb, 0x73, 0x6d, 0x41, 0xa4, 0x81, 0x1f, 0x81, 0xa0,
    ],
    // C=US, O=eMudhra Inc, CN=EM OV TLS CA - G3C
    [
        0x63, 0xec, 0xef, 0xee, 0x43, 0x1d, 0x49, 0x52, 0x3b, 0xc1, 0x13, 0x6c, 0x4e, 0x72, 0xd0, 0x20,
        0x6a, 0x47, 0x70, 0x86, 0xca, 0xf6, 0x06, 0xcd, 0x5c, 0xf0, 0x25, 0x68, 0x6c, 0x10, 0x9c, 0xf8,
    ],
    // C=US, O=eMudhra Inc, CN=EM OV CS CA - G3C
    [
        0x92, 0xc0, 0x63, 0xd6, 0x7e, 0x8f, 0x14, 0xdb, 0x71, 0xd2, 0x88, 0xe1, 0x12, 0x66, 0xff, 0xda,
        0xf6, 0x9c, 0xbf, 0x11, 0x5f, 0x7b, 0xab, 0x14, 0xf3, 0xbc, 0x2f, 0x68, 0xd2, 0x5e, 0x0e, 0x30,
    ],
    // C=NL, O=eMudhra BV, CN=EM DV TLS CA - G3B
    [
        0xeb, 0xed, 0x64, 0x75, 0xc2, 0xc2, 0xd8, 0x0f, 0xcb, 0x19, 0x9f, 0x3f, 0xe8, 0xdd, 0x6e, 0x6b,
        0x3c, 0xe6, 0x0b, 0x77, 0xeb, 0x15, 0xd4, 0xe4, 0x2c, 0x3d, 0xec, 0x0c, 0x6f, 0x5b, 0x51, 0x05,
    ],
    // C=NL, O=eMudhra BV, CN=EM OV CS CA - G3B
    [
        0xec, 0x4f, 0xfa, 0x1a, 0xd0, 0xac, 0x88, 0x08, 0x13, 0x14, 0xb7, 0xaa, 0xff, 0xef, 0x6a, 0x91,
        0xf9, 0x7c, 0xd5, 0x72, 0x91, 0xbb, 0x5b, 0xa6, 0x86, 0xc5, 0x41, 0x5f, 0x5e, 0xb4, 0xf6, 0xb6,
    ],
    // C=NL, O=eMudhra BV, CN=EM OV TLS CA - G3B
    [
        0x43, 0xbf, 0xfa, 0x19, 0xd6, 0xef, 0x65, 0x14, 0x51, 0xf6, 0x84, 0x1e, 0x01, 0x99, 0x31, 0xe9,
        0x6f, 0x6f, 0x2e, 0xae, 0xff, 0x28, 0xab, 0x4b, 0x6f, 0x1c, 0xe4, 0x57, 0x6d, 0xe2, 0x71, 0x7b,
    ],
    // C=NL, O=eMudhra BV, CN=EM EV TLS CA - G3B
    [
        0xe0, 0x25, 0x4c, 0x7f, 0xcd, 0xc2, 0x65, 0xe2, 0xf0, 0xf8, 0xa4, 0x28, 0xda, 0xbb, 0x75, 0xab,
        0x4a, 0xe0, 0x39, 0xb4, 0x87, 0x2d, 0x62, 0xf5, 0xee, 0x57, 0xf0, 0x87, 0x7d, 0x5a, 0x8a, 0x41,
    ],
];

fn is_blocked(certificate: &Certificate<'_>, store: &TrustStore) -> bool {
    let digest = ring::digest::digest(&ring::digest::SHA256, certificate.spki().raw);
    BLOCKED_KEYS.iter().any(|key| key == digest.as_ref())
        || !store.blocked.is_empty() && store.blocked.contains(&crate::crypto_digest::hex(digest.as_ref()))
}

/// Whether `der` is a revocation list.
pub(crate) fn is_revocation_list(der: &[u8]) -> bool {
    is_well_formed(der, 0) && CertificateRevocationList::from_der(der).is_ok_and(|(rest, _)| rest.is_empty())
}

/// Whether everything in `der` has a tag and its whole length, which the parser does not look at
/// in names and extensions.
fn is_well_formed(mut der: &[u8], depth: usize) -> bool {
    while !der.is_empty() {
        let Some((tag, _, content, rest)) = crate::crypto_x509::parse_tlv(der) else { return false };
        let is_constructed = tag & 0x20 != 0;
        if tag == 0 || is_constructed && (depth == 32 || !is_well_formed(content, depth + 1)) {
            return false;
        }
        der = rest;
    }
    true
}

/// `X509_check_issued`: whether by its names, key identifiers and usages `issuer` may have issued
/// `cert`. As in OpenSSL the signature is not looked at: that is for `X509Certificate.verify`.
pub(crate) fn check_issued(cert: &[u8], issuer: &[u8]) -> bool {
    let (Some(cert), Some(issuer)) = (Certificate::parse(cert), Certificate::parse(issuer)) else {
        return false;
    };
    cert.may_be_issued_by(&issuer)
        && issuer.usage.is_none_or(|usage| usage.key_cert_sign())
        && issuer.may_make_signature_of(&cert)
}

/// Whether `der` is one sequence, well formed to its end.
fn is_sequence(der: &[u8]) -> bool {
    matches!(crate::crypto_x509::parse_tlv(der), Some((0x30, _, _, []))) && is_well_formed(der, 0)
}

/// A certificate, and what its extensions say.
struct Certificate<'a> {
    der: &'a [u8],
    x509: X509Certificate<'a>,
    /// An extension that is there twice, or cannot be read.
    invalid: bool,
    unhandled_critical: bool,
    /// Its alternative names are whole, but not text: no name constraint lets them through.
    unread_names: bool,
    proxy: bool,
    basic: Option<(bool, Option<u32>)>,
    usage: Option<KeyUsage>,
    /// Whether the extended key usage has servers, and clients.
    extended: Option<(bool, bool)>,
    netscape: Option<NSCertType>,
    subject_key: Option<&'a [u8]>,
    authority_key: Option<&'a [u8]>,
    authority_serial: Option<&'a [u8]>,
    constraints: Option<NameConstraints<'a>>,
}

impl<'a> Certificate<'a> {
    fn parse(der: &'a [u8]) -> Option<Self> {
        let (rest, x509) = X509Certificate::from_der(der).ok()?;
        if !rest.is_empty() {
            return None;
        }
        let mut out = Self {
            der,
            invalid: x509.tbs_certificate.extensions_map().is_err(),
            unhandled_critical: false,
            unread_names: false,
            proxy: false,
            basic: None,
            usage: None,
            extended: None,
            netscape: None,
            subject_key: None,
            authority_key: None,
            authority_serial: None,
            constraints: None,
            x509,
        };
        for extension in out.x509.tbs_certificate.extensions() {
            match extension.parsed_extension() {
                ParsedExtension::BasicConstraints(basic) => {
                    // A path length is only for an authority.
                    out.invalid |= !basic.ca && basic.path_len_constraint.is_some();
                    out.basic = Some((basic.ca, basic.path_len_constraint));
                }
                ParsedExtension::KeyUsage(usage) => out.usage = Some(*usage),
                ParsedExtension::ExtendedKeyUsage(usage) => out.extended = Some((usage.server_auth, usage.client_auth)),
                ParsedExtension::NSCertType(kinds) => out.netscape = Some(*kinds),
                ParsedExtension::SubjectKeyIdentifier(id) => {
                    out.unhandled_critical |= extension.critical;
                    out.subject_key = Some(id.0);
                }
                ParsedExtension::AuthorityKeyIdentifier(id) => {
                    out.unhandled_critical |= extension.critical;
                    out.authority_key = id.key_identifier.as_ref().map(|id| id.0);
                    out.authority_serial = id.authority_cert_serial;
                }
                ParsedExtension::NameConstraints(names) => out.constraints = Some(names.clone()),
                ParsedExtension::SubjectAlternativeName(_)
                | ParsedExtension::CertificatePolicies(_)
                | ParsedExtension::PolicyMappings(_)
                | ParsedExtension::PolicyConstraints(_)
                | ParsedExtension::InhibitAnyPolicy(_)
                | ParsedExtension::CRLDistributionPoints(_) => {}
                ParsedExtension::ParseError { .. } => match extension.oid.to_id_string().as_str() {
                    // OpenSSL takes names of any bytes, so only their encoding is looked at here.
                    "2.5.29.17" if is_sequence(extension.value) => out.unread_names = true,
                    // What OpenSSL does not read when it checks a chain: authorityInfoAccess,
                    // subjectInfoAccess and issuerAltName.
                    "1.3.6.1.5.5.7.1.1" | "1.3.6.1.5.5.7.1.11" | "2.5.29.18" => {
                        out.unhandled_critical |= extension.critical;
                    }
                    _ => out.invalid = true,
                },
                _ => {
                    // proxyCertInfo
                    out.proxy |= extension.oid.to_id_string() == "1.3.6.1.5.5.7.1.14";
                    out.unhandled_critical |= extension.critical;
                }
            }
        }
        Some(out)
    }

    fn spki(&self) -> &SubjectPublicKeyInfo<'a> {
        &self.x509.tbs_certificate.subject_pki
    }

    fn subject(&self) -> &'a [u8] {
        self.x509.tbs_certificate.subject.as_raw()
    }

    fn is_self_issued(&self) -> bool {
        self.subject() == self.x509.tbs_certificate.issuer.as_raw()
    }

    fn is_self_signed(&self) -> bool {
        self.is_self_issued() && self.names_key_of(self)
    }

    /// Whether the authority key identifier is that of `issuer`, where both have one.
    fn names_key_of(&self, issuer: &Self) -> bool {
        let agree = |mine: Option<&[u8]>, theirs: Option<&[u8]>| match (mine, theirs) {
            (Some(mine), Some(theirs)) => mine == theirs,
            _ => true,
        };
        agree(self.authority_key, issuer.subject_key)
            && agree(self.authority_serial, Some(issuer.x509.tbs_certificate.raw_serial()))
    }

    /// By the names: whether `issuer` may sign, and did, is for `check_signatures`.
    fn may_be_issued_by(&self, issuer: &Self) -> bool {
        !self.invalid
            && !issuer.invalid
            && self.x509.tbs_certificate.issuer.as_raw() == issuer.subject()
            && self.names_key_of(issuer)
    }

    /// Whether its key is of the kind that `cert` is signed with.
    fn may_make_signature_of(&self, cert: &Self) -> bool {
        let key = self.spki().algorithm.algorithm.to_id_string();
        let signature = cert.x509.signature_algorithm.algorithm.to_id_string();
        match key.as_str() {
            "1.2.840.113549.1.1.1" => signature.starts_with("1.2.840.113549.1.1."),
            "1.2.840.113549.1.1.10" => signature == key,
            "1.2.840.10045.2.1" => signature.starts_with("1.2.840.10045.4."),
            _ => signature == key,
        }
    }

    fn is_signed_by(&self, issuer: &Self) -> bool {
        self.x509.signature_algorithm == self.x509.tbs_certificate.signature
            && verify_signature(
                issuer.spki().raw,
                &self.x509.signature_algorithm.algorithm.to_id_string(),
                self.x509.signature_algorithm.parameters.as_ref().map(|any| (any.tag().0, any.data)),
                self.x509.tbs_certificate.as_ref(),
                &self.x509.signature_value.data,
            )
    }

    fn is_valid_at(&self, now: i64) -> Result<(), ChainError> {
        let validity = &self.x509.tbs_certificate.validity;
        if now < validity.not_before.timestamp() {
            Err(ChainError::NotYetValid)
        } else if now > validity.not_after.timestamp() {
            Err(ChainError::Expired)
        } else {
            Ok(())
        }
    }

    /// OpenSSL's `X509_check_ca`.
    fn is_authority(&self) -> bool {
        if self.usage.is_some_and(|usage| !usage.key_cert_sign()) {
            return false;
        }
        match self.basic {
            Some((authority, _)) => authority,
            None => {
                self.x509.version() == X509Version::V1 && self.is_self_signed()
                    || self.usage.is_some()
                    || self.netscape.is_some_and(|kinds| kinds.ssl_ca())
            }
        }
    }

    /// OpenSSL's `X509_check_purpose` for a TLS peer, or for who signs for one.
    fn is_fit_for(&self, purpose: Purpose, authority: bool) -> bool {
        let server = purpose == Purpose::Server;
        if self.extended.is_some_and(|(servers, clients)| if server { !servers } else { !clients }) {
            return false;
        }
        if authority {
            return self.is_authority();
        }
        self.netscape.is_none_or(|kinds| if server { kinds.ssl_server() } else { kinds.ssl_client() })
            && self.usage.is_none_or(|usage| {
                usage.digital_signature() || usage.key_agreement() || server && usage.key_encipherment()
            })
    }

    /// How many bits of security the key has.
    fn key_bits(&self) -> u32 {
        let Some(key) = parse_spki(self.spki().raw).filter(|key| key.valid) else { return 0 };
        match (key.rsa_bits, key.ec_bits) {
            (Some(bits), _) => match bits {
                15360.. => 256,
                7680.. => 192,
                3072.. => 128,
                2048.. => 112,
                1024.. => 80,
                _ => 0,
            },
            (_, Some(bits)) => bits as u32 / 2,
            // Ed25519
            _ => 128,
        }
    }

    /// How many bits of security the digest under the signature has.
    fn digest_bits(&self) -> u32 {
        match self.x509.signature_algorithm.algorithm.to_id_string().as_str() {
            "1.2.840.113549.1.1.4" | "1.2.840.113549.1.1.5" | "1.2.840.10045.4.1" => 63,
            "1.2.840.113549.1.1.14" | "1.2.840.10045.4.3.1" => 112,
            _ => 128,
        }
    }
}

const fn level_bits(level: u8) -> u32 {
    match level {
        0 => 0,
        1 => 80,
        2 => 112,
        3 => 128,
        4 => 192,
        _ => 256,
    }
}

struct Search<'s, 'a> {
    trusted: &'s [Certificate<'a>],
    sent: &'s [Certificate<'a>],
    partial_chain: bool,
    now: i64,
    tries: usize,
    /// The first chain that led nowhere, which the error is about.
    dead_end: Option<(Vec<&'s Certificate<'a>>, usize)>,
}

impl<'s, 'a> Search<'s, 'a> {
    fn holds(&self, certificate: &Certificate<'_>) -> bool {
        self.trusted.iter().any(|one| one.der == certificate.der)
    }

    /// Goes on from the last of `chain` until something trusted. The first `from_peer`
    /// are the peer's: after one that is trusted, only trusted ones follow.
    fn extend(&mut self, chain: &mut Vec<&'s Certificate<'a>>, from_peer: usize) -> bool {
        let Some(&last) = chain.last() else { return false };
        if last.is_self_signed() || self.partial_chain {
            if self.holds(last) {
                return true;
            }
        }
        if !last.is_self_signed() && chain.len() < MAX_CHAIN {
            let mut issuers: Vec<(&'s Certificate<'a>, bool)> =
                self.trusted.iter().filter(|one| last.may_be_issued_by(one)).map(|one| (one, true)).collect();
            if from_peer == chain.len() {
                issuers.extend(self.sent.iter().filter(|one| last.may_be_issued_by(one)).map(|one| (one, false)));
            }
            // Those whose time it is come first.
            issuers.sort_by_key(|(one, trusted)| (!trusted, one.is_valid_at(self.now).is_err()));
            for (issuer, trusted) in issuers {
                if self.tries == MAX_TRIES || chain.iter().any(|one| one.der == issuer.der) {
                    continue;
                }
                self.tries += 1;
                chain.push(issuer);
                if self.extend(chain, if trusted { from_peer } else { from_peer + 1 }) {
                    return true;
                }
                chain.pop();
            }
        }
        if self.dead_end.is_none() {
            self.dead_end = Some((chain.clone(), from_peer));
        }
        false
    }
}

/// Whether `peer`, its own certificate first, is trusted for `purpose` at `now`.
pub(crate) fn verify_chain(
    peer: &[CertificateDer<'_>],
    store: &TrustStore,
    purpose: Purpose,
    now: UnixTime,
) -> Result<(), ChainError> {
    let sent: Option<Vec<Certificate<'_>>> = peer.iter().take(MAX_CHAIN).map(|der| Certificate::parse(der)).collect();
    let sent = sent.ok_or(ChainError::Malformed)?;
    let leaf = sent.first().ok_or(ChainError::NoCertificate)?;

    if store.bundled && store.crls.is_empty() && bundled_roots_trust(peer, purpose, now) {
        // The chain is not known, so nothing that was sent may be blocked.
        return if sent.iter().any(|one| is_blocked(one, store)) { Err(ChainError::Revoked) } else { check_level(&[leaf], store.level) };
    }

    let trusted: Vec<Certificate<'_>> = store.certificates.iter().filter_map(|der| Certificate::parse(der)).collect();
    let now = now.as_secs() as i64;
    let mut search = Search { trusted: &trusted, sent: &sent[1..], partial_chain: store.partial_chain, now, tries: 0, dead_end: None };
    let mut chain = vec![leaf];
    let found = search.extend(&mut chain, 1);
    let mut error = None;
    if !found {
        let (dead_end, from_peer) = search.dead_end.unwrap_or((chain, 1));
        chain = dead_end;
        let last = chain[chain.len() - 1];
        error = Some(if chain.len() >= MAX_CHAIN {
            ChainError::ChainTooLong
        } else if last.is_self_signed() {
            if chain.len() == 1 { ChainError::DepthZeroSelfSigned } else { ChainError::SelfSignedInChain }
        } else if from_peer < chain.len() {
            ChainError::UnableToGetIssuer
        } else {
            ChainError::UnableToGetIssuerLocally
        });
    }
    let mut look = |outcome: Result<(), ChainError>| {
        if let Err(failed) = outcome {
            error = Some(failed);
        }
    };
    check_extensions(&chain, purpose, &mut look);
    look(check_level(&chain, store.level));
    if !store.crls.is_empty() {
        check_revocation(&chain, &store.crls, now, &mut look);
    }
    check_signatures(&chain, store.partial_chain, now, &mut look);
    check_names(&chain, &mut look);

    // As Node, after OpenSSL is done: also what is not in the chain, if that failed.
    if chain.iter().any(|one| is_blocked(one, store))
        || error.is_some() && sent.iter().any(|one| is_blocked(one, store))
     {
        return Err(ChainError::Revoked);
    }
    error.map_or(Ok(()), Err)
}

#[allow(deprecated)] // As in `tls.rs`.
fn bundled_roots_trust(peer: &[CertificateDer<'_>], purpose: Purpose, now: UnixTime) -> bool {
    static ROOTS: OnceLock<Arc<RootCertStore>> = OnceLock::new();
    static CLIENTS: OnceLock<Option<Arc<dyn ClientCertVerifier>>> = OnceLock::new();
    let provider = rustls::crypto::ring::default_provider;
    let roots = ROOTS.get_or_init(|| Arc::new(RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() }));
    let Some((leaf, others)) = peer.split_first() else { return false };
    match purpose {
        Purpose::Server => ParsedCertificate::try_from(leaf).is_ok_and(|leaf| {
            let algorithms = provider().signature_verification_algorithms;
            rustls::client::verify_server_cert_signed_by_trust_anchor(&leaf, roots, others, now, algorithms.all).is_ok()
        }),
        Purpose::Client => CLIENTS
            .get_or_init(|| {
                let builder = WebPkiClientVerifier::builder_with_provider(roots.clone(), Arc::new(provider()));
                builder.build().ok()
            })
            .as_ref()
            .is_some_and(|verifier| verifier.verify_client_cert(leaf, others, now).is_ok()),
    }
}

type Look<'l> = dyn FnMut(Result<(), ChainError>) + 'l;

fn check_extensions(chain: &[&Certificate<'_>], purpose: Purpose, look: &mut Look<'_>) {
    let mut length = 0;
    for (at, one) in chain.iter().enumerate() {
        let authority = at > 0;
        let mut need = |held: bool, error: ChainError| look(if held { Ok(()) } else { Err(error) });
        need(!one.unhandled_critical, ChainError::UnhandledCriticalExtension);
        need(!one.proxy, ChainError::ProxyCertificate);
        need(!authority || one.is_authority(), ChainError::InvalidCa);
        need(one.is_fit_for(purpose, authority), ChainError::InvalidPurpose);
        need(!one.invalid, ChainError::InvalidExtension);
        if authority {
            let limit = one.basic.and_then(|(_, limit)| limit);
            need(limit.is_none_or(|limit| length <= limit), ChainError::PathLengthExceeded);
            if !one.is_self_issued() {
                length += 1;
            }
        }
    }
}

fn check_level(chain: &[&Certificate<'_>], level: u8) -> Result<(), ChainError> {
    let least = level_bits(level);
    let mut outcome = Ok(());
    for (at, one) in chain.iter().enumerate() {
        if one.key_bits() < least {
            outcome = Err(if at == 0 { ChainError::LeafKeyTooSmall } else { ChainError::CaKeyTooSmall });
        }
        // The signature of what is trusted for itself does not matter.
        if at + 1 < chain.len() && one.digest_bits() < least {
            outcome = Err(ChainError::CaDigestTooWeak);
        }
    }
    outcome
}

fn check_signatures(chain: &[&Certificate<'_>], partial_chain: bool, now: i64, look: &mut Look<'_>) {
    let top = chain.len() - 1;
    let mut at = top;
    let mut signed = false;
    if !chain[top].is_self_signed() && !partial_chain {
        if top == 0 {
            look(Err(ChainError::UnableToVerifyLeaf));
        } else {
            at -= 1;
            signed = true;
        }
    }
    loop {
        if signed {
            let issuer = chain[at + 1];
            if issuer.usage.is_some_and(|usage| !usage.key_cert_sign()) {
                look(Err(ChainError::NoCertificateSign));
            }
            if !chain[at].is_signed_by(issuer) {
                look(Err(ChainError::SignatureFailure));
            }
        }
        look(chain[at].is_valid_at(now));
        if at == 0 {
            return;
        }
        at -= 1;
        signed = true;
    }
}

fn check_revocation(chain: &[&Certificate<'_>], crls: &[Vec<u8>], now: i64, look: &mut Look<'_>) {
    let lists: Vec<CertificateRevocationList<'_>> =
        crls.iter().filter_map(|der| CertificateRevocationList::from_der(der).ok()).map(|(_, list)| list).collect();
    for (at, one) in chain.iter().enumerate() {
        let issuer = chain.get(at + 1).copied().unwrap_or(one);
        let list = lists
            .iter()
            .filter(|list| list.issuer().as_raw() == one.x509.tbs_certificate.issuer.as_raw())
            .max_by_key(|list| list.last_update().timestamp());
        let Some(list) = list else {
            look(Err(ChainError::UnableToGetCrl));
            continue;
        };
        if issuer.usage.is_some_and(|usage| !usage.crl_sign()) {
            look(Err(ChainError::NoCrlSign));
        }
        if now < list.last_update().timestamp() {
            look(Err(ChainError::CrlNotYetValid));
        }
        if list.next_update().is_some_and(|next| now > next.timestamp()) {
            look(Err(ChainError::CrlExpired));
        }
        let signed = list.signature_algorithm == list.tbs_cert_list.signature
            && verify_signature(
                issuer.spki().raw,
                &list.signature_algorithm.algorithm.to_id_string(),
                list.signature_algorithm.parameters.as_ref().map(|any| (any.tag().0, any.data)),
                list.tbs_cert_list.as_ref(),
                &list.signature_value.data,
            );
        if !signed {
            look(Err(ChainError::CrlSignatureFailure));
        }
        // A list of only some certificates among them, which would say so.
        if list.extensions().iter().any(|extension| extension.critical) {
            look(Err(ChainError::UnhandledCriticalCrlExtension));
        }
        if list.iter_revoked_certificates().any(|gone| gone.raw_serial() == one.x509.tbs_certificate.raw_serial()) {
            look(Err(ChainError::Revoked));
        }
    }
}

/// The name constraints of every authority, over each certificate under it.
fn check_names(chain: &[&Certificate<'_>], look: &mut Look<'_>) {
    for at in (0..chain.len()).rev() {
        if at > 0 && chain[at].is_self_issued() {
            continue;
        }
        for authority in chain[at + 1..].iter().rev() {
            if let Some(constraints) = &authority.constraints {
                look(names_are_within(chain[at], constraints, at == 0));
            }
        }
    }
}

fn names_are_within(one: &Certificate<'_>, constraints: &NameConstraints<'_>, leaf: bool) -> Result<(), ChainError> {
    if one.unread_names {
        let permits = constraints.permitted_subtrees.is_some();
        return Err(if permits { ChainError::PermittedViolation } else { ChainError::ExcludedViolation });
    }
    let tbs = &one.x509.tbs_certificate;
    let mut names = Vec::new();
    if tbs.subject.iter().next().is_some() {
        names.push(GeneralName::DirectoryName(tbs.subject.clone()));
    }
    for email in tbs.subject.iter_email().filter_map(|email| email.as_str().ok()) {
        names.push(GeneralName::RFC822Name(email));
    }
    let mut has_dns = false;
    for extension in tbs.extensions() {
        if let ParsedExtension::SubjectAlternativeName(alternative) = extension.parsed_extension() {
            has_dns |= alternative.general_names.iter().any(|name| matches!(name, GeneralName::DNSName(_)));
            names.extend(alternative.general_names.iter().cloned());
        }
    }
    // Without a DNS name the common name is what the host's name is compared with.
    if leaf && !has_dns {
        for common in tbs.subject.iter_common_name() {
            // One that is not text cannot be looked at, so it is not let through.
            let common = common.as_str().map_err(|_| ChainError::PermittedViolation)?;
            if is_host_name(common) {
                names.push(GeneralName::DNSName(common));
            }
        }
    }
    let subtrees = |trees: &Option<Vec<x509_parser::extensions::GeneralSubtree<'_>>>, name: &GeneralName<'_>| {
        let mut any = false;
        let mut within = false;
        for tree in trees.iter().flatten() {
            if std::mem::discriminant(&tree.base) == std::mem::discriminant(name) {
                any = true;
                within |= is_within(name, &tree.base).unwrap_or(false);
            }
        }
        (any, within)
    };
    for name in &names {
        let (limited, permitted) = subtrees(&constraints.permitted_subtrees, name);
        if limited && !permitted {
            return Err(ChainError::PermittedViolation);
        }
        for tree in constraints.excluded_subtrees.iter().flatten() {
            if std::mem::discriminant(&tree.base) == std::mem::discriminant(name)
                && is_within(name, &tree.base).unwrap_or(true)
            {
                return Err(ChainError::ExcludedViolation);
            }
        }
    }
    Ok(())
}

/// Whether a common name is taken for that of a host: it has two labels or more.
fn is_host_name(name: &str) -> bool {
    name.contains('.')
        && name.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
}

/// Whether `name` is in the subtree `base`, which is of its type: nothing for a type that
/// is not compared here.
fn is_within(name: &GeneralName<'_>, base: &GeneralName<'_>) -> Option<bool> {
    let ends = |text: &str, end: &str| {
        text.len() >= end.len()
            && text.as_bytes()[text.len() - end.len()..].eq_ignore_ascii_case(end.as_bytes())
    };
    match (name, base) {
        (GeneralName::DNSName(name), GeneralName::DNSName(base)) => Some(
            base.is_empty()
                || ends(name, base)
                    && (name.len() == base.len()
                        || base.starts_with('.')
                        || name.as_bytes()[name.len() - base.len() - 1] == b'.'),
        ),
        (GeneralName::RFC822Name(name), GeneralName::RFC822Name(base)) => {
            let (_, host) = name.rsplit_once('@')?;
            Some(if base.contains('@') {
                name == base
            } else if base.starts_with('.') {
                ends(host, base)
            } else {
                host.eq_ignore_ascii_case(base)
            })
        }
        (GeneralName::IPAddress(name), GeneralName::IPAddress(base)) => {
            if base.len() != name.len() * 2 {
                return Some(false);
            }
            let (network, mask) = base.split_at(name.len());
            Some(name.iter().zip(network).zip(mask).all(|((name, network), mask)| name & mask == network & mask))
        }
        (GeneralName::DirectoryName(name), GeneralName::DirectoryName(base)) => {
            Some(base.iter().count() <= name.iter().count() && base.iter().zip(name.iter()).all(|(base, name)| base == name))
        }
        _ => None,
    }
}
