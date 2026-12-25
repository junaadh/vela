//! The writing end of a channel between a program and its `Worker`, on either side. What the system does
//! not take at once a thread writes: the other side reads it whatever this one's JavaScript does, as
//! when it waits in `Atomics.wait`.

use crate::handles::Handles;
use std::cell::RefCell;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use vela_sys::process::{end_writes, send_ready, send_whole};

enum Piece {
    Bytes(Vec<u8>),
    /// Nothing more comes: the other side reads the end.
    End,
}

struct Writer {
    pieces: Sender<Piece>,
    thread: JoinHandle<()>,
}

struct Channel {
    fd: Arc<OwnedFd>,
    /// How many pieces the thread has not written yet.
    left: Arc<AtomicUsize>,
    /// Made with the first piece for it.
    writer: Option<Writer>,
}

thread_local! {
    /// By the number JavaScript holds.
    static CHANNELS: RefCell<Handles<Channel>> = const { RefCell::new(Handles::new()) };
}

impl Channel {
    fn idle(&self) -> bool {
        self.left.load(Ordering::Acquire) == 0
    }

    fn hand(&mut self, piece: Piece) -> io::Result<()> {
        let writer = match &mut self.writer {
            Some(writer) => writer,
            writer => {
                let (pieces, given) = channel();
                let (fd, left) = (self.fd.clone(), self.left.clone());
                let write = move || {
                    let mut open = true;
                    for piece in given {
                        match piece {
                            // What the other side does not read any more is dropped, as a port does.
                            Piece::Bytes(bytes) => open = open && send_whole(fd.as_raw_fd(), &bytes).unwrap_or(false),
                            Piece::End => end_writes(fd.as_raw_fd()),
                        }
                        left.fetch_sub(1, Ordering::Release);
                    }
                };
                let thread = std::thread::Builder::new().name("channel".into()).stack_size(128 << 10).spawn(write)?;
                writer.insert(Writer { pieces, thread })
            }
        };
        self.left.fetch_add(1, Ordering::Relaxed);
        if writer.pieces.send(piece).is_err() {
            self.left.fetch_sub(1, Ordering::Relaxed);
        }
        Ok(())
    }

    fn post(&mut self, bytes: &[u8]) -> io::Result<()> {
        let sent = if self.idle() { send_ready(self.fd.as_raw_fd(), bytes)? } else { 0 };
        if sent == bytes.len() { Ok(()) } else { self.hand(Piece::Bytes(bytes[sent..].to_vec())) }
    }

    fn end(&mut self) -> io::Result<()> {
        if self.idle() {
            end_writes(self.fd.as_raw_fd());
            return Ok(());
        }
        self.hand(Piece::End)
    }
}

/// Keeps a copy of `fd`: the number to write to it by.
pub(crate) fn open(fd: i32) -> io::Result<u32> {
    let fd = vela_sys::fs::duplicate(fd)?;
    // macOS waits in `send` whatever its flags say.
    rustix::io::ioctl_fionbio(&fd, true)?;
    let fd = Arc::new(fd);
    Ok(CHANNELS.with_borrow_mut(|channels| channels.insert(Channel { fd, left: Arc::default(), writer: None })))
}

/// Writes `bytes` after what was written before, without waiting. Not at all when the other side is gone.
pub(crate) fn post(id: u32, bytes: &[u8]) -> io::Result<()> {
    CHANNELS.with_borrow_mut(|channels| channels.get(id).map_or(Ok(()), |channel| channel.post(bytes)))
}

/// Whether the other side is gone.
pub(crate) fn is_gone(id: u32) -> bool {
    CHANNELS.with_borrow_mut(|channels| channels.get(id).is_none_or(|channel| vela_sys::process::is_closed(channel.fd.as_raw_fd())))
}

pub(crate) fn end(id: u32) -> io::Result<()> {
    CHANNELS.with_borrow_mut(|channels| channels.get(id).map_or(Ok(()), Channel::end))
}

pub(crate) fn close(id: u32) {
    CHANNELS.with_borrow_mut(|channels| channels.take(id));
}

/// Waits until all that a worker has written is on its way: before its process ends.
pub fn finish() {
    let mut writers = Vec::new();
    CHANNELS.with_borrow_mut(|channels| channels.for_each_mut(|channel| writers.extend(channel.writer.take())));
    for Writer { pieces, thread } in writers {
        drop(pieces);
        let _ = thread.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::net::UnixStream;

    #[test]
    fn what_the_system_does_not_take_is_written_by_a_thread() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let id = open(ours.as_raw_fd()).unwrap();
        drop(ours);
        let large = vec![7; 3 << 20];
        post(id, b"first").unwrap();
        post(id, &large).unwrap();
        post(id, b"last").unwrap();
        end(id).unwrap();
        let mut read = Vec::new();
        theirs.read_to_end(&mut read).unwrap();
        assert_eq!(read, [b"first", &large[..], b"last"].concat());
        finish();
        close(id);
    }

    #[test]
    fn nothing_waits_for_a_side_that_is_gone() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let id = open(ours.as_raw_fd()).unwrap();
        post(id, &vec![0; 1 << 20]).unwrap();
        drop(theirs);
        finish();
        assert!(post(id, b"more").is_ok());
        close(id);
    }
}
