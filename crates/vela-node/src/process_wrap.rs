//! `vela:node/processes`: Node's `Process` handles and `spawnSync` (src/process_wrap.cc,
//! src/spawn_sync.cc) on [vela_sys::spawn]. The loop's poller tells that a child ended.

use crate::handles::Handles;
use crate::permission::{Scope, check, check_again, keeping};
use crate::report::Walk;
use crate::worker::Running;
use crate::{EINVAL, net, uv_error};
use rustix::io::Errno;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::time::{Duration, Instant};
use vela_host::{Module, RegistrationError, Registry};
use vela_sys::poller::{self, Watch};
use vela_sys::spawn::{self, Ended, Program};
use vela_vm::{Array, Cx, JsValue, Throw};

struct Child {
    pid: i32,
    ended: bool,
    unrefed: bool,
    /// What it is when it is a thread to the program.
    worker: Option<Running>,
}

impl Child {
    fn holds(&self) -> bool {
        !self.ended && !self.unrefed
    }
}

struct Children {
    all: Handles<Child>,
    ended: VecDeque<(u32, Ended)>,
    /// How many the loop waits for.
    held: usize,
}

thread_local! {
    static CHILDREN: RefCell<Children> =
        const { RefCell::new(Children { all: Handles::new(), ended: VecDeque::new(), held: 0 }) };
}

/// A child is a worker of this program.
pub(crate) fn is_worker(worker: Running) {
    let mut worker = Some(worker);
    CHILDREN.with_borrow_mut(|children| {
        children.all.for_each_mut(|child| {
            if !child.ended && worker.as_ref().is_some_and(|worker| worker.pid == child.pid) {
                child.worker = worker.take();
            }
        });
    });
}

/// Those that run, in the order they were made.
pub(crate) fn workers(mut each: impl FnMut(&Running)) {
    CHILDREN.with_borrow_mut(|children| {
        let mut running = Vec::new();
        children.all.for_each_mut(|child| running.extend(child.worker.clone().filter(|_| !child.ended)));
        running.sort_unstable_by_key(|worker| worker.thread);
        running.iter().for_each(&mut each);
    });
}

/// Whether [next_ended] may have something.
pub(crate) fn due() -> bool {
    poller::has_ended() || CHILDREN.with_borrow(|children| !children.ended.is_empty())
}

pub(crate) fn alive() -> bool {
    CHILDREN.with_borrow(|children| children.held > 0 || !children.ended.is_empty())
}

/// Tells a report of each child that runs.
pub(crate) fn walk(walk: &mut Walk) {
    CHILDREN.with_borrow_mut(|children| {
        children.all.for_each_mut(|child| {
            if !child.ended {
                walk.handle("process", true, !child.unrefed, std::ptr::from_ref(child).addr(), |walk| {
                    walk.number("pid", child.pid);
                    if let Some(worker) = &child.worker {
                        walk.worker(worker.thread, &worker.name);
                    }
                });
            }
        });
    });
}

/// The next child that ended.
pub(crate) fn next_ended() -> Option<(u32, Ended)> {
    CHILDREN.with_borrow_mut(|children| {
        let Children { all, ended, held } = children;
        while let Some(pid) = poller::next_ended() {
            let Some(how) = spawn::wait(pid, true) else { continue };
            all.for_each_with_id(|id, child| {
                if !child.ended && child.pid == pid {
                    *held -= usize::from(child.holds());
                    child.ended = true;
                    ended.push_back((id, how));
                }
            });
        }
        ended.pop_front()
    })
}

fn code(error: &io::Error) -> i32 {
    uv_error(error.raw_os_error().unwrap_or(EINVAL)).0
}

/// `uv_kill`: 0 or an error.
pub fn send_signal(pid: u32, signal: i32) -> i32 {
    // A negative one is a group, as the system has it.
    vela_sys::spawn::kill(pid as i32, signal).map_or_else(|error| code(&error), |()| 0)
}

/// Where `options` has what (vela/process_wrap.ts); -1 is none of it.
const DETACHED: usize = 0;
const UID: usize = 1;
const GID: usize = 2;
const TIMEOUT: usize = 3;
/// For `spawn` alone: the child is a worker, which is this program again.
const WORKER: usize = 3;
const MAX_BUFFER: usize = 4;
const KILL_SIGNAL: usize = 5;

fn program(file: String, args: Vec<String>, cwd: String, env: Vec<String>, options: &[f64]) -> Program {
    let id = |at: usize| options.get(at).filter(|&&id| id >= 0.0).map(|&id| id as u32);
    Program {
        file: file.into(),
        args: args.into_iter().map(String::into_bytes).collect(),
        env: env.into_iter().map(String::into_bytes).collect(),
        cwd: (!cwd.is_empty()).then(|| cwd.into()),
        stdio: Vec::new(),
        detached: options.get(DETACHED) == Some(&1.0),
        uid: id(UID),
        gid: id(GID),
    }
}

/// What a stream of the child is, in pairs with a number.
const IGNORED: f64 = 0.0;
/// A pair of sockets: the number is the stream that gets this end.
const PIPED: f64 = 1.0;

