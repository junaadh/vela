//! Starting a program with the descriptors it is to have, as libuv's `uv_spawn` does
//! (src/unix/process.c), and asking how it ended.

use std::ffi::{CString, c_char, c_int};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::ptr;

/// The program to start.
pub struct Program {
    pub file: Vec<u8>,
    /// With its own name first.
    pub args: Vec<Vec<u8>>,
    /// `NAME=value` each.
    pub env: Vec<Vec<u8>>,
    pub cwd: Option<Vec<u8>>,
    /// By the number each has in the program: a descriptor of this process, or below 0 none, which
    /// is `/dev/null` for the standard three.
    pub stdio: Vec<i32>,
    /// It gets a session of its own.
    pub detached: bool,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
}

/// How a program ended: what it returned, or the signal that ended it (else 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    pub code: i32,
    pub signal: i32,
}

/// Where a program is looked for whose environment has no `PATH`.
#[cfg(target_os = "macos")]
const DEFAULT_PATH: &[u8] = b"/usr/bin:/bin";
#[cfg(not(target_os = "macos"))]
const DEFAULT_PATH: &[u8] = b"/bin:/usr/bin";

fn c_string(bytes: &[u8]) -> io::Result<CString> {
    CString::new(bytes).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))
}

fn c_strings(all: &[Vec<u8>]) -> io::Result<Vec<CString>> {
    all.iter().map(|bytes| c_string(bytes)).collect()
}

/// The strings' addresses with a null after them, as `execve` takes them.
fn pointers(strings: &[CString]) -> Vec<*const c_char> {
    strings.iter().map(|string| string.as_ptr()).chain([ptr::null()]).collect()
}

/// What `execve` is tried with, in order.
fn candidates(program: &Program) -> io::Result<Vec<CString>> {
    if program.file.contains(&b'/') {
        return Ok(vec![c_string(&program.file)?]);
    }
    let path = program.env.iter().find_map(|pair| pair.strip_prefix(b"PATH=")).unwrap_or(DEFAULT_PATH);
    path.split(|&byte| byte == b':')
        .map(|dir| {
            // An empty one is the directory it starts in.
            let dir = if dir.is_empty() { b"." } else { dir };
            c_string(&[dir, b"/", &program.file].concat())
        })
        .collect()
}

/// All that the new process needs, made before it is: it may not allocate.
struct Prepared {
    candidates: Vec<CString>,
    args: Vec<*const c_char>,
    env: Vec<*const c_char>,
    cwd: Option<CString>,
    stdio: Vec<c_int>,
    detached: bool,
    uid: Option<u32>,
    gid: Option<u32>,
}

/// Starts `program`: its process id, or what kept it from running.
pub fn spawn(program: &Program) -> io::Result<i32> {
    let (args, env) = (c_strings(&program.args)?, c_strings(&program.env)?);
    let mut prepared = Prepared {
        candidates: candidates(program)?,
        args: pointers(&args),
        env: pointers(&env),
        cwd: program.cwd.as_deref().map(c_string).transpose()?,
        stdio: program.stdio.clone(),
        detached: program.detached,
        uid: program.uid,
        gid: program.gid,
    };
    #[cfg(target_os = "macos")]
    if let Some(started) = spawn_whole(&prepared) {
        return started;
    }
    // Closed by a program that runs; one that does not writes why.
    let (told, tell) = pipe()?;
    // SAFETY: between the fork and the end of the new process it only makes calls that are safe
    // there, with memory made before. No signal handler of this process runs in it, as they are
    // blocked until it has none.
    let pid = unsafe {
        let mut all: libc::sigset_t = std::mem::zeroed();
        let mut before: libc::sigset_t = std::mem::zeroed();
        libc::sigfillset(&raw mut all);
        libc::pthread_sigmask(libc::SIG_SETMASK, &raw const all, &raw mut before);
        let pid = libc::fork();
        if pid == 0 {
            become_program(&mut prepared, tell.as_raw_fd());
        }
        let failed = io::Error::last_os_error();
        libc::pthread_sigmask(libc::SIG_SETMASK, &raw const before, ptr::null_mut());
        if pid < 0 {
            return Err(failed);
        }
        pid
    };
    drop(tell);
    let mut error = [0u8; 4];
    let read = loop {
        // SAFETY: `error` is as long as it says.
        let read = unsafe { libc::read(told.as_raw_fd(), error.as_mut_ptr().cast(), error.len()) };
        if read >= 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            break read;
        }
    };
    if read == error.len() as isize {
        let _ = wait(pid, true);
        return Err(io::Error::from_raw_os_error(i32::from_ne_bytes(error)));
    }
    Ok(pid)
}

