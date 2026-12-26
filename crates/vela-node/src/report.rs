// Ported from Node.js v26.12.1, src/node_report.cc, node_report_module.cc, node_report_utils.cc and
// json_utils.h (MIT: see crates/vela-node/LICENSE).

//! Node's diagnostic report: what `process.report` and the `--report-*` flags write. The fields and
//! their order are Node's. What Vela does not know is left out, or empty: it has no native frames to
//! show, and none of the handles that only libuv has.

use std::cell::{Cell, RefCell};
use std::fmt::{Display, Write as _};
use std::io::Write as _;
use std::net::SocketAddr;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::path::Path;
use std::time::Instant;

use rustix::net::{SocketAddrAny, SocketAddrUnix, sockopt};
use vela_host::{IntoJs, Persistent, Registry};
use vela_vm::{Cx, Function, HeapStatistics, JsValue, StackFrame, Throw};

use crate::permission::{Scope, check};

/// `NODE_REPORT_VERSION`.
const VERSION: u32 = 5;

/// V8's spaces. Vela's heap is one: all of it is in [WHOLE].
const HEAP_SPACES: [&str; 13] = [
    "read_only_space", "new_space", WHOLE, "code_space", "shared_space", "trusted_space",
    "shared_trusted_space", "new_large_object_space", "large_object_space", "code_large_object_space",
    "shared_large_object_space", "shared_trusted_large_object_space", "trusted_large_object_space",
];
const WHOLE: &str = "old_space";

/// What JavaScript names by its place here (vela/report_binding.ts), and the flag that sets it first.
const SWITCHES: [&str; 6] = [
    "--report-compact", "--report-exclude-network", "--report-exclude-env", "--report-on-fatalerror",
    "--report-on-signal", "--report-uncaught-exception",
];
const COMPACT: usize = 0;
const EXCLUDE_NETWORK: usize = 1;
const EXCLUDE_ENV: usize = 2;
const ON_FATAL_ERROR: usize = 3;
const ON_SIGNAL: usize = 4;

const NAMES: [&str; 3] = ["--report-dir", "--report-filename", "--report-signal"];
const DIRECTORY: usize = 0;
const FILENAME: usize = 1;
const SIGNAL: usize = 2;

#[derive(Clone)]
struct Settings {
    switches: [bool; SWITCHES.len()],
    names: [String; NAMES.len()],
}

impl Settings {
    /// What the command line says.
    fn given() -> Self {
        let mut settings = Self { switches: Default::default(), names: Default::default() };
        settings.names[SIGNAL] = "SIGUSR2".into();
        for pair in crate::NODE_FLAGS.get().map_or(&[][..], Vec::as_slice).chunks_exact(2) {
            if let Some(at) = SWITCHES.iter().position(|name| *name == pair[0]) {
                settings.switches[at] = pair[1] == "true";
            } else if let Some(at) = NAMES.iter().position(|name| *name == pair[0]) {
                settings.names[at] = pair[1].clone();
                // `Implies("--report-signal", "--report-on-signal")`.
                settings.switches[ON_SIGNAL] |= at == SIGNAL;
            }
        }
        settings
    }
}

thread_local! {
    static SETTINGS: RefCell<Option<Settings>> = const { RefCell::new(None) };
    /// How many files were named: the last part of a name.
    static NAMED: Cell<u32> = const { Cell::new(0) };
    /// The version of Node-API, which the crate that has it tells [versions].
    static NAPI: RefCell<String> = const { RefCell::new(String::new()) };
}

fn settings<R>(with: impl FnOnce(&mut Settings) -> R) -> R {
    SETTINGS.with_borrow_mut(|settings| with(settings.get_or_insert_with(Settings::given)))
}

