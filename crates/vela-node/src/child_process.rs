//! Host functions for `node:child_process` (`vela:node/child_process`), backed by
//! `std::process::Command` and `rustix::process::kill_process`.

use crate::{EINVAL, EPIPE, uv_error};
use crate::handles::Handles;
use std::cell::RefCell;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{IntoRawFd, OwnedFd};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};
use vela_host::{Declarations, IntoJs, Registry, Resolver, Typed};
use vela_vm::{Cx, JsValue, Throw, TypedArray};

struct ChildHandle {
    pid: u32,
    inputs: [Option<File>; 2],
    closed: [bool; 2],
    stdout: Option<ChildStdout>,
    stderr: Option<ChildStderr>,
    child: Option<Child>,
    exited: bool,
    /// Tasks on the pool that have one of its pipes, or wait for it.
    active_ops: u32,
}

impl ChildHandle {
    fn is_done(&self) -> bool {
        self.exited && self.active_ops == 0 && self.stdout.is_none() && self.stderr.is_none()
    }
}

thread_local! {
    static CHILDREN: RefCell<Handles<ChildHandle>> = const { RefCell::new(Handles::new()) };
}

/// What `f` does with child `id`, which is let go of when that leaves nothing to do.
fn with_child<R>(id: u32, f: impl FnOnce(&mut ChildHandle) -> R) -> Option<R> {
    CHILDREN.with_borrow_mut(|children| {
        let child = children.get(id)?;
        let result = f(child);
        if child.is_done() {
            children.remove(id);
        }
        Some(result)
    })
}

/// What a pool thread made of a part of child `id`: the result for JavaScript, and what
/// it does to the child, on the program's thread, when that gets it.
struct Returned<R> {
    id: u32,
    result: R,
    back: Box<dyn FnOnce(&mut ChildHandle) + Send>,
}

impl<R: IntoJs> IntoJs for Returned<R> {
    fn into_js(self, cx: &mut Cx<'_>) -> Result<JsValue, Throw> {
        with_child(self.id, |child| {
            child.active_ops -= 1;
            (self.back)(child);
        });
        self.result.into_js(cx)
    }

    fn ts_type(declarations: &mut Declarations) -> String {
        R::ts_type(declarations)
    }
}

/// Has the pool run `work` on what `part` of child `id` holds, then puts back what is
/// left of it. The result is `missing` when the part is gone.
fn on_pool<P: Send + 'static, R: IntoJs + Send + 'static>(
    id: f64,
    resolver: Resolver<Returned<R>>,
    part: impl FnOnce(&mut ChildHandle) -> &mut Option<P>,
    missing: R,
    work: impl FnOnce(P) -> (R, Box<dyn FnOnce(&mut ChildHandle) + Send>) + Send + 'static,
) {
    let id = id as u32;
    // Counted first: what is taken may be the last the child has.
    let taken = with_child(id, |child| {
        child.active_ops += 1;
        part(child).take()
    });
    let Some(taken) = taken.flatten() else {
        return resolver.resolve(Returned { id, result: missing, back: Box::new(|_| {}) });
    };
    resolver.spawn_blocking(move || {
        let (result, back) = work(taken);
        Ok::<_, String>(Returned { id, result, back })
    });
}

/// The next bytes of an output pipe, `[errno, bytes]`: none at its end.
fn read_pipe<P: Read + Send + 'static>(
    id: f64,
    resolver: Resolver<Returned<(f64, Typed<u8>)>>,
    part: fn(&mut ChildHandle) -> &mut Option<P>,
) {
    on_pool(id, resolver, part, (0.0, Typed(Vec::new())), move |mut pipe| {
        let mut bytes = vec![0u8; 64 * 1024];
        let read = pipe.read(&mut bytes);
        bytes.truncate(*read.as_ref().unwrap_or(&0));
        let left = (!bytes.is_empty()).then_some(pipe);
        (
            (read.err().map_or(0.0, |err| errno_of(&err)), Typed(bytes)),
            Box::new(move |child| *part(child) = left),
        )
    });
}

fn errno_of(err: &std::io::Error) -> f64 {
    f64::from(uv_error(err.raw_os_error().unwrap_or(EINVAL)).0)
}

/// How a child ended: `[code, signal]`, -1 and 0 for what it is not.
fn ended(status: Option<ExitStatus>) -> (f64, f64) {
    status.map_or((-1.0, 0.0), |status| (status.code().map_or(-1.0, f64::from), status.signal().map_or(0.0, f64::from)))
}

/// What a standard stream of a child is, where it is not a descriptor of this process.
const PIPE: f64 = -1.0;
const IGNORE: f64 = -2.0;
/// Only the fourth, which is the channel then.
const IPC: f64 = -3.0;

