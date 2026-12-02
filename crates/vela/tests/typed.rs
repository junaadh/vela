//! Phase B: type evidence removes work, and a wrong annotation deoptimizes into the generic
//! copy without changing the JavaScript result.

use std::path::Path;
use vela::{Options, Rt, Value};
use vela_ir::{Op, Terminator, text};

fn run(source: &str, use_type_evidence: bool) -> Result<Value, String> {
    let mut rt = Rt::new();
    rt.module("host")
        .function("str", |s: &str| s.to_owned())
        .unwrap();
    rt.set_options(Options { use_type_evidence });
    rt.run_source(Path::new("case.ts"), source)
        .map_err(|error| error.to_string())
}

/// Runs with and without type evidence and checks both against `expected`.
#[track_caller]
fn agree(source: &str, expected: Value) {
    assert_eq!(
        run(source, false),
        Ok(expected.clone()),
        "generic: {source}"
    );
    assert_eq!(run(source, true), Ok(expected), "typed: {source}");
}

#[test]
fn wrong_parameter_annotations_fall_back_at_entry() {
    let source = r#"
        function sum(n: number, step: number) {
            let total: number = 0;
            let i: number = 0;
            while (i < n) { total = total + step; i = i + 1; }
            return total;
        }
        sum(3, "x");
    "#;
    agree(source, Value::from("0xxx"));
    agree(&source.replace(r#""x""#, "2"), Value::Number(6.0));
}

#[test]
fn a_failed_write_guard_resumes_mid_loop() {
    // `pick` returns numbers until i reaches 3, then a string: the typed loop deoptimizes in
    // its fourth iteration and the generic copy finishes the loop with string concatenation.
    let source = r#"
        function pick(i) { if (i < 3) { return i; } return "s"; }
        function run(n: number) {
            let total: number = 0;
            let i: number = 0;
            while (i < n) {
                let v: number = pick(i);
                total = total + v;
                i = i + 1;
            }
            return total;
        }
        run(5);
    "#;
    agree(source, Value::from("3ss"));
}

#[test]
fn deoptimization_keeps_values_already_computed_in_the_statement() {
    // The failing write happens between other argument evaluations of one call.
    let source = r#"
        import { str } from "host";
        function three(a, b, c) { return a + b + c; }
        function run() {
            let x: number = 1;
            let r = three(x + 1, x = str("q"), x);
            return r;
        }
        run();
    "#;
    agree(source, Value::from("2qq"));
}

#[test]
fn inferred_local_types_hold_until_a_write_disagrees() {
    agree(
        r#"function f() { let s = ""; let i = 0; while (i < 3) { s = s + i; i = i + 1; } return s; } f();"#,
        Value::from("012"),
    );
    agree(
        r#"function f() { let n = 1; n = n + 1; n = "two"; return n + n; } f();"#,
        Value::from("twotwo"),
    );
    agree(
        "function f(b: boolean) { let x = -1; if (b) { x = 2 * x; } return x; } f(true);",
        Value::Number(-2.0),
    );
}

#[test]
fn typed_reads_still_respect_the_temporal_dead_zone() {
    for types in [false, true] {
        let error = run(
            "function f() { let y: number = x; let x: number = 1; return y; } f();",
            types,
        )
        .unwrap_err();
        assert!(error.contains("before initialization"), "{error}");
    }
}

#[test]
fn closures_capture_only_what_they_mention() {
    let source = r#"
        function run(n: number) {
            let total: number = 0;
            let unused: number = 5;
            const step = (x: number) => x + n;
            let i: number = 0;
            while (i < n) { total = step(total); i = i + 1; }
            return total + unused;
        }
        run(4);
    "#;
    agree(source, Value::Number(21.0));
    let ir = vela_front::compile_source(
        Path::new("c.ts"),
        source,
        Options {
            use_type_evidence: true,
        },
    )
    .unwrap();
    let closures: Vec<_> = ir
        .functions
        .iter()
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.instructions)
        .filter_map(|instruction| match &instruction.op {
            Op::Closure { function, captures } if function.contains("@closure") => {
                Some(captures.len())
            }
            _ => None,
        })
        .collect();
    // One closure value per copy, each capturing only `n`.
    assert_eq!(closures, [1, 1]);
}

#[test]
fn annotated_loops_run_without_guards_or_generic_operations() {
    let source = r#"
        function run(n: number) {
            let s: number = 0;
            let i: number = 0;
            while (i < n) { s = s + i * 2; i = i + 1; }
            return s;
        }
        run(10);
    "#;
    let ir = vela_front::compile_source(
        Path::new("loop.ts"),
        source,
        Options {
            use_type_evidence: true,
        },
    )
    .unwrap();
    // Round-trips through the assembly form.
    assert_eq!(text::parse(&text::print(&ir)).unwrap(), ir);
    let run = ir.functions.iter().find(|f| f.name == "0:run").unwrap();
    let guards = run
        .blocks
        .iter()
        .filter(|block| matches!(block.terminator, Terminator::Guard { .. }))
        .count();
    assert_eq!(guards, 1, "only the parameter is checked, once at entry");
    // The typed copy comes first and ends where the generic entry (block 0) begins.
    let typed = run.blocks.iter().take_while(|block| block.id.0 != 0);
    let ops: Vec<_> = typed
        .flat_map(|block| &block.instructions)
        .map(|instruction| &instruction.op)
        .collect();
    assert!(!ops.iter().any(|op| matches!(
        op,
        Op::JsAdd(..) | Op::JsMul(..) | Op::JsLess(..) | Op::LocalGet(_) | Op::Truthy(_)
    )));
    assert!(ops.iter().any(|op| matches!(op, Op::NumberMul(..))));
    agree(source, Value::Number(90.0));
}

/// Runs `source` with type evidence on or off and returns its result and execution counters.
fn counted(source: &str, use_type_evidence: bool) -> (Value, vela::Stats) {
    let mut rt = Rt::new();
    rt.set_options(Options { use_type_evidence });
    rt.set_counting(true);
    let value = rt.run_source(Path::new("case.ts"), source).unwrap();
    (value, rt.stats())
}

#[test]
fn counters_report_typed_work_and_deoptimizations() {
    let source = r#"
        function run(n: number) {
            let s: number = 0;
            let i: number = 0;
            while (i < n) { s = s + i * 2; i = i + 1; }
            return s;
        }
        run(100);
    "#;
    let (value, typed) = counted(source, true);
    assert_eq!(value, Value::Number(9900.0));
    assert_eq!(typed.generic_ops, 0, "{typed:?}");
    assert_eq!(typed.guards, 1, "{typed:?}");
    assert_eq!(typed.guard_failures, 0, "{typed:?}");
    assert!(typed.typed_ops >= 400, "{typed:?}");

    // A wrong parameter annotation fails once, at entry. The generic copy it falls back to has
    // no resume points left in it, so it runs exactly the untyped instruction stream.
    let wrong = source.replace("run(n: number)", "run(n: string)");
    let (value, fallback) = counted(&wrong, true);
    assert_eq!(value, Value::Number(9900.0));
    assert_eq!(fallback.guard_failures, 1, "{fallback:?}");
    // Per iteration, compare the fallback with untyped code: run 100 more iterations.
    let longer = |source: &str| source.replace("run(100)", "run(200)");
    let per_100 = |source: &str, typed: bool| {
        counted(&longer(source), typed).1.instructions - counted(source, typed).1.instructions
    };
    assert_eq!(per_100(&wrong, true), per_100(source, false));
}

#[test]
fn counting_is_off_by_default() {
    let mut rt = Rt::new();
    rt.set_options(Options::default());
    rt.run_source(Path::new("case.ts"), "let x: number = 1; x + 1;")
        .unwrap();
    assert_eq!(rt.stats(), vela::Stats::default());
}
