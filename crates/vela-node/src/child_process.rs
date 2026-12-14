//! Host functions for `node:child_process` (`vela:node/child_process`), backed by
//! `std::process::Command` and `rustix::process::kill_process`.

use crate::{EINVAL, uv_error};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use vela_host::{Registry, Resolver};
use vela_vm::Cx;

struct ChildHandle {
    pid: u32,
    stdin: Mutex<Option<ChildStdin>>,
    stdout: Mutex<Option<ChildStdout>>,
    stderr: Mutex<Option<ChildStderr>>,
    child: Mutex<Option<Child>>,
}

static NEXT_ID: AtomicU32 = AtomicU32::new(1);
static CHILDREN: OnceLock<Mutex<HashMap<u32, Arc<ChildHandle>>>> = OnceLock::new();

fn children() -> &'static Mutex<HashMap<u32, Arc<ChildHandle>>> {
    CHILDREN.get_or_init(|| Mutex::new(HashMap::new()))
}

fn to_stdio(mode: &str) -> Stdio {
    match mode {
        "ignore" => Stdio::null(),
        "inherit" => Stdio::inherit(),
        _ => Stdio::piped(),
    }
}

fn build_command(
    file: &str,
    args: &[String],
    cwd: &str,
    env_pairs: &[String],
    has_env: bool,
    stdio_modes: &[String],
) -> Command {
    let stdin_mode = stdio_modes.first().map_or("pipe", String::as_str);
    let stdout_mode = stdio_modes.get(1).map_or("pipe", String::as_str);
    let stderr_mode = stdio_modes.get(2).map_or("pipe", String::as_str);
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
    cmd.stdin(to_stdio(stdin_mode));
    cmd.stdout(to_stdio(stdout_mode));
    cmd.stderr(to_stdio(stderr_mode));
    cmd
}

