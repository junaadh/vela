//! `vela:node/dgram`: the sockets under Node's `UDP` handle, as libuv has them (src/unix/udp.c).
//! The descriptor is made by `bind`, or by the first call that has to bind, and never blocks.

use crate::handles::Handles;
use crate::net::{self, Name, uv_errno};
use crate::permission::{Scope, check};
use crate::report::Walk;
use rustix::io::Errno;
use rustix::net::{AddressFamily, SocketType, sockopt};
use std::cell::RefCell;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use vela_host::{DetachedResolver, Module, RegistrationError, Registry, Resolver, Typed};
use vela_sys::reactor::{self, Interest};
use vela_sys::socket;
use vela_vm::{Cx, Throw};

// libuv's `uv_udp_flags`.
const IPV6ONLY: u32 = 1;
const REUSEADDR: u32 = 4;
const REUSEPORT: u32 = 64;

/// What `recv` gives when `recvStop` or `close` ended it.
const STOPPED: f64 = 1.0;

#[derive(Default)]
struct Udp {
    /// What only a report asks for: `unref()` was called, and the bytes and datagrams that JavaScript
    /// keeps until the socket takes them.
    told: (bool, f64, f64),
    socket: Option<UdpSocket>,
    /// It asks a name server: in Node one that c-ares has, which the loop only polls.
    asks: bool,
    /// The descriptor is an IPv6 one.
    v6: bool,
    connected: bool,
    receiving: bool,
    /// The permission model let it be opened: what comes is then read, whatever is dropped after.
    granted: bool,
    /// Which `recvStart` a `recv` belongs to.
    started: u32,
}

thread_local! {
    static SOCKETS: RefCell<Handles<Udp>> = const { RefCell::new(Handles::new()) };
}

/// Tells a report of each socket.
pub(crate) fn walk(walk: &mut Walk) {
    SOCKETS.with_borrow_mut(|sockets| {
        sockets.for_each_mut(|udp| {
            let (unrefed, bytes, count) = udp.told;
            walk.handle(if udp.asks { "poll" } else { "udp" }, udp.receiving || count > 0.0, !unrefed, std::ptr::from_ref(udp).addr(), |walk| {
                walk.socket(udp.socket.as_ref().map(AsFd::as_fd), false);
                walk.number("writeQueueSize", bytes);
                walk.number("writeQueueCount", count);
            });
        });
    });
}

fn error(code: i32) -> io::Error {
    io::Error::from_raw_os_error(code)
}

fn status(result: io::Result<()>) -> f64 {
    result.err().map_or(0.0, |e| uv_errno(&e))
}

fn with<R>(id: f64, f: impl FnOnce(&mut Udp) -> io::Result<R>) -> io::Result<R> {
    SOCKETS.with_borrow_mut(|sockets| match sockets.get(id as u32) {
        Some(udp) => f(udp),
        None => Err(error(libc::EBADF)),
    })
}

fn grant(udp: &mut Udp) -> io::Result<()> {
    udp.granted = true;
    Ok(())
}

fn with_socket<R>(id: f64, f: impl FnOnce(&UdpSocket, bool) -> io::Result<R>) -> io::Result<R> {
    with(id, |udp| match &udp.socket {
        Some(socket) => f(socket, udp.v6),
        None => Err(error(libc::EBADF)),
    })
}

/// `uv_ip4_addr` or `uv_ip6_addr`, whichever the method of the handle stands for.
fn parse(host: &str, port: f64, v6: bool) -> io::Result<SocketAddr> {
    match net::address(host, port) {
        Ok(address) if address.is_ipv6() == v6 => Ok(address),
        _ => Err(error(libc::EINVAL)),
    }
}

