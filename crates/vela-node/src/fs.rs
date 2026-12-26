//! Node's `internalBinding('fs')` as host functions (`vela:node/fs`), made as libuv makes
//! its `uv_fs_*` calls (`vela_sys::fs` and `std`).
//!
//! Each call is registered twice. `name` runs at once and, when the system call fails,
//! returns `undefined` with `ctx` filled in as Node's `CollectUVExceptionInfo` fills it;
//! `nameAsync` runs on the worker pool, as libuv's threadpool runs it, and its promise
//! settles with `[0, value]` or `[errno]` (libuv's negative number). The port
//! (`vela:node/fs_binding`) makes Node's errors of these, and Node's binding shape:
//! `FSReqCallback`, `kUsePromises`, `statValues`.
//!
//! Calls that read into or write from a program's buffer use it in place when they run at
//! once. On the pool they cannot reach the VM's memory: `readAsync` gives the bytes it
//! read, for the port to copy, and `writeAsync` is given a copy.

use crate::handles::Handles;
use crate::permission::{Scope, check, check_copy, check_move, check_off, check_open, check_temporary, keeping};
use crate::{checked, uv_error};
use std::cell::RefCell;
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt};
use vela_host::{Registry, Resolver, Typed, TypedArray};
use vela_vm::{Cx, Object, Throw};
use vela_sys::fs as sys;

/// What an async call settles with: `[0, value]`, or `[errno]`.
type Outcome<T> = (f64, Option<T>);

fn outcome<T>(result: io::Result<T>) -> Outcome<T> {
    match result {
        Ok(value) => (0.0, Some(value)),
        Err(error) => (f64::from(uv_error(error.raw_os_error().unwrap_or(crate::EINVAL)).0), None),
    }
}

/// libuv's `UV_DIRENT_*` for a directory entry's type.
fn dirent_type(kind: std::fs::FileType) -> f64 {
    if kind.is_file() {
        1.0
    } else if kind.is_dir() {
        2.0
    } else if kind.is_symlink() {
        3.0
    } else if kind.is_fifo() {
        4.0
    } else if kind.is_socket() {
        5.0
    } else if kind.is_char_device() {
        6.0
    } else if kind.is_block_device() {
        7.0
    } else {
        0.0
    }
}

/// `uv_fs_scandir`: the names (without `.` and `..`), sorted by their bytes, and their
/// `UV_DIRENT_*` types.
fn readdir(path: &str) -> io::Result<(Vec<String>, Vec<f64>)> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        entries.push((entry.file_name(), entry.file_type().map_or(0.0, dirent_type)));
    }
    entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(entries.into_iter().map(|(name, kind)| (name.to_string_lossy().into_owned(), kind)).unzip())
}

thread_local! {
    /// The folders `opendir` holds open.
    static DIRS: RefCell<Handles<std::fs::ReadDir>> = const { RefCell::new(Handles::new()) };
}

fn open_dir(path: &str) -> io::Result<f64> {
    let dir = std::fs::read_dir(path)?;
    Ok(f64::from(DIRS.with_borrow_mut(|dirs| dirs.insert(dir))))
}

/// `uv_fs_readdir`: the next `count` entries at most, in the system's order.
fn read_dir_batch(id: f64, count: f64) -> io::Result<(Vec<String>, Vec<f64>)> {
    DIRS.with_borrow_mut(|dirs| {
        let Some(dir) = dirs.get(id as u32) else { return Err(io::Error::from_raw_os_error(libc::EBADF)) };
        let (mut names, mut types) = (Vec::new(), Vec::new());
        while names.len() < count as usize {
            let Some(entry) = dir.next() else { break };
            let entry = entry?;
            names.push(entry.file_name().to_string_lossy().into_owned());
            types.push(entry.file_type().map_or(0.0, dirent_type));
        }
        Ok((names, types))
    })
}

fn close_dir(id: f64) -> io::Result<()> {
    match DIRS.with_borrow_mut(|dirs| dirs.remove(id as u32)) {
        Some(_) => Ok(()),
        None => Err(io::Error::from_raw_os_error(libc::EBADF)),
    }
}