/// `posix_spawn`, where it can do what `program` asks for: a fork copies this process's map of
/// memory first, which the VM's is slow to.
#[cfg(target_os = "macos")]
fn spawn_whole(program: &Prepared) -> Option<io::Result<i32>> {
    if program.uid.is_some() || program.gid.is_some() {
        return None;
    }
    // The system may look for a relative path before it has changed the directory.
    if program.cwd.is_some() && program.candidates.iter().any(|path| !path.as_bytes().starts_with(b"/")) {
        return None;
    }
    Some(Spawning::new(program).and_then(|spawning| spawning.start(program)))
}

/// What `posix_spawn` takes, freed at the end.
#[cfg(target_os = "macos")]
struct Spawning {
    actions: libc::posix_spawn_file_actions_t,
    attributes: libc::posix_spawnattr_t,
    /// Copies of descriptors another would have taken the place of.
    _moved: Vec<OwnedFd>,
}

#[cfg(target_os = "macos")]
impl Drop for Spawning {
    fn drop(&mut self) {
        // SAFETY: `new` made both.
        unsafe {
            libc::posix_spawn_file_actions_destroy(&raw mut self.actions);
            libc::posix_spawnattr_destroy(&raw mut self.attributes);
        }
    }
}

#[cfg(target_os = "macos")]
impl Spawning {
    fn new(program: &Prepared) -> io::Result<Spawning> {
        unsafe extern "C" {
            fn posix_spawn_file_actions_addinherit_np(actions: *mut libc::posix_spawn_file_actions_t, fd: c_int) -> c_int;
            fn posix_spawn_file_actions_addchdir_np(
                actions: *mut libc::posix_spawn_file_actions_t,
                path: *const c_char,
            ) -> c_int;
        }
        // <spawn.h>: only what the actions name stays open; a session of its own.
        const CLOEXEC_DEFAULT: c_int = 0x4000;
        const SETSID: c_int = 0x0400;

        // SAFETY: each is made before it is used, and what they point to outlives the calls, which
        // copy it.
        unsafe {
            let (mut actions, mut attributes) = (ptr::null_mut(), ptr::null_mut());
            told(libc::posix_spawn_file_actions_init(&raw mut actions))?;
            if let Err(error) = told(libc::posix_spawnattr_init(&raw mut attributes)) {
                libc::posix_spawn_file_actions_destroy(&raw mut actions);
                return Err(error);
            }
            let mut spawning = Spawning { actions, attributes, _moved: Vec::new() };
            let attributes = &raw mut spawning.attributes;
            let mut signals: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&raw mut signals);
            told(libc::posix_spawnattr_setsigmask(attributes, &raw const signals))?;
            libc::sigfillset(&raw mut signals);
            told(libc::posix_spawnattr_setsigdefault(attributes, &raw const signals))?;
            let session = if program.detached { SETSID } else { 0 };
            let flags = CLOEXEC_DEFAULT | libc::POSIX_SPAWN_SETSIGDEF | libc::POSIX_SPAWN_SETSIGMASK | session;
            told(libc::posix_spawnattr_setflags(attributes, flags as libc::c_short))?;

            let actions = &raw mut spawning.actions;
            let count = program.stdio.len() as c_int;
            for (fd, &from) in (0..).zip(&program.stdio) {
                if from < 0 {
                    if fd <= 2 {
                        let how = if fd == 0 { libc::O_RDONLY } else { libc::O_RDWR };
                        told(libc::posix_spawn_file_actions_addopen(actions, fd, c"/dev/null".as_ptr(), how, 0))?;
                    }
                    continue;
                }
                if fd <= 2 {
                    let flags = libc::fcntl(from, libc::F_GETFL);
                    if flags >= 0 && flags & libc::O_NONBLOCK != 0 {
                        libc::fcntl(from, libc::F_SETFL, flags & !libc::O_NONBLOCK);
                    }
                }
                if from == fd {
                    told(posix_spawn_file_actions_addinherit_np(actions, fd))?;
                } else if from < fd {
                    // By then the program's own is at that number.
                    let copy = OwnedFd::from_raw_fd(check(libc::fcntl(from, libc::F_DUPFD_CLOEXEC, count))?);
                    told(libc::posix_spawn_file_actions_adddup2(actions, copy.as_raw_fd(), fd))?;
                    spawning._moved.push(copy);
                } else {
                    told(libc::posix_spawn_file_actions_adddup2(actions, from, fd))?;
                }
            }
            if let Some(cwd) = &program.cwd {
                told(posix_spawn_file_actions_addchdir_np(actions, cwd.as_ptr()))?;
            }
            Ok(spawning)
        }
    }

    fn start(&self, program: &Prepared) -> io::Result<i32> {
        first_that_runs(&program.candidates, |path| {
            let mut pid = 0;
            // SAFETY: the lists end with a null, and are only read.
            let error = unsafe {
                libc::posix_spawn(
                    &raw mut pid,
                    path.as_ptr(),
                    &raw const self.actions,
                    &raw const self.attributes,
                    program.args.as_ptr().cast(),
                    program.env.as_ptr().cast(),
                )
            };
            if error == 0 { Ok(pid) } else { Err(error) }
        })
        .map_err(io::Error::from_raw_os_error)
    }
}

