//! File system change notification behind `fs.watch`, as libuv's `uv_fs_event_*` makes
//! it: FSEvents on macOS, with a kernel queue for a single file, and inotify on Linux. The
//! kernel tells us what changed; nothing polls. A watch is a number, as a descriptor is.
//!
//! `start` begins a watch, `wait` has a function called once there may be events (or the
//! watch stopped), which `take` gives, and `stop` ends it. No thread waits for a watch.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};

use crate::reactor::{self, Interest};

/// What `fs.watch` calls an event: `rename` for a name that appeared, vanished or
/// moved, `change` for contents or metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub rename: bool,
    /// Relative to the watched directory (or the file's own name). None when the system does
    /// not say it: the file has no name any more.
    pub name: Option<String>,
}

type Callback = Box<dyn FnOnce() + Send>;

struct Watch {
    /// The path as it was given.
    path: String,
    /// The event loop waits for its events (`ref()`).
    refed: bool,
    /// The directory the kernel watches.
    root: PathBuf,
    /// The one file the caller asked for, if it did not ask for a directory.
    target: Option<PathBuf>,
    recursive: bool,
    pending: Vec<Event>,
    /// Called when there are events, or the watch stops.
    waiter: Option<Callback>,
    backend: Option<backend::Backend>,
    /// The one file, where the kernel watches that itself.
    file: Option<vnode::File>,
}

struct Table {
    watches: HashMap<u32, Watch>,
}

fn table() -> MutexGuard<'static, Table> {
    static TABLE: OnceLock<Mutex<Table>> = OnceLock::new();
    TABLE
        .get_or_init(|| Mutex::new(Table { watches: HashMap::new() }))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Woken whenever a watch gets an event or stops, for `changed`.
static READY: Condvar = Condvar::new();
static NEXT_ID: AtomicU32 = AtomicU32::new(1);

/// Called by a backend's thread with an absolute path that changed.
pub(crate) fn deliver(id: u32, path: &Path, rename: bool) {
    let mut table = table();
    let Some(watch) = table.watches.get_mut(&id) else {
        return;
    };
    let name = match &watch.target {
        Some(target) => {
            if path != target {
                return;
            }
            path.file_name().map(|n| n.to_string_lossy().into_owned())
        }
        None => match path.strip_prefix(&watch.root) {
            Ok(relative) if relative.as_os_str().is_empty() => return,
            Ok(relative) if !watch.recursive && relative.components().count() > 1 => return,
            Ok(relative) => Some(relative.to_string_lossy().into_owned()),
            Err(_) => return,
        },
    };
    let Some(name) = name else { return };
    // FSEvents keeps a file's old `Created` flag while it is rewritten: a watched file
    // that is still there changed, it did not appear.
    let rename = rename && !(watch.target.is_some() && path.exists());
    let event = Event { rename, name: Some(name) };
    if watch.pending.last() != Some(&event) {
        watch.pending.push(event);
    }
    let waiter = watch.waiter.take();
    drop(table);
    READY.notify_all();
    if let Some(waiter) = waiter {
        waiter();
    }
}

/// Starts watching `path` (a file or a directory). Errors carry the system's errno,
/// so a missing path is `ENOENT`.
pub fn start(path: &str, recursive: bool) -> io::Result<u32> {
    let Some(file) = vnode::File::open(path)? else { return supervise(path, recursive) };
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    table().watches.insert(
        id,
        Watch {
            path: path.to_owned(),
            refed: true,
            root: PathBuf::new(),
            target: None,
            recursive,
            pending: Vec::new(),
            waiter: None,
            backend: None,
            file: Some(file),
        },
    );
    Ok(id)
}

