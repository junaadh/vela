//! Shared bytes where there is no other process or thread to share them with (see
//! `shared.rs`): there never are any.

pub use crate::atomics::{Update, update};
use crate::region::Region;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum Ticket {}

pub enum SharedBytes {}

impl SharedBytes {
    pub fn new(_directory: &Path, _bytes: &[u8]) -> io::Result<Arc<Self>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn open(_directory: &Path, _id: u64) -> io::Result<Arc<Self>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn region(self: &Arc<Self>) -> Option<Region> {
        match **self {}
    }

    pub fn send(&self) -> u64 {
        match *self {}
    }

    pub fn enqueue(&self, _offset: usize, _equal: impl FnOnce() -> bool) -> io::Result<Option<Ticket>> {
        match *self {}
    }

    pub fn sleep(&self, _ticket: Ticket, _timeout: Option<Duration>) -> bool {
        match *self {}
    }

    pub fn doze(&self, _ticket: &Ticket, _end: Option<Instant>) -> bool {
        match *self {}
    }

    pub fn leave(&self, _ticket: Ticket) -> bool {
        match *self {}
    }

    pub fn notify(&self, _offset: usize, _count: usize) -> usize {
        match *self {}
    }
}
