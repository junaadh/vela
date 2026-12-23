//! libuv's functions for addons, on Vela's own loop: there is no second one. An addon's handles
//! are sources of the loop in `vela/src/event_loop.rs`, which asks for their callbacks in each of
//! Node's phases ([begin], [next]) and counts them among what keeps the program alive ([alive]).
//!
//! The structs are the addon's, laid out as `uv.h` has them, for it allocates them and reads their
//! public fields. A handle is known by its address, which libuv has stay the same until it has
//! closed. Lists of them are the loop's thread's; other threads may only [uv_async_send].

use crate::work::{CANCELLED, POOL, RUNNING, WAITING};
use crate::*;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};
use vela_sys::errors::{UV_ERRORS, uv_code};
use vela_sys::reactor::{self, Interest};

type Callback = unsafe extern "C" fn(*mut uv_handle_t);
type PollCallback = unsafe extern "C" fn(*mut uv_handle_t, c_int, c_int);
type WorkCallback = unsafe extern "C" fn(*mut uv_work_t);
type AfterWork = unsafe extern "C" fn(*mut uv_work_t, c_int);

/// `UV_HANDLE_FIELDS`.
#[repr(C)]
pub struct uv_handle_t {
    data: *mut c_void,
    uv_loop: *mut uv_loop_t,
    kind: c_int,
    close_cb: Option<Callback>,
    handle_queue: [usize; 2],
    u: [usize; 4],
    next_closing: usize,
    flags: u32,
}

/// `uv_idle_t`, `uv_prepare_t` and `uv_check_t`.
#[repr(C)]
pub struct uv_watcher_t {
    handle: uv_handle_t,
    cb: Option<Callback>,
    queue: [usize; 2],
}

#[repr(C)]
pub struct uv_timer_t {
    handle: uv_handle_t,
    cb: Option<Callback>,
    node: [usize; 3],
    timeout: u64,
    repeat: u64,
    start_id: u64,
}

#[repr(C)]
pub struct uv_async_t {
    handle: uv_handle_t,
    cb: Option<Callback>,
    queue: [usize; 2],
    pending: AtomicI32,
}

#[repr(C)]
pub struct uv_poll_t {
    handle: uv_handle_t,
    cb: Option<PollCallback>,
    /// In libuv's `io_watcher`.
    fd: c_int,
    watcher: [usize; 7],
}

/// `UV_REQ_FIELDS`.
#[repr(C)]
pub struct uv_req_t {
    data: *mut c_void,
    kind: c_int,
    reserved: [usize; 6],
}

#[repr(C)]
pub struct uv_work_t {
    req: uv_req_t,
    uv_loop: *mut uv_loop_t,
    work: Option<WorkCallback>,
    after: Option<AfterWork>,
    private: [usize; 5],
}

#[repr(C)]
pub struct uv_buf_t {
    base: *mut c_char,
    len: usize,
}

const LOOP_SIZE: usize = if cfg!(target_os = "macos") { 1072 } else { 848 };

/// A loop as addons know it: libuv's public field, the room of the others, and then what other
/// threads need of it. Never freed.
#[repr(C)]
pub struct uv_loop_t {
    data: *mut c_void,
    private: [usize; LOOP_SIZE / size_of::<usize>() - 1],
    signal: Signal,
}

/// How other threads tell a loop.
struct Signal {
    thread: Thread,
    /// An async handle was sent to.
    sent: AtomicBool,
    /// The requests whose work ended, and their status.
    worked: Mutex<VecDeque<(usize, c_int)>>,
}

const CLOSING: u32 = 1;
const CLOSED: u32 = 2;
const ACTIVE: u32 = 4;
const REFERENCED: u32 = 8;

const ASYNC: c_int = 1;
const CHECK: c_int = 2;
const IDLE: c_int = 6;
const PIPE: c_int = 7;
const POLL: c_int = 8;
const PREPARE: c_int = 9;
const TCP: c_int = 12;
const TIMER: c_int = 13;
const TTY: c_int = 14;
const UDP: c_int = 15;
const WORK: c_int = 7;

