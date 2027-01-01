//! What the event loop's thread sleeps on: the kernel queue its sockets are watched with
//! (`kqueue` on macOS, `epoll` on Linux), as libuv's loop does. The loop waits for its sockets
//! itself, so what one receives crosses no thread. Other threads end the wait with a [Waker].
//!
//! A descriptor is reported for as long as it is ready. Changes are told to the kernel at the
//! next wait, and one whose interest ended stays known to it until it is reported again: a
//! stream that stops and starts reading costs no call.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::os::fd::OwnedFd;
use std::sync::atomic::{Ordering, fence};
use std::sync::{Arc, OnceLock};
use std::thread::Thread;
use std::time::Duration;

/// A descriptor is ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    /// What [watch] was given for it.
    pub token: u32,
    pub fd: i32,
    pub readable: bool,
    pub writable: bool,
}

const READ: u8 = 1;
const WRITE: u8 = 2;

#[derive(Clone, Copy, Default)]
struct Interest {
    token: u32,
    wanted: u8,
    /// What the kernel was told.
    known: u8,
}

/// The most events one wait gives, as libuv's.
const MAX_EVENTS: usize = 1024;

#[derive(Default)]
struct Poller {
    /// By descriptor.
    interests: Vec<Interest>,
    changed: Vec<i32>,
    found: VecDeque<Event>,
    /// The children that ended, which their parent has yet to ask about.
    ended: VecDeque<i32>,
}

/// Ends the sleep of one thread's loop, from any thread.
#[derive(Clone)]
pub struct Waker {
    thread: Thread,
    queue: Arc<OnceLock<Queue>>,
}

impl Waker {
    /// That of the thread this is called on.
    pub fn current() -> Waker {
        Waker { thread: std::thread::current(), queue: QUEUE.with(Arc::clone) }
    }

    /// Whether this is the loop's own thread.
    pub fn is_current(&self) -> bool {
        std::thread::current().id() == self.thread.id()
    }

    /// Nothing on the loop's own thread, which is awake.
    pub fn wake(&self) {
        if self.is_current() {
            return;
        }
        self.thread.unpark();
        // What it is woken for was published before this looks for the queue, and the loop looks
        // for that after it made the queue: one of the two sees the other.
        fence(Ordering::SeqCst);
        if let Some(queue) = self.queue.get() {
            queue.wake();
        }
    }
}

thread_local! {
    static QUEUE: Arc<OnceLock<Queue>> = Arc::default();
    static POLLER: RefCell<Poller> = const {
        RefCell::new(Poller {
            interests: Vec::new(),
            changed: Vec::new(),
            found: VecDeque::new(),
            ended: VecDeque::new(),
        })
    };
}

/// Runs `f` with this thread's queue, made at its first use.
fn with_queue<R>(f: impl FnOnce(&Queue) -> R) -> io::Result<R> {
    QUEUE.with(|queue| {
        if queue.get().is_none() {
            // Only this thread sets it.
            let _ = queue.set(Queue::new()?);
            fence(Ordering::SeqCst);
        }
        Ok(f(queue.get().expect("it was just set")))
    })
}

/// Has the loop's waits report `fd` when it can be read or written, as asked: neither ends it.
pub fn watch(fd: i32, token: u32, read: bool, write: bool) -> io::Result<()> {
    with_queue(|_| ())?;
    POLLER.with_borrow_mut(|poller| poller.watch(fd, token, read, write));
    Ok(())
}

/// Has the loop's waits tell of the end of child `pid` ([next_ended]).
pub fn watch_child(pid: i32) -> io::Result<()> {
    POLLER.with_borrow_mut(|poller| with_queue(|queue| queue.watch_child(poller, pid))?)
}

/// The next child that ended. The kernel tells of it a moment before `waitpid` finds it, and only
/// once: the wait for how it ended has to block.
pub fn next_ended() -> Option<i32> {
    POLLER.with_borrow_mut(|poller| poller.ended.pop_front())
}

