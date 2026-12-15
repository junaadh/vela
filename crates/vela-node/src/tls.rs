//! Host functions for `node:tls` (`vela:node/tls`), backed by `rustls` (ring provider)
//! over non-blocking `TcpStream` with `rustix::event::poll` so concurrent reads and writes
//! never deadlock.

use crate::crypto_x509::{
    base64_encode, check_issued, json_escape, legacy_cert_json, parse_cert_der,
    verify_chain_fallback, verify_tls_handshake_sig,
};
use crate::net::{DetachedStream, family_name, take_stream, uv_errno};
use crate::{EINVAL, uv_error};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustls::client::ResolvesClientCert;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::{Accepted, Acceptor, ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::{
    AlertDescription, CipherSuite, ClientConfig, ClientConnection, Connection,
    DigitallySignedStruct, DistinguishedName, Error as TlsError, ProtocolVersion, RootCertStore,
    ServerConfig, ServerConnection, SignatureAlgorithm, SignatureScheme, SupportedProtocolVersion,
};
use std::collections::HashMap;
use std::io::{self, BufReader, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use vela_host::{Registry, Resolver};
use vela_vm::Cx;

#[allow(deprecated)]
fn default_provider() -> CryptoProvider {
    rustls::crypto::ring::default_provider()
}

fn openssl_cipher_matches(token: &str, suite: CipherSuite) -> bool {
    let up = token.trim().to_ascii_uppercase();
    if up.is_empty() {
        return false;
    }
    match suite {
        CipherSuite::TLS13_AES_256_GCM_SHA384 => up == "TLS_AES_256_GCM_SHA384",
        CipherSuite::TLS13_AES_128_GCM_SHA256 => up == "TLS_AES_128_GCM_SHA256",
        CipherSuite::TLS13_CHACHA20_POLY1305_SHA256 => up == "TLS_CHACHA20_POLY1305_SHA256",
        CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384 => {
            up == "ECDHE-ECDSA-AES256-GCM-SHA384" || up == "TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384"
        }
        CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256 => {
            up == "ECDHE-ECDSA-AES128-GCM-SHA256" || up == "TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256"
        }
        CipherSuite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256 => {
            up == "ECDHE-ECDSA-CHACHA20-POLY1305"
                || up == "TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256"
        }
        CipherSuite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384 => {
            up == "ECDHE-RSA-AES256-GCM-SHA384" || up == "TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384"
        }
        CipherSuite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256 => {
            up == "ECDHE-RSA-AES128-GCM-SHA256" || up == "TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256"
        }
        CipherSuite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256 => {
            up == "ECDHE-RSA-CHACHA20-POLY1305"
                || up == "TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256"
        }
        _ => false,
    }
}

fn provider_for_ciphers(ciphers: &str) -> CryptoProvider {
    let mut prov = default_provider();
    let trimmed = ciphers.trim();
    if trimmed.is_empty() {
        return prov;
    }
    let tokens: Vec<&str> = trimmed.split(':').filter(|s| !s.is_empty()).collect();
    let mut selected = Vec::new();
    for tok in &tokens {
        for cs in &prov.cipher_suites {
            if openssl_cipher_matches(tok, cs.suite())
                && !selected.iter().any(|existing: &rustls::SupportedCipherSuite| existing.suite() == cs.suite())
            {
                selected.push(*cs);
            }
        }
    }
    if !selected.is_empty() {
        prov.cipher_suites = selected;
    }
    prov
}

enum RawStream {
    Tcp(TcpStream),
    Unix(UnixStream),
}

impl RawStream {
    fn from_detached(d: DetachedStream) -> Self {
        match d {
            DetachedStream::Tcp(s) => Self::Tcp(s),
            DetachedStream::Unix(s) => Self::Unix(s),
        }
    }
    fn set_nonblocking(&self, nb: bool) -> io::Result<()> {
        match self {
            Self::Tcp(s) => s.set_nonblocking(nb),
            Self::Unix(s) => s.set_nonblocking(nb),
        }
    }
    fn set_nodelay(&self, nd: bool) -> io::Result<()> {
        match self {
            Self::Tcp(s) => s.set_nodelay(nd),
            Self::Unix(_) => Ok(()),
        }
    }
    fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        match self {
            Self::Tcp(s) => s.shutdown(how),
            Self::Unix(s) => s.shutdown(how),
        }
    }
    fn local_addr(&self) -> Option<SocketAddr> {
        match self {
            Self::Tcp(s) => s.local_addr().ok(),
            Self::Unix(_) => None,
        }
    }
    fn peer_addr(&self) -> Option<SocketAddr> {
        match self {
            Self::Tcp(s) => s.peer_addr().ok(),
            Self::Unix(_) => None,
        }
    }
    fn as_fd(&self) -> BorrowedFd<'_> {
        match self {
            Self::Tcp(s) => s.as_fd(),
            Self::Unix(s) => s.as_fd(),
        }
    }
    fn try_clone(&self) -> io::Result<Self> {
        match self {
            Self::Tcp(s) => s.try_clone().map(Self::Tcp),
            Self::Unix(s) => s.try_clone().map(Self::Unix),
        }
    }
}

impl Read for RawStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(s) => s.read(buf),
            Self::Unix(s) => s.read(buf),
        }
    }
}

impl Write for RawStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(s) => s.write(buf),
            Self::Unix(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Tcp(s) => s.flush(),
            Self::Unix(s) => s.flush(),
        }
    }
}

struct TlsConn {
    conn: Connection,
    stream: RawStream,
}

struct PendingAcceptor {
    accepted: Accepted,
    stream: RawStream,
}

static NEXT_TLS_ID: AtomicU32 = AtomicU32::new(1);
static TLS_SOCKETS: OnceLock<Mutex<HashMap<u32, TlsConn>>> = OnceLock::new();

/// A duplicate fd for a handshake that has taken the net socket but has no TLS id yet.
/// `abortHandshake` shuts this down so the blocked handshake and the peer both unblock.
static HANDSHAKE_ABORT: OnceLock<Mutex<HashMap<u32, DetachedStream>>> = OnceLock::new();

fn handshake_aborts() -> &'static Mutex<HashMap<u32, DetachedStream>> {
    HANDSHAKE_ABORT.get_or_init(|| Mutex::new(HashMap::new()))
}

fn arm_handshake_abort(id: u32, stream: &DetachedStream) {
    let cloned = match stream {
        DetachedStream::Tcp(s) => s.try_clone().ok().map(DetachedStream::Tcp),
        DetachedStream::Unix(s) => s.try_clone().ok().map(DetachedStream::Unix),
    };
    if let Some(cloned) = cloned
        && let Ok(mut map) = handshake_aborts().lock()
    {
        map.insert(id, cloned);
    }
}

fn disarm_handshake_abort(id: u32) {
    if let Ok(mut map) = handshake_aborts().lock() {
        map.remove(&id);
    }
}

fn abort_handshake(id: u32) {
    let stream = handshake_aborts().lock().ok().and_then(|mut map| map.remove(&id));
    if let Some(stream) = stream {
        match stream {
            DetachedStream::Tcp(s) => {
                let _ = s.shutdown(Shutdown::Both);
            }
            DetachedStream::Unix(s) => {
                let _ = s.shutdown(Shutdown::Both);
            }
        }
    }
}
static NEXT_ACCEPTOR_ID: AtomicU32 = AtomicU32::new(1);
static TLS_ACCEPTORS: OnceLock<Mutex<HashMap<u32, PendingAcceptor>>> = OnceLock::new();

