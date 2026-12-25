//! Host functions backing `node:dns` (`vela:node/dns`).
//!
//! Pure safe Rust over `std::net::ToSocketAddrs`, dispatched on the event loop's worker pool
//! via `Resolver::spawn_work`.

use std::collections::HashSet;
use std::net::{IpAddr, ToSocketAddrs};
use crate::permission::{Scope, check};
use vela_host::{Registry, Resolver};
use vela_vm::{Cx, Throw};

const EAI_NONAME: f64 = -3008.0;

type LookupResult = (f64, Vec<String>, Vec<f64>);

/// The files of the system the resolver goes by. It reads them whatever the program may, as Node's C
/// libraries do, and tells it of no other.
const SYSTEM_FILES: [&str; 3] = ["/etc/resolv.conf", "/etc/hosts", "/etc/services"];

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/dns")
        .function("systemFile", |_: &mut Cx, which: u32| -> String {
            let read = SYSTEM_FILES.get(which as usize).and_then(|path| std::fs::read(path).ok());
            read.unwrap_or_default().into_iter().map(char::from).collect()
        })
        .expect("vela:node/dns installs")
        .async_function(
            "lookup",
            (|cx: &mut Cx, hostname: &String, _: &f64| -> Result<(), Throw> { check(cx, Scope::Net, hostname) },
            |hostname: String, family: f64, resolver: Resolver<LookupResult>| {
                let fam = family as i32;
                resolver.spawn_work(move || {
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
            }),
        )
        .expect("vela:node/dns installs");
}