/// The result of a call that returns its error.
#[cfg(target_os = "macos")]
fn told(error: c_int) -> io::Result<()> {
    if error == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(error)) }
}

/// Tries every place a program may be in, as `execvp`: why none ran.
fn first_that_runs<T>(candidates: &[CString], mut run: impl FnMut(&CString) -> Result<T, c_int>) -> Result<T, c_int> {
    let mut error = libc::ENOENT;
    for candidate in candidates {
        match run(candidate) {
            Err(libc::ENOENT | libc::ENOTDIR) => {}
            Err(libc::EACCES) => error = libc::EACCES,
            other => return other,
        }
    }
    Err(error)
}

fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let (reader, writer) = io::pipe()?;
    Ok((reader.into(), writer.into()))
}

/// The rest of the new process, up to the program.
///
/// # Safety
/// Called in a process just forked, with every signal blocked.
unsafe fn become_program(program: &mut Prepared, tell: c_int) -> ! {
    // SAFETY: the pointers in `program` are to what the caller made, and the rest are numbers.
    unsafe {
        // Out of the way of what the program gets.
        let tell = libc::fcntl(tell, libc::F_DUPFD_CLOEXEC, program.stdio.len() as c_int);
        let error = match prepare(program) {
            Ok(()) => {
                let ran: Result<(), c_int> = first_that_runs(&program.candidates, |path| {
                    libc::execve(path.as_ptr(), program.args.as_ptr(), program.env.as_ptr());
                    Err(io::Error::last_os_error().raw_os_error().unwrap_or(libc::EINVAL))
                });
                ran.err().unwrap_or(libc::EINVAL)
            }
            Err(error) => error.raw_os_error().unwrap_or(libc::EINVAL),
        };
        let error = error.to_ne_bytes();
        libc::write(tell, error.as_ptr().cast(), error.len());
        libc::_exit(127)
    }
}

fn check(result: c_int) -> io::Result<c_int> {
    if result < 0 { Err(io::Error::last_os_error()) } else { Ok(result) }
}

/// # Safety
/// As for [become_program].
unsafe fn prepare(program: &mut Prepared) -> io::Result<()> {
    const SIGNALS: c_int = if cfg!(target_os = "macos") { 32 } else { 65 };
    let count = program.stdio.len() as c_int;
    // SAFETY: as in `become_program`.
    unsafe {
        for signal in 1..SIGNALS {
            if signal != libc::SIGKILL && signal != libc::SIGSTOP {
                libc::signal(signal, libc::SIG_DFL);
            }
        }
        if program.detached {
            libc::setsid();
        }
        // One that another would take the place of moves away first.
        for (fd, from) in (0..).zip(&mut program.stdio) {
            if *from >= 0 && *from < fd {
                *from = check(libc::fcntl(*from, libc::F_DUPFD_CLOEXEC, count))?;
            }
        }
        for (fd, &from) in (0..).zip(&program.stdio) {
            let from = match from {
                0.. => from,
                _ if fd > 2 => continue,
                _ => check(libc::open(c"/dev/null".as_ptr(), if fd == 0 { libc::O_RDONLY } else { libc::O_RDWR }))?,
            };
            if from == fd {
                check(libc::fcntl(fd, libc::F_SETFD, 0))?;
            } else {
                check(libc::dup2(from, fd))?;
            }
            if fd <= 2 {
                let flags = libc::fcntl(fd, libc::F_GETFL);
                if flags >= 0 && flags & libc::O_NONBLOCK != 0 {
                    libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK);
                }
            }
        }
        if let Some(cwd) = &program.cwd {
            check(libc::chdir(cwd.as_ptr()))?;
        }
        if program.uid.is_some() || program.gid.is_some() {
            // Only the superuser may, whose groups it is about.
            libc::setgroups(0, ptr::null());
        }
        if let Some(gid) = program.gid {
            check(libc::setgid(gid))?;
        }
        if let Some(uid) = program.uid {
            check(libc::setuid(uid))?;
        }
        let mut none: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&raw mut none);
        check(libc::sigprocmask(libc::SIG_SETMASK, &raw const none, ptr::null_mut()))?;
    }
    Ok(())
}