/// `uv_handle_type`: its names and sizes, those of handles not made here too, as addons ask.
const HANDLES: [(&CStr, usize); 17] = [
    (c"", usize::MAX),
    (c"async", size_of::<uv_async_t>()),
    (c"check", size_of::<uv_watcher_t>()),
    (c"fs_event", if cfg!(target_os = "macos") { 304 } else { 136 }),
    (c"fs_poll", 104),
    (c"handle", size_of::<uv_handle_t>()),
    (c"idle", size_of::<uv_watcher_t>()),
    (c"pipe", if cfg!(target_os = "macos") { 280 } else { 264 }),
    (c"poll", if cfg!(target_os = "macos") { 168 } else { 160 }),
    (c"prepare", size_of::<uv_watcher_t>()),
    (c"process", 136),
    (c"stream", if cfg!(target_os = "macos") { 264 } else { 248 }),
    (c"tcp", if cfg!(target_os = "macos") { 264 } else { 248 }),
    (c"timer", size_of::<uv_timer_t>()),
    (c"tty", if cfg!(target_os = "macos") { 344 } else { 312 }),
    (c"udp", if cfg!(target_os = "macos") { 224 } else { 216 }),
    (c"signal", 152),
];

/// `uv_req_type`, likewise.
const REQUESTS: [(&CStr, usize); 11] = [
    (c"", usize::MAX),
    (c"req", size_of::<uv_req_t>()),
    (c"connect", 96),
    (c"write", 192),
    (c"shutdown", 80),
    (c"udp_send", 320),
    (c"fs", 440),
    (c"work", size_of::<uv_work_t>()),
    (c"getaddrinfo", 160),
    (c"getnameinfo", 1320),
    (c"random", 144),
];

const UV_READABLE: c_int = 1;
const UV_WRITABLE: c_int = 2;
const UV_DISCONNECT: c_int = 4;
const UV_PRIORITIZED: c_int = 8;

pub(crate) const UV_EINVAL: c_int = -libc::EINVAL;
const UV_EBADF: c_int = -libc::EBADF;

type Handle = *mut uv_handle_t;

/// The phases of the loop in which handles have their turn, in Node's order.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Those due before the time given, or all that are due.
    Timers(Option<Instant>),
    Idle,
    Prepare,
    Poll,
    Check,
    Closing,
}

/// A callback whose turn has come.
#[derive(Clone, Copy)]
enum Due {
    Watcher(Handle),
    Timer(Handle),
    Async(Handle),
    Poll(Handle, c_int, c_int),
    Work(usize, c_int),
    Close(Handle),
}

/// A descriptor a poll handle watches, and whether the reactor will tell of it.
struct Watch {
    handle: Handle,
    fd: c_int,
    events: c_int,
    told: [Arc<AtomicBool>; 2],
}

/// The loop of a thread.
struct Loop {
    /// Made when an addon first asks for it.
    given: Option<&'static uv_loop_t>,
    /// The JavaScript function that calls the next callback.
    runner: Option<Root>,
    /// Those not closed, in the order they were made.
    handles: Vec<Handle>,
    idle: Vec<Handle>,
    prepare: Vec<Handle>,
    check: Vec<Handle>,
    timers: Vec<Handle>,
    asyncs: Vec<Handle>,
    polls: Vec<Watch>,
    closing: Vec<Handle>,
    works: BTreeMap<usize, Arc<AtomicU8>>,
    due: VecDeque<Due>,
    /// How many are active and referenced.
    active: usize,
    started: u64,
    /// `uv_now`, in milliseconds.
    time: u64,
}

thread_local! {
    static LOOP: RefCell<Loop> = const { RefCell::new(Loop::new()) };
}

/// The first loop made, the program's: what `uv_default_loop` is on a thread without one.
static DEFAULT: AtomicUsize = AtomicUsize::new(0);

impl Loop {
    const fn new() -> Loop {
        Loop {
            given: None,
            runner: None,
            handles: Vec::new(),
            idle: Vec::new(),
            prepare: Vec::new(),
            check: Vec::new(),
            timers: Vec::new(),
            asyncs: Vec::new(),
            polls: Vec::new(),
            closing: Vec::new(),
            works: BTreeMap::new(),
            due: VecDeque::new(),
            active: 0,
            started: 0,
            time: 0,
        }
    }

    fn give(&mut self) -> *mut uv_loop_t {
        let given = self.given.get_or_insert_with(|| {
            self.time = uv_hrtime() / 1_000_000;
            let signal = Signal { thread: thread::current(), sent: AtomicBool::new(false), worked: Mutex::default() };
            Box::leak(Box::new(uv_loop_t { data: std::ptr::null_mut(), private: [0; _], signal }))
        });
        let given = std::ptr::from_ref(*given).cast_mut();
        let _ = DEFAULT.compare_exchange(0, given as usize, Ordering::AcqRel, Ordering::Acquire);
        given
    }

    /// The list of a kind of watcher.
    fn watchers(&mut self, kind: c_int) -> &mut Vec<Handle> {
        match kind {
            IDLE => &mut self.idle,
            PREPARE => &mut self.prepare,
            _ => &mut self.check,
        }
    }

