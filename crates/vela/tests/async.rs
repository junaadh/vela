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

#[test]
fn async_generators_match_node() {
    // The request queue, `return` and `throw` in every state, `yield*`, `for await`
    // over async, array and sync iterables, closing on `break` and `throw`, the errors.
    agree(
        "generators.js",
        r##"[object AsyncGenerator] function true|g1 start|queued true|got b|{"value":1,"done":false}|{"value":2,"done":false}|{"value":3,"done":true}|{"done":true}|t1|t2|n1 1|t3|n2 2|n3 true|t4|t5|t6|g3 {"value":"p","done":false}|g4 boom|g4 after {"done":true}|g5 finally|g5 finally2|g5 ret {"value":9,"done":true}|g5 next {"done":true}|g6 ret {"value":5,"done":true}|g6 throw t6|g7 caught x|g7 {"value":2,"done":false}|g8 r8|g8b caught r8b|g8b {"value":1,"done":true}|g9 caught rr|g9 {"done":true}|n1|n2|nums closed|va|vb|s1|s2|sync return|nums closed|caught body|inner got X|outer r iret|{"value":"i1","done":false}|{"value":"s1","done":false}|{"value":"s2","done":false}|{"done":true}|{"done":true}|u1|u2|f1|u3|u4|f2|u5|f done|u6|u7|u8|TypeError: 5 is not async iterable|[object AsyncGeneratorFunction] [object AsyncGenerator] AsyncGenerator|TypeError: Method [AsyncGenerator].prototype.next called on incompatible receiver #<Object>|TypeError: Method [AsyncGenerator].prototype.next called on incompatible receiver [object Generator]|TypeError: Method [Generator].prototype.next called on incompatible receiver [object AsyncGenerator]|object false|false|TypeError: Iterator result 5 is not an object|d2 return|TypeError: The iterator does not provide a 'throw' method.|sync param"##,
    );
}

#[test]
fn async_generator_ticks_and_closing_match_node() {
    // `yield*`'s ticks (returns through it too), requests while the body runs or
    // awaits, `async *` methods, labeled `continue` out of `for await`, closing errors.
    agree(
        "generators_more.js",
        r##"a1|a2|a3|A1 {"value":1,"done":false}|a4|r2|a5|A2 {"done":true}|a6|a7|a8|a9|a10|b1|b2|b3|b4|b5|inner2 finally|b6|outer2 finally|b7|B {"value":7,"done":true}|b8|b9|b10|c1|c2|c3|c4|c5|c6|C {"value":8,"done":true}|c7|c8|c9|c10|d1|d2|d3|d4|d5|C2 {"value":9,"done":true}|d6|d7|d8|d9|d10|slow start|slow mid|D1 {"value":"x","done":false}|D2 {"value":"early","done":true}|D3 {"done":true}|E {"value":true,"done":false}|E2 1,2,s|E3 [object AsyncGeneratorFunction] gen object|F 11|src1 closed|F 21|src2 closed|G closed|G 1|H TypeError: Iterator result 5 is not an object|rej return|H2 orig|rej return|H3 close|I Iterator result 3 is not an object|syncRej return|J sv|K closed|K 10,20|inner5 caught boom|L {"value":2,"done":false}|M symbol Symbol(Symbol.asyncIterator) true|N true true false true|O 1,2,30,|p1|p2|p3|pv0|p4|p5|p6|pv1|p7|p8|p9|pv2|p10|p11|p12"##,
    );
}

#[test]
fn async_generators_in_typed_code() {
    agree("generators_typed.ts", "sum 20|v0/1|v2/2|v4/3|returned 3");
}

