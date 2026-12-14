//! Host functions for `node:net` (`vela:node/net`), backed by `std::net` and
//! `std::os::unix::net` with blocking I/O on `Resolver::spawn_blocking`.

use crate::{EINVAL, uv_error};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use vela_host::{Registry, Resolver};
use vela_vm::Cx;

enum StreamKind {
    Tcp {
        reader: Mutex<Option<TcpStream>>,
        writer: Mutex<Option<TcpStream>>,
    },
    Unix {
        reader: Mutex<Option<UnixStream>>,
        writer: Mutex<Option<UnixStream>>,
    },
}

struct SocketHandle {
    kind: StreamKind,
    closed: AtomicBool,
}

enum ListenerKind {
    Tcp {
        listener: TcpListener,
        addr: SocketAddr,
    },
    Unix {
        listener: UnixListener,
        path: String,
    },
}

struct ListenerHandle {
    kind: ListenerKind,
    closed: AtomicBool,
}

static NEXT_ID: AtomicU32 = AtomicU32::new(1);
static SOCKETS: OnceLock<Mutex<HashMap<u32, Arc<SocketHandle>>>> = OnceLock::new();
static LISTENERS: OnceLock<Mutex<HashMap<u32, Arc<ListenerHandle>>>> = OnceLock::new();

fn sockets() -> &'static Mutex<HashMap<u32, Arc<SocketHandle>>> {
    SOCKETS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn listeners() -> &'static Mutex<HashMap<u32, Arc<ListenerHandle>>> {
    LISTENERS.get_or_init(|| Mutex::new(HashMap::new()))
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
    let handle = sockets().lock().ok()?.remove(&id)?;
    handle.closed.store(true, Ordering::Release);
    match &handle.kind {
        StreamKind::Tcp { reader, writer } => {
            if let Ok(mut w) = writer.lock()
                && let Some(stream) = w.take()
            {
                if let Ok(mut r) = reader.try_lock() {
                    let _ = r.take();
                }
                return Some(DetachedStream::Tcp(stream));
            }
            if let Ok(mut r) = reader.lock()
                && let Some(stream) = r.take()
            {
                return Some(DetachedStream::Tcp(stream));
            }
        }
        StreamKind::Unix { reader, writer } => {
            if let Ok(mut w) = writer.lock()
                && let Some(stream) = w.take()
            {
                if let Ok(mut r) = reader.try_lock() {
                    let _ = r.take();
                }
                return Some(DetachedStream::Unix(stream));
            }
            if let Ok(mut r) = reader.lock()
                && let Some(stream) = r.take()
            {
                return Some(DetachedStream::Unix(stream));
            }
        }
    }
    None
}

