//! A pool of threads for work that blocks. Its threads stay a while between tasks, to
//! save starting one for each, and tasks may outlive whoever submitted them.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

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
    wake: Condvar,
}

#[derive(Default)]
struct Queue {
    pending: VecDeque<Work>,
    running: usize,
    idle: usize,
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
        queue.pending.extend(work);
        let missing = queue.pending.len().saturating_sub(queue.idle);
        let started = missing.min(self.limit.saturating_sub(queue.running));
        queue.running += started;
        let woken = queue.pending.len().min(queue.idle);
        drop(queue);

        if woken == 1 {
            self.shared.wake.notify_one();
        } else if woken > 1 {
            self.shared.wake.notify_all();
        }
        for _ in 0..started {
            let shared = Arc::clone(&self.shared);
            std::thread::spawn(move || {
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
        let mut waited = false;
        loop {
            if let Some(work) = queue.pending.pop_front() {
                return Some(work);
            }
            if queue.closed || waited {
                queue.running -= 1;
                return None;
            }
            queue.idle += 1;
            let (guard, timeout) = self.wake.wait_timeout(queue, IDLE_TIMEOUT).unwrap();
            queue = guard;
            queue.idle -= 1;
            waited = timeout.timed_out();
        }
    }
}

impl Drop for Pool {
    /// Work not begun is dropped; what runs goes on by itself.
    fn drop(&mut self) {
        let mut queue = self.shared.queue.lock().unwrap();
        queue.closed = true;
        queue.pending.clear();
        drop(queue);
        self.shared.wake.notify_all();
    }
}