/// `process.versions`, in its order.
fn versions() -> [(&'static str, String); 7] {
    [
        ("node", "26.12.1".into()),
        ("modules", "147".into()),
        ("napi", NAPI.with_borrow(String::clone)),
        ("vela", env!("CARGO_PKG_VERSION").into()),
        ("zlib", "1.3.1".into()),
        ("openssl", "3.0.0".into()),
        ("sqlite", vela_sys::sqlite::version().into()),
    ]
}

/// Node's `JSONWriter`.
struct Json {
    out: String,
    compact: bool,
    indent: usize,
    after_value: bool,
}

impl Json {
    fn new(compact: bool) -> Self {
        let mut json = Self { out: String::new(), compact, indent: 0, after_value: false };
        json.open(None, '{');
        json
    }

    fn line(&mut self) {
        if !self.compact {
            self.out.push('\n');
        }
    }

    fn advance(&mut self) {
        if !self.compact {
            self.out.extend(std::iter::repeat_n(' ', self.indent));
        }
    }

    fn begin(&mut self, key: Option<&str>) {
        if self.after_value {
            self.out.push(',');
        }
        self.line();
        self.advance();
        if let Some(key) = key {
            self.quoted(key);
            self.out.push(':');
            if !self.compact {
                self.out.push(' ');
            }
        }
        self.after_value = true;
    }

    fn quoted(&mut self, text: &str) {
        self.out.push('"');
        for c in text.chars() {
            match c {
                '\\' => self.out.push_str("\\\\"),
                '"' => self.out.push_str("\\\""),
                '\x08' => self.out.push_str("\\b"),
                '\t' => self.out.push_str("\\t"),
                '\n' => self.out.push_str("\\n"),
                '\x0c' => self.out.push_str("\\f"),
                '\r' => self.out.push_str("\\r"),
                '\0'..' ' => {
                    let _ = write!(self.out, "\\u{:04x}", c as u32);
                }
                c => self.out.push(c),
            }
        }
        self.out.push('"');
    }

    fn open(&mut self, key: Option<&str>, bracket: char) {
        self.begin(key);
        self.out.push(bracket);
        self.indent += 2;
        self.after_value = false;
    }

    fn close(&mut self, bracket: char) {
        self.line();
        self.indent -= 2;
        self.advance();
        self.out.push(bracket);
        if self.indent == 0 {
            self.out.push('\n');
        }
        self.after_value = true;
    }

    fn object(&mut self, key: &str, fields: impl FnOnce(&mut Self)) {
        self.open(Some(key), '{');
        fields(self);
        self.close('}');
    }

    fn array(&mut self, key: &str, elements: impl FnOnce(&mut Self)) {
        self.open(Some(key), '[');
        elements(self);
        self.close(']');
    }

    fn text(&mut self, key: &str, value: &str) {
        self.begin(Some(key));
        self.quoted(value);
    }

    /// A number, a boolean or null.
    fn plain(&mut self, key: &str, value: impl Display) {
        self.begin(Some(key));
        let _ = write!(self.out, "{value}");
    }

    fn element(&mut self, value: &str) {
        self.begin(None);
        self.quoted(value);
    }

    /// Another report, as an element.
    fn foreign(&mut self, json: &str) {
        self.begin(None);
        let indent = " ".repeat(self.indent);
        for (at, line) in json.split('\n').enumerate() {
            if at > 0 {
                self.out.push('\n');
            }
            self.out.push_str(&indent);
            self.out.push_str(line);
        }
    }
}

/// A number as C++'s streams write a `double`: six digits, as `%g` has them.
struct General(f64);

impl Display for General {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let scientific = format!("{:.5e}", self.0);
        let Some((digits, exponent)) = scientific.split_once('e') else { return f.write_str(&scientific) };
        let exponent: i32 = exponent.parse().unwrap_or(0);
        let trimmed = |text: &str| match text.contains('.') {
            true => text.trim_end_matches('0').trim_end_matches('.').to_owned(),
            false => text.to_owned(),
        };
        if (-4..6).contains(&exponent) {
            f.write_str(&trimmed(&format!("{:.*}", (5 - exponent) as usize, self.0)))
        } else {
            write!(f, "{}e{}{:02}", trimmed(digits), if exponent < 0 { '-' } else { '+' }, exponent.abs())
        }
    }
}

fn hexadecimal(address: usize) -> String {
    format!("0x{address:016x}")
}

/// The plain names of the functions of `frames` ("" for one without), as V8's `StackTrace` has them, and
/// their places. Those of built-in functions are not in it.
pub(crate) fn stack_places(frames: &[StackFrame]) -> impl Iterator<Item = (&str, String)> {
    frames.iter().filter(|frame| frame.line != 0).map(|frame| {
        let name = frame.function_name.as_deref().filter(|name| !name.starts_with('<')).unwrap_or_default();
        (name, format!("{}:{}:{}", frame.file, frame.line, frame.column))
    })
}

/// `frames` as a report has them.
pub fn stack_lines(frames: &[StackFrame]) -> Vec<String> {
    stack_places(frames).map(|(name, place)| format!("at {name} ({place})")).collect()
}

/// Writes the handles of the event loop: libuv's `uv_walk`. Each module that has some calls [handle](Self::handle).
pub(crate) struct Walk<'a> {
    to: To<'a>,
    exclude_network: bool,
    /// Whether one of them keeps the loop going.
    alive: bool,
    /// The descriptors of the pipes to this program's workers.
    to_workers: Vec<i32>,
}

impl Walk<'_> {
    /// Whether pipe `fd` is one to a worker, of which only the list tells: in Node there is none.
    pub(crate) fn leaves_out(&self, fd: Option<i32>) -> bool {
        matches!(&self.to, To::List(_)) && fd.is_some_and(|fd| self.to_workers.contains(&fd))
    }
}