fn open_socket(udp: &mut Udp, address: &SocketAddr, flags: u32) -> io::Result<()> {
    let v6 = address.is_ipv6();
    if flags & IPV6ONLY != 0 && !v6 {
        return Err(error(libc::EINVAL));
    }
    if udp.socket.is_some() && udp.v6 != v6 {
        return Err(error(libc::EINVAL));
    }
    let made: Option<OwnedFd> = match udp.socket {
        Some(_) => None,
        None => {
            let family = if v6 { AddressFamily::INET6 } else { AddressFamily::INET };
            let fd = rustix::net::socket(family, SocketType::DGRAM, None)?;
            rustix::io::fcntl_setfd(&fd, rustix::io::FdFlags::CLOEXEC)?;
            Some(fd)
        }
    };
    let fd = match (&made, &udp.socket) {
        (Some(fd), _) => fd.as_fd(),
        (None, Some(socket)) => socket.as_fd(),
        (None, None) => return Err(error(libc::EBADF)),
    };
    if flags & REUSEPORT != 0 {
        // libuv has it only where the kernel shares the datagrams out.
        if cfg!(target_vendor = "apple") {
            return Err(error(libc::ENOTSUP));
        }
        sockopt::set_socket_reuseport(fd, true)?;
    }
    if flags & REUSEADDR != 0 {
        // `uv__sock_reuseaddr`: what the BSDs call `SO_REUSEPORT` is what this means.
        if cfg!(target_vendor = "apple") {
            sockopt::set_socket_reuseport(fd, true)?;
        } else {
            sockopt::set_socket_reuseaddr(fd, true)?;
        }
    }
    if flags & IPV6ONLY != 0 {
        sockopt::set_ipv6_v6only(fd, true)?;
    }
    rustix::net::bind(fd, address)?;
    if let Some(fd) = made {
        let socket = UdpSocket::from(fd);
        socket.set_nonblocking(true)?;
        udp.socket = Some(socket);
        udp.v6 = v6;
    }
    Ok(())
}

/// libuv's `uv__udp_maybe_deferred_bind`: any port of the family, if there is no socket.
fn deferred_bind(udp: &mut Udp, v6: bool, flags: u32) -> io::Result<()> {
    if udp.socket.is_some() {
        return Ok(());
    }
    let any: IpAddr = if v6 { Ipv6Addr::UNSPECIFIED.into() } else { Ipv4Addr::UNSPECIFIED.into() };
    open_socket(udp, &SocketAddr::new(any, 0), flags)
}

/// `uv_udp_open`: the handle takes the descriptor `fd`, or a duplicate of one another handle has.
fn adopt(id: f64, fd: i32) -> io::Result<()> {
    SOCKETS.with_borrow_mut(|sockets| {
        let (mut ours, mut watched) = (false, false);
        sockets.for_each_mut(|udp| {
            if udp.socket.as_ref().is_some_and(|socket| socket.as_raw_fd() == fd) {
                ours = true;
                watched |= udp.receiving;
            }
        });
        let Some(udp) = sockets.get(id as u32) else { return Err(error(libc::EBADF)) };
        if udp.socket.is_some() {
            return Err(error(libc::EBUSY));
        }
        if watched {
            return Err(error(libc::EEXIST));
        }
        let owned = if ours { vela_sys::fs::duplicate(fd)? } else { socket::adopt(fd)? };
        if cfg!(target_vendor = "apple") {
            sockopt::set_socket_reuseport(&owned, true)?;
        } else {
            sockopt::set_socket_reuseaddr(&owned, true)?;
        }
        udp.v6 = socket::family(owned.as_fd())? == libc::AF_INET6;
        let socket = UdpSocket::from(owned);
        socket.set_nonblocking(true)?;
        udp.connected = socket.peer_addr().is_ok();
        udp.socket = Some(socket);
        Ok(())
    })
}

/// `uv_udp_try_send`: the bytes sent, or the error. No host and no port is the connected peer.
fn send(udp: &mut Udp, v6: bool, bytes: &[u8], host: &str, port: f64) -> io::Result<usize> {
    let to = if host.is_empty() && port == 0.0 {
        if !udp.connected {
            return Err(error(libc::EDESTADDRREQ));
        }
        None
    } else {
        let to = parse(host, port, v6)?;
        if udp.connected {
            return Err(error(libc::EISCONN));
        }
        deferred_bind(udp, v6, 0)?;
        Some(to)
    };
    let Some(socket) = &udp.socket else { return Err(error(libc::EBADF)) };
    loop {
        let sent = match to {
            Some(to) => socket.send_to(bytes, to),
            None => socket.send(bytes),
        };
        match sent {
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            // libuv takes a full queue for a socket that cannot be written yet.
            Err(e) if e.raw_os_error() == Some(libc::ENOBUFS) => return Err(error(libc::EAGAIN)),
            sent => return sent,
        }
    }
}

type Received = (f64, Typed<u8>, String, String, f64);

fn nothing(status: f64) -> Received {
    (status, Typed(Vec::new()), String::new(), String::new(), 0.0)
}

