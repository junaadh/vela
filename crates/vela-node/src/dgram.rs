//! Host functions backing `node:dgram` (`vela:node/dgram`).
//!
//! Pure safe Rust over `std::net::UdpSocket`. Every blocking `recv_from` / `send_to` runs on
//! the event loop's worker pool via `Resolver::spawn_blocking`, and `close` wakes any blocked
//! `recv_from` by sending a zero-byte loopback datagram to the bound local address.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use vela_host::{Registry, Resolver};
use vela_vm::Cx;

use crate::{EINVAL, uv_error};

fn uv_errno(err: &io::Error) -> f64 {
    f64::from(uv_error(err.raw_os_error().unwrap_or(EINVAL)).0)
}

struct UdpHandle {
    socket: UdpSocket,
    local_addr: SocketAddr,
    is_v6: bool,
}

static NEXT_ID: AtomicU32 = AtomicU32::new(1);

fn sockets() -> &'static Mutex<HashMap<u32, UdpHandle>> {
    static SOCKETS: OnceLock<Mutex<HashMap<u32, UdpHandle>>> = OnceLock::new();
    SOCKETS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn is_open(id: u32) -> bool {
    sockets().lock().is_ok_and(|m| m.contains_key(&id))
}

fn family_name(addr: &SocketAddr) -> String {
    match addr {
        SocketAddr::V4(_) => "IPv4".into(),
        SocketAddr::V6(_) => "IPv6".into(),
    }
}

fn resolve_target(host: &str, port: u16, is_v6: bool) -> io::Result<SocketAddr> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, port));
    }
    let addrs = (host, port).to_socket_addrs()?;
    let mut fallback: Option<SocketAddr> = None;
    for a in addrs {
        if a.is_ipv6() == is_v6 {
            return Ok(a);
        }
        if fallback.is_none() {
            fallback = Some(a);
        }
    }
    fallback.ok_or_else(|| io::Error::from_raw_os_error(EINVAL))
}

fn wake_addr_for(local: SocketAddr) -> SocketAddr {
    if local.ip().is_unspecified() {
        if local.is_ipv6() {
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), local.port())
        } else {
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), local.port())
        }
    } else {
        local
    }
}

