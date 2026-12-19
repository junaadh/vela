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

#[test]
fn stdin_eof_and_ipc_messages_are_independent() {
    prints(&[], "channel_stdin.js", &[], "fork 100000 0 255\nworker 100000 0 255");
}

#[test]
fn node_flags_apply_before_bootstrap_and_stop_at_the_script() {
    let output = Command::new(env!("CARGO_BIN_EXE_vela"))
        .args([
            "--expose-internals", "--no-warnings", "--no-deprecation", "--trace-warnings",
            "--trace-deprecation", "--pending-deprecation", "--expose_gc", "--stack-trace-limit=3",
        ])
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/children/node_flags.cjs"))
        .arg("--warnings")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.stderr.is_empty(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.stdout, b"true true true true true false\n3 function --warnings\nWarning visible\ndone\n");
}

#[test]
fn invalid_stack_limit_does_not_run_the_program() {
    let output = Command::new(env!("CARGO_BIN_EXE_vela"))
        .args(["--stack-trace-limit=bad", "-e", "console.log('ran')"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(9));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--stack-trace-limit=bad"));
}

#[test]
fn syntax_check_does_not_load_or_execute_the_script() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("check.mjs");
    std::fs::write(&file, "import './missing.js'; throw new Error('ran');").unwrap();
    let check = |flag: &str| Command::new(env!("CARGO_BIN_EXE_vela")).arg(flag).arg(&file).output().unwrap();
    let valid = check("--check");
    assert!(valid.status.success());
    assert!(valid.stdout.is_empty() && valid.stderr.is_empty());
    std::fs::write(&file, "const value = ;").unwrap();
    let invalid = check("-c");
    assert_eq!(invalid.status.code(), Some(1));
    assert!(invalid.stdout.is_empty());
    let diagnostic = String::from_utf8_lossy(&invalid.stderr);
    assert!(diagnostic.contains("check.mjs:1:") && diagnostic.contains("SyntaxError:"), "{diagnostic}");
}

#[test]
fn run_forwards_node_options_and_keeps_compiler_options_local() {
    prints(&["run", "--no-types", "-A", "all", "--expose_gc", "-C", "dev", "--no-warnings"],
        "exec_argv.js", &["--", "--warnings"],
        r#"[["--expose_gc","-C","dev","--no-warnings"],["--warnings"],null]"#);
    prints(&["run", "-A", "all", "--expose-internals", "--no-warnings", "--no-deprecation",
        "--trace-warnings", "--trace-deprecation", "--pending-deprecation", "--expose_gc",
        "--stack-trace-limit=3"], "node_flags.cjs", &["--", "--warnings"],
        "true true true true true false\n3 function --warnings\nWarning visible\ndone");
}

#[test]
fn clap_lists_node_options_and_rejects_unknown_switches() {
    for args in [vec!["--help"], vec!["run", "--help"], vec!["completions", "zsh"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_vela")).args(args).output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && text.contains("--expose-gc") && text.contains("--stack-trace-limit"), "{text}");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_vela"))
        .args(["--expose-gcc", "-e", "console.log('ran')"]).output().unwrap();
    assert_eq!(output.status.code(), Some(9));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--expose-gcc"));
}

#[test]
fn blob_urls_and_global_promise_timers_match_node() {
    prints(&[], "blob_timers.cjs", &[], "true true\ntrue true Blob text/plain 5\nundefined 5\nhello");
}

#[test]
fn print_eval_short_options_and_unrefed_immediates() {
    for args in [vec!["-pe"], vec!["-p", "-e"], vec!["-p"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_vela")).args(args)
            .arg("const x = 40; setImmediate(() => console.log('unexpected')).unref();\nx + 2; // end")
            .output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(output.stdout, b"42\n");
    }
}

#[test]
fn watch_file_deletion_returns_zero_stats_of_the_requested_type() {
    prints(&[], "watch_delete.cjs", &[], "number 0 3 0 0\nbigint 0 3 0 0");
}
