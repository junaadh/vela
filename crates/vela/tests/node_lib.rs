//! Node's library as ported (`vela-node`), against what Node gives.
//!
//! Internal modules (`node:internal/*`) only the built-ins can import, so each fixture
//! `<name>.ts` is added as a trusted source (`probe:<name>`) that imports them, and run
//! through `<name>.mjs`. `<name>.node.js` is the same checks for
//! `node --expose-internals`, which gave the expected text.
#![cfg(feature = "node")]

use std::path::PathBuf;
use vela::{Rt, Value};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/node_lib").join(name)
}

fn agree(name: &str, expected: &str) {
    let probe = std::fs::read_to_string(fixture(&format!("{name}.ts"))).unwrap();
    let mut rt = Rt::new();
    rt.add_source(format!("probe:{name}"), probe);
    let got = rt.run(fixture(&format!("{name}.mjs"))).map_err(|error| error.to_string());
    let got = match got {
        Ok(Value::String(units)) => String::from_utf16_lossy(&units),
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!(got, expected, "{name}");
}

#[test]
fn errors_validators_and_inspect() {
    agree("internals", "str TypeError ERR_INVALID_ARG_TYPE: The \"path\" argument must be of type string. Received type number (5)\nstr2=undefined\nobj TypeError ERR_INVALID_ARG_TYPE: The \"options\" argument must be of type object. Received null\narr TypeError ERR_INVALID_ARG_TYPE: The \"options\" argument must be of type object. Received an instance of Array\nint RangeError ERR_OUT_OF_RANGE: The value of \"n\" is out of range. It must be an integer. Received 1.5\nint2 RangeError ERR_OUT_OF_RANGE: The value of \"n\" is out of range. It must be >= -9007199254740991 && <= 9007199254740991. Received 1_152_921_504_606_847_000\noneof TypeError ERR_INVALID_ARG_VALUE: The argument 'mode' must be one of: 'a', 'b'. Received 'c'\nsig TypeError ERR_UNKNOWN_SIGNAL: Unknown signal: sigint (signals must use all capital letters)\nnum RangeError ERR_OUT_OF_RANGE: The value of \"x\" is out of range. It must be >= 0 && <= 10. Received NaN\nfmt=a:42:7:{\"a\":1} 'z'\ninsp=\"it's \\n\"\ninsp2=[ 1, 'a', { b: -0, c: 10n } ]\ntoString=TypeError [ERR_INVALID_ARG_TYPE]: The \"a\" argument must be of type string. Received type number (1)\ninst=The \"a\" argument must be of type string. Received an instance of Map\nfn=The \"a\" argument must be of type string or an instance of Buffer or URL. Received function foo\nstack=TypeError [ERR_INVALID_ARG_TYPE]: The \"p\" argument must be of type string. Received type number (1)");
}

#[test]
fn upgrade_hands_off_the_socket_and_buffered_bytes() {
    let rt = Rt::new();
    let Value::String(units) = rt.run(fixture("upgrade.mjs")).unwrap() else {
        panic!("expected the upgrade event log");
    };
    assert_eq!(String::from_utf16_lossy(&units), "true|true|first|0|second");
}

#[cfg(feature = "cli")]
#[test]
fn socket_batches_corked_writes_in_order() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_vela"))
        .arg(fixture("socket_batch.mjs"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.stdout, "abcé 123 3\n".as_bytes());
}

#[test]
fn socket_readiness_survives_close_and_slot_reuse() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_vela"))
        .arg(fixture("socket_reuse.mjs"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.stdout, b"tcp\nudp1\nudp2\n");
}

#[test]
fn empty_context_does_not_inspect_the_sandbox() {
    let Value::String(units) = Rt::new().run(fixture("context.mjs")).unwrap() else {
        panic!("expected the context results");
    };
    assert_eq!(String::from_utf16_lossy(&units), "undefined|42");
}

#[cfg(feature = "cli")]
fn prints_as_node(name: &str) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_vela")).arg(fixture(&format!("{name}.cjs"))).output().expect("vela runs");
    let expected = std::fs::read_to_string(fixture(&format!("{name}.txt"))).expect("what Node prints");
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{}", String::from_utf8_lossy(&out.stderr));
}

#[cfg(feature = "cli")]
#[test]
fn resources_and_clones() {
    prints_as_node("resources");
}

#[cfg(feature = "cli")]
#[test]
fn idle_and_cpu_time() {
    prints_as_node("idle");
}

#[cfg(feature = "cli")]
#[test]
fn http_connections_close_when_idle() {
    prints_as_node("http_keep_alive");
}

#[cfg(feature = "cli")]
#[test]
fn http2_streams_outlive_their_session_quietly() {
    prints_as_node("http2_finished_session");
}

#[cfg(feature = "cli")]
#[test]
fn http2_frames_get_nghttp2s_answers() {
    prints_as_node("http2_frames");
}

#[cfg(feature = "cli")]
#[test]
fn http2_sessions_between_both_ends() {
    prints_as_node("http2_session");
}

#[cfg(feature = "cli")]
#[test]
fn http2_statistics_outlive_the_connection() {
    prints_as_node("http2_statistics");
}

#[cfg(feature = "cli")]
#[test]
fn http2_over_streams_of_javascripts() {
    prints_as_node("http2_streams");
}

#[test]
fn stopped_vm_scripts() {
    prints_as_node("vm_limits");
}

#[cfg(feature = "cli")]
#[test]
fn memory_timers_and_workers() {
    prints_as_node("memory");
}

#[cfg(feature = "cli")]
#[test]
fn repl_contexts_syntax_errors_and_writes() {
    prints_as_node("repl");
}

/// `-i` with no script runs Node's REPL on stdin, banner included.
#[cfg(feature = "cli")]
#[test]
fn interactive_flag_runs_nodes_repl() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_vela"))
        .arg("-i")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("vela runs");
    child.stdin.take().unwrap().write_all(b"1 + 1\nlet x y;\nmodule.id\n.exit\n").unwrap();
    let out = child.wait_with_output().unwrap();
    // What `node -i` (Node 26.12.1) prints for the same input.
    let expected = "Welcome to Node.js v26.12.1.\nType \".help\" for more information.\n> 2\n> let x y;\n      ^\n\nUncaught SyntaxError: Unexpected identifier 'y'\n> '<repl>'\n> ";
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected);
}
