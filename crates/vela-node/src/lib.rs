//! Node's built-in modules for Vela (`node:path`, `node:fs`, ...).
//!
//! Each is Node's own JavaScript (`lib/` of Node 26.12.1, MIT: see `LICENSE`), ported to
//! TypeScript with types, as an ES module named as Node names it (`lib/path.ts` is
//! `node:path`; `lib/internal/errors.ts` is `node:internal/errors`, which only the
//! built-ins themselves can import). Where Node calls into C++ (`internalBinding`), the
//! port imports host functions written here in Rust instead (`vela:node/process`, ...).
//! [install] gives a registry both.

mod buffer;
mod calls;
mod channel;
mod cp;
mod crypto;
mod crypto_cipher;
mod crypto_digest;
mod crypto_ec;
mod crypto_prime;
mod crypto_x509;
mod crypto_xof;
mod dgram;
mod dns;
pub mod dotenv;
mod encoding;
mod fs;
mod fs_watch;
mod handles;
mod histogram;
mod http2;
mod http_parser;
pub mod loop_delay;
pub mod net;
mod path;
mod performance;
pub mod permission;
mod pkcs12;
pub mod process_timeout;
mod process_wrap;
pub mod report;
mod sea;
mod signal;
pub mod sqlite;
mod temporal;
mod worker;
mod tls;
mod tls_ciphers;
mod tls_errors;
mod tls_roots;
mod tls_session;
mod tls_verify;
mod url;
mod wasm;
#[cfg(feature = "wasm-compile")]
pub use wasm::precompile as precompile_webassembly;
mod width;
mod zlib;

pub use channel::finish as finish_channels;
pub use performance::{Milestone, reached};
pub use process_wrap::send_signal;
use permission::{Scope, check};
pub use worker::{idle_request, take_start, tell_uncompiled, told, with_start};
use std::io::Write;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use vela_host::{Registry, SourceFacts};
use vela_sys::errors::{UV_ERRORS, uv_code, uv_error};
use vela_sys::reactor;
use vela_vm::{Cx, JsValue, Object, RunError, Throw, TypedArray};

/// `process.argv` as the embedder gave it ([set_argv]).
static ARGV: OnceLock<Vec<String>> = OnceLock::new();

static ENV_FILES: OnceLock<dotenv::Variables> = OnceLock::new();

/// What the files of `--env-file` set.
pub fn set_env_files(variables: dotenv::Variables) {
    let _ = ENV_FILES.set(variables);
}

/// Names and values in turn.
fn variables(cx: &mut Cx, of: &dotenv::Variables) -> Result<JsValue, Throw> {
    let mut values = Vec::with_capacity(of.len() * 2);
    for text in of.iter().flat_map(|(name, value)| [name, value]) {
        values.push(cx.string(text)?.value());
    }
    Ok(cx.array_of(&values)?.value())
}

static NODE_FLAGS: OnceLock<Vec<String>> = OnceLock::new();

thread_local! {
    /// The files loaded since `takeDependencies` was last called.
    static DEPENDENCIES: std::cell::Cell<Vec<String>> = const { std::cell::Cell::new(Vec::new()) };
}

/// What hears of each file the program loads, when a parent that watches them asked for it
/// (`WATCH_REPORT_DEPENDENCIES`): the bootstrap sends them over the IPC channel.
pub fn dependency_reporter() -> Option<fn(&std::path::Path)> {
    std::env::var_os("WATCH_REPORT_DEPENDENCIES").filter(|value| !value.is_empty())?;
    Some(|path| {
        DEPENDENCIES.with(|files| {
            let mut loaded = files.take();
            loaded.push(path.to_string_lossy().into_owned());
            files.set(loaded);
        });
    })
}

/// Install the parsed CLI options before the first Node bootstrap.
pub fn set_node_flags(flags: Vec<String>) {
    let _ = NODE_FLAGS.set(flags);
}

/// Original arguments before the script and optional eval source.
static EXEC_ARGV: OnceLock<(Vec<String>, Option<String>)> = OnceLock::new();

/// When this process's `process.hrtime` and `process.uptime` count from, and the time since
/// 1970 then.
static ORIGIN: OnceLock<(Instant, Duration)> = OnceLock::new();

/// The process began, unless it is known when: the first thing a program calls.
pub fn started() -> Instant {
    ORIGIN.get_or_init(|| (Instant::now(), vela_sys::clock::since_epoch())).0
}

/// Sets `process.argv`: the program (`process.execPath`), the entry file's absolute path,
/// then the program's own arguments, as Node's are. Once per process, before a run; without
/// it `process.argv` is `[process.execPath]`.
pub fn set_argv(args: Vec<String>) {
    let _ = ARGV.set(args);
}

/// Sets `process.execArgv`, the program's own options (those before the entry file), and the
/// source it was given to evaluate, if any. Once per process, before a run.
pub fn set_exec_argv(args: Vec<String>, eval: Option<String>) {
    let _ = EXEC_ARGV.set((args, eval));
}

