//! What the system knows of a process, and memory two processes share.

use std::ffi::{CStr, CString, c_char, c_int};
use std::fs::OpenOptions;
use std::io;
use std::ops::Deref;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::ptr::NonNull;
use std::sync::atomic::AtomicU64;

/// A process's CPU time in microseconds and its resident memory in bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Usage {
    pub user: f64,
    pub system: f64,
    pub resident: u64,
}

/// [Usage] of process `pid`: this one, or a child.
#[cfg(target_os = "macos")]
#[allow(deprecated)] // `mach_timebase_info`: libc wants another crate used for it.
pub fn usage(pid: i32) -> io::Result<Usage> {
    // SAFETY: all zeros is a valid value of both, and each call fills the one it is given.
    let (info, base) = unsafe {
        let mut info: libc::rusage_info_v0 = std::mem::zeroed();
        if libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V0, (&raw mut info).cast()) != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut base: libc::mach_timebase_info = std::mem::zeroed();
        libc::mach_timebase_info(&raw mut base);
        (info, base)
    };
    // In ticks of the system's clock, which is not in nanoseconds on Apple silicon.
    let micros = |ticks: u64| ticks as f64 * f64::from(base.numer) / f64::from(base.denom.max(1)) / 1e3;
    Ok(Usage {
        user: micros(info.ri_user_time).floor(),
        system: micros(info.ri_system_time).floor(),
        resident: info.ri_resident_size,
    })
}

/// [Usage] of process `pid`: this one, or a child.
#[cfg(not(target_os = "macos"))]
pub fn usage(pid: i32) -> io::Result<Usage> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
    // The name, in parentheses, may hold anything. After it come fields 3 and up.
    let fields: Vec<&str> = stat.rsplit_once(')').map_or("", |(_, rest)| rest).split_ascii_whitespace().collect();
    let field = |number: usize| fields.get(number - 3).and_then(|text| text.parse::<u64>().ok()).unwrap_or(0);
    // SAFETY: sysconf only reads configuration values.
    let (ticks, page) = unsafe { (libc::sysconf(libc::_SC_CLK_TCK).max(1), libc::sysconf(libc::_SC_PAGESIZE).max(0)) };
    let micros = |count: u64| count as f64 * 1e6 / ticks as f64;
    Ok(Usage { user: micros(field(14)), system: micros(field(15)), resident: field(24) * page as u64 })
}

/// Nanoseconds on a clock that every process reads alike and that never goes back.
pub fn now() -> u64 {
    #[cfg(target_os = "macos")]
    const CLOCK: libc::clockid_t = libc::CLOCK_UPTIME_RAW;
    #[cfg(not(target_os = "macos"))]
    const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC;
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `time` is live, and the clock exists.
    unsafe { libc::clock_gettime(CLOCK, &raw mut time) };
    time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64
}

/// Writes all of `bytes` to socket `fd`, waiting while it is full: false when its other end closed.
pub fn send_whole(fd: i32, mut bytes: &[u8]) -> io::Result<bool> {
    while !bytes.is_empty() {
        // SAFETY: the call reads no more than `bytes` has.
        let sent = unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) };
        if sent >= 0 {
            bytes = &bytes[sent as usize..];
            continue;
        }
        let error = io::Error::last_os_error();
        match error.kind() {
            io::ErrorKind::Interrupted => {}
            io::ErrorKind::WouldBlock => {
                let mut ready = libc::pollfd { fd, events: libc::POLLOUT, revents: 0 };
                // SAFETY: one descriptor, which lives through the call.
                unsafe { libc::poll(&raw mut ready, 1, -1) };
            }
            io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset => return Ok(false),
            _ => return Err(error),
        }
    }
    Ok(true)
}

