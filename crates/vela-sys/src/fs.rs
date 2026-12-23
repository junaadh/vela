//! The file system calls behind Node's `fs` that take a file descriptor, or that `std`
//! does not make (`access`, `statfs`, `utimensat`, `mkdtemp`), made as libuv's
//! `uv_fs_*` make them. A descriptor is a number the program holds, as in libuv: these
//! functions use the number they are given, open or not, and the kernel answers `EBADF`.
//!
//! Errors are `std::io::Error`s carrying the system's errno.

use std::ffi::{CStr, CString, c_int};
use std::io::{self, Read};
use std::os::fd::FromRawFd;

fn path(path: &str) -> io::Result<CString> {
    CString::new(path).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))
}

fn check(result: c_int) -> io::Result<c_int> {
    if result < 0 { Err(io::Error::last_os_error()) } else { Ok(result) }
}

fn check_size(result: libc::ssize_t) -> io::Result<usize> {
    if result < 0 { Err(io::Error::last_os_error()) } else { Ok(result as usize) }
}

/// Retries a call that a signal interrupted, as libuv does for reads and writes.
fn retry<T>(mut call: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        match call() {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => return result,
        }
    }
}

/// `uv_fs_open`: libuv adds `O_CLOEXEC`.
pub fn open(file: &str, flags: i32, mode: u32) -> io::Result<i32> {
    let file = path(file)?;
    // SAFETY: `file` is a NUL-terminated string that outlives the call.
    check(unsafe { libc::open(file.as_ptr(), flags | libc::O_CLOEXEC, mode as libc::c_uint) })
}

pub fn close(fd: i32) -> io::Result<()> {
    // SAFETY: closing a number the program gave; a wrong one is EBADF.
    check(unsafe { libc::close(fd) }).map(drop)
}

/// `uv_fs_read`: at `position`, or at the file's offset when it is negative.
pub fn read(fd: i32, buffer: &mut [u8], position: i64) -> io::Result<usize> {
    retry(|| {
        // SAFETY: `buffer` is valid for writes of its length.
        let result = unsafe {
            if position < 0 {
                libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len())
            } else {
                libc::pread(fd, buffer.as_mut_ptr().cast(), buffer.len(), position as libc::off_t)
            }
        };
        check_size(result)
    })
}

