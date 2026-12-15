//! Host functions for `node:net` (`vela:node/net`), backed by `std::net` and
//! `std::os::unix::net` with blocking I/O on `Resolver::spawn_blocking`.

use crate::{EINVAL, uv_error};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use vela_host::{Registry, Resolver};
use vela_vm::Cx;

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
}

enum ListenerKind {
    Tcp { listener: TcpListener, addr: SocketAddr },
    Unix { listener: UnixListener, path: String },
}

enum ClonedListener {
    Tcp(TcpListener),
    Unix(UnixListener),
}

static NEXT_ID: AtomicU32 = AtomicU32::new(1);
static SOCKETS: OnceLock<Mutex<HashMap<u32, StreamKind>>> = OnceLock::new();
static LISTENERS: OnceLock<Mutex<HashMap<u32, ListenerKind>>> = OnceLock::new();

fn sockets() -> &'static Mutex<HashMap<u32, StreamKind>> {
    SOCKETS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn listeners() -> &'static Mutex<HashMap<u32, ListenerKind>> {
    LISTENERS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn is_socket_open(id: u32) -> bool {
    sockets().lock().is_ok_and(|m| m.contains_key(&id))
}

fn is_listener_open(id: u32) -> bool {
    listeners().lock().is_ok_and(|m| m.contains_key(&id))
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
/// `vela:node/tls` can wrap it in a TLS session.
pub(crate) enum DetachedStream {
    Tcp(TcpStream),
    Unix(UnixStream),
}

pub(crate) fn take_stream(id: u32) -> Option<DetachedStream> {
    match sockets().lock().ok()?.remove(&id)? {
        StreamKind::Tcp(stream) => Some(DetachedStream::Tcp(stream)),
        StreamKind::Unix(stream) => Some(DetachedStream::Unix(stream)),
    }
}

fn insert_tcp_stream(stream: TcpStream) -> io::Result<(u32, String, String, f64, String, String, f64)> {
    let local = stream.local_addr().ok();
    let peer = stream.peer_addr().ok();
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut map) = sockets().lock() {
        map.insert(id, StreamKind::Tcp(stream));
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
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut map) = sockets().lock() {
        map.insert(id, StreamKind::Unix(stream));
    }
    Ok(id)
}

/// Result of connecting or accepting a socket:
/// `(errno, id, localAddr, localFamily, localPort, peerAddr, peerFamily, peerPort)`.
type SocketOpenResult = (f64, f64, String, String, f64, String, String, f64);

