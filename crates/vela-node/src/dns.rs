//! Host functions backing `node:dns` (`vela:node/dns`).
//!
//! Pure safe Rust over `std::net::ToSocketAddrs`, dispatched on the event loop's worker pool
//! via `Resolver::spawn_blocking`.

use std::collections::HashSet;
use std::net::{IpAddr, ToSocketAddrs};
use vela_host::{Registry, Resolver};

const EAI_NONAME: f64 = -3008.0;

type LookupResult = (f64, Vec<String>, Vec<f64>);

fn well_known_service(port: u16) -> Option<&'static str> {
    match port {
        22 => Some("ssh"),
        25 => Some("smtp"),
        53 => Some("domain"),
        80 => Some("http"),
        110 => Some("pop3"),
        143 => Some("imap"),
        443 => Some("https"),
        _ => None,
    }
}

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
        .and_then(|module| {
            module.async_function(
                "lookupService",
                |address: String, port: f64, resolver: Resolver<(f64, String, String)>| {
                    let p = port as u16;
                    resolver.spawn_blocking(move || {
                        let Ok(ip) = address.parse::<IpAddr>() else {
                            return Ok::<_, String>((EAI_NONAME, String::new(), String::new()));
                        };
                        let host = if ip.is_loopback() {
                            "localhost".to_string()
                        } else {
                            ip.to_string()
                        };
                        let service = well_known_service(p)
                            .map(String::from)
                            .unwrap_or_else(|| p.to_string());
                        Ok((0.0, host, service))
                    })
                },
            )
        })
        .expect("vela:node/dns installs");
}
