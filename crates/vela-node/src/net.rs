//! Host functions for `node:net` (`vela:node/net`), backed by non-blocking `std::net`
//! and `std::os::unix::net` multiplexed on `vela_sys::reactor` (`kqueue`/`epoll`), with
//! `Typed<u8>` / `TypedArray<u8>` zero-boxing byte transfer.

use crate::{EINVAL, uv_error};
use std::collections::HashMap;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use vela_host::{DetachedResolver, Registry, Resolver, Typed};
use vela_sys::reactor::{self, Interest};
use vela_vm::{Cx, Throw, TypedArray};

enum StreamKind {
    Tcp(TcpStream),
    Unix(UnixStream),
}

impl StreamKind {
    fn try_clone(&self) -> io::Result<Self> {
        match self {
            Self::Tcp(s) => s.try_clone().map(Self::Tcp),
            Self::Unix(s) => s.try_clone().map(Self::Unix),
        }
    }

    fn as_raw_fd(&self) -> i32 {
        match self {
            Self::Tcp(s) => s.as_raw_fd(),
            Self::Unix(s) => s.as_raw_fd(),
        }
    }

    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(s) => s.read(buf),
            Self::Unix(s) => s.read(buf),
        }
    }

    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(s) => s.write(buf),
            Self::Unix(s) => s.write(buf),
        }
    }

    fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        match self {
            Self::Tcp(s) => s.shutdown(how),
            Self::Unix(s) => s.shutdown(how),
        }
    }
}

struct StreamEntry {
    kind: StreamKind,
    wait_fds: Vec<i32>,
}

enum ListenerKind {
    Tcp(TcpListener),
    Unix { listener: UnixListener, path: String },
}

struct ListenerEntry {
    kind: ListenerKind,
    wait_fds: Vec<i32>,
}

enum ClonedListener {
    Tcp(TcpListener),
    Unix(UnixListener),
}

impl ClonedListener {
    fn as_raw_fd(&self) -> i32 {
        match self {
            Self::Tcp(l) => l.as_raw_fd(),
            Self::Unix(l) => l.as_raw_fd(),
        }
    }
}

static NEXT_ID: AtomicU32 = AtomicU32::new(1);
static SOCKETS: OnceLock<Mutex<HashMap<u32, StreamEntry>>> = OnceLock::new();
static LISTENERS: OnceLock<Mutex<HashMap<u32, ListenerEntry>>> = OnceLock::new();

fn sockets() -> &'static Mutex<HashMap<u32, StreamEntry>> {
    SOCKETS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn listeners() -> &'static Mutex<HashMap<u32, ListenerEntry>> {
    LISTENERS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn is_socket_open(id: u32) -> bool {
    sockets().lock().is_ok_and(|m| m.contains_key(&id))
}

fn is_listener_open(id: u32) -> bool {
    listeners().lock().is_ok_and(|m| m.contains_key(&id))
}

fn track_socket_wait_fd(key: u32, fd: i32) -> bool {
    let Ok(mut map) = sockets().lock() else { return false };
    let Some(entry) = map.get_mut(&key) else { return false };
    if !entry.wait_fds.contains(&fd) {
        entry.wait_fds.push(fd);
    }
    true
}

fn untrack_socket_wait_fd(key: u32, fd: i32) {
    if let Ok(mut map) = sockets().lock()
        && let Some(entry) = map.get_mut(&key)
    {
        entry.wait_fds.retain(|&f| f != fd);
    }
}

fn track_listener_wait_fd(key: u32, fd: i32) -> bool {
    let Ok(mut map) = listeners().lock() else { return false };
    let Some(entry) = map.get_mut(&key) else { return false };
    if !entry.wait_fds.contains(&fd) {
        entry.wait_fds.push(fd);
    }
    true
}

fn untrack_listener_wait_fd(key: u32, fd: i32) {
    if let Ok(mut map) = listeners().lock()
        && let Some(entry) = map.get_mut(&key)
    {
        entry.wait_fds.retain(|&f| f != fd);
    }
}

pub(crate) fn uv_errno(err: &io::Error) -> f64 {
    f64::from(uv_error(err.raw_os_error().unwrap_or(EINVAL)).0)
}