/// The calls on open folders. Their handles are this thread's, so an async one is done at once
/// and its outcome comes back by way of the worker pool, as the others' do.
macro_rules! dir_call {
    ($module:ident, $name:literal, $syscall:literal, |$($arg:ident: $ty:ty),*| -> $ret:ty $body:block) => {
        dir_call!($module, $name, $syscall, |$($arg: $ty),*| -> $ret $body, |_cx| Ok(()))
    };
    ($module:ident, $name:literal, $syscall:literal, |$($arg:ident: $ty:ty),*| -> $ret:ty $body:block, |$cx:ident| $check:expr) => {
        $module
            .function($name, |cx: &mut Cx, $($arg: $ty,)* ctx: Object| -> Result<Option<$ret>, Throw> {
                let ctx = keeping(cx, ctx, |$cx| {
                    let ($($arg,)*) = ($(&$arg,)*);
                    let _ = ($($arg,)*);
                    $check
                })?;
                let result: io::Result<$ret> = $body;
                checked(cx, ctx, result, $syscall)
            })?
            .async_function(concat!($name, "Async"), (
                |$cx: &mut Cx, $($arg: &$ty),*| -> Result<(), Throw> {
                    let _ = ($($arg,)*);
                    $check
                },
                |$($arg: $ty,)* resolver: Resolver<Outcome<$ret>>| {
                    let result: io::Result<$ret> = $body;
                    resolver.spawn_work(move || Ok::<_, String>(outcome(result)))
                },
            ))?
    };
}

/// `uv_fs_mkdir`, or Node's `MKDirpSync` when `recursive`: then the first directory it
/// made (none when all were there).
pub(crate) fn mkdir(path: &str, mode: u32, recursive: bool) -> io::Result<Option<String>> {
    if !recursive {
        return std::fs::DirBuilder::new().mode(mode).create(path).map(|()| None);
    }
    let mut missing = Vec::new();
    let mut at = std::path::Path::new(path);
    loop {
        match std::fs::metadata(at) {
            Ok(meta) if meta.is_dir() => break,
            // Node: a file where a directory should be is EEXIST, or ENOTDIR above the leaf.
            Ok(_) => {
                // EEXIST and ENOTDIR are the same numbers on Linux and macOS.
                return Err(io::Error::from_raw_os_error(if missing.is_empty() { 17 } else { 20 }));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                missing.push(at);
                match at.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() => at = parent,
                    _ => break,
                }
            }
            Err(error) => return Err(error),
        }
    }
    let first = missing.last().map(|dir| dir.display().to_string());
    for dir in missing.iter().rev() {
        match std::fs::DirBuilder::new().mode(mode).create(dir) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && std::fs::metadata(dir).is_ok_and(|m| m.is_dir()) => {}
            // Node says what `stat` does about any other: on macOS that `/x` is not there, not
            // that nothing can be made in `/`.
            Err(error) if matches!(error.raw_os_error(), Some(libc::EACCES | libc::ENOSPC | libc::ENOTDIR | libc::EPERM)) => return Err(error),
            Err(error) => return Err(std::fs::metadata(dir).err().unwrap_or(error)),
        }
    }
    Ok(first)
}

/// `uv_fs_copyfile`: `COPYFILE_EXCL` (1) refuses an existing destination. Cloning
/// (`FICLONE`, `FICLONE_FORCE`) is what `std::fs::copy` does where the system can.
pub(crate) fn copy_file(src: &str, dest: &str, mode: i32) -> io::Result<()> {
    // libuv has no `COPYFILE_FICLONE_FORCE` on Apple's systems.
    if cfg!(target_vendor = "apple") && mode & 4 != 0 {
        return Err(io::Error::from_raw_os_error(libc::ENOSYS));
    }
    if mode & 1 != 0 && std::fs::symlink_metadata(dest).is_ok() {
        // The source is opened first.
        std::fs::metadata(src)?;
        return Err(io::Error::from_raw_os_error(17));
    }
    std::fs::copy(src, dest).map(drop)
}

