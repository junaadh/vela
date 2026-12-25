//! `--process-timeout`: ends a program that still runs after some time, and says what it was doing.
//! Node's `ProcessTimeoutWatchdog` (src/node_watchdog.cc). A thread of its own waits for the
//! deadline and asks the loop's thread, which looks for that between instructions. That one tells
//! what kept it and exits; when it does not answer, the watching thread ends the process.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use vela_host::{FromJs, Registry};
use vela_vm::{Cx, RunError, StackFrame};

use crate::report::{Kept, stack_lines, stack_places, tells_kept};

/// How long the loop's thread may take to answer, and then to tell and exit.
const RESPONSE: Duration = Duration::from_millis(2000);
const EXIT: Duration = Duration::from_millis(5000);
/// How much of that its workers may take for their parts of the report.
const WORKERS: Duration = Duration::from_millis(2000);
/// How many places of the stack it tells.
const FRAMES: usize = 10;
/// `ExitCode::kProcessTimeout`.
pub const EXIT_CODE: u8 = 124;

/// Waiting for the deadline.
const ARMED: u8 = 0;
/// The loop's thread was asked to stop.
const FIRED: u8 = 1;
/// It tells what kept it, and exits.
const HANDLING: u8 = 2;
/// The program has ended, the process not yet.
const STOPPING: u8 = 3;
static PHASE: AtomicU8 = AtomicU8::new(ARMED);

struct Given {
    /// As on the command line.
    duration: String,
    report: bool,
}
static GIVEN: OnceLock<Given> = OnceLock::new();

/// `ParseDurationMilliseconds`: a positive integer and its unit.
fn parse(text: &str) -> Option<Duration> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let (amount, unit) = text.split_at(digits);
    let unit = match unit {
        "ms" => 1,
        "s" => 1000,
        "m" => 60 * 1000,
        "h" => 60 * 60 * 1000,
        _ => return None,
    };
    let most = u64::MAX / 2 / 1_000_000;
    amount.parse::<u64>().ok().filter(|&amount| amount != 0 && amount <= most / unit).map(|amount| Duration::from_millis(amount * unit))
}

/// Ends this process `duration` after its start, with a diagnostic report if `report`. The error is
/// Node's text.
pub fn start(duration: &str, report: bool) -> Result<(), String> {
    let Some(timeout) = parse(duration) else {
        return Err(format!(
            "invalid value for --process-timeout: '{duration}'. Expected a positive integer followed by a unit (ms, s, m or h), e.g. 30s"
        ));
    };
    // Longer than the clock counts is never.
    let Some(deadline) = crate::started().checked_add(timeout) else { return Ok(()) };
    if GIVEN.set(Given { duration: duration.to_owned(), report }).is_err() {
        return Ok(());
    }
    vela_host::on_request(|| PHASE.load(Ordering::Acquire) == FIRED, attend);
    let main = vela_host::LoopWaker::current();
    let watch = move || {
        std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
        if PHASE.compare_exchange(ARMED, FIRED, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            main.wake();
            if left_in(FIRED, RESPONSE) {
                force(&format!(
                    "{}The main thread did not respond within {}ms. It is likely blocked in a synchronous native operation, e.g. \
                     child_process.execSync() or a native addon, so no JavaScript stack or resource information is available.\n",
                    header(),
                    RESPONSE.as_millis()
                ));
            }
            if left_in(HANDLING, EXIT) {
                force(&format!(
                    "(node:{}) The process did not finish exiting within {}ms after --process-timeout expired. Forcing exit.\n",
                    std::process::id(),
                    EXIT.as_millis()
                ));
            }
        } else if left_in(STOPPING, RESPONSE) {
            force(&format!("{}The process did not finish exiting after the event loop had stopped.\n", header()));
        }
    };
    std::thread::Builder::new().name("ProcessTimeout".into()).stack_size(64 * 1024).spawn(watch).map(drop).map_err(|error| error.to_string())
}