/// Where the handles go.
enum To<'a> {
    Json(&'a mut Json),
    /// Those that keep the loop alive.
    List(&'a mut Vec<Resource>),
}

/// What keeps the loop alive, as `--process-timeout` tells it: by the name of its class in Node.
pub(crate) struct Resource {
    pub name: &'static str,
    pub details: String,
    pub count: usize,
}

/// `ResourceList::Add`: merges those that are alike.
fn add(list: &mut Vec<Resource>, name: &'static str, details: String, count: usize) {
    match list.iter_mut().find(|known| known.name == name && known.details == details) {
        Some(known) => known.count += count,
        None => list.push(Resource { name, details, count }),
    }
}

/// What JavaScript knows of what keeps the loop alive: how many ports do, and the files that
/// `fs.watchFile` watches, as in [Script::polled].
pub type Kept = (u32, Vec<String>);

/// What keeps this thread's loop alive. `FormatProcessTimeoutDiagnostics` of src/node_watchdog.cc.
/// `in_timer`: the callback of a timer runs.
pub(crate) fn resources(cx: &mut Cx, host: &Registry, (ports, polled): &Kept, in_timer: bool) -> Vec<Resource> {
    let mut list = Vec::new();
    // Those that watch with a timer, and those that wait for the file's state.
    let polling = |how| polled.iter().filter(|polled| polled.starts_with(how)).count();
    if cx.host_calls_alive() > *ports as usize {
        let mut stats = polling('1');
        for id in cx.host_calls() {
            let name = match host.module_of(id) {
                Some("vela:node/fs") if stats > 0 => {
                    stats -= 1;
                    continue;
                }
                Some("vela:node/fs") => "FSReqCallback",
                Some("vela:node/dns") => "GetAddrInfoReqWrap",
                // They are of the handles below.
                Some("vela:node/fs_watch" | "vela:node/signal" | "vela:node/dgram") => continue,
                // Vela does not know of what class each of the others is in Node.
                _ => "Pending host call",
            };
            add(&mut list, name, String::new(), 1);
        }
    }
    let mut to_workers = Vec::new();
    crate::process_wrap::workers(|worker| to_workers.extend(&worker.pipes));
    let mut walk = Walk { to: To::List(&mut list), exclude_network: true, alive: false, to_workers };
    walk_handles(&mut walk);
    for path in polled.iter().filter_map(|polled| polled.strip_prefix(['1', '2'])) {
        add(&mut list, "StatWatcher", format!("watching {path}"), 1);
    }
    if *ports > 0 {
        add(&mut list, "MessagePort", String::new(), *ports as usize);
    }
    let timer = cx.next_timer();
    let refed = timer.map_or(0, |(_, refed)| refed as usize).saturating_sub(polling('2'));
    match timer {
        // Node's timer does not run while timers do.
        _ if in_timer => add(&mut list, "Timeout", String::new(), refed + 1),
        Some((due, _)) if refed > 0 => add(&mut list, "Timeout", format!("next due in {}ms", due.max(0)), refed),
        _ => {}
    }
    list
}

thread_local! {
    /// What tells of [Kept].
    static KEPT: RefCell<Option<Persistent<Function>>> = const { RefCell::new(None) };
}

/// The JavaScript function that gives [Kept], as a pair; none without `--process-timeout`.
pub fn tells_kept(cx: &mut Cx) -> Option<JsValue> {
    KEPT.with_borrow(|kept| kept.as_ref()?.into_js(cx).ok())
}

fn walk_handles(walk: &mut Walk) {
    crate::net::walk(walk);
    crate::dgram::walk(walk);
    crate::process_wrap::walk(walk);
    crate::signal::walk(walk);
    for (_, path, refed) in vela_sys::watch::all() {
        walk.handle("fs_event", true, refed, path.as_ptr().addr(), |walk| walk.text("filename", &path));
    }
}

impl Walk<'_> {
    /// A handle by libuv's name of its kind. `address` tells it from the others: where Vela
    /// has it or, of one that JavaScript or another thread keeps, where the report does.
    pub(crate) fn handle(&mut self, kind: &str, active: bool, refed: bool, address: usize, more: impl FnOnce(&mut Self)) {
        self.alive |= active && refed;
        match &mut self.to {
            To::Json(json) => {
                json.open(None, '{');
                json.text("type", kind);
                json.plain("is_active", active);
                json.plain("is_referenced", refed);
                json.text("address", &hexadecimal(address));
            }
            To::List(list) => {
                if active && refed {
                    let name = match kind {
                        "poll" => return add(list, "libuv handle", "poll".to_owned(), 1),
                        "tcp" => "TCPSocketWrap",
                        "pipe" => "PipeWrap",
                        "udp" => "UDPWrap",
                        "process" => "ProcessWrap",
                        "fs_event" => "FSEventWrap",
                        "signal" => "SignalWrap",
                        _ => "libuv handle",
                    };
                    list.push(Resource { name, details: String::new(), count: 1 });
                    more(self);
                    if let To::List(list) = &mut self.to
                        && let Some(Resource { name, details, count }) = list.pop()
                    {
                        add(list, name, details, count);
                    }
                }
                return;
            }
        }
        more(self);
        if let To::Json(json) = &mut self.to {
            json.close('}');
        }
    }

    /// One more detail of the handle that is told of, when it is for the list.
    fn detail(&mut self, text: &str) {
        if let To::List(list) = &mut self.to
            && let Some(one) = list.last_mut()
        {
            one.details = if one.details.is_empty() { text.to_owned() } else { format!("{}, {text}", one.details) };
        }
    }

    /// The process is a worker of this program.
    pub(crate) fn worker(&mut self, thread: u32, name: &str) {
        if let To::List(list) = &mut self.to
            && let Some(one) = list.last_mut()
        {
            one.name = "Worker";
            one.details = format!("thread {thread}, name '{name}'");
        }
    }

    pub(crate) fn number(&mut self, key: &str, value: impl Display) {
        match &mut self.to {
            To::Json(json) => json.plain(key, value),
            To::List(_) if key == "pid" => self.detail(&format!("pid {value}")),
            To::List(_) => {}
        }
    }

    pub(crate) fn text(&mut self, key: &str, value: &str) {
        match &mut self.to {
            To::Json(json) => json.text(key, value),
            To::List(_) if key == "filename" => self.detail(&format!("watching {value}")),
            To::List(_) => {}
        }
    }

    /// Where a socket is and what it is connected to, its buffers and its descriptor.
    pub(crate) fn socket(&mut self, fd: Option<BorrowedFd<'_>>, listens: bool) {
        if let To::List(list) = &mut self.to {
            let ip = |address: Option<SocketAddrAny>| address.and_then(|address| SocketAddr::try_from(address).ok());
            let local = ip(fd.and_then(|fd| rustix::net::getsockname(fd).ok()));
            let remote = ip(fd.and_then(|fd| rustix::net::getpeername(fd).ok().flatten()));
            let udp = list.last().is_some_and(|one| one.name == "UDPWrap");
            if listens
                && let Some(one) = list.last_mut()
            {
                if one.name == "TCPSocketWrap" {
                    one.name = "TCPServerWrap";
                }
            }
            match (local, remote) {
                (Some(local), _) if udp => self.detail(&format!("bound to {local}")),
                (Some(local), Some(remote)) => self.detail(&format!("{local} -> {remote}")),
                (Some(local), None) => self.detail(&format!("{} {local}", if listens { "listening on" } else { "local" })),
                _ => {}
            }
            if let Some(fd) = fd {
                self.detail(&format!("fd {}", fd.as_raw_fd()));
            }
            return;
        }
        self.endpoint("localEndpoint", fd.and_then(|fd| rustix::net::getsockname(fd).ok()));
        self.endpoint("remoteEndpoint", fd.and_then(|fd| rustix::net::getpeername(fd).ok().flatten()));
        self.number("sendBufferSize", fd.and_then(|fd| sockopt::socket_send_buffer_size(fd).ok()).unwrap_or(0));
        self.number("recvBufferSize", fd.and_then(|fd| sockopt::socket_recv_buffer_size(fd).ok()).unwrap_or(0));
        if let Some(fd) = fd {
            let fd = fd.as_raw_fd();
            self.number("fd", fd);
            if let Some(name) = usize::try_from(fd).ok().and_then(|fd| ["stdin", "stdout", "stderr"].get(fd)) {
                self.text("stdio", name);
            }
        }
    }

    fn endpoint(&mut self, name: &str, address: Option<SocketAddrAny>) {
        let Some(address) = address else { return self.number(name, "null") };
        if let Ok(path) = SocketAddrUnix::try_from(address.clone()) {
            return match path.path_bytes() {
                Some(path) => self.text(name, &String::from_utf8_lossy(path)),
                None => self.number(name, "null"),
            };
        }
        let Ok(address) = SocketAddr::try_from(address) else { return self.number(name, "null") };
        let host = if self.exclude_network { None } else { vela_sys::socket::host_name(address) };
        let ip = address.ip().to_string();
        let To::Json(json) = &mut self.to else { return };
        json.object(name, |json| {
            if let Some(host) = &host {
                json.text("host", host);
            }
            json.text(if address.is_ipv4() { "ip4" } else { "ip6" }, &ip);
            if host.is_none() {
                json.text("host", &ip);
            }
            json.plain("port", address.port());
        });
    }
}

