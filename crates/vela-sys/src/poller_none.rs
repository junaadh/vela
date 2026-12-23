//! WebAssembly has one thread, no sockets, and a host that does the waiting: nothing sleeps.

use std::time::Duration;

/// Would end the loop's sleep.
#[derive(Clone)]
pub struct Waker;

impl Waker {
    pub fn current() -> Waker {
        Waker
    }

    /// There is no other thread.
    pub fn is_current(&self) -> bool {
        true
    }

    pub fn wake(&self) {}
}

pub fn sleep(_most: Option<Duration>) {}