fn drive_recv(key: u32, started: u32, resolver: DetachedResolver<Received>) {
    SOCKETS.with_borrow_mut(|sockets| {
        let Some(udp) = sockets.get(key).filter(|udp| udp.receiving && udp.started == started) else {
            resolver.resolve(nothing(STOPPED));
            return;
        };
        let Some(socket) = &udp.socket else {
            resolver.resolve(nothing(STOPPED));
            return;
        };
        let mut buffer = [0u8; 65536];
        loop {
            match socket.recv_from(&mut buffer) {
                Ok((length, peer)) => {
                    let (_, address, family, port) = net::named(peer);
                    resolver.resolve((0.0, Typed(buffer[..length].to_vec()), address, family, port));
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    let _ = reactor::wait(
                        socket.as_raw_fd(),
                        Interest::Read,
                        resolver.on_ready(move |resolver| drive_recv(key, started, resolver)),
                    );
                }
                Err(e) => resolver.resolve(nothing(uv_errno(&e))),
            }
            return;
        }
    });
}

/// Ends the waits for `fd`, whose callbacks look at `SOCKETS`: not to be called within it.
fn cancel(fd: Option<i32>) {
    if let Some(fd) = fd {
        reactor::cancel(fd);
    }
}

/// `uv_udp_set_membership`, which binds a socket that is not.
fn membership(udp: &mut Udp, join: bool, group: &str, interface: Option<String>) -> io::Result<()> {
    let (group_ip, _) = group.split_once('%').unwrap_or((group, ""));
    match group_ip.parse::<IpAddr>() {
        Ok(IpAddr::V4(group)) => {
            let interface = match interface {
                Some(interface) => interface.parse::<Ipv4Addr>().map_err(|_| error(libc::EINVAL))?,
                None => Ipv4Addr::UNSPECIFIED,
            };
            deferred_bind(udp, false, REUSEADDR)?;
            let Some(socket) = &udp.socket else { return Err(error(libc::EBADF)) };
            if join {
                sockopt::set_ip_add_membership(socket, &group, &interface)?;
            } else {
                sockopt::set_ip_drop_membership(socket, &group, &interface)?;
            }
        }
        Ok(IpAddr::V6(group)) => {
            let scope = match interface {
                Some(interface) => match parse(&interface, 0.0, true)? {
                    SocketAddr::V6(address) => address.scope_id(),
                    SocketAddr::V4(_) => 0,
                },
                None => 0,
            };
            deferred_bind(udp, true, REUSEADDR)?;
            let Some(socket) = &udp.socket else { return Err(error(libc::EBADF)) };
            if join {
                sockopt::set_ipv6_add_membership(socket, &group, scope)?;
            } else {
                sockopt::set_ipv6_drop_membership(socket, &group, scope)?;
            }
        }
        Err(_) => return Err(error(libc::EINVAL)),
    }
    Ok(())
}

/// `uv_udp_set_source_membership`.
fn source_membership(udp: &mut Udp, join: bool, source: &str, group: &str, interface: Option<String>) -> io::Result<()> {
    let interface = match interface {
        Some(interface) => interface.parse::<Ipv4Addr>().map_err(|_| error(libc::EINVAL))?,
        None => Ipv4Addr::UNSPECIFIED,
    };
    let (Ok(group), Ok(source)) = (group.parse::<IpAddr>(), source.parse::<IpAddr>()) else {
        return Err(error(libc::EINVAL));
    };
    let (IpAddr::V4(group), IpAddr::V4(source)) = (group, source) else {
        // Vela: no source-specific membership for IPv6.
        return Err(error(libc::ENOSYS));
    };
    deferred_bind(udp, false, REUSEADDR)?;
    let Some(socket) = &udp.socket else { return Err(error(libc::EBADF)) };
    if join {
        sockopt::set_ip_add_source_membership(socket, &group, &interface, &source)?;
    } else {
        sockopt::set_ip_drop_source_membership(socket, &group, &interface, &source)?;
    }
    Ok(())
}

/// `uv_udp_set_multicast_interface`.
fn multicast_interface(socket: &UdpSocket, interface: &str) -> io::Result<()> {
    match net::address(interface, 0.0) {
        Ok(SocketAddr::V4(address)) => sockopt::set_ip_multicast_if(socket, address.ip())?,
        Ok(SocketAddr::V6(address)) => sockopt::set_ipv6_multicast_if(socket, address.scope_id())?,
        Err(_) => return Err(error(libc::EINVAL)),
    }
    Ok(())
}

