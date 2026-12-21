//! Host functions for `node:net` (`vela:node/net`), backed by non-blocking `std::net`
//! and `std::os::unix::net` multiplexed on `vela_sys::reactor` (`kqueue`/`epoll`), with
//! `Typed<u8>` / `TypedArray<u8>` zero-boxing byte transfer.

use crate::handles::Handles;
use crate::{EINVAL, uv_error};
use std::cell::RefCell;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use vela_host::{DetachedResolver, Registry, Resolver, Typed};
use vela_sys::reactor::{self, Interest};
use vela_vm::{Cx, Throw, TypedArray};

enum StreamKind {
    Tcp(TcpStream),
    Unix(UnixStream),
}

impl AsFd for StreamKind {
    fn as_fd(&self) -> BorrowedFd<'_> {
        match self {
            Self::Tcp(s) => s.as_fd(),
            Self::Unix(s) => s.as_fd(),
        }
    }
}

impl StreamKind {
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

// epoll arms one interest per fd. Duplicate only when a write has to wait
// so a pending read can stay armed on the original descriptor.
#[derive(Default)]
pub(crate) struct WriteWait(Option<OwnedFd>);

impl WriteWait {
    pub(crate) fn fd(&mut self, stream: BorrowedFd<'_>) -> io::Result<i32> {
        let fd = match &self.0 {
            Some(fd) => fd,
            None => self.0.insert(stream.try_clone_to_owned()?),
        };
        Ok(fd.as_raw_fd())
    }
}

impl Drop for WriteWait {
    fn drop(&mut self) {
        if let Some(fd) = &self.0 {
            reactor::cancel(fd.as_raw_fd());
        }
    }
}

struct StreamEntry {
    kind: StreamKind,
    write_wait: WriteWait,
    /// Set when destroy wants the in-flight read to finish before the handle closes.
    closing: bool,
}

enum ListenerKind {
    Tcp(TcpListener),
    Unix { listener: UnixListener, path: String },
}

impl ListenerKind {
    fn as_raw_fd(&self) -> i32 {
        match self {
            Self::Tcp(l) => l.as_raw_fd(),
            Self::Unix { listener, .. } => listener.as_raw_fd(),
        }
    }
}

thread_local! {
    static SOCKETS: RefCell<Handles<StreamEntry>> = const { RefCell::new(Handles::new()) };
    static LISTENERS: RefCell<Handles<ListenerKind>> = const { RefCell::new(Handles::new()) };
}

fn is_listener_open(id: u32) -> bool {
    LISTENERS.with_borrow_mut(|m| m.get(id).is_some())
}

pub(crate) fn uv_errno(err: &io::Error) -> f64 {
    f64::from(uv_error(err.raw_os_error().unwrap_or(EINVAL)).0)
}

/// A Darwin `sockaddr_un` sized to `path`. `std` refuses a path of 104 bytes or more,
/// and this macOS accepts one up to what fits in `sun_len`.
#[cfg(target_os = "macos")]
fn unix_sockaddr(path: &str) -> io::Result<Vec<u8>> {
    let bytes = path.as_bytes();
    if bytes.is_empty() || bytes.contains(&0) {
        return Err(io::Error::from_raw_os_error(libc::EINVAL));
    }
    // sun_len, sun_family, path, trailing NUL. sun_len is a u8.
    let len = 2 + bytes.len() + 1;
    if len > u8::MAX as usize {
        return Err(io::Error::from_raw_os_error(libc::EINVAL));
    }
    let mut addr = vec![0u8; len];
    addr[0] = len as u8;
    addr[1] = libc::AF_UNIX as u8;
    addr[2..2 + bytes.len()].copy_from_slice(bytes);
    Ok(addr)
}

#[cfg(target_os = "macos")]
fn unix_socket() -> io::Result<i32> {
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
    if fd < 0 { Err(io::Error::last_os_error()) } else { Ok(fd) }
}

/// Binds a Unix listener. Paths that fit `sockaddr_un` use `std`; longer ones bind
/// through `libc`, which this kernel accepts.
pub(crate) fn bind_unix(path: &str) -> io::Result<UnixListener> {
    #[cfg(target_os = "macos")]
    if path.len() >= 104 {
        let addr = unix_sockaddr(path)?;
        let fd = unix_socket()?;
        let bound = unsafe {
            libc::bind(fd, addr.as_ptr().cast(), addr.len() as libc::socklen_t)
        };
        if bound != 0 || unsafe { libc::listen(fd, 128) } != 0 {
            let err = io::Error::last_os_error();
            unsafe { libc::close(fd) };
            return Err(err);
        }
        return Ok(unsafe { UnixListener::from_raw_fd(fd) });
    }
    UnixListener::bind(path)
}

/// Connects a Unix socket, including a path `std` rejects as too long.
pub(crate) fn connect_unix(path: &str) -> io::Result<UnixStream> {
    #[cfg(target_os = "macos")]
    if path.len() >= 104 {
        let addr = unix_sockaddr(path)?;
        let fd = unix_socket()?;
        let connected = unsafe {
            libc::connect(fd, addr.as_ptr().cast(), addr.len() as libc::socklen_t)
        };
        if connected != 0 {
            let err = io::Error::last_os_error();
            unsafe { libc::close(fd) };
            return Err(err);
        }
        return Ok(unsafe { UnixStream::from_raw_fd(fd) });
    }
    UnixStream::connect(path)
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
    let entry = SOCKETS.with_borrow_mut(|m| m.remove(id))?;
    reactor::cancel(entry.kind.as_fd().as_raw_fd());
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

fn open_stream(result: io::Result<StreamKind>) -> SocketOpenResult {
    let stream = match result {
        Ok(stream) => stream,
        Err(err) => return empty_open(uv_errno(&err)),
    };
    let (local, peer) = match &stream {
        StreamKind::Tcp(s) => {
            if let Err(err) = s.set_nonblocking(true) {
                return empty_open(uv_errno(&err));
            }
            (s.local_addr().ok(), s.peer_addr().ok())
        }
        StreamKind::Unix(s) => {
            if let Err(err) = s.set_nonblocking(true) {
                return empty_open(uv_errno(&err));
            }
            (None, None)
        }
    };
    let id = SOCKETS.with_borrow_mut(|m| {
        m.insert(StreamEntry {
            kind: stream,
            write_wait: WriteWait::default(),
            closing: false,
        })
    });
    let (la, lf, lp) = match local {
        Some(a) => (a.ip().to_string(), family_name(&a), f64::from(a.port())),
        None => (String::new(), String::new(), 0.0),
    };
    let (pa, pf, pp) = match peer {
        Some(a) => (a.ip().to_string(), family_name(&a), f64::from(a.port())),
        None => (String::new(), String::new(), 0.0),
    };
    (0.0, f64::from(id), la, lf, lp, pa, pf, pp)
}

/// Result of connecting or accepting a socket:
/// `(errno, id, localAddr, localFamily, localPort, peerAddr, peerFamily, peerPort)`.
type SocketOpenResult = (f64, f64, String, String, f64, String, String, f64);

fn empty_open(errno: f64) -> SocketOpenResult {
    (
        errno,
        0.0,
        String::new(),
        String::new(),
        0.0,
        String::new(),
        String::new(),
        0.0,
    )
}

fn drive_accept(key: u32, resolver: DetachedResolver<SocketOpenResult>) {
    LISTENERS.with_borrow_mut(|m| {
        let Some(listener) = m.get(key) else {
            resolver.resolve(empty_open(0.0));
            return;
        };
        loop {
            let outcome = match &*listener {
                ListenerKind::Tcp(l) => l.accept().map(|(s, _)| StreamKind::Tcp(s)),
                ListenerKind::Unix { listener, .. } => listener.accept().map(|(s, _)| StreamKind::Unix(s)),
            };
            match outcome {
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    let _ = reactor::wait(
                        listener.as_raw_fd(),
                        Interest::Read,
                        resolver.on_ready(move |resolver| drive_accept(key, resolver)),
                    );
                }
                result => resolver.resolve(open_stream(result)),
            }
            return;
        }
    });
}

fn drive_read(key: u32, resolver: DetachedResolver<(f64, Typed<u8>)>) {
    SOCKETS.with_borrow_mut(|m| {
        let Some(entry) = m.get(key) else {
            resolver.resolve((0.0, Typed(Vec::new())));
            return;
        };
        let mut buf = [0u8; 64 * 1024];
        loop {
            match entry.kind.read(&mut buf) {
                Ok(n) => resolver.resolve((0.0, Typed(buf[..n].to_vec()))),
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    if entry.closing {
                        // Destroy cancelled the wait. Nothing more is readable.
                        resolver.resolve((0.0, Typed(Vec::new())));
                    } else {
                        let _ = reactor::wait(
                            entry.kind.as_fd().as_raw_fd(),
                            Interest::Read,
                            resolver.on_ready(move |resolver| drive_read(key, resolver)),
                        );
                    }
                }
                Err(err) => resolver.resolve((uv_errno(&err), Typed(Vec::new()))),
            }
            return;
        }
    });
}