fn send_signal(pid: u32, sig: i32) -> i32 {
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
type SpawnSyncResult = (f64, f64, f64, Vec<u8>, Vec<u8>, f64);

fn run_spawn_sync(
    file: String,
    args: Vec<String>,
    cwd: String,
    env_pairs: Vec<String>,
    stdio_modes: Vec<String>,
    input: Vec<u8>,
    flags: Vec<f64>,
) -> SpawnSyncResult {
    let has_env = flags.first().copied().unwrap_or(0.0) != 0.0;
    let has_input = flags.get(1).copied().unwrap_or(0.0) != 0.0;
    let timeout_ms = flags.get(2).copied().unwrap_or(0.0);
    let kill_signal = flags.get(3).copied().unwrap_or(15.0);
    let mut cmd = build_command(&file, &args, &cwd, &env_pairs, has_env, &stdio_modes);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            let errno = uv_error(err.raw_os_error().unwrap_or(EINVAL)).0;
            return (0.0, -1.0, 0.0, Vec::new(), Vec::new(), f64::from(errno));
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

    let (code, sig) = match status {
        Some(st) => {
            let code = st.code().map_or(-1.0, f64::from);
            let sig = st.signal().map_or(0.0, f64::from);
            (code, sig)
        }
        None => (-1.0, 0.0),
    };

    let errno = if timed_out {
        // ETIMEDOUT
        let raw = if cfg!(target_os = "macos") { 60 } else { 110 };
        f64::from(uv_error(raw).0)
    } else {
        0.0
    };

    (f64::from(pid), code, sig, stdout, stderr, errno)
}

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/child_process")
        .function(
            "spawnSync",
            |_: &mut Cx,
             file: String,
             args: Vec<String>,
             cwd: String,
             env_pairs: Vec<String>,
             stdio_modes: Vec<String>,
             input: Vec<u8>,
             flags: Vec<f64>|
             -> SpawnSyncResult {
                run_spawn_sync(file, args, cwd, env_pairs, stdio_modes, input, flags)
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
                 stdio_modes: Vec<String>|
                 -> (f64, f64, f64) {
                    let mut cmd = build_command(&file, &args, &cwd, &env_pairs, has_env, &stdio_modes);
                    match cmd.spawn() {
                        Ok(mut child) => {
                            let pid = child.id();
                            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                            let handle = Arc::new(ChildHandle {
                                pid,
                                stdin: Mutex::new(child.stdin.take()),
                                stdout: Mutex::new(child.stdout.take()),
                                stderr: Mutex::new(child.stderr.take()),
                                child: Mutex::new(Some(child)),
                            });
                            if let Ok(mut map) = children().lock() {
                                map.insert(id, handle);
                            }
                            (f64::from(id), f64::from(pid), 0.0)
                        }
                        Err(err) => {
                            let errno = uv_error(err.raw_os_error().unwrap_or(EINVAL)).0;
                            (0.0, 0.0, f64::from(errno))
                        }
                    }
                },
            )
        })
        .and_then(|module| {
            module.async_function(
                "writeStdin",
                |id: f64, data: Vec<u8>, resolver: Resolver<f64>| {
                    let handle = children().lock().ok().and_then(|m| m.get(&(id as u32)).cloned());
                    resolver.spawn_blocking(move || {
                        let Some(handle) = handle else {
                            return Ok::<_, String>(0.0);
                        };
                        let Ok(mut guard) = handle.stdin.lock() else {
                            return Ok(0.0);
                        };
                        if let Some(stdin) = guard.as_mut()
                            && let Err(err) = stdin.write_all(&data)
                        {
                            let errno = uv_error(err.raw_os_error().unwrap_or(EINVAL)).0;
                            return Ok(f64::from(errno));
                        }
                        Ok(0.0)
                    })
                },
            )
        })
        .and_then(|module| {
            module.function("endStdin", |_: &mut Cx, id: f64| {
                let handle = children().lock().ok().and_then(|m| m.get(&(id as u32)).cloned());
                if let Some(handle) = handle
                    && let Ok(mut guard) = handle.stdin.lock()
                {
                    *guard = None;
                }
            })
        })
        .and_then(|module| {
            module.async_function(
                "readStdout",
                |id: f64, resolver: Resolver<(f64, Vec<u8>)>| {
                    let handle = children().lock().ok().and_then(|m| m.get(&(id as u32)).cloned());
                    resolver.spawn_blocking(move || {
                        let Some(handle) = handle else {
                            return Ok::<_, String>((0.0, Vec::new()));
                        };
                        let Ok(mut guard) = handle.stdout.lock() else {
                            return Ok((0.0, Vec::new()));
                        };
                        let Some(stdout) = guard.as_mut() else {
                            return Ok((0.0, Vec::new()));
                        };
                        let mut buf = vec![0u8; 64 * 1024];
                        match stdout.read(&mut buf) {
                            Ok(0) => {
                                *guard = None;
                                Ok((0.0, Vec::new()))
                            }
                            Ok(n) => {
                                buf.truncate(n);
                                Ok((0.0, buf))
                            }
                            Err(err) => {
                                *guard = None;
                                let errno = uv_error(err.raw_os_error().unwrap_or(EINVAL)).0;
                                Ok((f64::from(errno), Vec::new()))
                            }
                        }
                    })
                },
            )
        })
        .and_then(|module| {
            module.async_function(
                "readStderr",
                |id: f64, resolver: Resolver<(f64, Vec<u8>)>| {
                    let handle = children().lock().ok().and_then(|m| m.get(&(id as u32)).cloned());
                    resolver.spawn_blocking(move || {
                        let Some(handle) = handle else {
                            return Ok::<_, String>((0.0, Vec::new()));
                        };
                        let Ok(mut guard) = handle.stderr.lock() else {
                            return Ok((0.0, Vec::new()));
                        };
                        let Some(stderr) = guard.as_mut() else {
                            return Ok((0.0, Vec::new()));
                        };
                        let mut buf = vec![0u8; 64 * 1024];
                        match stderr.read(&mut buf) {
                            Ok(0) => {
                                *guard = None;
                                Ok((0.0, Vec::new()))
                            }
                            Ok(n) => {
                                buf.truncate(n);
                                Ok((0.0, buf))
                            }
                            Err(err) => {
                                *guard = None;
                                let errno = uv_error(err.raw_os_error().unwrap_or(EINVAL)).0;
                                Ok((f64::from(errno), Vec::new()))
                            }
                        }
                    })
                },
            )
        })
        .and_then(|module| {
            module.async_function(
                "waitChild",
                |id: f64, resolver: Resolver<(f64, f64)>| {
                    let key = id as u32;
                    let handle = children().lock().ok().and_then(|m| m.get(&key).cloned());
                    resolver.spawn_blocking(move || {
                        let Some(handle) = handle else {
                            return Ok::<_, String>((-1.0, 0.0));
                        };
                        let result = if let Ok(mut guard) = handle.child.lock() {
                            if let Some(mut child) = guard.take() {
                                match child.wait() {
                                    Ok(st) => {
                                        let code = st.code().map_or(-1.0, f64::from);
                                        let sig = st.signal().map_or(0.0, f64::from);
                                        (code, sig)
                                    }
                                    Err(_) => (-1.0, 0.0),
                                }
                            } else {
                                (-1.0, 0.0)
                            }
                        } else {
                            (-1.0, 0.0)
                        };
                        if let Ok(mut map) = children().lock() {
                            map.remove(&key);
                        }
                        Ok(result)
                    })
                },
            )
        })
        .and_then(|module| {
            module.function("killChild", |_: &mut Cx, id: f64, sig: f64| -> f64 {
                let handle = children().lock().ok().and_then(|m| m.get(&(id as u32)).cloned());
                match handle {
                    Some(h) => f64::from(send_signal(h.pid, sig as i32)),
                    None => 0.0,
                }
            })
        })
        .expect("vela:node/child_process registers once");
}
