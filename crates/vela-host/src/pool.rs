//! A pool of threads for work that blocks. Its threads stay a while between tasks, to
//! save starting one for each, and tasks may outlive whoever submitted them.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

/// What a [Pool] runs.
pub type Work = Box<dyn FnOnce() + Send>;

/// The stack of a thread of the pool, libuv's.
const STACK: usize = 8 << 20;

const IDLE_TIMEOUT: Duration = Duration::from_secs(5);
/// About what waking a thread takes, there and back.
const LOOKOUT: Duration = Duration::from_micros(20);

/// Whether a thread out of work is to look out for more a moment before it sleeps. That pays
/// for a program that makes one call right after another; one that works longer than
/// [LOOKOUT] between its calls would have a processor spin for each. So every lookout in vain
/// doubles how many are left out before the next, and one that saw work starts over.
#[derive(Default)]
struct Lookout {
    /// How many were in vain since the last that saw work.
    vain: u32,
    /// How many to leave out still.
    skip: u32,
}

impl Lookout {
    /// The most left out in a row is two to this power: that often it is tried again.
    const MOST: u32 = 6;

    fn due(&mut self) -> bool {
        let due = self.skip == 0;
        self.skip = self.skip.saturating_sub(1);
        due
    }

    fn ended(&mut self, saw: bool) {
        self.vain = if saw { 0 } else { (self.vain + 1).min(Self::MOST) };
        self.skip = if saw { 0 } else { 1 << self.vain };
    }
}

/// Which threads a [Work] runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Threads {
    /// As many as libuv has ([uv_threads]): for what ends by itself (files, names, ciphers).
    /// More would only stand in each other's way, and programs see the order such work ends in.
    Few,
    /// For what may wait as long as it likes: a thread each, up to a limit.
    Many,
}

/// The most threads that host functions block at once (`accept`, `read`, `wait`, ...).
const MOST_WAITING: usize = 64;

/// The pools of an event loop.
pub struct Pools {
    /// Made for the first work, as libuv makes its own: a program may set its size until then.
    few: OnceLock<Pool>,
    many: Pool,
}

impl Default for Pools {
    fn default() -> Self {
        Self { few: OnceLock::new(), many: Pool::new(MOST_WAITING) }
    }
}

impl Pools {
    /// Runs `work` on a thread of its kind, after what was submitted for them before.
    pub fn submit(&self, threads: Threads, work: Work) {
        let pool = match threads {
            Threads::Few => self.few.get_or_init(|| Pool::new(uv_threads())),
            Threads::Many => &self.many,
        };
        pool.submit([work]);
    }

    /// Drops the work not begun; what runs goes on by itself.
    pub fn abandon(&self) {
        for pool in self.few.get().into_iter().chain([&self.many]) {
            pool.shared.queue.lock().unwrap().pending.clear();
        }
    }
}

/// What the program gave `process.env.UV_THREADPOOL_SIZE`, or 0.
static GIVEN: AtomicUsize = AtomicUsize::new(0);

/// The program set `UV_THREADPOOL_SIZE` in its environment, or removed it.
pub fn set_uv_threads(size: Option<&str>) {
    GIVEN.store(uv_size(size), Ordering::Relaxed);
}

/// How many threads libuv's pool has: `UV_THREADPOOL_SIZE`, else 4.
pub fn uv_threads() -> usize {
    match GIVEN.load(Ordering::Relaxed) {
        0 => uv_size(std::env::var("UV_THREADPOOL_SIZE").ok().as_deref()),
        given => given,
    }
}

/// libuv's reading of it (`init_threads` of `src/threadpool.c`): C's `atoi`, then 1 to 1024.
fn uv_size(size: Option<&str>) -> usize {
    let Some(size) = size else { return 4 };
    let size = size.trim_start();
    let digits = size.trim_start_matches(['+', '-']);
    let digits = &digits[..digits.bytes().take_while(u8::is_ascii_digit).count()];
    // Below zero, it is a large number without a sign.
    if size.starts_with('-') && digits.bytes().any(|digit| digit != b'0') {
        return 1024;
    }
    digits.parse().unwrap_or(if digits.is_empty() { 1 } else { 1024 }).clamp(1, 1024)
}

/// At most `limit` threads, each started when work finds none idle.
pub struct Pool {
    shared: Arc<Shared>,
}

struct Shared {
    queue: Mutex<Queue>,
    limit: usize,
    /// Counts the submissions, for the thread that looks out for one.
    submitted: AtomicUsize,
}

#[derive(Default)]
struct Queue {
    pending: VecDeque<Work>,
    running: usize,
    /// The threads that wait for work, the last to finish on top: it is the one woken
    /// first, while its stack is still in the cache. Whoever wakes one takes it out.
    idle: Vec<Thread>,
    /// A thread is on its way to the queue. It calls the next one if it leaves work there, so
    /// that a flood of short work does not wake a thread for each piece only to find it done.
    coming: bool,
    lookout: Lookout,
    closed: bool,
}

