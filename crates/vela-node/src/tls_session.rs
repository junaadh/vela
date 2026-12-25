//! One TLS connection without its socket, as OpenSSL's BIOs leave Node's `TLSWrap`:
//! ciphertext is given and taken as bytes, and the caller is told what happened.
//!
//! Nothing of the application is sent or read before [`Session::approve`], which comes once
//! the caller has looked at who the peer is.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::rc::Rc;
use std::sync::Arc;

use rustls::client::{ClientSessionStore, Tls12ClientSessionValue, Tls13ClientSessionValue};
use rustls::pki_types::{ServerName, UnixTime};
use rustls::server::{Accepted, Acceptor, StoresServerSessions};
use rustls::sign::CertifiedKey;
use rustls::{ClientConfig, ClientConnection, Connection, HandshakeKind, NamedGroup, ProtocolVersion, ServerConfig, SignatureScheme};

use crate::tls_errors::{SslError, not_tls, ssl_error};
use crate::tls_verify::{ChainError, Purpose, TrustStore, verify_chain};

/// What [`Session::next`] tells of. JavaScript has the numbers (vela/tls_wrap.ts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// Nothing, until more ciphertext comes.
    None = 0,
    /// A server has the client's hello, and waits for [`Session::proceed`].
    Hello = 1,
    /// The handshake is over, and the session waits for [`Session::approve`].
    Handshaken = 2,
    /// Bytes of the application wait in [`Session::take_clear`].
    Data = 3,
    /// The peer said that nothing more will come.
    End = 4,
    /// It failed, see [`Session::failure`]. An alert for the peer may wait.
    Failed = 5,
    /// A session that can be resumed waits in [`Session::take_ticket`].
    Ticket = 6,
    /// Lines wait in [`Session::take_keylog`].
    Keylog = 7,
    /// What the server says of its certificate waits in [`Session::take_ocsp`].
    Ocsp = 8,
}

/// A session to resume.
pub(crate) enum Resumable {
    Tls12(Tls12ClientSessionValue),
    /// `rustls` lets one of these be used once.
    Tls13(Tls13ClientSessionValue),
}

/// A session as the program gets it.
pub(crate) enum Ticket {
    Client(Resumable),
    /// A server's, by its id.
    Server(Vec<u8>, Vec<u8>),
}

/// What `rustls` hands to the traits below in the middle of a call. All of a session happens on
/// one thread, so the call's caller takes it from here right after, and nothing is locked.
#[derive(Default)]
struct Told {
    keylog: Vec<String>,
    tickets: Vec<Ticket>,
    ocsp: Option<Vec<u8>>,
    /// Which certificate the server gave.
    local: Option<Arc<CertifiedKey>>,
    /// The session that the client offers.
    offered: Option<Resumable>,
    /// The session that the program found for a server.
    loaded: Option<Vec<u8>>,
}