pub(crate) fn family_name(addr: &SocketAddr) -> String {
    if addr.is_ipv6() {
        "IPv6".to_string()
    } else {
        "IPv4".to_string()
    }
}

/// Detaches the underlying TCP or Unix stream from a `vela:node/net` socket handle so
/// `vela:node/tls` can wrap it in a TLS session (restoring blocking mode for `rustls`).
pub(crate) enum DetachedStream {
    Tcp(TcpStream),
    Unix(UnixStream),
}

pub(crate) fn take_stream(id: u32) -> Option<DetachedStream> {
    let entry = sockets().lock().ok()?.remove(&id)?;
    for fd in entry.wait_fds {
        reactor::cancel(fd);
    }
    match entry.kind {
        StreamKind::Tcp(stream) => {
            let _ = stream.set_nonblocking(false);
            Some(DetachedStream::Tcp(stream))
        }
        StreamKind::Unix(stream) => {
            let _ = stream.set_nonblocking(false);
            Some(DetachedStream::Unix(stream))
        }
    }
}

fn insert_tcp_stream(stream: TcpStream) -> io::Result<(u32, String, String, f64, String, String, f64)> {
    let _ = stream.set_nonblocking(true);
    let local = stream.local_addr().ok();
    let peer = stream.peer_addr().ok();
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut map) = sockets().lock() {
        map.insert(id, StreamEntry { kind: StreamKind::Tcp(stream), wait_fds: Vec::new() });
    }
    let (la, lf, lp) = match local {
        Some(a) => (a.ip().to_string(), family_name(&a), f64::from(a.port())),
        None => (String::new(), String::new(), 0.0),
    };
    let (pa, pf, pp) = match peer {
        Some(a) => (a.ip().to_string(), family_name(&a), f64::from(a.port())),
        None => (String::new(), String::new(), 0.0),
    };
    Ok((id, la, lf, lp, pa, pf, pp))
}

fn insert_unix_stream(stream: UnixStream) -> io::Result<u32> {
    let _ = stream.set_nonblocking(true);
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut map) = sockets().lock() {
        map.insert(id, StreamEntry { kind: StreamKind::Unix(stream), wait_fds: Vec::new() });
    }
    Ok(id)
}

/// Result of connecting or accepting a socket:
/// `(errno, id, localAddr, localFamily, localPort, peerAddr, peerFamily, peerPort)`.
type SocketOpenResult = (f64, f64, String, String, f64, String, String, f64);

fn empty_open(errno: f64) -> SocketOpenResult {
    (errno, 0.0, String::new(), String::new(), 0.0, String::new(), String::new(), 0.0)
}

fn drive_accept(key: u32, listener: ClonedListener, resolver: DetachedResolver<SocketOpenResult>) {
    let fd = listener.as_raw_fd();
    untrack_listener_wait_fd(key, fd);
    loop {
        if !is_listener_open(key) {
            resolver.resolve(empty_open(0.0));
            return;
        }
        let outcome = match &listener {
            ClonedListener::Tcp(l) => l.accept().map(|(s, _)| insert_tcp_stream(s)),
            ClonedListener::Unix(l) => l.accept().map(|(s, _)| {
                insert_unix_stream(s).map(|sid| {
                    (sid, String::new(), String::new(), 0.0, String::new(), String::new(), 0.0)
                })
            }),
        };
        match outcome {
            Ok(Ok((sid, la, lf, lp, pa, pf, pp))) => {
                if !is_listener_open(key) {
                    let _ = sockets().lock().ok().and_then(|mut m| m.remove(&sid));
                    resolver.resolve(empty_open(0.0));
                    return;
                }
                resolver.resolve((0.0, f64::from(sid), la, lf, lp, pa, pf, pp));
                return;
            }
            Ok(Err(err)) => {
                resolver.resolve(empty_open(uv_errno(&err)));
                return;
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                if !track_listener_wait_fd(key, fd) {
                    resolver.resolve(empty_open(0.0));
                    return;
                }
                let wait_res = reactor::wait(
                    fd,
                    Interest::Read,
                    Box::new(move || drive_accept(key, listener, resolver)),
                );
                if wait_res.is_err() {
                    untrack_listener_wait_fd(key, fd);
                }
                return;
            }
            Err(err) => {
                if !is_listener_open(key) {
                    resolver.resolve(empty_open(0.0));
                } else {
                    resolver.resolve(empty_open(uv_errno(&err)));
                }
                return;
            }
        }
    }
}