/// `uv_fs_symlink`: the type flags only matter on Windows.
fn symlink(target: &str, path: &str) -> io::Result<()> {
    std::os::unix::fs::symlink(target, path)
}

fn chmod(path: &str, mode: u32) -> io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

/// `bytes` as text, as Node's `ReadFileUtf8` gives it: what is not UTF-8 becomes U+FFFD.
fn utf8(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

fn write_all(fd: i32, mut bytes: &[u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        let written = sys::write(fd, bytes, -1)?;
        bytes = &bytes[written..];
    }
    Ok(())
}

/// Node's `ReadFileUtf8` of a path: opened with `flags`, read whole, closed.
fn read_file(path: &str, flags: i32) -> io::Result<Vec<u8>> {
    let fd = sys::open(path, flags, 0o666)?;
    let bytes = sys::read_to_end(fd);
    let closed = sys::close(fd);
    let bytes = bytes?;
    closed.map(|()| bytes)
}

/// The call a `readFileJob` failed in, by the number the port knows it by.
#[derive(Clone, Copy)]
enum Step {
    Open,
    Fstat,
    Read,
    Close,
}

/// What a `readFileJob` found.
enum FileRead {
    Whole(Vec<u8>),
    /// Larger than it was to read: open still, and its size.
    Larger(i32, f64),
}

/// The first buffer for a file whose size is unknown (Node's kUnknownSizeChunk).
const UNKNOWN_SIZE_CHUNK: usize = 64 * 1024;

/// Node's `ReadFileJob`, on one thread in one go: open, fstat, then what a regular file's size
/// says (to its end when that is 0, or it is no regular file), and close.
fn read_file_job(path: &str, flags: i32, limit: f64) -> Result<FileRead, (Step, io::Error)> {
    let fd = sys::open(path, flags, 0o666).map_err(|error| (Step::Open, error))?;
    let quit = |step, error| {
        // Nobody asks how this went (Node's CloseQuietly).
        let _ = sys::close(fd);
        (step, error)
    };
    let stat = sys::fstat(fd).map_err(|error| quit(Step::Fstat, error))?;
    let regular = stat[1] as u32 & u32::from(libc::S_IFMT) == u32::from(libc::S_IFREG);
    let size = if regular { stat[8] } else { 0.0 };
    if size > limit {
        return Ok(FileRead::Larger(fd, size));
    }
    let known = size > 0.0;
    let mut bytes = vec![0; if known { size as usize } else { UNKNOWN_SIZE_CHUNK }];
    let mut length = 0;
    loop {
        if length == bytes.len() {
            if known {
                break;
            }
            bytes.resize(2 * length, 0);
        }
        match sys::read(fd, &mut bytes[length..], -1) {
            Ok(0) => break,
            Ok(read) => length += read,
            Err(error) => return Err(quit(Step::Read, error)),
        }
    }
    bytes.truncate(length);
    sys::close(fd).map_err(|error| (Step::Close, error))?;
    Ok(FileRead::Whole(bytes))
}

fn write_file(path: &str, data: &[u8], flags: i32, mode: u32) -> io::Result<()> {
    let fd = sys::open(path, flags, mode)?;
    let written = write_all(fd, data);
    let closed = sys::close(fd);
    written.and(closed)
}

/// Node's `InternalModuleStat`: 0 for a file, 1 for a directory, else a negative errno.
fn internal_module_stat(path: &str) -> f64 {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_dir() => 1.0,
        Ok(_) => 0.0,
        Err(error) => f64::from(uv_error(error.raw_os_error().unwrap_or(2)).0),
    }
}