fn tls_sockets() -> &'static Mutex<HashMap<u32, TlsConn>> {
    TLS_SOCKETS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn tls_acceptors() -> &'static Mutex<HashMap<u32, PendingAcceptor>> {
    TLS_ACCEPTORS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// `(errno, errCode, errMsg, tlsId, metaJson)`
type TlsOpenResult = (f64, String, String, f64, String);

fn err_open(errno: f64, code: &str, msg: &str) -> TlsOpenResult {
    (errno, code.to_string(), msg.to_string(), 0.0, String::new())
}

struct TlsCfg {
    servername: String,
    ca_pem: String,
    cert_pem: String,
    key_pem: String,
    alpn: Vec<Vec<u8>>,
    reject_unauthorized: bool,
    request_cert: bool,
    min_version: String,
    max_version: String,
    unix_path: String,
    ciphers: String,
}

impl TlsCfg {
    fn from_vec(v: Vec<String>) -> Self {
        let get = |i: usize| v.get(i).cloned().unwrap_or_default();
        let alpn_str = get(4);
        let alpn = alpn_str
            .split('\n')
            .filter(|s| !s.is_empty())
            .map(|s| s.as_bytes().to_vec())
            .collect();
        Self {
            servername: get(0),
            ca_pem: get(1),
            cert_pem: get(2),
            key_pem: get(3),
            alpn,
            reject_unauthorized: get(5) != "0",
            request_cert: get(6) == "1",
            min_version: get(7),
            max_version: get(8),
            unix_path: get(9),
            ciphers: get(10),
        }
    }
}

fn protocol_versions(min_v: &str, max_v: &str) -> Vec<&'static SupportedProtocolVersion> {
    let parse_ver = |s: &str| -> Option<u16> {
        match s {
            "TLSv1" | "TLSv1.0" => Some(0x0301),
            "TLSv1.1" => Some(0x0302),
            "TLSv1.2" => Some(0x0303),
            "TLSv1.3" => Some(0x0304),
            _ => None,
        }
    };
    let min_num = parse_ver(min_v).unwrap_or(0x0303);
    let max_num = parse_ver(max_v).unwrap_or(0x0304);
    let mut out = Vec::new();
    if min_num <= 0x0304 && max_num >= 0x0304 {
        out.push(&rustls::version::TLS13);
    }
    if min_num <= 0x0303 && max_num >= 0x0303 {
        out.push(&rustls::version::TLS12);
    }
    if out.is_empty() {
        out.push(&rustls::version::TLS13);
        out.push(&rustls::version::TLS12);
    }
    out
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

fn build_root_store(ca_pem: &str) -> Result<(RootCertStore, Vec<Vec<u8>>), String> {
    let mut roots = RootCertStore::empty();
    let mut raw_ders = Vec::new();
    if ca_pem.is_empty() {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    } else {
        let certs = parse_certs_pem(ca_pem)?;
        for cert in certs {
            raw_ders.push(cert.as_ref().to_vec());
            let _ = roots.add(cert);
        }
    }
    Ok((roots, raw_ders))
}

fn format_tls_err(err: &TlsError) -> String {
    match err {
        TlsError::General(msg) => msg.clone(),
        other => other.to_string(),
    }
}

fn map_tls_error_code(err: &TlsError) -> &'static str {
    match err {
        TlsError::InvalidCertificate(cert_err) => {
            let s = format!("{cert_err:?}");
            if s.contains("Expired") {
                "CERT_HAS_EXPIRED"
            } else if s.contains("NotValidYet") {
                "CERT_NOT_YET_VALID"
            } else if s.contains("NotValidForName") {
                "ERR_TLS_CERT_ALTNAME_INVALID"
            } else if s.contains("UnknownIssuer") {
                "UNABLE_TO_VERIFY_LEAF_SIGNATURE"
            } else if s.contains("SelfSigned") {
                "DEPTH_ZERO_SELF_SIGNED_CERT"
            } else {
                "ERR_TLS_CERT_VALIDATION_FAILED"
            }
        }
        TlsError::AlertReceived(AlertDescription::HandshakeFailure) => {
            "ERR_SSL_SSLV3_ALERT_HANDSHAKE_FAILURE"
        }
        TlsError::AlertReceived(AlertDescription::CertificateRequired) => {
            "ERR_SSL_TLSV13_ALERT_CERTIFICATE_REQUIRED"
        }
        TlsError::AlertReceived(AlertDescription::UnknownCA) => "ERR_SSL_TLSV1_ALERT_UNKNOWN_CA",
        TlsError::AlertReceived(AlertDescription::NoApplicationProtocol) => {
            "ERR_SSL_TLSV1_ALERT_NO_APPLICATION_PROTOCOL"
        }
        TlsError::AlertReceived(AlertDescription::ProtocolVersion) => {
            "ERR_SSL_TLSV1_ALERT_PROTOCOL_VERSION"
        }
        TlsError::AlertReceived(AlertDescription::RecordOverflow) => {
            "ERR_SSL_TLSV1_ALERT_RECORD_OVERFLOW"
        }
        TlsError::AlertReceived(AlertDescription::UnexpectedMessage) => {
            "ERR_SSL_TLS_ALERT_UNEXPECTED_MESSAGE"
        }
        TlsError::AlertReceived(_) => "ERR_SSL_TLSV1_ALERT",
        TlsError::InappropriateHandshakeMessage { .. } | TlsError::InappropriateMessage { .. } => {
            "ERR_SSL_WRONG_VERSION_NUMBER"
        }
        _ => "ERR_TLS_HANDSHAKE_FAILED",
    }
}

fn map_cert_error_code(err: &TlsError, end_entity_der: &[u8]) -> &'static str {
    let base = map_tls_error_code(err);
    if matches!(
        base,
        "UNABLE_TO_VERIFY_LEAF_SIGNATURE" | "ERR_TLS_CERT_VALIDATION_FAILED"
    ) && let Ok(c) = parse_cert_der(end_entity_der)
        && c.subject_raw == c.issuer_raw
    {
        return "DEPTH_ZERO_SELF_SIGNED_CERT";
    }
    base
}

fn match_cn_hostname(hostname: &str, pattern: &str) -> bool {
    let host = hostname.to_ascii_lowercase();
    let pat = pattern.to_ascii_lowercase();
    if host == pat {
        return true;
    }
    if let Some(rest) = pat.strip_prefix("*.")
        && let Some(dot) = host.find('.')
    {
        return &host[dot + 1..] == rest;
    }
    false
}

fn cert_matches_cn_without_san(der: &[u8], server_name: &ServerName<'_>) -> bool {
    let target = match server_name {
        ServerName::DnsName(d) => d.as_ref().to_string(),
        ServerName::IpAddress(ip) => std::net::IpAddr::from(*ip).to_string(),
        _ => return false,
    };
    let Ok((_, cert)) = x509_parser::parse_x509_certificate(der) else {
        return false;
    };
    if let Ok(Some(san)) = cert.subject_alternative_name()
        && !san.value.general_names.is_empty()
    {
        return false;
    }
    for cn in cert.subject().iter_common_name() {
        if let Ok(cn_str) = cn.as_str()
            && match_cn_hostname(&target, cn_str)
        {
            return true;
        }
    }
    false
}

fn server_name_to_string(server_name: &ServerName<'_>) -> String {
    match server_name {
        ServerName::DnsName(d) => d.as_ref().to_string(),
        ServerName::IpAddress(ip) => std::net::IpAddr::from(*ip).to_string(),
        _ => String::new(),
    }
}