fn drive_read(key: u32, mut stream: StreamKind, resolver: DetachedResolver<(f64, Typed<u8>)>) {
    let fd = stream.as_raw_fd();
    untrack_socket_wait_fd(key, fd);
    let mut buf = [0u8; 64 * 1024];
    loop {
        if !is_socket_open(key) {
            resolver.resolve((0.0, Typed(Vec::new())));
            return;
        }
        match stream.read(&mut buf) {
            Ok(0) => {
                resolver.resolve((0.0, Typed(Vec::new())));
                return;
            }
            Ok(n) => {
                resolver.resolve((0.0, Typed(buf[..n].to_vec())));
                return;
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                if !track_socket_wait_fd(key, fd) {
                    resolver.resolve((0.0, Typed(Vec::new())));
                    return;
                }
                let wait_res = reactor::wait(
                    fd,
                    Interest::Read,
                    Box::new(move || drive_read(key, stream, resolver)),
                );
                if wait_res.is_err() {
                    untrack_socket_wait_fd(key, fd);
                }
                return;
            }
            Err(err) => {
                if !is_socket_open(key) {
                    resolver.resolve((0.0, Typed(Vec::new())));
                } else {
                    resolver.resolve((uv_errno(&err), Typed(Vec::new())));
                }
                return;
            }
        }
    }
}

