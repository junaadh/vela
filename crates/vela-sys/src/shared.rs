//! Bytes several processes share, as `SharedArrayBuffer`s of a program and its workers
//! (which are processes), and what `Atomics` does to them.
//!
//! They are a file that each process maps: a page with [Header], then the bytes. The last
//! process to let go of it removes it.

#[cfg(target_vendor = "apple")]
use std::ffi::{c_int, c_void};
use std::fs::{DirBuilder, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::region::Region;

/// Where the bytes start: a multiple of every system's page size.
const START: usize = 1 << 14;
/// How many threads can wait at once.
const SLOTS: usize = 512;

const FREE: u32 = 0;
const WAITING: u32 = 1;
const WOKEN: u32 = 2;

/// A thread that waits.
#[repr(C)]
struct Slot {
    /// [FREE], [WAITING] or [WOKEN]: what the thread sleeps on.
    state: AtomicU32,
    /// Its process.
    pid: AtomicU32,
    /// The byte it waits at.
    offset: AtomicU64,
    /// Its place in the queue.
    ticket: AtomicU64,
}

#[repr(C)]
struct Header {
    /// How many processes have the file mapped, or are being sent it.
    users: AtomicU32,
    /// The process that changes [Header::slots], or 0.
    lock: AtomicU32,
    /// The bytes after the header.
    len: AtomicU64,
    ticket: AtomicU64,
    slots: [Slot; SLOTS],
}

const _: () = assert!(size_of::<Header>() <= START);

/// A thread's place in the queue, from [SharedBytes::enqueue] to [SharedBytes::sleep].
#[derive(Debug)]
pub struct Ticket(usize);

pub struct SharedBytes {
    start: NonNull<u8>,
    len: usize,
    id: u64,
    path: PathBuf,
}

// SAFETY: it owns its mapping; the header is atomics, and the bytes are handed out as a
// [Region], whose contract covers them.
unsafe impl Send for SharedBytes {}
// SAFETY: as above.
unsafe impl Sync for SharedBytes {}

impl SharedBytes {
    /// New shared bytes in `directory` (made if there is none), a copy of `bytes`.
    pub fn new(directory: &Path, bytes: &[u8]) -> io::Result<Arc<Self>> {
        match DirBuilder::new().mode(0o700).create(directory) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
            _ => {}
        }
        loop {
            // JavaScript holds it as a number.
            let id = random()? >> 11;
            let path = directory.join(id.to_string());
            let file = match OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&path) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                file => file?,
            };
            file.set_len((START + bytes.len()) as u64)?;
            let made = Self::map(&file, bytes.len(), id, path)?;
            made.header().users.store(1, SeqCst);
            made.header().len.store(bytes.len() as u64, SeqCst);
            // SAFETY: the mapping has this many bytes after START, and is not shared yet.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), made.start.as_ptr().add(START), bytes.len()) };
            return Ok(Arc::new(made));
        }
    }

    /// The bytes that another process (or this one) sent as `id`.
    pub fn open(directory: &Path, id: u64) -> io::Result<Arc<Self>> {
        let path = directory.join(id.to_string());
        let file = OpenOptions::new().read(true).write(true).open(&path)?;
        let len = usize::try_from(file.metadata()?.len()).ok().and_then(|len| len.checked_sub(START));
        let len = len.ok_or(io::ErrorKind::UnexpectedEof)?;
        // [SharedBytes::send] counted this user.
        Self::map(&file, len, id, path).map(Arc::new)
    }

    fn map(file: &std::fs::File, len: usize, id: u64, path: PathBuf) -> io::Result<Self> {
        let protection = libc::PROT_READ | libc::PROT_WRITE;
        // SAFETY: a new mapping, which replaces none, of a file at least this long.
        let start = unsafe {
            libc::mmap(std::ptr::null_mut(), START + len, protection, libc::MAP_SHARED, file.as_raw_fd(), 0)
        };
        if start == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let start = NonNull::new(start.cast()).ok_or(io::ErrorKind::OutOfMemory)?;
        Ok(Self { start, len, id, path })
    }

    fn header(&self) -> &Header {
        // SAFETY: mapped for as long as `self` lives, page-aligned, and any bytes are
        // atomics, which other processes may change.
        unsafe { self.start.cast().as_ref() }
    }

    /// The bytes, for a `SharedArrayBuffer`.
    pub fn region(self: &Arc<Self>) -> Option<Region> {
        // SAFETY: `self` keeps the mapping. Other threads may write to the bytes at any
        // time, as SharedArrayBuffers allow: only plain numbers are read from them, and
        // each access is made once, so a race gives an old or a new value.
        unsafe { Region::new(self.start.as_ptr().add(START), self.len, self.clone()) }
    }

    /// The number to [SharedBytes::open] it by, once, in the process it is sent to.
    pub fn send(&self) -> u64 {
        self.header().users.fetch_add(1, SeqCst);
        self.id
    }

    /// Runs `f` while no other thread changes the queue.
    fn locked<R>(&self, f: impl FnOnce(&Header) -> R) -> R {
        let header = self.header();
        let own = std::process::id();
        let mut tries = 0u32;
        while let Err(holder) = header.lock.compare_exchange(0, own, SeqCst, SeqCst) {
            tries += 1;
            if tries.is_multiple_of(1000) && holder != own && !alive(holder) {
                // It ended while it held the lock.
                let _ = header.lock.compare_exchange(holder, 0, SeqCst, SeqCst);
            } else if tries > 100 {
                std::thread::sleep(Duration::from_micros(20));
            } else {
                std::hint::spin_loop();
            }
        }
        let result = f(header);
        header.lock.store(0, SeqCst);
        result
    }

    /// Joins the queue at `offset` if `equal` says its value is the one expected.
    /// `Ok(None)` when it is not.
    pub fn enqueue(&self, offset: usize, equal: impl FnOnce() -> bool) -> io::Result<Option<Ticket>> {
        self.locked(|header| {
            if !equal() {
                return Ok(None);
            }
            let free = |slot: &Slot| {
                let state = slot.state.load(SeqCst);
                state == FREE || !alive(slot.pid.load(SeqCst))
            };
            let at = header.slots.iter().position(|slot| slot.state.load(SeqCst) == FREE);
            let at = at.or_else(|| header.slots.iter().position(free));
            let at = at.ok_or_else(|| io::Error::other("too many threads wait"))?;
            let slot = &header.slots[at];
            slot.pid.store(std::process::id(), SeqCst);
            slot.offset.store(offset as u64, SeqCst);
            slot.ticket.store(header.ticket.fetch_add(1, SeqCst), SeqCst);
            slot.state.store(WAITING, SeqCst);
            Ok(Some(Ticket(at)))
        })
    }

    /// Sleeps until [SharedBytes::notify] picks `ticket`, or for `timeout`: whether it was picked.
    pub fn sleep(&self, ticket: Ticket, timeout: Option<Duration>) -> bool {
        let slot = &self.header().slots[ticket.0];
        let end = timeout.and_then(|timeout| Instant::now().checked_add(timeout));
        while slot.state.load(SeqCst) == WAITING {
            let left = end.map(|end| end.saturating_duration_since(Instant::now()));
            if left.is_some_and(|left| left.is_zero()) {
                break;
            }
            // Woken for no reason, or by the end of the time: the loop looks again.
            futex_wait(&slot.state, WAITING, left);
        }
        self.locked(|_| slot.state.swap(FREE, SeqCst) == WOKEN)
    }

    /// Wakes up to `count` of those that wait at `offset`, the first to come first: how many.
    pub fn notify(&self, offset: usize, count: usize) -> usize {
        self.locked(|header| {
            let mut waiting: Vec<&Slot> = Vec::new();
            for slot in &header.slots {
                if slot.state.load(SeqCst) != WAITING || slot.offset.load(SeqCst) != offset as u64 {
                    continue;
                }
                if alive(slot.pid.load(SeqCst)) {
                    waiting.push(slot);
                } else {
                    slot.state.store(FREE, SeqCst);
                }
            }
            waiting.sort_unstable_by_key(|slot| slot.ticket.load(SeqCst));
            waiting.truncate(count);
            for slot in &waiting {
                slot.state.store(WOKEN, SeqCst);
                futex_wake(&slot.state);
            }
            waiting.len()
        })
    }
}