/// The JavaScript part of a report.
#[derive(Default)]
struct Script {
    /// `stack` of the error, then its other properties, each a name and a value. `None` when it has none.
    error: Option<Vec<String>>,
    /// The first line and the frames, where the VM stopped.
    frames: Option<(String, Vec<String>)>,
    heap: Option<(HeapStatistics, usize)>,
    /// How many milliseconds from now the next timer is due, and how many the loop waits for.
    timer: Option<(i64, u32)>,
    /// The files `fs.watchFile` watches: `0` when the loop does not wait for it, `1` when it
    /// does, or `2` when that is with one of the timers; then the path.
    polled: Vec<String>,
    /// A call of the host is on its way.
    pending: bool,
    /// The reports of the workers.
    workers: Vec<String>,
}

impl Script {
    /// `trigger` is what the workers' reports say, for which it waits until `end` at most.
    fn of(cx: &mut Cx, trigger: &str, error: Option<Vec<String>>, polled: Vec<String>, end: Option<Instant>) -> Self {
        let (heap, timer, pending) = (Some(cx.heap_statistics()), cx.next_timer(), cx.host_calls_alive() > 0);
        let workers = crate::worker::reports(trigger, end);
        Self { error, frames: None, heap, timer, polled, pending, workers }
    }
}