/// Node's `RmSync`: what it decided before trying (gone, or a directory without
/// `recursive`), else the errno `std::filesystem` ended with (0 when it worked).
/// `std::filesystem::remove_all` as Node's build of it fails: on macOS libc++ removes all it
/// can, and the error is that of removing `path` itself (ENOTEMPTY when something stayed).
fn remove_all(path: &std::path::Path) -> io::Result<()> {
    let result = std::fs::remove_dir_all(path);
    if !cfg!(target_os = "macos") || result.is_ok() {
        return result;
    }
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            // What stays is told by the error of the folder that holds it.
            let _ = if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                remove_all(&entry.path())
            } else {
                std::fs::remove_file(entry.path())
            };
        }
    }
    std::fs::remove_dir(path)
}

fn rm(path: &str, mut retries: i32, recursive: bool, delay: i32) -> Result<(), RmError> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(RmError::Errno(13)),
    };
    if meta.is_dir() && !recursive {
        return Err(RmError::IsDir);
    }
    let mut attempt = 1;
    let mut last;
    loop {
        let result = if meta.is_dir() {
            remove_all(std::path::Path::new(path))
        } else {
            std::fs::remove_file(path)
        };
        match result {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => last = error.raw_os_error().unwrap_or(0),
        }
        // EBUSY, EMFILE, ENFILE, ENOTEMPTY, EPERM: tried again.
        let retryable = matches!(last, 16 | 24 | 23 | 1) || last == if cfg!(target_os = "macos") { 66 } else { 39 };
        if !retryable || retries <= 0 {
            break;
        }
        if delay > 0 {
            std::thread::sleep(std::time::Duration::from_secs((attempt * delay / 1000) as u64));
        }
        retries -= 1;
        attempt += 1;
    }
    Err(RmError::Errno(last))
}

enum RmError {
    IsDir,
    Errno(i32),
}

/// Registers a call that may fail with an errno, at once (`ctx`) and on the pool. One that takes a
/// path says what the permission model must grant for it.
macro_rules! fs_call {
    ($module:ident, $name:literal, $syscall:literal, |$($arg:ident: $ty:ty),*| -> $ret:ty $body:block) => {
        fs_call!($module, $name, $syscall, |$($arg: $ty),*| -> $ret $body, |_cx| Ok(()))
    };
    ($module:ident, $name:literal, $syscall:literal, |$($arg:ident: $ty:ty),*| -> $ret:ty $body:block, |$cx:ident| $check:expr) => {
        $module
            .function($name, |cx: &mut Cx, $($arg: $ty,)* ctx: Object| -> Result<Option<$ret>, Throw> {
                let ctx = keeping(cx, ctx, |$cx| {
                    let ($($arg,)*) = ($(&$arg,)*);
                    let _ = ($($arg,)*);
                    $check
                })?;
                let result: io::Result<$ret> = $body;
                checked(cx, ctx, result, $syscall)
            })?
            .async_function(concat!($name, "Async"), (
                |$cx: &mut Cx, $($arg: &$ty),*| -> Result<(), Throw> {
                    let _ = ($($arg,)*);
                    $check
                },
                |$($arg: $ty,)* resolver: Resolver<Outcome<$ret>>| {
                    resolver.spawn_work(move || {
                        let result: io::Result<$ret> = $body;
                        Ok::<_, String>(outcome(result))
                    })
                },
            ))?
    };
}