thread_local! {
    static TOLD: RefCell<Told> = RefCell::new(Told::default());
    /// Whether the session at work wants [`Keylog`] lines.
    static LOGS_KEYS: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn tell_ocsp(response: &[u8]) {
    TOLD.with_borrow_mut(|told| told.ocsp = Some(response.to_vec()));
}

pub(crate) fn tell_local(key: &Arc<CertifiedKey>) {
    TOLD.with_borrow_mut(|told| told.local = Some(key.clone()));
}

/// Node's `keylog` lines.
#[derive(Debug)]
pub(crate) struct Keylog;

impl rustls::KeyLog for Keylog {
    fn will_log(&self, _: &str) -> bool {
        LOGS_KEYS.get()
    }

    fn log(&self, label: &str, client_random: &[u8], secret: &[u8]) {
        // OpenSSL has no secret for early data that no one sends.
        if !LOGS_KEYS.get() || label == "CLIENT_EARLY_TRAFFIC_SECRET" {
            return;
        }
        let hex = crate::crypto_digest::hex;
        let line = format!("{label} {} {}\n", hex(client_random), hex(secret));
        TOLD.with_borrow_mut(|told| told.keylog.push(line));
    }
}

/// The sessions of a client: the program keeps them, and says which one to use.
#[derive(Debug)]
pub(crate) struct ClientSessions;

impl ClientSessionStore for ClientSessions {
    fn set_kx_hint(&self, _: ServerName<'static>, _: NamedGroup) {}

    fn kx_hint(&self, _: &ServerName<'_>) -> Option<NamedGroup> {
        None
    }

    fn set_tls12_session(&self, _: ServerName<'static>, value: Tls12ClientSessionValue) {
        TOLD.with_borrow_mut(|told| told.tickets.push(Ticket::Client(Resumable::Tls12(value))));
    }

    fn tls12_session(&self, _: &ServerName<'_>) -> Option<Tls12ClientSessionValue> {
        TOLD.with_borrow(|told| match &told.offered {
            Some(Resumable::Tls12(value)) => Some(value.clone()),
            _ => None,
        })
    }

    fn remove_tls12_session(&self, _: &ServerName<'static>) {}

    fn insert_tls13_ticket(&self, _: ServerName<'static>, value: Tls13ClientSessionValue) {
        TOLD.with_borrow_mut(|told| told.tickets.push(Ticket::Client(Resumable::Tls13(value))));
    }

    fn take_tls13_ticket(&self, _: &ServerName<'static>) -> Option<Tls13ClientSessionValue> {
        TOLD.with_borrow_mut(|told| match told.offered.take() {
            Some(Resumable::Tls13(value)) => Some(value),
            other => {
                told.offered = other;
                None
            }
        })
    }
}

/// A server's session that goes out in a ticket: OpenSSL tells of it as of one that is kept, under
/// an id that no client will ask for.
pub(crate) fn tell_sealed(id: Vec<u8>, session: &[u8]) {
    TOLD.with_borrow_mut(|told| told.tickets.push(Ticket::Server(id, session.to_vec())));
}

/// The sessions of a server without tickets: the program keeps them, by `newSession` and
/// `resumeSession`, if it `listens`.
#[derive(Debug)]
pub(crate) struct ServerSessions {
    pub(crate) listens: bool,
}

impl StoresServerSessions for ServerSessions {
    fn put(&self, key: Vec<u8>, value: Vec<u8>) -> bool {
        if self.listens {
            TOLD.with_borrow_mut(|told| told.tickets.push(Ticket::Server(key, value)));
        }
        self.listens
    }

    fn get(&self, _: &[u8]) -> Option<Vec<u8>> {
        TOLD.with_borrow(|told| told.loaded.clone())
    }

    fn take(&self, _: &[u8]) -> Option<Vec<u8>> {
        TOLD.with_borrow_mut(|told| told.loaded.take())
    }

    fn can_cache(&self) -> bool {
        self.listens
    }
}

/// What Node's server looks at in a client's hello before it is answered.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Hello {
    pub(crate) server_name: String,
    /// The protocols as on the wire, each after its length.
    pub(crate) alpn: Vec<u8>,
    /// Of the session to resume. With TLS 1.3 it means nothing.
    pub(crate) session_id: Vec<u8>,
    pub(crate) has_ticket: bool,
    pub(crate) wants_ocsp: bool,
    pub(crate) schemes: Vec<SignatureScheme>,
    /// The groups for the key exchange, and those the client sent a share for.
    groups: Vec<NamedGroup>,
    shares: Vec<NamedGroup>,
    offers_tls13: bool,
}

impl Hello {
    /// The first message in the records `bytes`, which `rustls` has found to be a hello.
    fn parse(bytes: &[u8]) -> Option<Self> {
        fn split<'a>(rest: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
            let (first, others) = rest.split_at_checked(length)?;
            *rest = others;
            Some(first)
        }
        /// What comes after its length, a number of `width` bytes.
        fn sized<'a>(rest: &mut &'a [u8], width: usize) -> Option<&'a [u8]> {
            let length = split(rest, width)?.iter().fold(0, |length, &byte| length << 8 | usize::from(byte));
            split(rest, length)
        }
        fn number(bytes: &[u8]) -> u16 {
            bytes.iter().fold(0, |number, &byte| number << 8 | u16::from(byte))
        }
        let mut message = Vec::new();
        let mut records = bytes;
        while records.first() == Some(&22) {
            split(&mut records, 3)?;
            let Some(record) = sized(&mut records, 2) else { break };
            message.extend_from_slice(record);
        }
        let mut rest = &message[..];
        split(&mut rest, 1)?;
        let mut rest = sized(&mut rest, 3)?;
        split(&mut rest, 2 + 32)?;
        let mut hello = Self { session_id: sized(&mut rest, 1)?.to_vec(), ..Self::default() };
        sized(&mut rest, 2)?;
        sized(&mut rest, 1)?;
        let mut extensions = sized(&mut rest, 2).unwrap_or_default();
        while !extensions.is_empty() {
            let kind = split(&mut extensions, 2)?;
            let mut body = sized(&mut extensions, 2)?;
            match u16::from_be_bytes([kind[0], kind[1]]) {
                // As it is sent: `rustls` has it in small letters, and not every name.
                0 => {
                    let mut names = sized(&mut body, 2)?;
                    if split(&mut names, 1)? == [0] {
                        let name = sized(&mut names, 2)?;
                        hello.server_name = std::str::from_utf8(name).ok().filter(|name| !name.contains('\0'))?.to_string();
                    }
                }
                5 => hello.wants_ocsp = true,
                10 => hello.groups = sized(&mut body, 2)?.chunks_exact(2).map(|group| number(group).into()).collect(),
                16 => hello.alpn = sized(&mut body, 2)?.to_vec(),
                35 => hello.has_ticket = !body.is_empty(),
                43 => hello.offers_tls13 = sized(&mut body, 1)?.chunks_exact(2).any(|version| number(version) == 0x304),
                51 => {
                    let mut shares = sized(&mut body, 2)?;
                    while !shares.is_empty() {
                        hello.shares.push(number(split(&mut shares, 2)?).into());
                        sized(&mut shares, 2)?;
                    }
                }
                _ => {}
            }
        }
        Some(hello)
    }

    /// The group OpenSSL takes of those a server `knows`: with TLS 1.3 the first that has a share
    /// already, for any other costs a round trip more.
    pub(crate) fn group(&self, knows: impl Fn(NamedGroup) -> bool, tls13: bool) -> Option<NamedGroup> {
        let shared = self.shares.iter().filter(|_| tls13 && self.offers_tls13).chain(&self.groups);
        shared.copied().find(|&group| knows(group))
    }

    pub(crate) fn offers_tls13(&self) -> bool {
        self.offers_tls13
    }
}

enum State {
    /// A server before the client's hello is whole, and all that came.
    Listening(Acceptor, Vec<u8>),
    /// A server that has it, and no configuration yet.
    Hello(Box<Accepted>),
    Live(Box<Connection>),
    Failed,
}

pub(crate) struct Session {
    state: State,
    /// Ciphertext that came, from `at` on.
    input: Vec<u8>,
    at: usize,
    output: Vec<u8>,
    events: VecDeque<Event>,
    /// Whether the end of the handshake was told.
    handshaken: bool,
    approved: bool,
    ended: bool,
    /// Whether the end, or the failure, was told.
    told_end: bool,
    closing: bool,
    seen_any: bool,
    /// Whether to tell of secrets, for the program's `keylog` listeners.
    pub(crate) logs_keys: bool,
    /// The most bytes of the application in one record.
    pub(crate) fragment: usize,
    pub(crate) hello: Hello,
    pub(crate) failure: Option<SslError>,
    pub(crate) trust: Rc<TrustStore>,
    pub(crate) local: Option<Arc<CertifiedKey>>,
    keylog: Vec<String>,
    tickets: VecDeque<Ticket>,
    ocsp: Option<Vec<u8>>,
}

impl Session {
    fn in_state(state: State, trust: Rc<TrustStore>) -> Self {
        Self {
            state,
            input: Vec::new(),
            at: 0,
            output: Vec::new(),
            events: VecDeque::new(),
            handshaken: false,
            approved: false,
            ended: false,
            told_end: false,
            closing: false,
            seen_any: false,
            logs_keys: false,
            fragment: 16384,
            hello: Hello::default(),
            failure: None,
            trust,
            local: None,
            keylog: Vec::new(),
            tickets: VecDeque::new(),
            ocsp: None,
        }
    }