#[derive(Debug)]
struct TrackingServerVerifier {
    inner: Option<Arc<dyn ServerCertVerifier>>,
    ca_ders: Vec<Vec<u8>>,
    reject_unauthorized: bool,
    auth_error: Mutex<Option<String>>,
}

impl ServerCertVerifier for TrackingServerVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        if let Some(inner) = &self.inner {
            match inner.verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
            {
                Ok(v) => {
                    if let Ok(mut g) = self.auth_error.lock() {
                        *g = None;
                    }
                    return Ok(v);
                }
                Err(e) => {
                    let is_name_err = matches!(
                        &e,
                        TlsError::InvalidCertificate(
                            rustls::CertificateError::NotValidForName
                                | rustls::CertificateError::NotValidForNameContext { .. }
                        )
                    );
                    if is_name_err {
                        // Chain & dates passed webpki; hostname validation is delegated to Node's
                        // JS `options.checkServerIdentity(servername, peerCert)`.
                        let _ = cert_matches_cn_without_san(end_entity.as_ref(), server_name);
                        if let Ok(mut g) = self.auth_error.lock() {
                            *g = None;
                        }
                        return Ok(ServerCertVerified::assertion());
                    }

                    // Fallback verifier handles X.509 v1 certs & CAs (e.g. Node test fixtures agent2/agent3/ca2).
                    if !self.ca_ders.is_empty() {
                        let inter_vecs: Vec<Vec<u8>> =
                            intermediates.iter().map(|c| c.as_ref().to_vec()).collect();
                        let _ = server_name_to_string(server_name);
                        match verify_chain_fallback(
                            end_entity.as_ref(),
                            &inter_vecs,
                            &self.ca_ders,
                            now.as_secs() as i64,
                            None,
                        ) {
                            Ok(()) => {
                                if let Ok(mut g) = self.auth_error.lock() {
                                    *g = None;
                                }
                                return Ok(ServerCertVerified::assertion());
                            }
                            Err(fallback_code) => {
                                if let Ok(mut g) = self.auth_error.lock() {
                                    *g = Some(fallback_code.to_string());
                                }
                                if self.reject_unauthorized {
                                    return Err(e);
                                }
                                return Ok(ServerCertVerified::assertion());
                            }
                        }
                    }

                    let code = map_cert_error_code(&e, end_entity.as_ref()).to_string();
                    if let Ok(mut g) = self.auth_error.lock() {
                        *g = Some(code);
                    }
                    if self.reject_unauthorized {
                        return Err(e);
                    }
                    return Ok(ServerCertVerified::assertion());
                }
            }
        }
        // No webpki root store built (e.g., all provided CAs were X.509 v1 and rejected by RootCertStore::add).
        if !self.ca_ders.is_empty() {
            let inter_vecs: Vec<Vec<u8>> =
                intermediates.iter().map(|c| c.as_ref().to_vec()).collect();
            match verify_chain_fallback(
                end_entity.as_ref(),
                &inter_vecs,
                &self.ca_ders,
                now.as_secs() as i64,
                None,
            ) {
                Ok(()) => {
                    if let Ok(mut g) = self.auth_error.lock() {
                        *g = None;
                    }
                    return Ok(ServerCertVerified::assertion());
                }
                Err(code) => {
                    if let Ok(mut g) = self.auth_error.lock() {
                        *g = Some(code.to_string());
                    }
                    if self.reject_unauthorized {
                        return Err(TlsError::InvalidCertificate(
                            rustls::CertificateError::UnknownIssuer,
                        ));
                    }
                    return Ok(ServerCertVerified::assertion());
                }
            }
        }
        if let Ok(mut g) = self.auth_error.lock() {
            *g = Some("UNABLE_TO_VERIFY_LEAF_SIGNATURE".to_string());
        }
        if self.reject_unauthorized {
            Err(TlsError::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer,
            ))
        } else {
            Ok(ServerCertVerified::assertion())
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        match rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &default_provider().signature_verification_algorithms,
        ) {
            Ok(v) => Ok(v),
            Err(e) => {
                if verify_tls_handshake_sig(cert.as_ref(), dss.scheme, message, dss.signature()) {
                    Ok(HandshakeSignatureValid::assertion())
                } else {
                    Err(e)
                }
            }
        }
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        match rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &default_provider().signature_verification_algorithms,
        ) {
            Ok(v) => Ok(v),
            Err(e) => {
                if verify_tls_handshake_sig(cert.as_ref(), dss.scheme, message, dss.signature()) {
                    Ok(HandshakeSignatureValid::assertion())
                } else {
                    Err(e)
                }
            }
        }
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[derive(Debug)]
struct TrackingClientVerifier {
    inner: Option<Arc<dyn ClientCertVerifier>>,
    ca_ders: Vec<Vec<u8>>,
    reject_unauthorized: bool,
    auth_error: Mutex<Option<String>>,
}

impl ClientCertVerifier for TrackingClientVerifier {
    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        self.reject_unauthorized
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        match &self.inner {
            Some(inner) => inner.root_hint_subjects(),
            None => &[],
        }
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        now: UnixTime,
    ) -> Result<ClientCertVerified, TlsError> {
        if let Some(inner) = &self.inner {
            match inner.verify_client_cert(end_entity, intermediates, now) {
                Ok(v) => {
                    if let Ok(mut g) = self.auth_error.lock() {
                        *g = None;
                    }
                    return Ok(v);
                }
                Err(e) => {
                    if !self.ca_ders.is_empty() {
                        let inter_vecs: Vec<Vec<u8>> =
                            intermediates.iter().map(|c| c.as_ref().to_vec()).collect();
                        match verify_chain_fallback(
                            end_entity.as_ref(),
                            &inter_vecs,
                            &self.ca_ders,
                            now.as_secs() as i64,
                            None,
                        ) {
                            Ok(()) => {
                                if let Ok(mut g) = self.auth_error.lock() {
                                    *g = None;
                                }
                                return Ok(ClientCertVerified::assertion());
                            }
                            Err(fallback_code) => {
                                if let Ok(mut g) = self.auth_error.lock() {
                                    *g = Some(fallback_code.to_string());
                                }
                                if self.reject_unauthorized {
                                    return Err(e);
                                }
                                return Ok(ClientCertVerified::assertion());
                            }
                        }
                    }
                    let code = map_cert_error_code(&e, end_entity.as_ref()).to_string();
                    if let Ok(mut g) = self.auth_error.lock() {
                        *g = Some(code);
                    }
                    if self.reject_unauthorized {
                        return Err(e);
                    }
                    return Ok(ClientCertVerified::assertion());
                }
            }
        }
        if !self.ca_ders.is_empty() {
            let inter_vecs: Vec<Vec<u8>> =
                intermediates.iter().map(|c| c.as_ref().to_vec()).collect();
            match verify_chain_fallback(
                end_entity.as_ref(),
                &inter_vecs,
                &self.ca_ders,
                now.as_secs() as i64,
                None,
            ) {
                Ok(()) => {
                    if let Ok(mut g) = self.auth_error.lock() {
                        *g = None;
                    }
                    return Ok(ClientCertVerified::assertion());
                }
                Err(code) => {
                    if let Ok(mut g) = self.auth_error.lock() {
                        *g = Some(code.to_string());
                    }
                    if self.reject_unauthorized {
                        return Err(TlsError::InvalidCertificate(
                            rustls::CertificateError::UnknownIssuer,
                        ));
                    }
                    return Ok(ClientCertVerified::assertion());
                }
            }
        }
        if let Ok(mut g) = self.auth_error.lock() {
            *g = Some("UNABLE_TO_VERIFY_LEAF_SIGNATURE".to_string());
        }
        if self.reject_unauthorized {
            Err(TlsError::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer,
            ))
        } else {
            Ok(ClientCertVerified::assertion())
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        match rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &default_provider().signature_verification_algorithms,
        ) {
            Ok(v) => Ok(v),
            Err(e) => {
                if verify_tls_handshake_sig(cert.as_ref(), dss.scheme, message, dss.signature()) {
                    Ok(HandshakeSignatureValid::assertion())
                } else {
                    Err(e)
                }
            }
        }
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        match rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &default_provider().signature_verification_algorithms,
        ) {
            Ok(v) => Ok(v),
            Err(e) => {
                if verify_tls_handshake_sig(cert.as_ref(), dss.scheme, message, dss.signature()) {
                    Ok(HandshakeSignatureValid::assertion())
                } else {
                    Err(e)
                }
            }
        }
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

