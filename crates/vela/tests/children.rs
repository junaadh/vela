//! Programs that start others: `fork`, `Worker`, and what travels between them. Each runs
//! the `vela` binary on a fixture; what it must print is Node's output for the same file.
#![cfg(all(unix, feature = "node"))]

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// `fixture` run with `options` before it and `args` after: what it printed. A channel that
/// never closes shows as a program that never ends, so there is a limit.
#[track_caller]
fn prints(options: &[&str], fixture: &str, args: &[&str], expected: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/children").join(fixture);
    let mut child = Command::new(env!("CARGO_BIN_EXE_vela"))
        .args(options)
        .arg(path)
        .args(args)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("vela runs");
    let start = Instant::now();
    while child.try_wait().expect("waiting on vela").is_none() {
        if start.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            panic!("{fixture} never ended");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let output = child.wait_with_output().expect("its output");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), expected, "{fixture}");
}

#[test]
fn messages_and_output_share_a_pipe() {
    prints(&[], "output_between_messages.js", &[], r#"["a",{"b":1}] true 80015"#);
}

#[test]
fn closing_the_port_ends_the_worker() {
    prints(&[], "port_close.js", &[], r#"got hi!
exit 0"#);
}

#[test]
fn a_throwing_message_listener_is_heard_and_the_next_message_arrives() {
    prints(&[], "throwing_listener.js", &[], r#"caught boom
after
exit 0"#);
}

#[test]
fn a_worker_shares_the_clock_and_hides_the_channel() {
    prints(&[], "worker_clock_and_env.js", &[], r#"true true [] true true"#);
}

#[test]
fn serialized_values_keep_their_types_and_cycles() {
    prints(&[], "clone.js", &[], r#"true true 10n true true /a/gi Uint16Array(2) [ 1, 2 ] [ 1, <1 empty item>, 3 ] false undef true { q: 1 } true 5 [ { k: 1 }, Set(2) { 1, 'x' } ]
Invalid Date [String: 's']"#);
}

#[test]
fn immediates_run_after_a_handled_throw() {
    prints(&[], "immediate_after_throw.js", &[], r#"caught b
tick
micro
imm
late"#);
}

#[test]
fn exec_argv_is_the_options_before_the_file() {
    prints(&["--no-warnings", "--expose-internals"], "exec_argv.js", &["--x", "y"], r#"[["--no-warnings","--expose-internals"],["--x","y"],null]"#);
}

#[test]
fn stdin_is_read_and_a_paused_one_lets_the_program_end() {
    prints(&[], "stdin.js", &[], "data 200000\niterate 200000\npaused left");
}
