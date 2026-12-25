//! A pool of threads for work that blocks. Its threads stay a while between tasks, to
//! save starting one for each, and tasks may outlive whoever submitted them.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

/// What a [Pool] runs.
pub type Work = Box<dyn FnOnce() + Send>;

const IDLE_TIMEOUT: Duration = Duration::from_secs(5);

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
    /// Runs each of `work`, those of the same threads started in this order.
    pub fn submit(&self, work: impl IntoIterator<Item = (Threads, Work)>) {
        let (few, many): (Vec<_>, Vec<_>) = work.into_iter().partition(|(threads, _)| *threads == Threads::Few);
        for (threads, work) in [(Threads::Few, few), (Threads::Many, many)] {
            if work.is_empty() {
                continue;
            }
            let pool = match threads {
                Threads::Few => self.few.get_or_init(|| Pool::new(uv_threads())),
                Threads::Many => &self.many,
            };
            pool.submit(work.into_iter().map(|(_, work)| work));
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
    limit: usize,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
}

#[derive(Default)]
struct Queue {
    pending: VecDeque<Work>,
    running: usize,
    /// The threads that wait for work, the last to finish on top: it is the one woken
    /// first, while its stack is still in the cache. Whoever wakes one takes it out.
    idle: Vec<Thread>,
    closed: bool,
}

impl Pool {
    pub fn new(limit: usize) -> Pool {
        Pool {
            shared: Arc::default(),
            limit,
        }
    }

    /// Runs each of `work` on a thread of the pool, started in this order.
    pub fn submit(&self, work: impl IntoIterator<Item = Work>) {
        let mut queue = self.shared.queue.lock().unwrap();
        let before = queue.pending.len();
        queue.pending.extend(work);
        let added = queue.pending.len() - before;
        // A thread for each, and no more: the others sleep on.
        let kept = queue.idle.len().saturating_sub(added);
        let woken = queue.idle.split_off(kept);
        let started = (added - woken.len()).min(self.limit.saturating_sub(queue.running));
        queue.running += started;
        drop(queue);

        for thread in woken {
            thread.unpark();
        }
        for _ in 0..started {
            let shared = Arc::clone(&self.shared);
            thread::spawn(move || {
                while let Some(work) = shared.next() {
                    work();
                }
            });
        }
    }
}

impl Shared {
    /// The next work, waited for: none when this thread is to end.
    fn next(&self) -> Option<Work> {
        let mut queue = self.queue.lock().unwrap();
        loop {
            if let Some(work) = queue.pending.pop_front() {
                return Some(work);
            }
            if queue.closed {
                queue.running -= 1;
                return None;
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