/// [start] for [changed]: a file is watched through its directory, so that it is still seen
/// after another took its place.
pub fn supervise(path: &str, recursive: bool) -> io::Result<u32> {
    let real = std::fs::canonicalize(path)?;
    let (root, target) = if std::fs::metadata(&real)?.is_dir() {
        (real, None)
    } else {
        let parent = real.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("/"));
        (parent, Some(real))
    };
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    // The entry exists before the backend starts, so no early event is lost.
    table().watches.insert(
        id,
        Watch {
            path: path.to_owned(),
            refed: true,
            root: root.clone(),
            target,
            recursive,
            pending: Vec::new(),
            waiter: None,
            backend: None,
            file: None,
        },
    );
    match backend::Backend::start(id, &root, recursive) {
        Ok(backend) => {
            if let Some(watch) = table().watches.get_mut(&id) {
                watch.backend = Some(backend);
            }
            Ok(id)
        }
        Err(error) => {
            table().watches.remove(&id);
            Err(error)
        }
    }
}

/// Calls `ready`, on any thread, once the watch may have events for [take], or when it stops.
pub fn wait(id: u32, ready: Callback) {
    let mut table = table();
    let ready = match table.watches.get_mut(&id) {
        Some(Watch { file: Some(file), .. }) => match file.arm() {
            Some(queue) => {
                drop(table);
                // Without a reactor `ready` is dropped, which says so to who waits.
                let _ = reactor::wait(queue, Interest::Read, ready);
                return;
            }
            None => ready,
        },
        Some(watch) if watch.pending.is_empty() => {
            watch.waiter = Some(ready);
            return;
        }
        _ => ready,
    };
    drop(table);
    ready();
}

/// The events there are now, or `None` once the watch stopped.
pub fn take(id: u32) -> Option<Vec<Event>> {
    let mut table = table();
    let watch = table.watches.get_mut(&id)?;
    Some(match &watch.file {
        Some(file) => file.take().into_iter().collect(),
        None => std::mem::take(&mut watch.pending),
    })
}

/// Wait for any of a supervisor's watches, consuming their pending events.
pub fn changed(ids: &[u32], timeout: std::time::Duration, interested: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let (mut guard, _) = READY.wait_timeout_while(table(), timeout, |table| {
        ids.iter().all(|id| table.watches.get(id).is_none_or(|watch| watch.pending.is_empty()))
    }).unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut changed = None;
    for id in ids {
        if let Some(watch) = guard.watches.get_mut(id) {
            changed = changed.or_else(|| watch.pending.iter().flat_map(|event| &event.name).map(|name| watch.root.join(name)).find(|path| interested(path)));
            watch.pending.clear();
        }
    }
    changed
}

/// A watch supervisor must reap its child on termination, including when
/// only the supervisor (not the whole foreground process group) is signalled.
static INTERRUPTED: AtomicU32 = AtomicU32::new(0);

