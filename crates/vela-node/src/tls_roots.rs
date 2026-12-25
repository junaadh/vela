//! The CA certificates `node:tls` trusts from the start: Node's `StartLoadingCertificatesOffThread`
//! and what it loads (src/crypto/crypto_context.cc). Threads of their own read them once the module
//! is loaded, and end with them; the one that started them waits for that at the first use.

use std::cell::RefCell;
use std::io::Write;
use std::thread::{Builder, JoinHandle};

/// The threads that read and are not asked yet. A list for each store; the extra file's text.
#[derive(Default)]
struct Loading {
    bundled: Option<JoinHandle<Vec<String>>>,
    extra: Option<JoinHandle<String>>,
    system: Option<JoinHandle<Vec<String>>>,
}

thread_local! {
    static LOADING: RefCell<Loading> = RefCell::default();
}

/// Begins to read: the extra ones when there is a path to them, the system's if `system`. With
/// `debug` it says so, as Node does for `NODE_DEBUG_NATIVE=crypto`.
pub(crate) fn start(extra: String, system: bool, debug: bool) {
    LOADING.with_borrow_mut(|loading| {
        loading.bundled = spawn("bundled", debug, read_roots);
        if !extra.is_empty() {
            loading.extra = spawn("extra", debug, move || read_extra(&extra));
        }
        if system {
            loading.system = spawn("system", debug, read_roots);
        }
    });
}

/// Without a thread they are read when they are needed.
fn spawn<T: Send + 'static>(what: &'static str, debug: bool, read: impl FnOnce() -> T + Send + 'static) -> Option<JoinHandle<T>> {
    let run = move || {
        if debug {
            tell(&format!("Started loading {what} root certificates off-thread\n"));
        }
        read()
    };
    Builder::new().name("certificates".into()).spawn(run).ok()
}

/// What a thread read, or what `read` does now.
fn take<T>(from: impl FnOnce(&mut Loading) -> &mut Option<JoinHandle<T>>, read: impl FnOnce() -> T) -> T {
    let thread = LOADING.with_borrow_mut(|loading| from(loading).take());
    thread.and_then(|thread| thread.join().ok()).unwrap_or_else(read)
}

pub(crate) fn bundled() -> Vec<String> {
    take(|loading| &mut loading.bundled, read_roots)
}

pub(crate) fn system() -> Vec<String> {
    take(|loading| &mut loading.system, read_roots)
}

/// The text of the file `path`; nothing when it cannot be read, which stderr is told.
pub(crate) fn extra(path: &str) -> String {
    take(|loading| &mut loading.extra, || read_extra(path))
}

fn read_extra(path: &str) -> String {
    match std::fs::read(path) {
        Ok(text) => String::from_utf8_lossy(&text).into_owned(),
        Err(error) => {
            let code = error.raw_os_error().unwrap_or(0);
            let text = error.to_string();
            let reason = text.split(" (os error").next().unwrap_or(&text);
            tell(&format!(
                "Warning: Ignoring extra certs from `{path}`, load failed: error:80{code:06X}:system library::{reason}\n"
            ));
            String::new()
        }
    }
}

/// In one piece, as another thread may write too. A closed stderr is no error.
fn tell(line: &str) {
    let _ = std::io::stderr().write_all(line.as_bytes());
}

fn read_roots() -> Vec<String> {
    let candidates = [
        "/etc/ssl/cert.pem",
        "/etc/ssl/certs/ca-certificates.crt",
        "/etc/pki/tls/certs/ca-bundle.crt",
    ];
    for path in candidates {
        if let Ok(content) = std::fs::read_to_string(path) {
            let mut certs = Vec::new();
            let mut cur = String::new();
            let mut in_cert = false;
            for line in content.lines() {
                if line.starts_with("-----BEGIN CERTIFICATE-----") {
                    in_cert = true;
                    cur.clear();
                    cur.push_str(line);
                    cur.push('\n');
                } else if in_cert {
                    cur.push_str(line);
                    cur.push('\n');
                    if line.starts_with("-----END CERTIFICATE-----") {
                        certs.push(cur.trim_end().to_string());
                        cur.clear();
                        in_cert = false;
                    }
                }
            }
            if !certs.is_empty() {
                return certs;
            }
        }
    }
    Vec::new()
}