fn start(mut program: Program, stdio: &[f64]) -> Result<(u32, i32), i32> {
    let mut ours: Vec<(u32, OwnedFd)> = Vec::new();
    let mut theirs: Vec<OwnedFd> = Vec::new();
    for pair in stdio.chunks_exact(2) {
        program.stdio.push(match pair[0] {
            IGNORED => -1,
            PIPED => {
                let (our, their) = spawn::stream_pair().map_err(|error| code(&error))?;
                ours.push((pair[1] as u32, our));
                let fd = their.as_raw_fd();
                theirs.push(their);
                fd
            }
            _ => pair[1] as i32,
        });
    }
    let spawned = spawn::spawn(&program);
    // Also when nothing runs: they are at their end then.
    for (id, fd) in ours {
        net::give(id, fd);
    }
    let pid = spawned.map_err(|error| code(&error))?;
    poller::watch_child(pid).map_err(|error| code(&error))?;
    Ok(CHILDREN.with_borrow_mut(|children| {
        children.held += 1;
        (children.all.insert(Child { pid, ended: false, unrefed: false, worker: None }), pid)
    }))
}

/// This end of a stream of a program that is waited for.
struct Pipe {
    fd: OwnedFd,
    /// What the program gets to read, until its end was told.
    input: Option<Vec<u8>>,
    written: usize,
    /// The program may write yet.
    reads: bool,
    output: Option<Vec<u8>>,
}

impl Pipe {
    fn is_active(&self) -> bool {
        self.input.is_some() || self.reads
    }

