//! Host functions for `node:tls` (`vela:node/tls`), over `rustls` with `ring`: the contexts
//! that a program makes, and the connections of its sockets (vela/tls_wrap.ts moves the bytes).
//! All of it runs on the loop's thread, as OpenSSL does in Node.

use crate::crypto_x509::{
    base64_encode, parse_cert_der, verify_tls_handshake_sig,
};
use crate::handles::Handles;
use crate::tls_errors::SslError;
use crate::tls_session::{ClientSessions, Event, Hello, Keylog, Resumable, ServerSessions, Session, Ticket, tell_local, tell_ocsp, tell_sealed};
use crate::tls_verify::TrustStore;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::hkdf;
use ring::rand::{SecureRandom, SystemRandom};
use rustls::client::ResolvesClientCert;
use rustls::client::Resumption;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::{ClientHello, ProducesTickets, ResolvesServerCert};
use rustls::sign::{CertifiedKey, Signer, SigningKey};
use rustls::{
    CertificateError, CipherSuite, ClientConfig, Connection, DigitallySignedStruct, DistinguishedName,
    Error as TlsError, NamedGroup, ProtocolVersion, ServerConfig, SignatureAlgorithm, SignatureScheme,
    SupportedProtocolVersion,
};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::BufReader;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use vela_host::{Registry, Typed};
use vela_vm::{Cx, Throw, TypedArray};

// `SSL_OP_` bits.
const NO_TICKET: u32 = 0x4000;
const CIPHER_SERVER_PREFERENCE: u32 = 0x0040_0000;
const NO_TLS_1_2: u32 = 0x0800_0000;
const NO_TLS_1_3: u32 = 0x2000_0000;

/// How many sessions of clients are kept for programs to resume.
const KEPT_SESSIONS: usize = 1024;

/// For how many certificates of clients.
const KEPT_CLIENT_KEYS: usize = 16;

#[allow(deprecated)]
fn default_provider() -> CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// What JavaScript's `NativeSecureContext` has, in its order (`hostContext`).
struct Settings {
    ca_pem: String,
    cert_pem: String,
    key_pem: String,
    min_version: String,
    max_version: String,
    /// The names of TLS 1.3 on the first line and a cipher string on the second; or nothing.
    ciphers: String,
    crl_pem: String,
    partial_chain: bool,
    system_ca: bool,
    /// SHA-256 of public keys that Node's tests block, in hex.
    blocked: String,
    options: u32,
    sigalgs: String,
    curves: String,
    session_id_context: String,
    ticket_keys: String,
    session_timeout: u64,
}

impl Settings {
    fn from_vec(values: Vec<String>) -> Self {
        let mut values = values.into_iter();
        let mut next = || values.next().unwrap_or_default();
        Self {
            ca_pem: next(),
            cert_pem: next(),
            key_pem: next(),
            min_version: next(),
            max_version: next(),
            ciphers: next(),
            crl_pem: next(),
            partial_chain: next() == "1",
            system_ca: next() == "1",
            blocked: next(),
            options: next().parse().unwrap_or(0),
            sigalgs: next(),
            curves: next(),
            session_id_context: next(),
            ticket_keys: next(),
            session_timeout: next().parse().unwrap_or(0),
        }
    }
}

/// A `SecureContext`.
struct Context {
    provider: Arc<CryptoProvider>,
    versions: Vec<&'static SupportedProtocolVersion>,
    schemes: Vec<SignatureScheme>,
    keys: Vec<Arc<CertifiedKey>>,
    trust: Rc<TrustStore>,
    options: u32,
    ticketer: Arc<Tickets>,
    /// Made when the first client needs it.
    client: Option<Arc<ClientConfig>>,
}

thread_local! {
    static CONTEXTS: RefCell<Handles<Context>> = const { RefCell::new(Handles::new()) };
    static SESSIONS: RefCell<Handles<Session>> = const { RefCell::new(Handles::new()) };
    /// Sessions of clients, by the bytes the program holds for each, the oldest first.
    static RESUMABLE: RefCell<VecDeque<([u8; 32], Resumable)>> = const { RefCell::new(VecDeque::new()) };
    /// `rustls` resumes a session only with the very verifier and certificate it was made with.
    static VERIFIERS: RefCell<Vec<Arc<AnyServer>>> = const { RefCell::new(Vec::new()) };
    static CLIENT_KEYS: RefCell<Vec<Arc<ClientKeys>>> = const { RefCell::new(Vec::new()) };
}

fn protocol_versions(min: &str, max: &str, options: u32) -> Vec<&'static SupportedProtocolVersion> {
    let number = |name: &str| match name {
        "TLSv1" => 1,
        "TLSv1.1" => 2,
        "TLSv1.2" => 3,
        "TLSv1.3" => 4,
        _ => 0,
    };
    let min = number(min);
    let max = if max.is_empty() { 4 } else { number(max) };
    let mut out = Vec::new();
    if min <= 4 && max >= 4 && options & NO_TLS_1_3 == 0 {
        out.push(&rustls::version::TLS13);
    }
    // `rustls` has nothing before TLS 1.2: who allows only less gets that.
    if min <= 3 && max > 0 && options & NO_TLS_1_2 == 0 {
        out.push(&rustls::version::TLS12);
    }
    out
}

/// The groups that a list of curves names, in its order.
fn groups(curves: &str) -> Vec<NamedGroup> {
    let group = |name: &str| match name.to_ascii_lowercase().as_str() {
        "x25519" => Some(NamedGroup::X25519),
        "p-256" | "prime256v1" | "secp256r1" => Some(NamedGroup::secp256r1),
        "p-384" | "secp384r1" => Some(NamedGroup::secp384r1),
        _ => None,
    };
    curves.split(':').filter_map(group).collect()
}

