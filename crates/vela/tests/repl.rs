#![cfg(feature = "cli")]

use std::io::Write;
use std::process::{Command, Stdio};
use vela::{Value, session::Session};

#[test]
fn keeps_cells_and_closures_without_replaying_submissions() {
    let mut s = Session::new().unwrap();
    s.eval("let n: number = 1").unwrap();
    s.eval("function make(delta: number) { return () => n += delta }")
        .unwrap();
    s.eval("const step = make(2)").unwrap();
    assert_eq!(s.eval("step()").unwrap(), Value::Number(3.));
    s.eval("const state = { ['key' + n]: n }").unwrap();
    assert!(s.eval("throw new Error('oops')").is_err());
    assert!(s.eval("let = ;").is_err());
    assert_eq!(s.eval("step() + state.key3").unwrap(), Value::Number(8.));
    assert_eq!(s.eval("_ * 2").unwrap(), Value::Number(16.));
    assert_eq!(s.eval("await Promise.resolve(n)").unwrap(), Value::Number(5.));
    assert_eq!(s.eval("n").unwrap(), Value::Number(5.));
}

#[test]
fn editing_does_not_invoke_user_code() {
    let mut s = Session::new().unwrap();
    s.eval("let count = 0").unwrap();
    s.eval("const card = { nested: { score: 7 }, get risky() { return ++count } }")
        .unwrap();
    assert!(s.names(&[]).contains(&"card".into()));
    assert!(s.names(&["card"]).contains(&"risky".into()));
    assert!(s.names(&["card", "nested"]).contains(&"score".into()));
    assert!(s.names(&["Math"]).contains(&"max".into()));
    assert_eq!(s.preview("card.nested.score * 6"), Some(Value::Number(42.)));
    assert_eq!(s.preview("'a' + 'b'"), Some(Value::from("ab")));
    for text in [
        "count++",
        "count = 100",
        "card.risky",
        "card.risky + 1",
        "console.log(1)",
        "delete card.nested",
        "1 +",
    ] {
        assert_eq!(s.preview(text), None, "{text}");
    }
    assert!(s.names(&["card", "risky"]).is_empty());
    assert_eq!(s.eval("count").unwrap(), Value::Number(0.));
    assert_eq!(s.eval("card.risky").unwrap(), Value::Number(1.));
    assert_eq!(s.eval("count").unwrap(), Value::Number(1.));
}

#[cfg(feature = "node")]
#[test]
fn modules_and_missing_ports() {
    let mut s = Session::new().unwrap();
    s.eval("import {join} from 'node:path'").unwrap();
    assert_eq!(s.eval("join('a', 'b')").unwrap(), Value::from("a/b"));
    s.eval("import * as p from 'node:path'").unwrap();
    assert_eq!(s.preview_display("p.join"), s.preview_display("join"));
    assert_eq!(s.preview_display("p.join").as_deref(), Some("[Function: join]"));
    assert!(s.eval("require('node:unported')").is_err());
    assert_eq!(
        s.eval("require('node:path').basename('dir/x')").unwrap(),
        Value::from("x")
    );
}

#[test]
fn piped_input_uses_plain_output_and_continues_after_errors() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_vela"))
        .arg("repl")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"function twice(x: number) {\nreturn 2*x\n}\ntwice(6)\nmissing()\ntwice(7)\n.clear\ntypeof twice\n.exit\n999\n").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        if cfg!(feature = "node") {
            "undefined\n12\n14\n'undefined'\n"
        } else {
            "undefined\n12\n14\n\"undefined\"\n"
        }
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("ReferenceError"));
}

#[test]
fn bare_vela_requires_a_subcommand() {
    let output = Command::new(env!("CARGO_BIN_EXE_vela")).output().unwrap();
    assert!(!output.status.success());
    let help = String::from_utf8_lossy(&output.stderr);
    assert!(
        help.contains("Usage: vela <COMMAND>") && help.contains("repl"),
        "{help}"
    );
}

#[test]
fn previews_builtin_conversions_but_never_user_calls() {
    let mut s = Session::new().unwrap();
    for expr in [
        "Number(true) === Number(((true << 0) & 1))",
        "true == !true&1 as boolean",
        "String(Boolean(Number('0')))",
        "Number()",
    ] {
        assert_eq!(s.preview(expr), Some(s.eval(expr).unwrap()), "{expr}");
    }
    s.eval("let hits = 0").unwrap();
    assert_eq!(s.preview("Number(++hits)"), None);
    assert_eq!(s.preview("Number(console.log(1))"), None);
    s.eval("const Number = () => ++hits").unwrap();
    assert_eq!(s.preview("Number(true)"), None);
    assert_eq!(s.eval("hits").unwrap(), Value::Number(0.));
}