// ---------------------------------------------------------------------------
// Multi-certificate resolver (supports RSA + ECDSA certs on the same server, e.g. multi-PFX)
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct MultiCertResolver {
    certs: Vec<Arc<CertifiedKey>>,
    selected_leaf: Mutex<Option<Vec<u8>>>,
}

fn cipher_suite_prefers_ecdsa(suites: &[CipherSuite]) -> (bool, bool) {
    let mut has_ecdsa = false;
    let mut has_rsa = false;
    for &cs in suites {
        match cs {
            CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384
            | CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256
            | CipherSuite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256 => has_ecdsa = true,
            CipherSuite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384
            | CipherSuite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256
            | CipherSuite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256 => has_rsa = true,
            _ => {}
        }
    }
    (has_ecdsa, has_rsa)
}

impl ResolvesServerCert for MultiCertResolver {
    fn resolve(&self, client_hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let schemes = client_hello.signature_schemes();
        let (has_ecdsa, has_rsa) = cipher_suite_prefers_ecdsa(client_hello.cipher_suites());
        let preferred_alg = if has_ecdsa && !has_rsa {
            Some(SignatureAlgorithm::ECDSA)
        } else if has_rsa && !has_ecdsa {
            Some(SignatureAlgorithm::RSA)
        } else {
            None
        };

        let mut chosen = None;
        if let Some(pref) = preferred_alg {
            for ck in &self.certs {
                if ck.key.algorithm() == pref && ck.key.choose_scheme(schemes).is_some() {
                    chosen = Some(ck.clone());
                    break;
                }
            }
        }
        if chosen.is_none() {
            for ck in &self.certs {
                if ck.key.choose_scheme(schemes).is_some() {
                    chosen = Some(ck.clone());
                    break;
                }
            }
        }
        if chosen.is_none() {
            chosen = self.certs.first().cloned();
        }
        if let Some(ref ck) = chosen
            && let Some(leaf) = ck.cert.first()
            && let Ok(mut g) = self.selected_leaf.lock()
        {
            *g = Some(leaf.as_ref().to_vec());
        }
        chosen
    }
}

#[derive(Debug)]
struct SingleClientCertResolver {
    key: Arc<CertifiedKey>,
}

impl ResolvesClientCert for SingleClientCertResolver {
    fn resolve(
        &self,
        _root_hint_subjects: &[&[u8]],
        sigschemes: &[SignatureScheme],
    ) -> Option<Arc<CertifiedKey>> {
        if self.key.key.choose_scheme(sigschemes).is_some() {
            Some(self.key.clone())
        } else {
            Some(self.key.clone())
        }
    }

    fn has_certs(&self) -> bool {
        true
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
                && check_issued(last.as_ref(), cand.as_ref())
        });
        if let Some(issuer) = next {
            certs.push(issuer.clone());
        } else {
            break;
        }
    }
}

fn build_certified_keys(
    cert_pem: &str,
    key_pem: &str,
    ca_pem: &str,
    provider: &CryptoProvider,
) -> Result<Vec<Arc<CertifiedKey>>, (String, String)> {
    let cert_parts: Vec<&str> = cert_pem.split('\x1e').filter(|s| !s.trim().is_empty()).collect();
    let key_parts: Vec<&str> = key_pem.split('\x1e').filter(|s| !s.trim().is_empty()).collect();
    if cert_parts.is_empty() || key_parts.is_empty() {
        return Err((
            "ERR_SSL_NO_CERTIFICATE_SET".to_string(),
            "no suitable signature algorithm / NO_CERTIFICATE_SET".to_string(),
        ));
    }
    let ca_certs = if ca_pem.is_empty() {
        Vec::new()
    } else {
        parse_certs_pem(ca_pem).unwrap_or_default()
    };
    let mut out = Vec::new();
    for (i, cp) in cert_parts.iter().enumerate() {
        let kp = key_parts.get(i).or_else(|| key_parts.first()).unwrap();
        let mut certs = parse_certs_pem(cp).map_err(|e| ("ERR_TLS_INVALID_CERT".to_string(), e))?;
        if certs.is_empty() {
            continue;
        }
        complete_chain_from_ca(&mut certs, &ca_certs);
        let key = parse_key_pem(kp).map_err(|e| ("ERR_TLS_INVALID_KEY".to_string(), e))?;
        let signing_key = provider
            .key_provider
            .load_private_key(key)
            .map_err(|e| ("ERR_TLS_INVALID_KEY".to_string(), e.to_string()))?;
        out.push(Arc::new(CertifiedKey::new(certs, signing_key)));
    }
    if out.is_empty() {
        return Err((
            "ERR_SSL_NO_CERTIFICATE_SET".to_string(),
            "no suitable signature algorithm / NO_CERTIFICATE_SET".to_string(),
        ));
    }
    Ok(out)
}

fn protocol_name(ver: Option<ProtocolVersion>) -> &'static str {
    match ver {
        Some(ProtocolVersion::TLSv1_3) => "TLSv1.3",
        Some(ProtocolVersion::TLSv1_2) => "TLSv1.2",
        Some(ProtocolVersion::TLSv1_1) => "TLSv1.1",
        Some(ProtocolVersion::TLSv1_0) => "TLSv1",
        _ => "",
    }
}

fn openssl_cipher_name(suite: CipherSuite) -> String {
    match suite {
        CipherSuite::TLS13_AES_256_GCM_SHA384 => "TLS_AES_256_GCM_SHA384".to_string(),
        CipherSuite::TLS13_AES_128_GCM_SHA256 => "TLS_AES_128_GCM_SHA256".to_string(),
        CipherSuite::TLS13_CHACHA20_POLY1305_SHA256 => "TLS_CHACHA20_POLY1305_SHA256".to_string(),
        CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384 => {
            "ECDHE-ECDSA-AES256-GCM-SHA384".to_string()
        }
        CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256 => {
            "ECDHE-ECDSA-AES128-GCM-SHA256".to_string()
        }
        CipherSuite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256 => {
            "ECDHE-ECDSA-CHACHA20-POLY1305".to_string()
        }
        CipherSuite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384 => {
            "ECDHE-RSA-AES256-GCM-SHA384".to_string()
        }
        CipherSuite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256 => {
            "ECDHE-RSA-AES128-GCM-SHA256".to_string()
        }
        CipherSuite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256 => {
            "ECDHE-RSA-CHACHA20-POLY1305".to_string()
        }
        other => format!("{other:?}"),
    }
}