fn register(registry: &mut Registry) -> Result<(), vela_host::RegistrationError> {
    let module = &mut registry.module("vela:node/fs");
    module.function("constants", |cx: &mut Cx| -> Result<vela_vm::JsValue, Throw> {
        let object = cx.new_object()?;
        for (name, value) in sys::fs_constants() {
            let value = cx.number(value as f64);
            cx.set(object, name, value)?;
        }
        Ok(object.value())
    })?;
    fs_call!(module, "open", "open", |path: String, flags: f64, mode: f64| -> f64 {
        sys::open(&path, flags as i32, mode as u32).map(f64::from)
    }, |cx| check_open(cx, path, *flags as i32));
    fs_call!(module, "close", "close", |fd: f64| -> () { sys::close(fd as i32) });
    // In place: `length` bytes into `buffer` from `offset`, which the port checked.
    module.function(
        "read",
        |cx: &mut Cx, fd: f64, buffer: TypedArray<u8>, offset: f64, length: f64, position: f64, ctx: Object| -> Result<Option<f64>, Throw> {
            let bytes = cx.slice_mut(buffer)?;
            let end = (offset + length).min(bytes.len() as f64) as usize;
            let target = &mut bytes[(offset as usize).min(end)..end];
            let result = sys::read(fd as i32, target, position as i64).map(|n| n as f64);
            checked(cx, ctx, result, "read")
        },
    )?;
    module.async_function("readAsync", |fd: f64, length: f64, position: f64, resolver: Resolver<Outcome<Typed<u8>>>| {
        resolver.spawn_work(move || {
            let mut bytes = vec![0; length as usize];
            let result = sys::read(fd as i32, &mut bytes, position as i64).map(|n| {
                bytes.truncate(n);
                Typed(bytes)
            });
            Ok::<_, String>(outcome(result))
        })
    })?;
    module.function(
        "write",
        |cx: &mut Cx, fd: f64, buffer: TypedArray<u8>, offset: f64, length: f64, position: f64, ctx: Object| -> Result<Option<f64>, Throw> {
            let bytes = cx.slice(buffer)?;
            let end = (offset + length).min(bytes.len() as f64) as usize;
            let source = &bytes[(offset as usize).min(end)..end];
            let result = sys::write(fd as i32, source, position as i64).map(|n| n as f64);
            checked(cx, ctx, result, "write")
        },
    )?;
    module.async_function("writeAsync", |fd: f64, bytes: Typed<u8>, position: f64, resolver: Resolver<Outcome<f64>>| {
        resolver.spawn_work(move || Ok::<_, String>(outcome(sys::write(fd as i32, &bytes, position as i64).map(|n| n as f64))))
    })?;
    fs_call!(module, "fstat", "fstat", |fd: f64| -> Typed<f64> { sys::fstat(fd as i32).map(|s| Typed(s.to_vec())) });
    fs_call!(module, "stat", "stat", |path: String| -> Typed<f64> { sys::stat(&path).map(|s| Typed(s.to_vec())) }, |cx| check(cx, Scope::FileSystemRead, path));
    fs_call!(module, "lstat", "lstat", |path: String| -> Typed<f64> { sys::lstat(&path).map(|s| Typed(s.to_vec())) });
    module.function("bigStat", |cx: &mut Cx, values: TypedArray<f64>| -> Result<Typed<i64>, Throw> {
        Ok(Typed(cx.slice(values)?.iter().map(|&value| value as i64).collect()))
    })?;
    fs_call!(module, "statfs", "statfs", |path: String| -> Typed<f64> { sys::statfs(&path).map(|s| Typed(s.to_vec())) }, |cx| check(cx, Scope::FileSystemRead, path));
    fs_call!(module, "access", "access", |path: String, mode: f64| -> () { sys::access(&path, mode as i32) }, |cx| check(cx, Scope::FileSystemRead, path));
    fs_call!(module, "rename", "rename", |from: String, to: String| -> () { std::fs::rename(&from, &to) }, |cx| check_move(cx, from, to));
    fs_call!(module, "ftruncate", "ftruncate", |fd: f64, length: f64| -> () { sys::ftruncate(fd as i32, length as i64) });
    fs_call!(module, "rmdir", "rmdir", |path: String| -> () { std::fs::remove_dir(&path) }, |cx| check(cx, Scope::FileSystemWrite, path));
    fs_call!(module, "unlink", "unlink", |path: String| -> () { std::fs::remove_file(&path) }, |cx| check(cx, Scope::FileSystemWrite, path));
    fs_call!(module, "fsync", "fsync", |fd: f64| -> () { sys::fsync(fd as i32) }, |cx| check_off(cx, "fsync"));
    fs_call!(module, "fdatasync", "fdatasync", |fd: f64| -> () { sys::fdatasync(fd as i32) }, |cx| check_off(cx, "fdatasync"));
    fs_call!(module, "mkdir", "mkdir", |path: String, mode: f64, recursive: bool| -> Option<String> {
        mkdir(&path, mode as u32, recursive)
    }, |cx| check(cx, Scope::FileSystemWrite, path));
    dir_call!(module, "dirOpen", "opendir", |path: String| -> f64 { open_dir(&path) }, |cx| check(cx, Scope::FileSystemRead, path));
    dir_call!(module, "dirRead", "scandir", |id: f64, count: f64| -> (Vec<String>, Vec<f64>) { read_dir_batch(id, count) });
    dir_call!(module, "dirClose", "closedir", |id: f64| -> () { close_dir(id) });
    fs_call!(module, "readdir", "scandir", |path: String| -> (Vec<String>, Vec<f64>) { readdir(&path) }, |cx| check(cx, Scope::FileSystemRead, path));
    fs_call!(module, "readlink", "readlink", |path: String| -> String {
        std::fs::read_link(&path).map(|target| target.display().to_string())
    }, |cx| check(cx, Scope::FileSystemRead, path));
    fs_call!(module, "symlink", "symlink", |target: String, path: String| -> () { symlink(&target, &path) }, |cx| check_move(cx, target, path));
    fs_call!(module, "link", "link", |existing: String, path: String| -> () { std::fs::hard_link(&existing, &path) }, |cx| check_move(cx, existing, path));
    fs_call!(module, "chmod", "chmod", |path: String, mode: f64| -> () { chmod(&path, mode as u32) }, |cx| check(cx, Scope::FileSystemWrite, path));
    fs_call!(module, "fchmod", "fchmod", |fd: f64, mode: f64| -> () { sys::fchmod(fd as i32, mode as u32) }, |cx| check_off(cx, "fchmod"));
    fs_call!(module, "chown", "chown", |path: String, uid: f64, gid: f64| -> () { sys::chown(&path, uid as i64 as u32, gid as i64 as u32) }, |cx| check(cx, Scope::FileSystemWrite, path));
    fs_call!(module, "fchown", "fchown", |fd: f64, uid: f64, gid: f64| -> () { sys::fchown(fd as i32, uid as i64 as u32, gid as i64 as u32) }, |cx| check_off(cx, "fchown"));
    fs_call!(module, "lchown", "lchown", |path: String, uid: f64, gid: f64| -> () { sys::lchown(&path, uid as i64 as u32, gid as i64 as u32) }, |cx| check(cx, Scope::FileSystemWrite, path));
    fs_call!(module, "utimes", "utime", |path: String, atime: f64, mtime: f64| -> () { sys::utimes(&path, atime, mtime, true) }, |cx| check(cx, Scope::FileSystemWrite, path));
    fs_call!(module, "futimes", "futime", |fd: f64, atime: f64, mtime: f64| -> () { sys::futimes(fd as i32, atime, mtime) }, |cx| check_off(cx, "futimes"));
    fs_call!(module, "lutimes", "lutime", |path: String, atime: f64, mtime: f64| -> () { sys::utimes(&path, atime, mtime, false) }, |cx| check(cx, Scope::FileSystemWrite, path));
    fs_call!(module, "realpath", "realpath", |path: String| -> String {
        std::fs::canonicalize(&path).map(|real| real.display().to_string())
    }, |cx| check(cx, Scope::FileSystemRead, path));
    fs_call!(module, "mkdtemp", "mkdtemp", |prefix: String| -> String { sys::mkdtemp(&prefix) }, |cx| check_temporary(cx, prefix));
    fs_call!(module, "copyFile", "copyfile", |src: String, dest: String, mode: f64| -> () { copy_file(&src, &dest, mode as i32) }, |cx| check_copy(cx, src, dest));
    fs_call!(module, "readFile", "open", |path: String, flags: f64| -> Typed<u8> { read_file(&path, flags as i32).map(Typed) }, |cx| check_open(cx, path, *flags as i32));
    // `[0, bytes]`, `[0, undefined, fd, size]` or `[errno, undefined, step]`.
    module.async_function("readFileJobAsync", (
        |cx: &mut Cx, path: &String, flags: &f64, _: &f64| check_open(cx, path, *flags as i32),
        |path: String, flags: f64, limit: f64, resolver: Resolver<(f64, Option<Typed<u8>>, f64, f64)>| {
            resolver.spawn_work(move || {
                Ok::<_, String>(match read_file_job(&path, flags as i32, limit) {
                    Ok(FileRead::Whole(bytes)) => (0.0, Some(Typed(bytes)), -1.0, 0.0),
                    Ok(FileRead::Larger(fd, size)) => (0.0, None, f64::from(fd), size),
                    Err((step, error)) => (outcome::<()>(Err(error)).0, None, f64::from(step as i32), 0.0),
                })
            })
        },
    ))?;
    fs_call!(module, "readFileFd", "read", |fd: f64| -> Typed<u8> { sys::read_to_end(fd as i32).map(Typed) });
    module.function("readFileUtf8", |cx: &mut Cx, path: String, flags: f64, ctx: Object| -> Result<Option<String>, Throw> {
        let ctx = keeping(cx, ctx, |cx| check_open(cx, &path, flags as i32))?;
        let fd = match sys::open(&path, flags as i32, 0o666) {
            Ok(fd) => fd,
            Err(error) => return checked(cx, ctx, Err(error), "open"),
        };
        let bytes = sys::read_to_end(fd);
        let closed = sys::close(fd);
        checked(cx, ctx, bytes.and_then(|bytes| closed.map(|()| utf8(bytes))), "read")
    })?;
    fs_call!(module, "readFileUtf8Fd", "read", |fd: f64| -> String {
        sys::read_to_end(fd as i32).map(utf8)
    });
    // Node names the call that failed, which decides whether the error has the path.
    module.function("writeFileUtf8", |cx: &mut Cx, path: String, data: String, flags: f64, mode: f64, ctx: Object| -> Result<Option<()>, Throw> {
        let ctx = keeping(cx, ctx, |cx| check_open(cx, &path, flags as i32))?;
        let fd = match sys::open(&path, flags as i32, mode as u32) {
            Ok(fd) => fd,
            Err(error) => return checked(cx, ctx, Err(error), "open"),
        };
        let written = write_all(fd, data.as_bytes());
        let closed = sys::close(fd);
        checked(cx, ctx, written.and(closed), "write")
    })?;
    fs_call!(module, "writeFile", "open", |path: String, data: Typed<u8>, flags: f64, mode: f64| -> () {
        write_file(&path, &data, flags as i32, mode as u32)
    }, |cx| check_open(cx, path, *flags as i32));
    fs_call!(module, "writeFileUtf8Fd", "write", |fd: f64, data: String| -> () { write_all(fd as i32, data.as_bytes()) });
    module.function("existsSync", |cx: &mut Cx, path: String| -> Result<bool, Throw> {
        check(cx, Scope::FileSystemRead, &path)?;
        Ok(sys::access(&path, 0).is_ok())
    })?;
    // Node asks for nothing here either: the loader finds what it may not read.
    module.function("internalModuleStat", |_: &mut Cx, path: String| -> f64 { internal_module_stat(&path) })?;
    // Node's RmSync: `-1` when the path is a directory and `recursive` is not set (the
    // port throws ERR_FS_EISDIR), the errno it ended with, or 0.
    module.function("rmSync", |cx: &mut Cx, path: String, retries: f64, recursive: bool, delay: f64| -> Result<f64, Throw> {
        check(cx, Scope::FileSystemWrite, &path)?;
        Ok(match rm(&path, retries as i32, recursive, delay as i32) {
            Ok(()) => 0.0,
            Err(RmError::IsDir) => -1.0,
            Err(RmError::Errno(errno)) => f64::from(errno),
        })
    })?;
    Ok(())
}

pub(crate) fn install(registry: &mut Registry) {
    register(registry).expect("vela:node/fs registers once");
}
