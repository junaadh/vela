//! A pool of threads for work that blocks. Its threads stay a while between tasks, to
//! save starting one for each, and tasks may outlive whoever submitted them.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

/// What a [Pool] runs.
pub type Work = Box<dyn FnOnce() + Send>;

const IDLE_TIMEOUT: Duration = Duration::from_secs(5);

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
