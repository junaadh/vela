//! What a program sees of its `Worker`s, which are processes: how long their event loops
//! ran and slept, and `SharedArrayBuffer`s, in memory both share.

use crate::handles::Handles;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use vela_host::{LoopEvent, Registry, Resolver};
use vela_sys::process::{Shared, now};
use vela_sys::shared::{SharedBytes, Ticket, directory};
use vela_vm::{ArrayBuffer, Cx, JsValue, Throw};

/// `Shared`'s words: when the loop started (0: not yet), and [idle_word].
const STARTED: usize = 0;
const IDLE: usize = 1;

thread_local! {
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

pub(crate) fn install(registry: &mut Registry) {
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
