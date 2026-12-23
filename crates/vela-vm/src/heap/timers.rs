//! Timers (docs/async.md step 4): `setTimeout` and `setInterval`'s schedule, in a 4-ary
//! min-heap keyed by expiry and then by the order they were scheduled in (Go's timers).
//! Each scheduled timer has a record holding its `Timeout` object, a root while it is
//! scheduled. Clearing or firing frees the record; heap entries whose record moved on are
//! skipped when they reach the top. `builtins/timers.ts` runs Node's loop over these.

use super::Heap;
use crate::value::Val;
use std::time::Duration;
use vela_sys::clock::Instant;

#[derive(Clone, Copy)]
struct Entry {
    /// Milliseconds since the run started.
    expiry: f64,
    /// When it was scheduled, to order equal expiries; also tells a stale entry from its
    /// record's current one.
    seq: u64,
    id: u32,
}

impl Entry {
    fn before(&self, other: &Entry) -> bool {
        self.expiry < other.expiry || (self.expiry == other.expiry && self.seq < other.seq)
    }
}

struct TimerRec {
    object: Val,
    seq: u64,
    /// Keeps the loop running (`ref()`, the default) or not (`unref()`).
    refed: bool,
    active: bool,
}

#[derive(Default)]
pub(crate) struct Timers {
    start: Option<Instant>,
    queue: Vec<Entry>,
    items: Vec<TimerRec>,
    free: Vec<u32>,
    seq: u64,
    /// Scheduled timers that keep the loop running.
    refed: u32,
}

impl Timers {
    pub(crate) fn clear(&mut self) {
        self.queue.clear();
        self.items.clear();
        self.free.clear();
        self.seq = 0;
        self.refed = 0;
        self.start = Some(Instant::now());
    }

    pub(crate) fn roots(&self, out: &mut Vec<Val>) {
        out.extend(self.items.iter().filter(|rec| rec.active).map(|rec| rec.object));
    }

    pub(crate) fn bytes(&self) -> usize {
        self.queue.capacity() * size_of::<Entry>() + self.items.capacity() * size_of::<TimerRec>()
    }

    /// Milliseconds since the run started.
    fn now(&self) -> f64 {
        self.start.map_or(0.0, |start| start.elapsed().as_millis() as f64)
    }

    fn push(&mut self, entry: Entry) {
        let mut at = self.queue.len();
        self.queue.push(entry);
        while at > 0 {
            let parent = (at - 1) / 4;
            if !self.queue[at].before(&self.queue[parent]) {
                break;
            }
            self.queue.swap(at, parent);
            at = parent;
        }
    }

    fn pop(&mut self) {
        let last = self.queue.len() - 1;
        self.queue.swap(0, last);
        self.queue.pop();
        let len = self.queue.len();
        let mut at = 0;
        loop {
            let first = at * 4 + 1;
            if first >= len {
                break;
            }
            let mut least = first;
            for child in first + 1..(first + 4).min(len) {
                if self.queue[child].before(&self.queue[least]) {
                    least = child;
                }
            }
            if !self.queue[least].before(&self.queue[at]) {
                break;
            }
            self.queue.swap(at, least);
            at = least;
        }
    }

    /// The earliest entry whose record is still scheduled, dropping stale ones.
    fn peek(&mut self) -> Option<Entry> {
        while let Some(&top) = self.queue.first() {
            let rec = &self.items[top.id as usize];
            if rec.active && rec.seq == top.seq {
                return Some(top);
            }
            self.pop();
        }
        None
    }

    fn release(&mut self, id: u32) {
        let rec = &mut self.items[id as usize];
        if rec.active {
            rec.active = false;
            rec.object = Val::UNDEFINED;
            if rec.refed {
                self.refed -= 1;
            }
            self.free.push(id);
        }
    }
}

impl Heap {
    /// `timerStart(timeout, delay, refed, start)`: schedules `timeout` `delay` ms after
    /// `start` (the loop's time, as `loopNow` gave it; now when negative); its record's
    /// id.
    pub(crate) fn timer_start(&mut self, object: Val, delay: f64, refed: bool, start: f64) -> u32 {
        let timers = &mut self.timers;
        let start = if start < 0.0 { timers.now() } else { start };
        let expiry = start + delay;
        timers.seq += 1;
        let rec = TimerRec {
            object,
            seq: timers.seq,
            refed,
            active: true,
        };
        let id = match timers.free.pop() {
            Some(id) => {
                timers.items[id as usize] = rec;
                id
            }
            None => {
                timers.items.push(rec);
                (timers.items.len() - 1) as u32
            }
        };
        if refed {
            timers.refed += 1;
        }
        let seq = timers.seq;
        timers.push(Entry { expiry, seq, id });
        self.allocated += size_of::<Entry>();
        id
    }

    /// `timerClear(id)`: unschedules the timer.
    pub(crate) fn timer_clear(&mut self, id: f64) {
        if id >= 0.0 && (id as usize) < self.timers.items.len() {
            self.timers.release(id as u32);
        }
    }

    pub(crate) fn timers_refed(&self) -> u32 {
        self.timers.refed
    }

    /// `timerRef(id, refed)`: whether the scheduled timer keeps the loop running.
    pub(crate) fn timer_ref(&mut self, id: f64, refed: bool) {
        let timers = &mut self.timers;
        let Some(rec) = timers.items.get_mut(id as usize).filter(|_| id >= 0.0) else {
            return;
        };
        if rec.active && rec.refed != refed {
            rec.refed = refed;
            if refed {
                timers.refed += 1;
            } else {
                timers.refed -= 1;
            }
        }
    }

    /// `timerDue(now)`: the next timer due at `now` (unscheduled now: its record is
    /// free), or `undefined`.
    pub(crate) fn timer_due(&mut self, now: f64) -> Val {
        let timers = &mut self.timers;
        match timers.peek() {
            Some(entry) if entry.expiry <= now => {
                let object = timers.items[entry.id as usize].object;
                timers.pop();
                timers.release(entry.id);
                object
            }
            _ => Val::UNDEFINED,
        }
    }

    /// `loopNow(first)`: the loop's time for a timers phase. On the loop's first turn a
    /// timer due within the next millisecond counts as due (waiting for it), so that a
    /// `setTimeout(f, 0)` from the main module always runs before a `setImmediate`:
    /// Node leaves that order to chance.
    pub(crate) fn loop_now(&mut self, first: bool) -> f64 {
        let now = self.timers.now();
        if first
            && let Some(entry) = self.timers.peek()
            && entry.expiry <= now + 1.0
        {
            self.timers.sleep_until(entry.expiry);
            return entry.expiry.max(now);
        }
        now
    }

    /// Whether a scheduled timer keeps the loop running.
    pub(crate) fn loop_alive(&self) -> bool {
        self.timers.refed > 0
    }

    /// When the next timer is due.
    pub(crate) fn next_timer(&mut self) -> Option<Instant> {
        let entry = self.timers.peek()?;
        let start = self.timers.start?;
        Some(start + Duration::from_secs_f64(entry.expiry.max(0.0) / 1000.0))
    }
}

impl Timers {
    fn sleep_until(&self, expiry: f64) {
        let now = self.now();
        // On WebAssembly nothing can sleep.
        if expiry > now && !cfg!(target_family = "wasm") {
            std::thread::sleep(Duration::from_secs_f64((expiry - now) / 1000.0));
        }
    }
}