pub fn listen_for_shutdown() -> io::Result<()> {
    extern "C" fn interrupt(signal: libc::c_int) {
        INTERRUPTED.store(signal as u32, Ordering::Relaxed);
    }
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the process-lifetime handler performs only an atomic store.
        if unsafe { libc::signal(signal, interrupt as *const () as libc::sighandler_t) } == libc::SIG_ERR {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

pub fn shutdown_signal() -> i32 {
    INTERRUPTED.load(Ordering::Relaxed) as i32
}

/// Says whether the event loop waits for the watch.
pub fn set_refed(id: u32, refed: bool) {
    if let Some(watch) = table().watches.get_mut(&id) {
        watch.refed = refed;
    }
}

/// Each watch by its number, the oldest first: the path it was given, and whether the loop waits for it.
pub fn all() -> Vec<(u32, String, bool)> {
    let mut all: Vec<_> = table().watches.iter().map(|(&id, watch)| (id, watch.path.clone(), watch.refed)).collect();
    all.sort_unstable_by_key(|&(id, ..)| id);
    all
}

/// Ends the watch and calls who waits for it. Stopping twice is harmless.
pub fn stop(id: u32) {
    let removed = table().watches.remove(&id);
    READY.notify_all();
    let Some(watch) = removed else { return };
    // Outside the lock: stopping a backend can wait for its callback, which takes it.
    if let Some(backend) = watch.backend {
        backend.stop();
    }
    if let Some(file) = watch.file {
        reactor::cancel(file.queue());
    }
    if let Some(waiter) = watch.waiter {
        waiter();
    }
}

/// The watch of one file, which FSEvents cannot do and libuv leaves to a kernel queue: it sees
/// the file it opened, under whatever name, and not what takes its place.
#[cfg(target_os = "macos")]
mod vnode {
    use super::Event;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::path::Path;

    pub(super) struct File {
        file: std::fs::File,
        /// Readable when something happened to the file since it was armed.
        queue: OwnedFd,
        /// Not armed yet. libuv does that when its loop next waits, so what the program does to
        /// the file right after it began to watch it is not told.
        fresh: bool,
    }

    impl File {
        /// None for a directory.
        pub(super) fn open(path: &str) -> io::Result<Option<File>> {
            let file = std::fs::File::open(path)?;
            if file.metadata()?.is_dir() {
                return Ok(None);
            }
            // SAFETY: makes a queue, which is owned here from then on.
            let queue = unsafe {
                let queue = libc::kqueue();
                if queue < 0 {
                    return Err(io::Error::last_os_error());
                }
                libc::fcntl(queue, libc::F_SETFD, libc::FD_CLOEXEC);
                OwnedFd::from_raw_fd(queue)
            };
            Ok(Some(File { file, queue, fresh: true }))
        }

        pub(super) fn queue(&self) -> i32 {
            self.queue.as_raw_fd()
        }

        /// Has the queue tell the next change, once: what happens until [Self::arm] is called
        /// again is not told, as with libuv. The first call only gives None, for the loop to go
        /// around.
        pub(super) fn arm(&mut self) -> Option<i32> {
            if std::mem::take(&mut self.fresh) {
                return None;
            }
            let change = libc::kevent {
                ident: self.file.as_raw_fd() as usize,
                filter: libc::EVFILT_VNODE,
                flags: libc::EV_ADD | libc::EV_ONESHOT,
                fflags: libc::NOTE_ATTRIB
                    | libc::NOTE_WRITE
                    | libc::NOTE_RENAME
                    | libc::NOTE_DELETE
                    | libc::NOTE_EXTEND
                    | libc::NOTE_REVOKE,
                data: 0,
                udata: std::ptr::null_mut(),
            };
            // SAFETY: one change, of descriptors that are open.
            unsafe { libc::kevent(self.queue(), &raw const change, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
            Some(self.queue())
        }

        /// What happened since it was armed: one event for all of it.
        pub(super) fn take(&self) -> Option<Event> {
            let now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
            // SAFETY: room for one event, which is read only when the kernel wrote it.
            let changes = unsafe {
                let mut event: libc::kevent = std::mem::zeroed();
                let found = libc::kevent(self.queue(), std::ptr::null(), 0, &raw mut event, 1, &raw const now);
                if found != 1 {
                    return None;
                }
                event.fflags
            };
            Some(Event { rename: changes & (libc::NOTE_ATTRIB | libc::NOTE_EXTEND) == 0, name: self.name() })
        }

        /// The name the file has now.
        fn name(&self) -> Option<String> {
            let mut path = [0u8; libc::PATH_MAX as usize];
            // SAFETY: `F_GETPATH` writes at most `PATH_MAX` bytes, with a NUL.
            if unsafe { libc::fcntl(self.file.as_raw_fd(), libc::F_GETPATH, path.as_mut_ptr()) } != 0 {
                return None;
            }
            let path = std::ffi::CStr::from_bytes_until_nul(&path).ok()?.to_string_lossy();
            Some(Path::new(&*path).file_name()?.to_string_lossy().into_owned())
        }
    }
}

/// Elsewhere the directory's watch serves for a file too.
#[cfg(not(target_os = "macos"))]
mod vnode {
    use super::Event;

    pub(super) enum File {}

    impl File {
        pub(super) fn open(_path: &str) -> std::io::Result<Option<File>> {
            Ok(None)
        }

        pub(super) fn queue(&self) -> i32 {
            match *self {}
        }

        pub(super) fn arm(&mut self) -> Option<i32> {
            match *self {}
        }

        pub(super) fn take(&self) -> Option<Event> {
            match *self {}
        }
    }
}

#[cfg(target_os = "macos")]
mod backend {
    use super::deliver;
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::io;
    use std::mem::transmute;
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    type CFIndex = isize;

    #[repr(C)]
    struct Context {
        version: CFIndex,
        info: *mut c_void,
        retain: *const c_void,
        release: *const c_void,
        copy_description: *const c_void,
    }

    type Callback = extern "C" fn(*const c_void, *mut c_void, usize, *mut c_void, *const u32, *const u64);

    unsafe extern "C" {
        fn dispatch_queue_create(label: *const c_char, attr: *const c_void) -> *mut c_void;
        fn dispatch_release(object: *mut c_void);
    }

    /// What is used of CoreServices and CoreFoundation. Loading the two takes a tenth of a
    /// program's start, so it waits for the first watch.
    struct Frameworks {
        type_array_callbacks: *const c_void,
        string_create: unsafe extern "C" fn(alloc: *const c_void, string: *const c_char, encoding: u32) -> *const c_void,
        array_create: unsafe extern "C" fn(
            alloc: *const c_void,
            values: *const *const c_void,
            count: CFIndex,
            callbacks: *const c_void,
        ) -> *const c_void,
        release: unsafe extern "C" fn(object: *const c_void),
        stream_create: unsafe extern "C" fn(
            alloc: *const c_void,
            callback: Callback,
            context: *const Context,
            paths: *const c_void,
            since: u64,
            latency: f64,
            flags: u32,
        ) -> *mut c_void,
        stream_set_queue: unsafe extern "C" fn(stream: *mut c_void, queue: *mut c_void),
        stream_start: unsafe extern "C" fn(stream: *mut c_void) -> u8,
        stream_stop: unsafe extern "C" fn(stream: *mut c_void),
        stream_invalidate: unsafe extern "C" fn(stream: *mut c_void),
        stream_release: unsafe extern "C" fn(stream: *mut c_void),
    }

    // SAFETY: addresses in libraries that stay loaded, of functions any thread may call and
    // of a constant.
    unsafe impl Send for Frameworks {}
    // SAFETY: as above.
    unsafe impl Sync for Frameworks {}

    impl Frameworks {
        fn get() -> io::Result<&'static Self> {
            static LOADED: OnceLock<Option<Frameworks>> = OnceLock::new();
            LOADED.get_or_init(Self::load).as_ref().ok_or(io::Error::from_raw_os_error(libc::ENOSYS))
        }

        fn load() -> Option<Self> {
            // CoreServices loads CoreFoundation, whose symbols are found through it.
            let path = c"/System/Library/Frameworks/CoreServices.framework/CoreServices";
            // SAFETY: a system library, which is never closed.
            let library = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
            if library.is_null() {
                return None;
            }
            let symbol = |name: &CStr| {
                // SAFETY: an open library and a NUL-terminated name.
                let address = unsafe { libc::dlsym(library, name.as_ptr()) };
                (!address.is_null()).then_some(address)
            };
            // SAFETY: each is the function of that name, with the type its header gives.
            unsafe {
                Some(Self {
                    type_array_callbacks: symbol(c"kCFTypeArrayCallBacks")?,
                    string_create: transmute::<*mut c_void, _>(symbol(c"CFStringCreateWithCString")?),
                    array_create: transmute::<*mut c_void, _>(symbol(c"CFArrayCreate")?),
                    release: transmute::<*mut c_void, _>(symbol(c"CFRelease")?),
                    stream_create: transmute::<*mut c_void, _>(symbol(c"FSEventStreamCreate")?),
                    stream_set_queue: transmute::<*mut c_void, _>(symbol(c"FSEventStreamSetDispatchQueue")?),
                    stream_start: transmute::<*mut c_void, _>(symbol(c"FSEventStreamStart")?),
                    stream_stop: transmute::<*mut c_void, _>(symbol(c"FSEventStreamStop")?),
                    stream_invalidate: transmute::<*mut c_void, _>(symbol(c"FSEventStreamInvalidate")?),
                    stream_release: transmute::<*mut c_void, _>(symbol(c"FSEventStreamRelease")?),
                })
            }
        }
    }

    const UTF8: u32 = 0x0800_0100;
    const SINCE_NOW: u64 = u64::MAX;
    // `kFSEventStreamCreateFlag*`: no `UseCFTypes`, so the paths arrive as C strings.
    const NO_DEFER: u32 = 0x02;
    const FILE_EVENTS: u32 = 0x10;
    // `kFSEventStreamEventFlagItem*`.
    const CREATED: u32 = 0x100;
    const REMOVED: u32 = 0x200;
    const RENAMED: u32 = 0x800;
    const CHANGED: u32 = 0x400 | 0x1000 | 0x2000 | 0x4000 | 0x8000;
    const IS_DIR: u32 = 0x20000;
    /// `kFSEventStreamEventFlag*` for what happened to the stream or a volume, not to a path.
    const SYSTEM: u32 = 0x02 | 0x04 | 0x08 | 0x10 | 0x20 | 0x40 | 0x80;
    /// Seconds FSEvents batches events for.
    const LATENCY: f64 = 0.02;

    pub(super) struct Backend {
        api: &'static Frameworks,
        stream: *mut c_void,
        queue: *mut c_void,
    }

    // SAFETY: the pointers are FSEvents' and libdispatch's objects, which those
    // libraries let any thread start, stop and release.
    unsafe impl Send for Backend {}

    extern "C" fn callback(
        _stream: *const c_void,
        info: *mut c_void,
        count: usize,
        paths: *mut c_void,
        flags: *const u32,
        _ids: *const u64,
    ) {
        let id = info as usize as u32;
        let paths = paths as *const *const c_char;
        for i in 0..count {
            // SAFETY: FSEvents passes `count` paths and flags, valid for this call.
            let (path, flag) = unsafe { (*paths.add(i), *flags.add(i)) };
            if path.is_null() || flag & SYSTEM != 0 {
                continue;
            }
            // SAFETY: a NUL-terminated string.
            let path = unsafe { std::ffi::CStr::from_ptr(path) }.to_string_lossy().into_owned();
            let path = PathBuf::from(path);
            // One event for each path, as libuv: a new file that was also written is a rename.
            let change = flag & CHANGED != 0 || flag & IS_DIR == 0;
            deliver(id, &path, flag & (CREATED | REMOVED | RENAMED) != 0 || !change);
        }
    }

    impl Backend {
        pub(super) fn start(id: u32, root: &Path, _recursive: bool) -> io::Result<Backend> {
            let api = Frameworks::get()?;
            // FSEvents always reports the whole tree: `deliver` drops what is too deep.
            let c_path = CString::new(root.to_string_lossy().as_bytes())
                .map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
            let context = Context {
                version: 0,
                info: id as usize as *mut c_void,
                retain: std::ptr::null(),
                release: std::ptr::null(),
                copy_description: std::ptr::null(),
            };
            // SAFETY: each call gets what the framework documents; `c_path` outlives the
            // string made from it, the stream copies its context, and every object made
            // here is released on every exit.
            unsafe {
                let string = (api.string_create)(std::ptr::null(), c_path.as_ptr(), UTF8);
                if string.is_null() {
                    return Err(io::Error::from_raw_os_error(libc::ENOMEM));
                }
                let array = (api.array_create)(std::ptr::null(), &string, 1, api.type_array_callbacks);
                (api.release)(string);
                if array.is_null() {
                    return Err(io::Error::from_raw_os_error(libc::ENOMEM));
                }
                let stream = (api.stream_create)(
                    std::ptr::null(),
                    callback,
                    &context,
                    array,
                    SINCE_NOW,
                    LATENCY,
                    NO_DEFER | FILE_EVENTS,
                );
                (api.release)(array);
                if stream.is_null() {
                    return Err(io::Error::from_raw_os_error(libc::ENOMEM));
                }
                let queue = dispatch_queue_create(c"vela.fsevents".as_ptr(), std::ptr::null());
                (api.stream_set_queue)(stream, queue);
                if (api.stream_start)(stream) == 0 {
                    (api.stream_invalidate)(stream);
                    (api.stream_release)(stream);
                    dispatch_release(queue);
                    return Err(io::Error::from_raw_os_error(libc::ENOSPC));
                }
                Ok(Backend { api, stream, queue })
            }
        }

        pub(super) fn stop(self) {
            // SAFETY: the stream and queue are ours, started in `start`, released once.
            unsafe {
                (self.api.stream_stop)(self.stream);
                (self.api.stream_invalidate)(self.stream);
                (self.api.stream_release)(self.stream);
                dispatch_release(self.queue);
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod backend {
    use super::deliver;
    use std::collections::HashMap;
    use std::ffi::CString;
    use std::io;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::thread::JoinHandle;

    const MASK: u32 = (libc::IN_CREATE
        | libc::IN_DELETE
        | libc::IN_MOVED_FROM
        | libc::IN_MOVED_TO
        | libc::IN_MODIFY
        | libc::IN_ATTRIB
        | libc::IN_CLOSE_WRITE
        | libc::IN_DELETE_SELF
        | libc::IN_MOVE_SELF) as u32;

    pub(super) struct Backend {
        /// Written to wake the thread when the watch stops.
        wake: i32,
        thread: JoinHandle<()>,
    }

    fn check(result: i32) -> io::Result<i32> {
        if result < 0 { Err(io::Error::last_os_error()) } else { Ok(result) }
    }

    fn add(fd: i32, dir: &Path) -> io::Result<i32> {
        let path = CString::new(dir.as_os_str().as_bytes())
            .map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
        // SAFETY: `fd` is an inotify descriptor and `path` a NUL-terminated string.
        check(unsafe { libc::inotify_add_watch(fd, path.as_ptr(), MASK) })
    }

    /// Watches `dir` and, when `recursive`, every directory below it.
    fn add_tree(fd: i32, dir: &Path, recursive: bool, dirs: &mut HashMap<i32, PathBuf>) -> io::Result<()> {
        let wd = add(fd, dir)?;
        dirs.insert(wd, dir.to_path_buf());
        if recursive && let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    // A directory that vanished meanwhile is not an error.
                    let _ = add_tree(fd, &entry.path(), true, dirs);
                }
            }
        }
        Ok(())
    }

    fn run(id: u32, fd: i32, wake: i32, recursive: bool, mut dirs: HashMap<i32, PathBuf>) {
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let mut fds = [
                libc::pollfd { fd, events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: wake, events: libc::POLLIN, revents: 0 },
            ];
            // SAFETY: two valid pollfd structs.
            let ready = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
            if ready < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            if fds[1].revents != 0 {
                break;
            }
            // SAFETY: reads into a buffer of the length given.
            let n = unsafe { libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) };
            if n <= 0 {
                if n < 0 && io::Error::last_os_error().kind() == io::ErrorKind::WouldBlock {
                    continue;
                }
                break;
            }
            let mut at = 0usize;
            let end = n as usize;
            while at + size_of::<libc::inotify_event>() <= end {
                // SAFETY: the kernel wrote a whole `inotify_event` at `at`, and the
                // buffer is not aligned for it, so it is read unaligned.
                let event: libc::inotify_event =
                    unsafe { std::ptr::read_unaligned(buffer.as_ptr().add(at).cast()) };
                let name_at = at + size_of::<libc::inotify_event>();
                let name_end = (name_at + event.len as usize).min(end);
                let raw = &buffer[name_at..name_end];
                let raw = &raw[..raw.iter().position(|&b| b == 0).unwrap_or(raw.len())];
                at = name_end;
                let Some(dir) = dirs.get(&event.wd).cloned() else {
                    continue;
                };
                let path = if raw.is_empty() {
                    dir.clone()
                } else {
                    dir.join(std::ffi::OsStr::from_bytes(raw))
                };
                let mask = event.mask;
                if recursive && mask & (libc::IN_CREATE | libc::IN_MOVED_TO) as u32 != 0 && mask & libc::IN_ISDIR as u32 != 0 {
                    let _ = add_tree(fd, &path, true, &mut dirs);
                }
                if mask & libc::IN_IGNORED as u32 != 0 {
                    dirs.remove(&event.wd);
                    continue;
                }
                let rename = mask
                    & (libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF)
                        as u32
                    != 0;
                deliver(id, &path, rename);
            }
        }
        // SAFETY: the descriptors are this thread's to close.
        unsafe {
            libc::close(fd);
            libc::close(wake);
        }
    }

    impl Backend {
        pub(super) fn start(id: u32, root: &Path, recursive: bool) -> io::Result<Backend> {
            // SAFETY: plain descriptor-creating calls.
            let fd = check(unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) })?;
            let wake = match check(unsafe { libc::eventfd(0, libc::EFD_CLOEXEC) }) {
                Ok(wake) => wake,
                Err(error) => {
                    unsafe { libc::close(fd) };
                    return Err(error);
                }
            };
            let mut dirs = HashMap::new();
            if let Err(error) = add_tree(fd, root, recursive, &mut dirs) {
                unsafe {
                    libc::close(fd);
                    libc::close(wake);
                }
                return Err(error);
            }
            let thread = std::thread::spawn(move || run(id, fd, wake, recursive, dirs));
            Ok(Backend { wake, thread })
        }

        pub(super) fn stop(self) {
            let one: u64 = 1;
            // SAFETY: `wake` is the eventfd the thread polls; it closes it after this
            // write, and the join below keeps it from closing before.
            unsafe { libc::write(self.wake, (&raw const one).cast(), size_of::<u64>()) };
            let _ = self.thread.join();
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod backend {
    use std::io;
    use std::path::Path;

    pub(super) struct Backend;

    impl Backend {
        pub(super) fn start(_id: u32, _root: &Path, _recursive: bool) -> io::Result<Backend> {
            Err(io::Error::from_raw_os_error(libc::ENOSYS))
        }

        pub(super) fn stop(self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vela-watch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    /// Waits until the watch may have events, and takes them.
    fn ready(id: u32) -> Option<Vec<Event>> {
        let (send, receive) = std::sync::mpsc::channel();
        wait(id, Box::new(move || drop(send.send(()))));
        receive.recv().unwrap();
        take(id)
    }

    /// Takes events until one is named `name`, or gives up after a few seconds.
    fn wait_for(id: u32, name: &str) -> Option<Event> {
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while let Some(events) = ready(id) {
                for event in events {
                    if send.send(event).is_err() {
                        return;
                    }
                }
            }
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
            match receive.recv_timeout(left) {
                Ok(event) if event.name.as_deref() == Some(name) => return Some(event),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
        None
    }

    #[test]
    fn reports_a_new_file() {
        let dir = temp("create");
        let id = start(dir.to_str().unwrap(), false).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        std::fs::write(dir.join("a.txt"), "hi").unwrap();
        assert!(wait_for(id, "a.txt").is_some(), "an event for a.txt");
        stop(id);
        assert!(ready(id).is_none());
    }

    #[test]
    fn recursive_names_are_relative() {
        let dir = temp("deep");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let id = start(dir.to_str().unwrap(), true).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        std::fs::write(dir.join("sub").join("b.txt"), "hi").unwrap();
        assert!(wait_for(id, "sub/b.txt").is_some());
        stop(id);
    }

    #[test]
    fn a_missing_path_is_enoent() {
        let error = start("/definitely/not/here", false).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::ENOENT));
    }

    #[test]
    fn stop_calls_who_waits() {
        let dir = temp("stop");
        let id = start(dir.to_str().unwrap(), false).unwrap();
        let waiter = std::thread::spawn(move || ready(id));
        std::thread::sleep(Duration::from_millis(100));
        stop(id);
        assert!(waiter.join().unwrap().is_none());
    }
}