#[test]
fn previews_type_assertions_without_runtime_coercion() {
    let mut s = Session::new().unwrap();
    for (expr, expected) in [
        ("true as number", Value::Boolean(true)),
        ("((true << 0) & 1) as number", Value::Number(1.)),
        (
            "true as number === ((true << 0) & 1) as number",
            Value::Boolean(false),
        ),
        (
            "Number(true) === ((true << 0) & 1) as number",
            Value::Boolean(true),
        ),
    ] {
        assert_eq!(s.preview(expr).as_ref(), Some(&expected), "{expr}");
        assert_eq!(s.eval(expr).unwrap(), expected, "{expr}");
    }
}

#[test]
fn duplicate_lexical_declarations_fail_before_running() {
    let mut s = Session::new().unwrap();
    s.eval("let count = 0; const a = 42").unwrap();
    for line in [
        "const a = ++count",
        "let a = 2",
        "var a = 3",
        "function a() {}",
        "class a {}",
    ] {
        let error = s.eval(line).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Identifier 'a' has already been declared"),
            "{error}"
        );
    }
    assert_eq!(s.eval("count").unwrap(), Value::Number(0.));
    assert_eq!(s.eval("a").unwrap(), Value::Number(42.));
    s.eval("var b = 1").unwrap();
    s.eval("var b = 2").unwrap();
    assert_eq!(s.eval("b").unwrap(), Value::Number(2.));
}

#[cfg(feature = "node")]
#[test]
fn display_preserves_live_objects_promises_and_functions() {
    let mut s = Session::new().unwrap();
    assert!(
        !s.names(&[])
            .iter()
            .any(|name| name == "replFormat" || name == "replInspect")
    );
    for (source, expected) in [
        ("Date", "[Function: Date]"),
        ("const a = new Date(0)", "undefined"),
        ("a", "1970-01-01T00:00:00.000Z"),
        ("_.getTime()", "0"),
        ("const f = async () => ({ a: 's' })", "undefined"),
        ("f", "[AsyncFunction: f]"),
        ("f()", "Promise { { a: 's' } }"),
        ("await _", "{ a: 's' }"),
        ("new Promise(() => {})", "Promise { <pending> }"),
        ("({get value() { throw Error('oops') }})", "{ value: [Getter] }"),
    ] {
        assert_eq!(s.eval_display(source, false).unwrap(), expected, "{source}");
    }
    assert!(s.eval_display("a", true).unwrap().contains("\x1b["));
}

#[cfg(feature = "node")]
#[test]
fn live_inspection_matches_enter_without_overwriting_last_result() {
    let mut s = Session::new().unwrap();
    s.eval("const a = new Date(0)").unwrap();
    s.eval("const obj = {created: a, label:'ok'}").unwrap();
    s.eval("const pending = new Promise(() => {})").unwrap();
    s.eval("const ready = Promise.resolve(a)").unwrap();
    s.eval("async function answer() {return 42}").unwrap();
    for source in [
        "Date",
        "a",
        "obj.created",
        "obj",
        "pending",
        "ready",
        "answer",
        "1+2",
        "'hi'",
        "({x: 'hi'})",
    ] {
        s.eval("42").unwrap();
        let hint = s
            .preview_display(source)
            .unwrap_or_else(|| panic!("missing preview: {source}"));
        assert_eq!(s.eval("_").unwrap(), Value::Number(42.));
        assert_eq!(hint, s.eval_display(source, false).unwrap(), "{source}");
    }
}

#[cfg(feature = "node")]
#[test]
fn live_inspection_never_enters_session_getters() {
    let mut s = Session::new().unwrap();
    s.eval("let hits = 0").unwrap();
    s.eval("const card = { get value(){return ++hits} }").unwrap();
    assert_eq!(s.preview_display("card").as_deref(), Some("{ value: [Getter] }"));
    assert_eq!(s.preview_display("card.value"), None);
    s.eval("const tagged = {get [Symbol.toStringTag]() {hits++; return 'Oops'}}")
        .unwrap();
    let _ = s.preview_display("tagged");
    assert_eq!(s.eval("hits").unwrap(), Value::Number(0.));
    assert_eq!(s.eval_display("card.value", false).unwrap(), "1");
}

