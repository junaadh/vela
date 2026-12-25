//! Timers and Node's event loop: `setTimeout`, `setInterval`, `setImmediate`, their
//! `clear` functions and `Timeout` objects, in the order Node 26 runs them (fixtures'
//! logs are Node's). The loop runs after the main module, so each fixture ends with its
//! log, an array read once the loop is done. Every case runs with and without type
//! evidence; those whose order does not depend on timing also with a garbage collection
//! at every safe point.

use std::path::{Path, PathBuf};
use vela::{Options, Rt, Value};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/timers")
        .join(name)
}

/// What `name` gives in every configuration: its log, joined with `|`, or its error.
fn outcomes(name: &str, stress: &[bool]) -> Vec<Result<String, String>> {
    let mut out = Vec::new();
    for &gc_stress in stress {
        for use_type_evidence in [false, true] {
            let mut rt = Rt::new();
            rt.set_options(Options { use_type_evidence });
            rt.set_gc_stress(gc_stress);
            out.push(
                rt.run(fixture(name))
                    .map_err(|error| error.to_string())
                    .map(|value| match value {
                        Value::Array(items) => items
                            .iter()
                            .map(|item| match item {
                                Value::String(units) => String::from_utf16_lossy(units),
                                other => format!("{other:?}"),
                            })
                            .collect::<Vec<_>>()
                            .join("|"),
                        other => format!("{other:?}"),
                    }),
            );
        }
    }
    out
}

#[track_caller]
fn agree(name: &str, expected: &str) {
    for got in outcomes(name, &[false, true]) {
        assert_eq!(got, Ok(expected.to_string()), "{name}");
    }
}

/// `agree` for a fixture whose order depends on when its timers were set: a collection
/// at every safe point slows the main module enough to change which timers are due
/// together, as a slow main module would in Node.
#[track_caller]
fn agree_timed(name: &str, expected: &str) {
    for got in outcomes(name, &[false]) {
        assert_eq!(got, Ok(expected.to_string()), "{name}");
    }
}

#[track_caller]
fn fails(name: &str, expected: &str) {
    for got in outcomes(name, &[false, true]) {
        let error = got.expect_err(name);
        assert!(error.contains(expected), "{name}: {error}");
    }
}

#[test]
fn phases_ticks_and_microtasks_match_node() {
    agree_timed(
        "phases.js",
        "immediate 1 this true|immediate 2|immediate from immediate|timer 1|tick from timer 1|micro from timer 1|timer 2|immediate from timer|tick from immediate|timeout from timer|args xy this true|interval 1|interval 2|interval 3",
    );
}

#[test]
fn timers_run_before_immediates_on_the_first_turn() {
    // Node leaves this to chance; Vela picks timers first (docs/async.md).
    agree_timed("first_turn.js", "timeout|immediate");
}

#[test]
fn unref_ref_refresh_and_close() {
    agree_timed(
        "refs.js",
        "hasRef true true false|close true|unref immediate, run while timers keep the loop|ref again|refreshed 0|refreshed 1",
    );
}

#[test]
fn clearing_and_argument_errors() {
    agree(
        "clear.js",
        "id number|cleared hasRef false|ERR_INVALID_ARG_TYPE: The \"callback\" argument must be of type function. Received type number (1)|ERR_INVALID_ARG_TYPE: The \"callback\" argument must be of type function. Received type string ('s')|ERR_INVALID_ARG_TYPE: The \"callback\" argument must be of type function. Received null|The \"callback\" argument must be of type function. Received an instance of Object|number not handed out still runs",
    );
}

#[test]
fn immediates_let_go_of_their_callbacks() {
    agree(
        "immediate_done.js",
        "cleared undefined|inside function|in a microtask undefined|in the next one undefined",
    );
}

#[test]
fn delays_convert_and_order() {
    // Node also warns on stderr about NaN, negative and overflowing delays; Vela does not.
    agree_timed("delays.js", "NaN|-5|2**31|undefined|10.5|'120'|200");
}

#[test]
fn await_across_timers() {
    agree(
        "async.ts",
        "slept 20|all 10,5|after null|done|immediate after await",
    );
}

#[test]
fn the_run_waits_for_its_timers() {
    let start = std::time::Instant::now();
    agree_timed("delays.js", "NaN|-5|2**31|undefined|10.5|'120'|200");
    // Two configurations, each waiting for the 200 ms timer.
    assert!(start.elapsed() >= std::time::Duration::from_millis(400));
}

#[test]
fn a_throwing_timer_ends_the_run() {
    fails("throws.js", "RangeError: from a timer");
}
