//! What a program sees of its `Worker`s, which are processes: how long their event loops
//! ran and slept, and `SharedArrayBuffer`s, in memory both share.

use crate::channel;
use crate::handles::Handles;
use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::os::unix::fs::DirBuilderExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use vela_host::{IntoArgs, IntoJs, LoopEvent, LoopWaker, Persistent, Registry, Resolver, Typed};
use vela_sys::process::{Shared, is_closed, now, receive_ready, receive_whole, replace_environment, send_whole};
use vela_sys::shared::{SharedBytes, Ticket, directory};
use vela_sys::reactor::{self, Interest};
use vela_sys::signal::Listener;
use vela_vm::{ArrayBuffer, Cx, Function, JsValue, RunError, Throw, TypedArray};

/// `Shared`'s words: when the loop started (0: not yet), and [idle_word].
const STARTED: usize = 0;
const IDLE: usize = 1;
/// How many bytes of frames were posted to the worker, and by it: who reads waits for what is on its way.
const TO_WORKER: usize = 2;
const TO_PARENT: usize = 3;
/// What the parent asks of the worker and it has not looked at: bits, as below.
const ASKED: usize = 4;

/// The worker's part of a diagnostic report, which goes to a file ([reports]). `internal/channel` has the
/// bits of what else is asked, whose answers come as frames.
const REPORT: u64 = 1;
/// Where the place in [TRIGGERS] of what triggered the report is.
const TRIGGER_AT: u32 = 16;
const TRIGGERS: [&str; 5] = ["GetReport", "API", "Signal", "Exception", "ProcessTimeout"];
/// The bits of a request for a report.
const REPORT_BITS: u64 = REPORT | 0xff << TRIGGER_AT;

/// How often a program looks whether its worker has answered.
const LOOK: Duration = Duration::from_micros(200);

/// What a program gives its worker, but for messages. It comes first on the worker's channel: other
/// processes can read a process's environment and arguments, and those it starts inherit them.
pub struct Start {
    /// The environment, and what the parent tells it (`__VELA_*`), as `[name, value, ...]`.
    pub variables: Vec<String>,
    /// The command line, without the program.
    pub args: Vec<String>,
    /// What it runs, when that is not a file.
    pub source: Option<Source>,
    /// Its `workerData` and its `getEnvironmentData`, serialized; empty for none.
    data: [Vec<u8>; 2],
}

/// The code of a worker without a file.
#[derive(Clone)]
pub struct Source {
    pub text: String,
    /// Vela's own, which imports the `data:` URL the program gave. Else a script.
    pub module: bool,
}

/// The variable that names a worker's channel: all that its start needs in the environment.
const CHANNEL: &str = "__VELA_CHANNEL_FD";

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn put_strings(out: &mut Vec<u8>, strings: &[String]) {
    out.extend_from_slice(&(strings.len() as u64).to_le_bytes());
    strings.iter().for_each(|string| put(out, string.as_bytes()));
}

fn take_len(input: &mut &[u8]) -> Option<usize> {
    let (len, rest) = input.split_first_chunk()?;
    *input = rest;
    usize::try_from(u64::from_le_bytes(*len)).ok()
}

fn take<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    let len = take_len(input)?;
    let (bytes, rest) = input.split_at_checked(len)?;
    *input = rest;
    Some(bytes)
}

fn take_strings(input: &mut &[u8]) -> Option<Vec<String>> {
    (0..take_len(input)?).map(|_| String::from_utf8(take(input)?.to_vec()).ok()).collect()
}