fn empty_open(errno: f64) -> SocketOpenResult {
    (errno, 0.0, String::new(), String::new(), 0.0, String::new(), String::new(), 0.0)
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
                            let actual = listener.local_addr().unwrap_or(addr);
                            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                            if let Ok(mut map) = listeners().lock() {
                                map.insert(id, ListenerKind::Tcp { listener, addr: actual });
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
                        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                        if let Ok(mut map) = listeners().lock() {
                            map.insert(id, ListenerKind::Unix { listener, path });
                        }
                        (0.0, f64::from(id))
                    }
                    Err(err) => (uv_errno(&err), 0.0),
                }
            })
        })
        .and_then(|module| {
            // Accept the next connection on `listenerId`.
            // Returns `(errno, socketId, localAddr, localFamily, localPort, peerAddr, peerFamily, peerPort)`.
            // When closed, returns `(0, 0, ...)`.
            module.async_function(
                "accept",
                |id: f64, resolver: Resolver<SocketOpenResult>| {
                    let key = id as u32;
                    let cloned = listeners().lock().ok().and_then(|m| match m.get(&key)? {
                        ListenerKind::Tcp { listener, .. } => {
                            listener.try_clone().ok().map(ClonedListener::Tcp)
                        }
                        ListenerKind::Unix { listener, .. } => {
                            listener.try_clone().ok().map(ClonedListener::Unix)
                        }
                    });
                    resolver.spawn_blocking(move || {
                        let Some(listener) = cloned else {
                            return Ok::<_, String>(empty_open(0.0));
                        };
                        if !is_listener_open(key) {
                            return Ok(empty_open(0.0));
                        }
                        match listener {
                            ClonedListener::Tcp(listener) => match listener.accept() {
                                Ok((stream, _)) => {
                                    if !is_listener_open(key) {
                                        drop(stream);
                                        return Ok(empty_open(0.0));
                                    }
                                    match insert_tcp_stream(stream) {
                                        Ok((sid, la, lf, lp, pa, pf, pp)) => {
                                            Ok((0.0, f64::from(sid), la, lf, lp, pa, pf, pp))
                                        }
                                        Err(err) => Ok(empty_open(uv_errno(&err))),
                                    }
                                }
                                Err(err) => {
                                    if !is_listener_open(key) {
                                        Ok(empty_open(0.0))
                                    } else {
                                        Ok(empty_open(uv_errno(&err)))
                                    }
                                }
                            },
                            ClonedListener::Unix(listener) => match listener.accept() {
                                Ok((stream, _)) => {
                                    if !is_listener_open(key) {
                                        drop(stream);
                                        return Ok(empty_open(0.0));
                                    }
                                    match insert_unix_stream(stream) {
                                        Ok(sid) => Ok((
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
                                    }
                                }
                                Err(err) => {
                                    if !is_listener_open(key) {
                                        Ok(empty_open(0.0))
                                    } else {
                                        Ok(empty_open(uv_errno(&err)))
                                    }
                                }
                            },
                        }
                    })
                },
            )
        })
        .and_then(|module| {
            module.function("hasListener", |_: &mut Cx, id: f64| -> bool {
                let id = id as u32;
                id != 0 && listeners().lock().ok().is_some_and(|map| map.contains_key(&id))
            })
        })
        .and_then(|module| {
            module.function("closeListener", |_: &mut Cx, id: f64| {
                let handle = listeners().lock().ok().and_then(|mut m| m.remove(&(id as u32)));
                if let Some(handle) = handle {
                    // Wake any thread blocked in `accept()` by making a throwaway loopback connection.
                    match handle {
                        ListenerKind::Tcp { addr, .. } => {
                            let wake_addr = if addr.ip().is_unspecified() {
                                if addr.is_ipv6() {
                                    SocketAddr::new(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST), addr.port())
                                } else {
                                    SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), addr.port())
                                }
                            } else {
                                addr
                            };
                            let _ = TcpStream::connect(wake_addr);
                        }
                        ListenerKind::Unix { path, .. } => {
                            let _ = UnixStream::connect(&path);
                            let _ = std::fs::remove_file(&path);
                        }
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
                |id: f64, resolver: Resolver<(f64, Vec<u8>)>| {
                    let key = id as u32;
                    let cloned = sockets()
                        .lock()
                        .ok()
                        .and_then(|m| m.get(&key).and_then(|s| s.try_clone().ok()));
                    resolver.spawn_blocking(move || {
                        let Some(mut stream) = cloned else {
                            return Ok::<_, String>((0.0, Vec::new()));
                        };
                        if !is_socket_open(key) {
                            return Ok((0.0, Vec::new()));
                        }
                        let mut buf = vec![0u8; 64 * 1024];
                        let res = match &mut stream {
                            StreamKind::Tcp(s) => s.read(&mut buf),
                            StreamKind::Unix(s) => s.read(&mut buf),
                        };
                        match res {
                            Ok(0) => Ok((0.0, Vec::new())),
                            Ok(n) => {
                                buf.truncate(n);
                                Ok((0.0, buf))
                            }
                            Err(err) => {
                                if !is_socket_open(key) {
                                    Ok((0.0, Vec::new()))
                                } else {
                                    Ok((uv_errno(&err), Vec::new()))
                                }
                            }
                        }
                    })
                },
            )
        })
        .and_then(|module| {
            module.async_function(
                "writeSocket",
                |id: f64, data: Vec<u8>, resolver: Resolver<f64>| {
                    let key = id as u32;
                    let cloned = sockets()
                        .lock()
                        .ok()
                        .and_then(|m| m.get(&key).and_then(|s| s.try_clone().ok()));
                    resolver.spawn_blocking(move || {
                        let Some(mut stream) = cloned else {
                            return Ok::<_, String>(f64::from(uv_error(EINVAL).0));
                        };
                        let res = match &mut stream {
                            StreamKind::Tcp(s) => s.write_all(&data),
                            StreamKind::Unix(s) => s.write_all(&data),
                        };
                        match res {
                            Ok(()) => Ok(0.0),
                            Err(err) => Ok(uv_errno(&err)),
                        }
                    })
                },
            )
        })
        .and_then(|module| {
            // Same write as `writeSocket`, on this thread. `writeBuffer` has to
            // finish before it returns: the caller treats a 0 queue as flushed.
            module.function("writeSocketSync", |_: &mut Cx, id: f64, data: Vec<u8>| -> f64 {
                let key = id as u32;
                let cloned = sockets()
                    .lock()
                    .ok()
                    .and_then(|m| m.get(&key).and_then(|s| s.try_clone().ok()));
                let Some(mut stream) = cloned else {
                    return f64::from(uv_error(EINVAL).0);
                };
                let res = match &mut stream {
                    StreamKind::Tcp(s) => s.write_all(&data),
                    StreamKind::Unix(s) => s.write_all(&data),
                };
                match res {
                    Ok(()) => 0.0,
                    Err(err) => uv_errno(&err),
                }
            })
        })
        .and_then(|module| {
            module.async_function("shutdownSocket", |id: f64, resolver: Resolver<f64>| {
                let key = id as u32;
                let cloned = sockets()
                    .lock()
                    .ok()
                    .and_then(|m| m.get(&key).and_then(|s| s.try_clone().ok()));
                resolver.spawn_blocking(move || {
                    let Some(stream) = cloned else {
                        return Ok::<_, String>(0.0);
                    };
                    let res = match stream {
                        StreamKind::Tcp(s) => s.shutdown(Shutdown::Write),
                        StreamKind::Unix(s) => s.shutdown(Shutdown::Write),
                    };
                    match res {
                        Ok(()) => Ok(0.0),
                        Err(err) => Ok(uv_errno(&err)),
                    }
                })
            })
        })
        .and_then(|module| {
            module.function("closeSocket", |_: &mut Cx, id: f64| {
                let handle = sockets().lock().ok().and_then(|mut m| m.remove(&(id as u32)));
                if let Some(handle) = handle {
                    match handle {
                        StreamKind::Tcp(s) => {
                            let _ = s.shutdown(Shutdown::Both);
                        }
                        StreamKind::Unix(s) => {
                            let _ = s.shutdown(Shutdown::Both);
                        }
                    }
                }
            })
        })
        .and_then(|module| {
            module.function("setNoDelay", |_: &mut Cx, id: f64, enable: bool| -> f64 {
                if let Ok(map) = sockets().lock()
                    && let Some(StreamKind::Tcp(s)) = map.get(&(id as u32))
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
