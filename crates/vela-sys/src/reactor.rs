//! Single-threaded non-blocking I/O reactor (`kqueue` on macOS, `epoll` on Linux).
//!
//! Replaces one-thread-per-socket blocking `read`/`accept`/`recv` calls with one OS
//! thread multiplexing all idle sockets and listeners. Callers try a non-blocking
//! syscall first and only register here on `WouldBlock`.

use std::collections::HashMap;
use std::io;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interest {
    Read,
    Write,
}

type Callback = Box<dyn FnOnce() + Send>;

struct Reactor {
    fd: i32,
    waiters: Mutex<HashMap<(i32, bool), Vec<Callback>>>,
}

static REACTOR: OnceLock<io::Result<Reactor>> = OnceLock::new();

fn reactor() -> io::Result<&'static Reactor> {
    match REACTOR.get_or_init(init_reactor) {
        Ok(r) => Ok(r),
        Err(e) => Err(io::Error::from_raw_os_error(e.raw_os_error().unwrap_or(libc::EINVAL))),
    }
}

/// Registers a one-shot readiness callback for `fd`. When the kernel reports `fd` ready
/// (or on error/EOF, or when `cancel(fd)` is called), `on_ready` runs on the reactor
/// thread (or caller thread on `cancel`).
pub fn wait(fd: i32, interest: Interest, on_ready: Callback) -> io::Result<()> {
    let r = reactor()?;
    let is_write = matches!(interest, Interest::Write);
    {
        let mut map = r.waiters.lock().unwrap_or_else(|p| p.into_inner());
        map.entry((fd, is_write)).or_default().push(on_ready);
    }
    if let Err(err) = platform::register(r.fd, fd, is_write) {
        let mut map = r.waiters.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(list) = map.get_mut(&(fd, is_write)) {
            list.pop();
            if list.is_empty() {
                map.remove(&(fd, is_write));
            }
        }
        return Err(err);
    }
    Ok(())
}

/// Cancels any pending read or write waiters for `fd` and invokes their callbacks
/// immediately so callers notice the closed handle and settle their promises.
pub fn cancel(fd: i32) {
    let Ok(r) = reactor() else { return };
    platform::deregister(r.fd, fd);
    let (readers, writers) = {
        let mut map = r.waiters.lock().unwrap_or_else(|p| p.into_inner());
        (map.remove(&(fd, false)), map.remove(&(fd, true)))
    };
    if let Some(list) = readers {
        for cb in list {
            cb();
        }
    }
    if let Some(list) = writers {
        for cb in list {
            cb();
        }
    }
}

/// Blocks the current thread until `fd` is writable (used by synchronous writes on a
/// non-blocking socket when the kernel send buffer is temporarily full).
pub fn poll_writable(fd: i32) -> io::Result<()> {
    loop {
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLOUT,
            revents: 0,
        };
        // SAFETY: `pfd` is a valid single-element pollfd.
        let n = unsafe { libc::poll(&raw mut pfd, 1, -1) };
        if n < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        return Ok(());
    }
}

