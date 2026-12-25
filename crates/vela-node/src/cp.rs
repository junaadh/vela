//! The copies `fs.cp` and `fs.cpSync` make without a program's filter: Node's `CpSyncCheckPaths`,
//! `CpSyncOverrideFile` and `CopyDirRecursive` (src/node_file.cc), with the outcomes of the
//! `std::filesystem` calls they make.

use std::fs::{self, Metadata};
use std::io;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Component, Path, PathBuf};
use crate::permission::check_copy;
use vela_host::{Registry, Resolver};
use vela_sys::fs as sys;
use vela_vm::{Cx, Throw};

/// What kept a copy from being made. The numbers are `CpFailure`'s in `vela/fs_binding.ts`,
/// which makes the errors.
#[derive(Clone, Copy)]
enum Kind {
    /// A system error, in the system's words.
    System = 1,
    /// One of a call libuv makes, in libuv's words.
    Uv = 2,
    Invalid = 3,
    SymlinkToSubdirectory = 4,
    Exists = 5,
    Socket = 6,
    Fifo = 7,
    Unknown = 8,
    DirToNonDir = 9,
    NonDirToDir = 10,
    IsDir = 11,
}

struct Failure {
    kind: Kind,
    errno: i32,
    syscall: &'static str,
    /// The message, or the path of a system error.
    text: String,
}

impl Failure {
    fn new(kind: Kind, text: String) -> Self {
        Self { kind, errno: 0, syscall: "cp", text }
    }

    fn system(path: &Path) -> impl Fn(io::Error) -> Self + '_ {
        |error| Self { kind: Kind::System, errno: errno(&error), syscall: "cp", text: shown(path) }
    }

    fn uv<'a>(syscall: &'static str, path: &'a Path) -> impl Fn(io::Error) -> Self + 'a {
        move |error| Self { kind: Kind::Uv, errno: errno(&error), syscall, text: shown(path) }
    }
}

type Copied = Result<(), Failure>;

/// The flag of `copyFile` that refuses a destination already there.
const COPYFILE_EXCL: i32 = 1;

/// How a tree is copied.
#[derive(Clone, Copy)]
struct Options {
    force: bool,
    dereference: bool,
    error_on_exist: bool,
    verbatim_symlinks: bool,
    preserve_timestamps: bool,
    /// `fs.cp` copies to where nothing was, and refuses what appears there, with these flags of
    /// `copyFile`. `fs.cpSync` merges into what is there.
    fresh: Option<i32>,
}

fn errno(error: &io::Error) -> i32 {
    error.raw_os_error().unwrap_or(libc::EINVAL)
}

fn os_error(errno: i32) -> io::Error {
    io::Error::from_raw_os_error(errno)
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `std::filesystem::path::parent_path`: `None` for a path without one.
fn parent(path: &str) -> Option<&str> {
    let cut = path.rfind('/')?;
    let head = path[..cut].trim_end_matches('/');
    Some(if head.is_empty() { "/" } else { head })
}

fn same_file(a: &Metadata, b: &Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino()
}

/// `isInsideDir`: the names of `dir` begin those of `path`.
fn is_inside(dir: &Path, path: &Path) -> bool {
    let whole = |path: &Path| std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    whole(path).starts_with(whole(dir))
}

/// `path` without `.` and `..`, by its names alone.
pub(crate) fn lexically_normal(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                normal.pop();
            }
            part => normal.push(part),
        }
    }
    normal
}

/// `std::filesystem::weakly_canonical`: the links of the part that exists are followed.
fn weakly_canonical(path: &Path) -> io::Result<PathBuf> {
    let mut rest = Vec::new();
    let mut head = path;
    loop {
        match fs::canonicalize(head) {
            Ok(mut real) => {
                real.extend(rest.iter().rev());
                return Ok(lexically_normal(&real));
            }
            Err(error) if !matches!(errno(&error), libc::ENOENT | libc::ENOTDIR) => return Err(error),
            Err(_) => {}
        }
        let mut parts = head.components();
        let Some(last) = parts.next_back() else {
            return Ok(lexically_normal(path));
        };
        rest.push(last);
        head = parts.as_path();
    }
}

