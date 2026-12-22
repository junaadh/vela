//! Error objects: the prelude's classes, throwing and catching them, and the VM's own
//! errors caught as TypeError, RangeError and ReferenceError. Expected values come from Node (in strict mode). Every case runs
//! with and without type evidence, each with and without a garbage collection at every
//! safe point.

use std::path::Path;
use vela::{Options, Rt, Value};

fn run(source: &str, use_type_evidence: bool, gc_stress: bool) -> Result<Value, String> {
    let mut rt = Rt::new();
    rt.set_options(Options { use_type_evidence });
    rt.set_gc_stress(gc_stress);
    rt.run_source(Path::new("case.ts"), source)
        .map_err(|error| error.to_string())
}

#[track_caller]
fn agree(source: &str, expected: &str) {
    let source = format!("{source}\n\"\" + run();");
    for gc_stress in [false, true] {
        for typed in [false, true] {
            assert_eq!(
                run(&source, typed, gc_stress),
                Ok(Value::from(expected)),
                "typed {typed}, gc stress {gc_stress}: {source}"
            );
        }
    }
}

#[track_caller]
fn fails(source: &str, message: &str) {
    for typed in [false, true] {
        let error = run(source, typed, false).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn error_classes() {
    agree(
        "function run() { const e = new Error(\"boom\"); const t = new TypeError(\"bad type\"); const plain = new Error(); return e.message + \",\" + e.name + \",\" + t.name + \",\" + (t instanceof Error) + \",\" + (t instanceof TypeError) + \",\" + (e instanceof TypeError) + \",\" + e.toString() + \",\" + t.toString() + \",\" + plain.toString() + \",\" + JSON_like(plain.message); }\nfunction JSON_like(s) { return \"[\" + s + \"]\"; }",
        "boom,Error,TypeError,true,true,false,Error: boom,TypeError: bad type,Error,[]",
    );
}

#[test]
fn throw_and_catch_errors() {
    agree(
        "class MyError extends Error { constructor(m) { super(m); this.code = 42; } }\nMyError.prototype.name = \"MyError\";\nfunction f(n) { if (n > 2) { throw new MyError(\"too big: \" + n); } return n; }\nfunction run() { let s = \"\"; for (let i = 0; i < 5; i++) { try { s += f(i); } catch (e) { s += \"|\" + e.name + \":\" + e.message + \":\" + e.code + \":\" + (e instanceof MyError) + (e instanceof Error); } } return s; }",
        "012|MyError:too big: 3:42:truetrue|MyError:too big: 4:42:truetrue",
    );
}

#[test]
fn vm_errors_are_catchable() {
    agree(
        "function run() { const out = []; const tests = [() => { const o = undefined; return o.x; }, () => { const f = 5; return f(); }, () => { const [a] = 5; return a; }, () => { const a = []; a.length = -1; }, () => { return x; let x = 1; }, () => { return 1 in 5; }];\n  for (const t of tests) { try { t(); out.push(\"none\"); } catch (e) { out.push(e.name + (e instanceof Error ? \"!\" : \"?\")); } } return out.join(\",\"); }",
        "TypeError!,TypeError!,TypeError!,RangeError!,ReferenceError!,TypeError!",
    );
}

#[test]
fn caught_errors_unwind_calls_and_finally() {
    agree(
        "function deep(n) { if (n === 0) { return null.x; } return deep(n - 1) + 1; }\nfunction run() { let log = \"\"; try { try { deep(5); } finally { log += \"f\"; } } catch (e) { log += \"c:\" + e.name; } let n = 0; for (let i = 0; i < 100; i++) { try { undefined.y; } catch (e) { n++; } } return log + \",\" + n; }",
        "fc:TypeError,100",
    );
}

#[test]
fn limits_and_uncaught_errors_still_end_the_call() {
    // The step limit is not an exception: a `catch` cannot keep a script running.
    fails("try { for (;;) {} } catch (e) {}", "step limit");
    fails(
        "const o = undefined; o.x;",
        "Cannot read properties of undefined",
    );
    fails("new (() => 1)();", "(intermediate value) is not a constructor");
}

#[test]
fn stack_overflow_is_a_catchable_range_error() {
    // As V8's: recursion past the call depth throws a RangeError a `catch` sees.
    agree(
        "function f() { return f(); }\nfunction run() { try { f(); return \"none\"; } catch (e) { return e.name + \":\" + (e instanceof RangeError) + \":\" + e.message; } }",
        "RangeError:true:Maximum call stack size exceeded",
    );
}

#[test]
fn programs_may_declare_their_own_error_class() {
    agree(
        "class Error { constructor(m) { this.m = m; } } function run() { try { null.x; } catch (e) { return e.name + \",\" + new Error(1).m; } }",
        "TypeError,1",
    );
}

#[test]
fn stack_limit_at_capture() {
    agree(
        r#"
function run() {
  function deep(n) {
    if (n) return deep(n - 1);
    try { null.x; } catch (e) { return [new Error(), e]; }
  }
  const out = [];
  for (const limit of [1, 0, 2.9, 13, -1, NaN, "4"]) {
    Error.stackTraceLimit = limit;
    const errors = deep(15);
    Error.stackTraceLimit = 10;
    for (const e of errors) out.push(e.stack === undefined ? "off" : e.stack.split("\n").length - 1);
  }
  Error.stackTraceLimit = 1;
  function trim() {
    const x = {};
    Error.captureStackTrace(x, trim);
    return x.stack.includes("at run ");
  }
  out.push(trim());
  return out.join();
}
        "#,
        "1,1,0,0,2,2,13,13,0,0,0,0,off,off,true",
    );
}

#[test]
fn stack_capture_matches_the_closure() {
    agree(
        r#"
function run() {
  function make(id) {
    return function capture(skip, next) {
      if (next) return next(skip);
      const e = {};
      Error.captureStackTrace(e, skip);
      return [id, e.stack.includes("at capture "), e.stack.includes("at run ")].join(",");
    };
  }
  const a = make("a"), b = make("b");
  return [a(a,b), a(b,b), b(a), b(b)].join("|");
}
        "#,
        "b,false,true|b,true,true|b,false,false|b,false,true",
    );
}
