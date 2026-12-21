//! What a program sees of its `Worker`s, which are processes: how long their event loops
//! ran and slept, in memory both share.

use crate::handles::Handles;
use std::cell::RefCell;
use std::path::Path;
use std::sync::atomic::Ordering;
use vela_host::LoopEvent;
use vela_sys::process::{Shared, now};

/// `Shared`'s words: when the loop started (0: not yet), and [idle_word].
const STARTED: usize = 0;
const IDLE: usize = 1;

thread_local! {
    /// The workers' loops, by the number JavaScript holds.
    static LOOPS: RefCell<Handles<Shared>> = const { RefCell::new(Handles::new()) };
    /// In a worker: its own loop, for its parent to read.
    static OWN: RefCell<Option<Shared>> = const { RefCell::new(None) };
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