/// Whether `phase` still is what it is after `time`.
fn left_in(phase: u8, time: Duration) -> bool {
    let until = Instant::now() + time;
    while PHASE.load(Ordering::Acquire) == phase {
        if Instant::now() >= until {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn force(message: &str) -> ! {
    eprint!("{message}");
    vela_sys::process::exit_now(EXIT_CODE.into())
}

fn header() -> String {
    let duration = GIVEN.get().map_or("", |given| &given.duration);
    format!("(node:{}) Process timed out after {duration} (--process-timeout). Exiting with code {EXIT_CODE}.\n", std::process::id())
}

/// Whether the deadline has passed and the program was stopped for it.
pub fn expired() -> bool {
    matches!(PHASE.load(Ordering::Acquire), FIRED | HANDLING)
}

/// The program has ended: what is left is to exit.
pub fn stopping() {
    let _ = PHASE.compare_exchange(ARMED, STOPPING, Ordering::AcqRel, Ordering::Acquire);
}

/// Whether the loop's thread is to [tell] now: once.
pub fn takes_over() -> bool {
    PHASE.compare_exchange(FIRED, HANDLING, Ordering::AcqRel, Ordering::Acquire).is_ok()
}

thread_local! {
    static IN_TIMERS: Cell<bool> = const { Cell::new(false) };
}

/// While it lives, the callbacks of timers run.
pub struct Timers;

impl Timers {
    pub fn run() -> Self {
        IN_TIMERS.set(true);
        Self
    }
}

impl Drop for Timers {
    fn drop(&mut self) {
        IN_TIMERS.set(false);
    }
}

/// The deadline has passed while a script runs, which ends here: not even its `finally` blocks run.
fn attend(host: &Registry, cx: &mut Cx) -> Result<(), RunError> {
    if takes_over() {
        let (frames, limit) = (cx.frames(FRAMES), cx.heap_statistics().1);
        let kept = tells_kept(cx).and_then(|function| {
            let this = cx.undefined();
            let kept = cx.call(function, this, &[]).ok()?;
            Kept::from_js(cx, kept).ok()
        });
        tell(cx, host, &frames, kept.unwrap_or_default(), limit);
    }
    Err(RunError::Interrupted)
}

/// Tells what the loop's thread was doing, `frames` innermost first, and what keeps the loop alive.
/// `FormatProcessTimeoutDiagnostics`. No script runs after it.
pub fn tell(cx: &mut Cx, host: &Registry, frames: &[StackFrame], kept: Kept, limit: usize) {
    vela_host::stop_scripts();
    let in_timer = IN_TIMERS.get();
    let mut told = header();
    if frames.is_empty() {
        told.push_str("Main thread was not executing JavaScript.\n");
    } else {
        told.push_str("Main thread was executing JavaScript:\n");
        for (name, place) in stack_places(frames) {
            told.push_str(&if name.is_empty() { format!("    at {place}\n") } else { format!("    at {name} ({place})\n") });
        }
    }
    let resources = crate::report::resources(cx, host, &kept, in_timer);
    if resources.is_empty() {
        told.push_str("No resources keeping the event loop alive were found.\n");
    } else {
        told.push_str("Resources keeping the event loop alive:\n");
        for resource in resources {
            told.push_str(&format!("    {}", resource.name));
            if resource.count > 1 {
                told.push_str(&format!(" x{}", resource.count));
            }
            if !resource.details.is_empty() {
                told.push_str(&format!(" ({})", resource.details));
            }
            told.push('\n');
        }
    }
    eprint!("{told}");
    if GIVEN.get().is_some_and(|given| given.report) {
        crate::report::timed_out(cx, stack_lines(frames), kept.1, limit, Instant::now() + WORKERS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_are_nodes() {
        for (text, ms) in [("600000ms", 600_000), ("30s", 30_000), ("5m", 300_000), ("1h", 3_600_000)] {
            assert_eq!(parse(text), Some(Duration::from_millis(ms)), "{text}");
        }
        for text in ["", "30", "0s", "0ms", "1.5s", "-1s", "1d", "s", "abc", " 1s", "1s ", "99999999999999999999h", "9999999999999h"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