fn made(event: &str, trigger: &str, filename: Option<&str>, compact: bool, script: &Script) -> String {
    let switches = settings(|settings| settings.switches);
    let mut json = Json::new(compact);
    json.object("header", |json| header(json, event, trigger, filename, switches[EXCLUDE_NETWORK]));
    json.object("javascriptStack", |json| javascript_stack(json, script));
    if let Some((heap, limit)) = script.heap {
        json.object("javascriptHeap", |json| javascript_heap(json, heap, limit));
    }
    json.array("nativeStack", |_| {});
    resource_usage(&mut json);
    json.array("libuv", |json| handles(json, script, switches[EXCLUDE_NETWORK]));
    json.array("workers", |json| script.workers.iter().for_each(|worker| json.foreign(worker)));
    if !switches[EXCLUDE_ENV] {
        json.object("environmentVariables", |json| {
            for (name, value) in std::env::vars_os() {
                json.text(&name.to_string_lossy(), &value.to_string_lossy());
            }
        });
    }
    json.object("userLimits", |json| {
        for (name, soft, hard) in vela_sys::user_limits() {
            json.object(name, |json| {
                for (name, limit) in [("soft", soft), ("hard", hard)] {
                    match limit {
                        Some(limit) => json.plain(name, limit),
                        None => json.text(name, "unlimited"),
                    }
                }
            });
        }
    });
    json.array("sharedObjects", |json| vela_sys::loaded_libraries().iter().for_each(|name| json.element(name)));
    json.close('}');
    json.out
}

fn process_id() -> u32 {
    // A worker is a thread of the program.
    crate::told("__VELA_PID").and_then(|pid| pid.parse().ok()).unwrap_or_else(std::process::id)
}

fn thread_id() -> u32 {
    crate::told("__VELA_WORKER_THREAD_ID").and_then(|id| id.parse().ok()).unwrap_or(0)
}

fn header(json: &mut Json, event: &str, trigger: &str, filename: Option<&str>, exclude_network: bool) {
    json.plain("reportVersion", VERSION);
    json.text("event", event);
    json.text("trigger", trigger);
    match filename {
        Some(filename) => json.text("filename", filename),
        None => json.plain("filename", "null"),
    }
    let [year, month, day, hour, minute, second] = vela_sys::local_time();
    json.text("dumpEventTime", &format!("{year:4}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"));
    json.text("dumpEventTimeStamp", &vela_sys::clock::since_epoch().as_millis().to_string());
    json.plain("processId", process_id());
    json.plain("threadId", thread_id());
    if let Ok(cwd) = std::env::current_dir() {
        json.text("cwd", &cwd.to_string_lossy());
    }
    json.array("commandLine", |json| std::env::args_os().for_each(|arg| json.element(&arg.to_string_lossy())));
    let versions = versions();
    json.text("nodejsVersion", &format!("v{}", versions[0].1));
    json.plain("wordSize", usize::BITS);
    json.text("arch", crate::arch());
    json.text("platform", crate::platform());
    json.object("componentVersions", |json| versions.iter().for_each(|(name, version)| json.text(name, version)));
    json.object("release", |json| json.text("name", "node"));
    if let Ok(system) = vela_sys::uname() {
        json.text("osName", &system.sysname);
        json.text("osRelease", &system.release);
        json.text("osVersion", &system.version);
        json.text("osMachine", &system.machine);
    }
    if let Ok(cpus) = vela_sys::cpu_info() {
        json.array("cpus", |json| {
            for cpu in cpus {
                json.open(None, '{');
                json.text("model", &cpu.model);
                let numbers = [cpu.speed, cpu.user, cpu.nice, cpu.sys, cpu.idle, cpu.irq];
                for (name, number) in ["speed", "user", "nice", "sys", "idle", "irq"].into_iter().zip(numbers) {
                    json.plain(name, number);
                }
                json.close('}');
            }
        });
    }
    if !exclude_network && let Ok(addresses) = vela_sys::interface_addresses() {
        json.array("networkInterfaces", |json| {
            for address in addresses {
                json.open(None, '{');
                json.text("name", &address.name);
                json.plain("internal", address.internal);
                json.text("mac", &address.mac.map(|byte| format!("{byte:02x}")).join(":"));
                json.text("address", &address.address.to_string());
                json.text("netmask", &address.netmask.to_string());
                json.text("family", if address.address.is_ipv4() { "IPv4" } else { "IPv6" });
                if let Some(scope) = address.scope_id {
                    json.plain("scopeid", scope);
                }
                json.close('}');
            }
        });
    }
    if let Ok(host) = vela_sys::hostname() {
        json.text("host", &host);
    }
}