    /// `uv__handle_start`.
    fn start(&mut self, handle: &mut uv_handle_t) {
        if handle.flags & ACTIVE == 0 {
            handle.flags |= ACTIVE;
            self.active += usize::from(handle.flags & REFERENCED != 0);
        }
    }

    /// Takes `handle` out of the list it waits in, and of what is due.
    fn stop(&mut self, handle: &mut uv_handle_t) {
        if handle.flags & ACTIVE == 0 {
            return;
        }
        handle.flags &= !ACTIVE;
        self.active -= usize::from(handle.flags & REFERENCED != 0);
        let at: Handle = handle;
        match handle.kind {
            TIMER => self.timers.retain(|&other| other != at),
            ASYNC => self.asyncs.retain(|&other| other != at),
            POLL => self.polls.retain(|watch| {
                if watch.handle == at && watch.told.iter().any(|told| told.load(Ordering::Acquire)) {
                    reactor::cancel(watch.fd);
                }
                watch.handle != at
            }),
            kind => self.watchers(kind).retain(|&other| other != at),
        }
        self.due.retain(|due| !matches!(*due, Due::Watcher(of) | Due::Timer(of) | Due::Async(of) | Due::Poll(of, ..) if of == at));
    }

    fn alive(&self) -> bool {
        self.active > 0 || !self.works.is_empty() || !self.closing.is_empty()
    }

    /// Finds what is due in `phase`.
    fn begin(&mut self, phase: Phase) {
        let Some(given) = self.given else { return };
        let watchers = match phase {
            Phase::Timers(before) => {
                self.time = uv_hrtime() / 1_000_000;
                let end = before.map_or(self.time, |before| self.time.min(milliseconds(before).saturating_sub(1)));
                // SAFETY: a handle that is started is live.
                let order = |&at: &Handle| unsafe { ((*at.cast::<uv_timer_t>()).timeout, (*at.cast::<uv_timer_t>()).start_id) };
                let mut ready: Vec<Handle> = self.timers.iter().copied().filter(|at| order(at).0 <= end).collect();
                ready.sort_by_key(order);
                self.due.extend(ready.into_iter().map(Due::Timer));
                return;
            }
            Phase::Poll => {
                self.time = uv_hrtime() / 1_000_000;
                self.due.extend(given.signal.worked.lock().unwrap().drain(..).map(|(request, status)| Due::Work(request, status)));
                if given.signal.sent.swap(false, Ordering::AcqRel) {
                    // SAFETY: as above.
                    let sent = |&&at: &&Handle| unsafe { &*at.cast::<uv_async_t>() }.pending.swap(0, Ordering::AcqRel) != 0;
                    self.due.extend(self.asyncs.iter().filter(sent).map(|&at| Due::Async(at)));
                }
                self.look();
                return;
            }
            Phase::Closing => {
                // Those closed last come first.
                self.due.extend(self.closing.drain(..).rev().map(Due::Close));
                return;
            }
            Phase::Idle => &self.idle,
            Phase::Prepare => &self.prepare,
            Phase::Check => &self.check,
        };
        self.due.extend(watchers.iter().map(|&at| Due::Watcher(at)));
    }

    /// Asks the system which watched descriptors are ready.
    fn look(&mut self) {
        if self.polls.is_empty() {
            return;
        }
        let watched: Vec<_> = self.polls.iter().map(|watch| (watch.fd, asked(watch.events))).collect();
        let Ok(found) = reactor::poll_now(&watched) else { return };
        for (watch, found) in self.polls.iter().zip(found) {
            if found == 0 {
                continue;
            }
            // As `uv__poll_io`: an error is told as one, and stops the handle.
            if found & libc::POLLNVAL != 0 || found & libc::POLLERR != 0 && found & libc::POLLPRI == 0 {
                self.due.push_back(Due::Poll(watch.handle, UV_EBADF, 0));
                continue;
            }
            let ended = found & libc::POLLHUP != 0;
            let mut events = 0;
            for (flag, event) in [(libc::POLLIN, UV_READABLE), (libc::POLLOUT, UV_WRITABLE), (libc::POLLPRI, UV_PRIORITIZED)] {
                if watch.events & event != 0 && (found & flag != 0 || ended && event != UV_PRIORITIZED) {
                    events |= event;
                }
            }
            events |= if ended { watch.events & UV_DISCONNECT } else { 0 };
            if events != 0 {
                self.due.push_back(Due::Poll(watch.handle, 0, events));
            }
        }
    }
}