/// Fills `bytes` from `fd`, waiting for them.
pub fn receive_whole(fd: i32, bytes: &mut [u8]) -> io::Result<()> {
    let mut filled = 0;
    while filled < bytes.len() {
        let rest = &mut bytes[filled..];
        // SAFETY: the call writes no more than `rest` has.
        let count = unsafe { libc::read(fd, rest.as_mut_ptr().cast(), rest.len()) };
        match count {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            1.. => filled += count as usize,
            _ => {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
        }
    }
    Ok(())
}

/// Writes what socket `fd` takes of `bytes` at once: how much that is. All of them when its other end closed.
pub fn send_ready(fd: i32, bytes: &[u8]) -> io::Result<usize> {
    let mut sent = 0;
    while sent < bytes.len() {
        let rest = &bytes[sent..];
        // SAFETY: the call reads no more than `rest` has.
        let took = unsafe { libc::send(fd, rest.as_ptr().cast(), rest.len(), libc::MSG_DONTWAIT) };
        if took >= 0 {
            sent += took as usize;
            continue;
        }
        let error = io::Error::last_os_error();
        match (error.kind(), error.raw_os_error()) {
            (io::ErrorKind::Interrupted, _) => {}
            // macOS says the latter of a full Unix socket.
            (io::ErrorKind::WouldBlock, _) | (_, Some(libc::ENOBUFS)) => return Ok(sent),
            (io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset | io::ErrorKind::NotConnected, _) => return Ok(bytes.len()),
            _ => return Err(error),
        }
    }
    Ok(sent)
}

/// The other end of socket `fd` reads the end after what was written.
pub fn end_writes(fd: i32) {
    // SAFETY: a call without memory. It fails for a socket whose other end is gone, which has read it.
    unsafe { libc::shutdown(fd, libc::SHUT_WR) };
}

/// Whether the other end of `fd` is closed.
pub fn is_closed(fd: i32) -> bool {
    let mut ready = libc::pollfd { fd, events: 0, revents: 0 };
    // SAFETY: one descriptor, which lives through the call.
    unsafe { libc::poll(&raw mut ready, 1, 0) == 1 && ready.revents & (libc::POLLHUP | libc::POLLNVAL) != 0 }
}

/// Reads into `bytes` what `fd` has, waiting `ms` for it (-1: as long as it takes): how much that is.
pub fn receive_ready(fd: i32, bytes: &mut [u8], ms: i32) -> usize {
    let mut ready = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    // SAFETY: one descriptor, which lives through the call, and a read of no more than `bytes` takes.
    let count = unsafe {
        if libc::poll(&raw mut ready, 1, ms) != 1 || ready.revents & (libc::POLLIN | libc::POLLHUP) == 0 {
            return 0;
        }
        libc::read(fd, bytes.as_mut_ptr().cast(), bytes.len())
    };
    usize::try_from(count).unwrap_or(0)
}

/// Sets or, with no `value`, removes a variable of this process, for what of its own reads it with
/// `getenv`: an addon, a library it loads. As libuv's `uv_os_setenv`, which Node's `process.env`
/// is made of.
pub fn set_variable(name: &str, value: Option<&str>) {
    if name.is_empty() || name.contains(['=', '\0']) || value.is_some_and(|value| value.contains('\0')) {
        return;
    }
    // SAFETY: `std` holds its lock for this, and for every read of its own. What reads the
    // environment without it is in the hazard Node puts it in; the C library keeps the old text.
    unsafe {
        match value {
            Some(value) => std::env::set_var(name, value),
            None => std::env::remove_var(name),
        }
    }
}

/// Makes `variables` the environment of this process, for what reads it later. Other processes go
/// on seeing the one it started with. Only for a process that has one thread: else it fails.
pub fn replace_environment<'a>(variables: impl Iterator<Item = (&'a str, &'a str)>) -> io::Result<()> {
    if !has_one_thread() {
        return Err(io::Error::other("the environment is read by other threads"));
    }
    let valid = |name: &str, value: &str| !name.is_empty() && !name.contains(['=', '\0']) && !value.contains('\0');
    // SAFETY: no other thread reads or changes the environment, as there is none; the names and
    // values are ones these take.
    unsafe {
        for (name, _) in std::env::vars_os() {
            std::env::remove_var(name);
        }
        for (name, value) in variables.filter(|(name, value)| valid(name, value)) {
            std::env::set_var(name, value);
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn has_one_thread() -> bool {
    unsafe extern "C" {
        /// Whether the process ever made a thread.
        safe fn pthread_is_threaded_np() -> c_int;
    }
    pthread_is_threaded_np() == 0
}

#[cfg(not(target_os = "macos"))]
fn has_one_thread() -> bool {
    std::fs::read_dir("/proc/self/task").is_ok_and(|threads| threads.count() == 1)
}

/// Ends this process, whatever it is doing, once process `pid`, which started it, has exited or was
/// killed; on macOS also once that has become another program (`execve`). A thread waits for it.
/// `files` are the parent's, which it could not remove.
pub fn end_with(pid: i32, files: Vec<String>) -> io::Result<()> {
    let parent = match watch_end(pid) {
        // It is exiting: it cannot be watched any more, though it still counts as the parent.
        Err(error) if error.raw_os_error() == Some(libc::ESRCH) => end(&files),
        watched => watched?,
    };
    // It may have gone before, and another process have its id.
    if std::os::unix::process::parent_id() != pid as u32 {
        end(&files);
    }
    let wait = move || {
        if wait_for_end(&parent) {
            end(&files);
        }
    };
    std::thread::Builder::new().name("parent-watch".into()).stack_size(64 * 1024).spawn(wait)?;
    Ok(())
}

fn end(files: &[String]) -> ! {
    for file in files {
        // One of them may be the directory of what the program's threads share.
        if std::fs::remove_file(file).is_err() {
            crate::shared::remove_directory(file.as_ref());
        }
    }
    exit_now(1)
}

/// Without what a program does as it exits: its other threads still run.
pub fn exit_now(code: i32) -> ! {
    // SAFETY: ends the process, and runs nothing of it.
    unsafe { libc::_exit(code) }
}

/// What [wait_for_end] reads: a queue told of the end of `pid`. `ESRCH` once that exits.
#[cfg(target_os = "macos")]
fn watch_end(pid: i32) -> io::Result<OwnedFd> {
    // SAFETY: a new descriptor, which nothing else owns.
    let queue = unsafe {
        let fd = libc::kqueue();
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        OwnedFd::from_raw_fd(fd)
    };
    let ends = libc::kevent {
        ident: pid as usize,
        filter: libc::EVFILT_PROC,
        flags: libc::EV_ADD,
        fflags: libc::NOTE_EXIT | libc::NOTE_EXEC,
        data: 0,
        udata: std::ptr::null_mut(),
    };
    // SAFETY: one change, and no events are asked for.
    let failed = unsafe { libc::kevent(queue.as_raw_fd(), &raw const ends, 1, std::ptr::null_mut(), 0, std::ptr::null()) } != 0;
    if failed { Err(io::Error::last_os_error()) } else { Ok(queue) }
}

/// Whether what `watched` tells of has ended; false when that cannot be known.
#[cfg(target_os = "macos")]
fn wait_for_end(watched: &OwnedFd) -> bool {
    loop {
        // SAFETY: all zeros is a valid value, and the call fills the one it is given.
        let count = unsafe {
            let mut event: libc::kevent = std::mem::zeroed();
            libc::kevent(watched.as_raw_fd(), std::ptr::null(), 0, &raw mut event, 1, std::ptr::null())
        };
        if count >= 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return count > 0;
        }
    }
}

/// What [wait_for_end] reads: a descriptor of `pid`.
#[cfg(not(target_os = "macos"))]
fn watch_end(pid: i32) -> io::Result<OwnedFd> {
    // SAFETY: a new descriptor, closed on `exec`, which nothing else owns.
    unsafe {
        let fd = libc::syscall(libc::SYS_pidfd_open, pid, 0) as c_int;
        if fd < 0 { Err(io::Error::last_os_error()) } else { Ok(OwnedFd::from_raw_fd(fd)) }
    }
}

/// Whether what `watched` tells of has ended; false when that cannot be known.
#[cfg(not(target_os = "macos"))]
fn wait_for_end(watched: &OwnedFd) -> bool {
    loop {
        let mut ready = libc::pollfd { fd: watched.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one descriptor, which lives through the call.
        let count = unsafe { libc::poll(&raw mut ready, 1, -1) };
        if count >= 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return count > 0;
        }
    }
}

const WORDS: usize = 5;

/// A few numbers in a file that several processes map: all see what one stores.
pub struct Shared {
    words: NonNull<[AtomicU64; WORDS]>,
}

impl Shared {
    /// A new file at `path`, with zeros, that only this user can open.
    pub fn create(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(path)?;
        file.set_len(size_of::<[AtomicU64; WORDS]>() as u64)?;
        Self::map(&file)
    }

    /// The file another process created.
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        if file.metadata()?.len() < size_of::<[AtomicU64; WORDS]>() as u64 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Self::map(&file)
    }

    fn map(file: &std::fs::File) -> io::Result<Self> {
        // SAFETY: a new mapping, which replaces none, of a file at least this long.
        let start = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size_of::<[AtomicU64; WORDS]>(),
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if start == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { words: NonNull::new(start.cast()).ok_or(io::ErrorKind::OutOfMemory)? })
    }
}