fn build_meta_json(
    conn: &Connection,
    stream: &RawStream,
    authorized: bool,
    auth_error: Option<&str>,
    local_cert_der: Option<&[u8]>,
    ca_ders: &[Vec<u8>],
) -> String {
    let proto = protocol_name(conn.protocol_version());
    let cipher = conn
        .negotiated_cipher_suite()
        .map(|cs| openssl_cipher_name(cs.suite()))
        .unwrap_or_default();
    let standard_cipher = conn
        .negotiated_cipher_suite()
        .map(|cs| format!("{:?}", cs.suite()))
        .unwrap_or_default();
    let alpn = conn
        .alpn_protocol()
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default();
    let servername = match conn {
        Connection::Server(sc) => sc.server_name().unwrap_or("").to_string(),
        Connection::Client(_) => String::new(),
    };
    let (la, lf, lp) = match stream.local_addr() {
        Some(a) => (a.ip().to_string(), family_name(&a), a.port()),
        None => (String::new(), String::new(), 0),
    };
    let (pa, pf, pp) = match stream.peer_addr() {
        Some(a) => (a.ip().to_string(), family_name(&a), a.port()),
        None => (String::new(), String::new(), 0),
    };
    let peer_chain = conn.peer_certificates().unwrap_or(&[]);
    let peer_cert = peer_chain
        .first()
        .and_then(|c| legacy_cert_json(c.as_ref()).ok())
        .unwrap_or_else(|| "null".to_string());
    let mut peer_chain_ders: Vec<Vec<u8>> = peer_chain.iter().map(|c| c.as_ref().to_vec()).collect();
    if !peer_chain_ders.is_empty() && !ca_ders.is_empty() {
        for _ in 0..8 {
            let last = peer_chain_ders.last().unwrap().clone();
            if let Ok(parsed) = parse_cert_der(&last)
                && parsed.subject_raw == parsed.issuer_raw
            {
                break;
            }
            let next = ca_ders.iter().find(|cand| {
                cand.as_slice() != last.as_slice()
                    && !peer_chain_ders.iter().any(|c| c.as_slice() == cand.as_slice())
                    && check_issued(&last, cand)
            });
            if let Some(issuer) = next {
                peer_chain_ders.push(issuer.clone());
            } else {
                break;
            }
        }
    }
    let peer_chain_b64: Vec<String> = peer_chain_ders
        .iter()
        .map(|c| json_escape(&base64_encode(c)))
        .collect();
    let local_cert = local_cert_der
        .and_then(|d| legacy_cert_json(d).ok())
        .unwrap_or_else(|| "null".to_string());
    let local_cert_b64 = local_cert_der
        .map(|d| json_escape(&base64_encode(d)))
        .unwrap_or_else(|| "null".to_string());
    let auth_err_json = match auth_error {
        Some(e) => json_escape(e),
        None => "null".to_string(),
    };
    format!(
        concat!(
            "{{",
            "\"authorized\":{},",
            "\"authorizationError\":{},",
            "\"protocol\":{},",
            "\"cipherName\":{},",
            "\"standardCipherName\":{},",
            "\"alpnProtocol\":{},",
            "\"servername\":{},",
            "\"localAddress\":{},",
            "\"localFamily\":{},",
            "\"localPort\":{},",
            "\"remoteAddress\":{},",
            "\"remoteFamily\":{},",
            "\"remotePort\":{},",
            "\"peerCertificate\":{},",
            "\"peerCertificatesBase64\":[{}],",
            "\"localCertificate\":{},",
            "\"localCertificateBase64\":{}",
            "}}"
        ),
        authorized,
        auth_err_json,
        json_escape(proto),
        json_escape(&cipher),
        json_escape(&standard_cipher),
        json_escape(&alpn),
        json_escape(&servername),
        json_escape(&la),
        json_escape(&lf),
        lp,
        json_escape(&pa),
        json_escape(&pf),
        pp,
        peer_cert,
        peer_chain_b64.join(","),
        local_cert,
        local_cert_b64,
    )
}

fn complete_handshake(conn: &mut Connection, stream: &mut RawStream) -> Result<(), TlsError> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    while conn.is_handshaking() {
        while conn.wants_write() {
            conn.write_tls(stream)
                .map_err(|e| TlsError::General(e.to_string()))?;
        }
        stream
            .flush()
            .map_err(|e| TlsError::General(e.to_string()))?;
        if !conn.is_handshaking() {
            break;
        }
        if conn.wants_read() {
            let n = conn
                .read_tls(stream)
                .map_err(|e| TlsError::General(e.to_string()))?;
            if n == 0 {
                return Err(TlsError::General(
                    "Client network socket disconnected before secure TLS connection was established"
                        .to_string(),
                ));
            }
            let io_state = conn.process_new_packets()?;
            if io_state.tls_bytes_to_write() > 0 {
                while conn.wants_write() {
                    conn.write_tls(stream)
                        .map_err(|e| TlsError::General(e.to_string()))?;
                }
                stream
                    .flush()
                    .map_err(|e| TlsError::General(e.to_string()))?;
            }
        }
    }
    while conn.wants_write() {
        conn.write_tls(stream)
            .map_err(|e| TlsError::General(e.to_string()))?;
    }
    let _ = stream.flush();
    let _ = stream.set_nonblocking(true);
    Ok(())
}

fn insert_tls_conn(conn: Connection, stream: RawStream) -> u32 {
    let id = NEXT_TLS_ID.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut map) = tls_sockets().lock() {
        map.insert(id, TlsConn { conn, stream });
    }
    id
}

