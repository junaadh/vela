//! OpenSSL's errors (`ERR_SSL_*`) for what `rustls` says went wrong.

use rustls::{AlertDescription as Alert, Error, InvalidMessage, PeerIncompatible};

/// An error of OpenSSL's SSL library: Node makes the `code` out of the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SslError {
    number: u32,
    pub(crate) reason: String,
    detail: String,
}

impl SslError {
    pub(crate) fn new(number: u32, reason: &str) -> Self {
        Self { number, reason: reason.to_string(), detail: String::new() }
    }

    pub(crate) fn code(&self) -> String {
        format!("ERR_SSL_{}", self.reason.to_uppercase().replace(' ', "_"))
    }

    pub(crate) fn message(&self) -> String {
        format!("error:0A{:06X}:SSL routines::{}:{}", self.number, self.reason, self.detail)
    }
}

fn alert(alert: Alert) -> SslError {
    let reason = match alert {
        Alert::UnexpectedMessage => "sslv3 alert unexpected message",
        Alert::BadRecordMac => "sslv3 alert bad record mac",
        Alert::DecryptionFailed => "tlsv1 alert decryption failed",
        Alert::RecordOverflow => "tlsv1 alert record overflow",
        Alert::DecompressionFailure => "sslv3 alert decompression failure",
        Alert::HandshakeFailure => "sslv3 alert handshake failure",
        Alert::NoCertificate => "sslv3 alert no certificate",
        Alert::BadCertificate => "sslv3 alert bad certificate",
        Alert::UnsupportedCertificate => "sslv3 alert unsupported certificate",
        Alert::CertificateRevoked => "sslv3 alert certificate revoked",
        Alert::CertificateExpired => "sslv3 alert certificate expired",
        Alert::CertificateUnknown => "sslv3 alert certificate unknown",
        Alert::IllegalParameter => "sslv3 alert illegal parameter",
        Alert::UnknownCA => "tlsv1 alert unknown ca",
        Alert::AccessDenied => "tlsv1 alert access denied",
        Alert::DecodeError => "tlsv1 alert decode error",
        Alert::DecryptError => "tlsv1 alert decrypt error",
        Alert::ProtocolVersion => "tlsv1 alert protocol version",
        Alert::InsufficientSecurity => "tlsv1 alert insufficient security",
        Alert::InternalError => "tlsv1 alert internal error",
        Alert::InappropriateFallback => "tlsv1 alert inappropriate fallback",
        Alert::UserCanceled => "tlsv1 alert user cancelled",
        Alert::NoRenegotiation => "tlsv1 alert no renegotiation",
        Alert::MissingExtension => "tlsv13 alert missing extension",
        Alert::UnsupportedExtension => "tlsv1 unsupported extension",
        Alert::UnrecognisedName => "tlsv1 unrecognized name",
        Alert::BadCertificateStatusResponse => "tlsv1 bad certificate status response",
        Alert::UnknownPSKIdentity => "tlsv1 alert unknown psk identity",
        Alert::CertificateRequired => "tlsv13 alert certificate required",
        Alert::NoApplicationProtocol => "tlsv1 alert no application protocol",
        _ => "unknown alert type",
    };
    let number = u32::from(u8::from(alert));
    SslError { number: 1000 + number, reason: reason.to_string(), detail: format!("SSL alert number {number}") }
}

/// `error` as OpenSSL has it.
pub(crate) fn ssl_error(error: &Error) -> SslError {
    let (number, reason) = match error {
        Error::AlertReceived(received) => return alert(*received),
        Error::InappropriateMessage { .. } | Error::InappropriateHandshakeMessage { .. } => (0xF4, "unexpected message"),
        Error::NoCertificatesPresented => (0xC7, "peer did not return a certificate"),
        Error::DecryptError => (0x119, "decryption failed or bad record mac"),
        Error::PeerSentOversizedRecord | Error::InvalidMessage(InvalidMessage::MessageTooLarge) => {
            (0xC6, "packet length too long")
        }
        Error::InvalidMessage(InvalidMessage::HandshakePayloadTooLarge) => (0x98, "excessive message size"),
        Error::InvalidMessage(InvalidMessage::UnknownProtocolVersion | InvalidMessage::InvalidContentType) => {
            (0x10B, "wrong version number")
        }
        Error::InvalidMessage(_) => (0x9F, "length mismatch"),
        Error::NoApplicationProtocol => (0xEB, "no application protocol"),
        Error::InvalidCertificate(_) => (0x7B, "bad signature"),
        Error::PeerIncompatible(problem) => match problem {
            PeerIncompatible::NoCipherSuitesInCommon => (0xC1, "no shared cipher"),
            PeerIncompatible::NoSignatureSchemesInCommon
            | PeerIncompatible::NoCertificateRequestSignatureSchemesInCommon => {
                (0x176, "no shared signature algorithms")
            }
            PeerIncompatible::NoKxGroupsInCommon
            | PeerIncompatible::KeyShareExtensionRequired
            | PeerIncompatible::NamedGroupsExtensionRequired => (0x65, "no suitable key share"),
            PeerIncompatible::ServerDoesNotSupportTls12Or13
            | PeerIncompatible::ServerTlsVersionIsDisabledByOurConfig
            | PeerIncompatible::SupportedVersionsExtensionRequired
            | PeerIncompatible::Tls12NotOffered
            | PeerIncompatible::Tls12NotOfferedOrEnabled => (0x102, "unsupported protocol"),
            _ => (0xF4, "unexpected message"),
        },
        Error::PeerMisbehaved(_) => (0xF4, "unexpected message"),
        _ => (0xC0103, "internal error"),
    };
    let mut out = SslError::new(number, reason);
    if number == 0xC0103 {
        out.detail = error.to_string();
    }
    out
}

/// What the first bytes a peer sent are, when they are no TLS.
pub(crate) fn not_tls(start: &[u8], server: bool) -> Option<SslError> {
    if start.len() < 5 || matches!(start[0], 20..=23) && start[1] == 3 {
        return None;
    }
    Some(if !server {
        SslError::new(0x10B, "wrong version number")
    } else if [&b"GET "[..], b"POST ", b"HEAD ", b"PUT "].iter().any(|word| start.starts_with(&word[..word.len().min(5)])) {
        SslError::new(0x9C, "http request")
    } else if start.starts_with(b"CONNE") {
        SslError::new(0x9B, "https proxy request")
    } else {
        SslError::new(0x10B, "wrong version number")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_nodes() {
        let error = ssl_error(&Error::AlertReceived(Alert::HandshakeFailure));
        assert_eq!(error.code(), "ERR_SSL_SSLV3_ALERT_HANDSHAKE_FAILURE");
        assert_eq!(
            error.message(),
            "error:0A000410:SSL routines::sslv3 alert handshake failure:SSL alert number 40"
        );
        let error = ssl_error(&Error::PeerIncompatible(PeerIncompatible::NoCipherSuitesInCommon));
        assert_eq!(error.code(), "ERR_SSL_NO_SHARED_CIPHER");
        assert_eq!(not_tls(b"GET / HTTP/1.1", true).unwrap().code(), "ERR_SSL_HTTP_REQUEST");
        assert_eq!(not_tls(b"\x16\x03\x01\x00\x05", true), None);
    }
}