fn javascript_stack(json: &mut Json, script: &Script) {
    // One that was stopped where only the library ran has none to show.
    if let Some((message, frames)) = script.frames.as_ref().filter(|(_, frames)| !frames.is_empty()) {
        json.text("message", message);
        json.array("stack", |json| frames.iter().for_each(|frame| json.element(frame)));
        return json.object("errorProperties", |_| {});
    }
    let Some((stack, properties)) = script.error.as_ref().and_then(|error| error.split_first()) else {
        json.text("message", "No stack.");
        json.array("stack", |json| json.element("Unavailable."));
        return json.object("errorProperties", |_| {});
    };
    match stack.split_once('\n') {
        None => json.text("message", stack),
        Some((message, stack)) => {
            json.text("message", message);
            // As in Node, a last line that no newline ends is left out.
            let lines = stack.split_inclusive('\n').filter_map(|line| line.strip_suffix('\n'));
            json.array("stack", |json| lines.for_each(|line| json.element(line.trim_start())));
        }
    }
    json.object("errorProperties", |json| {
        properties.chunks_exact(2).for_each(|property| json.text(&property[0], &property[1]));
    });
}

fn javascript_heap(json: &mut Json, heap: HeapStatistics, limit: usize) {
    let numbers = [
        ("totalMemory", heap.total),
        ("executableMemory", 0),
        ("totalCommittedMemory", heap.total),
        ("availableMemory", limit.saturating_sub(heap.used)),
        ("totalGlobalHandlesMemory", 0),
        ("usedGlobalHandlesMemory", 0),
        ("usedMemory", heap.used),
        ("memoryLimit", limit),
        ("mallocedMemory", 0),
        ("externalMemory", heap.external),
        ("peakMallocedMemory", 0),
        ("nativeContextCount", 1),
        ("detachedContextCount", 0),
        ("doesZapGarbage", 0),
    ];
    numbers.into_iter().for_each(|(name, number)| json.plain(name, number));
    json.object("heapSpaces", |json| {
        for space in HEAP_SPACES {
            let (total, used) = if space == WHOLE { (heap.total, heap.used) } else { (0, 0) };
            json.object(space, |json| {
                json.plain("memorySize", total);
                json.plain("committedMemory", total);
                json.plain("capacity", total);
                json.plain("used", used);
                json.plain("available", total - used);
            });
        }
    });
}

fn resource_usage(json: &mut Json) {
    let uptime = crate::started().elapsed().as_secs().max(1) as f64;
    let cpu = |json: &mut Json, user: f64, kernel: f64| {
        let (user, kernel) = (user / 1e6, kernel / 1e6);
        json.plain("userCpuSeconds", General(user));
        json.plain("kernelCpuSeconds", General(kernel));
        json.plain("cpuConsumptionPercent", General((user + kernel) / uptime * 100.0));
        json.plain("userCpuConsumptionPercent", General(user / uptime * 100.0));
        json.plain("kernelCpuConsumptionPercent", General(kernel / uptime * 100.0));
    };
    let activity = |json: &mut Json, reads: f64, writes: f64| {
        json.object("fsActivity", |json| {
            json.plain("reads", reads);
            json.plain("writes", writes);
        });
    };
    let usage = vela_sys::resource_usage();
    json.object("resourceUsage", |json| {
        json.plain("free_memory", vela_sys::free_memory());
        json.plain("total_memory", vela_sys::total_memory());
        if let Ok(usage) = vela_sys::process::usage(std::process::id() as i32) {
            json.plain("rss", usage.resident);
        }
        json.plain("available_memory", vela_sys::free_memory());
        cpu(json, usage[0], usage[1]);
        json.plain("maxRss", usage[2] * 1024.0);
        json.object("pageFaults", |json| {
            json.plain("IORequired", usage[7]);
            json.plain("IONotRequired", usage[6]);
        });
        activity(json, usage[9], usage[10]);
    });
    let [user, kernel] = vela_sys::thread_cpu_time();
    json.object("uvthreadResourceUsage", |json| {
        cpu(json, user, kernel);
        // macOS does not count these for a thread, of which libuv says 0.
        activity(json, 0.0, 0.0);
    });
}

fn handles(json: &mut Json, script: &Script, exclude_network: bool) {
    let mut walk = Walk { to: To::Json(&mut *json), exclude_network, alive: script.pending, to_workers: Vec::new() };
    // Node has one timer for all of JavaScript's, and none of these is for a watched file.
    let polling = script.polled.iter().filter(|polled| polled.starts_with('2')).count();
    if let Some((due, refed)) = script.timer {
        walk.handle("timer", true, refed as usize > polling, std::ptr::from_ref(&script.timer).addr(), |walk| {
            walk.number("repeat", 0);
            walk.number("firesInMsFromNow", due);
            walk.number("expired", due <= 0);
        });
    }
    walk_handles(&mut walk);
    for polled in &script.polled {
        let Some((refed, path)) = polled.split_at_checked(1) else { continue };
        walk.handle("fs_poll", true, refed != "0", polled.as_ptr().addr(), |walk| walk.text("filename", path));
    }
    let alive = walk.alive;
    json.open(None, '{');
    json.text("type", "loop");
    json.plain("is_active", alive);
    json.text("address", &hexadecimal(std::ptr::from_ref(script).addr()));
    json.plain("loopIdleTimeSeconds", General(vela_host::loop_metrics().idle.as_secs_f64()));
    json.close('}');
}