/// Whether [next_ended] has one.
pub fn has_ended() -> bool {
    POLLER.with_borrow(|poller| !poller.ended.is_empty())
}

/// A queue apart from the thread's own, for a wait within a call.
pub struct Watch {
    queue: Queue,
    poller: Poller,
}

impl Watch {
    pub fn new() -> io::Result<Watch> {
        Ok(Watch { queue: Queue::new()?, poller: Poller::default() })
    }

    pub fn watch(&mut self, fd: i32, token: u32, read: bool, write: bool) {
        self.poller.watch(fd, token, read, write);
    }

    /// `fd` is about to be closed.
    pub fn forget(&mut self, fd: i32) {
        self.poller.end(&self.queue, fd, false);
    }

    pub fn watch_child(&mut self, pid: i32) -> io::Result<()> {
        self.queue.watch_child(&mut self.poller, pid)
    }

    pub fn wait(&mut self, timeout: Option<Duration>) {
        self.queue.wait(&mut self.poller, timeout);
    }

    pub fn next(&mut self) -> Option<Event> {
        self.poller.next()
    }

    /// As the loop's [next_ended].
    pub fn next_ended(&mut self) -> Option<i32> {
        self.poller.ended.pop_front()
    }
}

/// `fd` is about to be closed: nothing found for it is reported.
pub fn forget(fd: i32) {
    end(fd, false);
}

/// `fd` goes to someone else, open.
pub fn release(fd: i32) {
    end(fd, true);
}

fn end(fd: i32, stays_open: bool) {
    POLLER.with_borrow_mut(|poller| {
        // Without a queue nothing was watched.
        QUEUE.with(|queue| queue.get().map(|queue| poller.end(queue, fd, stays_open)));
    });
}

/// The next descriptor a wait found ready.
pub fn next() -> Option<Event> {
    POLLER.with_borrow_mut(Poller::next)
}

/// Whether [next] or [next_ended] has something.
pub fn found() -> bool {
    POLLER.with_borrow(|poller| !poller.found.is_empty() || !poller.ended.is_empty())
}

/// Finds what is ready now, without waiting.
pub fn look() {
    if QUEUE.with(|queue| queue.get().is_some()) {
        wait(Some(Duration::ZERO));
    }
}

/// Sleeps until a watched descriptor is ready, a [Waker] of this thread is used, or `timeout` has
/// passed. It may also end for no reason.
pub fn sleep(timeout: Option<Duration>) {
    if QUEUE.with(|queue| queue.get().is_some()) {
        wait(timeout);
        return;
    }
    match timeout {
        Some(timeout) => std::thread::park_timeout(timeout),
        None => std::thread::park(),
    }
}

fn wait(timeout: Option<Duration>) {
    POLLER.with_borrow_mut(|poller| {
        let _ = with_queue(|queue| queue.wait(poller, timeout));
    });
}

impl Poller {
    fn watch(&mut self, fd: i32, token: u32, read: bool, write: bool) {
        let at = fd as usize;
        if self.interests.len() <= at {
            self.interests.resize(at + 1, Interest::default());
        }
        let interest = &mut self.interests[at];
        interest.token = token;
        interest.wanted = u8::from(read) * READ | u8::from(write) * WRITE;
        if interest.wanted & !interest.known != 0 {
            self.changed.push(fd);
        }
    }

    fn end(&mut self, queue: &Queue, fd: i32, stays_open: bool) {
        let Some(interest) = self.interests.get_mut(fd as usize) else { return };
        let known = std::mem::take(interest).known;
        self.found.retain(|event| event.fd != fd);
        if known != 0 {
            queue.end(fd, known, stays_open);
        }
    }

    fn next(&mut self) -> Option<Event> {
        while let Some(mut event) = self.found.pop_front() {
            // It may have changed since.
            let wanted = self.interests.get(event.fd as usize).map_or(0, |interest| interest.wanted);
            event.readable &= wanted & READ != 0;
            event.writable &= wanted & WRITE != 0;
            if event.readable || event.writable {
                return Some(event);
            }
        }
        None
    }

