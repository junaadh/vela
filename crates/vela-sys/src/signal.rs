//! Signals a program listens for, as bytes in pipes the reactor waits on (libuv's
//! `uv_signal_t`).

use std::io::{self, PipeReader, PipeWriter, Read};
use std::os::fd::{AsRawFd, IntoRawFd};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};

/// How many signals can be listened for at once, in the whole process.
const SLOTS: usize = 64;

/// What the handler reads: the signal a slot is for (0 for none) and where to write.
struct Slot {
    signal: AtomicI32,
    writer: AtomicI32,
    /// When the oldest signal not yet taken came, by the count of those before it, from 1.
    /// 0 for none.
    first: AtomicU32,
}

static LISTENING: [Slot; SLOTS] =
    [const { Slot { signal: AtomicI32::new(0), writer: AtomicI32::new(-1), first: AtomicU32::new(0) } }; SLOTS];

/// How many times a handler wrote a signal, so the loop can see that one came.
static CAME: AtomicU32 = AtomicU32::new(0);

/// The handler's count of signals written.
pub fn came() -> u32 {
    CAME.load(Ordering::Acquire)
}

/// Notes that a pipe is readable. The reactor calls this before waking the loop: the
/// handler writes the byte and only then counts it, and may be preempted in between.
pub fn note() {
    CAME.fetch_add(1, Ordering::Release);
}

/// The pipes' reading ends. A pipe stays open for the slot's next signal: the handler may
/// be about to write to it on another thread. Held only to start and stop listening.
static PIPES: Mutex<[Option<PipeReader>; SLOTS]> = Mutex::new([const { None }; SLOTS]);

fn pipes() -> MutexGuard<'static, [Option<PipeReader>; SLOTS]> {
    PIPES.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn errno() -> *mut libc::c_int {
    // SAFETY: gives the calling thread's own errno, always valid.
    #[cfg(target_os = "macos")]
    return unsafe { libc::__error() };
    // SAFETY: as above.
    #[cfg(target_os = "linux")]
    return unsafe { libc::__errno_location() };
}

extern "C" fn on_signal(signal: libc::c_int) {
    // SAFETY: errno is this thread's; the code interrupted must not see it change.
    let saved = unsafe { *errno() };
    let order = CAME.load(Ordering::Acquire).wrapping_add(1).max(1);
    for slot in &LISTENING {
        if slot.signal.load(Ordering::Acquire) == signal {
            let _ = slot.first.compare_exchange(0, order, Ordering::AcqRel, Ordering::Relaxed);
            let fd = slot.writer.load(Ordering::Acquire);
            // SAFETY: `write` may be called here, and a slot's pipe is never closed. A
            // full pipe already says that the signal came.
            unsafe { libc::write(fd, [1u8].as_ptr().cast(), 1) };
        }
    }
    CAME.fetch_add(1, Ordering::Release);
    // SAFETY: as above.
    unsafe { *errno() = saved };
}

/// Sets what `signal` does: what it did before.
fn dispose(signal: i32, handler: libc::sighandler_t) -> io::Result<libc::sigaction> {
    // SAFETY: `sigaction` is plain data, and all of it is set below.
    let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
    action.sa_sigaction = handler;
    action.sa_flags = libc::SA_RESTART;
    let mut before = action;
    // SAFETY: both are live, and `handler` is a default, `on_signal` or `on_break`, which
    // only do what a handler may.
    let result = unsafe {
        libc::sigfillset(&raw mut action.sa_mask);
        libc::sigaction(signal, &raw const action, &raw mut before)
    };
    if result == 0 { Ok(before) } else { Err(io::Error::last_os_error()) }
}

/// SIGINT came while a [Break] lived, and nothing took it yet.
static BROKEN: AtomicBool = AtomicBool::new(false);

extern "C" fn on_break(_: libc::c_int) {
    BROKEN.store(true, Ordering::Release);
}

