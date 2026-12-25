//! Diagnostics: compile and runtime errors rendered the way rustc renders them, stack
//! traces with their function names and locations, and `Error`'s `stack`.

use std::path::Path;
use vela::diagnostic::Style;
use vela::{Error, Options, Rt, RunError, Value};

fn run(source: &str, use_type_evidence: bool) -> (Rt, Result<Value, Error>) {
    let mut rt = Rt::new();
    rt.set_options(Options { use_type_evidence });
    let result = rt.run_source(Path::new("case.ts"), source);
    (rt, result)
}

/// The rendered error, the same with and without type evidence.
#[track_caller]
fn rendered(source: &str) -> String {
    let mut out = Vec::new();
    for typed in [false, true] {
        let (rt, result) = run(source, typed);
        let error = result.expect_err("the case fails");
        out.push(rt.render(&error, Style::default()));
    }
    assert_eq!(out[0], out[1], "typed and untyped render alike");
    out.pop().unwrap()
}

/// The value of a case that succeeds, the same with and without type evidence.
#[track_caller]
fn value(source: &str) -> String {
    let mut out = Vec::new();
    for typed in [false, true] {
        let (_, result) = run(source, typed);
        out.push(String::from_utf16_lossy(
            &result.expect("the case runs").to_utf16(),
        ));
    }
    assert_eq!(out[0], out[1], "typed and untyped agree");
    out.pop().unwrap()
}

/// The functions on the stack when `source` fails, innermost first.
#[track_caller]
fn stack(source: &str) -> Vec<String> {
    let (_, result) = run(source, true);
    let error = result.expect_err("the case fails");
    let error = error.downcast_ref::<RunError>().expect("a runtime error");
    error
        .frames()
        .iter()
        .map(|frame| format!("{} {}:{}", frame.function, frame.line, frame.column))
        .collect()
}

