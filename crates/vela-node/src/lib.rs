//! Node's built-in modules for Vela (`node:path`, `node:fs`, ...).
//!
//! Each is Node's own JavaScript (`lib/` of Node 26.12.1, MIT: see `LICENSE`), ported to
//! TypeScript with types, as an ES module named as Node names it (`lib/path.ts` is
//! `node:path`; `lib/internal/errors.ts` is `node:internal/errors`, which only the
//! built-ins themselves can import). Where Node calls into C++ (`internalBinding`), the
//! port imports host functions written here in Rust instead (`vela:node/process`, ...).
//! [install] gives a registry both.

use vela_host::Registry;
use vela_vm::{Cx, JsValue, Throw};

/// The ported modules: `(name, source)`.
pub const SOURCES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/sources.rs"));

/// Node's name for the platform this runs on (`process.platform`).
pub fn platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    }
}

/// Node's name for the processor this runs on (`process.arch`).
pub fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        "powerpc64" => "ppc64",
        other => other,
    }
}

/// Node's `os.constants.signals` for the platform this runs on, in Node's order.
pub fn signals() -> &'static [(&'static str, u8)] {
    if cfg!(target_os = "linux") {
        &[
            ("SIGHUP", 1), ("SIGINT", 2), ("SIGQUIT", 3), ("SIGILL", 4), ("SIGTRAP", 5),
            ("SIGABRT", 6), ("SIGIOT", 6), ("SIGBUS", 7), ("SIGFPE", 8), ("SIGKILL", 9),
            ("SIGUSR1", 10), ("SIGSEGV", 11), ("SIGUSR2", 12), ("SIGPIPE", 13), ("SIGALRM", 14),
            ("SIGTERM", 15), ("SIGCHLD", 17), ("SIGSTKFLT", 16), ("SIGCONT", 18), ("SIGSTOP", 19),
            ("SIGTSTP", 20), ("SIGTTIN", 21), ("SIGTTOU", 22), ("SIGURG", 23), ("SIGXCPU", 24),
            ("SIGXFSZ", 25), ("SIGVTALRM", 26), ("SIGPROF", 27), ("SIGWINCH", 28), ("SIGIO", 29),
            ("SIGPOLL", 29), ("SIGPWR", 30), ("SIGSYS", 31),
        ]
    } else {
        // macOS and the BSDs.
        &[
            ("SIGHUP", 1), ("SIGINT", 2), ("SIGQUIT", 3), ("SIGILL", 4), ("SIGTRAP", 5),
            ("SIGABRT", 6), ("SIGIOT", 6), ("SIGBUS", 10), ("SIGFPE", 8), ("SIGKILL", 9),
            ("SIGUSR1", 30), ("SIGSEGV", 11), ("SIGUSR2", 31), ("SIGPIPE", 13), ("SIGALRM", 14),
            ("SIGTERM", 15), ("SIGCHLD", 20), ("SIGCONT", 19), ("SIGSTOP", 17), ("SIGTSTP", 18),
            ("SIGTTIN", 21), ("SIGTTOU", 22), ("SIGURG", 16), ("SIGXCPU", 24), ("SIGXFSZ", 25),
            ("SIGVTALRM", 26), ("SIGPROF", 27), ("SIGWINCH", 28), ("SIGIO", 23), ("SIGINFO", 29),
            ("SIGSYS", 12),
        ]
    }
}

/// A registry with only what [install] registers: what Vela's build compiles Node's
/// library against.
pub fn registry() -> Registry {
    let mut registry = Registry::default();
    install(&mut registry);
    registry
}

/// Registers Node's built-in modules and the host functions they call.
pub fn install(registry: &mut Registry) {
    for &(name, source) in SOURCES {
        registry.add_source(name, source);
    }
    registry
        .module("vela:node/process")
        .function("platform", |_: &mut Cx| -> String { platform().to_string() })
        .and_then(|module| module.function("arch", |_: &mut Cx| -> String { arch().to_string() }))
        .and_then(|module| {
            module.function("cwd", |_: &mut Cx| -> Result<String, Throw> {
                std::env::current_dir()
                    .map(|dir| dir.display().to_string())
                    .map_err(|error| Throw::error(format!("process.cwd failed: {error}")))
            })
        })
        .and_then(|module| {
            // The environment as `[name, value, name, value, ...]`: `process.env` is made
            // from it.
            module.function("environment", |cx: &mut Cx| -> Result<JsValue, Throw> {
                let mut values = Vec::new();
                for (name, value) in std::env::vars_os() {
                    let (Some(name), Some(value)) = (name.to_str(), value.to_str()) else { continue };
                    values.push(cx.string(name)?.value());
                    values.push(cx.string(value)?.value());
                }
                Ok(cx.array_of(&values)?.value())
            })
        })
        .expect("vela:node/process registers once");
    registry
        .module("vela:node/os")
        .function("signals", |cx: &mut Cx| -> Result<JsValue, Throw> {
            let object = cx.new_object()?;
            for &(name, number) in signals() {
                let number = cx.number(f64::from(number));
                cx.set(object, name, number)?;
            }
            Ok(object.value())
        })
        .expect("vela:node/os registers once");
}