/// The schemes a list of signature algorithms names, in OpenSSL's two ways of writing them.
fn schemes(sigalgs: &str) -> Vec<SignatureScheme> {
    let scheme = |name: &str| match name.to_ascii_lowercase().as_str() {
        "rsa-pss+sha256" | "pss+sha256" | "rsa_pss_rsae_sha256" => Some(SignatureScheme::RSA_PSS_SHA256),
        "rsa-pss+sha384" | "pss+sha384" | "rsa_pss_rsae_sha384" => Some(SignatureScheme::RSA_PSS_SHA384),
        "rsa-pss+sha512" | "pss+sha512" | "rsa_pss_rsae_sha512" => Some(SignatureScheme::RSA_PSS_SHA512),
        "rsa+sha256" | "rsa_pkcs1_sha256" => Some(SignatureScheme::RSA_PKCS1_SHA256),
        "rsa+sha384" | "rsa_pkcs1_sha384" => Some(SignatureScheme::RSA_PKCS1_SHA384),
        "rsa+sha512" | "rsa_pkcs1_sha512" => Some(SignatureScheme::RSA_PKCS1_SHA512),
        "ecdsa+sha256" | "ecdsa_secp256r1_sha256" => Some(SignatureScheme::ECDSA_NISTP256_SHA256),
        "ecdsa+sha384" | "ecdsa_secp384r1_sha384" => Some(SignatureScheme::ECDSA_NISTP384_SHA384),
        "ed25519" => Some(SignatureScheme::ED25519),
        _ => None,
    };
    sigalgs.split(':').filter_map(scheme).collect()
}

/// OpenSSL's name of a scheme, as `getSharedSigalgs` has it.
fn scheme_name(scheme: SignatureScheme) -> Option<&'static str> {
    Some(match scheme {
        SignatureScheme::RSA_PSS_SHA256 => "RSA-PSS+SHA256",
        SignatureScheme::RSA_PSS_SHA384 => "RSA-PSS+SHA384",
        SignatureScheme::RSA_PSS_SHA512 => "RSA-PSS+SHA512",
        SignatureScheme::RSA_PKCS1_SHA256 => "RSA+SHA256",
        SignatureScheme::RSA_PKCS1_SHA384 => "RSA+SHA384",
        SignatureScheme::RSA_PKCS1_SHA512 => "RSA+SHA512",
        SignatureScheme::ECDSA_NISTP256_SHA256 => "ECDSA+SHA256",
        SignatureScheme::ECDSA_NISTP384_SHA384 => "ECDSA+SHA384",
        SignatureScheme::ED25519 => "Ed25519",
        _ => return None,
    })
}

fn parse_certs_pem(pem: &str) -> Result<Vec<CertificateDer<'static>>, String> {
    let mut reader = BufReader::new(pem.as_bytes());
    let mut certs = Vec::new();
    for item in rustls_pemfile::certs(&mut reader) {
        match item {
            Ok(c) => certs.push(c),
            Err(e) => return Err(format!("invalid PEM certificate: {e}")),
        }
    }
    Ok(certs)
}

fn parse_key_pem(pem: &str) -> Result<PrivateKeyDer<'static>, String> {
    let mut reader = BufReader::new(pem.as_bytes());
    match rustls_pemfile::private_key(&mut reader) {
        Ok(Some(k)) => Ok(k),
        Ok(None) => Err("no private key found in PEM".to_string()),
        Err(e) => Err(format!("invalid PEM private key: {e}")),
    }
}

/// The certificates, trusted roots and revocation lists a peer is checked against.
fn trust_store(cfg: &Settings) -> Result<TrustStore, String> {
    let mut store = TrustStore {
        partial_chain: cfg.partial_chain,
        system_ca: cfg.system_ca,
        level: crate::tls_ciphers::security_level(&cfg.ciphers),
        blocked: cfg.blocked.split(',').filter(|key| !key.is_empty()).map(str::to_string).collect(),
        crls: parse_crls_pem(&cfg.crl_pem)?,
        ..TrustStore::default()
    };
    // The rest are trusted on top of them.
    if cfg.ca_pem.is_empty() || cfg.ca_pem.starts_with("vela-bundled-ca-store\n") {
        store.bundled = true;
    }
    if cfg.ca_pem != "vela-empty-ca-store" {
        store.certificates = parse_certs_pem(&cfg.ca_pem)?.into_iter().map(|cert| cert.to_vec()).collect();
    }
    Ok(store)
}

fn parse_crls_pem(pem: &str) -> Result<Vec<Vec<u8>>, String> {
    let mut reader = pem.as_bytes();
    let lists = rustls_pemfile::crls(&mut reader);
    let lists = lists.map(|list| list.map(|der| der.to_vec())).collect::<Result<Vec<Vec<u8>>, _>>().map_err(|error| error.to_string())?;
    if lists.iter().all(|der| crate::tls_verify::is_revocation_list(der)) {
        Ok(lists)
    } else {
        Err("invalid revocation list".to_string())
    }
}

/// `webpki` does not read every certificate that OpenSSL does, X.509 v1 for one: `ring` checks
/// a signature by the key of such a one, of a scheme that was offered. `error` stands otherwise.
fn verify_old_signature(
    error: TlsError,
    message: &[u8],
    cert: &CertificateDer<'_>,
    dss: &DigitallySignedStruct,
) -> Result<HandshakeSignatureValid, TlsError> {
    let offered = default_provider().signature_verification_algorithms.supported_schemes();
    let was_checked = matches!(error, TlsError::InvalidCertificate(CertificateError::BadSignature));
    if !was_checked && offered.contains(&dss.scheme) && verify_tls_handshake_sig(cert, dss.scheme, message, dss.signature()) {
        Ok(HandshakeSignatureValid::assertion())
    } else {
        Err(error)
    }
}

fn verify_signature_12(
    message: &[u8],
    cert: &CertificateDer<'_>,
    dss: &DigitallySignedStruct,
    offered: &[SignatureScheme],
) -> Result<HandshakeSignatureValid, TlsError> {
    if !offered.contains(&dss.scheme) {
        return Err(TlsError::InvalidCertificate(CertificateError::BadSignature));
    }
    let algorithms = default_provider().signature_verification_algorithms;
    rustls::crypto::verify_tls12_signature(message, cert, dss, &algorithms)
        .or_else(|error| verify_old_signature(error, message, cert, dss))
}