fn drive_write(
    key: u32,
    mut stream: StreamKind,
    data: Vec<u8>,
    mut offset: usize,
    resolver: DetachedResolver<f64>,
) {
    let fd = stream.as_raw_fd();
    untrack_socket_wait_fd(key, fd);
    while offset < data.len() {
        match stream.write(&data[offset..]) {
            Ok(0) => {
                resolver.resolve(uv_errno(&io::Error::from(ErrorKind::WriteZero)));
                return;
            }
            Ok(n) => offset += n,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                if !track_socket_wait_fd(key, fd) {
                    resolver.resolve(f64::from(uv_error(EINVAL).0));
                    return;
                }
                let wait_res = reactor::wait(
                    fd,
                    Interest::Write,
                    Box::new(move || drive_write(key, stream, data, offset, resolver)),
                );
                if wait_res.is_err() {
                    untrack_socket_wait_fd(key, fd);
                }
                return;
            }
            Err(err) => {
                resolver.resolve(uv_errno(&err));
                return;
            }
        }
    }
    resolver.resolve(0.0);
}

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/net")
        .function("isIP", |_: &mut Cx, input: String| -> f64 {
            match input.parse::<IpAddr>() {
                Ok(IpAddr::V4(_)) => 4.0,
                Ok(IpAddr::V6(_)) => 6.0,
                Err(_) => 0.0,
            }
        })
        .and_then(|module| {
            // Listen on TCP `host:port`. Returns `(errno, listenerId, address, family, port)`.
            module.function(
                "listenTcp",
                |_: &mut Cx, host: String, port: f64| -> (f64, f64, String, String, f64) {
                    let bind_host = if host.is_empty() { "0.0.0.0" } else { host.as_str() };
                    let p = port as u16;
                    let resolved = if let Ok(ip) = bind_host.parse::<IpAddr>() {
                        Ok(SocketAddr::new(ip, p))
                    } else {
                        (bind_host, p)
                            .to_socket_addrs()
                            .and_then(|mut it| it.next().ok_or_else(|| io::Error::from_raw_os_error(EINVAL)))
                    };
                    let addr = match resolved {
                        Ok(a) => a,
                        Err(err) => return (uv_errno(&err), 0.0, String::new(), String::new(), 0.0),
                    };
                    match TcpListener::bind(addr) {
                        Ok(listener) => {
                            let _ = listener.set_nonblocking(true);
                            let actual = listener.local_addr().unwrap_or(addr);
                            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                            if let Ok(mut map) = listeners().lock() {
                                map.insert(
                                    id,
                                    ListenerEntry {
                                        kind: ListenerKind::Tcp(listener),
                                        wait_fds: Vec::new(),
                                    },
                                );
                            }
                            (
                                0.0,
                                f64::from(id),
                                actual.ip().to_string(),
                                family_name(&actual),
                                f64::from(actual.port()),
                            )
                        }
                        Err(err) => (uv_errno(&err), 0.0, String::new(), String::new(), 0.0),
                    }
                },
            )
        })
        .and_then(|module| {
            // Listen on Unix domain socket `path`. Returns `(errno, listenerId)`.
            module.function("listenUnix", |_: &mut Cx, path: String| -> (f64, f64) {
                match UnixListener::bind(&path) {
                    Ok(listener) => {
                        let _ = listener.set_nonblocking(true);
                        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                        if let Ok(mut map) = listeners().lock() {
                            map.insert(
                                id,
                                ListenerEntry {
                                    kind: ListenerKind::Unix { listener, path },
                                    wait_fds: Vec::new(),
                                },
                            );
                        }
                        (0.0, f64::from(id))
                    }
                    Err(err) => (uv_errno(&err), 0.0),
                }
            })
        })
        .and_then(|module| {
            // Accept the next connection on `listenerId` via the non-blocking reactor.
            module.async_function("accept", |id: f64, resolver: Resolver<SocketOpenResult>| {
                let key = id as u32;
                let cloned = listeners().lock().ok().and_then(|m| match &m.get(&key)?.kind {
                    ListenerKind::Tcp(listener) => listener.try_clone().ok().map(ClonedListener::Tcp),
                    ListenerKind::Unix { listener, .. } => listener.try_clone().ok().map(ClonedListener::Unix),
                });
                let Some(listener) = cloned else {
                    resolver.resolve(empty_open(0.0));
                    return;
                };
                drive_accept(key, listener, resolver.detached());
            })
        })
        .and_then(|module| {
            module.function("hasListener", |_: &mut Cx, id: f64| -> bool {
                let id = id as u32;
                id != 0 && listeners().lock().ok().is_some_and(|map| map.contains_key(&id))
            })
        })
        .and_then(|module| {
            module.function("closeListener", |_: &mut Cx, id: f64| {
                let entry = listeners().lock().ok().and_then(|mut m| m.remove(&(id as u32)));
                if let Some(entry) = entry {
                    for fd in entry.wait_fds {
                        reactor::cancel(fd);
                    }
                    if let ListenerKind::Unix { path, .. } = entry.kind {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            })
        })
        .and_then(|module| {
            module.async_function(
                "connectTcp",
                |host: String, port: f64, resolver: Resolver<SocketOpenResult>| {
                    resolver.spawn_blocking(move || {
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
                                Err(err) => return Ok::<_, String>(empty_open(uv_errno(&err))),
                            }
                        };
                        if addrs.is_empty() {
                            return Ok(empty_open(f64::from(uv_error(EINVAL).0)));
                        }
                        let mut last_err = None;
                        for addr in addrs {
                            match TcpStream::connect(addr) {
                                Ok(stream) => match insert_tcp_stream(stream) {
                                    Ok((sid, la, lf, lp, pa, pf, pp)) => {
                                        return Ok((0.0, f64::from(sid), la, lf, lp, pa, pf, pp));
                                    }
                                    Err(err) => return Ok(empty_open(uv_errno(&err))),
                                },
                                Err(err) => last_err = Some(err),
                            }
                        }
                        let err = last_err.unwrap_or_else(|| io::Error::from_raw_os_error(EINVAL));
                        Ok(empty_open(uv_errno(&err)))
                    })
                },
            )
        })
        .and_then(|module| {
            module.async_function(
                "connectUnix",
                |path: String, resolver: Resolver<SocketOpenResult>| {
                    resolver.spawn_blocking(move || match UnixStream::connect(&path) {
                        Ok(stream) => match insert_unix_stream(stream) {
                            Ok(sid) => Ok::<_, String>((
                                0.0,
                                f64::from(sid),
                                String::new(),
                                String::new(),
                                0.0,
                                String::new(),
                                String::new(),
                                0.0,
                            )),
                            Err(err) => Ok(empty_open(uv_errno(&err))),
                        },
                        Err(err) => Ok(empty_open(uv_errno(&err))),
                    })
                },
            )
        })
        .and_then(|module| {
            module.async_function(
                "readSocket",
                |id: f64, resolver: Resolver<(f64, Typed<u8>)>| {
                    let key = id as u32;
                    let cloned = sockets()
                        .lock()
                        .ok()
                        .and_then(|m| m.get(&key).and_then(|e| e.kind.try_clone().ok()));
                    let Some(stream) = cloned else {
                        resolver.resolve((0.0, Typed(Vec::new())));
                        return;
                    };
                    drive_read(key, stream, resolver.detached());
                },
            )
        })
        .and_then(|module| {
            module.async_function(
                "writeSocket",
                |id: f64, data: Typed<u8>, resolver: Resolver<f64>| {
                    let key = id as u32;
                    let cloned = sockets()
                        .lock()
                        .ok()
                        .and_then(|m| m.get(&key).and_then(|e| e.kind.try_clone().ok()));
                    let Some(stream) = cloned else {
                        resolver.resolve(f64::from(uv_error(EINVAL).0));
                        return;
                    };
                    drive_write(key, stream, data.0, 0, resolver.detached());
                },
            )
        })
        .and_then(|module| {
            // Same write as `writeSocket`, on this thread with zero-copy slice access.
            module.function(
                "writeSocketSync",
                |cx: &mut Cx, id: f64, data: TypedArray<u8>| -> Result<f64, Throw> {
                    let key = id as u32;
                    let cloned = sockets()
                        .lock()
                        .ok()
                        .and_then(|m| m.get(&key).and_then(|e| e.kind.try_clone().ok()));
                    let Some(mut stream) = cloned else {
                        return Ok(f64::from(uv_error(EINVAL).0));
                    };
                    let slice = cx.slice(data)?;
                    let mut offset = 0usize;
                    while offset < slice.len() {
                        match stream.write(&slice[offset..]) {
                            Ok(0) => return Ok(uv_errno(&io::Error::from(ErrorKind::WriteZero))),
                            Ok(n) => offset += n,
                            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                                if let Err(perr) = reactor::poll_writable(stream.as_raw_fd()) {
                                    return Ok(uv_errno(&perr));
                                }
                            }
                            Err(err) => return Ok(uv_errno(&err)),
                        }
                    }
                    Ok(0.0)
                },
            )
        })
        .and_then(|module| {
            module.async_function("shutdownSocket", |id: f64, resolver: Resolver<f64>| {
                let key = id as u32;
                let cloned = sockets()
                    .lock()
                    .ok()
                    .and_then(|m| m.get(&key).and_then(|e| e.kind.try_clone().ok()));
                let Some(stream) = cloned else {
                    resolver.resolve(0.0);
                    return;
                };
                match stream.shutdown(Shutdown::Write) {
                    Ok(()) => resolver.resolve(0.0),
                    Err(err) => resolver.resolve(uv_errno(&err)),
                }
            })
        })
        .and_then(|module| {
            module.function("closeSocket", |_: &mut Cx, id: f64| {
                let entry = sockets().lock().ok().and_then(|mut m| m.remove(&(id as u32)));
                if let Some(entry) = entry {
                    let _ = entry.kind.shutdown(Shutdown::Both);
                    for fd in entry.wait_fds {
                        reactor::cancel(fd);
                    }
                }
            })
        })
        .and_then(|module| {
            module.function("setNoDelay", |_: &mut Cx, id: f64, enable: bool| -> f64 {
                if let Ok(map) = sockets().lock()
                    && let Some(StreamEntry { kind: StreamKind::Tcp(s), .. }) = map.get(&(id as u32))
                {
                    return match s.set_nodelay(enable) {
                        Ok(()) => 0.0,
                        Err(err) => uv_errno(&err),
                    };
                }
                0.0
            })
        })
        .expect("vela:node/net registers once");
}
