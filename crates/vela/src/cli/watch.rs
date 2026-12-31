//! Keep the watcher alive across script exits and start each run in a fresh VM.
use clap::Args;
use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};
use vela::Error;
use vela_sys::watch;

#[derive(Args)]
pub struct Watch {
    /// Restart when the script or a loaded module changes.
    #[arg(long, conflicts_with = "check")]
    watch: bool,
    /// Watch a file or directory recursively instead of loaded modules.
    #[arg(long, value_name = "PATH", conflicts_with = "check")]
    watch_path: Vec<String>,
    /// Keep terminal output across restarts.
    #[arg(long)]
    watch_preserve_output: bool,
}

impl Watch {
    pub fn enabled(&self) -> bool {
        self.watch || !self.watch_path.is_empty()
    }

    pub fn run(
        &self,
        file: Option<&Path>,
        raw: &[String],
        script_args: &[String],
    ) -> Result<i32, Error> {
        use std::io::IsTerminal;
        let Some(file) = file else {
            eprintln!("node: --watch requires specifying a file");
            return Ok(9);
        };
        let mut command = Command::new(std::env::current_exe()?);
        // The child must not supervise itself. Never filter the script's arguments.
        let end = raw.len() - script_args.len();
        let mut args = raw[..end].iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--watch" => {}
                "--watch-path" => {
                    args.next();
                }
                _ if arg.starts_with("--watch-path=") => {}
                _ => {
                    command.arg(arg);
                }
            }
        }
        command.args(script_args);
        // Nor when NODE_OPTIONS says to watch. `process.env` does not show this.
        command.env(CHILD, "1");
        let label = std::iter::once(file.to_string_lossy().into_owned())
            .chain(script_args.iter().cloned())
            .collect::<Vec<_>>()
            .join(" ");
        watch::listen_for_shutdown()?;
        loop {
            let mut files = Files::new();
            let mut reports = if self.watch_path.is_empty() {
                let entry = std::path::absolute(file)?;
                let path = entry.canonicalize().or_else(|error| {
                    // A deleted entry can be recreated while watching.
                    match (entry.parent(), entry.file_name()) {
                        (Some(dir), Some(name)) => Ok(dir.canonicalize()?.join(name)),
                        _ => Err(error),
                    }
                })?;
                files.add(path)?;
                Some(Reports::open(&mut command)?)
            } else {
                for path in &self.watch_path {
                    files.ids.push(watch::supervise(path, true)?);
                }
                None
            };
            if watch::shutdown_signal() != 0 {
                return Ok(128 + watch::shutdown_signal());
            }
            files.begin();
            let mut child = command.spawn()?;
            let mut finished = false;
            let trigger = loop {
                if let Some(reports) = &mut reports
                    && let Err(error) = reports.receive(&mut files)
                {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error.into());
                }
                if !finished && let Some(status) = child.try_wait()? {
                    let message = if status.success() {
                        "Completed running"
                    } else {
                        "Failed running"
                    };
                    say(&format!("{message} '{label}'. Waiting for file changes before restarting..."));
                    finished = true;
                }
                let trigger = files.changed();
                if watch::shutdown_signal() != 0 || trigger.is_some() {
                    break trigger;
                }
            };
            if !finished {
                // Give the server a chance to release sockets before restarting.
                vela_node::send_signal(child.id(), 15);
                let deadline = std::time::Instant::now() + Duration::from_secs(2);
                while child.try_wait()?.is_none() {
                    if std::time::Instant::now() >= deadline {
                        child.kill()?;
                        child.wait()?;
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            if watch::shutdown_signal() != 0 {
                return Ok(128 + watch::shutdown_signal());
            }
            if !self.watch_preserve_output && std::io::stdout().is_terminal() {
                print!("\x1b[2J\x1b[H");
            }
            if let Some(trigger) = trigger {
                say(&format!("Change detected in '{}'", trigger.display()));
            }
            say(&format!("Restarting '{label}'"));
        }
    }
}

/// What the supervisor says is on stdout, as Node's is; the program goes on without one.
fn say(message: &str) {
    let _ = writeln!(io::stdout(), "{message}");
}

/// How far a file's change time may lag the clock: some kernels stamp files with the time
/// of their last tick.
const CLOCK_STEP: Duration = Duration::from_millis(10);

// One backend per directory, even for packages containing many files.
struct Files {
    /// When the run started. It saw every change made before.
    since: SystemTime,
    ids: Vec<u32>,
    directories: HashSet<PathBuf>,
    modules: HashSet<PathBuf>,
}