/// Which of `events` (`POLLIN`, `POLLOUT`, ...) each descriptor has now, without waiting.
pub fn poll_now(watched: &[(i32, i16)]) -> io::Result<Vec<i16>> {
    let mut fds: Vec<_> = watched.iter().map(|&(fd, events)| libc::pollfd { fd, events, revents: 0 }).collect();
    loop {
        // SAFETY: `fds` holds as many entries as it says.
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 0) } >= 0 {
            return Ok(fds.iter().map(|fd| fd.revents).collect());
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

fn init_reactor() -> io::Result<Reactor> {
    let fd = platform::create()?;
    let reactor = Reactor {
        fd,
        waiters: Mutex::new(HashMap::new()),
    };
    std::thread::Builder::new()
        .name("vela-reactor".into())
        .spawn(move || platform::run_loop(fd))
        .map_err(|_| io::Error::from_raw_os_error(libc::EAGAIN))?;
    Ok(reactor)
}

fn dispatch(fd: i32, is_write: bool) {
    let Ok(r) = reactor() else { return };
    let list = {
        let mut map = r.waiters.lock().unwrap_or_else(|p| p.into_inner());
        map.remove(&(fd, is_write))
    };
    if let Some(list) = list {
        for cb in list {
            cb();
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::dispatch;
    use std::io;

    pub(super) fn create() -> io::Result<i32> {
        // SAFETY: plain kqueue creation.
        let kq = unsafe { libc::kqueue() };
        if kq < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: sets FD_CLOEXEC on our newly created kqueue descriptor.
        unsafe { libc::fcntl(kq, libc::F_SETFD, libc::FD_CLOEXEC) };
        Ok(kq)
    }

    pub(super) fn register(kq: i32, fd: i32, is_write: bool) -> io::Result<()> {
        let filter = if is_write { libc::EVFILT_WRITE } else { libc::EVFILT_READ };
        let change = libc::kevent {
            ident: fd as usize,
            filter,
            flags: libc::EV_ADD | libc::EV_ENABLE | libc::EV_ONESHOT,
            fflags: 0,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        // SAFETY: `kq` is valid and `change` points to a single initialized `kevent`.
        let res = unsafe { libc::kevent(kq, &raw const change, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
        if res < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub(super) fn deregister(kq: i32, fd: i32) {
        let changes = [
            libc::kevent {
                ident: fd as usize,
                filter: libc::EVFILT_READ,
                flags: libc::EV_DELETE,
                fflags: 0,
                data: 0,
                udata: std::ptr::null_mut(),
            },
            libc::kevent {
                ident: fd as usize,
                filter: libc::EVFILT_WRITE,
                flags: libc::EV_DELETE,
                fflags: 0,
                data: 0,
                udata: std::ptr::null_mut(),
            },
        ];
        // SAFETY: best-effort delete of both filters; ENOENT/EBADF are harmless.
        unsafe { libc::kevent(kq, changes.as_ptr(), 2, std::ptr::null_mut(), 0, std::ptr::null()) };
    }

    pub(super) fn run_loop(kq: i32) {
        let mut events = [libc::kevent {
            ident: 0,
            filter: 0,
            flags: 0,
            fflags: 0,
            data: 0,
            udata: std::ptr::null_mut(),
        }; 64];
        loop {
            // SAFETY: `events` is a valid buffer of 64 `kevent` structs.
            let n = unsafe {
                libc::kevent(
                    kq,
                    std::ptr::null(),
                    0,
                    events.as_mut_ptr(),
                    events.len() as libc::c_int,
                    std::ptr::null(),
                )
            };
            if n < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
                continue;
            }
            for ev in &events[..n as usize] {
                let fd = ev.ident as i32;
                let is_write = ev.filter == libc::EVFILT_WRITE;
                dispatch(fd, is_write);
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{dispatch, reactor};
    use std::io;

    pub(super) fn create() -> io::Result<i32> {
        // SAFETY: plain epoll creation.
        let ep = unsafe { libc::epoll_create1(libc::EPOLL_CLOEXEC) };
        if ep < 0 { Err(io::Error::last_os_error()) } else { Ok(ep) }
    }

    pub(super) fn register(ep: i32, fd: i32, is_write: bool) -> io::Result<()> {
        match arm(ep, fd) {
            // A file is always ready, and `epoll` takes none. Not called here: the caller may
            // hold what the callback wants.
            Err(error) if error.raw_os_error() == Some(libc::EPERM) => {
                std::thread::Builder::new().name("ready".into()).spawn(move || dispatch(fd, is_write)).map(drop)
            }
            armed => armed,
        }
    }

    /// Has the queue tell of `fd` once, when it is ready for anything that is waited for. It has
    /// one entry for a descriptor: reading and writing share it.
    fn arm(ep: i32, fd: i32) -> io::Result<()> {
        // Held until the kernel is told, so that what it is told last is all there is.
        let waiters = reactor()?.waiters.lock().unwrap_or_else(|p| p.into_inner());
        let mut events = 0;
        for (is_write, event) in [(false, libc::EPOLLIN), (true, libc::EPOLLOUT)] {
            events |= if waiters.contains_key(&(fd, is_write)) { event } else { 0 };
        }
        if events == 0 {
            return Ok(());
        }
        let mut ev = libc::epoll_event { events: (events | libc::EPOLLONESHOT) as u32, u64: fd as u64 };
        // SAFETY: `ep` is valid and `ev` is initialized.
        if unsafe { libc::epoll_ctl(ep, libc::EPOLL_CTL_MOD, fd, &raw mut ev) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ENOENT) {
            return Err(error);
        }
        // SAFETY: as above.
        if unsafe { libc::epoll_ctl(ep, libc::EPOLL_CTL_ADD, fd, &raw mut ev) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub(super) fn deregister(ep: i32, fd: i32) {
        // SAFETY: best-effort removal.
        unsafe { libc::epoll_ctl(ep, libc::EPOLL_CTL_DEL, fd, std::ptr::null_mut()) };
    }

    pub(super) fn run_loop(ep: i32) {
        let mut events = [libc::epoll_event { events: 0, u64: 0 }; 64];
        loop {
            // SAFETY: `events` is a valid buffer of 64 `epoll_event` structs.
            let n = unsafe { libc::epoll_wait(ep, events.as_mut_ptr(), events.len() as libc::c_int, -1) };
            if n < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
                continue;
            }
            for ev in &events[..n as usize] {
                let (fd, events) = (ev.u64 as i32, ev.events as i32);
                let ended = events & (libc::EPOLLERR | libc::EPOLLHUP) != 0;
                for (is_write, event) in [(false, libc::EPOLLIN), (true, libc::EPOLLOUT)] {
                    if ended || events & event != 0 {
                        dispatch(fd, is_write);
                    }
                }
                // For the other one, which the event has ended too.
                let _ = arm(ep, fd);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn wakes_on_readable_and_writable() {
        let (mut a, mut b) = UnixStream::pair().unwrap();
        a.set_nonblocking(true).unwrap();
        b.set_nonblocking(true).unwrap();

        let (tx, rx) = mpsc::channel();
        wait(a.as_raw_fd(), Interest::Read, Box::new(move || { let _ = tx.send(()); })).unwrap();
        b.write_all(b"ping").unwrap();
        rx.recv_timeout(Duration::from_secs(2)).expect("readable fired");

        let mut buf = [0u8; 4];
        a.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"ping");

        let (tx2, rx2) = mpsc::channel();
        wait(b.as_raw_fd(), Interest::Write, Box::new(move || { let _ = tx2.send(()); })).unwrap();
        rx2.recv_timeout(Duration::from_secs(2)).expect("writable fired");
    }

    #[test]
    fn cancel_fires_immediately() {
        let (a, _b) = UnixStream::pair().unwrap();
        a.set_nonblocking(true).unwrap();
        let (tx, rx) = mpsc::channel();
        wait(a.as_raw_fd(), Interest::Read, Box::new(move || { let _ = tx.send(()); })).unwrap();
        cancel(a.as_raw_fd());
        rx.recv_timeout(Duration::from_millis(200)).expect("cancel fired");
    }
}
