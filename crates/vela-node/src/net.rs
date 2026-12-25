//! `vela:node/net`: the streams under Node's `TCP` and `Pipe` handles, as libuv has them
//! (src/unix/stream.c, tcp.c, pipe.c). They are non-blocking descriptors the loop's own thread
//! waits for ([vela_sys::poller]). The loop asks whether some are due ([begin]), and the JavaScript
//! side takes what happened with `nextEvent`, one thing for each callback Node makes.

use crate::handles::Handles;
use crate::permission::{Scope, check, check_adopt};
use crate::report::Walk;
use crate::{EINVAL, process_wrap, uv_error};
use rustix::io::Errno;
use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer, SendAncillaryMessage, SendFlags, SocketType, sockopt,
};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::net::{IpAddr, SocketAddr, SocketAddrV6};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::time::Duration;
use vela_host::{Module, RegistrationError, Registry, Typed};
use vela_sys::{poller, socket};
use vela_vm::{Array, ArrayBuffer, Cx, JsString, JsValue, Throw, TypedArray};

/// What happened to a stream: the first number `nextEvent` gives (`EventKind` in
/// vela/stream_wrap.ts).
#[derive(Clone, Copy)]
enum Told {
    /// So many bytes came, or an error or the end.
    Read(i32),
    /// Bytes may be read, into the memory its user gave.
    Readable,
    /// A connection came: an error, or the id of its stream.
    Connection(Result<u32, i32>),
    Connected(i32),
    /// The first write that waited is over.
    Wrote(i32),
    ShutDown(i32),
}

// What a stream does and is.
const READING: u16 = 1;
const LISTENING: u16 = 1 << 1;
const CONNECTING: u16 = 1 << 2;
/// `shutdown` was asked for and waits for the writes.
const SHUTTING: u16 = 1 << 3;
/// The loop does not wait for what it reads or listens for.
const UNREFED: u16 = 1 << 4;
const READABLE: u16 = 1 << 5;
const WRITABLE: u16 = 1 << 6;
/// Reads go into its user's memory.
const USER_MEMORY: u16 = 1 << 7;
const PIPE: u16 = 1 << 8;
/// It is in `Net::fed`.
const FED: u16 = 1 << 9;
/// An HTTP parser takes its reads from `Net::space`.
const CONSUMED: u16 = 1 << 10;
/// Descriptors go through it with the bytes.
const IPC: u16 = 1 << 11;

/// Bytes the kernel did not take yet.
struct Waiting {
    bytes: Vec<u8>,
    written: usize,
    /// It goes with the first of them.
    passed: Option<OwnedFd>,
}

#[derive(Default)]
struct Stream {
    fd: Option<OwnedFd>,
    is: u16,
    /// An error libuv tells of at the next call, or when the loop goes round.
    delayed: i32,
    waiting: VecDeque<Waiting>,
    /// The descriptors that came with what was read.
    received: VecDeque<OwnedFd>,
    /// A listening pipe's file, which goes with it.
    path: Option<String>,
    /// What the poller was told last.
    watched: (bool, bool),
}

/// The error of a call as libuv numbers it, which is below 0.
fn code(error: Errno) -> i32 {
    uv_error(error.raw_os_error()).0
}

fn io_code(error: &io::Error) -> i32 {
    uv_error(error.raw_os_error().unwrap_or(EINVAL)).0
}

fn status(result: rustix::io::Result<()>) -> i32 {
    result.map_or_else(code, |()| 0)
}

pub(crate) fn uv_errno(error: &io::Error) -> f64 {
    f64::from(io_code(error))
}

const UV_EOF: i32 = -4095;
const FLAG_IPV6_ONLY: u32 = 1;
const FLAG_REUSE_PORT: u32 = 2;
/// The most one read takes, and the most reads one report of the poller leads to, as libuv's.
const READ_SIZE: usize = 64 * 1024;
const MAX_READS: u8 = 32;
/// How often streams that need no poll are served before the loop goes on, as libuv's.
const MAX_ROUNDS: u8 = 8;
/// The most pieces one call writes.
const MAX_PIECES: usize = 1024;

fn new_socket(family: AddressFamily) -> rustix::io::Result<OwnedFd> {
    let fd = rustix::net::socket(family, SocketType::STREAM, None)?;
    prepare(fd.as_fd())?;
    Ok(fd)
}

fn prepare(fd: BorrowedFd<'_>) -> rustix::io::Result<()> {
    rustix::io::fcntl_setfd(fd, rustix::io::FdFlags::CLOEXEC)?;
    rustix::io::ioctl_fionbio(fd, true)
}

/// `uv_guess_handle`, as Node numbers what it finds: TCP, TTY, UDP, FILE, PIPE, UNKNOWN.
pub(crate) fn handle_type(fd: i32) -> u8 {
    use rustix::fs::FileType;
    const UNKNOWN: u8 = 5;
    if vela_sys::tty::is_terminal(fd) {
        return 1;
    }
    let Ok(fd) = vela_sys::fs::duplicate(fd) else { return UNKNOWN };
    let Ok(stat) = rustix::fs::fstat(&fd) else { return UNKNOWN };
    match FileType::from_raw_mode(stat.st_mode) {
        FileType::RegularFile | FileType::CharacterDevice => 3,
        FileType::Fifo => 4,
        FileType::Socket => {
            match (sockopt::socket_type(&fd), socket::family(fd.as_fd())) {
                (Ok(SocketType::STREAM), Ok(libc::AF_INET | libc::AF_INET6)) => 0,
                (Ok(SocketType::STREAM), Ok(libc::AF_UNIX)) => 4,
                (Ok(SocketType::DGRAM), Ok(libc::AF_INET | libc::AF_INET6)) => 2,
                _ => UNKNOWN,
            }
        }
        _ => UNKNOWN,
    }
}