fn exec_path() -> String {
    // `uv_exepath` gives the file itself, not a link to it.
    std::env::current_exe()
        .map(|path| path.canonicalize().unwrap_or(path).display().to_string())
        .unwrap_or_default()
}

/// What a call ended with, as `systemError` (lib/internal/errors.ts) takes it: the errno, 0 when it
/// worked, and the system's words for it.
fn system_error(result: std::io::Result<()>) -> (f64, String) {
    let Err(error) = result else {
        return (0.0, String::new());
    };
    let errno = error.raw_os_error().unwrap_or(libc::EINVAL);
    let text = std::io::Error::from_raw_os_error(errno).to_string();
    (f64::from(errno), text.split(" (os error").next().unwrap_or_default().to_owned())
}

/// `uv_strerror` of the system's `error`.
pub fn uv_message(error: &std::io::Error) -> String {
    let code = error.raw_os_error().unwrap_or_default();
    let known = UV_ERRORS.iter().find(|&&(_, linux, macos, _)| uv_code(linux, macos) == -code);
    known.map_or_else(|| error.to_string(), |&(_, _, _, message)| message.to_string())
}

/// SHA-256, for the signature of an executable.
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    digest.as_ref().try_into().unwrap_or_default()
}

fn strings(cx: &mut Cx, items: &[String]) -> Result<JsValue, Throw> {
    let mut values = Vec::with_capacity(items.len());
    for item in items {
        values.push(cx.string(item)?.value());
    }
    Ok(cx.array_of(&values)?.value())
}

/// Writes `bytes` to file descriptor `fd` (1 or 2), whole, as Node's synchronous stdio
/// does. A closed pipe drops the output, as it does for Node's stdout.
fn write_fd(fd: f64, bytes: &[u8]) -> Result<(), Throw> {
    let result = match fd as i32 {
        1 => {
            let mut out = std::io::stdout().lock();
            out.write_all(bytes).and_then(|()| out.flush())
        }
        2 => std::io::stderr().lock().write_all(bytes),
        other => return Err(Throw::error(format!("EBADF: bad file descriptor, write (fd {other})"))),
    };
    match result {
        Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => Err(Throw::error(format!("write failed: {error}"))),
        _ => Ok(()),
    }
}

/// What editors and `tsc` know Vela's own modules by (types.rs).
pub const TYPES: &str = include_str!(concat!(env!("OUT_DIR"), "/vela.d.ts"));

// `SOURCES`, the ported modules: `(name, source)`. A static is in the executable once, a constant
// once in each part of the code that names it.
include!(concat!(env!("OUT_DIR"), "/sources.rs"));
/// What the build found in the text of each.
static FACTS: &[SourceFacts] = include!(concat!(env!("OUT_DIR"), "/facts.rs"));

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

/// `path` from the working directory, without `.` and `..`: `path.resolve`.
pub fn resolved(path: &std::path::Path) -> std::path::PathBuf {
    let from = std::env::current_dir().unwrap_or_default();
    cp::lexically_normal(&from.join(path))
}

/// Makes the directory `path` and those above it, as `fs.mkdirSync` with `recursive`.
pub fn make_directories(path: &std::path::Path) -> std::io::Result<()> {
    fs::mkdir(&path.display().to_string(), 0o777, true).map(|_| ())
}

/// `process.getuid()`.
pub fn user() -> u32 {
    rustix::process::getuid().as_raw()
}

/// Whether this program is a worker (`node:worker_threads`).
pub fn in_worker() -> bool {
    worker::in_worker()
}

/// Whether this thread listens for a signal.
pub fn has_signals() -> bool {
    signal::has_listeners()
}