fn insert_tcp_stream(stream: TcpStream) -> io::Result<(u32, String, String, f64, String, String, f64)> {
    let local = stream.local_addr().ok();
    let peer = stream.peer_addr().ok();
    let writer = stream.try_clone()?;
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let handle = Arc::new(SocketHandle {
        kind: StreamKind::Tcp {
            reader: Mutex::new(Some(stream)),
            writer: Mutex::new(Some(writer)),
        },
        closed: AtomicBool::new(false),
    });
    if let Ok(mut map) = sockets().lock() {
        map.insert(id, handle);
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
    let writer = stream.try_clone()?;
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let handle = Arc::new(SocketHandle {
        kind: StreamKind::Unix {
            reader: Mutex::new(Some(stream)),
            writer: Mutex::new(Some(writer)),
        },
        closed: AtomicBool::new(false),
    });
    if let Ok(mut map) = sockets().lock() {
        map.insert(id, handle);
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
                            let handle = Arc::new(ListenerHandle {
                                kind: ListenerKind::Tcp { listener, addr: actual },
                                closed: AtomicBool::new(false),
                            });
                            if let Ok(mut map) = listeners().lock() {
                                map.insert(id, handle);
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
                        let handle = Arc::new(ListenerHandle {
                            kind: ListenerKind::Unix { listener, path },
                            closed: AtomicBool::new(false),
                        });
                        if let Ok(mut map) = listeners().lock() {
                            map.insert(id, handle);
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
                    let handle = listeners().lock().ok().and_then(|m| m.get(&(id as u32)).cloned());
                    resolver.spawn_blocking(move || {
                        let Some(handle) = handle else {
                            return Ok::<_, String>(empty_open(0.0));
                        };
                        if handle.closed.load(Ordering::Acquire) {
                            return Ok(empty_open(0.0));
                        }
                        match &handle.kind {
                            ListenerKind::Tcp { listener, .. } => match listener.accept() {
                                Ok((stream, _)) => {
                                    if handle.closed.load(Ordering::Acquire) {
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
                                    if handle.closed.load(Ordering::Acquire) {
                                        Ok(empty_open(0.0))
                                    } else {
                                        Ok(empty_open(uv_errno(&err)))
                                    }
                                }
                            },
                            ListenerKind::Unix { listener, .. } => match listener.accept() {
                                Ok((stream, _)) => {
                                    if handle.closed.load(Ordering::Acquire) {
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
                                    if handle.closed.load(Ordering::Acquire) {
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
            module.function("closeListener", |_: &mut Cx, id: f64| {
                let handle = listeners().lock().ok().and_then(|mut m| m.remove(&(id as u32)));
                if let Some(handle) = handle {
                    handle.closed.store(true, Ordering::Release);
                    // Wake any thread blocked in `accept()` by making a throwaway loopback connection.
                    match &handle.kind {
                        ListenerKind::Tcp { addr, .. } => {
                            let wake_addr = if addr.ip().is_unspecified() {
                                if addr.is_ipv6() {
                                    SocketAddr::new(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST), addr.port())
                                } else {
                                    SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), addr.port())
                                }
                            } else {
                                *addr
                            };
                            let _ = TcpStream::connect(wake_addr);
                        }
                        ListenerKind::Unix { path, .. } => {
                            let _ = UnixStream::connect(path);
                            let _ = std::fs::remove_file(path);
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
                    let handle = sockets().lock().ok().and_then(|m| m.get(&(id as u32)).cloned());
                    resolver.spawn_blocking(move || {
                        let Some(handle) = handle else {
                            return Ok::<_, String>((0.0, Vec::new()));
                        };
                        if handle.closed.load(Ordering::Acquire) {
                            return Ok((0.0, Vec::new()));
                        }
                        let mut buf = vec![0u8; 64 * 1024];
                        let res = match &handle.kind {
                            StreamKind::Tcp { reader, .. } => {
                                let Ok(mut guard) = reader.lock() else {
                                    return Ok((0.0, Vec::new()));
                                };
                                match guard.as_mut() {
                                    Some(s) => s.read(&mut buf),
                                    None => return Ok((0.0, Vec::new())),
                                }
                            }
                            StreamKind::Unix { reader, .. } => {
                                let Ok(mut guard) = reader.lock() else {
                                    return Ok((0.0, Vec::new()));
                                };
                                match guard.as_mut() {
                                    Some(s) => s.read(&mut buf),
                                    None => return Ok((0.0, Vec::new())),
                                }
                            }
                        };
                        match res {
                            Ok(0) => Ok((0.0, Vec::new())),
                            Ok(n) => {
                                buf.truncate(n);
                                Ok((0.0, buf))
                            }
                            Err(err) => {
                                if handle.closed.load(Ordering::Acquire) {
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
                    let handle = sockets().lock().ok().and_then(|m| m.get(&(id as u32)).cloned());
                    resolver.spawn_blocking(move || {
                        let Some(handle) = handle else {
                            return Ok::<_, String>(f64::from(uv_error(EINVAL).0));
                        };
                        let res = match &handle.kind {
                            StreamKind::Tcp { writer, .. } => {
                                let Ok(mut guard) = writer.lock() else {
                                    return Ok(0.0);
                                };
                                match guard.as_mut() {
                                    Some(s) => s.write_all(&data),
                                    None => return Ok(0.0),
                                }
                            }
                            StreamKind::Unix { writer, .. } => {
                                let Ok(mut guard) = writer.lock() else {
                                    return Ok(0.0);
                                };
                                match guard.as_mut() {
                                    Some(s) => s.write_all(&data),
                                    None => return Ok(0.0),
                                }
                            }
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
            module.async_function("shutdownSocket", |id: f64, resolver: Resolver<f64>| {
                let handle = sockets().lock().ok().and_then(|m| m.get(&(id as u32)).cloned());
                resolver.spawn_blocking(move || {
                    let Some(handle) = handle else {
                        return Ok::<_, String>(0.0);
                    };
                    let res = match &handle.kind {
                        StreamKind::Tcp { writer, .. } => {
                            let Ok(guard) = writer.lock() else {
                                return Ok(0.0);
                            };
                            match guard.as_ref() {
                                Some(s) => s.shutdown(Shutdown::Write),
                                None => Ok(()),
                            }
                        }
                        StreamKind::Unix { writer, .. } => {
                            let Ok(guard) = writer.lock() else {
                                return Ok(0.0);
                            };
                            match guard.as_ref() {
                                Some(s) => s.shutdown(Shutdown::Write),
                                None => Ok(()),
                            }
                        }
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
                    handle.closed.store(true, Ordering::Release);
                    match &handle.kind {
                        StreamKind::Tcp { writer, .. } => {
                            if let Ok(mut guard) = writer.lock()
                                && let Some(s) = guard.take()
                            {
                                let _ = s.shutdown(Shutdown::Both);
                            }
                        }
                        StreamKind::Unix { writer, .. } => {
                            if let Ok(mut guard) = writer.lock()
                                && let Some(s) = guard.take()
                            {
                                let _ = s.shutdown(Shutdown::Both);
                            }
                        }
                    }
                }
            })
        })
        .and_then(|module| {
            module.function("setNoDelay", |_: &mut Cx, id: f64, enable: bool| -> f64 {
                let handle = sockets().lock().ok().and_then(|m| m.get(&(id as u32)).cloned());
                if let Some(handle) = handle
                    && let StreamKind::Tcp { writer, .. } = &handle.kind
                    && let Ok(guard) = writer.lock()
                    && let Some(s) = guard.as_ref()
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