/// `poll`'s events for libuv's.
fn asked(events: c_int) -> i16 {
    let mut asked = 0;
    for (event, flag) in [(UV_READABLE, libc::POLLIN), (UV_WRITABLE, libc::POLLOUT), (UV_PRIORITIZED, libc::POLLPRI)] {
        asked |= if events & event != 0 { flag } else { 0 };
    }
    asked
}

/// `at` as `uv_now` counts.
fn milliseconds(at: Instant) -> u64 {
    let (now, clock) = (Instant::now(), uv_hrtime());
    let nanoseconds = if at >= now {
        clock + (at - now).as_nanos() as u64
    } else {
        clock.saturating_sub((now - at).as_nanos() as u64)
    };
    nanoseconds / 1_000_000
}

/// An addon is loaded: what handles an earlier program on this thread left are not this one's.
pub(crate) fn renew(cx: &mut Cx<'_>) -> std::result::Result<(), Throw> {
    if LOOP.with_borrow(|of| of.runner.is_some_and(|runner| cx.rooted(runner).is_ok())) {
        return Ok(());
    }
    let runner = cx.new_function("", 0, |cx, _| run_next(cx))?;
    let runner = cx.root(runner)?;
    LOOP.with_borrow_mut(|of| *of = Loop { given: of.given, time: of.time, runner: Some(runner), ..Loop::new() });
    Ok(())
}

/// Whether handles, requests or closing ones keep the loop going.
pub(crate) fn alive() -> bool {
    LOOP.with_borrow(Loop::alive)
}

/// `phase` begins: whether [next] has callbacks for it.
pub fn begin(phase: Phase) -> bool {
    LOOP.with_borrow_mut(|of| {
        of.begin(phase);
        !of.due.is_empty()
    })
}

/// The function that calls the next callback due, if one is.
pub fn next(cx: &mut Cx<'_>) -> Option<JsValue> {
    let runner = LOOP.with_borrow(|of| if of.due.is_empty() { None } else { of.runner })?;
    cx.rooted(runner).ok()
}

/// Whether the loop may not sleep, and else when a timer wakes it.
pub fn wakes() -> (bool, Option<Instant>) {
    LOOP.with_borrow(|of| {
        // SAFETY: a handle that is started is live.
        let first = of.timers.iter().map(|&at| unsafe { (*at.cast::<uv_timer_t>()).timeout }).min();
        let until = first.map(|at| Instant::now() + Duration::from_nanos(at.saturating_mul(1_000_000).saturating_sub(uv_hrtime())));
        (!of.idle.is_empty() || !of.closing.is_empty(), until)
    })
}

/// The loop sleeps next: has the reactor tell of the descriptors watched.
pub fn sleeps() {
    LOOP.with_borrow_mut(|of| {
        for watch in &of.polls {
            for (told, (event, interest)) in watch.told.iter().zip([(!UV_WRITABLE, Interest::Read), (UV_WRITABLE, Interest::Write)]) {
                if watch.events & event != 0 && !told.swap(true, Ordering::AcqRel) {
                    let (flag, thread) = (told.clone(), thread::current());
                    let ready = Box::new(move || {
                        flag.store(false, Ordering::Release);
                        thread.unpark();
                    });
                    if reactor::wait(watch.fd, interest, ready).is_err() {
                        told.store(false, Ordering::Release);
                    }
                }
            }
        }
    });
}

/// Calls the next callback due. Unlike Node-API's, it is given no environment, and may use that
/// of any addon.
fn run_next(cx: &mut Cx<'_>) -> std::result::Result<JsValue, Throw> {
    let Some(due) = LOOP.with_borrow_mut(|of| of.due.pop_front()) else {
        return Ok(cx.undefined());
    };
    let envs = life::environments(cx);
    let scope = cx.handles_len();
    let previous: Vec<_> = envs.iter().map(|env| env.enter(cx)).collect();
    // SAFETY: the addon's callback, with its handle, which is live until it has closed, on the
    // thread of its loop.
    unsafe { due.call() };
    for (env, previous) in envs.iter().zip(previous) {
        env.leave(previous);
    }
    cx.truncate_handles(scope);
    // What JavaScript threw stays pending, as in Node, until an environment's next call ends.
    match envs.iter().find_map(|env| env.fatal.borrow_mut().take()) {
        Some(fatal) => Err(fatal),
        None => Ok(cx.undefined()),
    }
}