fn check_paths(src: &str, dest: &str, dereference: bool, recursive: bool) -> Copied {
    // As in Node, which names the calls the other way round.
    let (looked, syscall) =
        if dereference { (fs::symlink_metadata(src), "stat") } else { (fs::metadata(src), "lstat") };
    let from = looked.map_err(Failure::uv(syscall, Path::new(src)))?;
    let to = if dereference { fs::metadata(dest) } else { fs::symlink_metadata(dest) };
    let kind = from.file_type();
    let is_dir = kind.is_dir() || (dereference && kind.is_symlink());
    if let Ok(to) = &to {
        if let (Ok(a), Ok(b)) = (fs::metadata(src), fs::metadata(dest))
            && same_file(&a, &b)
        {
            return Err(Failure::new(Kind::Invalid, format!("src and dest cannot be the same {dest}")));
        }
        if is_dir && !to.is_dir() {
            let text = format!("Cannot overwrite non-directory {dest} with directory {src}");
            return Err(Failure::new(Kind::DirToNonDir, text));
        }
        if !is_dir && to.is_dir() {
            let text = format!("Cannot overwrite directory {dest} with non-directory {src}");
            return Err(Failure::new(Kind::NonDirToDir, text));
        }
    }
    let slashed = if src.ends_with('/') { src.to_owned() } else { format!("{src}/") };
    let to_self = || Failure::new(Kind::Invalid, format!("Cannot copy {slashed} to a subdirectory of self {dest}"));
    if is_dir && dest.starts_with(&slashed) {
        return Err(to_self());
    }
    // Node goes up from the destination, and asks about the same directory each time.
    let above = parent(dest);
    if let Some(above) = above
        && parent(src) != Some(above)
        && parent(above).is_some_and(|higher| higher != above)
        && let (Ok(a), Ok(b)) = (fs::metadata(src), fs::metadata(above))
        && same_file(&a, &b)
    {
        return Err(to_self());
    }
    if is_dir && !recursive {
        let text = format!("Recursive option not enabled, cannot copy a directory: {slashed}");
        return Err(Failure::new(Kind::IsDir, text));
    }
    if kind.is_socket() {
        return Err(Failure::new(Kind::Socket, format!("Cannot copy a socket file: {dest}")));
    }
    if kind.is_fifo() {
        return Err(Failure::new(Kind::Fifo, format!("Cannot copy a FIFO pipe: {dest}")));
    }
    if let Some(above) = above {
        // What keeps it from being made, the copy tells.
        let _ = fs::create_dir_all(above);
    }
    Ok(())
}

fn copy_times(src: &Path, dest: &Path) -> Copied {
    let from = fs::metadata(src).map_err(Failure::uv("stat", src))?;
    let seconds = |whole: i64, nanos: i64| whole as f64 + nanos as f64 / 1e9;
    let (accessed, modified) = (seconds(from.atime(), from.atime_nsec()), seconds(from.mtime(), from.mtime_nsec()));
    sys::utimes(&shown(dest), accessed, modified, true).map_err(Failure::uv("utime", dest))
}

/// `std::filesystem::copy_file`: false when `dest` was there and stays.
fn copy_file(src: &Path, dest: &Path, options: Options) -> io::Result<bool> {
    let from = fs::metadata(src)?;
    if !from.is_file() {
        return Err(os_error(libc::ENOTSUP));
    }
    match fs::metadata(dest) {
        Ok(to) if !to.is_file() => return Err(os_error(libc::ENOTSUP)),
        Ok(to) if same_file(&from, &to) => return Err(os_error(libc::EEXIST)),
        Ok(_) if options.force => {}
        Ok(_) if options.error_on_exist => return Err(os_error(libc::EEXIST)),
        Ok(_) => return Ok(false),
        Err(error) if errno(&error) == libc::ENOENT => {}
        Err(error) => return Err(error),
    }
    fs::copy(src, dest).map(|_| true)
}

/// `std::filesystem::remove`: an empty directory goes too.
fn remove(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() { fs::remove_dir(path) } else { fs::remove_file(path) }
}