impl Deref for Shared {
    type Target = [AtomicU64; WORDS];

    fn deref(&self) -> &Self::Target {
        // SAFETY: mapped for as long as `self` lives, page-aligned, and any bytes are
        // atomics, which other processes may change.
        unsafe { self.words.as_ref() }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: the mapping is this value's own, and nothing borrows it any more.
        unsafe { libc::munmap(self.words.as_ptr().cast(), size_of::<[AtomicU64; WORDS]>()) };
    }
}

/// The id a system database has for `name`, read with `find`, which fills the buffer it is given
/// and says its status (`ERANGE` for one too small).
fn named(name: &str, find: impl Fn(&CStr, &mut [c_char]) -> (c_int, Option<u32>)) -> Option<u32> {
    let name = CString::new(name).ok()?;
    let mut buffer = vec![0 as c_char; 4096];
    loop {
        let (status, id) = find(&name, &mut buffer);
        if status != libc::ERANGE {
            return id;
        }
        let larger = buffer.len() * 2;
        buffer.resize(larger, 0);
    }
}

/// The id of the user called `name`.
pub fn user_id(name: &str) -> Option<u32> {
    named(name, |name, buffer| {
        // SAFETY: the entry is plain data, filled by the call, whose strings go into `buffer`.
        unsafe {
            let mut entry: libc::passwd = std::mem::zeroed();
            let mut found = std::ptr::null_mut();
            let status = libc::getpwnam_r(name.as_ptr(), &raw mut entry, buffer.as_mut_ptr(), buffer.len(), &raw mut found);
            (status, (!found.is_null()).then_some(entry.pw_uid))
        }
    })
}