/// `DiagnosticFilename`.
fn diagnostic_name(prefix: &str, extension: &str) -> String {
    let [year, month, day, hour, minute, second] = vela_sys::local_time();
    let sequence = NAMED.get() + 1;
    NAMED.set(sequence);
    let (process, thread) = (process_id(), thread_id());
    format!("{prefix}.{year:04}{month:02}{day:02}.{hour:02}{minute:02}{second:02}.{process}.{thread}.{sequence:03}.{extension}")
}

/// `--diagnostic-dir`, or else the working directory.
fn diagnostic_dir() -> String {
    let mut flags = crate::NODE_FLAGS.get().map_or(&[][..], Vec::as_slice).chunks_exact(2);
    let given = flags.find(|pair| pair[0] == "--diagnostic-dir").map(|pair| pair[1].clone());
    given.unwrap_or_else(|| std::env::current_dir().unwrap_or_default().to_string_lossy().into_owned())
}

/// `Environment::HeapSnapshotNearHeapLimitCallback`.
fn write_full_heap(snapshot: Vec<u8>) {
    let path = format!("{}/{}", diagnostic_dir(), diagnostic_name("Heap", "heapsnapshot"));
    match std::fs::write(&path, snapshot) {
        Ok(()) => eprintln!("Wrote snapshot to {path}"),
        Err(error) => eprintln!("Failed to write snapshot to {path}: {error}"),
    }
}

/// Where a report goes: its name, and its path when that is a file.
struct Place {
    filename: String,
    directory: String,
    path: Option<String>,
}

impl Place {
    /// `file`, or what the settings say.
    fn new(file: Option<String>) -> Self {
        let names = settings(|settings| settings.names.clone());
        let named = file.filter(|name| !name.is_empty()).or_else(|| Some(names[FILENAME].clone()).filter(|name| !name.is_empty()));
        let filename = named.unwrap_or_else(|| diagnostic_name("report", "json"));
        let directory = names[DIRECTORY].clone();
        let path = match filename.as_str() {
            "stdout" | "stderr" => None,
            _ if directory.is_empty() => Some(filename.clone()),
            _ => Some(format!("{directory}/{filename}")),
        };
        Self { filename, directory, path }
    }

    /// Writes the report there: its name, empty when that failed, and what Node says of it on stderr.
    fn write(self, event: &str, trigger: &str, script: &Script) -> (String, String) {
        let Self { filename, directory, path } = self;
        let compact = settings(|settings| settings.switches[COMPACT]);
        let report = || made(event, trigger, Some(&filename), compact, script);
        let Some(path) = path else {
            if filename == "stderr" {
                let report = report();
                return (filename, report);
            }
            let _ = std::io::stdout().write_all(report().as_bytes());
            return (filename, "\nNode.js report completed\n".to_owned());
        };
        match std::fs::File::create(&path) {
            Ok(mut open) => {
                let _ = open.write_all(report().as_bytes());
                let words = format!("\nWriting Node.js report to file: {filename}\nNode.js report completed\n");
                (filename, words)
            }
            Err(error) => {
                let directory = if directory.is_empty() { directory } else { format!(" directory: {directory}") };
                let errno = error.raw_os_error().unwrap_or(0);
                (String::new(), format!("\nFailed to open Node.js report file: {filename}{directory} (errno: {errno})\n"))
            }
        }
    }
}

/// The report of a program that ended because its heap was full, with `--report-on-fatalerror`. `frames` is
/// where that was.
pub fn out_of_memory(heap: HeapStatistics, limit: usize, frames: Vec<String>) {
    const TRIGGER: &str = "OOMError";
    if !settings(|settings| settings.switches[ON_FATAL_ERROR]) {
        return;
    }
    let place = Place::new(None);
    if place.path.as_ref().is_some_and(|path| !crate::permission::may_use(Path::new(path), true)) {
        return;
    }
    let script = Script { heap: Some((heap, limit)), frames: Some((TRIGGER.to_owned(), frames)), ..Script::default() };
    eprint!("{}", place.write("Allocation failed - JavaScript heap out of memory", TRIGGER, &script).1);
}

/// The report of `--report-on-process-timeout`, of a program that was stopped in `frames`. A worker that
/// has not answered at `end` is left out. `limit` is the most the heap may keep.
pub(crate) fn timed_out(cx: &mut Cx, frames: Vec<String>, polled: Vec<String>, limit: usize, end: Instant) {
    const TRIGGER: &str = "ProcessTimeout";
    let place = Place::new(None);
    if place.path.as_ref().is_some_and(|path| !crate::permission::may_use(Path::new(path), true)) {
        return;
    }
    let mut script = Script::of(cx, TRIGGER, None, polled, Some(end));
    script.frames = Some((TRIGGER.to_owned(), frames));
    script.heap = script.heap.map(|(heap, _)| (heap, limit));
    eprint!("{}", place.write("Process timed out (--process-timeout)", TRIGGER, &script).1);
}

