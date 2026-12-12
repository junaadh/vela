//! Async functions, arrows and methods: `await`'s tick counts, returns, `try` around
//! `await`, and what runs when, as Node 26 runs it (fixtures' logs are Node's). The jobs run after the
//! main module, so each fixture ends with its log, an array read once they are done.
//! Every case runs with and without type evidence, each with and without a garbage
//! collection at every safe point.

use std::path::{Path, PathBuf};
use vela::{Options, Rt, Value};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/async")
        .join(name)
}

/// What `name` gives in every configuration: its log, joined with `|`, or its error.
fn outcomes(name: &str) -> Vec<Result<String, String>> {
    let mut out = Vec::new();
    for gc_stress in [false, true] {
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
    for got in outcomes(name) {
        assert_eq!(got, Ok(expected.to_string()), "{name}");
    }
}

#[track_caller]
fn fails(name: &str, expected: &str) {
    for got in outcomes(name) {
        let error = got.expect_err(name);
        assert!(error.contains(expected), "{name}: {error}");
    }
}

#[test]
fn await_tick_counts_match_node() {
    // A value, a native promise (one tick), a thenable, a subclass, a rejection.
    agree(
        "ticks.js",
        "t1|value|native|rejected 1|t2|thenable|t3|subclass|three|t4|t5|t6",
    );
}

#[test]
fn returned_promises_take_the_extra_ticks() {
    agree(
        "returns.js",
        "t1|value 1|nothing undefined|t2|awaited 3|thenable 4|t3|promise 2|t4|t5|t6|t7|t8",
    );
}

#[test]
fn try_finally_loops_and_recursion_around_await() {
    // Also: the synchronous part runs in the call, and a throwing parameter default
    // rejects the promise instead of throwing.
    agree(
        "control.js",
        "try|sync body|after sync call true|bad default returned true|catch RangeError|override finally|rethrow finally|bad default|finally|override lost|rethrow first|args 4|from catch|steps 10|fib 55",
    );
}

#[test]
fn arrows_methods_and_function_objects() {
    agree(
        "functions.js",
        "named 2 function|arrow 1|TypeError|[object AsyncFunction] true true false AsyncFunction|[object Promise]|literal 3|arrow this outer arg|static 2",
    );
}

#[test]
fn typed_bodies_fall_back() {
    agree("typed.ts", "twice 42|twice-x NaN|sum 1225");
}

#[test]
fn async_functions_bring_in_the_prelude() {
    agree("bare.js", "f|g 2");
}

#[test]
fn an_unhandled_rejection_ends_the_run() {
    fails("unhandled.js", "TypeError: async bad");
}
