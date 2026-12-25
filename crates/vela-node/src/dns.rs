//! Host functions backing `node:dns` (`vela:node/dns`).
//!
//! Pure safe Rust over `std::net::ToSocketAddrs`, dispatched on the event loop's worker pool
//! via `Resolver::spawn_blocking`.

use std::collections::HashSet;
use std::net::{IpAddr, ToSocketAddrs};
use vela_host::{Registry, Resolver};

const EAI_NONAME: f64 = -3008.0;

type LookupResult = (f64, Vec<String>, Vec<f64>);

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/dns")
        .async_function(
            "lookup",
            |hostname: String, family: f64, resolver: Resolver<LookupResult>| {
                let fam = family as i32;
                resolver.spawn_blocking(move || {
                    if let Ok(ip) = hostname.parse::<IpAddr>() {
                        let ip_fam = if ip.is_ipv6() { 6 } else { 4 };
                        if fam == 0 || fam == ip_fam {
                            return Ok::<_, String>((0.0, vec![ip.to_string()], vec![f64::from(ip_fam)]));
                        }
                        return Ok((EAI_NONAME, Vec::new(), Vec::new()));
                    }
                    let Ok(iter) = (hostname.as_str(), 0u16).to_socket_addrs() else {
                        return Ok((EAI_NONAME, Vec::new(), Vec::new()));
                    };
                    let mut seen = HashSet::new();
                    let mut addrs = Vec::new();
                    let mut fams = Vec::new();
                    for sock in iter {
                        let ip = sock.ip();
                        let ip_fam = if ip.is_ipv6() { 6 } else { 4 };
                        if fam != 0 && fam != ip_fam {
                            continue;
                        }
                        if seen.insert(ip) {
                            addrs.push(ip.to_string());
                            fams.push(f64::from(ip_fam));
                        }
                    }
                    if addrs.is_empty() {
                        Ok((EAI_NONAME, Vec::new(), Vec::new()))
                    } else {
                        Ok((0.0, addrs, fams))
                    }
                })
            },
        )
        .expect("vela:node/dns installs");
}