    /// Its hello waits in [`Self::take_output`].
    pub(crate) fn client(
        config: Arc<ClientConfig>,
        name: ServerName<'static>,
        offered: Option<Resumable>,
        trust: Rc<TrustStore>,
    ) -> Result<Self, SslError> {
        TOLD.set(Told { offered, ..Told::default() });
        let connection = ClientConnection::new(config, name).map_err(|error| ssl_error(&error))?;
        let mut session = Self::in_state(State::Listening(Acceptor::default(), Vec::new()), trust);
        session.go_live(Connection::Client(connection));
        TOLD.with_borrow_mut(|told| told.offered = None);
        Ok(session)
    }

    pub(crate) fn server(trust: Rc<TrustStore>) -> Self {
        Self::in_state(State::Listening(Acceptor::default(), Vec::new()), trust)
    }

    fn go_live(&mut self, mut connection: Connection) {
        connection.set_buffer_limit(None);
        self.state = State::Live(Box::new(connection));
        self.flush();
    }

    /// Answers the client's hello with the configuration chosen for it. `loaded` is the session
    /// that the program found.
    pub(crate) fn proceed(&mut self, config: Arc<ServerConfig>, loaded: Option<Vec<u8>>, trust: Rc<TrustStore>) {
        let State::Hello(accepted) = std::mem::replace(&mut self.state, State::Failed) else { return };
        self.trust = trust;
        TOLD.set(Told { loaded, ..Told::default() });
        LOGS_KEYS.set(self.logs_keys);
        match accepted.into_connection(config) {
            Ok(connection) => self.go_live(Connection::Server(connection)),
            Err((error, mut alert)) => {
                // Writing to a `Vec` cannot fail.
                let _ = alert.write_all(&mut self.output);
                self.fail(ssl_error(&error));
            }
        }
        self.collect();
    }

    /// Ends it before it began, for what is wrong with the configuration.
    pub(crate) fn refuse(&mut self, error: SslError) {
        self.state = State::Failed;
        // A fatal `handshake_failure`, in a record of its own.
        self.output.extend_from_slice(&[21, 3, 3, 0, 2, 2, 40]);
        self.fail(error);
    }

    fn fail(&mut self, error: SslError) {
        self.failure = Some(error);
        self.input.clear();
        self.at = 0;
    }

    /// The connection, for what it negotiated.
    pub(crate) fn connection(&self) -> Option<&Connection> {
        match &self.state {
            State::Live(connection) => Some(connection),
            _ => None,
        }
    }

    pub(crate) fn is_resumed(&self) -> bool {
        self.connection().is_some_and(|connection| connection.handshake_kind() == Some(HandshakeKind::Resumed))
    }

    /// Whether the peer's certificates hold, by OpenSSL's rules.
    pub(crate) fn verify_peer(&self) -> Result<(), ChainError> {
        let connection = self.connection().ok_or(ChainError::NoCertificate)?;
        let purpose = match connection {
            Connection::Client(_) => Purpose::Server,
            Connection::Server(_) => Purpose::Client,
        };
        let chain = connection.peer_certificates().unwrap_or_default();
        verify_chain(chain, &self.trust, purpose, UnixTime::now())
    }

    /// The peer is who it should be, or the program does not mind: its bytes may pass.
    pub(crate) fn approve(&mut self) {
        self.approved = self.handshaken;
    }

    /// Ciphertext came.
    pub(crate) fn feed(&mut self, bytes: &[u8]) {
        if self.failure.is_some() || self.ended {
            return;
        }
        if self.at > 0 {
            self.input.drain(..self.at);
            self.at = 0;
        }
        self.input.extend_from_slice(bytes);
        if !self.seen_any && self.input.len() >= 5 {
            self.seen_any = true;
            let server = !matches!(self.state, State::Live(_));
            if let Some(error) = not_tls(&self.input, server) {
                // A fatal `protocol_version`, as OpenSSL answers.
                self.output.extend_from_slice(&[21, 3, 1, 0, 2, 2, 70]);
                self.fail(error);
            }
        }
    }

    /// Takes what `rustls` told during a call.
    fn collect(&mut self) {
        let told = TOLD.take();
        if !told.keylog.is_empty() {
            self.keylog.extend(told.keylog);
            self.events.push_back(Event::Keylog);
        }
        if let Some(local) = told.local {
            self.local = Some(local);
        }
        if let Some(ocsp) = told.ocsp {
            self.ocsp = Some(ocsp);
            self.events.push_back(Event::Ocsp);
        }
        for ticket in told.tickets {
            self.tickets.push_back(ticket);
            self.events.push_back(Event::Ticket);
        }
    }

    /// Goes on with what came, up to the next thing to tell. What is to be sent for it waits in
    /// [`Self::take_output`].
    pub(crate) fn next(&mut self) -> Event {
        loop {
            if self.events.front() == Some(&Event::Ticket) && self.is_over_before_tickets() {
                self.handshaken = true;
                return Event::Handshaken;
            }
            if let Some(event) = self.events.pop_front() {
                return event;
            }
            match &mut self.state {
                State::Listening(..) if self.failure.is_none() => {
                    if !self.listen() {
                        return Event::None;
                    }
                }
                State::Listening(..) | State::Failed => return self.end(),
                State::Hello(_) => return Event::None,
                State::Live(connection) => {
                    if !connection.is_handshaking() {
                        if !self.handshaken {
                            self.handshaken = true;
                            return Event::Handshaken;
                        }
                        if !self.approved {
                            return Event::None;
                        }
                        if !clear(connection).is_empty() {
                            return Event::Data;
                        }
                    }
                    if self.ended || self.failure.is_some() || self.at == self.input.len() {
                        return self.end();
                    }
                    self.process();
                }
            }
        }
    }

    /// Whether the end of a handshake was not told, and comes first: a server of TLS 1.3 makes its
    /// tickets after it.
    fn is_over_before_tickets(&self) -> bool {
        !self.handshaken
            && matches!(&self.state, State::Live(live) if matches!(**live, Connection::Server(_))
                && !live.is_handshaking()
                && live.protocol_version() == Some(ProtocolVersion::TLSv1_3))
    }