impl Drop for SharedBytes {
    fn drop(&mut self) {
        if self.header().users.fetch_sub(1, SeqCst) == 1 {
            let _ = std::fs::remove_file(&self.path);
        }
        // SAFETY: the mapping is this value's own, and nothing borrows it any more.
        unsafe { libc::munmap(self.start.as_ptr().cast(), START + self.len) };
    }
}

fn alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return false };
    // SAFETY: signal 0 only asks whether the process exists.
    let result = unsafe { libc::kill(pid, 0) };
    result == 0 || io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

fn random() -> io::Result<u64> {
    let mut bytes = [0u8; 8];
    // SAFETY: writes the 8 bytes it is given.
    if unsafe { libc::getentropy(bytes.as_mut_ptr().cast(), bytes.len()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(u64::from_ne_bytes(bytes))
}

/// A path under `parent` that nobody can guess, for the program that starts the workers.
/// What is there is removed when this process exits.
pub fn directory(parent: &Path) -> io::Result<PathBuf> {
    static MADE: OnceLock<PathBuf> = OnceLock::new();
    extern "C" fn remove() {
        if let Some(path) = MADE.get() {
            let _ = std::fs::remove_dir_all(path);
        }
    }
    if let Some(path) = MADE.get() {
        return Ok(path.clone());
    }
    let path = parent.join(format!("vela-shared-{:016x}{:016x}", random()?, random()?));
    if MADE.set(path.clone()).is_ok() {
        // SAFETY: `remove` touches a static that is never dropped.
        unsafe { libc::atexit(remove) };
    }
    Ok(path)
}

#[cfg(target_vendor = "apple")]
mod futex {
    use super::*;

    // In libSystem, for libc++ and Rust's own std: compare and wait, across processes.
    const COMPARE_AND_WAIT_SHARED: u32 = 3;
    const NO_ERRNO: u32 = 0x0100_0000;
    unsafe extern "C" {
        fn __ulock_wait(operation: u32, address: *mut c_void, value: u64, micros: u32) -> c_int;
        fn __ulock_wake(operation: u32, address: *mut c_void, value: u64) -> c_int;
    }

    pub(super) fn futex_wait(word: &AtomicU32, value: u32, timeout: Option<Duration>) {
        // 0 is no end; a long wait is several.
        let micros = timeout.map_or(0, |time| u32::try_from(time.as_micros()).unwrap_or(u32::MAX).max(1));
        // SAFETY: `word` is live for the call.
        unsafe { __ulock_wait(COMPARE_AND_WAIT_SHARED | NO_ERRNO, word.as_ptr().cast(), value.into(), micros) };
    }

    pub(super) fn futex_wake(word: &AtomicU32) {
        // SAFETY: `word` is live for the call.
        unsafe { __ulock_wake(COMPARE_AND_WAIT_SHARED | NO_ERRNO, word.as_ptr().cast(), 0) };
    }
}

#[cfg(not(target_vendor = "apple"))]
mod futex {
    use super::*;

    pub(super) fn futex_wait(word: &AtomicU32, value: u32, timeout: Option<Duration>) {
        let time = timeout.map(|time| libc::timespec {
            tv_sec: time.as_secs().min(i32::MAX as u64) as libc::time_t,
            tv_nsec: time.subsec_nanos() as _,
        });
        let time = time.as_ref().map_or(std::ptr::null(), std::ptr::from_ref);
        // SAFETY: `word` and `time` are live for the call.
        unsafe { libc::syscall(libc::SYS_futex, word.as_ptr(), libc::FUTEX_WAIT, value, time) };
    }

    pub(super) fn futex_wake(word: &AtomicU32) {
        // SAFETY: `word` is live for the call.
        unsafe { libc::syscall(libc::SYS_futex, word.as_ptr(), libc::FUTEX_WAKE, 1) };
    }
}

use futex::{futex_wait, futex_wake};

/// What [update] does to an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Update {
    Add,
    And,
    Exchange,
    Load,
    Or,
    Store,
    Sub,
    Xor,
    /// Puts the second value where the first one is.
    CompareExchange,
}

/// Does `how` to the element that `bytes` (1, 2, 4 or 8, aligned) are, in one step for
/// every thread: the element before. Its bits and the values' are in the low bytes.
/// `None` for other bytes.
pub fn update(bytes: &mut [u8], how: Update, value: u64, other: u64) -> Option<u64> {
    macro_rules! apply {
        ($atomic:ty, $int:ty) => {{
            let start = bytes.as_mut_ptr().cast::<$int>();
            if !start.is_aligned() {
                return None;
            }
            // SAFETY: aligned, as many bytes as the type has, and borrowed for the call.
            let element = unsafe { <$atomic>::from_ptr(start) };
            let (value, other) = (value as $int, other as $int);
            u64::from(match how {
                Update::Add => element.fetch_add(value, SeqCst),
                Update::And => element.fetch_and(value, SeqCst),
                Update::Exchange => element.swap(value, SeqCst),
                Update::Load => element.load(SeqCst),
                Update::Or => element.fetch_or(value, SeqCst),
                Update::Store => {
                    element.store(value, SeqCst);
                    value
                }
                Update::Sub => element.fetch_sub(value, SeqCst),
                Update::Xor => element.fetch_xor(value, SeqCst),
                Update::CompareExchange => {
                    element.compare_exchange(value, other, SeqCst, SeqCst).unwrap_or_else(|now| now)
                }
            })
        }};
    }
    Some(match bytes.len() {
        1 => apply!(AtomicU8, u8),
        2 => apply!(AtomicU16, u16),
        4 => apply!(AtomicU32, u32),
        8 => apply!(AtomicU64, u64),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place() -> PathBuf {
        std::env::temp_dir().join(format!("vela-shared-test-{:x}", random().unwrap()))
    }

    #[test]
    fn two_mappings_show_the_same_bytes() {
        let directory = place();
        let here = SharedBytes::new(&directory, &[1, 2, 3, 4, 5, 6, 7, 8, 9]).unwrap();
        let there = SharedBytes::open(&directory, here.send()).unwrap();
        let (mut a, b) = (here.region().unwrap(), there.region().unwrap());
        assert_eq!(b.bytes(), [1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(update(&mut a.bytes_mut()[..4], Update::Add, 1, 0), Some(0x0403_0201));
        assert_eq!(b.bytes()[0], 2);
        drop((a, b, here));
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        drop(there);
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 0);
        std::fs::remove_dir(&directory).unwrap();
    }

    #[test]
    fn waiters_wake_in_the_order_they_came() {
        let directory = place();
        let bytes = SharedBytes::new(&directory, &[0; 16]).unwrap();
        assert!(bytes.enqueue(0, || false).unwrap().is_none());
        assert_eq!(bytes.notify(0, 1), 0);
        let [first, second, third] = [0, 0, 8].map(|at| bytes.enqueue(at, || true).unwrap().unwrap());
        assert_eq!(bytes.notify(0, 1), 1);
        assert!(!bytes.sleep(second, Some(Duration::from_millis(1))));
        assert!(bytes.sleep(first, None));
        assert_eq!(bytes.notify(0, 9), 0);
        std::thread::scope(|scope| {
            let sleeper = scope.spawn(|| bytes.sleep(third, None));
            assert_eq!(bytes.notify(8, 9), 1);
            assert!(sleeper.join().unwrap());
        });
        drop(bytes);
        std::fs::remove_dir(&directory).unwrap();
    }

    #[test]
    fn updates_give_the_element_before() {
        let mut bytes = 0x00ff_u16.to_ne_bytes();
        for (how, value, before) in [
            (Update::Add, 2, 0xff),
            (Update::Sub, 1, 0x101),
            (Update::And, 0x1f0, 0x100),
            (Update::Or, 3, 0x100),
            (Update::Xor, 1, 0x103),
            (Update::Exchange, 7, 0x102),
            (Update::Load, 0, 7),
            (Update::Store, 9, 9),
        ] {
            assert_eq!(update(&mut bytes, how, value, 0), Some(before), "{how:?}");
        }
        assert_eq!(update(&mut bytes, Update::CompareExchange, 8, 1), Some(9));
        assert_eq!(update(&mut bytes, Update::CompareExchange, 9, 1), Some(9));
        assert_eq!(update(&mut bytes, Update::Load, 0, 0), Some(1));
        assert_eq!(update(&mut [0; 3], Update::Load, 0, 0), None);
    }
}