fn do_client_handshake(mut stream: RawStream, host_fallback: &str, cfg: TlsCfg) -> TlsOpenResult {
    let provider = Arc::new(provider_for_ciphers(&cfg.ciphers));
    let (roots, ca_ders) = match build_root_store(&cfg.ca_pem) {
        Ok(r) => r,
        Err(e) => return err_open(0.0, "ERR_TLS_INVALID_CA", &e),
    };
    let inner_verifier: Option<Arc<dyn ServerCertVerifier>> = if roots.is_empty() {
        None
    } else {
        rustls::client::WebPkiServerVerifier::builder_with_provider(
            Arc::new(roots),
            provider.clone(),
        )
        .build()
        .ok()
        .map(|v| v as Arc<dyn ServerCertVerifier>)
    };
    let verifier = Arc::new(TrackingServerVerifier {
        inner: inner_verifier,
        ca_ders: ca_ders.clone(),
        reject_unauthorized: cfg.reject_unauthorized,
        auth_error: Mutex::new(None),
    });
    let versions = protocol_versions(&cfg.min_version, &cfg.max_version);
    let builder = match ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&versions)
    {
        Ok(b) => b.dangerous().with_custom_certificate_verifier(verifier.clone()),
        Err(e) => return err_open(0.0, "ERR_TLS_INVALID_PROTOCOL_VERSION", &e.to_string()),
    };
    let mut local_cert_der: Option<Vec<u8>> = None;
    let first_cert = cfg.cert_pem.split('\x1e').next().unwrap_or("");
    let first_key = cfg.key_pem.split('\x1e').next().unwrap_or("");
    let mut client_cfg = if !first_cert.is_empty() && !first_key.is_empty() {
        let mut certs = match parse_certs_pem(first_cert) {
            Ok(c) => c,
            Err(e) => return err_open(0.0, "ERR_TLS_INVALID_CERT", &e),
        };
        if !cfg.ca_pem.is_empty() {
            let ca_certs = parse_certs_pem(&cfg.ca_pem).unwrap_or_default();
            complete_chain_from_ca(&mut certs, &ca_certs);
        }
        local_cert_der = certs.first().map(|c| c.as_ref().to_vec());
        let key = match parse_key_pem(first_key) {
            Ok(k) => k,
            Err(e) => return err_open(0.0, "ERR_TLS_INVALID_KEY", &e),
        };
        let signing_key = match provider.key_provider.load_private_key(key) {
            Ok(k) => k,
            Err(e) => return err_open(0.0, "ERR_TLS_INVALID_KEY", &e.to_string()),
        };
        let ck = Arc::new(CertifiedKey::new(certs, signing_key));
        builder.with_client_cert_resolver(Arc::new(SingleClientCertResolver { key: ck }))
    } else {
        builder.with_no_client_auth()
    };
    if !cfg.alpn.is_empty() {
        client_cfg.alpn_protocols = cfg.alpn;
    }

    let send_sni = !cfg.servername.is_empty() && cfg.servername.parse::<IpAddr>().is_err();
    let sni_str = if !cfg.servername.is_empty() {
        cfg.servername
    } else if !host_fallback.is_empty() {
        host_fallback.to_string()
    } else {
        "localhost".to_string()
    };
    let server_name = match ServerName::try_from(sni_str.clone()) {
        Ok(sn) => sn,
        Err(_) => ServerName::try_from("localhost".to_string()).expect("valid localhost SNI"),
    };
    if !send_sni {
        client_cfg.enable_sni = false;
    }
    let client_conn = match ClientConnection::new(Arc::new(client_cfg), server_name) {
        Ok(c) => c,
        Err(e) => return err_open(0.0, "ERR_TLS_HANDSHAKE_FAILED", &format_tls_err(&e)),
    };
    let mut conn = Connection::Client(client_conn);
    if let Err(e) = complete_handshake(&mut conn, &mut stream) {
        let code = map_tls_error_code(&e);
        return err_open(0.0, code, &format_tls_err(&e));
    }
    let err_opt = verifier.auth_error.lock().ok().and_then(|g| g.clone());
    let authorized = err_opt.is_none();
    let meta = build_meta_json(
        &conn,
        &stream,
        authorized,
        err_opt.as_deref(),
        local_cert_der.as_deref(),
        &ca_ders,
    );
    let id = insert_tls_conn(conn, stream);
    (0.0, String::new(), String::new(), f64::from(id), meta)
}

fn build_server_config(
    cfg: &TlsCfg,
) -> Result<
    (
        ServerConfig,
        Option<Arc<TrackingClientVerifier>>,
        Arc<MultiCertResolver>,
        Vec<Vec<u8>>,
    ),
    (String, String),
> {
    let provider = Arc::new(provider_for_ciphers(&cfg.ciphers));
    let certified_keys = build_certified_keys(&cfg.cert_pem, &cfg.key_pem, &cfg.ca_pem, &provider)?;
    let initial_leaf = certified_keys
        .first()
        .and_then(|ck| ck.cert.first())
        .map(|c| c.as_ref().to_vec());
    let versions = protocol_versions(&cfg.min_version, &cfg.max_version);
    let builder = ServerConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&versions)
        .map_err(|e| ("ERR_TLS_INVALID_PROTOCOL_VERSION".to_string(), e.to_string()))?;
    let mut server_ca_ders = Vec::new();
    let mut client_verifier = None;
    let builder_with_auth = if cfg.request_cert {
        let (roots, ca_ders) = build_root_store(&cfg.ca_pem)
            .map_err(|e| ("ERR_TLS_INVALID_CA".to_string(), e))?;
        server_ca_ders = ca_ders.clone();
        let inner: Option<Arc<dyn ClientCertVerifier>> = if roots.is_empty() {
            None
        } else {
            rustls::server::WebPkiClientVerifier::builder_with_provider(
                Arc::new(roots),
                provider,
            )
            .allow_unauthenticated()
            .build()
            .ok()
        };
        let verifier = Arc::new(TrackingClientVerifier {
            inner,
            ca_ders,
            reject_unauthorized: cfg.reject_unauthorized,
            auth_error: Mutex::new(None),
        });
        client_verifier = Some(verifier.clone());
        builder.with_client_cert_verifier(verifier)
    } else {
        builder.with_no_client_auth()
    };
    let resolver = Arc::new(MultiCertResolver {
        certs: certified_keys,
        selected_leaf: Mutex::new(initial_leaf),
    });
    let mut server_cfg = builder_with_auth.with_cert_resolver(resolver.clone());
    if !cfg.alpn.is_empty() {
        server_cfg.alpn_protocols = cfg.alpn.clone();
    }
    Ok((server_cfg, client_verifier, resolver, server_ca_ders))
}

fn send_handshake_failure_alert(stream: &mut RawStream) {
    // TLS record: Alert (0x15), TLS 1.2 (0x03 0x03), len 2, fatal (0x02), handshake_failure (0x28)
    let _ = stream.set_nonblocking(false);
    let _ = stream.write_all(&[0x15, 0x03, 0x03, 0x00, 0x02, 0x02, 0x28]);
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Both);
}

fn do_server_handshake(mut stream: RawStream, cfg: TlsCfg) -> TlsOpenResult {
    let (server_cfg, client_verifier, resolver, ca_ders) = match build_server_config(&cfg) {
        Ok(x) => x,
        Err((code, msg)) => {
            if code == "ERR_SSL_NO_CERTIFICATE_SET" {
                send_handshake_failure_alert(&mut stream);
            }
            return err_open(0.0, &code, &msg);
        }
    };
    let server_conn = match ServerConnection::new(Arc::new(server_cfg)) {
        Ok(c) => c,
        Err(e) => return err_open(0.0, "ERR_TLS_HANDSHAKE_FAILED", &format_tls_err(&e)),
    };
    let mut conn = Connection::Server(server_conn);
    if let Err(e) = complete_handshake(&mut conn, &mut stream) {
        let code = map_tls_error_code(&e);
        return err_open(0.0, code, &format_tls_err(&e));
    }
    let has_peer_cert = conn.peer_certificates().is_some_and(|c| !c.is_empty());
    let err_opt = client_verifier
        .as_ref()
        .and_then(|v| v.auth_error.lock().ok().and_then(|g| g.clone()));
    let authorized = if cfg.request_cert {
        has_peer_cert && err_opt.is_none()
    } else {
        false
    };
    let local_cert = resolver.selected_leaf.lock().ok().and_then(|g| g.clone());
    let meta = build_meta_json(
        &conn,
        &stream,
        authorized,
        err_opt.as_deref(),
        local_cert.as_deref(),
        &ca_ders,
    );
    let id = insert_tls_conn(conn, stream);
    (0.0, String::new(), String::new(), f64::from(id), meta)
}

fn do_accept_hello(mut stream: RawStream) -> (f64, String, String, f64, String) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let mut acceptor = Acceptor::default();
    let accepted = loop {
        match acceptor.read_tls(&mut stream) {
            Ok(0) => {
                return (
                    0.0,
                    "ERR_TLS_HANDSHAKE_FAILED".to_string(),
                    "Client network socket disconnected before secure TLS connection was established"
                        .to_string(),
                    0.0,
                    String::new(),
                );
            }
            Ok(_) => {}
            Err(e) => {
                return (
                    uv_errno(&e),
                    "ERR_TLS_HANDSHAKE_FAILED".to_string(),
                    e.to_string(),
                    0.0,
                    String::new(),
                );
            }
        }
        match acceptor.accept() {
            Ok(Some(accepted)) => break accepted,
            Ok(None) => continue,
            Err((e, mut alert)) => {
                let _ = alert.write_all(&mut stream);
                let _ = stream.flush();
                let code = map_tls_error_code(&e);
                return (0.0, code.to_string(), e.to_string(), 0.0, String::new());
            }
        }
    };
    let servername = accepted
        .client_hello()
        .server_name()
        .unwrap_or("")
        .to_string();
    let id = NEXT_ACCEPTOR_ID.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut map) = tls_acceptors().lock() {
        map.insert(id, PendingAcceptor { accepted, stream });
    }
    (0.0, String::new(), String::new(), f64::from(id), servername)
}