#[test]
fn file_imports_share_their_namespace_and_live_bindings() {
    let mut s = Session::new().unwrap();
    let spec = "./tests/fixtures/modules/esm/counter.mjs";
    s.eval(&format!(
        "import advanceDefault, {{inc as advance, count}} from '{spec}'"
    ))
    .unwrap();
    assert_eq!(s.eval("advanceDefault()").unwrap(), Value::from("anon"));
    assert_eq!(s.eval("advance()").unwrap(), Value::Number(1.));
    s.eval(&format!("import * as counter from '{spec}'")).unwrap();
    assert!(s.names(&["counter"]).contains(&"inc".to_owned()));
    assert_eq!(s.eval("counter.count").unwrap(), Value::Number(1.));
    assert_eq!(s.eval("counter.inc()").unwrap(), Value::Number(2.));
    assert_eq!(s.preview("count"), Some(Value::Number(2.)));
    assert_eq!(s.preview("counter.count"), Some(Value::Number(2.)));
    assert_eq!(
        s.eval(&format!("counter === await import('{spec}')")).unwrap(),
        Value::Boolean(true)
    );
    s.eval("import { increment } from './tests/fixtures/modules/esm/all.mjs'")
        .unwrap();
    assert_eq!(s.eval("increment()").unwrap(), Value::Number(3.));
    assert_eq!(s.eval("counter.count").unwrap(), Value::Number(3.));
}

#[test]
fn typescript_imports_and_errors_preserve_the_original_source() {
    let mut s = Session::new().unwrap();
    let line = "import { missing } from './tests/fixtures/add.ts'";
    let error = s.eval(line).unwrap_err();
    let message = s.render(&error, vela::diagnostic::Style::default());
    assert!(message.contains("no export named 'missing'"), "{message}");
    assert!(!message.contains(";void"), "{message}");
    s.eval("import type { Point } from './type-only.ts'").unwrap();
    s.eval("import { add as sum } from './tests/fixtures/add.ts'")
        .unwrap();
    assert_eq!(s.eval("sum(19,23)").unwrap(), Value::Number(42.));
    assert!(s.eval("await import('./missing-file.mjs')").is_err());
    assert_eq!(s.eval("sum(1,2)").unwrap(), Value::Number(3.));
}

#[cfg(feature = "node")]
#[test]
fn require_reuses_the_session_cache() {
    let mut s = Session::new().unwrap();
    s.eval("const first = require('./tests/fixtures/commonjs/basic/a.cjs')")
        .unwrap();
    s.eval("first.inc()").unwrap();
    s.eval("const second = require('./tests/fixtures/commonjs/basic/a.cjs')")
        .unwrap();
    assert_eq!(s.eval("first === second").unwrap(), Value::Boolean(true));
    assert_eq!(s.eval("second.x").unwrap(), Value::Number(2.));
}

#[test]
fn imported_top_level_await_runs_once() {
    let mut s = Session::new().unwrap();
    let spec = "./tests/fixtures/async/tla/graph/fast.mjs";
    s.eval(&format!("import * as first from '{spec}'")).unwrap();
    s.eval(&format!("import * as second from '{spec}'")).unwrap();
    assert_eq!(s.eval("first === second").unwrap(), Value::Boolean(true));
    assert_eq!(
        s.eval(&format!("first === await import('{spec}')")).unwrap(),
        Value::Boolean(true)
    );
    s.eval("import { log } from './tests/fixtures/async/tla/graph/log.mjs'")
        .unwrap();
    assert_eq!(
        s.eval("log.filter(x => x.startsWith('fast')).join(',')").unwrap(),
        Value::from("fast start,fast end")
    );
}

#[cfg(feature = "node")]
#[test]
fn unavailable_builtins_fail_at_the_right_time() {
    let mut s = Session::new().unwrap();
    let code = "ERR_UNKNOWN_BUILTIN_MODULE";
    assert!(
        s.eval("import * as unported from 'node:inspector'")
            .unwrap_err()
            .to_string()
            .contains(code)
    );
    assert_eq!(
        s.eval("await import('node:inspector').catch(e => e.code)")
            .unwrap(),
        Value::from(code)
    );
    assert_eq!(
        s.eval("let failure; try { require('node:inspector') } catch (e) { failure = e.code }; failure")
            .unwrap(),
        Value::from(code)
    );
}