/// How child `pid` ended, unless it runs yet; with `block` this waits for it.
pub fn wait(pid: i32, block: bool) -> Option<Ended> {
    let mut status = 0;
    loop {
        // SAFETY: `status` is live.
        let ended = unsafe { libc::waitpid(pid, &raw mut status, if block { 0 } else { libc::WNOHANG }) };
        if ended == pid {
            return Some(if libc::WIFSIGNALED(status) {
                Ended { code: 0, signal: libc::WTERMSIG(status) }
            } else {
                Ended { code: libc::WEXITSTATUS(status), signal: 0 }
            });
        }
        if ended == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return None;
        }
    }
}

/// `kill`: signal 0 only asks whether it may.
pub fn kill(pid: i32, signal: i32) -> io::Result<()> {
    // SAFETY: it takes numbers.
    check(unsafe { libc::kill(pid, signal) }).map(|_| ())
}

/// Two connected sockets: this process's end, which does not block, and the other's.
pub fn stream_pair() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut pair = [0; 2];
    // SAFETY: `pair` takes two descriptors, new and owned by nothing else.
    let (ours, theirs) = unsafe {
        check(libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, pair.as_mut_ptr()))?;
        (OwnedFd::from_raw_fd(pair[0]), OwnedFd::from_raw_fd(pair[1]))
    };
    // SAFETY: both are open.
    unsafe {
        for fd in [&ours, &theirs] {
            check(libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC))?;
        }
        check(libc::fcntl(ours.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK))?;
        // macOS gives these 8 KB; what a program writes comes to a Node program 64 KB at a time.
        #[cfg(target_vendor = "apple")]
        for fd in [&ours, &theirs] {
            let size: libc::c_int = 64 * 1024;
            for buffer in [libc::SO_SNDBUF, libc::SO_RCVBUF] {
                check(libc::setsockopt(
                    fd.as_raw_fd(),
                    libc::SOL_SOCKET,
                    buffer,
                    (&raw const size).cast(),
                    size_of_val(&size) as libc::socklen_t,
                ))?;
            }
        }
    }
    Ok((ours, theirs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn program(args: &[&str], stdio: Vec<i32>) -> Program {
        Program {
            file: args[0].into(),
            args: args.iter().map(|arg| arg.as_bytes().to_vec()).collect(),
            env: vec![b"PATH=/nowhere:/bin:/usr/bin".to_vec(), b"A=b".to_vec()],
            cwd: None,
            stdio,
            detached: false,
            uid: None,
            gid: None,
        }
    }

    fn read_all(fd: OwnedFd) -> String {
        // SAFETY: it is open.
        unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, 0) };
        let mut text = String::new();
        std::fs::File::from(fd).read_to_string(&mut text).unwrap();
        text
    }

    #[test]
    fn a_program_gets_its_descriptors_whatever_their_numbers() {
        let (ours, theirs) = stream_pair().unwrap();
        let fd = theirs.as_raw_fd();
        // Two of them, one at a number beyond the pipe that tells of errors.
        let mut stdio = vec![-1; 14];
        (stdio[1], stdio[13]) = (fd, fd);
        let pid = spawn(&program(&["sh", "-c", "echo out $A; echo far >&13; cat; exit 3"], stdio)).unwrap();
        drop(theirs);
        assert_eq!(read_all(ours), "out b\nfar\n");
        assert_eq!(wait(pid, true), Some(Ended { code: 3, signal: 0 }));
    }

    #[test]
    fn a_program_starts_in_its_directory_wherever_it_is() {
        for (file, script) in [("/bin/sh", "pwd"), ("../bin/sh", "pwd")] {
            let (ours, theirs) = stream_pair().unwrap();
            let mut inside = program(&[file, "-c", script], vec![-1, theirs.as_raw_fd()]);
            inside.cwd = Some(b"/usr".to_vec());
            inside.detached = true;
            let pid = spawn(&inside).unwrap();
            drop(theirs);
            assert_eq!(read_all(ours), "/usr\n");
            assert_eq!(wait(pid, true), Some(Ended { code: 0, signal: 0 }));
        }
    }

    #[test]
    fn what_cannot_run_says_why() {
        let error = |program: &Program| spawn(program).unwrap_err().raw_os_error();
        assert_eq!(error(&program(&["no-such-program"], vec![])), Some(libc::ENOENT));
        assert_eq!(error(&program(&["/etc/hosts"], vec![])), Some(libc::EACCES));
        let mut elsewhere = program(&["true"], vec![]);
        elsewhere.cwd = Some(b"/no/such/place".to_vec());
        assert_eq!(error(&elsewhere), Some(libc::ENOENT));
    }

    #[test]
    fn a_signal_that_ended_it_is_told() {
        let pid = spawn(&program(&["sh", "-c", "kill -TERM $$"], vec![])).unwrap();
        assert_eq!(wait(pid, true), Some(Ended { code: 0, signal: libc::SIGTERM }));
    }
}