pub(crate) fn install(registry: &mut Registry) {
    let mut module = registry.module("vela:node/report");
    let result = (|| {
        module
            // Name, version, name, version, ...: `process.versions`. `napi` is that of Node-API.
            .function("versions", |_: &mut Cx, napi: String| -> Vec<String> {
                NAPI.set(napi);
                versions().into_iter().flat_map(|(name, version)| [name.to_owned(), version]).collect()
            })?
            .function("heapSpaces", |_: &mut Cx| -> Vec<String> { HEAP_SPACES.map(str::to_owned).to_vec() })?
            .function("diagnosticName", |_: &mut Cx, prefix: String, extension: String| -> String { diagnostic_name(&prefix, &extension) })?
            // `checked`: the program asks, not the command line.
            .function("snapshotNearHeapLimit", |cx: &mut Cx, count: u32, checked: bool| -> Result<(), Throw> {
                if checked {
                    check(cx, Scope::FileSystemWrite, &diagnostic_dir())?;
                }
                cx.snapshot_near_heap_limit(count, write_full_heap);
                Ok(())
            })?
            .function("onProcessTimeout", |_: &mut Cx, kept: Persistent<Function>| KEPT.set(Some(kept)))?
            .function("isOn", |_: &mut Cx, which: u32| -> bool { settings(|settings| settings.switches[which as usize]) })?
            .function("turn", |_: &mut Cx, which: u32, on: bool| settings(|settings| settings.switches[which as usize] = on))?
            .function("name", |_: &mut Cx, which: u32| -> String { settings(|settings| settings.names[which as usize].clone()) })?
            .function("rename", |_: &mut Cx, which: u32, name: String| settings(|settings| settings.names[which as usize] = name))?
            .function(
                "make",
                |cx: &mut Cx, event: String, trigger: String, error: Option<Vec<String>>, polled: Vec<String>, frames: Option<Vec<String>>| -> String {
                    let mut script = Script::of(cx, &trigger, error, polled, None);
                    script.frames = frames.map(|frames| (trigger.clone(), frames));
                    made(&event, &trigger, None, false, &script)
                },
            )?
            .function(
                "write",
                |cx: &mut Cx, event: String, trigger: String, file: Option<String>, error: Option<Vec<String>>, polled: Vec<String>| -> Result<(String, String), Throw> {
                    let place = Place::new(file);
                    if let Some(path) = &place.path {
                        check(cx, Scope::FileSystemWrite, path)?;
                    }
                    let script = Script::of(cx, &trigger, error, polled, None);
                    Ok(place.write(&event, &trigger, &script))
                },
            )?;
        Ok::<_, vela_host::RegistrationError>(())
    })();
    result.expect("vela:node/report installs");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_as_cpp_streams_write_them() {
        // What `std::cout <<` gives of each.
        let cases = [
            (0.0, "0"), (1.0, "1"), (0.5, "0.5"), (0.046875, "0.046875"), (12.3456789, "12.3457"), (100000.0, "100000"),
            (1234567.0, "1.23457e+06"), (0.0001, "0.0001"), (0.00001234, "1.234e-05"), (999999.5, "1e+06"),
        ];
        for (number, text) in cases {
            assert_eq!(General(number).to_string(), text);
        }
    }

    /// Node's text for a thread with no frames to show: one that was stopped in the library is as one
    /// that waits.
    #[test]
    fn no_frames_are_no_stack() {
        let stack = |frames: Option<Vec<String>>| {
            let mut json = Json::new(true);
            javascript_stack(&mut json, &Script { frames: frames.map(|frames| ("GetReport".into(), frames)), ..Script::default() });
            json.out
        };
        assert_eq!(stack(None), r#"{"message":"No stack.","stack":["Unavailable."],"errorProperties":{}"#);
        assert_eq!(stack(Some(Vec::new())), stack(None));
        assert_eq!(stack(Some(vec!["at a (b:1:2)".into()])), r#"{"message":"GetReport","stack":["at a (b:1:2)"],"errorProperties":{}"#);
    }

    #[test]
    fn json_is_laid_out_as_nodes_is() {
        let mut json = Json::new(false);
        json.text("a", "\"\n");
        json.array("b", |_| {});
        json.array("c", |json| json.foreign("\n{\n}\n"));
        json.close('}');
        assert_eq!(json.out, "\n{\n  \"a\": \"\\\"\\n\",\n  \"b\": [\n  ],\n  \"c\": [\n        \n    {\n    }\n    \n  ]\n}\n");
        let mut json = Json::new(true);
        json.plain("a", 1);
        json.object("b", |json| json.plain("c", true));
        json.close('}');
        assert_eq!(json.out, "{\"a\":1,\"b\":{\"c\":true}}\n");
    }
}