type RecvResult = (f64, Vec<f64>, String, String, f64);

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/dgram")
        .function(
            "bind",
            |_: &mut Cx, family: f64, host: String, port: f64| -> (f64, f64, String, String, f64) {
                let is_v6 = (family as i32) == 6;
                let bind_host = if host.is_empty() {
                    if is_v6 { "::" } else { "0.0.0.0" }
                } else {
                    host.as_str()
                };
                let p = port as u16;
                let addr = match resolve_target(bind_host, p, is_v6) {
                    Ok(a) => a,
                    Err(err) => return (uv_errno(&err), 0.0, String::new(), String::new(), 0.0),
                };
                match UdpSocket::bind(addr) {
                    Ok(socket) => {
                        let actual = socket.local_addr().unwrap_or(addr);
                        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                        let handle = UdpHandle {
                            socket,
                            local_addr: actual,
                            is_v6: actual.is_ipv6(),
                        };
                        if let Ok(mut map) = sockets().lock() {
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
        .and_then(|module| {
            module.async_function("recv", |id: f64, resolver: Resolver<RecvResult>| {
                let key = id as u32;
                let cloned = sockets()
                    .lock()
                    .ok()
                    .and_then(|m| m.get(&key).and_then(|h| h.socket.try_clone().ok()));
                resolver.spawn_blocking(move || {
                    let Some(sock) = cloned else {
                        return Ok::<_, String>((0.0, Vec::new(), String::new(), String::new(), 0.0));
                    };
                    if !is_open(key) {
                        return Ok((0.0, Vec::new(), String::new(), String::new(), 0.0));
                    }
                    let mut buf = vec![0u8; 65536];
                    match sock.recv_from(&mut buf) {
                        Ok((n, peer)) => {
                            if !is_open(key) {
                                return Ok((0.0, Vec::new(), String::new(), String::new(), 0.0));
                            }
                            let out: Vec<f64> = buf[..n].iter().map(|&b| f64::from(b)).collect();
                            Ok((
                                0.0,
                                out,
                                peer.ip().to_string(),
                                family_name(&peer),
                                f64::from(peer.port()),
                            ))
                        }
                        Err(err) => {
                            if !is_open(key) {
                                Ok((0.0, Vec::new(), String::new(), String::new(), 0.0))
                            } else {
                                Ok((uv_errno(&err), Vec::new(), String::new(), String::new(), 0.0))
                            }
                        }
                    }
                })
            })
        })
        .and_then(|module| {
            module.async_function(
                "send",
                |id: f64, data: Vec<f64>, host: String, port: f64, resolver: Resolver<(f64, f64)>| {
                    let key = id as u32;
                    let cloned = sockets().lock().ok().and_then(|m| {
                        m.get(&key)
                            .and_then(|h| h.socket.try_clone().ok().map(|s| (s, h.is_v6)))
                    });
                    let bytes: Vec<u8> = data.into_iter().map(|b| (b as u32 & 0xff) as u8).collect();
                    resolver.spawn_blocking(move || {
                        let Some((sock, is_v6)) = cloned else {
                            return Ok::<_, String>((f64::from(-9), 0.0));
                        };
                        let res = if host.is_empty() && (port as u16) == 0 {
                            sock.send(&bytes)
                        } else {
                            match resolve_target(&host, port as u16, is_v6) {
                                Ok(addr) => sock.send_to(&bytes, addr),
                                Err(err) => Err(err),
                            }
                        };
                        match res {
                            Ok(n) => Ok((0.0, n as f64)),
                            Err(err) => Ok((uv_errno(&err), 0.0)),
                        }
                    })
                },
            )
        })
        .and_then(|module| {
            module.function(
                "connect",
                |_: &mut Cx, id: f64, host: String, port: f64| -> (f64, String, String, f64) {
                    let Ok(map) = sockets().lock() else {
                        return (f64::from(-9), String::new(), String::new(), 0.0);
                    };
                    let Some(handle) = map.get(&(id as u32)) else {
                        return (f64::from(-9), String::new(), String::new(), 0.0);
                    };
                    let addr = match resolve_target(&host, port as u16, handle.is_v6) {
                        Ok(a) => a,
                        Err(err) => return (uv_errno(&err), String::new(), String::new(), 0.0),
                    };
                    match handle.socket.connect(addr) {
                        Ok(()) => {
                            let peer = handle.socket.peer_addr().unwrap_or(addr);
                            (0.0, peer.ip().to_string(), family_name(&peer), f64::from(peer.port()))
                        }
                        Err(err) => (uv_errno(&err), String::new(), String::new(), 0.0),
                    }
                },
            )
        })
        .and_then(|module| {
            module.function("disconnect", |_: &mut Cx, id: f64| -> f64 {
                let Ok(map) = sockets().lock() else {
                    return f64::from(-9);
                };
                let Some(handle) = map.get(&(id as u32)) else {
                    return f64::from(-9);
                };
                let unspec = if handle.is_v6 {
                    SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0)
                } else {
                    SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
                };
                let _ = handle.socket.connect(unspec);
                0.0
            })
        })
        .and_then(|module| {
            module.function("close", |_: &mut Cx, id: f64| {
                let handle = sockets().lock().ok().and_then(|mut m| m.remove(&(id as u32)));
                if let Some(handle) = handle {
                    let wake = wake_addr_for(handle.local_addr);
                    let bind_any = if wake.is_ipv6() {
                        SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 0)
                    } else {
                        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
                    };
                    if let Ok(waker) = UdpSocket::bind(bind_any) {
                        let _ = waker.send_to(&[], wake);
                    }
                }
            })
        })
        .and_then(|module| {
            module.function("setBroadcast", |_: &mut Cx, id: f64, flag: bool| -> f64 {
                let Ok(map) = sockets().lock() else {
                    return f64::from(-9);
                };
                match map.get(&(id as u32)) {
                    Some(h) => h.socket.set_broadcast(flag).err().map_or(0.0, |e| uv_errno(&e)),
                    None => f64::from(-9),
                }
            })
        })
        .and_then(|module| {
            module.function("setTTL", |_: &mut Cx, id: f64, ttl: f64| -> f64 {
                let Ok(map) = sockets().lock() else {
                    return f64::from(-9);
                };
                match map.get(&(id as u32)) {
                    Some(h) => h.socket.set_ttl(ttl as u32).err().map_or(0.0, |e| uv_errno(&e)),
                    None => f64::from(-9),
                }
            })
        })
        .and_then(|module| {
            module.function("setMulticastTTL", |_: &mut Cx, id: f64, ttl: f64| -> f64 {
                let Ok(map) = sockets().lock() else {
                    return f64::from(-9);
                };
                match map.get(&(id as u32)) {
                    Some(h) => h
                        .socket
                        .set_multicast_ttl_v4(ttl as u32)
                        .err()
                        .map_or(0.0, |e| uv_errno(&e)),
                    None => f64::from(-9),
                }
            })
        })
        .and_then(|module| {
            module.function("setMulticastLoopback", |_: &mut Cx, id: f64, flag: bool| -> f64 {
                let Ok(map) = sockets().lock() else {
                    return f64::from(-9);
                };
                match map.get(&(id as u32)) {
                    Some(h) => {
                        let res = if h.is_v6 {
                            h.socket.set_multicast_loop_v6(flag)
                        } else {
                            h.socket.set_multicast_loop_v4(flag)
                        };
                        res.err().map_or(0.0, |e| uv_errno(&e))
                    }
                    None => f64::from(-9),
                }
            })
        })
        .and_then(|module| {
            module.function(
                "addMembership",
                |_: &mut Cx, id: f64, multicast: String, iface: String| -> f64 {
                    let Ok(map) = sockets().lock() else {
                        return f64::from(-9);
                    };
                    let Some(h) = map.get(&(id as u32)) else {
                        return f64::from(-9);
                    };
                    if let Ok(m4) = multicast.parse::<Ipv4Addr>() {
                        let i4 = if iface.is_empty() {
                            Ipv4Addr::UNSPECIFIED
                        } else {
                            match iface.parse::<Ipv4Addr>() {
                                Ok(v) => v,
                                Err(_) => return f64::from(-EINVAL),
                            }
                        };
                        return h
                            .socket
                            .join_multicast_v4(&m4, &i4)
                            .err()
                            .map_or(0.0, |e| uv_errno(&e));
                    }
                    if let Ok(m6) = multicast.parse::<Ipv6Addr>() {
                        return h
                            .socket
                            .join_multicast_v6(&m6, 0)
                            .err()
                            .map_or(0.0, |e| uv_errno(&e));
                    }
                    f64::from(-EINVAL)
                },
            )
        })
        .and_then(|module| {
            module.function(
                "dropMembership",
                |_: &mut Cx, id: f64, multicast: String, iface: String| -> f64 {
                    let Ok(map) = sockets().lock() else {
                        return f64::from(-9);
                    };
                    let Some(h) = map.get(&(id as u32)) else {
                        return f64::from(-9);
                    };
                    if let Ok(m4) = multicast.parse::<Ipv4Addr>() {
                        let i4 = if iface.is_empty() {
                            Ipv4Addr::UNSPECIFIED
                        } else {
                            match iface.parse::<Ipv4Addr>() {
                                Ok(v) => v,
                                Err(_) => return f64::from(-EINVAL),
                            }
                        };
                        return h
                            .socket
                            .leave_multicast_v4(&m4, &i4)
                            .err()
                            .map_or(0.0, |e| uv_errno(&e));
                    }
                    if let Ok(m6) = multicast.parse::<Ipv6Addr>() {
                        return h
                            .socket
                            .leave_multicast_v6(&m6, 0)
                            .err()
                            .map_or(0.0, |e| uv_errno(&e));
                    }
                    f64::from(-EINVAL)
                },
            )
        })
        .expect("vela:node/dgram installs");
}