/// Who is to come for the work that is left.
enum Call {
    Nobody,
    Idle(Thread),
    New,
}

impl Queue {
    /// One more thread for the work there is, if one can come and none is on its way.
    fn call(&mut self, limit: usize) -> Call {
        if self.pending.is_empty() || self.coming {
            return Call::Nobody;
        }
        let call = match self.idle.pop() {
            Some(thread) => Call::Idle(thread),
            None if self.running < limit => {
                self.running += 1;
                Call::New
            }
            None => return Call::Nobody,
        };
        self.coming = true;
        call
    }
}

impl Pool {
    pub fn new(limit: usize) -> Pool {
        Pool { shared: Arc::new(Shared { queue: Mutex::default(), limit, submitted: AtomicUsize::new(0) }) }
    }

    /// Runs each of `work` on a thread of the pool, started in this order.
    pub fn submit(&self, work: impl IntoIterator<Item = Work>) {
        let mut queue = self.shared.queue.lock().unwrap();
        queue.pending.extend(work);
        let call = queue.call(self.shared.limit);
        drop(queue);
        self.shared.submitted.fetch_add(1, Ordering::Release);
        self.shared.bring(call);
    }
}

impl Shared {
    fn bring(self: &Arc<Self>, call: Call) {
        match call {
            Call::Nobody => {}
            Call::Idle(thread) => thread.unpark(),
            Call::New => {
                let shared = Arc::clone(self);
                // As libuv's pool has them: what runs here may be an addon's, which expects it.
                let run = move || {
                    let mut came = true;
                    while let Some(work) = shared.next(came) {
                        came = false;
                        work();
                    }
                };
                thread::Builder::new().stack_size(STACK).spawn(run).expect("a thread of the pool starts");
            }
        }
    }

    /// The next work, waited for: none when this thread is to end. `came`: it was called for,
    /// and is here now.
    fn next(self: &Arc<Self>, mut came: bool) -> Option<Work> {
        let mut looked = false;
        let mut queue = self.queue.lock().unwrap();
        loop {
            if came {
                queue.coming = false;
            }
            if let Some(work) = queue.pending.pop_front() {
                let call = queue.call(self.limit);
                drop(queue);
                self.bring(call);
                return Some(work);
            }
            if queue.closed {
                queue.running -= 1;
                return None;
            }
            // One thread at a time looks out a moment before it sleeps: a program that waits for
            // one call and makes the next need not wake it.
            if !looked && !queue.coming && queue.lookout.due() {
                queue.coming = true;
                let seen = self.submitted.load(Ordering::Acquire);
                drop(queue);
                let until = Instant::now() + LOOKOUT;
                while self.submitted.load(Ordering::Acquire) == seen && Instant::now() < until {
                    std::hint::spin_loop();
                }
                let saw = self.submitted.load(Ordering::Acquire) != seen;
                queue = self.queue.lock().unwrap();
                queue.lookout.ended(saw);
                (came, looked) = (true, true);
                continue;
            }
            let this = thread::current();
            let id = this.id();
            queue.idle.push(this);
            let until = Instant::now() + IDLE_TIMEOUT;
            loop {
                drop(queue);
                thread::park_timeout(until.saturating_duration_since(Instant::now()));
                queue = self.queue.lock().unwrap();
                let Some(at) = queue.idle.iter().position(|thread| thread.id() == id) else {
                    (came, looked) = (true, false);
                    break; // Woken for work, or to end.
                };
                if Instant::now() >= until {
                    queue.idle.remove(at);
                    queue.running -= 1;
                    return None;
                }
            }
        }
    }
}

impl Drop for Pool {
    /// Work not begun is dropped; what runs goes on by itself.
    fn drop(&mut self) {
        let mut queue = self.shared.queue.lock().unwrap();
        queue.closed = true;
        queue.pending.clear();
        let idle = std::mem::take(&mut queue.idle);
        drop(queue);
        for thread in idle {
            thread.unpark();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many of `calls` looks for work are made, when each `sees` work or not.
    fn looks(lookout: &mut Lookout, calls: usize, sees: bool) -> usize {
        (0..calls).filter(|_| lookout.due().then(|| lookout.ended(sees)).is_some()).count()
    }

    #[test]
    fn lookouts_in_vain_become_rare() {
        let mut lookout = Lookout::default();
        assert_eq!(looks(&mut lookout, 1000, true), 1000);
        assert!(looks(&mut lookout, 1000, false) < 25);
        // Work soon after another is noticed again, then looked out for each time.
        assert!(looks(&mut lookout, 1000, true) > 900);
    }
}