/// What is left to read of `fd`, which stays open. The buffer is made from the file's size.
pub fn read_to_end(fd: i32) -> io::Result<Vec<u8>> {
    if fd < 0 {
        return Err(io::Error::from_raw_os_error(libc::EBADF));
    }
    // SAFETY: `fd` is not negative; a wrong one is EBADF. It is the caller's: never closed here.
    let mut file = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// `uv_fs_write`: at `position`, or at the file's offset when it is negative.
pub fn write(fd: i32, buffer: &[u8], position: i64) -> io::Result<usize> {
    retry(|| {
        // SAFETY: `buffer` is valid for reads of its length.
        let result = unsafe {
            if position < 0 {
                libc::write(fd, buffer.as_ptr().cast(), buffer.len())
            } else {
                libc::pwrite(fd, buffer.as_ptr().cast(), buffer.len(), position as libc::off_t)
            }
        };
        check_size(result)
    })
}

/// `uv_stat_t`, in the order of Node's `statValues`: dev, mode, nlink, uid, gid, rdev,
/// blksize, ino, size, blocks, then seconds and nanoseconds of atime, mtime, ctime and
/// birthtime.
pub type Stat = [f64; 18];

#[cfg(target_os = "macos")]
fn to_stat(s: &libc::stat) -> Stat {
    [
        s.st_dev as f64, s.st_mode as f64, s.st_nlink as f64, s.st_uid as f64, s.st_gid as f64,
        s.st_rdev as f64, s.st_blksize as f64, s.st_ino as f64, s.st_size as f64, s.st_blocks as f64,
        s.st_atime as f64, s.st_atime_nsec as f64, s.st_mtime as f64, s.st_mtime_nsec as f64,
        s.st_ctime as f64, s.st_ctime_nsec as f64, s.st_birthtime as f64, s.st_birthtime_nsec as f64,
    ]
}

/// Without `statx`, libuv gives the change time as the birth time.
#[cfg(not(target_os = "macos"))]
fn to_stat(s: &libc::stat) -> Stat {
    [
        s.st_dev as f64, s.st_mode as f64, s.st_nlink as f64, s.st_uid as f64, s.st_gid as f64,
        s.st_rdev as f64, s.st_blksize as f64, s.st_ino as f64, s.st_size as f64, s.st_blocks as f64,
        s.st_atime as f64, s.st_atime_nsec as f64, s.st_mtime as f64, s.st_mtime_nsec as f64,
        s.st_ctime as f64, s.st_ctime_nsec as f64, s.st_ctime as f64, s.st_ctime_nsec as f64,
    ]
}

pub fn fstat(fd: i32) -> io::Result<Stat> {
    let mut s = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `s` is valid for writes of a `stat`, which fstat fills when it succeeds.
    check(unsafe { libc::fstat(fd, s.as_mut_ptr()) })?;
    // SAFETY: filled, as it succeeded.
    Ok(to_stat(&unsafe { s.assume_init() }))
}

pub fn stat(file: &str) -> io::Result<Stat> {
    let file = path(file)?;
    let mut s = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: as in [fstat]; `file` is NUL-terminated.
    check(unsafe { libc::stat(file.as_ptr(), s.as_mut_ptr()) })?;
    // SAFETY: filled, as it succeeded.
    Ok(to_stat(&unsafe { s.assume_init() }))
}

pub fn lstat(file: &str) -> io::Result<Stat> {
    let file = path(file)?;
    let mut s = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: as in [fstat]; `file` is NUL-terminated.
    check(unsafe { libc::lstat(file.as_ptr(), s.as_mut_ptr()) })?;
    // SAFETY: filled, as it succeeded.
    Ok(to_stat(&unsafe { s.assume_init() }))
}

/// `uv_statfs_t` in the order of Node's `statFsValues`: type, bsize, blocks, bfree,
/// bavail, files, ffree.
/// Node's StatFs fields, in its order: type, bsize, frsize, blocks, bfree, bavail, files, ffree.
pub type StatFs = [f64; 8];

pub fn statfs(file: &str) -> io::Result<StatFs> {
    let file = path(file)?;
    let mut s = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `s` is valid for writes of a `statfs`; `file` is NUL-terminated.
    check(unsafe { libc::statfs(file.as_ptr(), s.as_mut_ptr()) })?;
    // SAFETY: filled, as it succeeded.
    let s = unsafe { s.assume_init() };
    Ok([
        s.f_type as f64, s.f_bsize as f64, frsize(&s), s.f_blocks as f64, s.f_bfree as f64,
        s.f_bavail as f64, s.f_files as f64, s.f_ffree as f64,
    ])
}

/// libuv's `f_frsize`: statfs's own where it has one; macOS's has none, and libuv gives
/// `f_bsize` there.
#[cfg(target_os = "macos")]
fn frsize(s: &libc::statfs) -> f64 {
    s.f_bsize as f64
}

#[cfg(not(target_os = "macos"))]
fn frsize(s: &libc::statfs) -> f64 {
    s.f_frsize as f64
}

pub fn fsync(fd: i32) -> io::Result<()> {
    // SAFETY: no pointers.
    check(unsafe { libc::fsync(fd) }).map(drop)
}

/// libuv's `uv_fs_fdatasync`: `fdatasync` where there is one; macOS has only `fsync`
/// (libuv asks it for F_FULLFSYNC, which flushes the drive's cache too).
pub fn fdatasync(fd: i32) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    // SAFETY: no pointers.
    let result = unsafe { libc::fcntl(fd, libc::F_FULLFSYNC) };
    #[cfg(not(target_os = "macos"))]
    // SAFETY: no pointers.
    let result = unsafe { libc::fdatasync(fd) };
    check(result).map(drop)
}

pub fn ftruncate(fd: i32, length: i64) -> io::Result<()> {
    // SAFETY: no pointers.
    check(unsafe { libc::ftruncate(fd, length as libc::off_t) }).map(drop)
}

pub fn fchmod(fd: i32, mode: u32) -> io::Result<()> {
    // SAFETY: no pointers.
    check(unsafe { libc::fchmod(fd, mode as libc::mode_t) }).map(drop)
}

pub fn fchown(fd: i32, uid: u32, gid: u32) -> io::Result<()> {
    // SAFETY: no pointers.
    check(unsafe { libc::fchown(fd, uid, gid) }).map(drop)
}

pub fn lchown(file: &str, uid: u32, gid: u32) -> io::Result<()> {
    let file = path(file)?;
    // SAFETY: `file` is NUL-terminated.
    check(unsafe { libc::lchown(file.as_ptr(), uid, gid) }).map(drop)
}