fn do_finish_server(acceptor_id: u32, cfg: TlsCfg) -> TlsOpenResult {
    let pending = tls_acceptors()
        .lock()
        .ok()
        .and_then(|mut m| m.remove(&acceptor_id));
    let Some(PendingAcceptor {
        accepted,
        mut stream,
    }) = pending
    else {
        return err_open(0.0, "ERR_SOCKET_CLOSED", "TLS acceptor already closed");
    };
    let (server_cfg, client_verifier, resolver, ca_ders) = match build_server_config(&cfg) {
        Ok(x) => x,
        Err((code, msg)) => {
            if code == "ERR_SSL_NO_CERTIFICATE_SET" {
                send_handshake_failure_alert(&mut stream);
            }
            return err_open(0.0, &code, &msg);
        }
    };
    let server_conn = match accepted.into_connection(Arc::new(server_cfg)) {
        Ok(c) => c,
        Err((e, mut alert)) => {
            let _ = alert.write_all(&mut stream);
            let _ = stream.flush();
            let code = map_tls_error_code(&e);
            return err_open(0.0, code, &format_tls_err(&e));
        }
    };
    let mut conn = Connection::Server(server_conn);
    if let Err(e) = complete_handshake(&mut conn, &mut stream) {
        let code = map_tls_error_code(&e);
        return err_open(0.0, code, &format_tls_err(&e));
    }
    let has_peer_cert = conn.peer_certificates().is_some_and(|c| !c.is_empty());
    let err_opt = client_verifier
        .as_ref()
        .and_then(|v| v.auth_error.lock().ok().and_then(|g| g.clone()));
    let authorized = if cfg.request_cert {
        has_peer_cert && err_opt.is_none()
    } else {
        false
    };
    let local_cert = resolver.selected_leaf.lock().ok().and_then(|g| g.clone());
    let meta = build_meta_json(
        &conn,
        &stream,
        authorized,
        err_opt.as_deref(),
        local_cert.as_deref(),
        &ca_ders,
    );
    let id = insert_tls_conn(conn, stream);
    (0.0, String::new(), String::new(), f64::from(id), meta)
}