impl Due {
    /// # Safety
    /// The handle is live.
    unsafe fn call(self) {
        // SAFETY: the caller's. No list is borrowed while a callback runs.
        unsafe {
            match self {
                Due::Watcher(at) => {
                    if let Some(cb) = (*at.cast::<uv_watcher_t>()).cb {
                        cb(at);
                    }
                }
                Due::Timer(at) => {
                    uv_timer_stop(at.cast());
                    uv_timer_again(at.cast());
                    if let Some(cb) = (*at.cast::<uv_timer_t>()).cb {
                        cb(at);
                    }
                }
                Due::Async(at) => {
                    if let Some(cb) = (*at.cast::<uv_async_t>()).cb {
                        cb(at);
                    }
                }
                Due::Poll(at, status, events) => {
                    if status != 0 {
                        uv_poll_stop(at.cast());
                    }
                    if let Some(cb) = (*at.cast::<uv_poll_t>()).cb {
                        cb(at, status, events);
                    }
                }
                Due::Work(request, status) => {
                    LOOP.with_borrow_mut(|of| of.works.remove(&request));
                    let request = request as *mut uv_work_t;
                    if let Some(after) = (*request).after {
                        after(request, status);
                    }
                }
                Due::Close(at) => {
                    (*at).flags |= CLOSED;
                    LOOP.with_borrow_mut(|of| of.handles.retain(|&other| other != at));
                    if let Some(cb) = (*at).close_cb {
                        cb(at);
                    }
                }
            }
        }
    }
}

// What addons call. SAFETY, for all of them: libuv's contract. The handles and requests are live
// memory of the type the function takes, initialized but for the `init` functions, and only
// [uv_async_send] is called from other threads than the loop's.