/// While it lives, SIGINT has no effect but to make [Break::came] true: listeners do not
/// hear it (Node's `SigintWatchdog`).
pub struct Break {
    before: libc::sigaction,
}

impl Break {
    pub fn start() -> io::Result<Self> {
        Ok(Self { before: dispose(libc::SIGINT, on_break as *const () as libc::sighandler_t)? })
    }

    pub fn came() -> bool {
        BROKEN.load(Ordering::Acquire)
    }

    /// Whether it came, which it then has not any more.
    pub fn take() -> bool {
        BROKEN.swap(false, Ordering::AcqRel)
    }
}

impl Drop for Break {
    fn drop(&mut self) {
        // SAFETY: `before` is what `sigaction` gave for the same signal.
        unsafe { libc::sigaction(libc::SIGINT, &raw const self.before, std::ptr::null_mut()) };
        if self.before.sa_sigaction != on_break as *const () as libc::sighandler_t {
            BROKEN.store(false, Ordering::Release);
        }
    }
}

/// Gives every signal the effect a program started afresh has, whatever the parent
/// process ignored, as Node does when it starts.
pub fn reset() {
    for signal in 1..32 {
        let handler = match signal {
            libc::SIGKILL | libc::SIGSTOP => continue,
            libc::SIGPIPE | libc::SIGXFSZ => libc::SIG_IGN,
            _ => libc::SIG_DFL,
        };
        let _ = dispose(signal, handler);
    }
}

fn pipe() -> io::Result<(PipeReader, PipeWriter)> {
    let (reader, writer) = io::pipe()?;
    for fd in [reader.as_raw_fd(), writer.as_raw_fd()] {
        // SAFETY: both descriptors are open.
        if unsafe { libc::fcntl(fd, libc::F_SETFL, libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok((reader, writer))
}

/// A signal being listened for. Dropping it stops; the last one gives the signal its
/// default effect back.
pub struct Listener {
    slot: usize,
    fd: i32,
}

impl Listener {
    pub fn start(signal: i32) -> io::Result<Self> {
        let mut pipes = pipes();
        let slot = (0..SLOTS)
            .find(|&slot| LISTENING[slot].signal.load(Ordering::Relaxed) == 0)
            .ok_or_else(|| io::Error::from_raw_os_error(libc::EMFILE))?;
        let mut reader = match pipes[slot].take() {
            Some(reader) => reader,
            None => {
                let (reader, writer) = pipe()?;
                LISTENING[slot].writer.store(writer.into_raw_fd(), Ordering::Release);
                reader
            }
        };
        // What was still being written when the slot was last used.
        let _ = taken(&mut reader);
        LISTENING[slot].first.store(0, Ordering::Release);
        let fd = reader.as_raw_fd();
        pipes[slot] = Some(reader);
        LISTENING[slot].signal.store(signal, Ordering::Release);
        if let Err(error) = dispose(signal, on_signal as *const () as libc::sighandler_t) {
            LISTENING[slot].signal.store(0, Ordering::Release);
            return Err(error);
        }
        Ok(Self { slot, fd })
    }

    /// What to wait on for the next one.
    pub fn fd(&self) -> i32 {
        self.fd
    }

    /// How often the signal came since this was last asked, and its place among the
    /// signals that came.
    pub fn take(&self) -> (usize, u32) {
        let order = LISTENING[self.slot].first.swap(0, Ordering::AcqRel);
        (pipes()[self.slot].as_mut().map_or(0, taken), order)
    }
}

fn taken(reader: &mut PipeReader) -> usize {
    let (mut count, mut bytes) = (0, [0; 64]);
    while let Ok(read @ 1..) = reader.read(&mut bytes) {
        count += read;
    }
    count
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _pipes = pipes();
        let signal = LISTENING[self.slot].signal.swap(0, Ordering::AcqRel);
        if LISTENING.iter().all(|slot| slot.signal.load(Ordering::Relaxed) != signal) {
            let _ = dispose(signal, libc::SIG_DFL);
        }
    }
}