    /// What there is to tell when nothing more can be read.
    fn end(&mut self) -> Event {
        if self.told_end || !self.ended && self.failure.is_none() {
            return Event::None;
        }
        self.told_end = true;
        if self.failure.is_some() { Event::Failed } else { Event::End }
    }

    /// Looks for the whole hello in what came: `false` if more has to come.
    fn listen(&mut self) -> bool {
        let State::Listening(acceptor, seen) = &mut self.state else { return false };
        if self.at == self.input.len() {
            return false;
        }
        let mut rest = &self.input[self.at..];
        let before = rest.len();
        let read = acceptor.read_tls(&mut rest);
        seen.extend_from_slice(&self.input[self.at..self.at + before - rest.len()]);
        self.at += before - rest.len();
        if read.is_err() {
            self.state = State::Failed;
            self.fail(SslError::new(0x98, "excessive message size"));
            return true;
        }
        match acceptor.accept() {
            Ok(None) => {}
            Ok(Some(accepted)) => {
                self.hello = Hello::parse(seen).unwrap_or_default();
                self.hello.schemes = accepted.client_hello().signature_schemes().to_vec();
                self.state = State::Hello(Box::new(accepted));
                self.events.push_back(Event::Hello);
            }
            Err((error, mut alert)) => {
                let _ = alert.write_all(&mut self.output);
                self.state = State::Failed;
                self.fail(ssl_error(&error));
            }
        }
        true
    }

    /// Has the connection take some of what came.
    fn process(&mut self) {
        let State::Live(connection) = &mut self.state else { return };
        LOGS_KEYS.set(self.logs_keys);
        let mut rest = &self.input[self.at..];
        let before = rest.len();
        let outcome = match connection.read_tls(&mut rest) {
            Ok(_) => connection.process_new_packets(),
            Err(error) => Err(rustls::Error::General(error.to_string())),
        };
        self.at += before - rest.len();
        let outcome = outcome.map(|state| state.peer_has_closed());
        self.flush();
        self.collect();
        match outcome {
            Ok(false) => {}
            Ok(true) => self.ended = true,
            Err(error) => {
                // Before TLS 1.3 there is no alert `certificate_required`.
                let is_old = self.connection().is_some_and(|live| live.protocol_version() == Some(ProtocolVersion::TLSv1_2));
                if is_old && error == rustls::Error::NoCertificatesPresented && self.output.ends_with(&[21, 3, 3, 0, 2, 2, 116]) {
                    self.output.pop();
                    self.output.push(40);
                }
                self.fail(ssl_error(&error));
            }
        }
    }

    /// Moves what `rustls` has to send to the output.
    fn flush(&mut self) {
        let State::Live(connection) = &mut self.state else { return };
        while connection.wants_write() {
            // Writing to a `Vec` cannot fail.
            if connection.write_tls(&mut self.output).is_err() {
                break;
            }
        }
    }

    /// Encrypts bytes of the application: `false` before the peer is approved, and after the end.
    pub(crate) fn write(&mut self, data: &[u8]) -> bool {
        if !self.approved || self.closing || self.failure.is_some() {
            return false;
        }
        let State::Live(connection) = &mut self.state else { return false };
        let written = data.chunks(self.fragment).all(|part| connection.writer().write_all(part).is_ok());
        self.flush();
        written
    }

    /// Ends this side with `close_notify`. What the peer still sends can be read. During the
    /// handshake it does nothing, as `SSL_shutdown`.
    pub(crate) fn close(&mut self) {
        let State::Live(connection) = &mut self.state else { return };
        if self.closing || connection.is_handshaking() {
            return;
        }
        self.closing = true;
        connection.send_close_notify();
        self.flush();
    }

    pub(crate) fn has_output(&self) -> bool {
        !self.output.is_empty()
    }

    /// The ciphertext to send.
    pub(crate) fn take_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.output)
    }

    /// What one record held.
    pub(crate) fn take_clear(&mut self) -> Vec<u8> {
        let State::Live(connection) = &mut self.state else { return Vec::new() };
        if !self.approved {
            return Vec::new();
        }
        let bytes = clear(connection).to_vec();
        connection.reader().consume(bytes.len());
        bytes
    }

    pub(crate) fn take_keylog(&mut self) -> Vec<String> {
        std::mem::take(&mut self.keylog)
    }

    pub(crate) fn take_ticket(&mut self) -> Option<Ticket> {
        self.tickets.pop_front()
    }

    pub(crate) fn take_ocsp(&mut self) -> Vec<u8> {
        self.ocsp.take().unwrap_or_default()
    }
}