/// `uv_recv_buffer_size` and `uv_send_buffer_size`: sets `size`, or with 0 reads.
fn buffer_size(socket: &UdpSocket, size: f64, receive: bool) -> io::Result<f64> {
    let size = size as usize;
    Ok(match (size, receive) {
        (0, true) => sockopt::socket_recv_buffer_size(socket)? as f64,
        (0, false) => sockopt::socket_send_buffer_size(socket)? as f64,
        (_, true) => sockopt::set_socket_recv_buffer_size(socket, size).map(|()| 0.0)?,
        (_, false) => sockopt::set_socket_send_buffer_size(socket, size).map(|()| 0.0)?,
    })
}

fn no_name(e: &io::Error) -> Name {
    (uv_errno(e), String::new(), String::new(), 0.0)
}

fn register(module: &mut Module<'_>) -> Result<(), RegistrationError> {
    module.function("open", |_: &mut Cx, asks: Option<bool>| -> f64 {
        f64::from(SOCKETS.with_borrow_mut(|sockets| sockets.insert(Udp { asks: asks == Some(true), ..Udp::default() })))
    })?;
    module.function("close", |_: &mut Cx, id: f64| {
        let udp = SOCKETS.with_borrow_mut(|sockets| sockets.remove(id as u32));
        // The descriptor closes once nothing waits for it.
        cancel(udp.as_ref().and_then(|udp| udp.socket.as_ref()).map(AsRawFd::as_raw_fd));
    })?;
    module.function("tell", |_: &mut Cx, id: f64, unrefed: bool, bytes: f64, count: f64| {
        SOCKETS.with_borrow_mut(|sockets| {
            if let Some(udp) = sockets.get(id as u32) {
                udp.told = (unrefed, bytes, count);
            }
        });
    })?;
    module.function("fd", |_: &mut Cx, id: f64| -> f64 { with_socket(id, |socket, _| Ok(f64::from(socket.as_raw_fd()))).unwrap_or(-1.0) })?;
    module.function("adopt", |cx: &mut Cx, id: f64, fd: f64| -> Result<f64, Throw> {
        check(cx, Scope::Net, "")?;
        Ok(status(adopt(id, fd as i32).and_then(|()| with(id, grant))))
    })?;
    module.function("bind", |cx: &mut Cx, id: f64, v6: bool, host: String, port: f64, flags: f64| -> Result<f64, Throw> {
        check(cx, Scope::Net, &host)?;
        Ok(status(with(id, |udp| open_socket(udp, &parse(&host, port, v6)?, flags as u32).and_then(|()| grant(udp)))))
    })?;
    module.function("connect", |cx: &mut Cx, id: f64, v6: bool, host: String, port: f64| -> Result<f64, Throw> {
        check(cx, Scope::Net, "")?;
        Ok(status(with(id, |udp| {
            let to = parse(&host, port, v6)?;
            if udp.connected {
                return Err(error(libc::EISCONN));
            }
            deferred_bind(udp, v6, 0)?;
            let Some(socket) = &udp.socket else { return Err(error(libc::EBADF)) };
            socket.connect(to)?;
            udp.connected = true;
            grant(udp)
        })))
    })?;
    module.function("disconnect", |_: &mut Cx, id: f64| -> f64 {
        status(with(id, |udp| {
            let Some(socket) = udp.socket.as_ref().filter(|_| udp.connected) else { return Err(error(libc::ENOTCONN)) };
            match rustix::net::connect_unspec(socket) {
                // BSDs say EINVAL for an address of no length, though the socket is disconnected.
                Ok(()) | Err(Errno::AFNOSUPPORT) => {}
                Err(Errno::INVAL) if cfg!(target_vendor = "apple") => {}
                Err(e) => return Err(e.into()),
            }
            udp.connected = false;
            Ok(())
        }))
    })?;
    module.function("send", |cx: &mut Cx, id: f64, v6: bool, bytes: Typed<u8>, host: String, port: f64| -> Result<f64, Throw> {
        check(cx, Scope::Net, "")?;
        Ok(match with(id, |udp| send(udp, v6, &bytes.0, &host, port)) {
            Ok(sent) => sent as f64,
            Err(e) => uv_errno(&e),
        })
    })?;
    module.async_function("writable", |id: f64, resolver: Resolver<()>| {
        let resolver = resolver.detached();
        match with_socket(id, |socket, _| Ok(socket.as_raw_fd())) {
            Ok(fd) => {
                let _ = reactor::wait(fd, Interest::Write, resolver.on_ready(|resolver| resolver.resolve(())));
            }
            Err(_) => resolver.resolve(()),
        }
    })?;
    module.function("recvStart", |cx: &mut Cx, id: f64, v6: bool| -> Result<f64, Throw> {
        if !with(id, |udp| Ok(udp.granted)).unwrap_or(true) {
            check(cx, Scope::Net, "")?;
        }
        let started = with(id, |udp| {
            deferred_bind(udp, v6, 0)?;
            if udp.receiving {
                return Err(error(libc::EALREADY));
            }
            udp.receiving = true;
            udp.started = udp.started.wrapping_add(1);
            udp.granted = true;
            Ok(udp.started)
        });
        Ok(match started {
            Ok(started) => f64::from(started),
            Err(e) => uv_errno(&e),
        })
    })?;
    module.async_function("recv", |id: f64, started: f64, resolver: Resolver<Received>| {
        drive_recv(id as u32, started as u32, resolver.detached());
    })?;
    module.function("recvStop", |_: &mut Cx, id: f64| {
        let fd = with(id, |udp| {
            let was = std::mem::take(&mut udp.receiving);
            Ok(udp.socket.as_ref().filter(|_| was).map(AsRawFd::as_raw_fd))
        });
        cancel(fd.ok().flatten());
    })?;
    module.function("sockname", |_: &mut Cx, id: f64| -> Name {
        with_socket(id, |socket, _| socket.local_addr()).map_or_else(|e| no_name(&e), net::named)
    })?;
    module.function("peername", |_: &mut Cx, id: f64| -> Name {
        with_socket(id, |socket, _| socket.peer_addr()).map_or_else(|e| no_name(&e), net::named)
    })?;
    module.function("setBroadcast", |_: &mut Cx, id: f64, on: bool| -> f64 { status(with_socket(id, |socket, _| socket.set_broadcast(on))) })?;
    module.function("setTTL", |_: &mut Cx, id: f64, ttl: f64| -> f64 {
        status(with_socket(id, |socket, v6| {
            if !(1.0..=255.0).contains(&ttl) {
                return Err(error(libc::EINVAL));
            }
            if v6 {
                sockopt::set_ipv6_unicast_hops(socket, Some(ttl as u8))?;
            } else {
                sockopt::set_ip_ttl(socket, ttl as u32)?;
            }
            Ok(())
        }))
    })?;
    module.function("setMulticastTTL", |_: &mut Cx, id: f64, ttl: f64| -> f64 {
        status(with_socket(id, |socket, v6| {
            if !(0.0..=255.0).contains(&ttl) {
                return Err(error(libc::EINVAL));
            }
            if v6 {
                sockopt::set_ipv6_multicast_hops(socket, ttl as u32)?;
            } else {
                sockopt::set_ip_multicast_ttl(socket, ttl as u32)?;
            }
            Ok(())
        }))
    })?;
    module.function("setMulticastLoopback", |_: &mut Cx, id: f64, on: bool| -> f64 {
        status(with_socket(id, |socket, v6| if v6 { socket.set_multicast_loop_v6(on) } else { socket.set_multicast_loop_v4(on) }))
    })?;
    module.function("setMulticastInterface", |_: &mut Cx, id: f64, interface: String| -> f64 {
        status(with_socket(id, |socket, _| multicast_interface(socket, &interface)))
    })?;
    module.function("membership", |_: &mut Cx, id: f64, join: bool, group: String, interface: Option<String>| -> f64 {
        status(with(id, |udp| membership(udp, join, &group, interface)))
    })?;
    module.function("sourceMembership", |_: &mut Cx, id: f64, join: bool, source: String, group: String, interface: Option<String>| -> f64 {
        status(with(id, |udp| source_membership(udp, join, &source, &group, interface)))
    })?;
    // The status, and the size that was read.
    module.function("bufferSize", |_: &mut Cx, id: f64, size: f64, receive: bool| -> (f64, f64) {
        match with_socket(id, |socket, _| buffer_size(socket, size, receive)) {
            Ok(read) => (0.0, read),
            Err(e) => (uv_errno(&e), 0.0),
        }
    })?;
    Ok(())
}

pub(crate) fn install(registry: &mut Registry) {
    register(&mut registry.module("vela:node/dgram")).expect("vela:node/dgram registers once");
}