    /// Goes on with the input, and then ends it.
    fn write(&mut self) -> rustix::io::Result<()> {
        let Some(input) = &self.input else { return Ok(()) };
        while self.written < input.len() {
            match rustix::io::write(&self.fd, &input[self.written..]) {
                Ok(written) => self.written += written,
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) => return Ok(()),
                Err(error) => {
                    self.input = None;
                    return Err(error);
                }
            }
        }
        self.input = None;
        // It fails when the program closed its end first, which is no matter.
        let _ = rustix::net::shutdown(&self.fd, rustix::net::Shutdown::Write);
        Ok(())
    }

    fn read(&mut self, space: &mut [u8]) -> rustix::io::Result<()> {
        match rustix::io::read(&self.fd, &mut *space) {
            Ok(0) => self.reads = false,
            Ok(read) => self.output.get_or_insert_default().extend_from_slice(&space[..read]),
            Err(Errno::AGAIN | Errno::INTR) => {}
            Err(error) => {
                self.reads = false;
                return Err(error);
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Outcome {
    pid: i32,
    ended: Option<Ended>,
    /// The first there was, those of streams last.
    error: i32,
    outputs: Vec<Option<Vec<u8>>>,
}

/// What a pipe's number says when `spawnSync` makes it.
const PROGRAM_READS: u8 = 1;
const PROGRAM_WRITES: u8 = 2;

/// Runs `program` to its end. `stdio` is as for [start], but for what a pipe's number says.
fn run(mut program: Program, stdio: &[f64], inputs: Vec<Option<Vec<u8>>>, options: &[f64]) -> io::Result<Outcome> {
    let mut pipes: Vec<Option<Pipe>> = Vec::new();
    let mut theirs: Vec<OwnedFd> = Vec::new();
    for (pair, input) in stdio.chunks_exact(2).zip(inputs) {
        if pair[0] != PIPED {
            program.stdio.push(if pair[0] == IGNORED { -1 } else { pair[1] as i32 });
            pipes.push(None);
            continue;
        }
        let (fd, their) = spawn::stream_pair()?;
        program.stdio.push(their.as_raw_fd());
        theirs.push(their);
        let does = pair[1] as u8;
        let reads = does & PROGRAM_WRITES != 0;
        let input = (does & PROGRAM_READS != 0).then(|| input.unwrap_or_default());
        pipes.push(Some(Pipe { fd, input, written: 0, reads, output: reads.then(Vec::new) }));
    }
    let mut watch = Watch::new()?;
    let pid = spawn::spawn(&program)?;
    drop(theirs);
    watch.watch_child(pid)?;

    let number = |at: usize| options.get(at).copied().unwrap_or(0.0);
    let max_buffer = number(MAX_BUFFER);
    let mut deadline = (number(TIMEOUT) > 0.0).then(|| Instant::now().checked_add(Duration::from_secs_f64(number(TIMEOUT) / 1e3))).flatten();
    let mut outcome = Outcome { pid, ..Outcome::default() };
    let mut pipe_error = 0;
    let mut killed = false;
    let mut space = vec![0; 64 * 1024];
    while outcome.ended.is_none() || pipes.iter().flatten().any(Pipe::is_active) {
        for (token, pipe) in (0..).zip(&pipes) {
            if let Some(pipe) = pipe {
                watch.watch(pipe.fd.as_raw_fd(), token, pipe.reads, pipe.input.is_some());
            }
        }
        watch.wait(deadline.map(|deadline| deadline.saturating_duration_since(Instant::now())));
        let mut stops = 0;
        while let Some(event) = watch.next() {
            let Some(pipe) = pipes[event.token as usize].as_mut() else { continue };
            let read = if event.readable { pipe.read(&mut space) } else { Ok(()) };
            let written = if event.writable { pipe.write() } else { Ok(()) };
            if let Err(error) = read.and(written)
                && pipe_error == 0
            {
                pipe_error = uv_error(error.raw_os_error()).0;
            }
            if max_buffer > 0.0 && pipe.output.as_ref().is_some_and(|output| output.len() as f64 > max_buffer) {
                stops = uv_error(libc::ENOBUFS).0;
            }
        }
        if watch.next_ended().is_some() {
            outcome.ended = spawn::wait(pid, true);
        }
        if stops == 0 && deadline.is_some_and(|deadline| deadline <= Instant::now()) {
            stops = uv_error(libc::ETIMEDOUT).0;
        }
        if stops != 0 && !killed {
            killed = true;
            deadline = None;
            outcome.error = stops;
            if outcome.ended.is_none()
                && let Err(error) = spawn::kill(pid, number(KILL_SIGNAL) as i32)
                && error.raw_os_error() != Some(libc::ESRCH)
            {
                outcome.error = code(&error);
                spawn::kill(pid, libc::SIGKILL)?;
            }
            // What it still writes is not waited for.
            for pipe in &mut pipes {
                if let Some(pipe) = pipe.take() {
                    watch.forget(pipe.fd.as_raw_fd());
                    outcome.outputs.push(pipe.output);
                } else {
                    outcome.outputs.push(None);
                }
            }
        }
    }
    if !killed {
        outcome.outputs = pipes.into_iter().map(|pipe| pipe?.output).collect();
    }
    if outcome.error == 0 {
        outcome.error = pipe_error;
    }
    Ok(outcome)
}

fn register(module: &mut Module<'_>) -> Result<(), RegistrationError> {
    // The child's id and process id, or an error and 0.
    module.function(
        "spawn",
        |cx: &mut Cx,
         mut file: String,
         args: Vec<String>,
         cwd: String,
         env: Vec<String>,
         stdio: Vec<f64>,
         options: Vec<f64>|
         -> Result<(f64, f64), Throw> {
            if options.get(WORKER) == Some(&1.0) {
                check_again(cx, Scope::WorkerThreads, "")?;
                // Whatever `process.execPath` became.
                if let Some(own) = std::env::current_exe().ok().and_then(|own| own.into_os_string().into_string().ok()) {
                    file = own;
                }
            } else {
                check(cx, Scope::ChildProcess, &file)?;
            }
            Ok(match start(program(file, args, cwd, env, &options), &stdio) {
                Ok((id, pid)) => (f64::from(id), f64::from(pid)),
                Err(error) => (f64::from(error), 0.0),
            })
        },
    )?;
    // The process id, what it returned (-1: it did not run), the signal that ended it, an error, and
    // what it wrote to each of its streams.
    module.function(
        "spawnSync",
        |cx: &mut Cx,
         file: String,
         args: Vec<String>,
         cwd: String,
         env: Vec<String>,
         stdio: Vec<f64>,
         inputs: Array,
         options: Vec<f64>|
         -> Result<JsValue, Throw> {
            let inputs = keeping(cx, inputs, |cx| check(cx, Scope::ChildProcess, &file))?;
            let mut given = Vec::new();
            for at in 0..cx.len(inputs)? {
                let input = cx.index(inputs, at)?;
                given.push(match cx.as_typed_array::<u8>(input)? {
                    Some(bytes) => Some(cx.slice(bytes)?.to_vec()),
                    None => None,
                });
            }
            let outcome = run(program(file, args, cwd, env, &options), &stdio, given, &options)
                .unwrap_or_else(|error| Outcome { error: code(&error), ..Outcome::default() });
            let (returned, signal) = outcome.ended.map_or((-1, 0), |ended| (ended.code, ended.signal));
            let mut values: Vec<JsValue> =
                [outcome.pid, returned, signal, outcome.error].map(|number| cx.number(f64::from(number))).into();
            for output in outcome.outputs {
                values.push(match output {
                    Some(bytes) => cx.new_array_buffer(&bytes)?.value(),
                    None => cx.null(),
                });
            }
            Ok(cx.array_of(&values)?.value())
        },
    )?;
    module.function("kill", |_: &mut Cx, pid: f64, signal: f64| -> f64 { f64::from(send_signal(pid as i32 as u32, signal as i32)) })?;
    module.function("setRef", |_: &mut Cx, id: f64, refed: bool| {
        CHILDREN.with_borrow_mut(|children| {
            if let Some(child) = children.all.get(id as u32) {
                children.held -= usize::from(child.holds());
                child.unrefed = !refed;
                children.held += usize::from(child.holds());
            }
        });
    })?;
    module.function("close", |_: &mut Cx, id: f64| {
        CHILDREN.with_borrow_mut(|children| {
            if let Some(child) = children.all.remove(id as u32) {
                children.held -= usize::from(child.holds());
            }
        });
    })?;
    Ok(())
}

pub(crate) fn install(registry: &mut Registry) {
    register(&mut registry.module("vela:node/processes")).expect("vela:node/processes registers once");
}