impl Files {
    fn new() -> Self {
        Self { since: SystemTime::UNIX_EPOCH, ids: Vec::new(), directories: HashSet::new(), modules: HashSet::new() }
    }

    /// Called right before a run starts. After the wait, even a file stamped with a late
    /// clock is stamped after `since`, and nothing written before this call is.
    fn begin(&mut self) {
        self.since = SystemTime::now();
        std::thread::sleep(CLOCK_STEP);
    }

    fn add(&mut self, path: PathBuf) -> io::Result<()> {
        if let Some(dir) = path.parent()
            && self.directories.insert(dir.to_owned())
        {
            self.ids.push(watch::supervise(&dir.to_string_lossy(), false)?);
        }
        self.modules.insert(path);
        Ok(())
    }

    /// A file that did.
    fn changed(&self) -> Option<PathBuf> {
        watch::changed(&self.ids, Duration::from_millis(75), |path| {
            (self.modules.is_empty() || self.modules.contains(path)) && self.is_new(path)
        })
    }

    /// Whether `path` changed after the run started. macOS can report a change long after
    /// it was made, even one from before the watch began. The change time, unlike the
    /// modification time, also moves when an editor renames a finished file into place.
    fn is_new(&self, path: &Path) -> bool {
        // Gone, or not readable: a change.
        let Ok(file) = path.symlink_metadata() else {
            return true;
        };
        let changed = Duration::new(file.ctime().max(0) as u64, file.ctime_nsec() as u32);
        SystemTime::UNIX_EPOCH + changed >= self.since
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        for id in &self.ids {
            watch::stop(*id);
        }
    }
}

// Private channel for NUL-delimited module paths. The script keeps all
// three standard streams and the supervisor never parses program output.
const CHANNEL: &str = "__VELA_WATCH_SOCKET";
/// Set for the program a supervisor runs, which does not supervise one itself.
pub const CHILD: &str = "__VELA_WATCH_CHILD";
static SOCKET: OnceLock<UnixStream> = OnceLock::new();

pub fn reporter() -> Option<fn(&Path)> {
    let socket = UnixStream::connect(std::env::var_os(CHANNEL)?).ok()?;
    SOCKET.set(socket).ok()?;
    Some(|path| {
        let mut bytes = path.as_os_str().as_bytes().to_vec();
        bytes.push(0);
        let _ = SOCKET.get().unwrap().write_all(&bytes);
    })
}

struct Reports {
    _dir: tempfile::TempDir,
    listener: UnixListener,
    stream: Option<UnixStream>,
    pending: Vec<u8>,
}

impl Reports {
    fn open(command: &mut Command) -> io::Result<Self> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("modules");
        let listener = UnixListener::bind(&path)?;
        listener.set_nonblocking(true)?;
        command.env(CHANNEL, path);
        Ok(Self {
            _dir: dir,
            listener,
            stream: None,
            pending: Vec::new(),
        })
    }

    fn receive(&mut self, files: &mut Files) -> io::Result<()> {
        if self.stream.is_none() {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(true)?;
                    self.stream = Some(stream);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(error) => return Err(error),
            }
        }
        match self.stream.as_mut().unwrap().read_to_end(&mut self.pending) {
            Err(error) if error.kind() != io::ErrorKind::WouldBlock => return Err(error),
            _ => {}
        }
        if let Some(last) = self.pending.iter().rposition(|&byte| byte == 0) {
            for bytes in self.pending[..last].split(|&byte| byte == 0) {
                let path = Path::new(std::ffi::OsStr::from_bytes(bytes));
                if let Ok(real) = path.canonicalize() {
                    files.add(real)?;
                }
            }
            self.pending.drain(..=last);
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn changes_from_before_the_run_are_not_new() {
    let dir = tempfile::tempdir().unwrap();
    let (path, other) = (dir.path().join("a.mjs"), dir.path().join("b.mjs"));
    std::fs::write(&path, "1").unwrap();
    std::fs::write(&other, "2").unwrap();
    let mut files = Files::new();
    assert!(files.is_new(&path));
    files.begin();
    assert!(!files.is_new(&path) && !files.is_new(&other));
    // An old file moved over it keeps its modification time.
    std::fs::rename(&other, &path).unwrap();
    assert!(files.is_new(&path), "replaced");
    assert!(files.is_new(&other), "gone");
}