/// Takes the signals that came, for the loop's poll phase.
pub fn take_signals() {
    signal::take_ready();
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
    started();
    reached(Milestone::V8Start);
    for ((name, source), &facts) in SOURCES.iter().zip(FACTS) {
        registry.add_known_source(*name, vela_vm::HostText::Packed(source), facts);
    }
    registry
        .module("vela:node/process")
        .function("platform", |_: &mut Cx| -> String { platform().to_string() })
        .and_then(|module| {
            module.function("setThreads", |_: &mut Cx, size: Option<String>| vela_host::set_uv_threads(size.as_deref()))
        })
        .and_then(|module| {
            module.function("setVariable", |_: &mut Cx, name: String, value: Option<String>| {
                vela_sys::process::set_variable(&name, value.as_deref())
            })
        })
        .and_then(|module| module.function("arch", |_: &mut Cx| -> String { arch().to_string() }))
        .and_then(|module| {
            module.function("cwd", |cx: &mut Cx, ctx: Object| -> Result<Option<String>, Throw> {
                checked(cx, ctx, std::env::current_dir().map(|dir| dir.display().to_string()), "uv_cwd")
            })
        })
        .and_then(|module| {
            // The environment as `[name, value, name, value, ...]`: `process.env` is made
            // from it. A worker's is what its parent gave.
            module.function("environment", |cx: &mut Cx| -> Result<JsValue, Throw> {
                if let Some(given) = with_start(|start| start.variables.clone()) {
                    return strings(cx, &given);
                }
                let mut values = Vec::new();
                for (name, value) in std::env::vars_os() {
                    let (Some(name), Some(value)) = (name.to_str(), value.to_str()) else { continue };
                    if name == "NODE_CHANNEL_FD" && let Ok(fd) = value.parse::<i32>() {
                        let _ = vela_sys::fs::close_on_exec(fd);
                    }
                    values.push(cx.string(name)?.value());
                    values.push(cx.string(value)?.value());
                }
                Ok(cx.array_of(&values)?.value())
            })
        })
        .and_then(|module| {
            // Node's `process.reallyExit`: the run ends here with `code`; no `try` catches it.
            module.function("reallyExit", |_: &mut Cx, code: f64| -> Result<(), Throw> {
                Err(Throw::Vm(RunError::Exit(code as i32)))
            })
        })
        .and_then(|module| {
            // Pending host calls on an `unref`'d handle. Negative when one starts,
            // positive when it settles. They no longer keep the event loop alive.
            module.function("adjustKeepAlive", |cx: &mut Cx, delta: f64| {
                cx.adjust_unref_host(delta as i32);
            })
        })
        .and_then(|module| {
            // libuv's uv_os_umask: sets the mask, giving the one before (read when
            // `mask` is undefined, by setting it back).
            module.function("umask", |_: &mut Cx, mask: Option<f64>| -> f64 {
                use rustix::fs::Mode;
                let old = match mask {
                    Some(mask) => rustix::process::umask(Mode::from_raw_mode(mask as u32 as _)),
                    None => {
                        let old = rustix::process::umask(Mode::empty());
                        rustix::process::umask(old);
                        old
                    }
                };
                f64::from(old.as_raw_mode() as u32)
            })
        })
        .and_then(|module| {
            // Node's process_methods.chdir: 0, or libuv's (negative) error number.
            module.function("chdir", |cx: &mut Cx, directory: String| -> Result<f64, Throw> {
                check(cx, Scope::FileSystemRead, &directory)?;
                Ok(match std::env::set_current_dir(&directory) {
                    Ok(()) => 0.0,
                    Err(error) => f64::from(-error.raw_os_error().unwrap_or(22)),
                })
            })
        })
        .and_then(|module| {
            // Node's process._kill (uv_kill): 0, or libuv's (negative) error number.
            module.function("kill", |_: &mut Cx, pid: f64, signal: f64| -> f64 {
                use rustix::process::{Pid, Signal};
                let (pid, signal) = (pid as i32, signal as i32);
                let errno = |error: rustix::io::Errno| f64::from(-error.raw_os_error());
                let result = if signal == 0 {
                    match Pid::from_raw(pid.unsigned_abs() as i32) {
                        Some(target) if pid > 0 => rustix::process::test_kill_process(target),
                        Some(target) => rustix::process::test_kill_process_group(target),
                        None => rustix::process::test_kill_current_process_group(),
                    }
                } else {
                    let Some(signal) = Signal::from_named_raw(signal) else {
                        return errno(rustix::io::Errno::INVAL);
                    };
                    match Pid::from_raw(pid.unsigned_abs() as i32) {
                        Some(target) if pid > 0 => rustix::process::kill_process(target, signal),
                        Some(target) => rustix::process::kill_process_group(target, signal),
                        None => rustix::process::kill_current_process_group(signal),
                    }
                };
                match result {
                    Ok(()) => 0.0,
                    Err(error) => errno(error),
                }
            })
        })
        .and_then(|module| {
            // Replaces the program, so that only a failure returns: its errno and text.
            module.function("execve", |cx: &mut Cx, path: String, args: Vec<String>, env: Vec<String>| -> Result<(f64, String), Throw> {
                use std::os::unix::process::CommandExt as _;
                check(cx, Scope::ChildProcess, &path)?;
                // `execve` does not search `PATH`.
                let mut command = std::process::Command::new(if path.contains('/') { path } else { format!("./{path}") });
                if let Some((first, rest)) = args.split_first() {
                    command.arg0(first).args(rest);
                }
                command.env_clear().envs(env.chunks_exact(2).map(|pair| (&pair[0], &pair[1])));
                Ok(system_error(Err(command.exec())))
            })
        })
        .and_then(|module| {
            module.function("setCredential", |_: &mut Cx, kind: f64, id: f64| -> (f64, String) {
                use vela_sys::process::Credential;
                let which = match kind as u8 {
                    0 => Credential::User,
                    1 => Credential::EffectiveUser,
                    2 => Credential::Group,
                    _ => Credential::EffectiveGroup,
                };
                system_error(vela_sys::process::set_credential(which, id as u32))
            })
        })
        .and_then(|module| {
            module.function("setgroups", |_: &mut Cx, groups: Vec<f64>| -> (f64, String) {
                let groups: Vec<u32> = groups.into_iter().map(|group| group as u32).collect();
                system_error(vela_sys::process::set_groups(&groups))
            })
        })
        .and_then(|module| {
            module.function("initgroups", |_: &mut Cx, user: String, group: f64| -> (f64, String) {
                system_error(vela_sys::process::init_groups(&user, group as u32))
            })
        })
        .and_then(|module| {
            module.function("userId", |_: &mut Cx, name: String| -> f64 { vela_sys::process::user_id(&name).map_or(-1.0, f64::from) })
        })
        .and_then(|module| {
            module.function("groupId", |_: &mut Cx, name: String| -> f64 { vela_sys::process::group_id(&name).map_or(-1.0, f64::from) })
        })
        .and_then(|module| {
            module.function("userName", |_: &mut Cx, id: f64| -> Option<String> { vela_sys::passwd_of(id as u32).ok().map(|user| user.username) })
        })
        .and_then(|module| module.function("getuid", |_: &mut Cx| -> f64 { f64::from(rustix::process::getuid().as_raw()) }))
        .and_then(|module| module.function("geteuid", |_: &mut Cx| -> f64 { f64::from(rustix::process::geteuid().as_raw()) }))
        .and_then(|module| module.function("getgid", |_: &mut Cx| -> f64 { f64::from(rustix::process::getgid().as_raw()) }))
        .and_then(|module| module.function("getegid", |_: &mut Cx| -> f64 { f64::from(rustix::process::getegid().as_raw()) }))
        .and_then(|module| {
            // The process's groups, the effective one always among them.
            module.function("getgroups", |_: &mut Cx| -> Vec<f64> {
                let own = rustix::process::getegid();
                let mut groups = rustix::process::getgroups().unwrap_or_default();
                if !groups.contains(&own) {
                    groups.push(own);
                }
                groups.into_iter().map(|group| f64::from(group.as_raw())).collect()
            })
        })
        .and_then(|module| {
            // What the program was started as, which need not be its path.
            module.function("argv0", |_: &mut Cx| -> String {
                std::env::args_os().next().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(exec_path)
            })
        })
        .and_then(|module| {
            // Node's process.abort: ends the process at once, as abort(3) does.
            module.function("abort", |_: &mut Cx| -> Result<(), Throw> { std::process::abort() })
        })
        .and_then(|module| module.function("writeString", |_: &mut Cx, fd: f64, text: String| write_fd(fd, text.as_bytes())))
        .and_then(|module| {
            module.function("writeBytes", |_: &mut Cx, fd: f64, bytes: vela_host::Typed<u8>| write_fd(fd, &bytes))
        })
        .and_then(|module| {
            module.function("setRawMode", |_: &mut Cx, fd: f64, raw: bool| -> Result<(), Throw> {
                thread_local! {
                    static MODES: std::cell::RefCell<std::collections::BTreeMap<i32, vela_sys::tty::RawMode>> =
                        const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
                }
                MODES.with_borrow_mut(|modes| {
                    let fd = fd as i32;
                    if raw && !modes.contains_key(&fd) {
                        modes.insert(fd, vela_sys::tty::RawMode::enter(fd).map_err(|err| Throw::error(err.to_string()))?);
                    } else if !raw && let Some(active) = modes.get_mut(&fd) {
                        active.restore().map_err(|err| Throw::error(err.to_string()))?;
                        modes.remove(&fd);
                    }
                    Ok(())
                })
            })
        })
        .and_then(|module| {
            module.function("isatty", |_: &mut Cx, fd: f64| -> bool { vela_sys::tty::is_terminal(fd as i32) })
        })
        .and_then(|module| {
            module.function("handleType", |_: &mut Cx, fd: f64| -> f64 { f64::from(net::handle_type(fd as i32)) })
        })
        .and_then(|module| {
            use std::os::fd::IntoRawFd;
            module.function("openTerminal", |_: &mut Cx, fd: f64| -> f64 {
                vela_sys::tty::reopen(fd as i32).map_or(fd, |own| f64::from(own.into_raw_fd()))
            })
        })
        .and_then(|module| {
            module.async_function("waitReadable", |fd: f64, resolver: vela_host::Resolver<()>| {
                let resolver = resolver.detached();
                let ready = resolver.on_ready(|resolver| resolver.resolve(()));
                // Where the system cannot wait for it, the resolver is dropped, which rejects.
                let _ = reactor::wait(fd as i32, reactor::Interest::Read, ready);
            })
        })
        .and_then(|module| module.function("cancelReadable", |_: &mut Cx, fd: f64| reactor::cancel(fd as i32)))
        .and_then(|module| {
            module.function("argv", |cx: &mut Cx| -> Result<JsValue, Throw> {
                match ARGV.get() {
                    Some(argv) => strings(cx, argv),
                    None => strings(cx, &[exec_path()]),
                }
            })
        })
        .and_then(|module| {
            module.function("execArgv", |cx: &mut Cx| -> Result<JsValue, Throw> {
                strings(cx, EXEC_ARGV.get().map_or(&[], |(args, _)| args))
            })
        })
        .and_then(|module| {
            module.function("envFiles", |cx: &mut Cx| -> Result<JsValue, Throw> {
                variables(cx, ENV_FILES.get().unwrap_or(&dotenv::Variables::new()))
            })
        })
        .and_then(|module| {
            module.function("parseEnv", |cx: &mut Cx, content: String| -> Result<JsValue, Throw> {
                let mut parsed = dotenv::Variables::new();
                dotenv::parse(&content, &mut parsed);
                variables(cx, &parsed)
            })
        })
        .and_then(|module| {
            module.function("takeDependencies", |cx: &mut Cx| -> Result<JsValue, Throw> {
                strings(cx, &DEPENDENCIES.take())
            })
        })
        .and_then(|module| {
            module.function("nodeOptions", |cx: &mut Cx| -> Result<JsValue, Throw> {
                strings(cx, NODE_FLAGS.get().map_or(&[], Vec::as_slice))
            })
        })
        .and_then(|module| module.function("sleep", |_: &mut Cx, ms: u32| {
            std::thread::sleep(std::time::Duration::from_millis(u64::from(ms)));
        }))
        .and_then(|module| {
            module.function("allowNativesSyntax", |_: &mut Cx, allowed: Option<bool>| -> bool {
                use std::sync::atomic::Ordering;
                if let Some(allowed) = allowed {
                    vela_vm::NATIVES_SYNTAX.store(allowed, Ordering::Relaxed);
                }
                vela_vm::NATIVES_SYNTAX.load(Ordering::Relaxed)
            })
        })
        .and_then(|module| module.function("requestGC", |cx: &mut Cx| cx.request_collection()))
        .and_then(|module| module.function("exposeGC", |cx: &mut Cx| cx.expose_collection()))
        .and_then(|module| {
            module.function("evalSource", |_: &mut Cx| -> Option<String> {
                EXEC_ARGV.get().and_then(|(_, eval)| eval.clone())
            })
        })
        .and_then(|module| {
            module.function("loopMetrics", |cx: &mut Cx| -> Result<JsValue, Throw> {
                let metrics = vela_host::loop_metrics();
                let counts = [metrics.loops, metrics.events, metrics.waiting].map(|count| cx.number(count as f64));
                Ok(cx.array_of(&counts)?.value())
            })
        })
        .and_then(|module| {
            module.function("loopTimes", |cx: &mut Cx| -> Result<JsValue, Throw> {
                let metrics = vela_host::loop_metrics();
                let origin = started();
                let since = |at: Option<Instant>| at.map_or(-1.0, |at| at.saturating_duration_since(origin).as_secs_f64() * 1e3);
                let times = [since(metrics.started), since(metrics.ended), metrics.idle.as_secs_f64() * 1e3].map(|time| cx.number(time));
                Ok(cx.array_of(&times)?.value())
            })
        })
        .and_then(|module| {
            module.function("resourceUsage", |cx: &mut Cx| -> Result<JsValue, Throw> {
                let values = vela_sys::resource_usage().map(|value| cx.number(value));
                Ok(cx.array_of(&values)?.value())
            })
        })
        .and_then(|module| {
            module.function("threadCpuUsage", |cx: &mut Cx| -> Result<JsValue, Throw> {
                let values = vela_sys::thread_cpu_time().map(|value| cx.number(value));
                Ok(cx.array_of(&values)?.value())
            })
        })
        .and_then(|module| {
            module.function("heapStatistics", |cx: &mut Cx| -> Result<JsValue, Throw> {
                let (heap, limit) = cx.heap_statistics();
                let values = [heap.total, heap.used, heap.external, heap.buffers, heap.allocated, limit];
                let values = values.map(|value| cx.number(value as f64));
                Ok(cx.array_of(&values)?.value())
            })
        })
        .and_then(|module| {
            // The heap is walked when this returns; `heapSnapshot` then gives the text.
            module.function("requestHeapSnapshot", |cx: &mut Cx, numbers: bool| cx.request_heap_snapshot(numbers))
        })
        .and_then(|module| {
            module.function("heapSnapshot", |cx: &mut Cx| -> Result<TypedArray<u8>, Throw> {
                let text = cx.heap_snapshot().unwrap_or_default();
                cx.new_typed_array(&text)
            })
        })
        .and_then(|module| {
            module.function("residentMemory", |_: &mut Cx| -> f64 {
                vela_sys::process::usage(std::process::id() as i32).map_or(0.0, |usage| usage.resident as f64)
            })
        })
        .and_then(|module| module.function("availableMemory", |_: &mut Cx| -> f64 { vela_sys::free_memory() as f64 }))
        .and_then(|module| {
            module.function("processCpuUsage", |cx: &mut Cx, pid: i32| -> Result<JsValue, Throw> {
                let Ok(usage) = vela_sys::process::usage(pid) else { return Ok(cx.undefined()) };
                let values = [cx.number(usage.user), cx.number(usage.system)];
                Ok(cx.array_of(&values)?.value())
            })
        })
        .and_then(|module| {
            // A worker that cannot watch its parent runs on.
            module.function("endWith", |_: &mut Cx, pid: i32, files: Vec<String>| {
                let _ = vela_sys::process::end_with(pid, files);
            })
        })
        .and_then(|module| module.function("shareLoop", |_: &mut Cx, path: String| worker::share_loop(&path)))
        .and_then(|module| module.function("watchLoop", |_: &mut Cx, path: String| -> u32 { worker::watch_loop(&path) }))
        .and_then(|module| {
            module.function("watchedLoop", |cx: &mut Cx, id: u32| -> Result<JsValue, Throw> {
                let values = worker::watched_loop(id).map(|value| cx.number(value));
                Ok(cx.array_of(&values)?.value())
            })
        })
        .and_then(|module| module.function("unwatchLoop", |_: &mut Cx, id: u32| worker::unwatch_loop(id)))
        .and_then(|module| {
            // Vela's own file, so whatever the program may write.
            module.function("removeLoopFile", |_: &mut Cx, path: String| {
                let _ = std::fs::remove_file(path);
            })
        })
        .and_then(|module| module.function("execPath", |_: &mut Cx| -> String { exec_path() }))
        .and_then(|module| module.function("pid", |_: &mut Cx| -> f64 { f64::from(std::process::id()) }))
        .and_then(|module| {
            module.function("ppid", |_: &mut Cx| -> f64 {
                #[cfg(unix)]
                return f64::from(std::os::unix::process::parent_id());
                #[cfg(not(unix))]
                return 0.0;
            })
        })
        .and_then(|module| {
            // Seconds and nanoseconds since an arbitrary point, as Node's `process.hrtime()`.
            module.function("hrtime", |cx: &mut Cx| -> Result<JsValue, Throw> {
                let elapsed = started().elapsed();
                let parts = [cx.number(elapsed.as_secs() as f64), cx.number(f64::from(elapsed.subsec_nanos()))];
                Ok(cx.array_of(&parts)?.value())
            })
        })
        .and_then(|module| {
            module.function("uptime", |_: &mut Cx| -> f64 { started().elapsed().as_secs_f64() })
        })
        .and_then(|module| {
            module.function("getAsyncContext", |cx: &mut Cx| -> JsValue { cx.get_async_context() })
        })
        .and_then(|module| {
            module.function("setAsyncContext", |cx: &mut Cx, val: JsValue| -> Result<JsValue, Throw> {
                cx.set_async_context(val)
            })
        })
        .expect("vela:node/process registers once");
    // Node's `internalBinding('trace_events')`: Vela does not trace, so nothing is
    // recorded and no category is enabled.
    registry
        .module("vela:node/trace_events")
        .function("trace", |_: &mut Cx, _phase: f64, _category: String, _name: String, _id: f64, _data: Option<JsValue>| {})
        .and_then(|module| module.function("isTraceCategoryEnabled", |_: &mut Cx, _category: String| -> bool { false }))
        .and_then(|module| {
            module.function("getCategoryEnabledBuffer", |cx: &mut Cx, _category: String| -> Result<JsValue, Throw> {
                Ok(cx.new_typed_array::<u8>(&[0])?.value())
            })
        })
        .and_then(|module| module.function("usePerfetto", |_: &mut Cx| -> bool { false }))
        .expect("vela:node/trace_events registers once");
    // Node's `BuiltinModule.exists`: whether `id` (no `node:`) is a built-in module.
    registry
        .module("vela:node/builtins")
        .function("exists", |_: &mut Cx, id: String| -> bool {
            SOURCES.iter().any(|(name, _)| name.strip_prefix("node:").is_some_and(|name| name.strip_suffix(".ts").unwrap_or(name) == id))
        })
        .expect("vela:node/builtins registers once");
    // Node's `internalBinding('icu').getStringWidth`: the columns a string takes in a
    // terminal.
    registry
        .module("vela:node/icu")
        .function(
            "getStringWidth",
            |_: &mut Cx, text: String, _ambiguous_as_full_width: Option<bool>, _expand_emoji_sequence: Option<bool>| -> f64 {
                f64::from(width::string_width(&text))
            },
        )
        .expect("vela:node/icu registers once");
    // Node's `internalBinding('diagnostics_channel')`: the channels Node's C++ publishes
    // to. Vela's host publishes to none yet.
    registry
        .module("vela:node/diagnostics_channel")
        .function("subscribers", |cx: &mut Cx| -> Result<JsValue, Throw> { Ok(cx.new_typed_array::<u32>(&[])?.value()) })
        .and_then(|module| module.function("linkNativeChannel", |_: &mut Cx, _callback: JsValue| {}))
        .and_then(|module| module.function("notifyChannelActive", |_: &mut Cx, _index: f64| sqlite::set_traced(true)))
        .and_then(|module| module.function("notifyChannelInactive", |_: &mut Cx, _index: f64| sqlite::set_traced(false)))
        .expect("vela:node/diagnostics_channel registers once");
    // Node's `internalBinding('uv')`: libuv's error numbers, names and messages.
    registry
        .module("vela:node/uv")
        .function("errorList", |_: &mut Cx| -> Vec<(f64, String, String)> {
            UV_ERRORS.iter().map(|&(name, linux, macos, message)| (f64::from(uv_code(linux, macos)), name.to_string(), message.to_string())).collect()
        })
        .and_then(|module| {
            module.function("getErrorMessage", |_: &mut Cx, err: f64| -> String {
                let err = err as i32;
                UV_ERRORS
                    .iter()
                    .find(|&&(_, linux, macos, _)| uv_code(linux, macos) == err)
                    .map(|&(_, _, _, message)| message.to_string())
                    .unwrap_or_else(|| format!("Unknown system error {err}"))
            })
        })
        .expect("vela:node/uv registers once");
    // Node's `internalBinding('errors')` source lookup: line `line` (1-based) of file `path`.
    registry
        .module("vela:node/errors")
        .function("sourceLine", |_: &mut Cx, path: String, line: f64| -> Option<String> {
            let line_no = line as usize;
            if let Some(text) = vela_vm::eval_source_line(&path, line_no) {
                return Some(text);
            }
            // A module's frames have its URL.
            let path = match ::url::Url::parse(&path) {
                Ok(url) if url.scheme() == "file" => url.to_file_path().ok()?,
                _ => path.into(),
            };
            if let Some(text) = path.to_str().and_then(|path| vela_vm::eval_source_line(path, line_no)) {
                return Some(text);
            }
            if !permission::may_load(&path) {
                return None;
            }
            let text = std::fs::read_to_string(path).ok()?;
            text.lines().nth(line_no.checked_sub(1)?).map(str::to_string)
        })
        .expect("vela:node/errors registers once");
    install_os(registry);
    sea::install(registry);
    buffer::install(registry);
    path::install(registry);
    permission::install(registry);
    process_wrap::install(registry);
    crypto::install(registry);
    encoding::install(registry);
    dgram::install(registry);
    dns::install(registry);
    fs::install(registry);
    cp::install(registry);
    fs_watch::install(registry);
    histogram::install(registry);
    http2::install(registry);
    loop_delay::install(registry);
    net::install(registry);
    performance::install(registry);
    http_parser::install(registry);
    report::install(registry);
    signal::install(registry);
    sqlite::install(registry);
    tls::install(registry);
    url::install(registry);
    wasm::install(registry);
    worker::install(registry);
    zlib::install(registry);
    temporal::install(registry);
}