fn override_file(src: &str, dest: &str, mode: i32, preserve_timestamps: bool) -> Copied {
    let (src, dest) = (Path::new(src), Path::new(dest));
    let failed = |syscall| move |error: io::Error| Failure { syscall, ..Failure::system(dest)(error) };
    remove(dest).map_err(failed("unlink"))?;
    if mode == 0 {
        fs::copy(src, dest).map_err(failed("cp"))?;
    } else {
        crate::fs::copy_file(&shown(src), &shown(dest), mode).map_err(Failure::uv("cp", dest))?;
    }
    if preserve_timestamps { copy_times(src, dest) } else { Ok(()) }
}

fn make_fresh_dir(path: &Path) -> Copied {
    fs::create_dir(path).map_err(Failure::uv("mkdir", path))
}

fn exists_already(dest: &Path) -> Failure {
    // SPrintF writes a path as it is.
    let dest = dest.display();
    Failure::new(Kind::Exists, format!("[ERR_FS_CP_EEXIST]: Target already exists: cp returned EEXIST ({dest} already exists)"))
}

fn copy_link(src_dir: &Path, link: &Path, dest_dir: &Path, dest: &Path, options: Options) -> Copied {
    let failed = Failure::system(dest_dir);
    let target = fs::read_link(link).map_err(&failed)?;
    if options.verbatim_symlinks {
        return std::os::unix::fs::symlink(target, dest).map_err(failed);
    }
    if let Ok(there) = fs::metadata(dest) {
        if fs::symlink_metadata(dest).is_ok_and(|itself| itself.is_symlink()) {
            let current = fs::read_link(dest).map_err(&failed)?;
            if target.is_dir() && is_inside(&target, &current) {
                let text = format!("Cannot copy {} to a subdirectory of self {}", target.display(), current.display());
                return Err(Failure::new(Kind::Invalid, text));
            }
            // The source would go with the link.
            if there.is_dir() && is_inside(&current, &target) {
                let text = format!("cannot overwrite {} with {}", current.display(), target.display());
                return Err(Failure::new(Kind::SymlinkToSubdirectory, text));
            }
            fs::remove_file(dest).map_err(&failed)?;
        } else if there.is_file() {
            return Err(Failure::system(dest)(os_error(libc::EEXIST)));
        }
    }
    let whole = if options.fresh.is_some() {
        if target.is_absolute() {
            target
        } else {
            lexically_normal(&std::path::absolute(src_dir.join(target)).map_err(&failed)?)
        }
    } else {
        std::path::absolute(src_dir.join(target)).and_then(|path| weakly_canonical(&path)).map_err(&failed)?
    };
    std::os::unix::fs::symlink(whole, dest).map_err(failed)
}

fn copy_contents(src: &Path, dest: &Path, options: Options) -> Copied {
    for entry in fs::read_dir(src).map_err(Failure::system(src))? {
        let entry = entry.map_err(Failure::system(src))?;
        let from = entry.path();
        let to = dest.join(entry.file_name());
        let is_link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
        if is_link && !options.dereference {
            copy_link(src, &from, dest, &to, options)?;
            continue;
        }
        let meta = fs::metadata(&from).map_err(Failure::uv("stat", &from))?;
        let failed = Failure::system(&to);
        if meta.is_dir() {
            let created = if options.fresh.is_some() {
                make_fresh_dir(&to)?;
                true
            } else {
                match fs::create_dir(&to) {
                    Ok(()) => true,
                    // One through a link is as good; a link to a file is entered, and fails there.
                    Err(error) if errno(&error) == libc::EEXIST && (is_link && to.exists() || to.is_dir()) => false,
                    Err(error) => return Err(failed(error)),
                }
            };
            copy_contents(&from, &to, options)?;
            // Its own mode once its contents are in: it may be read-only.
            if created {
                fs::set_permissions(&to, meta.permissions()).map_err(&failed)?;
            }
            if options.preserve_timestamps {
                copy_times(&from, &to)?;
            }
        } else if meta.is_file() {
            let copied = if let Some(flags) = options.fresh {
                let exclusive = flags | COPYFILE_EXCL;
                crate::fs::copy_file(&shown(&from), &shown(&to), exclusive).map_err(Failure::uv("copyfile", &to))?;
                true
            } else {
                // What a followed link replaces is replaced, not written through.
                if is_link && to.exists() {
                    if !options.force {
                        if options.error_on_exist {
                            return Err(exists_already(&to));
                        }
                        continue;
                    }
                    remove(&to).map_err(&failed)?;
                }
                copy_file(&from, &to, options).map_err(|error| match errno(&error) {
                    libc::EEXIST => exists_already(&to),
                    _ => Failure::system(dest)(error),
                })?
            };
            if copied {
                if options.preserve_timestamps {
                    copy_times(&from, &to)?;
                }
                fs::set_permissions(&to, meta.permissions()).map_err(&failed)?;
            }
        } else if options.fresh.is_some() {
            let kind = meta.file_type();
            let kind = if kind.is_socket() {
                Kind::Socket
            } else if kind.is_fifo() {
                Kind::Fifo
            } else {
                Kind::Unknown
            };
            return Err(Failure::new(kind, shown(&to)));
        }
    }
    Ok(())
}

