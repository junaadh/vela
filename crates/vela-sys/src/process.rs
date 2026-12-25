//! What the system knows of a process, and memory two processes share.

use std::ffi::{CStr, CString, c_char, c_int};
use std::fs::OpenOptions;
use std::io;
use std::ops::Deref;
use std::os::fd::AsRawFd;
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

const WORDS: usize = 2;

/// Two numbers in a file that several processes map: all see what one stores.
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