/// `uv__handle_init`.
unsafe fn init(uv_loop: *mut uv_loop_t, at: Handle, kind: c_int) {
    unsafe {
        (*at).uv_loop = uv_loop;
        (*at).kind = kind;
        (*at).flags = REFERENCED;
        (*at).close_cb = None;
        (*at).next_closing = 0;
    }
    LOOP.with_borrow_mut(|of| of.handles.push(at));
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_default_loop() -> *mut uv_loop_t {
    let default = DEFAULT.load(Ordering::Acquire) as *mut uv_loop_t;
    LOOP.with_borrow_mut(|of| if of.given.is_none() && !default.is_null() { default } else { of.give() })
}

/// The loop of this thread, for `napi_get_uv_event_loop`.
pub(crate) fn current() -> *mut uv_loop_t {
    LOOP.with_borrow_mut(Loop::give)
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_loop_size() -> usize {
    LOOP_SIZE
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_loop_get_data(uv_loop: *const uv_loop_t) -> *mut c_void {
    unsafe { (*uv_loop).data }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_loop_set_data(uv_loop: *mut uv_loop_t, data: *mut c_void) {
    unsafe { (*uv_loop).data = data };
}

/// Whether something of addons keeps the loop going.
#[unsafe(no_mangle)]
pub extern "C" fn uv_loop_alive(_: *const uv_loop_t) -> c_int {
    LOOP.with_borrow(|of| c_int::from(of.alive()))
}

/// The program's loop cannot be closed while it runs.
#[unsafe(no_mangle)]
pub extern "C" fn uv_loop_close(_: *mut uv_loop_t) -> c_int {
    -libc::EBUSY
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_loop_new() -> *mut uv_loop_t {
    std::ptr::null_mut()
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_now(_: *const uv_loop_t) -> u64 {
    LOOP.with_borrow(|of| of.time)
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_update_time(_: *mut uv_loop_t) {
    LOOP.with_borrow_mut(|of| of.time = uv_hrtime() / 1_000_000);
}

/// The descriptor of libuv's own polling, which there is none of.
#[unsafe(no_mangle)]
pub extern "C" fn uv_backend_fd(_: *const uv_loop_t) -> c_int {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_backend_timeout(_: *const uv_loop_t) -> c_int {
    LOOP.with_borrow(|of| if of.alive() && of.idle.is_empty() && of.closing.is_empty() { -1 } else { 0 })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_walk(_: *mut uv_loop_t, walk: Option<unsafe extern "C" fn(Handle, *mut c_void)>, argument: *mut c_void) {
    let handles = LOOP.with_borrow(|of| of.handles.clone());
    if let Some(walk) = walk {
        for at in handles {
            unsafe { walk(at, argument) };
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_ref(at: Handle) {
    let handle = unsafe { &mut *at };
    if handle.flags & REFERENCED == 0 {
        handle.flags |= REFERENCED;
        LOOP.with_borrow_mut(|of| of.active += usize::from(handle.flags & (ACTIVE | CLOSING) == ACTIVE));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_unref(at: Handle) {
    let handle = unsafe { &mut *at };
    if handle.flags & REFERENCED != 0 {
        handle.flags &= !REFERENCED;
        LOOP.with_borrow_mut(|of| of.active -= usize::from(handle.flags & (ACTIVE | CLOSING) == ACTIVE));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_has_ref(at: *const uv_handle_t) -> c_int {
    c_int::from(unsafe { (*at).flags } & REFERENCED != 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_is_active(at: *const uv_handle_t) -> c_int {
    c_int::from(unsafe { (*at).flags } & ACTIVE != 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_is_closing(at: *const uv_handle_t) -> c_int {
    c_int::from(unsafe { (*at).flags } & (CLOSING | CLOSED) != 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_close(at: Handle, cb: Option<Callback>) {
    let handle = unsafe { &mut *at };
    if handle.flags & (CLOSING | CLOSED) != 0 {
        return;
    }
    LOOP.with_borrow_mut(|of| {
        of.stop(handle);
        handle.flags |= CLOSING;
        handle.close_cb = cb;
        of.closing.push(at);
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_handle_size(kind: c_int) -> usize {
    HANDLES.get(kind as usize).map_or(usize::MAX, |&(_, size)| size)
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_handle_type_name(kind: c_int) -> *const c_char {
    if kind == 17 {
        return c"file".as_ptr();
    }
    HANDLES.get(kind as usize).filter(|_| kind > 0).map_or(std::ptr::null(), |(name, _)| name.as_ptr())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_handle_get_type(at: *const uv_handle_t) -> c_int {
    unsafe { (*at).kind }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_handle_get_data(at: *const uv_handle_t) -> *mut c_void {
    unsafe { (*at).data }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_handle_set_data(at: Handle, data: *mut c_void) {
    unsafe { (*at).data = data };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_handle_get_loop(at: *const uv_handle_t) -> *mut uv_loop_t {
    unsafe { (*at).uv_loop }
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_req_size(kind: c_int) -> usize {
    REQUESTS.get(kind as usize).map_or(usize::MAX, |&(_, size)| size)
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_req_type_name(kind: c_int) -> *const c_char {
    REQUESTS.get(kind as usize).filter(|_| kind > 0).map_or(std::ptr::null(), |(name, _)| name.as_ptr())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_req_get_type(request: *const uv_req_t) -> c_int {
    unsafe { (*request).kind }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_req_get_data(request: *const uv_req_t) -> *mut c_void {
    unsafe { (*request).data }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_req_set_data(request: *mut uv_req_t, data: *mut c_void) {
    unsafe { (*request).data = data };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_fileno(at: *const uv_handle_t, fd: *mut c_int) -> c_int {
    unsafe {
        match (*at).kind {
            TCP | PIPE | TTY | UDP => UV_EBADF,
            POLL if (*at).flags & (CLOSING | CLOSED) != 0 => UV_EBADF,
            POLL => {
                *fd = (*at.cast::<uv_poll_t>()).fd;
                0
            }
            _ => UV_EINVAL,
        }
    }
}

unsafe fn watcher_init(uv_loop: *mut uv_loop_t, at: *mut uv_watcher_t, kind: c_int) -> c_int {
    unsafe {
        init(uv_loop, at.cast(), kind);
        (*at).cb = None;
    }
    0
}

unsafe fn watcher_start(at: *mut uv_watcher_t, cb: Option<Callback>) -> c_int {
    let watcher = unsafe { &mut *at };
    if watcher.handle.flags & ACTIVE != 0 {
        return 0;
    }
    if cb.is_none() {
        return UV_EINVAL;
    }
    watcher.cb = cb;
    LOOP.with_borrow_mut(|of| {
        of.start(&mut watcher.handle);
        // The one started last runs first.
        of.watchers(watcher.handle.kind).insert(0, at.cast());
    });
    0
}

unsafe fn stop(at: Handle) -> c_int {
    LOOP.with_borrow_mut(|of| of.stop(unsafe { &mut *at }));
    0
}

macro_rules! watchers {
    ($($kind:ident $init:ident $start:ident $stop:ident)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $init(uv_loop: *mut uv_loop_t, at: *mut uv_watcher_t) -> c_int {
            unsafe { watcher_init(uv_loop, at, $kind) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $start(at: *mut uv_watcher_t, cb: Option<Callback>) -> c_int {
            unsafe { watcher_start(at, cb) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $stop(at: *mut uv_watcher_t) -> c_int {
            unsafe { stop(at.cast()) }
        }
    )*};
}

watchers! {
    IDLE uv_idle_init uv_idle_start uv_idle_stop
    PREPARE uv_prepare_init uv_prepare_start uv_prepare_stop
    CHECK uv_check_init uv_check_start uv_check_stop
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_timer_init(uv_loop: *mut uv_loop_t, at: *mut uv_timer_t) -> c_int {
    unsafe {
        init(uv_loop, at.cast(), TIMER);
        (*at).cb = None;
        (*at).timeout = 0;
        (*at).repeat = 0;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_timer_start(at: *mut uv_timer_t, cb: Option<Callback>, timeout: u64, repeat: u64) -> c_int {
    let timer = unsafe { &mut *at };
    if cb.is_none() || timer.handle.flags & (CLOSING | CLOSED) != 0 {
        return UV_EINVAL;
    }
    LOOP.with_borrow_mut(|of| {
        of.stop(&mut timer.handle);
        timer.cb = cb;
        timer.timeout = of.time.saturating_add(timeout);
        timer.repeat = repeat;
        timer.start_id = of.started;
        of.started += 1;
        of.start(&mut timer.handle);
        of.timers.push(at.cast());
    });
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_timer_stop(at: *mut uv_timer_t) -> c_int {
    unsafe { stop(at.cast()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_timer_again(at: *mut uv_timer_t) -> c_int {
    unsafe {
        let (cb, repeat) = ((*at).cb, (*at).repeat);
        if cb.is_none() {
            return UV_EINVAL;
        }
        if repeat != 0 {
            uv_timer_start(at, cb, repeat, repeat);
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_timer_set_repeat(at: *mut uv_timer_t, repeat: u64) {
    unsafe { (*at).repeat = repeat };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_timer_get_repeat(at: *const uv_timer_t) -> u64 {
    unsafe { (*at).repeat }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_timer_get_due_in(at: *const uv_timer_t) -> u64 {
    LOOP.with_borrow(|of| unsafe { (*at).timeout }.saturating_sub(of.time))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_async_init(uv_loop: *mut uv_loop_t, at: *mut uv_async_t, cb: Option<Callback>) -> c_int {
    unsafe {
        init(uv_loop, at.cast(), ASYNC);
        (*at).cb = cb;
        (*at).pending = AtomicI32::new(0);
        LOOP.with_borrow_mut(|of| {
            of.start(&mut (*at).handle);
            of.asyncs.push(at.cast());
        });
    }
    0
}

/// From any thread. Several before the loop looks make one call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_async_send(at: *mut uv_async_t) -> c_int {
    unsafe {
        // Loops are never freed, and the handle may be once the loop has seen `pending`.
        let signal = &(*(*at).handle.uv_loop).signal;
        if (*at).pending.swap(1, Ordering::AcqRel) == 0 {
            signal.sent.store(true, Ordering::Release);
            signal.thread.unpark();
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_poll_init(uv_loop: *mut uv_loop_t, at: *mut uv_poll_t, fd: c_int) -> c_int {
    if LOOP.with_borrow(|of| of.polls.iter().any(|watch| watch.fd == fd)) {
        return -libc::EEXIST;
    }
    unsafe {
        // SAFETY: fcntl checks the descriptor.
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return -std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EINVAL);
        }
        init(uv_loop, at.cast(), POLL);
        (*at).cb = None;
        (*at).fd = fd;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_poll_init_socket(uv_loop: *mut uv_loop_t, at: *mut uv_poll_t, socket: c_int) -> c_int {
    unsafe { uv_poll_init(uv_loop, at, socket) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_poll_start(at: *mut uv_poll_t, events: c_int, cb: Option<PollCallback>) -> c_int {
    let poll = unsafe { &mut *at };
    if poll.handle.flags & (CLOSING | CLOSED) != 0 {
        return UV_EINVAL;
    }
    LOOP.with_borrow_mut(|of| {
        if of.polls.iter().any(|watch| watch.fd == poll.fd && watch.handle != at.cast()) {
            return -libc::EEXIST;
        }
        of.stop(&mut poll.handle);
        if events != 0 {
            poll.cb = cb;
            of.start(&mut poll.handle);
            of.polls.push(Watch { handle: at.cast(), fd: poll.fd, events, told: Default::default() });
        }
        0
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_poll_stop(at: *mut uv_poll_t) -> c_int {
    unsafe { stop(at.cast()) }
}

/// Runs `work` on the pool `napi_async_work` has too, as Node's addons share libuv's.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_queue_work(uv_loop: *mut uv_loop_t, at: *mut uv_work_t, work: Option<WorkCallback>, after: Option<AfterWork>) -> c_int {
    let Some(run) = work else { return UV_EINVAL };
    let signal = unsafe {
        (*at).req.kind = WORK;
        (*at).uv_loop = uv_loop;
        (*at).work = work;
        (*at).after = after;
        &(*uv_loop).signal
    };
    let ticket = Arc::new(AtomicU8::new(WAITING));
    // As a number, which may go to another thread.
    let request = at as usize;
    LOOP.with_borrow_mut(|of| of.works.insert(request, ticket.clone()));
    POOL.submit([Box::new(move || {
        if ticket.compare_exchange(WAITING, RUNNING, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            // SAFETY: libuv's contract: `work` may run on any thread, and the request is live
            // until `after` is called.
            unsafe { run(request as *mut uv_work_t) };
            signal.end(request, 0);
        }
    }) as vela_host::Work]);
    0
}

impl Signal {
    fn end(&self, request: usize, status: c_int) {
        self.worked.lock().unwrap().push_back((request, status));
        self.thread.unpark();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_cancel(request: *mut uv_req_t) -> c_int {
    unsafe {
        if (*request).kind != WORK {
            return UV_EINVAL;
        }
        let waits = LOOP.with_borrow(|of| {
            of.works
                .get(&(request as usize))
                .is_some_and(|ticket| ticket.compare_exchange(WAITING, CANCELLED, Ordering::AcqRel, Ordering::Acquire).is_ok())
        });
        if !waits {
            return -libc::EBUSY;
        }
        (*(*request.cast::<uv_work_t>()).uv_loop).signal.end(request as usize, -libc::ECANCELED);
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_hrtime() -> u64 {
    // The clock of `Instant`, so that the two can be compared.
    const CLOCK: libc::clockid_t = if cfg!(target_os = "macos") { 8 } else { 1 };
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: writes the time.
    unsafe { libc::clock_gettime(CLOCK, &mut now) };
    now.tv_sec as u64 * 1_000_000_000 + now.tv_nsec as u64
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_sleep(milliseconds: u32) {
    thread::sleep(Duration::from_millis(milliseconds.into()));
}

const VERSION: (u32, &CStr) = (0x013500, c"1.53.0");

#[unsafe(no_mangle)]
pub extern "C" fn uv_version() -> u32 {
    VERSION.0
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_version_string() -> *const c_char {
    VERSION.1.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_buf_init(base: *mut c_char, len: u32) -> uv_buf_t {
    uv_buf_t { base, len: len as usize }
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_translate_sys_error(error: c_int) -> c_int {
    if error <= 0 { error } else { -error }
}

/// The name and message of libuv's error `error`.
fn error_texts(error: c_int) -> [String; 2] {
    match UV_ERRORS.iter().find(|&&(_, linux, macos, _)| uv_code(linux, macos) == error) {
        Some(&(name, _, _, message)) => [name.to_string(), message.to_string()],
        None => std::array::from_fn(|_| format!("Unknown system error {error}")),
    }
}

/// A C string that lives as long as the process: made once for each error a thread asks of.
fn error_text(error: c_int, which: usize) -> *const c_char {
    thread_local! {
        static TEXTS: RefCell<BTreeMap<c_int, [&'static CStr; 2]>> = const { RefCell::new(BTreeMap::new()) };
    }
    TEXTS.with_borrow_mut(|texts| {
        let made = || error_texts(error).map(|text| &*Box::leak(CString::new(text).unwrap_or_default().into_boxed_c_str()));
        texts.entry(error).or_insert_with(made)[which].as_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_err_name(error: c_int) -> *const c_char {
    error_text(error, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_strerror(error: c_int) -> *const c_char {
    error_text(error, 1)
}

unsafe fn copy_text(text: &str, to: *mut c_char, size: usize) -> *mut c_char {
    if size > 0 {
        let length = text.len().min(size - 1);
        unsafe {
            std::ptr::copy_nonoverlapping(text.as_ptr(), to.cast(), length);
            *to.add(length) = 0;
        }
    }
    to
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_err_name_r(error: c_int, to: *mut c_char, size: usize) -> *mut c_char {
    unsafe { copy_text(&error_texts(error)[0], to, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_strerror_r(error: c_int, to: *mut c_char, size: usize) -> *mut c_char {
    unsafe { copy_text(&error_texts(error)[1], to, size) }
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_os_getpid() -> c_int {
    std::process::id() as c_int
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_os_getppid() -> c_int {
    std::os::unix::process::parent_id() as c_int
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_available_parallelism() -> u32 {
    thread::available_parallelism().map_or(1, |count| count.get() as u32)
}
