//! Host functions for `node:tls` (`vela:node/tls`), backed by `rustls` (ring provider)
//! over non-blocking `TcpStream` with `rustix::event::poll` so concurrent reads and writes
//! never deadlock.

use crate::net::{DetachedStream, family_name, take_stream, uv_errno};
use crate::{EINVAL, uv_error};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    ClientConfig, ClientConnection, Connection, DigitallySignedStruct, DistinguishedName,
    Error as TlsError, ProtocolVersion, RootCertStore, ServerConfig, ServerConnection,
    SignatureScheme, SupportedProtocolVersion,
};
use std::collections::HashMap;
use std::io::{self, BufReader, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::os::fd::{AsRawFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use vela_host::{Registry, Resolver};
use vela_vm::Cx;

#[allow(deprecated)]
fn default_provider() -> CryptoProvider {
    rustls::crypto::ring::default_provider()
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
    fn raw_fd(&self) -> std::os::fd::RawFd {
        match self {
            Self::Tcp(s) => s.as_raw_fd(),
            Self::Unix(s) => s.as_raw_fd(),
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
    raw_fd: std::os::fd::RawFd,
}

struct TlsHandle {
    state: Mutex<Option<TlsConn>>,
    closed: AtomicBool,
}

static NEXT_TLS_ID: AtomicU32 = AtomicU32::new(1);
static TLS_SOCKETS: OnceLock<Mutex<HashMap<u32, Arc<TlsHandle>>>> = OnceLock::new();

fn tls_sockets() -> &'static Mutex<HashMap<u32, Arc<TlsHandle>>> {
    TLS_SOCKETS.get_or_init(|| Mutex::new(HashMap::new()))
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

fn build_root_store(ca_pem: &str) -> Result<RootCertStore, String> {
    let mut roots = RootCertStore::empty();
    if ca_pem.is_empty() {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    } else {
        let certs = parse_certs_pem(ca_pem)?;
        for cert in certs {
            let _ = roots.add(cert);
        }
    }
    Ok(roots)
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
        TlsError::AlertReceived(_) => "ERR_SSL_TLSV1_ALERT",
        TlsError::InappropriateHandshakeMessage { .. } | TlsError::InappropriateMessage { .. } => {
            "ERR_SSL_WRONG_VERSION_NUMBER"
        }
        _ => "ERR_TLS_HANDSHAKE_FAILED",
    }
}

fn match_cn_hostname(hostname: &str, pattern: &str) -> bool {
    let host = hostname.to_ascii_lowercase();
    let pat = pattern.to_ascii_lowercase();
    if host == pat {
        return true;
    }
    if let Some(rest) = pat.strip_prefix("*.") {
        if let Some(dot) = host.find('.') {
            return &host[dot + 1..] == rest;
        }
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
    // Only fall back to CN when the certificate has NO subjectAltName extension (legacy certs).
    if let Ok(Some(san)) = cert.subject_alternative_name() {
        if !san.value.general_names.is_empty() {
            return false;
        }
    }
    for cn in cert.subject().iter_common_name() {
        if let Ok(cn_str) = cn.as_str() {
            if match_cn_hostname(&target, cn_str) {
                return true;
            }
        }
    }
    false
}

#[derive(Debug)]
struct TrackingServerVerifier {
    inner: Option<Arc<dyn ServerCertVerifier>>,
    reject_unauthorized: bool,
    auth_error: Arc<Mutex<Option<String>>>,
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
                    // Node's tls allows legacy certs without SAN if the chain is valid and CN matches.
                    let is_name_err = matches!(
                        &e,
                        TlsError::InvalidCertificate(
                            rustls::CertificateError::NotValidForName
                                | rustls::CertificateError::NotValidForNameContext { .. }
                        )
                    );
                    if is_name_err && cert_matches_cn_without_san(end_entity.as_ref(), server_name) {
                        if let Ok(mut g) = self.auth_error.lock() {
                            *g = None;
                        }
                        return Ok(ServerCertVerified::assertion());
                    }
                    let code = map_tls_error_code(&e).to_string();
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
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &default_provider().signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &default_provider().signature_verification_algorithms,
        )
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
    reject_unauthorized: bool,
    auth_error: Arc<Mutex<Option<String>>>,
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
                    let code = map_tls_error_code(&e).to_string();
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
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &default_provider().signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &default_provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn hex_colon(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            out.push(':');
        }
        out.push_str(&format!("{b:02X}"));
    }
    out
}

fn hex_upper(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02X}"));
    }
    out
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn x509_name_json(name: &x509_parser::x509::X509Name<'_>) -> String {
    let mut parts = Vec::new();
    for rdn in name.iter() {
        for attr in rdn.iter() {
            let key = x509_parser::objects::oid2abbrev(attr.attr_type(), x509_parser::objects::oid_registry())
                .unwrap_or("OID");
            let val = attr.as_str().unwrap_or("");
            parts.push(format!("{}:{}", json_escape(key), json_escape(val)));
        }
    }
    format!("{{{}}}", parts.join(","))
}

fn peer_cert_json(der: &[u8]) -> String {
    let sha1 = crate::crypto::sha1(der);
    let sha256 = crate::crypto::sha256(der);
    let raw_b64 = base64_encode(der);
    let Ok((_, cert)) = x509_parser::parse_x509_certificate(der) else {
        return format!(
            "{{\"fingerprint\":{},\"fingerprint256\":{},\"rawBase64\":{}}}",
            json_escape(&hex_colon(&sha1)),
            json_escape(&hex_colon(&sha256)),
            json_escape(&raw_b64),
        );
    };
    let subject = x509_name_json(cert.subject());
    let issuer = x509_name_json(cert.issuer());
    let serial = hex_upper(cert.raw_serial());
    let valid_from = cert.validity().not_before.to_rfc2822().unwrap_or_default();
    let valid_to = cert.validity().not_after.to_rfc2822().unwrap_or_default();
    let mut alt_names = Vec::new();
    if let Ok(Some(san)) = cert.subject_alternative_name() {
        for gn in &san.value.general_names {
            match gn {
                x509_parser::extensions::GeneralName::DNSName(d) => {
                    alt_names.push(format!("DNS:{d}"));
                }
                x509_parser::extensions::GeneralName::IPAddress(ip) => {
                    if ip.len() == 4 {
                        alt_names.push(format!("IP Address:{}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3]));
                    } else if ip.len() == 16 {
                        let mut segs = [0u16; 8];
                        for i in 0..8 {
                            segs[i] = u16::from_be_bytes([ip[i * 2], ip[i * 2 + 1]]);
                        }
                        let ipv6 = std::net::Ipv6Addr::from(segs);
                        alt_names.push(format!("IP Address:{ipv6}"));
                    }
                }
                _ => {}
            }
        }
    }
    let san_field = if alt_names.is_empty() {
        String::new()
    } else {
        format!(",\"subjectaltname\":{}", json_escape(&alt_names.join(", ")))
    };
    format!(
        "{{\"subject\":{},\"issuer\":{},\"serialNumber\":{},\"valid_from\":{},\"valid_to\":{},\"fingerprint\":{},\"fingerprint256\":{},\"rawBase64\":{}{}}}",
        subject,
        issuer,
        json_escape(&serial),
        json_escape(&valid_from),
        json_escape(&valid_to),
        json_escape(&hex_colon(&sha1)),
        json_escape(&hex_colon(&sha256)),
        json_escape(&raw_b64),
        san_field,
    )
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

fn build_meta_json(
    conn: &Connection,
    stream: &RawStream,
    authorized: bool,
    auth_error: Option<&str>,
) -> String {
    let proto = protocol_name(conn.protocol_version());
    let cipher = conn
        .negotiated_cipher_suite()
        .map(|cs| format!("{:?}", cs.suite()))
        .unwrap_or_default();
    let alpn = conn
        .alpn_protocol()
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default();
    let (la, lf, lp) = match stream.local_addr() {
        Some(a) => (a.ip().to_string(), family_name(&a), a.port()),
        None => (String::new(), String::new(), 0),
    };
    let (pa, pf, pp) = match stream.peer_addr() {
        Some(a) => (a.ip().to_string(), family_name(&a), a.port()),
        None => (String::new(), String::new(), 0),
    };
    let peer_cert = conn
        .peer_certificates()
        .and_then(|certs| certs.first())
        .map(|c| peer_cert_json(c.as_ref()))
        .unwrap_or_else(|| "null".to_string());
    let auth_err_json = match auth_error {
        Some(e) => json_escape(e),
        None => "null".to_string(),
    };
    format!(
        "{{\"authorized\":{},\"authorizationError\":{},\"protocol\":{},\"cipherName\":{},\"alpnProtocol\":{},\"localAddress\":{},\"localFamily\":{},\"localPort\":{},\"remoteAddress\":{},\"remoteFamily\":{},\"remotePort\":{},\"peerCertificate\":{}}}",
        authorized,
        auth_err_json,
        json_escape(proto),
        json_escape(&cipher),
        json_escape(&alpn),
        json_escape(&la),
        json_escape(&lf),
        lp,
        json_escape(&pa),
        json_escape(&pf),
        pp,
        peer_cert,
    )
}

fn complete_handshake(conn: &mut Connection, stream: &mut RawStream) -> Result<(), TlsError> {
    // Perform blocking handshake before switching the socket to non-blocking mode.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    while conn.is_handshaking() {
        while conn.wants_write() {
            conn.write_tls(stream).map_err(|e| TlsError::General(e.to_string()))?;
        }
        stream.flush().map_err(|e| TlsError::General(e.to_string()))?;
        if !conn.is_handshaking() {
            break;
        }
        if conn.wants_read() {
            let n = conn.read_tls(stream).map_err(|e| TlsError::General(e.to_string()))?;
            if n == 0 {
                return Err(TlsError::General(
                    "Client network socket disconnected before secure TLS connection was established".to_string(),
                ));
            }
            let io_state = conn.process_new_packets()?;
            if io_state.tls_bytes_to_write() > 0 {
                while conn.wants_write() {
                    conn.write_tls(stream).map_err(|e| TlsError::General(e.to_string()))?;
                }
                stream.flush().map_err(|e| TlsError::General(e.to_string()))?;
            }
        }
    }
    // Flush any remaining post-handshake messages (e.g. Finished).
    while conn.wants_write() {
        conn.write_tls(stream).map_err(|e| TlsError::General(e.to_string()))?;
    }
    let _ = stream.flush();
    let _ = stream.set_nonblocking(true);
    Ok(())
}

fn insert_tls_conn(conn: Connection, stream: RawStream) -> u32 {
    let raw_fd = stream.raw_fd();
    let id = NEXT_TLS_ID.fetch_add(1, Ordering::Relaxed);
    let handle = Arc::new(TlsHandle {
        state: Mutex::new(Some(TlsConn { conn, stream, raw_fd })),
        closed: AtomicBool::new(false),
    });
    if let Ok(mut map) = tls_sockets().lock() {
        map.insert(id, handle);
    }
    id
}

fn do_client_handshake(mut stream: RawStream, host_fallback: &str, cfg: TlsCfg) -> TlsOpenResult {
    let provider = Arc::new(default_provider());
    let roots = match build_root_store(&cfg.ca_pem) {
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
    let auth_error = Arc::new(Mutex::new(None));
    let verifier = Arc::new(TrackingServerVerifier {
        inner: inner_verifier,
        reject_unauthorized: cfg.reject_unauthorized,
        auth_error: auth_error.clone(),
    });
    let versions = protocol_versions(&cfg.min_version, &cfg.max_version);
    let builder = match ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&versions)
    {
        Ok(b) => b.dangerous().with_custom_certificate_verifier(verifier),
        Err(e) => return err_open(0.0, "ERR_TLS_INVALID_PROTOCOL_VERSION", &e.to_string()),
    };
    let mut client_cfg = if !cfg.cert_pem.is_empty() && !cfg.key_pem.is_empty() {
        let certs = match parse_certs_pem(&cfg.cert_pem) {
            Ok(c) => c,
            Err(e) => return err_open(0.0, "ERR_TLS_INVALID_CERT", &e),
        };
        let key = match parse_key_pem(&cfg.key_pem) {
            Ok(k) => k,
            Err(e) => return err_open(0.0, "ERR_TLS_INVALID_KEY", &e),
        };
        match builder.with_client_auth_cert(certs, key) {
            Ok(c) => c,
            Err(e) => return err_open(0.0, "ERR_TLS_INVALID_CERT", &e.to_string()),
        }
    } else {
        builder.with_no_client_auth()
    };
    if !cfg.alpn.is_empty() {
        client_cfg.alpn_protocols = cfg.alpn;
    }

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
    let client_conn = match ClientConnection::new(Arc::new(client_cfg), server_name) {
        Ok(c) => c,
        Err(e) => return err_open(0.0, "ERR_TLS_HANDSHAKE_FAILED", &e.to_string()),
    };
    let mut conn = Connection::Client(client_conn);
    if let Err(e) = complete_handshake(&mut conn, &mut stream) {
        let code = map_tls_error_code(&e);
        return err_open(0.0, code, &e.to_string());
    }
    let err_opt = auth_error.lock().ok().and_then(|g| g.clone());
    let authorized = err_opt.is_none();
    let meta = build_meta_json(&conn, &stream, authorized, err_opt.as_deref());
    let id = insert_tls_conn(conn, stream);
    (0.0, String::new(), String::new(), f64::from(id), meta)
}

fn do_server_handshake(mut stream: RawStream, cfg: TlsCfg) -> TlsOpenResult {
    let provider = Arc::new(default_provider());
    let certs = match parse_certs_pem(&cfg.cert_pem) {
        Ok(c) if !c.is_empty() => c,
        Ok(_) => return err_open(0.0, "ERR_TLS_CERT_MISSING", "TLS server requires a certificate"),
        Err(e) => return err_open(0.0, "ERR_TLS_INVALID_CERT", &e),
    };
    let key = match parse_key_pem(&cfg.key_pem) {
        Ok(k) => k,
        Err(e) => return err_open(0.0, "ERR_TLS_INVALID_KEY", &e),
    };
    let versions = protocol_versions(&cfg.min_version, &cfg.max_version);
    let builder = match ServerConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&versions)
    {
        Ok(b) => b,
        Err(e) => return err_open(0.0, "ERR_TLS_INVALID_PROTOCOL_VERSION", &e.to_string()),
    };
    let auth_error = Arc::new(Mutex::new(None));
    let builder_with_auth = if cfg.request_cert {
        let roots = match build_root_store(&cfg.ca_pem) {
            Ok(r) => r,
            Err(e) => return err_open(0.0, "ERR_TLS_INVALID_CA", &e),
        };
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
            reject_unauthorized: cfg.reject_unauthorized,
            auth_error: auth_error.clone(),
        });
        builder.with_client_cert_verifier(verifier)
    } else {
        builder.with_no_client_auth()
    };
    let mut server_cfg = match builder_with_auth.with_single_cert(certs, key) {
        Ok(c) => c,
        Err(e) => return err_open(0.0, "ERR_TLS_INVALID_CERT", &e.to_string()),
    };
    if !cfg.alpn.is_empty() {
        server_cfg.alpn_protocols = cfg.alpn;
    }
    let server_conn = match ServerConnection::new(Arc::new(server_cfg)) {
        Ok(c) => c,
        Err(e) => return err_open(0.0, "ERR_TLS_HANDSHAKE_FAILED", &e.to_string()),
    };
    let mut conn = Connection::Server(server_conn);
    if let Err(e) = complete_handshake(&mut conn, &mut stream) {
        let code = map_tls_error_code(&e);
        return err_open(0.0, code, &e.to_string());
    }
    let has_peer_cert = conn.peer_certificates().is_some_and(|c| !c.is_empty());
    let err_opt = auth_error.lock().ok().and_then(|g| g.clone());
    let authorized = if cfg.request_cert {
        has_peer_cert && err_opt.is_none()
    } else {
        false
    };
    let meta = build_meta_json(&conn, &stream, authorized, err_opt.as_deref());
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

fn poll_fd(raw_fd: std::os::fd::RawFd, flags: PollFlags, timeout_ms: i64) {
    // SAFETY: raw_fd is owned by the TlsConn inside `handle.state` and we only poll while
    // `handle.closed` is false (re-checked after poll). Even if closed concurrently, poll()
    // returns POLLNVAL safely without UB.
    let borrowed = unsafe { BorrowedFd::borrow_raw(raw_fd) };
    let mut fds = [PollFd::new(&borrowed, flags)];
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
                    resolver.spawn_blocking(move || {
                        let Some(stream) = take_stream(net_socket_id as u32) else {
                            return Ok::<_, String>(err_open(
                                f64::from(uv_error(EINVAL).0),
                                "ERR_SOCKET_CLOSED",
                                "underlying socket is not connected",
                            ));
                        };
                        let cfg = TlsCfg::from_vec(cfg_vec);
                        Ok(do_client_handshake(RawStream::from_detached(stream), "localhost", cfg))
                    })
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
                "read",
                |id: f64, resolver: Resolver<(f64, String, Vec<u8>)>| {
                    let handle = tls_sockets()
                        .lock()
                        .ok()
                        .and_then(|m| m.get(&(id as u32)).cloned());
                    resolver.spawn_blocking(move || {
                        let Some(handle) = handle else {
                            return Ok::<_, String>((0.0, String::new(), Vec::new()));
                        };
                        let mut buf = vec![0u8; 64 * 1024];
                        loop {
                            if handle.closed.load(Ordering::Acquire) {
                                return Ok((0.0, String::new(), Vec::new()));
                            }
                            let raw_fd = {
                                let Ok(mut guard) = handle.state.lock() else {
                                    return Ok((0.0, String::new(), Vec::new()));
                                };
                                let Some(tc) = guard.as_mut() else {
                                    return Ok((0.0, String::new(), Vec::new()));
                                };
                                // 1. Try reading already-decrypted plaintext first.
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
                                        if handle.closed.load(Ordering::Acquire) {
                                            return Ok((0.0, String::new(), Vec::new()));
                                        }
                                        return Ok((uv_errno(&e), e.to_string(), Vec::new()));
                                    }
                                }
                                // 2. Pull encrypted bytes from the non-blocking socket.
                                match tc.conn.read_tls(&mut tc.stream) {
                                    Ok(0) => return Ok((0.0, String::new(), Vec::new())),
                                    Ok(_) => {
                                        if let Err(tls_err) = tc.conn.process_new_packets() {
                                            let _ = drain_tls_writes(tc);
                                            if handle.closed.load(Ordering::Acquire) {
                                                return Ok((0.0, String::new(), Vec::new()));
                                            }
                                            return Ok((0.0, tls_err.to_string(), Vec::new()));
                                        }
                                        let _ = drain_tls_writes(tc);
                                        // Retry plaintext read immediately.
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
                                        if handle.closed.load(Ordering::Acquire) {
                                            return Ok((0.0, String::new(), Vec::new()));
                                        }
                                        return Ok((uv_errno(&e), e.to_string(), Vec::new()));
                                    }
                                }
                                tc.raw_fd
                            };
                            // 3. Release mutex and wait for socket readability (25ms slice so close() wakes promptly).
                            poll_fd(raw_fd, PollFlags::IN, 25);
                        }
                    })
                },
            )
        })
        .and_then(|module| {
            module.async_function(
                "write",
                |id: f64, data: Vec<u8>, resolver: Resolver<(f64, String)>| {
                    let handle = tls_sockets()
                        .lock()
                        .ok()
                        .and_then(|m| m.get(&(id as u32)).cloned());
                    resolver.spawn_blocking(move || {
                        let Some(handle) = handle else {
                            return Ok::<_, String>((
                                f64::from(uv_error(EINVAL).0),
                                "socket is closed".to_string(),
                            ));
                        };
                        let mut offset = 0usize;
                        loop {
                            if handle.closed.load(Ordering::Acquire) {
                                return Ok((
                                    f64::from(uv_error(EINVAL).0),
                                    "socket is closed".to_string(),
                                ));
                            }
                            let (done, raw_fd) = {
                                let Ok(mut guard) = handle.state.lock() else {
                                    return Ok((0.0, String::new()));
                                };
                                let Some(tc) = guard.as_mut() else {
                                    return Ok((0.0, String::new()));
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
                                (offset >= data.len() && !tc.conn.wants_write(), tc.raw_fd)
                            };
                            if done {
                                return Ok((0.0, String::new()));
                            }
                            poll_fd(raw_fd, PollFlags::OUT, 25);
                        }
                    })
                },
            )
        })
        .and_then(|module| {
            module.async_function("shutdown", |id: f64, resolver: Resolver<(f64, String)>| {
                let handle = tls_sockets()
                    .lock()
                    .ok()
                    .and_then(|m| m.get(&(id as u32)).cloned());
                resolver.spawn_blocking(move || {
                    let Some(handle) = handle else {
                        return Ok::<_, String>((0.0, String::new()));
                    };
                    if let Ok(mut guard) = handle.state.lock()
                        && let Some(tc) = guard.as_mut()
                    {
                        tc.conn.send_close_notify();
                        let _ = drain_tls_writes(tc);
                        let _ = tc.stream.shutdown(Shutdown::Write);
                    }
                    Ok((0.0, String::new()))
                })
            })
        })
        .and_then(|module| {
            module.function("close", |_: &mut Cx, id: f64| {
                let handle = tls_sockets()
                    .lock()
                    .ok()
                    .and_then(|mut m| m.remove(&(id as u32)));
                if let Some(handle) = handle {
                    handle.closed.store(true, Ordering::Release);
                    if let Ok(mut guard) = handle.state.lock()
                        && let Some(mut tc) = guard.take()
                    {
                        tc.conn.send_close_notify();
                        let _ = drain_tls_writes(&mut tc);
                        let _ = tc.stream.shutdown(Shutdown::Both);
                    }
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
