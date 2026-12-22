//! Promises and the job queues: `Promise`, `queueMicrotask`, `process.nextTick`, and
//! what runs when, as Node 26 runs it (fixtures' logs are Node's). The jobs run after the
//! main module, so each fixture ends with its log, an array read once they are done.
//! Every case runs with and without type evidence, each with and without a garbage
//! collection at every safe point.

use std::path::{Path, PathBuf};
use vela::{Options, Rt, Value};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/promises")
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
fn ticks_then_microtasks_in_node_order() {
    // An ES module's microtasks run before `nextTick`s (Node evaluates it in a microtask);
    // a CommonJS module's `nextTick`s run first.
    agree("order.mjs", "sync|p1|m1|p2|t1|t-from-m|t-from-t|p-from-t");
    agree("order.cjs", "sync|t1|t-from-t|p1|m1|p2|p-from-t|t-from-m");
}

#[test]
fn the_library_matches_node() {
    // Tick counts for promises and thenables, `finally`, the combinators, subclasses and
    // species, `withResolvers`, `try`, Node's and V8's error messages.
    agree(
        "library.mjs",
        "nonew TypeError: Promise constructor cannot be invoked without 'new'|noexec TypeError: Promise resolver undefined is not a function|exec1 TypeError: Promise resolver 1 is not a function|execobj TypeError: Promise resolver #<Object> is not a function|then-bad TypeError: Method Promise.prototype.then called on incompatible receiver #<Object>|resolve-bad TypeError: PromiseResolve called on non-object|reject-bad TypeError: PromiseReject called on non-object|finally-bad TypeError: Promise.prototype.finally called on non-object|all-bad TypeError: Promise.all called on non-object|qm TypeError: The \"callback\" argument must be of type function. Received type number (1) ERR_INVALID_ARG_TYPE|tick TypeError: The \"callback\" argument must be of type function. Received type string ('s') ERR_INVALID_ARG_TYPE|tick-obj TypeError: The \"callback\" argument must be of type function. Received an instance of Object ERR_INVALID_ARG_TYPE|cap TypeError: Promise resolve or reject function is not callable|sub true true true false|species true true|all/allSettled/any/length/name/prototype/race/reject/resolve/try/withResolvers|catch/constructor/finally/then|1/2/1/1/1|[object Promise]|[object process]|function|queueMicrotask|sync-end|t1|thenable-then-called|finally1|all-empty 0|any-empty 0|all5 number 5 is not iterable (cannot read property Symbol(Symbol.iterator))|exec-threw in-exec|first-wins 1|then-getter getter|wr ok|try 5|try-threw tx|qm-args 0|t2|thenable 5|finally-threw fx|all-rej no|settled fulfilled:1/rejected:x|any 2|any-agg AggregateError All promises were rejected 1,2 0 true true|race fast|all-gen 1,2|cycle Chaining cycle detected for promise #<Promise>|resolved-with-promise|t3|all 1,2,3|late-handled|t4|returned-promise|after-finally 7|finally-rethrew e|tick-args ab 2",
    );
}

#[test]
fn typed_handlers_fall_back() {
    agree("typed.ts", "micro|sum 1225|chain 11|chain-x NaN");
}

#[test]
fn unhandled_rejections_end_the_run() {
    // Node's default (`--unhandled-rejections=throw`): an error as it is, anything else
    // wrapped, with Node's message.
    fails("unhandled_error.js", "TypeError: bad");
    fails(
        "unhandled_value.js",
        "UnhandledPromiseRejection: This error originated either by throwing inside of an async function without a catch block, or by rejecting a promise which was not handled with .catch(). The promise rejected with the reason \"'str'\".",
    );
    // Handled before the queues ran dry: not reported.
    agree("handled_late.js", "caught 1");
    // A callback that throws is an uncaught exception.
    fails("throw_in_tick.js", "RangeError: tick");
}