fn verify_signature_13(
    message: &[u8],
    cert: &CertificateDer<'_>,
    dss: &DigitallySignedStruct,
    offered: &[SignatureScheme],
) -> Result<HandshakeSignatureValid, TlsError> {
    // TLS 1.3 has no PKCS #1 v1.5.
    let is_old = matches!(
        dss.scheme,
        SignatureScheme::RSA_PKCS1_SHA256 | SignatureScheme::RSA_PKCS1_SHA384 | SignatureScheme::RSA_PKCS1_SHA512
    );
    if is_old || !offered.contains(&dss.scheme) {
        return Err(TlsError::InvalidCertificate(CertificateError::BadSignature));
    }
    let algorithms = default_provider().signature_verification_algorithms;
    rustls::crypto::verify_tls13_signature(message, cert, dss, &algorithms)
        .or_else(|error| verify_old_signature(error, message, cert, dss))
}

/// Takes a server's certificate, and checks that the server has its key. Whether the chain
/// holds is asked after the handshake ([`Session::verify_peer`]), as Node does.
#[derive(Debug)]
struct AnyServer {
    schemes: Vec<SignatureScheme>,
}

impl ServerCertVerifier for AnyServer {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        ocsp_response: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        tell_ocsp(ocsp_response);
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_signature_12(message, cert, dss, &self.schemes)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_signature_13(message, cert, dss, &self.schemes)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes.clone()
    }
}

/// As [`AnyServer`], for a client's.
#[derive(Debug)]
struct AnyClient {
    schemes: Vec<SignatureScheme>,
    /// Who may sign for a client, as told to it.
    hints: Vec<DistinguishedName>,
    mandatory: bool,
}

impl ClientCertVerifier for AnyClient {
    fn client_auth_mandatory(&self) -> bool {
        self.mandatory
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &self.hints
    }

    fn verify_client_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> Result<ClientCertVerified, TlsError> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_signature_12(message, cert, dss, &self.schemes)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_signature_13(message, cert, dss, &self.schemes)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes.clone()
    }
}

/// A key that signs only by the schemes of `sigalgs`.
#[derive(Debug)]
struct LimitedKey {
    key: Arc<dyn SigningKey>,
    schemes: Vec<SignatureScheme>,
}

impl SigningKey for LimitedKey {
    fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn Signer>> {
        let offered: Vec<_> = offered.iter().copied().filter(|scheme| self.schemes.contains(scheme)).collect();
        self.key.choose_scheme(&offered)
    }

    fn algorithm(&self) -> SignatureAlgorithm {
        self.key.algorithm()
    }
}

/// Which of a server's certificates a client can use: one of RSA and one of ECDSA, say.
#[derive(Debug)]
struct ServerKeys {
    keys: Vec<Arc<CertifiedKey>>,
    ocsp: Option<Vec<u8>>,
}

impl ResolvesServerCert for ServerKeys {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let schemes = hello.signature_schemes();
        let has = |ecdsa: bool| {
            hello.cipher_suites().iter().any(|suite| match suite {
                CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384
                | CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256
                | CipherSuite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256 => ecdsa,
                CipherSuite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384
                | CipherSuite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256
                | CipherSuite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256 => !ecdsa,
                _ => false,
            })
        };
        let only = match (has(true), has(false)) {
            (true, false) => Some(SignatureAlgorithm::ECDSA),
            (false, true) => Some(SignatureAlgorithm::RSA),
            _ => None,
        };
        let fits = |key: &&Arc<CertifiedKey>| key.key.choose_scheme(schemes).is_some();
        let of_suite = self.keys.iter().filter(|key| only.is_none_or(|only| key.key.algorithm() == only));
        let key = of_suite.clone().find(fits).or_else(|| self.keys.iter().find(fits)).or(self.keys.first())?;
        tell_local(key);
        match &self.ocsp {
            None => Some(key.clone()),
            Some(response) => {
                let mut key = CertifiedKey::clone(key);
                key.ocsp = Some(response.clone());
                Some(Arc::new(key))
            }
        }
    }
}

/// A client's certificate. As OpenSSL it gives the one it has, whoever the server asks for.
#[derive(Debug)]
struct ClientKeys {
    keys: Vec<Arc<CertifiedKey>>,
    /// What the keys may sign by.
    schemes: Vec<SignatureScheme>,
}

impl ResolvesClientCert for ClientKeys {
    fn resolve(&self, _: &[&[u8]], schemes: &[SignatureScheme]) -> Option<Arc<CertifiedKey>> {
        let key = self.keys.iter().find(|key| key.key.choose_scheme(schemes).is_some())?;
        tell_local(key);
        Some(key.clone())
    }

    fn has_certs(&self) -> bool {
        !self.keys.is_empty()
    }
}

/// Tickets sealed with what the program's 48 bytes of `ticketKeys` give: servers that have the
/// same take each other's.
struct Tickets {
    key: LessSafeKey,
    /// The name of the keys, and the `sessionIdContext`: a ticket is only of those.
    name: Vec<u8>,
    lifetime: u64,
    enabled: bool,
}

impl std::fmt::Debug for Tickets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tickets").finish_non_exhaustive()
    }
}

impl Tickets {
    fn new(keys: &[u8], context: &str, lifetime: u64, enabled: bool) -> Option<Self> {
        let (name, secret) = keys.split_at_checked(16)?;
        let secret = hkdf::Salt::new(hkdf::HKDF_SHA256, name).extract(secret);
        let key = UnboundKey::from(secret.expand(&[b"vela tls ticket"], &AES_256_GCM).ok()?);
        let name = [name, context.as_bytes()].concat();
        // OpenSSL's for TLS 1.3.
        let lifetime = if lifetime == 0 { 7200 } else { lifetime };
        Some(Self { key: LessSafeKey::new(key), name, lifetime, enabled })
    }
}