    /// How long a wait may last: not at all when there is something to tell of, as of a child that
    /// ended before it was watched, for which the kernel would not end the wait.
    fn lasts(&self, timeout: Option<Duration>) -> Option<Duration> {
        if self.found.is_empty() && self.ended.is_empty() { timeout } else { Some(Duration::ZERO) }
    }

    /// The kernel reported `ready` of `fd`: kept when it is wanted, else it is told to stop.
    fn report(&mut self, fd: i32, ready: u8) {
        let Some(&interest) = self.interests.get(fd as usize) else { return };
        if ready & interest.wanted != 0 {
            self.found.push_back(Event {
                token: interest.token,
                fd,
                readable: ready & READ != 0,
                writable: ready & WRITE != 0,
            });
        }
        if interest.known & !interest.wanted & ready != 0 {
            self.changed.push(fd);
        }
    }
}

#[cfg(target_os = "macos")]
use kqueue::Queue;
#[cfg(target_os = "linux")]
use epoll::Queue;

#[cfg(target_os = "macos")]
mod kqueue {
    use super::*;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::ptr;

    pub(super) struct Queue(OwnedFd);

    fn change(ident: usize, filter: i16, flags: u16, fflags: u32) -> libc::kevent {
        libc::kevent { ident, filter, flags, fflags, data: 0, udata: ptr::null_mut() }
    }

    impl Queue {
        pub(super) fn new() -> io::Result<Queue> {
            // SAFETY: a new descriptor, which nothing else owns.
            let queue = unsafe {
                let fd = libc::kqueue();
                if fd < 0 {
                    return Err(io::Error::last_os_error());
                }
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
                Queue(OwnedFd::from_raw_fd(fd))
            };
            queue.tell(&[change(0, libc::EVFILT_USER, libc::EV_ADD | libc::EV_CLEAR, 0)]);
            Ok(queue)
        }

        fn tell(&self, changes: &[libc::kevent]) {
            // SAFETY: `changes` holds as many as it says, and no events are asked for.
            unsafe {
                libc::kevent(self.0.as_raw_fd(), changes.as_ptr(), changes.len() as i32, ptr::null_mut(), 0, ptr::null())
            };
        }

        pub(super) fn watch_child(&self, poller: &mut Poller, pid: i32) -> io::Result<()> {
            let ends = change(pid as usize, libc::EVFILT_PROC, libc::EV_ADD | libc::EV_ONESHOT, libc::NOTE_EXIT);
            // SAFETY: one change, and no events are asked for.
            let failed = unsafe { libc::kevent(self.0.as_raw_fd(), &raw const ends, 1, ptr::null_mut(), 0, ptr::null()) } != 0;
            if failed {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(libc::ESRCH) {
                    return Err(error);
                }
                // It ended already.
                poller.ended.push_back(pid);
            }
            Ok(())
        }

        pub(super) fn wake(&self) {
            self.tell(&[change(0, libc::EVFILT_USER, 0, libc::NOTE_TRIGGER)]);
        }

        /// Closing a descriptor ends its filters.
        pub(super) fn end(&self, fd: i32, known: u8, stays_open: bool) {
            if stays_open {
                for (flag, filter) in [(READ, libc::EVFILT_READ), (WRITE, libc::EVFILT_WRITE)] {
                    if known & flag != 0 {
                        self.tell(&[change(fd as usize, filter, libc::EV_DELETE, 0)]);
                    }
                }
            }
        }