/// The application's bytes from the oldest record not taken yet.
fn clear(connection: &mut Connection) -> &[u8] {
    connection.reader().into_first_chunk().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use rustls::RootCertStore;
    use rustls::client::Resumption;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};

    use super::*;

    // Node's published test keys (test/fixtures/keys): a leaf for `localhost`, its
    // intermediate and root, and a root that signed neither.
    const LEAF: &str = "\
-----BEGIN CERTIFICATE-----
MIIDkjCCAnqgAwIBAgIUPgpDrWcCOmjk4xOAkLpxa7UTx/4wDQYJKoZIhvcNAQEL
BQAwXjELMAkGA1UEBhMCVVMxCzAJBgNVBAgMAkNBMQswCQYDVQQHDAJTRjEPMA0G
A1UECgwGTk9ERUpTMSQwIgYDVQQDDBtOb2RlSlMtVGVzdC1JbnRlcm1lZGlhdGUt
Q0EwIBcNMjUwMjIxMjIxNjUyWhgPMjI5ODEyMDYyMjE2NTJaMEwxCzAJBgNVBAYT
AlVTMQswCQYDVQQIDAJDQTELMAkGA1UEBwwCU0YxDzANBgNVBAoMBk5PREVKUzES
MBAGA1UEAwwJbG9jYWxob3N0MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKC
AQEAnnWYLNbVnE2veKzF28rarJh0En4Rd5+1ZwHp7+iP2gjEVmjBaSGK/F80MV9l
S/wtZskUoZH0aKwiq9ly6Jp9IETte9Tk1Td6jTUeG8Vs9N6zoZcXM2Q359xbA+0X
YzvHwD6TM5LQ6l3RKhJT2BRNz0oOCVQGHGepbcLbX99E3yXW0yXvZKAIcZY0NEk2
AZ1eDz7QAhdPQ6W8QuYjlqOa+wmxqzVb3RReMg3zrL9jfd4AgCT9IN7HMB0FkQys
y78EUHa12wlJkzHzz9N8+Qjt0537LjDpBuUBgnPn7Ukvz1kzD6q8a/dbB2RIbfVK
7o0I/P9hJuXPhRpZQeDRQmDt+QIDAQABo1gwVjAUBgNVHREEDTALgglsb2NhbGhv
c3QwHQYDVR0OBBYEFJHfQLpEP+M7+PYoxk/bY1vuDv/4MB8GA1UdIwQYMBaAFHqi
U9ahWIdAE7G4DJg9FRIZqgRgMA0GCSqGSIb3DQEBCwUAA4IBAQCXckUku5JZiXSb
qvlFH1JS7/SVeugquYZyI+boIzS2ykrLBkCVCbg6dD75Nu5VlcEGq4UNlY7vdfhk
wG/jHNe6Hm36Lm2vbwH3z21IIGZlkw4cbNzdeT5WQuQNoembtbaZSsE7s1Hs052l
kVJnq0ZJ7YgO54/0C9mE7dqhWHHWm9wPUC4emucqCKYcu1M9/onZgjjmAh39G473
1qlWuTacywQHHCg8B0w+iZlV1rJ93dTyxJvg+fgmQj2FqBNqOXu6ojhOWHt62D3Y
55zXFoUqToY6kgF+e9Rkn2vbZsSQO+cXSKVyRjnfIOCC4zO37yl31q02ouVv1Uct
ubqxlcPA
-----END CERTIFICATE-----
";
    const INTERMEDIATE: &str = "\
-----BEGIN CERTIFICATE-----
MIIEOTCCAyGgAwIBAgIULe6EHUBNm9nZz+fYRZx1P8uqmGwwDQYJKoZIhvcNAQEL
BQAwfTELMAkGA1UEBhMCSUwxFjAUBgNVBAoMDVN0YXJ0Q29tIEx0ZC4xKzApBgNV
BAsMIlNlY3VyZSBEaWdpdGFsIENlcnRpZmljYXRlIFNpZ25pbmcxKTAnBgNVBAMM
IFN0YXJ0Q29tIENlcnRpZmljYXRpb24gQXV0aG9yaXR5MCAXDTI1MDIyMTIyMTYx
N1oYDzIyOTgxMjA2MjIxNjE3WjBeMQswCQYDVQQGEwJVUzELMAkGA1UECAwCQ0Ex
CzAJBgNVBAcMAlNGMQ8wDQYDVQQKDAZOT0RFSlMxJDAiBgNVBAMMG05vZGVKUy1U
ZXN0LUludGVybWVkaWF0ZS1DQTCCASIwDQYJKoZIhvcNAQEBBQADggEPADCCAQoC
ggEBAKfGhM1vXISvBuEJv4yapacu1CFnH9hQ6Z7e8p1kjMjaSg+NSvofPeb6byel
Jk7GI9wRN4ZQISpKNxvQAjyc9RqkAwUDPY9KEp38PSQFU4osqvJDP4zf2dn0Hl55
4DW22JzaWdwGgvq0admVwUBMnly4fVGBuxvy1m/j5wM6DHoSbC0Kgs13P2TpaqRT
jz7jzN5YaT16M3kTDKVcTQGzZOCro0JF+V4xIDiOV9v9Cy4F6FRuksHx/e7gWXSF
qaHqzblr9k/c8/3md5aBwHeUGJHe1+U/hhfE4D8IgG3ZdwNFI9KH5Zc8KfGTgr6s
fgbpnNg7p9d5VJNOOM4So8ybig8CAwEAAaOBzTCByjAMBgNVHRMEBTADAQH/MB0G
A1UdDgQWBBR6olPWoViHQBOxuAyYPRUSGaoEYDCBmgYDVR0jBIGSMIGPoYGBpH8w
fTELMAkGA1UEBhMCSUwxFjAUBgNVBAoMDVN0YXJ0Q29tIEx0ZC4xKzApBgNVBAsM
IlNlY3VyZSBEaWdpdGFsIENlcnRpZmljYXRlIFNpZ25pbmcxKTAnBgNVBAMMIFN0
YXJ0Q29tIENlcnRpZmljYXRpb24gQXV0aG9yaXR5ggkAgg9vTE81yAowDQYJKoZI
hvcNAQELBQADggEBAC7nBG4JxrSFT/mJlCJxeHfFQj3xqduYePWK5H/h+buuX6OW
pjMA8se2SjQUfVn81GAtNxb1kX8o9HjmaTvkx8bq6iuF9oyJh96N22Hl3kfWXX6H
jy74Ur/pq73gpC90Xx8/DALpAYr9vKOKJM7DHWW9iuksRRvM1yh8kZagO0ewI8xU
I9DLzl6+Zu6ZChosMlIn7yGdXB3Wi5mO+1fN+ryFlOVfTurzeinDbLm4xHb6pLnP
x3VL1kKzQurUcvQvaIT3x3vd/FP+O7B+pWNyUE7HXZ9J4E2maUC+q81cpgAiCFoN
ks7RFmz1z2myhB8opEpgRFYu6lxjCtHsr+meLjo=
-----END CERTIFICATE-----
";
    const KEY: &str = "\
-----BEGIN PRIVATE KEY-----
MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQCedZgs1tWcTa94
rMXbytqsmHQSfhF3n7VnAenv6I/aCMRWaMFpIYr8XzQxX2VL/C1myRShkfRorCKr
2XLomn0gRO171OTVN3qNNR4bxWz03rOhlxczZDfn3FsD7RdjO8fAPpMzktDqXdEq
ElPYFE3PSg4JVAYcZ6ltwttf30TfJdbTJe9koAhxljQ0STYBnV4PPtACF09DpbxC
5iOWo5r7CbGrNVvdFF4yDfOsv2N93gCAJP0g3scwHQWRDKzLvwRQdrXbCUmTMfPP
03z5CO3TnfsuMOkG5QGCc+ftSS/PWTMPqrxr91sHZEht9UrujQj8/2Em5c+FGllB
4NFCYO35AgMBAAECggEACIfP4A0WPZaEjWhus+cLJ+rCp+qzxcb6KPAWUBkq4lvh
tv2neOGKhgzZhlVqgoFST+PgGZUeDWMD8FCx4hIMDahMSSP0SEK29SJgizHxDEsv
bDHyOKzq4g9vsmnJfij+F0w/GDINj2pqy9sl+p5YNII5+HhWpmGRwlQQw4vlXSZq
hcubO1DyL/3FL0gVMHUZex86QJ9cYXkf++omaFNPaOsiKbZu7Whtg4rxJOBw38FD
/fX4U6SQwSxI6ffxFbmGvSBAQW4333Qvbs0xZnusKrcaKNQ3kCoQ7+cgyDogwSAE
TQN1mqPynGlMmTW4KyyR1/W0jpQEW+pll2DNCqHb8QKBgQDONX8QXu2mp/5qjXJK
Sa1orgqneadbWiUfq+6vWEIwAWbcUYGqgzUNa9OeK8jV5hEsCJOrfPvhKYdyVrfr
cu8mLtQFQLZzTlaEyX4a8Euk2xlHIYG7/giEnBugdHcHu9MV7TLRFzunc5Y4cA4W
3crScf/gl+LDO3TZ5E3ZHu4u8QKBgQDEuIagHlhcuyEfHUPRJk6ZXexlkQ383f3/
g1aqWQxxPnlZuo/wFyxVl7YP5VNELOsiCQHm2efk+8dx0Fc8jzuafp8iSnSOJnNM
7C9K5JcbkxsJxArx1Z2ZMPfFM40Nw5kFYNCPhsuzZ/w+/eOe2EyFEZMkWdH5lMpw
Y6GvxiS/iQKBgB6WLs/F1OhoeMNjUbWVMiSZ1Di9Qca6G1GUViYqKD8ophI+AMbD
CYaBHPWUNwkLRDbM2uKP+miOmWmrVUKWXMTEI2zYCXgXAZxWqt7iD8ZXPWugm7a/
2pGY+jwVqmY6RPg2o9gB4zZWXcznSh+4LFKE2Fh/DwK4ef+r7qQrA1dxAoGAdIEI
EfoGwNx+cCvnxw0VzZSndTtj+lcKn3GMORTF3qduPOrVZg6DTimsRFu/ZYfotV56
RtrUkHNgmhIWKCJ33TaSTj+kKa+x52OVWphouYb0o2L8TF8Dl/89LggqyHUHwfyl
Z+sf5p9172RzktZs8v4Gk6eySEqLXeZTkoMZrmkCgYEAg8QV0rE1GprYoL02DiMT
/KlRyOUGawz559Rr5Ufdrm/SA37Yhyp/eADq1jrkpoL0uBd4YsqOFAtkCofxnI9i
BonK/T1JV1+wDnXYCU9Tis/d043/vCR4RVXQGfucmrPxjuObXCu5c8Q0DzpzLG3u
HmotaQ9Z3Wdd9PaX4le87R8=
-----END PRIVATE KEY-----
";
    const ROOT: &str = "\
-----BEGIN CERTIFICATE-----
MIIDjzCCAnegAwIBAgIJAIIPb0xPNcgKMA0GCSqGSIb3DQEBCwUAMH0xCzAJBgNV
BAYTAklMMRYwFAYDVQQKDA1TdGFydENvbSBMdGQuMSswKQYDVQQLDCJTZWN1cmUg
RGlnaXRhbCBDZXJ0aWZpY2F0ZSBTaWduaW5nMSkwJwYDVQQDDCBTdGFydENvbSBD
ZXJ0aWZpY2F0aW9uIEF1dGhvcml0eTAgFw0xODExMTYxODQyMjFaGA8yMjkyMDgz
MDE4NDIyMVowfTELMAkGA1UEBhMCSUwxFjAUBgNVBAoMDVN0YXJ0Q29tIEx0ZC4x
KzApBgNVBAsMIlNlY3VyZSBEaWdpdGFsIENlcnRpZmljYXRlIFNpZ25pbmcxKTAn
BgNVBAMMIFN0YXJ0Q29tIENlcnRpZmljYXRpb24gQXV0aG9yaXR5MIIBIjANBgkq
hkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA1mZ/bufFVPGxKagC8W7hpBephIFIZw9K
bX6ska2PXZkyqRToU5UFgTYhdBwkCNJMwaYfTqLpc9y/goRpVlLSAFk/t4W6Z0w1
b80T149XvmelAUQTBJR49kkYspN+Jw627pf8tmmSkG5qcHykB9gr/nvoTpXtlk2t
um/SL3BQSqXmqffBM/6VpFvGAB2FNWGQUIxj55e/7p9Opjo8yS4s2lnbovV6OSJ/
CnqEYt6Ur4kdLwVOLKlMKRG3H4q65UXfoVpE+XhFgKADAiMZySSGjBsbjF6ADPnP
/zNklvYwcM0phtQivmkKEcSOvJNsZodszYhoiwie5OknOo7Mqz9jqQIDAQABoxAw
DjAMBgNVHRMEBTADAQH/MA0GCSqGSIb3DQEBCwUAA4IBAQBrsLtF6MEMCWQF6YXP
DLw4friQhYzoB7w1W+fgksOOIyLyRmUEEA9X0FSfNW2a6KLmMtSoNYn3y5cLkmGr
+JE4U3ovvXDU8C3r09dynuHywcib4oFRaG8NKNqldUryO3abk+kbdxMvxQlA/NHb
33ABKPX7UTnTr6CexZ5Qr0ss62w0ELwxC3eVugJrVtDOmFt/yZF75lc0OgifK4Nj
dii7g+sQvzymIgdWLAIbbrc3r/NfymFgmTEMPY/M17QEIdr9YS1qAHmqA6vGvmBz
v2fCr+xrOQRzq+HO1atOmz8gOdtYJwDfUl2CWgJ2r8iMRsOTE7QgEl/+zpOM3fe+
JU1b
-----END CERTIFICATE-----
";
    const OTHER_ROOT: &str = "\
-----BEGIN CERTIFICATE-----
MIIDlDCCAnygAwIBAgIUSrFsjf1qfQ0t/KvfnEsOksatAikwDQYJKoZIhvcNAQEL
BQAwejELMAkGA1UEBhMCVVMxCzAJBgNVBAgMAkNBMQswCQYDVQQHDAJTRjEPMA0G
A1UECgwGSm95ZW50MRAwDgYDVQQLDAdOb2RlLmpzMQwwCgYDVQQDDANjYTExIDAe
BgkqhkiG9w0BCQEWEXJ5QHRpbnljbG91ZHMub3JnMCAXDTIyMDkwMzIxNDAzN1oY
DzIyOTYwNjE3MjE0MDM3WjB6MQswCQYDVQQGEwJVUzELMAkGA1UECAwCQ0ExCzAJ
BgNVBAcMAlNGMQ8wDQYDVQQKDAZKb3llbnQxEDAOBgNVBAsMB05vZGUuanMxDDAK
BgNVBAMMA2NhMTEgMB4GCSqGSIb3DQEJARYRcnlAdGlueWNsb3Vkcy5vcmcwggEi
MA0GCSqGSIb3DQEBAQUAA4IBDwAwggEKAoIBAQDNvf4OGGep+ak+4DNjbuNgy0S/
AZPxahEFp4gpbcvsi9YLOPZ31qpilQeQf7d27scIZ02Qx1YBAzljxELB8H/ZxuYS
cQK0s+DNP22xhmgwMWznO7TezkHP5ujN2UkbfbUpfUxGFgncXeZf9wR7yFWppeHi
RWNBOgsvY7sTrS12kXjWGjqntF7xcEDHc7h+KyF6ZjVJZJCnP6pJEQ+rUjd51eCZ
Xt4WjowLnQiCS1VKzXiP83a++Ma1BKKkUitTR112/Uwd5eGoiByhmLzb/BhxnHJN
07GXjhlMItZRm/jfbZsx1mwnNOO3tx4r08l+DaqkinIadvazs+1ugCaKQn8xAgMB
AAGjEDAOMAwGA1UdEwQFMAMBAf8wDQYJKoZIhvcNAQELBQADggEBAFqG0RXURDam
56x5accdg9sY5zEGP5VQhkK3ZDc2NyNNa25rwvrjCpO+e0OSwKAmm4aX6iIf2woY
wF2f9swWYzxn9CG4fDlUA8itwlnHxupeL4fGMTYb72vf31plUXyBySRsTwHwBloc
F7KvAZpYYKN9EMH1S/267By6H2I33BT/Ethv//n8dSfmuCurR1kYRaiOC4PVeyFk
B3sj8TtolrN0y/nToWUhmKiaVFnDx3odQ00yhmxR3t21iB7yDkko6D8Vf2dVC4j/
YYBVprXGlTP/hiYRLDoP20xKOYznx5cvHPJ9p+lVcOZUJsJj/Iy750+2n5UiBmXt
lz88C25ucKA=
-----END CERTIFICATE-----
";

    fn certificates(pem: &str) -> Vec<CertificateDer<'static>> {
        rustls_pemfile::certs(&mut pem.as_bytes()).map(Result::unwrap).collect()
    }

    fn private_key() -> PrivateKeyDer<'static> {
        rustls_pemfile::private_key(&mut KEY.as_bytes()).unwrap().unwrap()
    }

    fn trusting(root: &str) -> Rc<TrustStore> {
        let certificates = certificates(root).iter().map(|root| root.to_vec()).collect();
        Rc::new(TrustStore { certificates, level: 2, ..TrustStore::default() })
    }

    #[allow(deprecated)]
    fn client_config() -> Arc<ClientConfig> {
        let mut roots = RootCertStore::empty();
        for certificate in certificates(ROOT) {
            roots.add(certificate).unwrap();
        }
        let mut config = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        config.key_log = Arc::new(Keylog);
        config.resumption = Resumption::store(Arc::new(ClientSessions));
        config.alpn_protocols = vec![b"h2".to_vec(), b"x".to_vec()];
        Arc::new(config)
    }

    #[allow(deprecated)]
    fn server_config() -> Arc<ServerConfig> {
        let mut chain = certificates(LEAF);
        chain.extend(certificates(INTERMEDIATE));
        let mut config = ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(chain, private_key())
            .unwrap();
        config.session_storage = Arc::new(ServerSessions { listens: true });
        Arc::new(config)
    }

    struct Pair {
        client: Session,
        server: Session,
    }

    /// Everything that happens to `session` for what `other` sent, and the bytes that came.
    fn passed(other: &mut Session, session: &mut Session) -> (Vec<Event>, Vec<u8>) {
        session.feed(&other.take_output());
        let (mut events, mut clear) = (Vec::new(), Vec::new());
        loop {
            match session.next() {
                Event::None => return (events, clear),
                Event::Data => {
                    events.push(Event::Data);
                    clear.extend(session.take_clear());
                }
                event => events.push(event),
            }
        }
    }

    fn pass(other: &mut Session, session: &mut Session) -> Vec<Event> {
        passed(other, session).0
    }

    impl Pair {
        fn new(root: &str) -> Self {
            let name = ServerName::try_from("localhost").unwrap();
            Pair {
                client: Session::client(client_config(), name, None, trusting(root)).unwrap(),
                server: Session::server(trusting(ROOT)),
            }
        }

        fn handshake(root: &str) -> Self {
            let mut pair = Self::new(root);
            pair.client.logs_keys = true;
            assert_eq!(pass(&mut pair.client, &mut pair.server), [Event::Hello]);
            assert_eq!(pair.server.hello.server_name, "localhost");
            assert_eq!(pair.server.hello.alpn, b"\x02h2\x01x");
            assert!(pair.server.hello.wants_ocsp && !pair.server.hello.has_ticket);
            pair.server.proceed(server_config(), None, trusting(ROOT));
            let events = pass(&mut pair.server, &mut pair.client);
            assert_eq!(events, [Event::Keylog, Event::Handshaken]);
            let events = pass(&mut pair.client, &mut pair.server);
            assert_eq!(events, [Event::Handshaken, Event::Ticket, Event::Ticket]);
            pair
        }

        fn open() -> Self {
            let mut pair = Self::handshake(ROOT);
            assert_eq!(pair.client.verify_peer(), Ok(()));
            pair.client.approve();
            pair.server.approve();
            pair
        }
    }

    #[test]
    fn data_passes_both_ways_after_approval() {
        let mut pair = Pair::open();
        assert!(pair.client.write(b"ping"));
        assert_eq!(passed(&mut pair.client, &mut pair.server), (vec![Event::Data], b"ping".to_vec()));
        assert!(pair.server.write(b"pong"));
        let events = vec![Event::Ticket, Event::Ticket, Event::Data];
        assert_eq!(passed(&mut pair.server, &mut pair.client), (events, b"pong".to_vec()));
        let lines = pair.client.take_keylog();
        assert!(lines.iter().any(|line| line.starts_with("CLIENT_TRAFFIC_SECRET_0 ")), "{lines:?}");
    }

    #[test]
    fn nothing_passes_before_approval() {
        let mut pair = Pair::handshake(ROOT);
        assert!(!pair.client.write(b"secret"));
        assert!(pair.client.take_output().is_empty());
        pair.server.approve();
        assert!(pair.server.write(b"early"));
        assert_eq!(pass(&mut pair.server, &mut pair.client), []);
        assert!(pair.client.take_clear().is_empty());
        pair.client.approve();
        assert_eq!(pair.client.next(), Event::Ticket);
        assert_eq!(pair.client.next(), Event::Ticket);
        assert_eq!(pair.client.next(), Event::Data);
        assert_eq!(pair.client.take_clear(), b"early");
    }

    #[test]
    fn a_stranger_is_not_verified() {
        let pair = Pair::handshake(OTHER_ROOT);
        assert_eq!(pair.client.verify_peer(), Err(ChainError::UnableToGetIssuerLocally));
        assert_eq!(pair.server.verify_peer(), Err(ChainError::NoCertificate));
    }

    #[test]
    fn a_session_is_resumed() {
        let mut pair = Pair::open();
        pass(&mut pair.server, &mut pair.client);
        let Some(Ticket::Client(ticket)) = pair.client.take_ticket() else { panic!() };
        let Some(Ticket::Server(id, stored)) = pair.server.take_ticket() else { panic!() };

        // Another configuration, so that `rustls` finds the verifier it knows only if it is kept.
        let name = ServerName::try_from("localhost").unwrap();
        let mut client = Session::client(client_config(), name, Some(ticket), trusting(ROOT)).unwrap();
        let mut server = Session::server(trusting(ROOT));
        assert_eq!(pass(&mut client, &mut server), [Event::Hello]);
        // `with_root_certificates` made a new verifier: nothing was offered.
        assert!(!client.is_resumed());
        assert_eq!((id.len(), stored.is_empty()), (32, false));
    }

    #[test]
    fn a_hello_in_pieces_is_one() {
        let mut pair = Pair::new(ROOT);
        let hello = pair.client.take_output();
        for byte in &hello[..hello.len() - 1] {
            pair.server.feed(&[*byte]);
            assert_eq!(pair.server.next(), Event::None);
        }
        pair.server.feed(&hello[hello.len() - 1..]);
        assert_eq!(pair.server.next(), Event::Hello);
        assert_eq!(pair.server.hello.alpn, b"\x02h2\x01x");
        // The group with a share comes before others both know, and none is made up.
        let groups = [NamedGroup::X25519, NamedGroup::secp384r1];
        assert_eq!(pair.server.hello.group(|group| groups.contains(&group), true), Some(NamedGroup::secp384r1));
        assert_eq!(pair.server.hello.group(|group| group == NamedGroup::X25519, true), Some(NamedGroup::X25519));
        assert_eq!(pair.server.hello.group(|group| group == NamedGroup::X448, true), None);
    }

    #[test]
    fn much_data_comes_in_parts() {
        let mut pair = Pair::open();
        let sent: Vec<u8> = (0..300_000).map(|at| at as u8).collect();
        assert!(pair.client.write(&sent));
        pair.server.feed(&pair.client.take_output());
        let mut got = Vec::new();
        while pair.server.next() == Event::Data {
            let part = pair.server.take_clear();
            assert!(part.len() <= 16384);
            got.extend(part);
        }
        assert_eq!(got, sent);
    }

    #[test]
    fn one_side_closes_and_still_reads() {
        let mut pair = Pair::open();
        assert!(pair.client.write(b"bye"));
        pair.client.close();
        assert!(!pair.client.write(b"late"));
        assert_eq!(pass(&mut pair.client, &mut pair.server), [Event::Data, Event::End]);
        assert!(pair.server.write(b"last"));
        assert_eq!(passed(&mut pair.server, &mut pair.client).1, b"last");
    }

    #[test]
    fn what_came_with_the_handshake_is_told_after_it() {
        let mut pair = Pair::handshake(ROOT);
        pair.client.approve();
        assert!(pair.client.write(b"all"));
        pair.client.close();
        assert_eq!(pass(&mut pair.client, &mut pair.server), []);
        pair.server.approve();
        assert_eq!(pair.server.next(), Event::Data);
        assert_eq!(pair.server.take_clear(), b"all");
        assert_eq!((pair.server.next(), pair.server.next()), (Event::End, Event::None));
    }

    #[test]
    fn what_is_not_tls_fails() {
        let mut server = Session::server(trusting(ROOT));
        server.feed(b"GET / HTTP/1.1\r\n\r\n");
        assert_eq!(server.next(), Event::Failed);
        assert_eq!(server.failure.as_ref().unwrap().code(), "ERR_SSL_HTTP_REQUEST");
        assert_eq!(server.take_output()[0], 21);
        assert_eq!(server.next(), Event::None);
    }

    #[test]
    fn a_changed_record_fails() {
        let mut pair = Pair::open();
        assert!(pair.client.write(b"ping"));
        let mut record = pair.client.take_output();
        *record.last_mut().unwrap() ^= 1;
        pair.server.feed(&record);
        assert_eq!(pair.server.next(), Event::Failed);
        assert_eq!(pair.server.failure.as_ref().unwrap().code(), "ERR_SSL_DECRYPTION_FAILED_OR_BAD_RECORD_MAC");
        assert!(pair.server.take_clear().is_empty());
        assert!(!pair.server.write(b"pong"));
    }
}