/// The id of the group called `name`.
pub fn group_id(name: &str) -> Option<u32> {
    named(name, |name, buffer| {
        // SAFETY: as in [user_id].
        unsafe {
            let mut entry: libc::group = std::mem::zeroed();
            let mut found = std::ptr::null_mut();
            let status = libc::getgrnam_r(name.as_ptr(), &raw mut entry, buffer.as_mut_ptr(), buffer.len(), &raw mut found);
            (status, (!found.is_null()).then_some(entry.gr_gid))
        }
    })
}

/// Which of the process's ids to set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Credential {
    User,
    EffectiveUser,
    Group,
    EffectiveGroup,
}

fn succeeded(status: c_int) -> io::Result<()> {
    if status == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// `setuid` and its kin.
pub fn set_credential(which: Credential, id: u32) -> io::Result<()> {
    // SAFETY: these take a number and change no memory of the process.
    succeeded(unsafe {
        match which {
            Credential::User => libc::setuid(id),
            Credential::EffectiveUser => libc::seteuid(id),
            Credential::Group => libc::setgid(id),
            Credential::EffectiveGroup => libc::setegid(id),
        }
    })
}

/// `setgroups`.
pub fn set_groups(groups: &[u32]) -> io::Result<()> {
    // SAFETY: the call reads as many ids as it is told there are.
    succeeded(unsafe { libc::setgroups(groups.len() as _, groups.as_ptr()) })
}

/// `initgroups`: the groups of the user called `user`, and `group`.
pub fn init_groups(user: &str, group: u32) -> io::Result<()> {
    let user = CString::new(user)?;
    // SAFETY: `user` ends with a NUL and lives through the call.
    succeeded(unsafe { libc::initgroups(user.as_ptr(), group as _) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn this_process_has_used_memory_and_time() {
        let before = usage(std::process::id() as i32).unwrap();
        assert!(before.resident > 100_000, "{before:?}");
        // As `getrusage` counts it: the units are right.
        let [user, system, ..] = crate::resource_usage();
        let after = usage(std::process::id() as i32).unwrap();
        assert!(before.user + before.system <= user + system + 1e3, "{before:?} {user} {system}");
        assert!(after.user + after.system + 1e3 >= user + system, "{after:?} {user} {system}");
    }

    #[test]
    fn two_mappings_of_a_file_are_the_same_memory() {
        let path = std::env::temp_dir().join(format!("vela-shared-{}-{}", std::process::id(), now()));
        let here = Shared::create(&path).unwrap();
        let there = Shared::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        here[1].store(7, Ordering::Release);
        assert_eq!(there[1].load(Ordering::Acquire), 7);
    }
}