impl ProducesTickets for Tickets {
    fn enabled(&self) -> bool {
        self.enabled
    }

    fn lifetime(&self) -> u32 {
        self.lifetime.min(7 * 24 * 60 * 60) as u32
    }

    fn encrypt(&self, plain: &[u8]) -> Option<Vec<u8>> {
        let mut nonce = [0; NONCE_LEN];
        SystemRandom::new().fill(&mut nonce).ok()?;
        let mut sealed = UnixTime::now().as_secs().to_be_bytes().to_vec();
        sealed.extend_from_slice(plain);
        let nonce_value = Nonce::assume_unique_for_key(nonce);
        self.key.seal_in_place_append_tag(nonce_value, Aad::from(&self.name), &mut sealed).ok()?;
        Some([&nonce[..], &sealed].concat())
    }

    fn decrypt(&self, ticket: &[u8]) -> Option<Vec<u8>> {
        let (nonce, sealed) = ticket.split_at_checked(NONCE_LEN)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
        let mut sealed = sealed.to_vec();
        let plain = self.key.open_in_place(nonce, Aad::from(&self.name), &mut sealed).ok()?;
        let (made, plain) = plain.split_first_chunk::<8>()?;
        let age = UnixTime::now().as_secs().checked_sub(u64::from_be_bytes(*made))?;
        (age <= self.lifetime).then(|| plain.to_vec())
    }
}

/// Tickets of TLS 1.3 for a server that listens for `newSession`.
#[derive(Debug)]
struct ToldTickets(Arc<Tickets>);

impl ProducesTickets for ToldTickets {
    fn enabled(&self) -> bool {
        self.0.enabled()
    }

    fn lifetime(&self) -> u32 {
        self.0.lifetime()
    }

    fn encrypt(&self, plain: &[u8]) -> Option<Vec<u8>> {
        let sealed = self.0.encrypt(plain)?;
        let mut id = vec![0; 32];
        SystemRandom::new().fill(&mut id).ok()?;
        tell_sealed(id, plain);
        Some(sealed)
    }

    fn decrypt(&self, ticket: &[u8]) -> Option<Vec<u8>> {
        self.0.decrypt(ticket)
    }
}