/// What Node's `CollectUVExceptionInfo` puts in a binding's `ctx` when `syscall` failed:
/// `errno` (libuv's number), `code`, `message` and `syscall`.
fn fill_context(cx: &mut Cx, ctx: Object, error: &std::io::Error, syscall: &str) -> Result<(), Throw> {
    let (errno, code, message) = uv_error(error.raw_os_error().unwrap_or(EINVAL));
    let errno = cx.number(f64::from(errno));
    cx.set(ctx, "errno", errno)?;
    let code = cx.string(code)?;
    cx.set(ctx, "code", code)?;
    let message = cx.string(message)?;
    cx.set(ctx, "message", message)?;
    let syscall = cx.string(syscall)?;
    cx.set(ctx, "syscall", syscall)
}

/// EINVAL, the same on Linux and macOS: for an error with no errno.
const EINVAL: i32 = 22;

/// A binding's result, as Node's: the value, or `undefined` with `ctx` filled in.
fn checked<T>(cx: &mut Cx, ctx: Object, result: std::io::Result<T>, syscall: &str) -> Result<Option<T>, Throw> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) => fill_context(cx, ctx, &error, syscall).map(|()| None),
    }
}

/// A name to number table as a plain object.
fn constants_object(cx: &mut Cx, table: impl IntoIterator<Item = (&'static str, f64)>) -> Result<JsValue, Throw> {
    let object = cx.new_object()?;
    for (name, number) in table {
        let number = cx.number(number);
        cx.set(object, name, number)?;
    }
    Ok(object.value())
}

/// One CPU as Node's binding lists it: model, speed (MHz), then user, nice, sys, idle and
/// irq times (ms).
type CpuRecord = (String, f64, f64, f64, f64, f64, f64);

/// One interface address as Node's binding lists it: name, address, netmask, family, MAC,
/// internal, scope id (-1 for none).
/// uid, gid, username, homedir, shell: what `os.userInfo()` reads.
type UserRecord = (f64, f64, String, String, Option<String>);
type InterfaceRecord = (String, String, String, String, String, bool, f64);

/// Node's `internalBinding('os')` and `internalBinding('constants').os`, from libuv's calls
/// (`vela_sys`).
fn install_os(registry: &mut Registry) {
    registry
        .module("vela:node/os")
        .function("signals", |cx: &mut Cx| -> Result<JsValue, Throw> {
            constants_object(cx, signals().iter().map(|&(name, number)| (name, f64::from(number))))
        })
        .and_then(|module| {
            module.function("errno", |cx: &mut Cx| -> Result<JsValue, Throw> {
                constants_object(cx, vela_sys::errno_constants().into_iter().map(|(name, n)| (name, f64::from(n))))
            })
        })
        .and_then(|module| {
            module.function("dlopen", |cx: &mut Cx| -> Result<JsValue, Throw> {
                constants_object(cx, vela_sys::dlopen_constants().into_iter().map(|(name, n)| (name, f64::from(n))))
            })
        })
        .and_then(|module| {
            module.function("getCPUs", |_: &mut Cx| -> Vec<CpuRecord> {
                vela_sys::cpu_info()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|cpu| {
                        let ms = |n: u64| n as f64;
                        (cpu.model, ms(cpu.speed), ms(cpu.user), ms(cpu.nice), ms(cpu.sys), ms(cpu.idle), ms(cpu.irq))
                    })
                    .collect()
            })
        })
        .and_then(|module| module.function("getFreeMem", |_: &mut Cx| -> f64 { vela_sys::free_memory() as f64 }))
        .and_then(|module| module.function("getTotalMem", |_: &mut Cx| -> f64 { vela_sys::total_memory() as f64 }))
        .and_then(|module| module.function("getLoadAvg", |_: &mut Cx| -> Vec<f64> { vela_sys::load_average().to_vec() }))
        .and_then(|module| {
            module.function("getAvailableParallelism", |_: &mut Cx| -> f64 {
                std::thread::available_parallelism().map_or(1.0, |n| n.get() as f64)
            })
        })
        .and_then(|module| module.function("isBigEndian", |_: &mut Cx| -> bool { cfg!(target_endian = "big") }))
        .and_then(|module| {
            // Type, version, release and machine (`uv_os_uname`).
            module.function("getOSInformation", |_: &mut Cx| -> Vec<String> {
                vela_sys::uname().map_or_else(
                    |_| vec![String::new(); 4],
                    |names| vec![names.sysname, names.version, names.release, names.machine],
                )
            })
        })
        .and_then(|module| {
            module.function("getUptime", |cx: &mut Cx, ctx: Object| -> Result<Option<f64>, Throw> {
                checked(cx, ctx, vela_sys::uptime(), "uv_uptime")
            })
        })
        .and_then(|module| {
            module.function("getHostname", |cx: &mut Cx, ctx: Object| -> Result<Option<String>, Throw> {
                checked(cx, ctx, vela_sys::hostname(), "uv_os_gethostname")
            })
        })
        .and_then(|module| {
            // The user database's home directory (`uv_os_homedir` once `HOME` is unset).
            module.function("getPasswdHome", |cx: &mut Cx, ctx: Object| -> Result<Option<String>, Throw> {
                checked(cx, ctx, vela_sys::passwd().map(|user| user.homedir), "uv_os_homedir")
            })
        })
        .and_then(|module| {
            module.function("getInterfaceAddresses", |cx: &mut Cx, ctx: Object| -> Result<Option<Vec<InterfaceRecord>>, Throw> {
                let addresses = vela_sys::interface_addresses().map(|addresses| {
                    addresses
                        .into_iter()
                        .map(|a| {
                            let mac = a.mac.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":");
                            let family = if a.address.is_ipv4() { "IPv4" } else { "IPv6" };
                            let scope = a.scope_id.map_or(-1.0, f64::from);
                            (a.name, a.address.to_string(), a.netmask.to_string(), family.to_string(), mac, a.internal, scope)
                        })
                        .collect()
                });
                checked(cx, ctx, addresses, "uv_interface_addresses")
            })
        })
        .and_then(|module| {
            module.function("getPriority", |cx: &mut Cx, pid: f64, ctx: Object| -> Result<Option<f64>, Throw> {
                checked(cx, ctx, vela_sys::get_priority(pid as i32).map(f64::from), "uv_os_getpriority")
            })
        })
        .and_then(|module| {
            module.function("setPriority", |cx: &mut Cx, pid: f64, priority: f64, ctx: Object| -> Result<f64, Throw> {
                let result = vela_sys::set_priority(pid as i32, priority as i32);
                Ok(match checked(cx, ctx, result, "uv_os_setpriority")? {
                    Some(()) => 0.0,
                    None => -1.0,
                })
            })
        })
        .and_then(|module| {
            // uid, gid, username, homedir, shell (`uv_os_get_passwd`).
            module.function(
                "getUserInfo",
                |cx: &mut Cx, ctx: Object| -> Result<Option<UserRecord>, Throw> {
                    let user = vela_sys::passwd().map(|user| {
                        (f64::from(user.uid), f64::from(user.gid), user.username, user.homedir, user.shell)
                    });
                    checked(cx, ctx, user, "uv_os_get_passwd")
                },
            )
        })
        .expect("vela:node/os registers once");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_knows_the_sources() {
        assert_eq!(SOURCES.len(), FACTS.len());
        for ((name, source), &facts) in SOURCES.iter().zip(FACTS) {
            assert_eq!(SourceFacts::of(source), facts, "{name}");
        }
    }
}