        pub(super) fn wait(&self, poller: &mut Poller, timeout: Option<Duration>) {
            let mut changes = Vec::new();
            for fd in std::mem::take(&mut poller.changed) {
                let interest = &mut poller.interests[fd as usize];
                for (flag, filter) in [(READ, libc::EVFILT_READ), (WRITE, libc::EVFILT_WRITE)] {
                    if (interest.wanted ^ interest.known) & flag != 0 {
                        let adds = interest.wanted & flag != 0;
                        changes.push(change(fd as usize, filter, if adds { libc::EV_ADD } else { libc::EV_DELETE }, 0));
                    }
                }
                interest.known = interest.wanted;
            }
            let timeout = poller.lasts(timeout).map(|left| libc::timespec {
                tv_sec: left.as_secs().min(i32::MAX as u64) as i64,
                tv_nsec: i64::from(left.subsec_nanos()),
            });
            let mut events = [const { std::mem::MaybeUninit::<libc::kevent>::uninit() }; MAX_EVENTS];
            // SAFETY: both lists hold as many as they say; the kernel fills the first `n` events.
            let events = unsafe {
                let n = libc::kevent(
                    self.0.as_raw_fd(),
                    changes.as_ptr(),
                    changes.len() as i32,
                    events.as_mut_ptr().cast(),
                    MAX_EVENTS as i32,
                    timeout.as_ref().map_or(ptr::null(), ptr::from_ref),
                );
                std::slice::from_raw_parts(events.as_ptr().cast::<libc::kevent>(), n.max(0) as usize)
            };
            for event in events {
                let ready = match event.filter {
                    libc::EVFILT_READ => READ,
                    libc::EVFILT_WRITE => WRITE,
                    libc::EVFILT_PROC => {
                        poller.ended.push_back(event.ident as i32);
                        continue;
                    }
                    _ => continue,
                };
                // A filter that ended by itself is no news. One that could not be added is: using
                // the descriptor tells why.
                let ended = event.data == libc::ENOENT as isize || event.data == libc::EBADF as isize;
                if event.flags & libc::EV_ERROR != 0 && ended {
                    continue;
                }
                poller.report(event.ident as i32, ready);
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod epoll {
    use super::*;
    use std::os::fd::{AsRawFd, FromRawFd};

    pub(super) struct Queue {
        epoll: OwnedFd,
        waker: OwnedFd,
    }

    const WAKER: u64 = u64::MAX;
    /// With it, the descriptor is that of the child whose process id is in the bits above, and
    /// ready once that ended.
    const CHILD: u64 = 1 << 32;
    const PID_SHIFT: u32 = 33;

    impl Queue {
        pub(super) fn new() -> io::Result<Queue> {
            // SAFETY: new descriptors, which nothing else owns.
            let queue = unsafe {
                let epoll = libc::epoll_create1(libc::EPOLL_CLOEXEC);
                if epoll < 0 {
                    return Err(io::Error::last_os_error());
                }
                let epoll = OwnedFd::from_raw_fd(epoll);
                let waker = libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK);
                if waker < 0 {
                    return Err(io::Error::last_os_error());
                }
                Queue { epoll, waker: OwnedFd::from_raw_fd(waker) }
            };
            queue.control(libc::EPOLL_CTL_ADD, queue.waker.as_raw_fd(), libc::EPOLLIN as u32, WAKER)?;
            Ok(queue)
        }

        fn control(&self, operation: i32, fd: i32, events: u32, data: u64) -> io::Result<()> {
            let mut event = libc::epoll_event { events, u64: data };
            // SAFETY: `event` is whole.
            match unsafe { libc::epoll_ctl(self.epoll.as_raw_fd(), operation, fd, &raw mut event) } {
                0 => Ok(()),
                _ => Err(io::Error::last_os_error()),
            }
        }

        /// A descriptor that is ready once child `pid` has ended.
        fn end_of(pid: i32) -> io::Result<OwnedFd> {
            // SAFETY: a new descriptor, which nothing else owns.
            unsafe {
                let fd = libc::syscall(libc::SYS_pidfd_open, pid, 0) as i32;
                if fd >= 0 {
                    return Ok(OwnedFd::from_raw_fd(fd));
                }
            }
            let error = io::Error::last_os_error();
            if !matches!(error.raw_os_error(), Some(libc::ENOSYS | libc::EPERM)) {
                return Err(error);
            }
            // Linux before 5.3, and some sandboxes, have no such descriptor: a thread waits, and
            // closes its end of a pipe. How the child ended stays to be asked.
            let (ended, open) = io::pipe()?;
            let wait = move || {
                // SAFETY: all zeros is a valid value, and the call fills the one it is given.
                while unsafe {
                    let mut info: libc::siginfo_t = std::mem::zeroed();
                    libc::waitid(libc::P_PID, pid as libc::id_t, &raw mut info, libc::WEXITED | libc::WNOWAIT)
                } != 0
                    && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted
                {}
                drop(open);
            };
            std::thread::Builder::new().name("child-wait".into()).stack_size(64 * 1024).spawn(wait)?;
            Ok(ended.into())
        }

        pub(super) fn watch_child(&self, _: &mut Poller, pid: i32) -> io::Result<()> {
            let child = Self::end_of(pid)?;
            let data = (pid as u64) << PID_SHIFT | CHILD | child.as_raw_fd() as u64;
            self.control(libc::EPOLL_CTL_ADD, child.as_raw_fd(), libc::EPOLLIN as u32, data)?;
            // The wait that reports it closes it.
            let _ = std::os::fd::IntoRawFd::into_raw_fd(child);
            Ok(())
        }

        pub(super) fn wake(&self) {
            let one = 1u64.to_ne_bytes();
            // SAFETY: `one` is the eight bytes an eventfd takes.
            unsafe { libc::write(self.waker.as_raw_fd(), one.as_ptr().cast(), one.len()) };
        }

        /// Another descriptor of the same socket would keep a closed one here.
        pub(super) fn end(&self, fd: i32, _known: u8, _stays_open: bool) {
            let _ = self.control(libc::EPOLL_CTL_DEL, fd, 0, 0);
        }

        pub(super) fn wait(&self, poller: &mut Poller, timeout: Option<Duration>) {
            let mut files = Vec::new();
            for fd in std::mem::take(&mut poller.changed) {
                let interest = &mut poller.interests[fd as usize];
                if interest.wanted == interest.known || files.contains(&fd) {
                    continue;
                }
                let operation = match (interest.known, interest.wanted) {
                    (0, _) => libc::EPOLL_CTL_ADD,
                    (_, 0) => libc::EPOLL_CTL_DEL,
                    _ => libc::EPOLL_CTL_MOD,
                };
                let mut events = 0;
                for (flag, event) in [(READ, libc::EPOLLIN), (WRITE, libc::EPOLLOUT)] {
                    events |= if interest.wanted & flag != 0 { event as u32 } else { 0 };
                }
                interest.known = interest.wanted;
                let wanted = interest.wanted;
                if let Err(error) = self.control(operation, fd, events, fd as u64)
                    && wanted != 0
                {
                    // A file is always ready, and `epoll` takes none: the next wait tells of it again.
                    if error.raw_os_error() == Some(libc::EPERM) {
                        poller.interests[fd as usize].known = 0;
                        files.push(fd);
                    }
                    // Using the descriptor tells why.
                    poller.report(fd, wanted);
                }
            }
            poller.changed.extend(files);
            // Rounded up: a wait that ends early only comes back.
            let timeout =
                poller.lasts(timeout).map_or(-1, |left| left.as_nanos().div_ceil(1_000_000).min(i32::MAX as u128) as i32);
            let mut events = [libc::epoll_event { events: 0, u64: 0 }; MAX_EVENTS];
            // SAFETY: `events` holds as many as it says.
            let n = unsafe { libc::epoll_wait(self.epoll.as_raw_fd(), events.as_mut_ptr(), MAX_EVENTS as i32, timeout) };
            for event in &events[..n.max(0) as usize] {
                if event.u64 == WAKER {
                    let mut count = [0u8; 8];
                    // SAFETY: `count` takes the eight bytes an eventfd gives.
                    unsafe { libc::read(self.waker.as_raw_fd(), count.as_mut_ptr().cast(), count.len()) };
                    continue;
                }
                if event.u64 & CHILD != 0 {
                    // SAFETY: `watch_child` left it to this, its only report.
                    drop(unsafe { OwnedFd::from_raw_fd(event.u64 as u32 as i32) });
                    poller.ended.push_back((event.u64 >> PID_SHIFT) as i32);
                    continue;
                }
                let events = event.events as i32;
                let ended = events & (libc::EPOLLERR | libc::EPOLLHUP) != 0;
                let read = ended || events & libc::EPOLLIN != 0;
                let write = ended || events & libc::EPOLLOUT != 0;
                poller.report(event.u64 as i32, u8::from(read) * READ | u8::from(write) * WRITE);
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
    use std::time::Instant;

    const LONG: Option<Duration> = Some(Duration::from_secs(20));

    #[test]
    fn a_descriptor_is_reported_while_it_is_ready_and_wanted() {
        let (mut ours, mut theirs) = UnixStream::pair().unwrap();
        let fd = ours.as_raw_fd();
        watch(fd, 7, true, false).unwrap();
        look();
        assert_eq!(next(), None);
        theirs.write_all(b"ab").unwrap();
        for _ in 0..2 {
            sleep(LONG);
            assert_eq!(next(), Some(Event { token: 7, fd, readable: true, writable: false }));
            assert_eq!(next(), None);
        }
        watch(fd, 7, false, false).unwrap();
        look();
        assert_eq!(next(), None);
        watch(fd, 8, true, true).unwrap();
        look();
        let events: Vec<_> = std::iter::from_fn(next).collect();
        assert!(events.iter().any(|event| event.readable) && events.iter().any(|event| event.writable));
        ours.read_exact(&mut [0; 2]).unwrap();
        watch(fd, 8, true, false).unwrap();
        look();
        assert_eq!(next(), None);
        theirs.write_all(b"c").unwrap();
        look();
        assert!(found());
        forget(fd);
        assert_eq!(next(), None);
    }

    #[test]
    fn the_end_of_a_child_is_told_of_whenever_it_came() {
        for late in [false, true] {
            let mut child = std::process::Command::new("/bin/cat").stdin(std::process::Stdio::piped()).spawn().unwrap();
            let mut watch = Watch::new().unwrap();
            if late {
                drop(child.stdin.take());
                std::thread::sleep(Duration::from_millis(50));
            }
            watch.watch_child(child.id() as i32).unwrap();
            if !late {
                watch.wait(Some(Duration::ZERO));
                assert_eq!(watch.next_ended(), None);
                drop(child.stdin.take());
            }
            watch.wait(if late { Some(Duration::ZERO) } else { LONG });
            assert_eq!((watch.next_ended(), watch.next_ended()), (Some(child.id() as i32), None));
            assert!(child.wait().unwrap().success());
        }
    }

    #[test]
    fn a_waker_ends_the_sleep_before_and_after_the_queue_is_made() {
        let began = Instant::now();
        for made in [false, true] {
            if made {
                watch(UnixStream::pair().unwrap().0.as_raw_fd(), 1, false, false).unwrap();
            }
            for late in [0, 20] {
                let waker = Waker::current();
                let other = std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(late));
                    waker.wake();
                });
                if late == 0 {
                    std::thread::sleep(Duration::from_millis(5));
                }
                sleep(LONG);
                other.join().unwrap();
            }
        }
        assert!(began.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_child_that_ended_before_it_is_watched_ends_the_wait() {
        let mut child = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        // Long over, and not asked about: the kernel has nothing more to tell of it.
        std::thread::sleep(Duration::from_millis(300));
        let (began, pid) = (Instant::now(), child.id() as i32);
        let mut watch = Watch::new().unwrap();
        watch.watch_child(pid).unwrap();
        watch.wait(LONG);
        assert_eq!(watch.next_ended(), Some(pid));
        assert!(began.elapsed() < Duration::from_secs(5));
        child.wait().unwrap();
    }
}