pub fn chown(file: &str, uid: u32, gid: u32) -> io::Result<()> {
    let file = path(file)?;
    // SAFETY: `file` is NUL-terminated.
    check(unsafe { libc::chown(file.as_ptr(), uid, gid) }).map(drop)
}

/// Seconds as libuv's `uv__fs_to_timespec` takes them.
fn timespec(seconds: f64) -> libc::timespec {
    let mut sec = seconds.trunc();
    let mut nsec = ((seconds - sec) * 1e9).round();
    if nsec < 0.0 {
        sec -= 1.0;
        nsec += 1e9;
    }
    libc::timespec { tv_sec: sec as libc::time_t, tv_nsec: nsec as _ }
}

pub fn futimes(fd: i32, atime: f64, mtime: f64) -> io::Result<()> {
    let times = [timespec(atime), timespec(mtime)];
    // SAFETY: `times` holds the two timespecs futimens reads.
    check(unsafe { libc::futimens(fd, times.as_ptr()) }).map(drop)
}

/// `utimensat`: of the link itself when `follow` is false (`uv_fs_lutime`).
pub fn utimes(file: &str, atime: f64, mtime: f64, follow: bool) -> io::Result<()> {
    let file = path(file)?;
    let times = [timespec(atime), timespec(mtime)];
    let flags = if follow { 0 } else { libc::AT_SYMLINK_NOFOLLOW };
    // SAFETY: `file` is NUL-terminated; `times` holds two timespecs.
    check(unsafe { libc::utimensat(libc::AT_FDCWD, file.as_ptr(), times.as_ptr(), flags) }).map(drop)
}

pub fn access(file: &str, mode: i32) -> io::Result<()> {
    let file = path(file)?;
    // SAFETY: `file` is NUL-terminated.
    check(unsafe { libc::access(file.as_ptr(), mode) }).map(drop)
}

/// `uv_fs_mkdtemp`: `prefix` followed by six random characters, made a directory.
pub fn mkdtemp(prefix: &str) -> io::Result<String> {
    let mut template = path(&format!("{prefix}XXXXXX"))?.into_bytes_with_nul();
    // SAFETY: `template` is a NUL-terminated, writable buffer that mkdtemp rewrites in place.
    let result = unsafe { libc::mkdtemp(template.as_mut_ptr().cast()) };
    if result.is_null() {
        return Err(io::Error::last_os_error());
    }
    let made = CStr::from_bytes_with_nul(&template).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    Ok(made.to_string_lossy().into_owned())
}