fn drive_write(key: u32, data: Vec<u8>, mut offset: usize, resolver: DetachedResolver<f64>) {
    SOCKETS.with_borrow_mut(|m| {
        let Some(entry) = m.get(key) else {
            resolver.resolve(f64::from(uv_error(EINVAL).0));
            return;
        };
        while offset < data.len() {
            match entry.kind.write(&data[offset..]) {
                Ok(0) => {
                    resolver.resolve(uv_errno(&io::Error::from(ErrorKind::WriteZero)));
                    return;
                }
                Ok(n) => offset += n,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    let fd = match entry.write_wait.fd(entry.kind.as_fd()) {
                        Ok(fd) => fd,
                        Err(err) => {
                            resolver.resolve(uv_errno(&err));
                            return;
                        }
                    };
                    let _ = reactor::wait(
                        fd,
                        Interest::Write,
                        resolver.on_ready(move |resolver| drive_write(key, data, offset, resolver)),
                    );
                    return;
                }
                Err(err) => {
                    resolver.resolve(uv_errno(&err));
                    return;
                }
            }
        }
        resolver.resolve(0.0);
    });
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
                            let id = LISTENERS.with_borrow_mut(|m| m.insert(ListenerKind::Tcp(listener)));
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
                match bind_unix(&path) {
                    Ok(listener) => {
                        let _ = listener.set_nonblocking(true);
                        let id = LISTENERS.with_borrow_mut(|m| m.insert(ListenerKind::Unix { listener, path }));
                        (0.0, f64::from(id))
                    }
                    Err(err) => (uv_errno(&err), 0.0),
                }
            })
        })
        .and_then(|module| {
            // Accept the next connection on `listenerId` via the non-blocking reactor.
            module.async_function("accept", |id: f64, resolver: Resolver<SocketOpenResult>| {
                drive_accept(id as u32, resolver.detached());
            })
        })
        .and_then(|module| {
            module.function("hasListener", |_: &mut Cx, id: f64| -> bool {
                let id = id as u32;
                is_listener_open(id)
            })
        })
        .and_then(|module| {
            module.function("closeListener", |_: &mut Cx, id: f64| {
                let entry = LISTENERS.with_borrow_mut(|m| m.remove(id as u32));
                if let Some(entry) = entry {
                    reactor::cancel(entry.as_raw_fd());
                    if let ListenerKind::Unix { path, .. } = entry {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            })
        })
        .and_then(|module| {
            module.async_function(
                "connectTcp",
                |host: String, port: f64, resolver: Resolver<SocketOpenResult>| {
                    resolver.spawn_blocking_map(
                        move || {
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
                                    Err(err) => return Err(err),
                                }
                            };
                            let mut last_err = None;
                            for addr in addrs {
                                match TcpStream::connect(addr) {
                                    Ok(stream) => return Ok(StreamKind::Tcp(stream)),
                                    Err(err) => last_err = Some(err),
                                }
                            }
                            Err(last_err.unwrap_or_else(|| io::Error::from_raw_os_error(EINVAL)))
                        },
                        open_stream,
                    )
                },
            )
        })
        .and_then(|module| {
            module.async_function("connectUnix", |path: String, resolver: Resolver<SocketOpenResult>| {
                resolver.spawn_blocking_map(move || connect_unix(&path).map(StreamKind::Unix), open_stream)
            })
        })
        .and_then(|module| {
            module.async_function("readSocket", |id: f64, resolver: Resolver<(f64, Typed<u8>)>| {
                drive_read(id as u32, resolver.detached());
            })
        })
        .and_then(|module| {
            module.async_function("writeSocket", |id: f64, data: Typed<u8>, resolver: Resolver<f64>| {
                drive_write(id as u32, data.0, 0, resolver.detached());
            })
        })
        .and_then(|module| {
            // Same write as `writeSocket`, on this thread with zero-copy slice access.
            module.function(
                "writeSocketSync",
                |cx: &mut Cx, id: f64, data: TypedArray<u8>| -> Result<f64, Throw> {
                    SOCKETS.with_borrow_mut(|m| {
                        let Some(entry) = m.get(id as u32) else {
                            return Ok(f64::from(uv_error(EINVAL).0));
                        };
                        let slice = cx.slice(data)?;
                        let mut offset = 0usize;
                        while offset < slice.len() {
                            match entry.kind.write(&slice[offset..]) {
                                Ok(0) => return Ok(uv_errno(&io::Error::from(ErrorKind::WriteZero))),
                                Ok(n) => offset += n,
                                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                                    if let Err(perr) = reactor::poll_writable(entry.kind.as_fd().as_raw_fd()) {
                                        return Ok(uv_errno(&perr));
                                    }
                                }
                                Err(err) => return Ok(uv_errno(&err)),
                            }
                        }
                        Ok(0.0)
                    })
                },
            )
        })
        .and_then(|module| {
            // libuv's `uv_try_write`: what the kernel takes now, without waiting. Returns the
            // bytes written, or a negative errno. A full write completes the stream's write
            // request synchronously, as Node's `req.async === false`.
            module.function(
                "tryWriteSocket",
                |cx: &mut Cx, id: f64, data: TypedArray<u8>| -> Result<f64, Throw> {
                    SOCKETS.with_borrow_mut(|m| {
                        let Some(entry) = m.get(id as u32) else {
                            return Ok(f64::from(uv_error(EINVAL).0));
                        };
                        let slice = cx.slice(data)?;
                        let mut offset = 0usize;
                        while offset < slice.len() {
                            match entry.kind.write(&slice[offset..]) {
                                Ok(0) => break,
                                Ok(n) => offset += n,
                                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                                Err(err) if offset == 0 => return Ok(uv_errno(&err)),
                                Err(_) => break,
                            }
                        }
                        Ok(offset as f64)
                    })
                },
            )
        })
        .and_then(|module| {
            module.async_function("shutdownSocket", |id: f64, resolver: Resolver<f64>| {
                let errno = SOCKETS.with_borrow_mut(|m| {
                    m.get(id as u32)
                        .and_then(|entry| entry.kind.shutdown(Shutdown::Write).err())
                        .map_or(0.0, |err| uv_errno(&err))
                });
                resolver.resolve(errno);
            })
        })
        .and_then(|module| {
            module.function("cancelSocketRead", |_: &mut Cx, id: f64| {
                SOCKETS.with_borrow_mut(|m| {
                    if let Some(entry) = m.get(id as u32) {
                        entry.closing = true;
                        reactor::cancel(entry.kind.as_fd().as_raw_fd());
                    }
                });
            })
        })
        .and_then(|module| {
            module.function("closeSocket", |_: &mut Cx, id: f64| {
                let entry = SOCKETS.with_borrow_mut(|m| m.remove(id as u32));
                if let Some(entry) = entry {
                    let _ = entry.kind.shutdown(Shutdown::Both);
                    reactor::cancel(entry.kind.as_fd().as_raw_fd());
                }
            })
        })
        .and_then(|module| {
            module.function("setNoDelay", |_: &mut Cx, id: f64, enable: bool| -> f64 {
                SOCKETS.with_borrow_mut(|m| match m.get(id as u32) {
                    Some(StreamEntry {
                        kind: StreamKind::Tcp(s),
                        ..
                    }) => s.set_nodelay(enable).err().map_or(0.0, |err| uv_errno(&err)),
                    _ => 0.0,
                })
            })
        })
        .and_then(|module| {
            // Bytes already in the OS receive buffer. The HTTP agent checks this
            // before reusing a free socket, including while the loop is blocked.
            module.function("hasPendingRead", |_: &mut Cx, id: f64| -> bool {
                SOCKETS.with_borrow_mut(|m| {
                    let Some(entry) = m.get(id as u32) else {
                        return false;
                    };
                    let fd = entry.kind.as_fd().as_raw_fd();
                    let mut pending: libc::c_int = 0;
                    let rc = unsafe { libc::ioctl(fd, libc::FIONREAD, &mut pending) };
                    rc == 0 && pending > 0
                })
            })
        })
        .expect("vela:node/net registers once");
}