impl Start {
    /// Its length, then its parts.
    fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![0; 8];
        put_strings(&mut out, &self.variables);
        put_strings(&mut out, &self.args);
        out.push(self.source.as_ref().map_or(0, |source| 1 + u8::from(source.module)));
        put(&mut out, self.source.as_ref().map_or("", |source| &source.text).as_bytes());
        self.data.iter().for_each(|data| put(&mut out, data));
        let len = out.len() as u64 - 8;
        out[..8].copy_from_slice(&len.to_le_bytes());
        out
    }

    /// Those parts, without the length.
    fn from_bytes(mut input: &[u8]) -> Option<Self> {
        let input = &mut input;
        let (variables, args) = (take_strings(input)?, take_strings(input)?);
        let (kind, rest) = input.split_first()?;
        *input = rest;
        let text = String::from_utf8(take(input)?.to_vec()).ok()?;
        let source = (*kind != 0).then_some(Source { text, module: *kind == 2 });
        let data = [take(input)?.to_vec(), take(input)?.to_vec()];
        input.is_empty().then_some(Self { variables, args, source, data })
    }

    fn read(fd: i32) -> io::Result<Self> {
        let mut len = [0; 8];
        receive_whole(fd, &mut len)?;
        let mut bytes = vec![0; usize::try_from(u64::from_le_bytes(len)).map_err(|_| io::ErrorKind::InvalidData)?];
        receive_whole(fd, &mut bytes)?;
        Self::from_bytes(&bytes).ok_or(io::ErrorKind::InvalidData.into())
    }
}

/// In a worker, before anything else it does: takes what its parent gives it, and makes the
/// environment the one it is given. False when this process is no worker.
pub fn take_start() -> io::Result<bool> {
    let Some(fd) = std::env::var_os(CHANNEL).and_then(|fd| fd.to_str()?.parse().ok()) else { return Ok(false) };
    vela_sys::fs::close_on_exec(fd)?;
    let start = Start::read(fd)?;
    let given = start.variables.chunks_exact(2).map(|pair| (pair[0].as_str(), pair[1].as_str()));
    replace_environment(given.filter(|(name, _)| !name.starts_with("__VELA_")))?;
    START.set(Some(start));
    Ok(true)
}

/// What `read` reads of what this worker was given; `None` in a program that is no worker.
pub fn with_start<R>(read: impl FnOnce(&Start) -> R) -> Option<R> {
    START.with_borrow(|start| start.as_ref().map(read))
}

/// What the parent told this worker as `name`.
pub fn told(name: &str) -> Option<String> {
    with_start(|start| start.variables.chunks_exact(2).find(|pair| pair[0] == name).map(|pair| pair[1].clone()))?
}

/// Tells the parent of this worker, whose program does not compile, of the error: `body` is what
/// `internal/channel` says of `FRAME_UNCOMPILED`.
pub fn tell_uncompiled(body: &str) -> io::Result<()> {
    const UNCOMPILED: u8 = 7;
    let fd = told("__VELA_CHANNEL_FD").and_then(|fd| fd.parse().ok()).ok_or(io::ErrorKind::NotFound)?;
    let mut frame = vec![UNCOMPILED];
    frame.extend(u32::try_from(body.len()).map_err(io::Error::other)?.to_le_bytes());
    frame.extend(body.as_bytes());
    crate::channel::post(crate::channel::open(fd)?, &frame)
}

/// The JavaScript that answers a worker's parent, and what wakes its loop for that.
struct Service {
    answer: Persistent<Function>,
    /// Hears the signal the parent sends once it has asked.
    signal: Listener,
    /// The reactor watches for it.
    watched: Arc<AtomicBool>,
}

thread_local! {
    static SERVICE: RefCell<Option<Service>> = const { RefCell::new(None) };
    /// In a worker: what it was given.
    static START: RefCell<Option<Start>> = const { RefCell::new(None) };
    /// The workers' loops, by the number JavaScript holds.
    static LOOPS: RefCell<Handles<Shared>> = const { RefCell::new(Handles::new()) };
    /// In a worker: its own loop, for its parent to read.
    static OWN: RefCell<Option<Shared>> = const { RefCell::new(None) };
    /// Where the `SharedArrayBuffer`s that this program and its workers share are.
    static DIRECTORY: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// What `Atomics.waitAsync` is about to sleep on.
    static TICKETS: RefCell<Handles<(Arc<SharedBytes>, Ticket)>> = const { RefCell::new(Handles::new()) };
}

/// Idle time as one number, so that a reader never sees half of a change. Awake, twice the
/// nanoseconds slept; asleep, one more than twice the moment it would have fallen asleep
/// had it slept it all at once.
fn idle_word(idle: u64, asleep: bool) -> u64 {
    if asleep { now().saturating_sub(idle) << 1 | 1 } else { idle << 1 }
}