fn to_stdio(mode: Option<&f64>) -> std::io::Result<Stdio> {
    match mode.copied().unwrap_or(PIPE) {
        IGNORE => Ok(Stdio::null()),
        fd if fd >= 0.0 => vela_sys::fs::duplicate(fd as i32).map(Stdio::from),
        _ => Ok(Stdio::piped()),
    }
}

fn build_command(
    file: &str,
    args: &[String],
    cwd: &str,
    env_pairs: &[String],
    has_env: bool,
    stdio_modes: &[f64],
) -> std::io::Result<Command> {
    let mut cmd = Command::new(file);
    cmd.args(args);
    if !cwd.is_empty() {
        cmd.current_dir(cwd);
    }
    if has_env {
        cmd.env_clear();
        for pair in env_pairs {
            if let Some((k, v)) = pair.split_once('=') {
                cmd.env(k, v);
            }
        }
    }
    cmd.stdin(to_stdio(stdio_modes.first())?);
    cmd.stdout(to_stdio(stdio_modes.get(1))?);
    cmd.stderr(to_stdio(stdio_modes.get(2))?);
    Ok(cmd)
}

pub fn send_signal(pid: u32, sig: i32) -> i32 {
    let Some(target) = rustix::process::Pid::from_raw(pid as i32) else {
        return uv_error(EINVAL).0;
    };
    let result = if sig == 0 {
        rustix::process::test_kill_process(target)
    } else if let Some(signal) = rustix::process::Signal::from_named_raw(sig) {
        rustix::process::kill_process(target, signal)
    } else {
        return uv_error(EINVAL).0;
    };
    match result {
        Ok(()) => 0,
        Err(err) => uv_error(err.raw_os_error()).0,
    }
}

/// Result of `spawnSync`: `(pid, status_or_neg1, signal_or_0, stdout, stderr, uv_errno_or_0)`.
type SpawnSyncResult = (f64, f64, f64, Typed<u8>, Typed<u8>, f64);