fn copy_dir(src: &str, dest: &str, options: Options) -> Copied {
    let (src, dest) = (Path::new(src), Path::new(dest));
    let failed = Failure::system(dest);
    let existed = if options.fresh.is_some() {
        make_fresh_dir(dest)?;
        false
    } else {
        let existed = dest.exists();
        fs::create_dir_all(dest).map_err(&failed)?;
        existed
    };
    copy_contents(src, dest, options)?;
    if !existed {
        fs::metadata(src).and_then(|from| fs::set_permissions(dest, from.permissions())).map_err(failed)?;
    }
    if options.preserve_timestamps { copy_times(src, dest) } else { Ok(()) }
}

/// The kind (0 for a copy made), the errno, the system's words for it, the syscall, and the
/// message or path.
type Outcome = (f64, f64, String, String, String);

fn outcome(copied: Copied) -> Outcome {
    let Err(Failure { kind, errno, syscall, text }) = copied else {
        return (0.0, 0.0, String::new(), String::new(), String::new());
    };
    let (errno, words) = match kind {
        Kind::System => crate::system_error(Err(os_error(errno))),
        _ => (f64::from(crate::uv_error(errno).0), String::new()),
    };
    (f64::from(kind as u8), errno, words, syscall.to_owned(), text)
}

/// Which of the options of `copyDir` hold, a bit each.
fn options(bits: f64, fresh: Option<i32>) -> Options {
    let bits = bits as u32;
    Options {
        force: bits & 1 != 0,
        dereference: bits & 2 != 0,
        error_on_exist: bits & 4 != 0,
        verbatim_symlinks: bits & 8 != 0,
        preserve_timestamps: bits & 16 != 0,
        fresh,
    }
}

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/fs")
        .function("cpCheckPaths", |cx: &mut Cx, src: String, dest: String, dereference: bool, recursive: bool| -> Result<Outcome, Throw> {
            check_copy(cx, &src, &dest)?;
            Ok(outcome(check_paths(&src, &dest, dereference, recursive)))
        })
        .and_then(|module| {
            module.function("cpOverrideFile", |cx: &mut Cx, src: String, dest: String, mode: f64, times: bool| -> Result<Outcome, Throw> {
                check_copy(cx, &src, &dest)?;
                Ok(outcome(override_file(&src, &dest, mode as i32, times)))
            })
        })
        .and_then(|module| {
            module.function("cpCopyDir", |cx: &mut Cx, src: String, dest: String, bits: f64| -> Result<Outcome, Throw> {
                check_copy(cx, &src, &dest)?;
                Ok(outcome(copy_dir(&src, &dest, options(bits, None))))
            })
        })
        .and_then(|module| {
            module.async_function("cpCopyDirAsync", (
                |cx: &mut Cx, src: &String, dest: &String, _: &f64, _: &f64| -> Result<(), Throw> { check_copy(cx, src, dest) },
                |src: String, dest: String, bits: f64, mode: f64, resolver: Resolver<Outcome>| {
                    resolver.spawn_work(move || Ok::<_, String>(outcome(copy_dir(&src, &dest, options(bits, Some(mode as i32))))))
                },
            ))
        })
        .expect("the copies of vela:node/fs register once");
}