#[test]
fn top_level_await_runs_modules_in_node_order() {
    // A module that awaits holds back only the modules that import it; the others run
    // at their turn, between its ticks (`log.mjs` counts them).
    agree(
        "tla/order/main.mjs",
        "a start|b sync|d start|t1|a mid|d end|t2|e after d|t3|t4|t5|t6|t7|t8|t9|t10|t11|t12|a end|c sees A|main start|main got 5|x1|x2|g1|g2|main end",
    );
    // Shared dependencies that await, a module waiting on two, one that awaits after
    // its own dependencies finish (GatherAvailableAncestors' order).
    agree(
        "tla/graph/main.mjs",
        "fast start|slow start|t1|fast end|t2|w|slow end|t3|y|x|t4|x after|t5|z|main|t6|t7|main after|t8|t9|t10|t11|t12",
    );
}

#[test]
fn top_level_await_results_and_errors() {
    agree("tla/errors/value.mjs", "42");
    agree("tla/errors/detected.js", "detected");
    agree("tla/errors/typed.ts", "v42/6");
    agree(
        "tla/errors/require.cjs",
        "Error [ERR_REQUIRE_ASYNC_MODULE]: require() cannot be used on an ESM graph with top-level await. Use import() instead. To see where the top-level await comes from, use --experimental-print-required-tla.|code|true|ERR_REQUIRE_ASYNC_MODULE",
    );
    fails("tla/errors/rejects.mjs", "5");
    fails("tla/errors/rejected-dependency.mjs", "5");
    fails("tla/errors/throws-after.mjs", "sync after tla");
    fails("tla/errors/unsettled.mjs", "Detected unsettled top-level await");
}

#[test]
fn async_stack_traces_match_node() {
    // `at async f` frames from the awaiting functions, `Promise.all`, `allSettled` and
    // `any` (`at async Promise.all (index 0)`), async generators and `for await`, a
    // `then` callback's chain, anonymous functions, the 10-frame limit, method calls
    // placed at their property. The log is Node 26's.
    agree(
        "stacks.js",
        r##" Error: arrow
    at arrow (stacks.js:23:48)
    at async viaArrow (stacks.js:24:36)| Error: meth
    at K.m (stacks.js:26:41)
    at async K.s (stacks.js:26:82)|helper  Error: helper
    at helper (stacks.js:43:28)
    at callsHelper (stacks.js:44:51)
    at async outerHelper (stacks.js:45:39)|agenNext  Error: agen
    at agen (stacks.js:53:44)
    at async nextDirect (stacks.js:54:49)|two  Error: two
    at twoAwaiters (stacks.js:56:50)|cls  Error: cls
    at C.fail (stacks.js:62:85)
    at C.make (stacks.js:62:60)
    at async stacks.js:63:16| Error: boom
    at leaf (stacks.js:17:51)
    at async mid (stacks.js:18:34)
    at async top (stacks.js:19:30)| Error: boom
    at leaf (stacks.js:17:51)
    at async Promise.all (index 0)
    at async all (stacks.js:31:24)|inThen  Error: inthen
    at stacks.js:40:78
    at async inThen (stacks.js:40:34)
    at async outerThen (stacks.js:41:30)|allSettled  Error: settled
    at settledLeaf (stacks.js:47:50)
    at async Promise.allSettled (index 0)
    at async viaSettled (stacks.js:48:43)|any  Error: any
    at anyLeaf (stacks.js:50:46)
    at async Promise.any (index 0)
    at async viaAny (stacks.js:51:33)| Error: gen
    at gen (stacks.js:28:43)
    at async useGen (stacks.js:29:44)|deep  Error: deep
    at rec (stacks.js:60:58)
    at async rec (stacks.js:60:79)
    at async rec (stacks.js:60:79)
    at async rec (stacks.js:60:79)
    at async rec (stacks.js:60:79)
    at async rec (stacks.js:60:79)
    at async rec (stacks.js:60:79)
    at async rec (stacks.js:60:79)
    at async rec (stacks.js:60:79)
    at async rec (stacks.js:60:79)|ret  Error: t
    at thrower (stacks.js:36:48)
    at async awaitsRet (stacks.js:38:30)"##,
    );
}

#[test]
fn stack_capture_keeps_closure_identity_across_await() {
    agree("capture.js", "caller|empty|caller");
}