/// What the compiler did wrong is shown where it did, in a package too, not where the program
/// called that; and the program cannot catch it.
#[test]
fn a_compiler_bug_is_shown_at_its_own_place() {
    let frame = |function: &str, file: &str, line, column, len| vela::StackFrame {
        function: function.into(),
        file: file.into(),
        line,
        column,
        len,
        type_name: None,
        function_name: Some(function.into()),
        method_name: None,
        is_constructor: false,
        is_async: false,
        is_toplevel: true,
        is_eval: false,
    };
    let message = "internal compiler error: this function is strict code, but was compiled as sloppy code: \
                   the \"use strict\" on line 2 was not applied to it";
    let error = RunError::Traced {
        error: Box::new(RunError::Detailed { fault: vela::Fault::CompilerBug, message: message.into() }),
        frames: vec![frame("count", "/app/node_modules/tool/index.js", 3, 1, 21), frame("run", "/app/main.js", 1, 25, 5)],
    };
    assert_eq!(error.kind(), None, "nothing catches it");
    let shown = vela::diagnostic::render_with(&error, Style::default(), &|path| {
        Some(match path {
            "/app/main.js" => "function run() { return count(1); }\n".into(),
            _ => "#!/usr/bin/env node\n'use strict';\nfunction count(a) {\n  return arguments;\n}\n".to_string(),
        })
    });
    assert_eq!(
        shown,
        r#"error: internal compiler error: this function is strict code, but was compiled as sloppy code: the "use strict" on line 2 was not applied to it
 --> /app/node_modules/tool/index.js:3:1
  |
1 | #!/usr/bin/env node
2 | 'use strict';
3 | function count(a) {
  | ^^^^^^^^^^^^^^^^^^^
4 |   return arguments;
  |
  = help: this is a bug in Vela, not in the program: please report it with this code"#
    );
}

#[test]
fn compile_errors_show_the_code_and_help() {
    assert_eq!(
        rendered("function f() {\n  let a = 1;\n  let a = 2;\n}\n"),
        r#"error: `a` is already declared in this scope
 --> case.ts:3:7
  |
3 |   let a = 2;
  |       ^
  |
  = help: rename one of them, or declare the second in an inner block"#,
    );
}

#[test]
fn runtime_errors_show_the_code_and_the_stack() {
    assert_eq!(
        rendered(
            "function area(w: number) {\n  const o = undefined;\n  return o.size * w;\n}\nfunction main() {\n  return area(2);\n}\nmain();\n"
        ),
        r#"TypeError: Cannot read properties of undefined (reading 'size')
 --> case.ts:3:12
  |
1 | function area(w: number) {
2 |   const o = undefined;
3 |   return o.size * w;
  |            ^^^^
4 | }
  |
  = stack: at area (case.ts:3:12)
           at main (case.ts:6:10)
           at case.ts:8:1"#,
    );
}

#[test]
fn uncaught_errors_show_their_class_and_message() {
    assert_eq!(
        rendered(
            "function check(n) {\n  if (n > 2) throw new RangeError(\"too big: \" + n);\n  return n;\n}\ncheck(5);\n"
        ),
        r#"RangeError: too big: 5
 --> case.ts:2:20
  |
1 | function check(n) {
2 |   if (n > 2) throw new RangeError("too big: " + n);
  |                    ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
3 |   return n;
  |
  = stack: at check (case.ts:2:20)
           at case.ts:5:1"#,
    );
}

#[test]
fn uncaught_values_show_where_they_were_thrown() {
    assert_eq!(
        rendered("throw \"boom\";\n"),
        r#"error: uncaught exception: boom
 --> case.ts:1:1
  |
1 | throw "boom";
  | ^^^^^^^^^^^^^"#,
    );
}

#[test]
fn limits_show_where_the_script_was() {
    assert_eq!(
        rendered("function loop() {\n  for (;;) {}\n}\nloop();\n"),
        r#"error: execution step limit exceeded
 --> case.ts:2:3
  |
1 | function loop() {
2 |   for (;;) {}
  |   ^^^^^^^^^^^
3 | }
  |
  = stack: at loop (case.ts:2:3)
           at case.ts:4:1
  = help: the script ran past its step budget (`Limits::steps`): a loop that never ends?"#,
    );
}

#[test]
fn frames_are_named_after_their_functions() {
    assert_eq!(
        stack(
            "class Point {\n  constructor(x) { this.x = x; }\n  norm() { return helper(this.x); }\n  static make(x) { return new Point(x).norm(); }\n}\nconst helper = (x) => inner(x);\nfunction inner(x) {\n  const f = function () { return x.y.z; };\n  return f();\n}\nPoint.make(undefined);\n"
        ),
        [
            "f 8:36",
            "inner 9:10",
            "helper 6:23",
            "Point.norm 3:19",
            "Point.make 4:40",
            "<module> 11:7"
        ],
    );
    assert_eq!(
        stack("const run = () => (function () {\n  return null.x;\n})();\nrun();\n"),
        ["<anonymous> 2:15", "run 3:3", "<module> 4:1"],
    );
    assert_eq!(
        stack("class A {\n  constructor(o) { this.v = o.v; }\n}\nnew A(undefined);\n"),
        ["new A 2:31", "<module> 4:1"],
    );
}

#[test]
fn errors_carry_their_stack() {
    assert_eq!(
        value(
            "function make() {\n  return new TypeError(\"bad\");\n}\nfunction run() {\n  let out = make().stack;\n  try {\n    null.x;\n  } catch (e) {\n    out += \"|\" + e.stack;\n  }\n  return out;\n}\nrun();\n"
        ),
        r#"TypeError: bad
    at make (case.ts:2:10)
    at run (case.ts:5:13)
    at case.ts:13:1|TypeError: Cannot read properties of null (reading 'x')
    at run (case.ts:7:10)
    at case.ts:13:1"#,
    );
}

#[test]
fn locations_survive_the_text_form() {
    let ir = vela_front::compile_source(Path::new("case.ts"), "class Point {\n  constructor(x) { this.x = x; }\n  norm() { return helper(this.x); }\n  static make(x) { return new Point(x).norm(); }\n}\nconst helper = (x) => inner(x);\nfunction inner(x) {\n  const f = function () { return x.y.z; };\n  return f();\n}\nPoint.make(undefined);\n", Options { use_type_evidence: true })
        .unwrap();
    let text = vela_ir::text::print(&ir);
    assert!(text.contains("display \"Point.norm\""), "{text}");
    assert!(text.contains(" @3:19:"), "{text}");
    assert_eq!(vela_ir::text::parse(&text).unwrap(), ir);
}

/// The message of the error `source` fails with, the same in both copies.
#[track_caller]
fn message(source: &str) -> String {
    let mut out = Vec::new();
    for typed in [false, true] {
        let (_, result) = run(source, typed);
        out.push(result.expect_err("the case fails").to_string());
    }
    assert_eq!(out[0], out[1], "typed and untyped agree");
    out.pop().unwrap()
}

#[test]
fn messages_say_what_the_operation_was_about() {
    let cases = [
        (
            "const o = undefined; o.size;",
            "Cannot read properties of undefined (reading 'size')",
        ),
        (
            "const o = null; o.size = 1;",
            "Cannot set properties of null (setting 'size')",
        ),
        (
            "const a = undefined; a[3];",
            "Cannot read properties of undefined (reading '3')",
        ),
        (
            "const o = null; o[\"k\"] = 1;",
            "Cannot set properties of null (setting 'k')",
        ),
        ("const f = 5; f();", "f is not a function"),
        ("const f = \"go\"; f();", "f is not a function"),
        ("const o = {}; o.go();", "o.go is not a function"),
        (
            "const u = undefined; u.go();",
            "Cannot read properties of undefined (reading 'go')",
        ),
        (
            "[1, 2].frobnicate(1);",
            "[1,2].frobnicate is not a function",
        ),
        (
            "\"abc\".frobnicate(5);",
            "\"abc\".frobnicate is not a function",
        ),
        // Thrown by the iterator protocol in the prelude: a `TypeError` the program can catch.
        ("const [x] = 7;", "uncaught TypeError: number 7 is not iterable (cannot read property Symbol(Symbol.iterator))"),
        ("for (const v of null) {}", "uncaught TypeError: null is not iterable"),
    ];
    for (source, expected) in cases {
        assert_eq!(message(source), expected, "{source}");
    }
}

#[test]
fn caught_errors_have_the_detailed_message() {
    assert_eq!(
        value(
            "function run() { try { const o = undefined; o.size; } catch (e) { return e.message; } }\nrun();"
        ),
        "Cannot read properties of undefined (reading 'size')",
    );
}

#[test]
fn runtime_errors_suggest_a_way_out() {
    assert!(rendered("[1].frobnicate();").contains("= help: Vela does not have this built-in yet"));
    assert!(
        rendered("function f() { return f(); }\nf();").contains("recursion without a base case?")
    );
}

#[test]
fn tdz_errors_name_the_variable() {
    assert_eq!(
        value(
            "function f(a = b, b = 1) { return a; } function g() { const h = () => x; h(); let x = 1; } function run() { let out = \"\"; try { f(); } catch (e) { out += e.message; } try { g(); } catch (e) { out += \" / \" + e.message; } return out; } run();"
        ),
        "Cannot access 'b' before initialization / Cannot access 'x' before initialization",
    );
}

#[test]
fn uncaught_rejections_show_where_the_error_came_from() {
    // Nothing on the stack says where a rejection came from: the error's own `stack`
    // does, async frames included, as Node prints it.
    let shown = rendered("async function leaf() {\n  await null;\n  throw new TypeError(\"late\");\n}\nasync function mid() {\n  await leaf();\n}\nmid();\n");
    assert_eq!(
        shown,
        r#"TypeError: late
 --> case.ts:3:9
  |
1 | async function leaf() {
2 |   await null;
3 |   throw new TypeError("late");
  |         ^^^^^^^^^^^^^^^^^^^^^
4 | }
  |
  = stack: at leaf (case.ts:3:9)
           at async mid (case.ts:6:3)"#
    );
}