/// `uv_ip4_addr` and `uv_ip6_addr`.
pub(crate) fn address(host: &str, port: f64) -> Result<SocketAddr, i32> {
    let port = port as u16;
    let (ip, scope) = host.split_once('%').unwrap_or((host, ""));
    match ip.parse::<IpAddr>() {
        Ok(IpAddr::V6(ip)) => Ok(SocketAddrV6::new(ip, port, 0, socket::scope(scope)).into()),
        Ok(ip) if scope.is_empty() => Ok((ip, port).into()),
        _ => Err(uv_error(EINVAL).0),
    }
}

fn family(address: &SocketAddr) -> AddressFamily {
    if address.is_ipv6() { AddressFamily::INET6 } else { AddressFamily::INET }
}

impl Stream {
    fn does(&self, flags: u16) -> bool {
        self.is & flags != 0
    }

    fn set(&mut self, flags: u16, on: bool) {
        if on { self.is |= flags } else { self.is &= !flags }
    }

    /// Whether the loop waits for it: for a request always, else unless it was told not to.
    fn holds(&self) -> bool {
        self.does(CONNECTING | SHUTTING) || !self.waiting.is_empty() || self.does(READING | LISTENING) && !self.does(UNREFED)
    }

    fn fd(&self) -> Result<BorrowedFd<'_>, i32> {
        self.fd.as_ref().map(AsFd::as_fd).ok_or(uv_error(libc::EBADF).0)
    }

    /// Its descriptor, made when it has none.
    fn socket(&mut self, family: AddressFamily) -> Result<BorrowedFd<'_>, i32> {
        if self.fd.is_none() {
            self.fd = Some(new_socket(family).map_err(code)?);
        }
        self.fd()
    }

    fn bind(&mut self, address: SocketAddr, flags: u32) -> Result<(), i32> {
        let only = flags & FLAG_IPV6_ONLY != 0;
        if only && !address.is_ipv6() {
            return Err(uv_error(EINVAL).0);
        }
        let fd = self.socket(family(&address))?;
        sockopt::set_socket_reuseaddr(fd, true).map_err(code)?;
        if flags & FLAG_REUSE_PORT != 0 {
            #[cfg(target_os = "linux")]
            sockopt::set_socket_reuseport(fd, true).map_err(code)?;
            #[cfg(not(target_os = "linux"))]
            return Err(uv_error(libc::ENOTSUP).0);
        }
        if address.is_ipv6() {
            sockopt::set_ipv6_v6only(fd, only).map_err(code)?;
        }
        self.delayed = match rustix::net::bind(fd, &address) {
            Ok(()) => 0,
            // Told by the next call.
            Err(error @ Errno::ADDRINUSE) => code(error),
            Err(Errno::AFNOSUPPORT) => return Err(uv_error(EINVAL).0),
            Err(error) => return Err(code(error)),
        };
        Ok(())
    }

    fn bind_path(&mut self, path: String) -> Result<(), i32> {
        if self.fd.is_some() {
            return Err(uv_error(EINVAL).0);
        }
        let fd = self.socket(AddressFamily::UNIX)?;
        if let Err(error) = socket::bind_path(fd, path.as_bytes()) {
            self.fd = None;
            // As `uv_pipe_bind`: a directory that is not there.
            let error = if error.raw_os_error() == Some(libc::ENOENT) { libc::EACCES } else { error.raw_os_error().unwrap_or(EINVAL) };
            return Err(uv_error(error).0);
        }
        self.path = Some(path);
        Ok(())
    }

    fn listen(&mut self, backlog: i32) -> Result<(), i32> {
        if self.delayed != 0 {
            return Err(self.delayed);
        }
        if self.fd.is_none() && self.does(PIPE) {
            return Err(uv_error(EINVAL).0);
        }
        let fd = self.socket(AddressFamily::INET)?;
        rustix::net::listen(fd, backlog).map_err(code)?;
        self.set(LISTENING, true);
        Ok(())
    }

    /// Whether the loop has to tell the outcome without waiting for the kernel.
    fn connect(&mut self, address: SocketAddr) -> Result<bool, i32> {
        if self.does(CONNECTING) {
            return Err(uv_error(libc::EALREADY).0);
        }
        if self.delayed == 0 {
            let fd = self.socket(family(&address))?;
            match rustix::net::connect(fd, &address) {
                Ok(()) | Err(Errno::INPROGRESS | Errno::INTR) => {}
                // Told when the loop goes round, as on other systems.
                Err(error @ Errno::CONNREFUSED) => self.delayed = code(error),
                Err(error) => return Err(code(error)),
            }
        }
        self.set(CONNECTING | READABLE | WRITABLE, true);
        Ok(self.delayed != 0)
    }

    fn connect_path(&mut self, path: &str) -> Result<bool, i32> {
        if self.does(CONNECTING) {
            return Err(uv_error(libc::EALREADY).0);
        }
        let fd = self.socket(AddressFamily::UNIX)?;
        let connected = socket::connect_path(fd, path.as_bytes());
        if let Err(error) = connected
            && error.raw_os_error() != Some(libc::EINPROGRESS)
        {
            self.delayed = io_code(&error);
        }
        self.set(CONNECTING | READABLE | WRITABLE, true);
        Ok(self.delayed != 0)
    }

    /// The outcome of the connection it made, unless there is none yet.
    fn connected(&mut self) -> Option<i32> {
        let result = match std::mem::take(&mut self.delayed) {
            0 => match sockopt::socket_error(self.fd().ok()?) {
                Ok(Err(Errno::INPROGRESS)) => return None,
                Ok(result) => status(result),
                Err(error) => code(error),
            },
            error => error,
        };
        self.set(CONNECTING, false);
        Some(result)
    }

    fn read(&mut self, into: &mut [u8]) -> i32 {
        loop {
            let read = match &self.fd {
                Some(fd) if self.is & IPC != 0 => receive(fd.as_fd(), into, &mut self.received),
                Some(fd) => rustix::io::read(fd, &mut *into),
                None => return uv_error(libc::EBADF).0,
            };
            return match read {
                Ok(0) => {
                    self.set(READING, false);
                    UV_EOF
                }
                Ok(read) => read as i32,
                Err(Errno::INTR) => continue,
                Err(Errno::AGAIN) => 0,
                Err(error) => {
                    self.set(READING | READABLE | WRITABLE, false);
                    code(error)
                }
            };
        }
    }

    /// Writes what the kernel takes of `pieces` now, which are then what is left of them: how many
    /// bytes, or an error when it took none. `passed` goes with the first, and is `None` once it did.
    fn write_now(&self, pieces: &mut &mut [IoSlice<'_>], passed: &mut Option<OwnedFd>) -> Result<usize, i32> {
        let fd = self.fd()?;
        let mut written = 0;
        // An empty write is still one: it tells of a broken pipe.
        loop {
            let some = &pieces[..pieces.len().min(MAX_PIECES)];
            let sent = match passed {
                Some(passed) => send_with(fd, some, passed.as_fd()),
                None => rustix::io::writev(fd, some),
            };
            match sent {
                Ok(took) => {
                    *passed = None;
                    written += took;
                    IoSlice::advance_slices(pieces, took);
                    if pieces.is_empty() || took == 0 {
                        return Ok(written);
                    }
                }
                // macOS gives the latter for a socket its other end is closing: the next try tells.
                Err(Errno::INTR | Errno::PROTOTYPE) => {}
                Err(Errno::AGAIN | Errno::NOBUFS) => return Ok(written),
                // The next write tells.
                Err(_) if written > 0 => return Ok(written),
                Err(error) => return Err(code(error)),
            }
        }
    }

    /// Writes `pieces`, keeping what the kernel does not take: twice how many bytes they are, plus
    /// one when some are kept, or an error.
    fn write(&mut self, mut pieces: &mut [IoSlice<'_>], mut passed: Option<OwnedFd>) -> f64 {
        let total: usize = pieces.iter().map(|piece| piece.len()).sum();
        if self.fd.is_none() {
            return f64::from(uv_error(libc::EBADF).0);
        }
        if !self.does(WRITABLE) {
            return f64::from(uv_error(libc::EPIPE).0);
        }
        let written = if self.does(CONNECTING) || !self.waiting.is_empty() {
            0
        } else {
            match self.write_now(&mut pieces, &mut passed) {
                Ok(written) => written,
                Err(error) => return f64::from(error),
            }
        };
        if written == total && !self.does(CONNECTING) && self.waiting.is_empty() {
            return total as f64 * 2.0;
        }
        let mut bytes = Vec::with_capacity(total - written);
        for piece in pieces.iter() {
            bytes.extend_from_slice(piece);
        }
        self.waiting.push_back(Waiting { bytes, written: 0, passed });
        total as f64 * 2.0 + 1.0
    }

    /// Goes on with the first write that waits: its outcome, once it has one.
    fn go_on(&mut self) -> Option<i32> {
        let mut first = self.waiting.pop_front()?;
        let mut pieces = [IoSlice::new(&first.bytes[first.written..])];
        match self.write_now(&mut &mut pieces[..], &mut first.passed) {
            Ok(written) => {
                first.written += written;
                if first.written < first.bytes.len() {
                    self.waiting.push_front(first);
                    return None;
                }
                Some(0)
            }
            Err(error) => Some(error),
        }
    }

    fn queued(&self) -> usize {
        self.waiting.iter().map(|waiting| waiting.bytes.len() - waiting.written).sum()
    }

    /// Has the poller watch for what it does.
    fn watch(&mut self, id: u32) {
        let watched = (self.does(READING | LISTENING), self.does(CONNECTING) || !self.waiting.is_empty());
        if let Some(fd) = &self.fd
            && watched != self.watched
        {
            self.watched = watched;
            if poller::watch(fd.as_raw_fd(), id, watched.0, watched.1).is_err() {
                self.watched = (false, false);
            }
        }
    }
}

/// Reads bytes and the descriptors that came with them.
fn receive(fd: BorrowedFd<'_>, into: &mut [u8], received: &mut VecDeque<OwnedFd>) -> rustix::io::Result<usize> {
    // As many as libuv has room for.
    let mut space = [const { MaybeUninit::uninit() }; rustix::cmsg_space!(ScmRights(64))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let read = rustix::net::recvmsg(fd, &mut [IoSliceMut::new(into)], &mut control, RecvFlags::empty())?.bytes;
    for message in control.drain() {
        if let RecvAncillaryMessage::ScmRights(descriptors) = message {
            for descriptor in descriptors {
                rustix::io::fcntl_setfd(&descriptor, rustix::io::FdFlags::CLOEXEC)?;
                received.push_back(descriptor);
            }
        }
    }
    Ok(read)
}

/// Writes bytes and a descriptor with them.
fn send_with(fd: BorrowedFd<'_>, pieces: &[IoSlice<'_>], passed: BorrowedFd<'_>) -> rustix::io::Result<usize> {
    let mut space = [const { MaybeUninit::uninit() }; rustix::cmsg_space!(ScmRights(1))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    let descriptors = [passed];
    control.push(SendAncillaryMessage::ScmRights(&descriptors));
    rustix::net::sendmsg(fd, pieces, &mut control, SendFlags::empty())
}

/// Something to look at.
#[derive(Clone, Copy)]
enum Due {
    Read(u32),
    Write(u32),
    /// What needs no poll: an outcome known at once, a shutdown.
    Fed(u32),
}

struct Net {
    streams: Handles<Stream>,
    due: VecDeque<Due>,
    fed: Vec<u32>,
    rounds: u8,
    /// The stream whose read filled the memory, and how many more it has.
    more: Option<(u32, u8)>,
    /// How many streams the loop waits for.
    held: usize,
    /// Those closed, whose callbacks wait for the closing phase.
    closing: usize,
    /// Given up for a moment when there are no descriptors left, to refuse a connection.
    spare: Option<OwnedFd>,
    space: Vec<u8>,
    /// How much of it the last read that is consumed filled.
    kept: usize,
}

thread_local! {
    static NET: RefCell<Net> = const { RefCell::new(Net {
        streams: Handles::new(),
        due: VecDeque::new(),
        fed: Vec::new(),
        rounds: 0,
        more: None,
        held: 0,
        closing: 0,
        spare: None,
        space: Vec::new(),
        kept: 0,
    }) };
}

impl Net {
    /// `f` on stream `id`, after which the loop and the poller know what it does.
    fn with<R>(&mut self, id: u32, f: impl FnOnce(&mut Stream) -> R) -> Option<R> {
        let stream = self.streams.get(id)?;
        let held = usize::from(stream.holds());
        let result = f(stream);
        self.held = self.held + usize::from(stream.holds()) - held;
        stream.watch(id);
        Some(result)
    }

    /// Has the loop serve stream `id` without waiting for the kernel.
    fn feed(&mut self, id: u32) {
        if let Some(stream) = self.streams.get(id)
            && !stream.does(FED)
        {
            stream.set(FED, true);
            self.fed.push(id);
        }
    }

    fn accept(&mut self, id: u32) -> Option<Result<u32, i32>> {
        let stream = self.streams.get(id)?;
        let kind = stream.is & PIPE;
        let fd = stream.fd().ok()?;
        match rustix::net::accept(fd) {
            Ok(accepted) => {
                if let Err(error) = prepare(accepted.as_fd()) {
                    return Some(Err(code(error)));
                }
                let stream = Stream { fd: Some(accepted), is: kind | READABLE | WRITABLE, ..Stream::default() };
                Some(Ok(self.streams.insert(stream)))
            }
            Err(Errno::AGAIN | Errno::INTR | Errno::CONNABORTED) => None,
            // libuv's trick: take the connection with the spare descriptor and close it, for else
            // the loop would be told of it without end.
            Err(Errno::MFILE | Errno::NFILE) if self.spare.take().is_some() => {
                while rustix::net::accept(fd).is_ok() {}
                self.spare = open_spare();
                None
            }
            Err(error) => Some(Err(code(error))),
        }
    }

    fn next(&mut self) -> Option<(u32, Told)> {
        loop {
            if let Some((id, left)) = self.more.take()
                && let Some(told) = self.read(id, left)
            {
                return Some((id, told));
            }
            let Some(due) = self.due.pop_front() else {
                if self.fed.is_empty() || self.rounds == MAX_ROUNDS {
                    return None;
                }
                self.rounds += 1;
                self.due.extend(self.fed.drain(..).map(Due::Fed));
                continue;
            };
            let (Due::Read(id) | Due::Write(id) | Due::Fed(id)) = due;
            let Some(stream) = self.streams.get(id) else { continue };
            if let Due::Fed(_) = due {
                stream.set(FED, false);
            }
            let told = if stream.does(CONNECTING) {
                self.with(id, Stream::connected).flatten().map(Told::Connected)
            } else {
                match due {
                    Due::Read(_) if stream.does(LISTENING) => self.accept(id).map(Told::Connection),
                    Due::Read(_) => self.read(id, MAX_READS),
                    _ if !stream.waiting.is_empty() => self.with(id, Stream::go_on).flatten().map(Told::Wrote),
                    _ => self.with(id, shut_down).flatten().map(Told::ShutDown),
                }
            };
            if let Some(told) = told {
                // The bytes written may have been the last a shutdown waits for.
                if self.streams.get(id).is_some_and(|stream| stream.does(SHUTTING) && stream.waiting.is_empty()) {
                    self.feed(id);
                }
                return Some((id, told));
            }
        }
    }

    fn read(&mut self, id: u32, left: u8) -> Option<Told> {
        let stream = self.streams.get(id)?;
        if !stream.does(READING) {
            return None;
        }
        if stream.does(USER_MEMORY) && !stream.does(CONSUMED) {
            return Some(Told::Readable);
        }
        let mut space = std::mem::take(&mut self.space);
        space.resize(READ_SIZE, 0);
        let read = self.with(id, |stream| stream.read(&mut space))?;
        self.space = space;
        if read == READ_SIZE as i32 && left > 1 {
            self.more = Some((id, left - 1));
        }
        (read != 0).then_some(Told::Read(read))
    }

    /// Takes stream `id` out.
    fn remove(&mut self, id: u32) -> Option<Stream> {
        let stream = self.streams.remove(id)?;
        self.held -= usize::from(stream.holds());
        Some(stream)
    }
}

fn shut_down(stream: &mut Stream) -> Option<i32> {
    if !stream.does(SHUTTING) {
        return None;
    }
    stream.set(SHUTTING, false);
    Some(match stream.fd() {
        Ok(fd) => status(rustix::net::shutdown(fd, rustix::net::Shutdown::Write)),
        Err(error) => error,
    })
}

fn open_spare() -> Option<OwnedFd> {
    std::fs::File::open("/").ok().map(OwnedFd::from)
}

/// The loop's poll phase begins, after the poller looked: whether streams are due. `slept`: the
/// loop waited for what the poller found, which was not there before.
pub fn begin(slept: bool) -> bool {
    let mut events = 0;
    let due = NET.with_borrow_mut(|net| {
        net.rounds = 0;
        let fed = net.fed.drain(..).map(Due::Fed);
        net.due.extend(fed);
        while let Some(event) = poller::next() {
            events += 1;
            if event.readable {
                net.due.push_back(Due::Read(event.token));
            }
            if event.writable {
                net.due.push_back(Due::Write(event.token));
            }
        }
        !net.due.is_empty() || net.more.is_some() || process_wrap::due()
    });
    if events > 0 {
        vela_host::count_loop(|metrics| {
            metrics.events += events;
            metrics.waiting += if slept { 0 } else { events };
        });
    }
    due
}

/// Whether streams are due without a poll, or closed ones wait for their callbacks, so that the
/// loop may not sleep.
pub fn wakes() -> bool {
    NET.with_borrow(|net| net.closing > 0 || !net.fed.is_empty() || !net.due.is_empty() || net.more.is_some()) || process_wrap::due()
}

/// `f` on the bytes read last for a stream that is consumed.
pub(crate) fn with_read<R>(f: impl FnOnce(&[u8]) -> R) -> R {
    NET.with_borrow(|net| f(&net.space[..net.kept]))
}

/// Whether streams or child processes keep the loop going.
pub fn alive() -> bool {
    NET.with_borrow(|net| net.held > 0 || net.closing > 0) || process_wrap::alive()
}

/// Tells a report of each stream.
pub(crate) fn walk(walk: &mut Walk) {
    NET.with_borrow_mut(|net| {
        net.streams.for_each_mut(|stream| {
            let active = stream.does(READING | LISTENING | CONNECTING | SHUTTING) || !stream.waiting.is_empty();
            let kind = if stream.does(PIPE) { "pipe" } else { "tcp" };
            if walk.leaves_out(stream.fd.as_ref().map(AsRawFd::as_raw_fd)) {
                return;
            }
            walk.handle(kind, active, !stream.does(UNREFED), std::ptr::from_ref(stream).addr(), |walk| {
                walk.socket(stream.fd.as_ref().map(AsFd::as_fd), stream.does(LISTENING));
                walk.number("writeQueueSize", stream.queued());
                walk.number("readable", stream.does(READABLE));
                walk.number("writable", stream.does(WRITABLE));
            });
        });
    });
}

/// Gives stream `id` this end of a pair of sockets, as `uv_spawn` does for a child's streams.
pub(crate) fn give(id: u32, fd: OwnedFd) {
    NET.with_borrow_mut(|net| {
        net.with(id, |stream| {
            stream.fd = Some(fd);
            stream.set(READABLE | WRITABLE, true);
        })
    });
}

/// Whether some were closed, whose callbacks the closing phase makes.
pub fn closing() -> bool {
    NET.with_borrow(|net| net.closing > 0)
}

pub(crate) fn family_name(address: &SocketAddr) -> String {
    if address.is_ipv6() { "IPv6" } else { "IPv4" }.to_string()
}

/// `f` on the stream, for a call that gives 0 or an error.
fn call(id: f64, f: impl FnOnce(&mut Stream) -> Result<(), i32>) -> f64 {
    let result = NET.with_borrow_mut(|net| net.with(id as u32, f));
    f64::from(result.unwrap_or(Err(uv_error(libc::EBADF).0)).err().unwrap_or(0))
}

/// As [call], for one that says whether the loop has to serve the stream at once.
fn call_and_feed(id: f64, f: impl FnOnce(&mut Stream) -> Result<bool, i32>) -> f64 {
    NET.with_borrow_mut(|net| match net.with(id as u32, f) {
        Some(Ok(feed)) => {
            if feed {
                net.feed(id as u32);
            }
            0.0
        }
        Some(Err(error)) => f64::from(error),
        None => f64::from(uv_error(libc::EBADF).0),
    })
}

/// Sets an option, which a stream without a descriptor has none of.
fn option(id: f64, set: impl FnOnce(BorrowedFd<'_>) -> rustix::io::Result<()>) -> f64 {
    call(id, |stream| set(stream.fd()?).map_err(code))
}

pub(crate) type Name = (f64, String, String, f64);

/// What `getsockname`, `getpeername` and a datagram's `rinfo` say of an address, as Node's
/// `AddressToJS`: an IPv6 address of one interface names it after a `%`.
pub(crate) fn named(address: SocketAddr) -> Name {
    let ip = match address {
        SocketAddr::V6(v6) if v6.scope_id() != 0 => {
            let scope = v6.scope_id();
            format!("{}%{}", v6.ip(), socket::scope_name(scope).unwrap_or_else(|| scope.to_string()))
        }
        _ => address.ip().to_string(),
    };
    (0.0, ip, family_name(&address), f64::from(address.port()))
}

fn name(id: f64, of: impl FnOnce(BorrowedFd<'_>) -> rustix::io::Result<Option<SocketAddr>>) -> Name {
    let found = NET.with_borrow_mut(|net| {
        let stream = net.streams.get(id as u32).ok_or(uv_error(libc::EBADF).0)?;
        if stream.delayed != 0 {
            return Err(stream.delayed);
        }
        of(stream.fd().map_err(|_| uv_error(EINVAL).0)?).map_err(code)
    });
    match found {
        Ok(Some(address)) => named(address),
        Ok(None) => (0.0, String::new(), String::new(), 0.0),
        Err(error) => (f64::from(error), String::new(), String::new(), 0.0),
    }
}

/// How `writeString` and `writev` encode (`Encoding` in vela/stream_wrap.ts).
const LATIN1: f64 = 0.0;
const UCS2: f64 = 2.0;

/// Appends `text` to `out`, encoded.
fn encode(cx: &Cx<'_>, text: JsString, encoding: f64, out: &mut Vec<u8>) -> Result<(), Throw> {
    if encoding == UCS2 {
        out.extend(cx.units(text)?.iter().flat_map(|unit| unit.to_le_bytes()));
        return Ok(());
    }
    // ASCII is itself in both encodings.
    let direct = cx.with_latin1(text, |bytes| {
        let direct = encoding == LATIN1 || bytes.is_ascii();
        if direct {
            out.extend_from_slice(bytes);
        }
        direct
    })?;
    if direct == Some(true) {
        return Ok(());
    }
    if encoding == LATIN1 {
        out.extend(cx.units(text)?.iter().map(|&unit| unit as u8));
        return Ok(());
    }
    let from = out.len();
    out.resize(from + cx.utf8_len(text)?, 0);
    let written = cx.write_utf8(text, &mut out[from..])?;
    out.truncate(from + written);
    Ok(())
}

fn write(id: f64, pieces: &mut [IoSlice<'_>]) -> f64 {
    write_with(id, pieces, None)
}

fn write_with(id: f64, pieces: &mut [IoSlice<'_>], passed: Option<OwnedFd>) -> f64 {
    NET.with_borrow_mut(|net| net.with(id as u32, |stream| stream.write(pieces, passed)))
        .unwrap_or(f64::from(uv_error(libc::EBADF).0))
}

fn write_string(cx: &mut Cx, id: f64, text: JsValue, encoding: f64) -> Result<f64, Throw> {
    let Some(text) = cx.as_string(text)? else {
        return Ok(f64::from(uv_error(EINVAL).0));
    };
    // Most need no copy.
    let written = cx.with_latin1(text, |bytes| {
        (encoding == LATIN1 || encoding != UCS2 && bytes.is_ascii()).then(|| write(id, &mut [IoSlice::new(bytes)]))
    })?;
    if let Some(Some(written)) = written {
        return Ok(written);
    }
    let mut bytes = Vec::new();
    encode(cx, text, encoding, &mut bytes)?;
    Ok(write(id, &mut [IoSlice::new(&bytes)]))
}

/// Writes `chunks`: byte arrays, or with `encoded` each chunk followed by its encoding.
fn write_all(cx: &mut Cx, id: f64, chunks: Array, encoded: bool) -> Result<f64, Throw> {
    enum Piece {
        Bytes(TypedArray<u8>),
        /// Up to here in `text`.
        Text(usize),
    }
    let step = if encoded { 2 } else { 1 };
    let mut pieces = Vec::with_capacity(cx.len(chunks)? / step);
    let mut text = Vec::new();
    for at in (0..cx.len(chunks)?).step_by(step) {
        let chunk = cx.index(chunks, at)?;
        if let Some(string) = cx.as_string(chunk)? {
            let encoding = cx.index(chunks, at + 1)?;
            let encoding = cx.as_number(encoding)?.unwrap_or(1.0);
            encode(cx, string, encoding, &mut text)?;
            pieces.push(Piece::Text(text.len()));
        } else if let Some(bytes) = cx.as_typed_array::<u8>(chunk)? {
            pieces.push(Piece::Bytes(bytes));
        }
    }
    let mut from = 0;
    let mut slices = Vec::with_capacity(pieces.len());
    for piece in &pieces {
        slices.push(IoSlice::new(match *piece {
            Piece::Bytes(bytes) => cx.slice(bytes)?,
            Piece::Text(to) => &text[std::mem::replace(&mut from, to)..to],
        }));
    }
    Ok(write(id, &mut slices))
}

/// The chunks `write_all` takes, as one.
fn joined(cx: &mut Cx, chunks: Array, encoded: bool) -> Result<Typed<u8>, Throw> {
    let mut bytes = Vec::new();
    for at in (0..cx.len(chunks)?).step_by(if encoded { 2 } else { 1 }) {
        let chunk = cx.index(chunks, at)?;
        if let Some(string) = cx.as_string(chunk)? {
            let encoding = cx.index(chunks, at + 1)?;
            let encoding = cx.as_number(encoding)?.unwrap_or(1.0);
            encode(cx, string, encoding, &mut bytes)?;
        } else if let Some(chunk) = cx.as_typed_array::<u8>(chunk)? {
            bytes.extend_from_slice(cx.slice(chunk)?);
        }
    }
    Ok(Typed(bytes))
}

fn register(module: &mut Module<'_>) -> Result<(), RegistrationError> {
    module.function("joined", joined)?;
    module.function("open", |_: &mut Cx, kind: f64| -> f64 {
        let is = match kind as u8 {
            1 => PIPE,
            2 => PIPE | IPC,
            _ => 0,
        };
        NET.with_borrow_mut(|net| f64::from(net.streams.insert(Stream { is, ..Stream::default() })))
    })?;
    // `uv_tcp_open` and `uv_pipe_open`.
    module.function("adopt", |cx: &mut Cx, id: f64, fd: f64| -> Result<f64, Throw> {
        check_adopt(cx, fd as i32)?;
        Ok(call(id, |stream| {
            // It may be its own: a pipe that was bound.
            if stream.fd.as_ref().is_none_or(|own| own.as_raw_fd() != fd as i32) {
                stream.fd = Some(socket::adopt(fd as i32).map_err(|error| io_code(&error))?);
            }
            rustix::io::ioctl_fionbio(stream.fd()?, true).map_err(code)?;
            stream.set(READABLE | WRITABLE, true);
            Ok(())
        }))
    })?;
    module.function("bind", |cx: &mut Cx, id: f64, host: String, port: f64, flags: f64| -> Result<f64, Throw> {
        check(cx, Scope::Net, "")?;
        Ok(call(id, |stream| stream.bind(address(&host, port)?, flags as u32)))
    })?;
    module.function("bindPath", |cx: &mut Cx, id: f64, path: String| -> Result<f64, Throw> {
        check(cx, Scope::Net, &path)?;
        Ok(call(id, |stream| stream.bind_path(path)))
    })?;
    module.function("listen", |cx: &mut Cx, id: f64, backlog: f64| -> Result<f64, Throw> {
        check(cx, Scope::Net, "")?;
        NET.with_borrow_mut(|net| {
            if net.spare.is_none() {
                net.spare = open_spare();
            }
        });
        Ok(call(id, |stream| stream.listen(backlog as i32)))
    })?;
    module.function("connect", |cx: &mut Cx, id: f64, host: String, port: f64| -> Result<f64, Throw> {
        check(cx, Scope::Net, &host)?;
        Ok(call_and_feed(id, |stream| stream.connect(address(&host, port)?)))
    })?;
    module.function("connectPath", |cx: &mut Cx, id: f64, path: String| -> Result<f64, Throw> {
        check(cx, Scope::Net, &path)?;
        Ok(call_and_feed(id, |stream| stream.connect_path(&path)))
    })?;
    module.function("readStart", |_: &mut Cx, id: f64, into_memory: bool| -> f64 {
        call(id, |stream| {
            if !stream.does(READABLE) {
                return Err(uv_error(libc::ENOTCONN).0);
            }
            stream.set(READING, true);
            stream.set(USER_MEMORY, into_memory);
            Ok(())
        })
    })?;
    module.function("readStop", |_: &mut Cx, id: f64| -> f64 {
        call(id, |stream| {
            stream.set(READING, false);
            Ok(())
        })
    })?;
    // The bytes that came, into the memory its user gave.
    module.function("readInto", |cx: &mut Cx, id: f64, into: TypedArray<u8>| -> Result<f64, Throw> {
        let into = cx.slice_mut(into)?;
        Ok(NET.with_borrow_mut(|net| net.with(id as u32, |stream| stream.read(into))).map_or(0.0, f64::from))
    })?;
    module.function("writeBuffer", |cx: &mut Cx, id: f64, bytes: TypedArray<u8>| -> Result<f64, Throw> {
        Ok(write(id, &mut [IoSlice::new(cx.slice(bytes)?)]))
    })?;
    // As `writeBuffer`, with a descriptor for who reads.
    module.function("writePassing", |cx: &mut Cx, id: f64, bytes: TypedArray<u8>, fd: f64| -> Result<f64, Throw> {
        Ok(match vela_sys::fs::duplicate(fd as i32) {
            Ok(passed) => write_with(id, &mut [IoSlice::new(cx.slice(bytes)?)], Some(passed)),
            Err(error) => uv_errno(&error),
        })
    })?;
    // The next descriptor that came with what was read: its type (`handle_type`), or -1 for none, and the
    // stream made of it, or 0 when it is closed for it is no stream.
    module.function("receive", |_: &mut Cx, id: f64| -> (f64, f64) {
        NET.with_borrow_mut(|net| {
            let Some(fd) = net.streams.get(id as u32).and_then(|stream| stream.received.pop_front()) else { return (-1.0, 0.0) };
            let kind = handle_type(fd.as_raw_fd());
            let is = match kind {
                0 => 0,
                4 => PIPE,
                _ => return (f64::from(kind), 0.0),
            };
            let _ = rustix::io::ioctl_fionbio(&fd, true);
            let id = net.streams.insert(Stream { fd: Some(fd), is: is | READABLE | WRITABLE, ..Stream::default() });
            (f64::from(kind), f64::from(id))
        })
    })?;
    module.function("writeString", write_string)?;
    module.function("writev", write_all)?;
    module.function("shutdown", |_: &mut Cx, id: f64| -> f64 {
        call_and_feed(id, |stream| {
            if !stream.does(WRITABLE) || stream.fd.is_none() {
                return Err(uv_error(libc::ENOTCONN).0);
            }
            stream.set(WRITABLE, false);
            stream.set(SHUTTING, true);
            Ok(stream.waiting.is_empty() && !stream.does(CONNECTING))
        })
    })?;
    // Closes the descriptor; the closing phase makes the callbacks. With `reset` the other end is
    // told that the connection broke.
    module.function("close", |_: &mut Cx, id: f64, reset: bool| -> f64 {
        NET.with_borrow_mut(|net| {
            if reset {
                let Some(stream) = net.streams.get(id as u32) else { return f64::from(uv_error(libc::EBADF).0) };
                // It would not be, and macOS would say so.
                if stream.does(SHUTTING) {
                    return f64::from(uv_error(EINVAL).0);
                }
                if let Ok(fd) = stream.fd()
                    && let Err(error) = sockopt::set_socket_linger(fd, Some(Duration::ZERO))
                    && !(cfg!(target_os = "macos") && error == Errno::INVAL)
                {
                    return f64::from(code(error));
                }
            }
            let Some(stream) = net.remove(id as u32) else { return f64::from(uv_error(libc::EBADF).0) };
            if let Some(fd) = &stream.fd {
                poller::forget(fd.as_raw_fd());
            }
            if let Some(path) = &stream.path {
                let _ = std::fs::remove_file(path);
            }
            net.closing += 1;
            0.0
        })
    })?;
    // The callbacks of a closed one were made.
    module.function("closed", |_: &mut Cx| NET.with_borrow_mut(|net| net.closing -= 1))?;
    module.function("setRef", |_: &mut Cx, id: f64, refed: bool| -> f64 {
        call(id, |stream| {
            stream.set(UNREFED, !refed);
            Ok(())
        })
    })?;
    module.function("descriptor", |_: &mut Cx, id: f64| -> f64 {
        NET.with_borrow_mut(|net| net.streams.get(id as u32).and_then(|stream| Some(stream.fd.as_ref()?.as_raw_fd())))
            .map_or(-1.0, f64::from)
    })?;
    module.function("queued", |_: &mut Cx, id: f64| -> f64 {
        NET.with_borrow_mut(|net| net.streams.get(id as u32).map_or(0, |stream| stream.queued())) as f64
    })?;
    module.function("sockname", |_: &mut Cx, id: f64| -> Name {
        name(id, |fd| Ok(SocketAddr::try_from(rustix::net::getsockname(fd)?).ok()))
    })?;
    module.function("peername", |_: &mut Cx, id: f64| -> Name {
        name(id, |fd| Ok(rustix::net::getpeername(fd)?.and_then(|address| SocketAddr::try_from(address).ok())))
    })?;
    module.function("setNoDelay", |_: &mut Cx, id: f64, on: bool| -> f64 {
        option(id, |fd| sockopt::set_tcp_nodelay(fd, on))
    })?;
    module.function("setKeepAlive", |_: &mut Cx, id: f64, on: bool, delay: f64, interval: f64, count: f64| -> f64 {
        if on && delay < 1.0 {
            // libuv refuses it, once the option is set.
            let failed = option(id, |fd| sockopt::set_socket_keepalive(fd, true));
            return if failed == 0.0 { f64::from(uv_error(EINVAL).0) } else { failed };
        }
        option(id, |fd| {
            sockopt::set_socket_keepalive(fd, on)?;
            if on {
                sockopt::set_tcp_keepidle(fd, Duration::from_secs(delay as u64))?;
                sockopt::set_tcp_keepintvl(fd, Duration::from_secs(interval as u64))?;
                sockopt::set_tcp_keepcnt(fd, count as u32)?;
            }
            Ok(())
        })
    })?;
    module.function("setTypeOfService", |_: &mut Cx, id: f64, value: f64| -> f64 {
        option(id, |fd| match SocketAddr::try_from(rustix::net::getsockname(fd)?) {
            Ok(address) if address.is_ipv6() => sockopt::set_ipv6_tclass(fd, value as u32),
            _ => sockopt::set_ip_tos(fd, value as u8),
        })
    })?;
    module.function("typeOfService", |_: &mut Cx, id: f64| -> f64 {
        let mut value = 0.0;
        let failed = option(id, |fd| {
            value = match SocketAddr::try_from(rustix::net::getsockname(fd)?) {
                Ok(address) if address.is_ipv6() => f64::from(sockopt::ipv6_tclass(fd)?),
                _ => f64::from(sockopt::ip_tos(fd)?),
            };
            Ok(())
        });
        if failed == 0.0 { value } else { failed }
    })?;
    // Who may use a pipe's file: 1 to read, 2 to write.
    module.function("setMode", |cx: &mut Cx, id: f64, mode: f64| -> Result<f64, Throw> {
        check(cx, Scope::Net, "")?;
        Ok(call(id, |stream| {
            use std::os::unix::fs::PermissionsExt;
            let path = stream.path.as_ref().ok_or(uv_error(libc::EBADF).0)?;
            let mut permissions = std::fs::metadata(path).map_err(|error| io_code(&error))?.permissions();
            let given = if mode as u32 & 1 != 0 { 0o444 } else { 0 } | if mode as u32 & 2 != 0 { 0o222 } else { 0 };
            permissions.set_mode(permissions.mode() | given);
            std::fs::set_permissions(path, permissions).map_err(|error| io_code(&error))
        }))
    })?;
    // Bytes the kernel holds for it. The HTTP agent looks before it uses a socket again, also
    // while the loop is blocked.
    module.function("hasPendingRead", |_: &mut Cx, id: f64| -> bool {
        NET.with_borrow_mut(|net| {
            let stream = net.streams.get(id as u32);
            stream.and_then(|stream| rustix::io::ioctl_fionread(stream.fd().ok()?).ok()).is_some_and(|bytes| bytes > 0)
        })
    })?;
    // The next thing that happened: `told` gets its kind (0: nothing more), the stream's id and an
    // outcome; the bytes read are the result. Children that ended come last, as in libuv: 8, the child's
    // id, what it returned and the signal.
    module.function("nextEvent", |cx: &mut Cx, told: TypedArray<i32>| -> Result<Option<ArrayBuffer>, Throw> {
        NET.with_borrow_mut(|net| {
            let (id, event) = match net.next() {
                Some((id, event)) => (id, Some(event)),
                None => {
                    if let Some((child, ended)) = process_wrap::next_ended()
                        && let [first, second, third, fourth, ..] = cx.slice_mut(told)?
                    {
                        (*first, *second, *third, *fourth) = (8, child as i32, ended.code, ended.signal);
                        return Ok(None);
                    }
                    (0, None)
                }
            };
            let (kind, outcome) = match event {
                None => (0, 0),
                Some(Told::Read(read)) => (1, read),
                Some(Told::Readable) => (2, 0),
                Some(Told::Connection(Ok(client))) => (3, client as i32),
                Some(Told::Connection(Err(error))) => (4, error),
                Some(Told::Connected(status)) => (5, status),
                Some(Told::Wrote(status)) => (6, status),
                Some(Told::ShutDown(status)) => (7, status),
            };
            if let [first, second, third, ..] = cx.slice_mut(told)? {
                (*first, *second, *third) = (kind, id as i32, outcome);
            }
            match event {
                Some(Told::Read(read)) if read > 0 => {
                    if net.streams.get(id).is_some_and(|stream| stream.does(CONSUMED)) {
                        net.kept = read as usize;
                        return Ok(None);
                    }
                    cx.new_array_buffer(&net.space[..read as usize]).map(Some)
                }
                _ => Ok(None),
            }
        })
    })?;
    // From now on, or no more, the bytes read stay here for an HTTP parser.
    module.function("consume", |_: &mut Cx, id: f64, on: bool| {
        NET.with_borrow_mut(|net| {
            if let Some(stream) = net.streams.get(id as u32) {
                stream.set(CONSUMED, on);
            }
        });
    })?;
    // A copy of what was read last for one that is consumed.
    module.function("lastRead", |cx: &mut Cx| -> Result<ArrayBuffer, Throw> {
        with_read(|bytes| cx.new_array_buffer(bytes))
    })?;
    module.function("isIP", |_: &mut Cx, input: String| -> f64 {
        match input.parse::<IpAddr>() {
            Ok(IpAddr::V4(_)) => 4.0,
            Ok(IpAddr::V6(_)) => 6.0,
            Err(_) => 0.0,
        }
    })?;
    Ok(())
}

pub(crate) fn install(registry: &mut Registry) {
    register(&mut registry.module("vela:node/net")).expect("vela:node/net registers once");
}