fn run_spawn_sync(
    file: String,
    args: Vec<String>,
    cwd: String,
    env_pairs: Vec<String>,
    stdio_modes: Vec<f64>,
    input: Vec<u8>,
    flags: Vec<f64>,
) -> SpawnSyncResult {
    let has_env = flags.first().copied().unwrap_or(0.0) != 0.0;
    let has_input = flags.get(1).copied().unwrap_or(0.0) != 0.0;
    let timeout_ms = flags.get(2).copied().unwrap_or(0.0);
    let kill_signal = flags.get(3).copied().unwrap_or(15.0);
    let spawned = build_command(&file, &args, &cwd, &env_pairs, has_env, &stdio_modes).and_then(|mut cmd| cmd.spawn());
    let mut child = match spawned {
        Ok(c) => c,
        Err(err) => {
            return (0.0, -1.0, 0.0, Typed(Vec::new()), Typed(Vec::new()), errno_of(&err));
        }
    };
    let pid = child.id();

    let stdin_handle = child.stdin.take();
    let stdout_handle = child.stdout.take();
    let stderr_handle = child.stderr.take();

    let stdin_thread = stdin_handle.map(|mut stdin| {
        std::thread::spawn(move || {
            if has_input && !input.is_empty() {
                let _ = stdin.write_all(&input);
            }
            drop(stdin);
        })
    });

    let stdout_thread = stdout_handle.map(|mut out| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = out.read_to_end(&mut buf);
            buf
        })
    });

    let stderr_thread = stderr_handle.map(|mut err| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = err.read_to_end(&mut buf);
            buf
        })
    });

    let mut timed_out = false;
    let status = if timeout_ms > 0.0 && timeout_ms.is_finite() {
        let deadline = Instant::now() + Duration::from_secs_f64(timeout_ms / 1000.0);
        loop {
            match child.try_wait() {
                Ok(Some(st)) => break Some(st),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        timed_out = true;
                        let sig = if kill_signal > 0.0 { kill_signal as i32 } else { 15 };
                        let _ = send_signal(pid, sig);
                        break child.wait().ok();
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break None,
            }
        }
    } else {
        child.wait().ok()
    };

    if let Some(t) = stdin_thread {
        let _ = t.join();
    }
    let stdout = stdout_thread.and_then(|t| t.join().ok()).unwrap_or_default();
    let stderr = stderr_thread.and_then(|t| t.join().ok()).unwrap_or_default();

    let (code, sig) = ended(status);

    let errno = if timed_out {
        // ETIMEDOUT
        let raw = if cfg!(target_os = "macos") { 60 } else { 110 };
        f64::from(uv_error(raw).0)
    } else {
        0.0
    };

    (f64::from(pid), code, sig, Typed(stdout), Typed(stderr), errno)
}

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/child_process")
        .function(
            "spawnSync",
            |cx: &mut Cx,
             file: String,
             args: Vec<String>,
             cwd: String,
             env_pairs: Vec<String>,
             stdio_modes: Vec<f64>,
             input: TypedArray<u8>,
             flags: Vec<f64>|
             -> Result<SpawnSyncResult, Throw> {
                let input_bytes = cx.slice(input)?.to_vec();
                Ok(run_spawn_sync(file, args, cwd, env_pairs, stdio_modes, input_bytes, flags))
            },
        )
        .and_then(|module| {
            // Spawns a child process and returns `[handle_id, pid, uv_errno]`.
            module.function(
                "spawn",
                |_: &mut Cx,
                 file: String,
                 args: Vec<String>,
                 cwd: String,
                 env_pairs: Vec<String>,
                 has_env: bool,
                 stdio_modes: Vec<f64>|
                 -> (f64, f64, f64) {
                    let mut cmd = match build_command(&file, &args, &cwd, &env_pairs, has_env, &stdio_modes) {
                        Ok(cmd) => cmd,
                        Err(err) => return (0.0, 0.0, errno_of(&err)),
                    };
                    let channel = if stdio_modes.get(3) == Some(&IPC) {
                        match vela_sys::fs::child_channel(&mut cmd) {
                            Ok(pipe) => Some(pipe),
                            Err(err) => return (0.0, 0.0, errno_of(&err)),
                        }
                    } else {
                        None
                    };
                    match cmd.spawn() {
                        Ok(mut child) => {
                            let pid = child.id();
                            let handle = ChildHandle {
                                pid,
                                inputs: [child.stdin.take().map(OwnedFd::from).map(File::from), channel],
                                closed: [false; 2],
                                stdout: child.stdout.take(),
                                stderr: child.stderr.take(),
                                child: Some(child),
                                exited: false,
                                active_ops: 0,
                            };
                            let id = CHILDREN.with_borrow_mut(|children| children.insert(handle));
                            (f64::from(id), f64::from(pid), 0.0)
                        }
                        Err(err) => (0.0, 0.0, errno_of(&err)),
                    }
                },
            )
        })
        .and_then(|module| {
            module.async_function("writeInput", |id: f64, ipc: bool, data: Typed<u8>, resolver: Resolver<Returned<f64>>| {
                // Closed, or the child is gone: nothing was written.
                let closed = f64::from(uv_error(EPIPE).0);
                let index = usize::from(ipc);
                on_pool(id, resolver, move |child| &mut child.inputs[index], closed, move |mut stdin: File| {
                    let written = stdin.write_all(&data.0);
                    let left = written.is_ok().then_some(stdin);
                    (
                        written.err().map_or(0.0, |err| errno_of(&err)),
                        Box::new(move |child| child.inputs[index] = left.filter(|_| !child.closed[index])),
                    )
                });
            })
        })
        .and_then(|module| {
            module.function("duplicate", |_: &mut Cx, fd: f64| -> f64 {
                vela_sys::fs::duplicate(fd as i32).map_or(-1.0, |own| f64::from(own.into_raw_fd()))
            })
        })
        .and_then(|module| {
            module.function("endInput", |_: &mut Cx, id: f64, ipc: bool| {
                let index = usize::from(ipc);
                with_child(id as u32, |child| {
                    child.closed[index] = true;
                    child.inputs[index] = None;
                });
            })
        })
        .and_then(|module| {
            module.async_function("readStdout", |id: f64, resolver: Resolver<Returned<(f64, Typed<u8>)>>| {
                read_pipe(id, resolver, |child| &mut child.stdout);
            })
        })
        .and_then(|module| {
            module.async_function("readStderr", |id: f64, resolver: Resolver<Returned<(f64, Typed<u8>)>>| {
                read_pipe(id, resolver, |child| &mut child.stderr);
            })
        })
        .and_then(|module| {
            module.async_function("waitChild", |id: f64, resolver: Resolver<Returned<(f64, f64)>>| {
                on_pool(id, resolver, |child| &mut child.child, ended(None), |mut child: Child| {
                    (ended(child.wait().ok()), Box::new(|child| child.exited = true))
                });
            })
        })
        .and_then(|module| {
            module.function("killChild", |_: &mut Cx, id: f64, sig: f64| -> f64 {
                with_child(id as u32, |child| child.pid).map_or(0.0, |pid| f64::from(send_signal(pid, sig as i32)))
            })
        })
        .expect("vela:node/child_process registers once");
}