/// Node's `fs.constants` (`DefineSystemConstants`), in Node's order.
pub fn fs_constants() -> Vec<(&'static str, i64)> {
    let mut constants: Vec<(&'static str, i64)> = vec![
        ("UV_FS_SYMLINK_DIR", 1), ("UV_FS_SYMLINK_JUNCTION", 2),
        ("O_RDONLY", libc::O_RDONLY as i64), ("O_WRONLY", libc::O_WRONLY as i64), ("O_RDWR", libc::O_RDWR as i64),
        ("UV_DIRENT_UNKNOWN", 0), ("UV_DIRENT_FILE", 1), ("UV_DIRENT_DIR", 2), ("UV_DIRENT_LINK", 3),
        ("UV_DIRENT_FIFO", 4), ("UV_DIRENT_SOCKET", 5), ("UV_DIRENT_CHAR", 6), ("UV_DIRENT_BLOCK", 7),
        ("S_IFMT", libc::S_IFMT as i64), ("S_IFREG", libc::S_IFREG as i64), ("S_IFDIR", libc::S_IFDIR as i64),
        ("S_IFCHR", libc::S_IFCHR as i64), ("S_IFBLK", libc::S_IFBLK as i64), ("S_IFIFO", libc::S_IFIFO as i64),
        ("S_IFLNK", libc::S_IFLNK as i64), ("S_IFSOCK", libc::S_IFSOCK as i64),
        ("O_CREAT", libc::O_CREAT as i64), ("O_EXCL", libc::O_EXCL as i64), ("UV_FS_O_FILEMAP", 0),
        ("O_NOCTTY", libc::O_NOCTTY as i64), ("O_TRUNC", libc::O_TRUNC as i64), ("O_APPEND", libc::O_APPEND as i64),
        ("O_DIRECTORY", libc::O_DIRECTORY as i64),
    ];
    #[cfg(target_os = "linux")]
    constants.push(("O_NOATIME", libc::O_NOATIME as i64));
    constants.extend([
        ("O_NOFOLLOW", libc::O_NOFOLLOW as i64), ("O_SYNC", libc::O_SYNC as i64), ("O_DSYNC", libc::O_DSYNC as i64),
    ]);
    #[cfg(target_os = "macos")]
    constants.push(("O_SYMLINK", libc::O_SYMLINK as i64));
    #[cfg(target_os = "linux")]
    constants.push(("O_DIRECT", libc::O_DIRECT as i64));
    constants.extend([
        ("O_NONBLOCK", libc::O_NONBLOCK as i64),
        ("S_IRWXU", libc::S_IRWXU as i64), ("S_IRUSR", libc::S_IRUSR as i64), ("S_IWUSR", libc::S_IWUSR as i64),
        ("S_IXUSR", libc::S_IXUSR as i64), ("S_IRWXG", libc::S_IRWXG as i64), ("S_IRGRP", libc::S_IRGRP as i64),
        ("S_IWGRP", libc::S_IWGRP as i64), ("S_IXGRP", libc::S_IXGRP as i64), ("S_IRWXO", libc::S_IRWXO as i64),
        ("S_IROTH", libc::S_IROTH as i64), ("S_IWOTH", libc::S_IWOTH as i64), ("S_IXOTH", libc::S_IXOTH as i64),
        ("F_OK", libc::F_OK as i64), ("R_OK", libc::R_OK as i64), ("W_OK", libc::W_OK as i64), ("X_OK", libc::X_OK as i64),
        ("UV_FS_COPYFILE_EXCL", 1), ("COPYFILE_EXCL", 1), ("UV_FS_COPYFILE_FICLONE", 2), ("COPYFILE_FICLONE", 2),
        ("UV_FS_COPYFILE_FICLONE_FORCE", 4), ("COPYFILE_FICLONE_FORCE", 4),
    ]);
    constants
}

/// Another descriptor of what `fd` is open on, clear of the standard three and closed on exec.
pub fn duplicate(fd: i32) -> io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd;
    // SAFETY: fcntl checks the descriptor and returns a fresh one on success.
    let duplicate = check(unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) })?;
    // SAFETY: the duplicate is live and has no other owner.
    Ok(unsafe { std::os::fd::OwnedFd::from_raw_fd(duplicate) })
}

/// Give only this child the read end of a private pipe. Clearing CLOEXEC in
/// the parent would leak the descriptor into concurrently spawned children.
pub fn child_channel(command: &mut std::process::Command) -> io::Result<std::fs::File> {
    use std::os::fd::{AsRawFd, OwnedFd};
    use std::os::unix::process::CommandExt;

    let (reader, writer) = io::pipe()?;
    // Keep clear of the standard descriptors even if one was closed.
    let input = duplicate(reader.as_raw_fd())?;
    command.env("__VELA_CHANNEL_FD", input.as_raw_fd().to_string());
    // SAFETY: after fork only call async-signal-safe fcntl and read errno.
    unsafe {
        command.pre_exec(move || {
            check(libc::fcntl(input.as_raw_fd(), libc::F_SETFD, 0)).map(|_| ())
        });
    }
    Ok(std::fs::File::from(OwnedFd::from(writer)))
}

/// Restore close-on-exec in the child before it starts children of its own.
pub fn close_on_exec(fd: i32) -> io::Result<()> {
    // SAFETY: fcntl checks the descriptor and takes an integer flags argument.
    check(unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) }).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_round_trips() {
        let dir = mkdtemp(&std::env::temp_dir().join("vela-sys-").display().to_string()).unwrap();
        let file = format!("{dir}/a");
        let fd = open(&file, libc::O_CREAT | libc::O_RDWR, 0o644).unwrap();
        assert_eq!(write(fd, b"hello", -1).unwrap(), 5);
        let mut buffer = [0; 3];
        assert_eq!(read(fd, &mut buffer, 1).unwrap(), 3);
        assert_eq!(&buffer, b"ell");
        assert_eq!(fstat(fd).unwrap()[8], 5.0);
        close(fd).unwrap();
        // Not `fd` again: another test's thread may have been given that number since.
        assert_eq!(close(-1).unwrap_err().raw_os_error(), Some(libc::EBADF));
        assert_eq!(stat(&format!("{dir}/none")).unwrap_err().raw_os_error(), Some(libc::ENOENT));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