fn drain_tls_writes(tc: &mut TlsConn) -> io::Result<()> {
    while tc.conn.wants_write() {
        match tc.conn.write_tls(&mut tc.stream) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn poll_stream(stream: &RawStream, flags: PollFlags, timeout_ms: i64) {
    let fd = stream.as_fd();
    let mut fds = [PollFd::new(&fd, flags)];
    let ts = Timespec {
        tv_sec: timeout_ms / 1000,
        tv_nsec: (timeout_ms % 1000) * 1_000_000,
    };
    let _ = poll(&mut fds, Some(&ts));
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

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/tls")
        .async_function(
            "connect",
            |host: String, port: f64, cfg_vec: Vec<String>, resolver: Resolver<TlsOpenResult>| {
                resolver.spawn_blocking(move || {
                    let cfg = TlsCfg::from_vec(cfg_vec);
                    if !cfg.unix_path.is_empty() {
                        match UnixStream::connect(&cfg.unix_path) {
                            Ok(s) => {
                                return Ok::<_, String>(do_client_handshake(
                                    RawStream::Unix(s),
                                    "localhost",
                                    cfg,
                                ));
                            }
                            Err(err) => {
                                return Ok(err_open(
                                    uv_errno(&err),
                                    "ENOENT",
                                    &err.to_string(),
                                ));
                            }
                        }
                    }
                    let connect_host = if host.is_empty() { "localhost" } else { host.as_str() };
                    let p = port as u16;
                    let addrs: Vec<SocketAddr> = if connect_host == "localhost" {
                        vec![
                            SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), p),
                            SocketAddr::new(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST), p),
                        ]
                    } else if let Ok(ip) = connect_host.parse::<IpAddr>() {
                        vec![SocketAddr::new(ip, p)]
                    } else {
                        match (connect_host, p).to_socket_addrs() {
                            Ok(it) => it.collect(),
                            Err(err) => {
                                return Ok::<_, String>(err_open(
                                    uv_errno(&err),
                                    "ENOTFOUND",
                                    &err.to_string(),
                                ));
                            }
                        }
                    };
                    if addrs.is_empty() {
                        return Ok(err_open(
                            f64::from(uv_error(EINVAL).0),
                            "EINVAL",
                            "no address resolved",
                        ));
                    }
                    let mut last_err = None;
                    let mut connected = None;
                    for addr in addrs {
                        match TcpStream::connect(addr) {
                            Ok(s) => {
                                connected = Some(s);
                                break;
                            }
                            Err(e) => last_err = Some(e),
                        }
                    }
                    let Some(stream) = connected else {
                        let err = last_err.unwrap_or_else(|| io::Error::from_raw_os_error(EINVAL));
                        return Ok(err_open(uv_errno(&err), "ECONNREFUSED", &err.to_string()));
                    };
                    Ok(do_client_handshake(RawStream::Tcp(stream), connect_host, cfg))
                })
            },
        )
        .and_then(|module| {
            module.async_function(
                "upgradeClient",
                |net_socket_id: f64, cfg_vec: Vec<String>, resolver: Resolver<TlsOpenResult>| {
                    let id = net_socket_id as u32;
                    let Some(stream) = take_stream(id) else {
                        resolver.settle(Ok::<_, String>(err_open(
                            f64::from(uv_error(EINVAL).0),
                            "ERR_SOCKET_CLOSED",
                            "underlying socket is not connected",
                        )));
                        return;
                    };
                    arm_handshake_abort(id, &stream);
                    resolver.spawn_blocking(move || {
                        let cfg = TlsCfg::from_vec(cfg_vec);
                        let opened = do_client_handshake(
                            RawStream::from_detached(stream),
                            "localhost",
                            cfg,
                        );
                        disarm_handshake_abort(id);
                        Ok::<_, String>(opened)
                    });
                },
            )
        })
        .and_then(|module| {
            module.async_function(
                "upgradeServer",
                |net_socket_id: f64, cfg_vec: Vec<String>, resolver: Resolver<TlsOpenResult>| {
                    resolver.spawn_blocking(move || {
                        let Some(stream) = take_stream(net_socket_id as u32) else {
                            return Ok::<_, String>(err_open(
                                f64::from(uv_error(EINVAL).0),
                                "ERR_SOCKET_CLOSED",
                                "underlying socket is not connected",
                            ));
                        };
                        let cfg = TlsCfg::from_vec(cfg_vec);
                        Ok(do_server_handshake(RawStream::from_detached(stream), cfg))
                    })
                },
            )
        })
        .and_then(|module| {
            module.async_function(
                "acceptHello",
                |net_socket_id: f64, resolver: Resolver<(f64, String, String, f64, String)>| {
                    resolver.spawn_blocking(move || {
                        let Some(stream) = take_stream(net_socket_id as u32) else {
                            return Ok::<_, String>((
                                f64::from(uv_error(EINVAL).0),
                                "ERR_SOCKET_CLOSED".to_string(),
                                "underlying socket is not connected".to_string(),
                                0.0,
                                String::new(),
                            ));
                        };
                        Ok(do_accept_hello(RawStream::from_detached(stream)))
                    })
                },
            )
        })
        .and_then(|module| {
            module.async_function(
                "finishServer",
                |acceptor_id: f64, cfg_vec: Vec<String>, resolver: Resolver<TlsOpenResult>| {
                    resolver.spawn_blocking(move || {
                        let cfg = TlsCfg::from_vec(cfg_vec);
                        Ok::<_, String>(do_finish_server(acceptor_id as u32, cfg))
                    })
                },
            )
        })
        .and_then(|module| {
            module.function("abortHandshake", |_: &mut Cx, net_socket_id: f64| {
                abort_handshake(net_socket_id as u32);
            })
        })
        .and_then(|module| {
            module.function("abortAcceptor", |_: &mut Cx, acceptor_id: f64| {
                let pending = tls_acceptors()
                    .lock()
                    .ok()
                    .and_then(|mut m| m.remove(&(acceptor_id as u32)));
                if let Some(p) = pending {
                    let _ = p.stream.shutdown(Shutdown::Both);
                }
            })
        })
        .and_then(|module| {
            module.function(
                "parsePfx",
                |_: &mut Cx, data: Vec<f64>, passphrase: String| -> (bool, String, String, String, String, String) {
                    let bytes: Vec<u8> = data.into_iter().map(|b| (b as u32 & 0xff) as u8).collect();
                    match crate::pkcs12::parse_pfx(&bytes, &passphrase) {
                        Ok(p) => (true, String::new(), String::new(), p.cert_pem, p.key_pem, p.ca_pem),
                        Err(e) => (false, e.code, e.message, String::new(), String::new(), String::new()),
                    }
                },
            )
        })
        .and_then(|module| {
            module.async_function(
                "read",
                |id: f64, resolver: Resolver<(f64, String, Vec<u8>)>| {
                    let sock_id = id as u32;
                    let poll_copy = tls_sockets()
                        .lock()
                        .ok()
                        .and_then(|m| m.get(&sock_id).and_then(|tc| tc.stream.try_clone().ok()));
                    resolver.spawn_blocking(move || {
                        let Some(poll_copy) = poll_copy else {
                            return Ok::<_, String>((0.0, String::new(), Vec::new()));
                        };
                        let mut buf = vec![0u8; 64 * 1024];
                        loop {
                            {
                                let Ok(mut map) = tls_sockets().lock() else {
                                    return Ok((0.0, String::new(), Vec::new()));
                                };
                                let Some(tc) = map.get_mut(&sock_id) else {
                                    return Ok((0.0, String::new(), Vec::new()));
                                };
                                match tc.conn.reader().read(&mut buf) {
                                    Ok(0) => return Ok((0.0, String::new(), Vec::new())),
                                    Ok(n) => {
                                        buf.truncate(n);
                                        return Ok((0.0, String::new(), buf));
                                    }
                                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                                    Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                                        return Ok((0.0, String::new(), Vec::new()));
                                    }
                                    Err(e) => {
                                        return Ok((uv_errno(&e), e.to_string(), Vec::new()));
                                    }
                                }
                                match tc.conn.read_tls(&mut tc.stream) {
                                    Ok(0) => return Ok((0.0, String::new(), Vec::new())),
                                    Ok(_) => {
                                        if let Err(tls_err) = tc.conn.process_new_packets() {
                                            let _ = drain_tls_writes(tc);
                                            return Ok((0.0, tls_err.to_string(), Vec::new()));
                                        }
                                        let _ = drain_tls_writes(tc);
                                        match tc.conn.reader().read(&mut buf) {
                                            Ok(0) => return Ok((0.0, String::new(), Vec::new())),
                                            Ok(n) => {
                                                buf.truncate(n);
                                                return Ok((0.0, String::new(), buf));
                                            }
                                            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                                            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                                                return Ok((0.0, String::new(), Vec::new()));
                                            }
                                            Err(e) => {
                                                return Ok((uv_errno(&e), e.to_string(), Vec::new()));
                                            }
                                        }
                                    }
                                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                                    Err(e) => {
                                        return Ok((uv_errno(&e), e.to_string(), Vec::new()));
                                    }
                                }
                            }
                            poll_stream(&poll_copy, PollFlags::IN, 25);
                        }
                    })
                },
            )
        })
        .and_then(|module| {
            module.async_function(
                "write",
                |id: f64, data: Vec<u8>, resolver: Resolver<(f64, String)>| {
                    let sock_id = id as u32;
                    let poll_copy = tls_sockets()
                        .lock()
                        .ok()
                        .and_then(|m| m.get(&sock_id).and_then(|tc| tc.stream.try_clone().ok()));
                    resolver.spawn_blocking(move || {
                        let Some(poll_copy) = poll_copy else {
                            return Ok::<_, String>((
                                f64::from(uv_error(EINVAL).0),
                                "socket is closed".to_string(),
                            ));
                        };
                        let mut offset = 0usize;
                        loop {
                            let done = {
                                let Ok(mut map) = tls_sockets().lock() else {
                                    return Ok((0.0, String::new()));
                                };
                                let Some(tc) = map.get_mut(&sock_id) else {
                                    return Ok((
                                        f64::from(uv_error(EINVAL).0),
                                        "socket is closed".to_string(),
                                    ));
                                };
                                if offset < data.len() {
                                    match tc.conn.writer().write(&data[offset..]) {
                                        Ok(n) => offset += n,
                                        Err(e) => return Ok((uv_errno(&e), e.to_string())),
                                    }
                                }
                                while tc.conn.wants_write() {
                                    match tc.conn.write_tls(&mut tc.stream) {
                                        Ok(0) => break,
                                        Ok(_) => {}
                                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                                        Err(e) => return Ok((uv_errno(&e), e.to_string())),
                                    }
                                }
                                offset >= data.len() && !tc.conn.wants_write()
                            };
                            if done {
                                return Ok((0.0, String::new()));
                            }
                            poll_stream(&poll_copy, PollFlags::OUT, 25);
                        }
                    })
                },
            )
        })
        .and_then(|module| {
            module.async_function("shutdown", |id: f64, resolver: Resolver<(f64, String)>| {
                let sock_id = id as u32;
                resolver.spawn_blocking(move || {
                    if let Ok(mut map) = tls_sockets().lock()
                        && let Some(tc) = map.get_mut(&sock_id)
                    {
                        tc.conn.send_close_notify();
                        let _ = drain_tls_writes(tc);
                        let _ = tc.stream.shutdown(Shutdown::Write);
                    }
                    Ok::<_, String>((0.0, String::new()))
                })
            })
        })
        .and_then(|module| {
            module.function("close", |_: &mut Cx, id: f64| {
                let removed = tls_sockets()
                    .lock()
                    .ok()
                    .and_then(|mut m| m.remove(&(id as u32)));
                if let Some(mut tc) = removed {
                    tc.conn.send_close_notify();
                    let _ = drain_tls_writes(&mut tc);
                    let _ = tc.stream.shutdown(Shutdown::Both);
                }
            })
        })
        .and_then(|module| {
            module.function("rootCertificates", |_: &mut Cx| -> Vec<String> {
                static ROOTS: OnceLock<Vec<String>> = OnceLock::new();
                ROOTS.get_or_init(load_system_root_pems).clone()
            })
        })
        .expect("vela:node/tls registers once");
}