fn complete_chain_from_ca(
    certs: &mut Vec<CertificateDer<'static>>,
    ca_certs: &[CertificateDer<'static>],
) {
    if certs.is_empty() || ca_certs.is_empty() {
        return;
    }
    for _ in 0..8 {
        let Some(last) = certs.last() else { break };
        if let Ok(parsed) = parse_cert_der(last.as_ref())
            && parsed.subject_raw == parsed.issuer_raw
        {
            break;
        }
        let next = ca_certs.iter().find(|cand| {
            cand.as_ref() != last.as_ref()
                && !certs.iter().any(|c| c.as_ref() == cand.as_ref())
                && crate::tls_verify::check_issued(last.as_ref(), cand.as_ref())
        });
        if let Some(issuer) = next {
            certs.push(issuer.clone());
        } else {
            break;
        }
    }
}

/// The program's certificates with their keys. One that has none is left out.
fn certified_keys(
    settings: &Settings,
    schemes: &[SignatureScheme],
    provider: &CryptoProvider,
) -> Result<Vec<Arc<CertifiedKey>>, String> {
    let trusted = if settings.cert_pem.is_empty() || settings.ca_pem == "vela-empty-ca-store" {
        Vec::new()
    } else {
        parse_certs_pem(&settings.ca_pem)?
    };
    let mut out = Vec::new();
    for (cert, key) in settings.cert_pem.split('\x1e').zip(settings.key_pem.split('\x1e')) {
        let mut chain = parse_certs_pem(cert)?;
        if chain.is_empty() || key.is_empty() {
            continue;
        }
        complete_chain_from_ca(&mut chain, &trusted);
        let key = provider.key_provider.load_private_key(parse_key_pem(key)?).map_err(|error| error.to_string())?;
        let key = if settings.sigalgs.is_empty() { key } else { Arc::new(LimitedKey { key, schemes: schemes.to_vec() }) };
        out.push(Arc::new(CertifiedKey::new(chain, key)));
    }
    Ok(out)
}

impl Context {
    fn new(settings: &Settings) -> Result<Self, String> {
        let mut provider = default_provider();
        if let Some((tls13, tls12)) = settings.ciphers.split_once('\n') {
            provider.cipher_suites = crate::tls_ciphers::choose(tls13, tls12, &provider.cipher_suites);
        }
        // `rustls` begins with P-384, which takes the longest. OpenSSL's order is this.
        let auto = settings.curves.is_empty() || settings.curves.eq_ignore_ascii_case("auto");
        let known = provider.kx_groups;
        provider.kx_groups = groups(if auto { "X25519:P-256:P-384" } else { &settings.curves })
            .into_iter()
            .filter_map(|name| known.iter().copied().find(|group| group.name() == name))
            .collect();
        let mut offered = provider.signature_verification_algorithms.supported_schemes();
        if !settings.sigalgs.is_empty() {
            let named = schemes(&settings.sigalgs);
            offered = named.into_iter().filter(|scheme| offered.contains(scheme)).collect();
        }
        let ticket_keys = crate::crypto_digest::unhex(&settings.ticket_keys);
        let tickets = settings.options & NO_TICKET == 0;
        Ok(Self {
            versions: protocol_versions(&settings.min_version, &settings.max_version, settings.options),
            keys: certified_keys(settings, &offered, &provider)?,
            trust: Rc::new(trust_store(settings)?),
            options: settings.options,
            ticketer: Arc::new(
                Tickets::new(&ticket_keys, &settings.session_id_context, settings.session_timeout, tickets)
                    .ok_or("the ticket keys are not 48 bytes")?,
            ),
            provider: Arc::new(provider),
            schemes: offered,
            client: None,
        })
    }

    fn speaks_tls13(&self) -> bool {
        self.versions.iter().any(|version| version.version == ProtocolVersion::TLSv1_3)
    }

    /// What answers `hello`. `rustls` would rather have P-384 than the group a client has a share
    /// for, so it is left only the one OpenSSL takes.
    fn provider_for(&self, hello: &Hello) -> Arc<CryptoProvider> {
        let known = &self.provider.kx_groups;
        let knows = |group: NamedGroup| known.iter().any(|one| one.name() == group);
        let Some(group) = hello.group(knows, self.speaks_tls13()) else { return self.provider.clone() };
        let mut provider = CryptoProvider::clone(&self.provider);
        provider.kx_groups.retain(|one| one.name() == group);
        Arc::new(provider)
    }

    /// Why no configuration can be made of it.
    fn unusable(&self) -> SslError {
        if self.versions.is_empty() {
            SslError::new(0xBF, "no protocols available")
        } else {
            SslError::new(0xB5, "no ciphers available")
        }
    }

    fn client_config(&mut self) -> Result<Arc<ClientConfig>, SslError> {
        if let Some(config) = &self.client {
            return Ok(config.clone());
        }
        let verifier = VERIFIERS.with_borrow_mut(|known| {
            if let Some(verifier) = known.iter().find(|verifier| verifier.schemes == self.schemes) {
                return verifier.clone();
            }
            let verifier = Arc::new(AnyServer { schemes: self.schemes.clone() });
            known.push(verifier.clone());
            verifier
        });
        // Those with the same certificates.
        let keys = CLIENT_KEYS.with_borrow_mut(|known| {
            let same = |keys: &Arc<ClientKeys>| {
                keys.schemes == self.schemes
                    && keys.keys.len() == self.keys.len()
                    && keys.keys.iter().zip(&self.keys).all(|(one, other)| one.cert == other.cert)
            };
            if let Some(keys) = known.iter().find(|keys| same(keys)) {
                return keys.clone();
            }
            let keys = Arc::new(ClientKeys { keys: self.keys.clone(), schemes: self.schemes.clone() });
            if known.len() == KEPT_CLIENT_KEYS {
                known.remove(0);
            }
            known.push(keys.clone());
            keys
        });
        let mut config = ClientConfig::builder_with_provider(self.provider.clone())
            .with_protocol_versions(&self.versions)
            .map_err(|_| self.unusable())?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_client_cert_resolver(keys);
        config.resumption = Resumption::store(Arc::new(ClientSessions));
        config.key_log = Arc::new(Keylog);
        let config = Arc::new(config);
        self.client = Some(config.clone());
        Ok(config)
    }

    /// The program may have chosen the certificates it gives, `keys`, and those it trusts for
    /// this one client.
    fn server_config(
        &self,
        keys: Vec<Arc<CertifiedKey>>,
        trust: &TrustStore,
        ask: &Asked,
        hello: &Hello,
    ) -> Result<ServerConfig, SslError> {
        let builder = ServerConfig::builder_with_provider(self.provider_for(hello))
            .with_protocol_versions(&self.versions)
            .map_err(|_| self.unusable())?;
        let builder = if ask.request_cert {
            let subject = |der: &Vec<u8>| {
                parse_cert_der(der).ok().map(|cert| DistinguishedName::from(cert.subject_raw.to_vec()))
            };
            builder.with_client_cert_verifier(Arc::new(AnyClient {
                schemes: self.schemes.clone(),
                hints: trust.certificates.iter().filter_map(subject).collect(),
                mandatory: ask.mandatory,
            }))
        } else {
            builder.with_no_client_auth()
        };
        if keys.is_empty() {
            return Err(if self.speaks_tls13() && hello.offers_tls13() {
                SslError::new(0x76, "no suitable signature algorithm")
            } else {
                SslError::new(0xC1, "no shared cipher")
            });
        }
        let mut config = builder.with_cert_resolver(Arc::new(ServerKeys {
            keys,
            ocsp: (!ask.ocsp.is_empty()).then(|| ask.ocsp.clone()),
        }));
        config.ignore_client_order = self.options & CIPHER_SERVER_PREFERENCE != 0;
        config.ticketer = if ask.keeps_sessions && self.speaks_tls13() && hello.offers_tls13() {
            Arc::new(ToldTickets(self.ticketer.clone()))
        } else {
            self.ticketer.clone()
        };
        config.session_storage = Arc::new(ServerSessions { listens: ask.keeps_sessions });
        config.alpn_protocols = protocols(&ask.alpn);
        config.key_log = Arc::new(Keylog);
        Ok(config)
    }
}

/// How a server answers one client.
struct Asked {
    request_cert: bool,
    mandatory: bool,
    keeps_sessions: bool,
    alpn: Vec<u8>,
    ocsp: Vec<u8>,
}

/// The protocols of a list as on the wire, each after its length.
fn protocols(mut wire: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    while let Some((&length, rest)) = wire.split_first() {
        let Some((name, rest)) = rest.split_at_checked(usize::from(length)) else { break };
        out.push(name.to_vec());
        wire = rest;
    }
    out
}

/// Keeps a client's session: the bytes the program has for it.
fn keep_session(session: Resumable) -> Vec<u8> {
    let mut id = [0; 32];
    if SystemRandom::new().fill(&mut id).is_err() {
        return Vec::new();
    }
    RESUMABLE.with_borrow_mut(|kept| {
        if kept.len() == KEPT_SESSIONS {
            kept.pop_front();
        }
        kept.push_back((id, session));
    });
    id.to_vec()
}

fn find_session(id: &[u8]) -> Option<Resumable> {
    RESUMABLE.with_borrow_mut(|kept| {
        let at = kept.iter().position(|(known, _)| known == id)?;
        if let Resumable::Tls12(session) = &kept[at].1 {
            return Some(Resumable::Tls12(session.clone()));
        }
        kept.remove(at).map(|(_, session)| session)
    })
}

fn load_system_root_pems() -> Vec<String> {
    let candidates = [
        "/etc/ssl/cert.pem",
        "/etc/ssl/certs/ca-certificates.crt",
        "/etc/pki/tls/certs/ca-bundle.crt",
    ];
    for path in candidates {
        if let Ok(content) = std::fs::read_to_string(path) {
            let mut certs = Vec::new();
            let mut cur = String::new();
            let mut in_cert = false;
            for line in content.lines() {
                if line.starts_with("-----BEGIN CERTIFICATE-----") {
                    in_cert = true;
                    cur.clear();
                    cur.push_str(line);
                    cur.push('\n');
                } else if in_cert {
                    cur.push_str(line);
                    cur.push('\n');
                    if line.starts_with("-----END CERTIFICATE-----") {
                        certs.push(cur.trim_end().to_string());
                        cur.clear();
                        in_cert = false;
                    }
                }
            }
            if !certs.is_empty() {
                return certs;
            }
        }
    }
    Vec::new()
}

fn with_session<R: Default>(id: f64, f: impl FnOnce(&mut Session) -> R) -> R {
    SESSIONS.with_borrow_mut(|sessions| sessions.get(id as u32).map(f)).unwrap_or_default()
}

/// The number of a new session, or 0 and why there is none: code, reason and message.
type Opened = (f64, String, String, String);

fn open_client(context: f64, name: &str, alpn: &[u8], session: &[u8]) -> Opened {
    let made: Result<Session, SslError> = CONTEXTS.with_borrow_mut(|contexts| {
        let context = contexts.get(context as u32).ok_or_else(|| SslError::new(0xC0103, "internal error"))?;
        let mut config = ClientConfig::clone(&*context.client_config()?);
        config.alpn_protocols = protocols(alpn);
        // `rustls` has no name whose last label is a number: that is not sent, rather than another.
        let server_name = ServerName::try_from(name.to_string()).ok().filter(|_| !name.is_empty());
        config.enable_sni = server_name.is_some();
        let server_name = server_name.unwrap_or(ServerName::IpAddress(std::net::Ipv4Addr::UNSPECIFIED.into()));
        let mut session = Session::client(Arc::new(config), server_name, find_session(session), context.trust.clone())?;
        // The one it would give, whether or not the server asks.
        session.local = context.keys.first().cloned();
        Ok(session)
    });
    match made {
        Ok(session) => {
            let id = SESSIONS.with_borrow_mut(|sessions| sessions.insert(session));
            (f64::from(id), String::new(), String::new(), String::new())
        }
        Err(error) => (0.0, error.code(), error.reason.clone(), error.message()),
    }
}

/// `contexts` are the server's own, the one for the client's `servername`, and the one whose
/// certificates are given.
fn proceed(id: f64, contexts: (f64, f64, f64), loaded: Vec<u8>, ask: &Asked) {
    let (own, chosen, keys) = contexts;
    CONTEXTS.with_borrow_mut(|contexts| {
        let keys = contexts.get(keys as u32).map(|context| context.keys.clone()).unwrap_or_default();
        let first = keys.first().cloned();
        let trust = contexts.get(chosen as u32).map(|context| context.trust.clone()).unwrap_or_default();
        let Some(own) = contexts.get(own as u32) else { return };
        with_session(id, |session| match own.server_config(keys, &trust, ask, &session.hello) {
            Ok(config) => {
                // What both sides know.
                session.hello.schemes.retain(|scheme| own.schemes.contains(scheme));
                session.local = first;
                let loaded = (!loaded.is_empty()).then_some(loaded);
                session.proceed(Arc::new(config), loaded, trust);
            }
            Err(error) => session.refuse(error),
        });
    });
}

/// Version, suite, its standard name, ALPN, group, and whether the session was resumed.
fn negotiated(session: &mut Session) -> Vec<String> {
    let resumed = session.is_resumed();
    let Some(connection) = session.connection() else { return Vec::new() };
    let version = match connection.protocol_version() {
        Some(ProtocolVersion::TLSv1_3) => "TLSv1.3",
        Some(ProtocolVersion::TLSv1_2) => "TLSv1.2",
        _ => "",
    };
    let suite = connection.negotiated_cipher_suite().map(|suite| suite.suite());
    let group = connection.negotiated_key_exchange_group().map(|group| format!("{:?}", group.name()));
    vec![
        version.to_string(),
        suite.and_then(crate::tls_ciphers::openssl_name).unwrap_or_default().to_string(),
        suite.map(|suite| format!("{suite:?}").replace("TLS13_", "TLS_")).unwrap_or_default(),
        connection.alpn_protocol().map(|name| String::from_utf8_lossy(name).into_owned()).unwrap_or_default(),
        group.unwrap_or_default(),
        if resumed { "1" } else { "" }.to_string(),
    ]
}

/// The first of `sent`, then the one of the others that issued it, and so on, as in Node's
/// `AddIssuerChainToObject`. A peer may send more, and in any order.
fn in_order(sent: Vec<CertificateDer<'static>>) -> Vec<CertificateDer<'static>> {
    let mut others = sent;
    if others.is_empty() {
        return others;
    }
    let mut chain = vec![others.remove(0)];
    while let Some(at) = others.iter().position(|other| crate::tls_verify::check_issued(&chain[chain.len() - 1], other)) {
        chain.push(others.remove(at));
    }
    chain
}

/// The peer's certificates in base64; `complete` adds those of the trusted that signed them.
fn peer_certificates(session: &mut Session, complete: bool) -> Vec<String> {
    let chain = session.connection().and_then(|connection| connection.peer_certificates()).unwrap_or_default();
    // Of the certificates a resumed session has only the client's own, as OpenSSL keeps no chain.
    let known = match (session.is_resumed(), session.connection()) {
        (true, Some(Connection::Client(_))) => 0,
        (true, _) => 1,
        _ => chain.len(),
    };
    let mut chain: Vec<CertificateDer<'static>> = chain.iter().take(known).map(|cert| cert.clone().into_owned()).collect();
    if complete {
        chain = in_order(chain);
        let trusted: Vec<_> = session.trust.certificates.iter().map(|der| CertificateDer::from(der.clone())).collect();
        complete_chain_from_ca(&mut chain, &trusted);
    }
    chain.iter().map(|cert| base64_encode(cert)).collect()
}

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/tls")
        // Contexts.
        .function("createContext", |_: &mut Cx, settings: Vec<String>| -> (f64, String) {
            match Context::new(&Settings::from_vec(settings)) {
                Ok(context) => (f64::from(CONTEXTS.with_borrow_mut(|contexts| contexts.insert(context))), String::new()),
                Err(message) => (0.0, message),
            }
        })
        .and_then(|module| {
            module.function("freeContext", |_: &mut Cx, id: f64| {
                CONTEXTS.with_borrow_mut(|contexts| contexts.remove(id as u32));
            })
        })
        .and_then(|module| {
            module.function("isRevocationList", |_: &mut Cx, pem: String| -> bool {
                parse_crls_pem(&pem).is_ok_and(|lists| !lists.is_empty())
            })
        })
        .and_then(|module| {
            module.function(
                "parsePfx",
                |cx: &mut Cx,
                 data: TypedArray<u8>,
                 passphrase: String|
                 -> Result<(bool, String, String, String, String, String), Throw> {
                    let bytes = cx.slice(data)?;
                    Ok(match crate::pkcs12::parse_pfx(bytes, &passphrase) {
                        Ok(p) => (true, String::new(), String::new(), p.cert_pem, p.key_pem, p.ca_pem),
                        Err(e) => (false, e.code, e.message, String::new(), String::new(), String::new()),
                    })
                },
            )
        })
        .and_then(|module| {
            module.function("rootCertificates", |_: &mut Cx| -> Vec<String> {
                static ROOTS: OnceLock<Vec<String>> = OnceLock::new();
                ROOTS.get_or_init(load_system_root_pems).clone()
            })
        })
        // Sessions.
        .and_then(|module| {
            module.function(
                "openClient",
                |cx: &mut Cx,
                 context: f64,
                 name: String,
                 alpn: TypedArray<u8>,
                 session: TypedArray<u8>|
                 -> Result<Opened, Throw> {
                    Ok(open_client(context, &name, cx.slice(alpn)?, cx.slice(session)?))
                },
            )
        })
        .and_then(|module| {
            module.function("openServer", |_: &mut Cx| -> f64 {
                let session = Session::server(Rc::new(TrustStore::default()));
                f64::from(SESSIONS.with_borrow_mut(|sessions| sessions.insert(session)))
            })
        })
        .and_then(|module| {
            module.function("hello", |_: &mut Cx, id: f64| -> (String, Typed<u8>, Typed<u8>, bool, bool) {
                with_session(id, |session| {
                    let hello = &session.hello;
                    (
                        hello.server_name.clone(),
                        Typed(hello.alpn.clone()),
                        Typed(hello.session_id.clone()),
                        hello.has_ticket,
                        hello.wants_ocsp,
                    )
                })
            })
        })
        .and_then(|module| {
            module.function(
                "proceed",
                |cx: &mut Cx,
                 id: f64,
                 contexts: (f64, f64, f64),
                 flags: f64,
                 alpn: TypedArray<u8>,
                 ocsp: TypedArray<u8>,
                 loaded: TypedArray<u8>|
                 -> Result<(), Throw> {
                    let flags = flags as u32;
                    let ask = Asked {
                        request_cert: flags & 1 != 0,
                        mandatory: flags & 2 != 0,
                        keeps_sessions: flags & 4 != 0,
                        alpn: cx.slice(alpn)?.to_vec(),
                        ocsp: cx.slice(ocsp)?.to_vec(),
                    };
                    proceed(id, contexts, cx.slice(loaded)?.to_vec(), &ask);
                    Ok(())
                },
            )
        })
        .and_then(|module| {
            module.function("feed", |cx: &mut Cx, id: f64, data: TypedArray<u8>| -> Result<(), Throw> {
                let bytes = cx.slice(data)?;
                with_session(id, |session| session.feed(bytes));
                Ok(())
            })
        })
        .and_then(|module| {
            // What the event loop read last.
            module.function("feedRead", |_: &mut Cx, id: f64| {
                crate::net::with_read(|bytes| with_session(id, |session| session.feed(bytes)));
            })
        })
        .and_then(|module| {
            // The event and whether there is output go to `told`; what a record held is the result.
            module.function("next", |cx: &mut Cx, id: f64, told: TypedArray<i32>| -> Result<Option<Typed<u8>>, Throw> {
                let (event, sends, clear) = SESSIONS.with_borrow_mut(|sessions| {
                    let Some(session) = sessions.get(id as u32) else { return (Event::None, false, None) };
                    let event = session.next();
                    let clear = (event == Event::Data).then(|| Typed(session.take_clear()));
                    (event, session.has_output(), clear)
                });
                if let [first, second, ..] = cx.slice_mut(told)? {
                    (*first, *second) = (event as i32, i32::from(sends));
                }
                Ok(clear)
            })
        })
        .and_then(|module| {
            module.function("logKeys", |_: &mut Cx, id: f64| with_session(id, |session| session.logs_keys = true))
        })
        .and_then(|module| {
            module.function("setMaxSendFragment", |_: &mut Cx, id: f64, size: f64| {
                with_session(id, |session| session.fragment = (size as usize).clamp(512, 16384));
            })
        })
        .and_then(|module| module.function("approve", |_: &mut Cx, id: f64| with_session(id, Session::approve)))
        .and_then(|module| {
            module.function("write", |cx: &mut Cx, id: f64, data: TypedArray<u8>| -> Result<bool, Throw> {
                let bytes = cx.slice(data)?;
                Ok(with_session(id, |session| session.write(bytes)))
            })
        })
        .and_then(|module| module.function("closeNotify", |_: &mut Cx, id: f64| with_session(id, Session::close)))
        .and_then(|module| {
            module.function("takeOutput", |_: &mut Cx, id: f64| -> Typed<u8> {
                Typed(with_session(id, Session::take_output))
            })
        })
        .and_then(|module| {
            module.function("takeKeylog", |_: &mut Cx, id: f64| -> Vec<String> {
                with_session(id, Session::take_keylog)
            })
        })
        .and_then(|module| {
            module.function("takeOcsp", |_: &mut Cx, id: f64| -> Typed<u8> {
                Typed(with_session(id, Session::take_ocsp))
            })
        })
        .and_then(|module| {
            // A server's id of the session, and the session. A client's is lost if not kept.
            module.function("takeTicket", |_: &mut Cx, id: f64, keep: bool| -> (Typed<u8>, Typed<u8>) {
                match with_session(id, Session::take_ticket).filter(|_| keep) {
                    Some(Ticket::Client(session)) => (Typed(Vec::new()), Typed(keep_session(session))),
                    Some(Ticket::Server(id, session)) => (Typed(id), Typed(session)),
                    None => (Typed(Vec::new()), Typed(Vec::new())),
                }
            })
        })
        .and_then(|module| {
            // Code, reason and message.
            module.function("failure", |_: &mut Cx, id: f64| -> (String, String, String) {
                with_session(id, |session| {
                    let failure = session.failure.as_ref();
                    failure.map(|error| (error.code(), error.reason.clone(), error.message())).unwrap_or_default()
                })
            })
        })
        .and_then(|module| {
            // Code and message of what is wrong with the peer's certificates; nothing if they hold.
            module.function("verifyPeer", |_: &mut Cx, id: f64| -> (String, String) {
                let verified = SESSIONS.with_borrow_mut(|sessions| {
                    let session = sessions.get(id as u32)?;
                    Some(session.verify_peer().map_err(|error| (error, session.trust.system_ca)))
                });
                match verified {
                    Some(Ok(())) => (String::new(), String::new()),
                    Some(Err((error, system_ca))) => (error.code().to_string(), error.message(system_ca)),
                    None => ("UNSPECIFIED".to_string(), "the connection is gone".to_string()),
                }
            })
        })
        .and_then(|module| {
            module.function("negotiated", |_: &mut Cx, id: f64| -> Vec<String> { with_session(id, negotiated) })
        })
        .and_then(|module| {
            module.function("peerCertificates", |_: &mut Cx, id: f64, complete: bool| -> Vec<String> {
                with_session(id, |session| peer_certificates(session, complete))
            })
        })
        .and_then(|module| {
            module.function("localCertificate", |_: &mut Cx, id: f64| -> String {
                with_session(id, |session| {
                    let leaf = session.local.as_ref().and_then(|key| key.cert.first());
                    leaf.map(|leaf| base64_encode(leaf)).unwrap_or_default()
                })
            })
        })
        .and_then(|module| {
            module.function("sharedSigalgs", |_: &mut Cx, id: f64| -> Vec<String> {
                with_session(id, |session| {
                    session.hello.schemes.iter().filter_map(|scheme| scheme_name(*scheme)).map(str::to_string).collect()
                })
            })
        })
        .and_then(|module| {
            module.function(
                "exportKeyingMaterial",
                |cx: &mut Cx,
                 id: f64,
                 length: f64,
                 label: String,
                 context: Option<TypedArray<u8>>|
                 -> Result<Typed<u8>, Throw> {
                    let context = context.map(|context| cx.slice(context)).transpose()?;
                    let exported = with_session(id, |session| {
                        let output = vec![0; length as usize];
                        session.connection()?.export_keying_material(output, label.as_bytes(), context).ok()
                    });
                    Ok(Typed(exported.unwrap_or_default()))
                },
            )
        })
        .and_then(|module| {
            module.function("closeSession", |_: &mut Cx, id: f64| {
                SESSIONS.with_borrow_mut(|sessions| sessions.remove(id as u32));
            })
        })
        .expect("vela:node/tls registers once");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_is_only_of_its_keys_and_context() {
        let keys: Vec<u8> = (0..48).collect();
        let tickets = Tickets::new(&keys, "a", 0, true).unwrap();
        let ticket = tickets.encrypt(b"state").unwrap();
        assert_eq!(tickets.decrypt(&ticket).as_deref(), Some(&b"state"[..]));
        assert_eq!(Tickets::new(&keys, "a", 5, true).unwrap().decrypt(&ticket).as_deref(), Some(&b"state"[..]));
        assert_eq!(Tickets::new(&keys, "b", 0, true).unwrap().decrypt(&ticket), None);
        let mut others = keys.clone();
        others[47] ^= 1;
        assert_eq!(Tickets::new(&others, "a", 0, true).unwrap().decrypt(&ticket), None);
        for at in 0..ticket.len() {
            let mut changed = ticket.clone();
            changed[at] ^= 1;
            assert_eq!(tickets.decrypt(&changed), None);
        }
        assert_eq!(tickets.decrypt(&ticket[..10]), None);
        assert!(Tickets::new(&keys[..10], "a", 0, true).is_none());
    }

    #[test]
    fn versions_are_those_between_and_not_struck_out() {
        let names = |min, max, options| protocol_versions(min, max, options).len();
        assert_eq!(names("TLSv1.2", "TLSv1.3", 0), 2);
        assert_eq!(names("", "", 0), 2);
        assert_eq!(names("TLSv1", "TLSv1.1", 0), 1);
        assert_eq!(names("TLSv1.3", "TLSv1.2", 0), 0);
        assert_eq!(names("TLSv1.2", "TLSv1.3", NO_TLS_1_2 | NO_TLS_1_3), 0);
        assert_eq!(protocol_versions("TLSv1.2", "TLSv1.3", NO_TLS_1_3)[0].version, ProtocolVersion::TLSv1_2);
    }
}