fn idle_nanos(word: u64, now: u64) -> u64 {
    if word & 1 == 1 { now.saturating_sub(word >> 1) } else { word >> 1 }
}

fn tell(event: LoopEvent) {
    OWN.with_borrow(|own| {
        let Some(own) = own else { return };
        let idle = vela_host::loop_metrics().idle.as_nanos() as u64;
        match event {
            LoopEvent::Started => own[STARTED].store(now(), Ordering::Release),
            LoopEvent::Sleeping => own[IDLE].store(idle_word(idle, true), Ordering::Release),
            LoopEvent::Woke => own[IDLE].store(idle_word(idle, false), Ordering::Release),
        }
    });
}

/// `shareLoop(path)`, in a worker: its loop's times go to the file its parent made.
pub(crate) fn share_loop(path: &str) {
    if let Ok(shared) = Shared::open(Path::new(path)) {
        OWN.set(Some(shared));
        vela_host::on_loop(tell);
    }
}

impl Service {
    /// Has the next signal wake the loop.
    fn watch(&mut self) {
        let _ = self.signal.take();
        if self.watched.swap(true, Ordering::AcqRel) {
            return;
        }
        let (watched, waker) = (self.watched.clone(), LoopWaker::current());
        let came = Box::new(move || {
            watched.store(false, Ordering::Release);
            waker.wake();
        });
        if reactor::wait(self.signal.fd(), Interest::Read, came).is_err() {
            self.watched.store(false, Ordering::Release);
        }
    }
}

/// `answerParent(answer)`, in a worker: `answer` is called with what the parent asks, though a script
/// runs, and then with the places the script is in.
fn answer_parent(cx: &mut Cx, answer: Function) -> Result<(), Throw> {
    let signal = Listener::start(rustix::process::Signal::URG.as_raw()).map_err(failed)?;
    let mut service = Service { answer: Persistent::new(cx, answer)?, signal, watched: Arc::default() };
    service.watch();
    SERVICE.set(Some(service));
    vela_host::on_request(asked, attend);
    Ok(())
}

fn asked() -> bool {
    OWN.with_borrow(|own| own.as_ref().is_some_and(|own| own[ASKED].load(Ordering::Acquire) != 0))
}

/// What the parent asked, once, and what answers it.
fn request(cx: &mut Cx) -> Option<(JsValue, u32)> {
    SERVICE.with_borrow_mut(|service| {
        let service = service.as_mut()?;
        service.watch();
        let bits = OWN.with_borrow(|own| own.as_ref().map(|own| own[ASKED].swap(0, Ordering::AcqRel)))?;
        if bits == 0 {
            return None;
        }
        Some(((&service.answer).into_js(cx).ok()?, bits as u32))
    })
}

/// Between two instructions of the worker's script.
fn attend(_: &Registry, cx: &mut Cx) -> Result<(), RunError> {
    let frames: Vec<String> = crate::report::stack_lines(&cx.frames(10));
    let Some((answer, bits)) = request(cx) else { return Ok(()) };
    let answered = (|| {
        let args = (f64::from(bits), frames).into_args(cx)?;
        let this = cx.undefined();
        cx.call(answer, this, &args)
    })();
    match answered {
        Err(Throw::Vm(error)) => Err(error),
        // The parent sees that no answer comes.
        _ => Ok(()),
    }
}

/// For a worker whose loop is awake: what the parent asked, and the function to call with it.
pub fn idle_request(cx: &mut Cx) -> Option<(JsValue, u32)> {
    let signalled = SERVICE.with_borrow(|service| service.as_ref().is_some_and(|service| !service.watched.load(Ordering::Acquire)));
    if signalled || asked() { request(cx) } else { None }
}

/// A worker of this program that runs.
#[derive(Clone)]
pub(crate) struct Running {
    pub pid: i32,
    /// The number of its thread and its name.
    pub thread: u32,
    pub name: String,
    /// The numbers of the words it shares and of its channel.
    pub shared: u32,
    pub channel: u32,
    /// The descriptors of the pipes to it.
    pub pipes: Vec<i32>,
}

/// Asks the worker `pid`, which shares the words `shared`: false when it cannot be.
fn ask(pid: i32, shared: u32, bits: u64) -> bool {
    let told = LOOPS.with_borrow_mut(|loops| {
        loops.get(shared).map(|words| {
            if bits & REPORT != 0 {
                words[ASKED].fetch_and(!REPORT_BITS, Ordering::AcqRel);
            }
            words[ASKED].fetch_or(bits, Ordering::AcqRel);
        })
    });
    // One that does not listen yet looks when it starts to.
    told.is_some()
        && rustix::process::Pid::from_raw(pid).is_some_and(|pid| rustix::process::kill_process(pid, rustix::process::Signal::URG).is_ok())
}

fn report_file(pid: u32) -> Result<PathBuf, Throw> {
    Ok(shared_directory()?.join(format!("report-{pid}")))
}

/// The reports of this program's workers, of what `trigger` triggered. Waits until they have answered
/// or ended, or until `end`: then it goes without the others.
pub(crate) fn reports(trigger: &str, end: Option<Instant>) -> Vec<String> {
    let at = TRIGGERS.iter().position(|known| *known == trigger).unwrap_or(0);
    let bits = REPORT | (at as u64) << TRIGGER_AT;
    let mut asked = Vec::new();
    crate::process_wrap::workers(|worker| {
        if let Ok(file) = report_file(worker.pid as u32) {
            let _ = std::fs::remove_file(&file);
            if ask(worker.pid, worker.shared, bits) {
                asked.push((file, worker.channel));
            }
        }
    });
    let answer = |(file, channel): (PathBuf, u32)| loop {
        // Looked at first: it may answer, then end.
        let gone = channel::is_gone(channel);
        if let Ok(report) = std::fs::read_to_string(&file) {
            let _ = std::fs::remove_file(&file);
            return Some(report);
        }
        if gone || end.is_some_and(|end| Instant::now() >= end) {
            return None;
        }
        std::thread::sleep(LOOK);
    };
    asked.into_iter().filter_map(answer).collect()
}

/// Whether this program is a worker.
pub(crate) fn in_worker() -> bool {
    OWN.with_borrow(Option::is_some)
}

/// `watchLoop(path)`: makes the file for a worker to share its loop's times in. 0 when it
/// cannot, else the number to read them by.
pub(crate) fn watch_loop(path: &str) -> u32 {
    Shared::create(Path::new(path)).map_or(0, |shared| LOOPS.with_borrow_mut(|loops| loops.insert(shared)))
}

/// `watchedLoop(id)`: milliseconds since the worker's loop started (-1: not yet) and how
/// many of them it slept.
pub(crate) fn watched_loop(id: u32) -> [f64; 2] {
    LOOPS.with_borrow_mut(|loops| {
        let Some(shared) = loops.get(id) else { return [-1.0, 0.0] };
        let started = shared[STARTED].load(Ordering::Acquire);
        if started == 0 {
            return [-1.0, 0.0];
        }
        let idle = shared[IDLE].load(Ordering::Acquire);
        let now = now();
        [now.saturating_sub(started) as f64 / 1e6, idle_nanos(idle, now) as f64 / 1e6]
    })
}

pub(crate) fn unwatch_loop(id: u32) {
    LOOPS.with_borrow_mut(|loops| loops.remove(id));
}

fn shared_directory() -> Result<PathBuf, Throw> {
    DIRECTORY.with_borrow_mut(|known| {
        if let Some(known) = known {
            return Ok(known.clone());
        }
        let made = directory(&std::env::temp_dir()).map_err(|error| Throw::error(error.to_string()))?;
        Ok(known.insert(made).clone())
    })
}

/// What `with` makes of the words this program shares with the worker of loop `id`, or in a worker (0)
/// with its parent, and whether it is the parent.
fn with_shared<R>(id: u32, with: impl FnOnce(&Shared, bool) -> R) -> Option<R> {
    if id == 0 {
        return OWN.with_borrow(|own| own.as_ref().map(|shared| with(shared, false)));
    }
    LOOPS.with_borrow_mut(|loops| loops.get(id).map(|shared| with(shared, true)))
}

fn failed(error: io::Error) -> Throw {
    Throw::error(error.to_string())
}

pub(crate) fn install(registry: &mut Registry) {
    let mut module = registry.module("vela:node/worker_start");
    let result = (|| {
        module
            // Gives the worker at the other end of socket `fd` its [Start]: `module` says what
            // `source` is. Returns once all is on its way, so that a worker starts though its
            // parent then waits for it (`Atomics.wait`).
            .function(
                "give",
                |_: &mut Cx,
                 fd: i32,
                 variables: Vec<String>,
                 args: Vec<String>,
                 source: Option<String>,
                 module: bool,
                 data: Option<Typed<u8>>,
                 environment: Option<Typed<u8>>|
                 -> Result<(), Throw> {
                    let source = source.map(|text| Source { text, module });
                    let data = [data, environment].map(|bytes| bytes.map_or_else(Vec::new, |bytes| bytes.to_vec()));
                    let start = Start { variables, args, source, data };
                    // One that has ended already tells of it as any does.
                    send_whole(fd, &start.to_bytes()).map(drop).map_err(failed)
                },
            )?
            // Child process `pid` is worker `thread`: `shared` is the number of its loop, `channel`
            // of the channel to it, `pipes` the descriptors of all to it.
            .function("isWorker", |_: &mut Cx, pid: i32, thread: u32, name: String, shared: u32, channel: u32, pipes: Vec<i32>| {
                crate::process_wrap::is_worker(Running { pid, thread, name, shared, channel, pipes })
            })?
            .function("answerParent", answer_parent)?
            // Asks the worker `pid` for what `internal/channel` says `bits` are: false when it cannot be.
            .function("ask", |_: &mut Cx, pid: i32, shared: u32, bits: u32| -> bool { ask(pid, shared, bits.into()) })?
            // In a worker: gives the parent its report. What cannot be written the parent does not wait
            // for once this worker has ended.
            .function("giveReport", |_: &mut Cx, report: String| -> Result<(), Throw> {
                let file = report_file(std::process::id())?;
                let made = file.with_extension("new");
                let _ = std::fs::DirBuilder::new().mode(0o700).create(shared_directory()?);
                std::fs::write(&made, report).and_then(|()| std::fs::rename(&made, &file)).map_err(failed)
            })?
            .function("reportTrigger", |_: &mut Cx, bits: u32| -> String {
                TRIGGERS.get((bits >> TRIGGER_AT & 0xff) as usize).copied().unwrap_or_default().to_owned()
            })?
            // The writing end of the channel `fd`, by a number. Nothing `post`ed waits, and all of it
            // arrives whatever this side does then.
            .function("openChannel", |_: &mut Cx, fd: i32| -> Result<u32, Throw> { channel::open(fd).map_err(failed) })?
            .function("post", |cx: &mut Cx, id: u32, shared: u32, bytes: TypedArray<u8>| -> Result<(), Throw> {
                let bytes = cx.slice(bytes)?;
                channel::post(id, bytes).map_err(failed)?;
                with_shared(shared, |words, parent| {
                    words[if parent { TO_WORKER } else { TO_PARENT }].fetch_add(bytes.len() as u64, Ordering::Release)
                });
                Ok(())
            })?
            // How many bytes the other side has posted, on their way or read.
            .function("posted", |_: &mut Cx, shared: u32| -> f64 {
                let count = |words: &Shared, parent: bool| words[if parent { TO_PARENT } else { TO_WORKER }].load(Ordering::Acquire);
                with_shared(shared, count).unwrap_or(0) as f64
            })?
            .function("endChannel", |_: &mut Cx, id: u32| -> Result<(), Throw> { channel::end(id).map_err(failed) })?
            .function("closeChannel", |_: &mut Cx, id: u32| channel::close(id))?
            .function("isClosed", |_: &mut Cx, fd: i32| is_closed(fd))?
            // What has arrived on the channel `fd` and was not read, up to 64 KiB of it: after `ms`
            // milliseconds at most when there is nothing yet (-1: whenever it comes).
            .function("arrived", |_: &mut Cx, fd: i32, ms: i32| -> Option<Typed<u8>> {
                let mut bytes = vec![0; 64 << 10];
                let count = receive_ready(fd, &mut bytes, ms);
                bytes.truncate(count);
                (!bytes.is_empty()).then_some(Typed(bytes))
            })?
            // The worker's data (0) or its environment data (1), once; undefined for none.
            .function("take", |_: &mut Cx, which: u32| -> Option<Typed<u8>> {
                let bytes = START.with_borrow_mut(|start| Some(std::mem::take(start.as_mut()?.data.get_mut(which as usize)?)))?;
                (!bytes.is_empty()).then_some(Typed(bytes))
            })?;
        Ok::<_, vela_host::RegistrationError>(())
    })();
    result.expect("vela:node/worker_start installs");
    let mut module = registry.module("vela:node/shared");
    let result = (|| {
        module
            // Where shared buffers are, for a worker's `joinDirectory`.
            .function("directory", |_: &mut Cx| -> Result<String, Throw> {
                Ok(shared_directory()?.to_string_lossy().into_owned())
            })?
            .function("joinDirectory", |_: &mut Cx, path: String| DIRECTORY.set(Some(path.into())))?
            // The number to send another process for `buffer`, which takes it with `receive`
            // once. -1 when `buffer` cannot be shared.
            .function("send", |cx: &mut Cx, buffer: ArrayBuffer| -> Result<f64, Throw> {
                Ok(cx.share_buffer(buffer, &shared_directory()?)?.map_or(-1.0, |shared| shared.send() as f64))
            })?
            // An `ArrayBuffer` on what was sent as `id`.
            .function("receive", |cx: &mut Cx, id: f64| -> Result<ArrayBuffer, Throw> {
                let shared = SharedBytes::open(&shared_directory()?, id as u64);
                let shared = shared.map_err(|error| Throw::error(format!("SharedArrayBuffer: {error}")))?;
                let region = shared.region().ok_or_else(|| Throw::range_error("Array buffer allocation failed"))?;
                cx.new_region_buffer(region)
            })?
            // Joins those that wait at element `index` of `array`, a view of `buffer`: a
            // number for `sleep`, 0 when the element is not `value`, or -1 as `send`.
            .function(
                "enqueue",
                |cx: &mut Cx, buffer: ArrayBuffer, array: JsValue, index: f64, value: JsValue| -> Result<f64, Throw> {
                    let Some(shared) = cx.share_buffer(buffer, &shared_directory()?)? else { return Ok(-1.0) };
                    let Some(ticket) = cx.enqueue_wait(&shared, array, index, value)? else { return Ok(0.0) };
                    Ok(f64::from(TICKETS.with_borrow_mut(|tickets| tickets.insert((shared, ticket)))))
                },
            )?
            // Whether it was woken before `ms` had passed.
            .async_function("sleep", |id: u32, ms: f64, resolver: Resolver<bool>| {
                let Some((shared, ticket)) = TICKETS.with_borrow_mut(|tickets| tickets.take(id)) else {
                    return resolver.reject("no such ticket");
                };
                let resolver = resolver.detached();
                let timeout = Duration::try_from_secs_f64(ms / 1000.0).ok();
                // A thread of its own: a wait can last for as long as the program does.
                let sleep = move || resolver.resolve(shared.sleep(ticket, timeout));
                // Without a thread the resolver is dropped, which rejects the promise.
                let _ = std::thread::Builder::new().name("waitAsync".into()).stack_size(128 << 10).spawn(sleep);
            })?;
        Ok::<_, vela_host::RegistrationError>(())
    })();
    result.expect("vela:node/shared installs");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_reads_back() {
        let source = Some(Source { text: "é();".into(), module: true });
        let start = Start { variables: vec!["A".into(), "".into()], args: vec!["--x".into()], source, data: [vec![1, 0, 2], Vec::new()] };
        let bytes = start.to_bytes();
        assert_eq!(bytes[..8], (bytes.len() as u64 - 8).to_le_bytes());
        let read = Start::from_bytes(&bytes[8..]).unwrap();
        assert_eq!((read.variables, read.args, read.data), (start.variables, start.args, start.data));
        assert!(read.source.is_some_and(|source| source.module && source.text == "é();"));
        assert!(Start::from_bytes(&bytes[8..bytes.len() - 1]).is_none());
    }
}
