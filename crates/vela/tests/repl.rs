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
fn promises_print_before_callbacks_and_stay_live_for_await() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_vela"))
        .arg("repl")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            br#"Promise.resolve(41).then(n => { console.log('job'); return n + 1 })
_
await _
(async () => { await 0; return 3 })()
await _
new Promise(resolve => setTimeout(() => resolve(123), 1))
await _
({ p: Promise.resolve(1).then(n => n) })
await _.p
"#,
        )
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "Promise { <pending> }
job
Promise { 42 }
42
Promise { <pending> }
3
Promise { <pending> }
123
{ p: Promise { <pending> } }
1
"
    );
}

#[cfg(feature = "node")]
#[test]
fn editor_gets_the_result_before_microtasks_and_refreshes_the_preview() {
    let mut session = Session::new().unwrap();
    let result = session
        .submit("Promise.resolve(41).then(n => n + 1)", None, false, false)
        .unwrap();
    assert_eq!(result, "Promise { <pending> }");
    assert_eq!(session.preview_display("_"), Some(result));
    session.poll_background().unwrap();
    assert_eq!(session.preview_display("_").as_deref(), Some("Promise { 42 }"));
    assert_eq!(session.next_turn(), vela::Poll::Idle);
    assert_eq!(session.eval_display("await _", false).unwrap(), "42");
}

#[test]
fn cancelling_an_await_keeps_the_session_and_the_original_promise() {
    let mut session = Session::new().unwrap();
    session
        .eval("let finish; const p = new Promise(r => finish = r); const n = 41; n")
        .unwrap();
    assert!(session.eval("throw 'previous'").is_err());

    // Simulate the input thread waking an otherwise idle event loop.
    let first = std::cell::Cell::new(true);
    session.set_await_interrupt(move |stage| {
        if stage == vela::session::AwaitStage::Start {
            return Ok(false);
        }
        if first.replace(false) {
            std::thread::current().unpark();
            return Ok(false);
        }
        Ok(true)
    });
    for source in ["await p", "await new Promise(r => setTimeout(r, 60000))"] {
        let err = session.eval(source).unwrap_err();
        assert!(matches!(
            err.downcast_ref::<vela::RunError>(),
            Some(vela::RunError::Interrupted)
        ));
    }
    assert_eq!(
        session.eval("_ === n && _error === 'previous'").unwrap(),
        Value::Boolean(true)
    );
    session.eval("finish(n + 1)").unwrap();
    assert_eq!(session.eval("await p").unwrap(), Value::Number(42.));
}

#[test]
fn interrupting_an_infinite_loop_keeps_the_session() {
    let mut session = Session::new().unwrap();
    session.eval("let count = 0; const answer = 41; answer").unwrap();
    assert!(session.eval("throw 'previous'").is_err());

    let checks = std::rc::Rc::new(std::cell::Cell::new(0u32));
    let seen = checks.clone();
    session.set_interrupt_check(move || {
        let n = seen.get() + 1;
        seen.set(n);
        n >= 2
    });

    let err = session.eval("while (true) { count++; }").unwrap_err();
    assert!(matches!(
        err.downcast_ref::<vela::RunError>().map(vela::RunError::inner),
        Some(vela::RunError::Interrupted)
    ));

    // Reset the interrupt check and verify the session kept its state and keeps running.
    checks.set(0);
    session.set_interrupt_check(|| false);
    assert_eq!(
        session.eval("count > 0 && _ === answer && _error === 'previous'").unwrap(),
        Value::Boolean(true)
    );
    assert_eq!(session.eval("answer + 1").unwrap(), Value::Number(42.));
}

#[cfg(feature = "node")]
#[test]
fn background_work_runs_between_lines_and_await_ignores_other_handles() {
    use std::io::{BufRead, BufReader};
    use std::time::Duration;

    let mut child = Command::new(env!("CARGO_BIN_EXE_vela"))
        .arg("repl")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let (send, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in output.lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    // Hold stdin open. Each command below depends on the previous result,
    // including output produced while the editor has no more input.
    let result = (|| -> Result<(), String> {
        let expect = |expected: &str| {
            let got = lines.recv_timeout(Duration::from_secs(5));
            if got.as_deref() == Ok(expected) {
                Ok(())
            } else {
                Err(format!("waiting for {expected:?}, received {got:?}"))
            }
        };
        for (source, result) in [
            ("const id = setInterval(() => {}, 60000); 1", "1"),
            (
                "let finish; const p = new Promise(r => finish = r); p",
                "Promise { <pending> }",
            ),
            ("setTimeout(() => finish(42), 20); await p", "42"),
            ("p", "Promise { 42 }"),
            ("setTimeout(() => console.log('timer'), 20); 2", "2"),
            ("", "timer"),
            (
                "import {readFile} from 'node:fs/promises'; readFile('./Cargo.toml').then(() => console.log('read'))",
                "Promise { <pending> }",
            ),
            ("", "read"),
            (
                "clearInterval(id); setTimeout(() => console.log('unref'), 10).unref(); 3",
                "3",
            ),
            ("", "unref"),
        ] {
            if !source.is_empty() {
                writeln!(input, "{source}").map_err(|e| e.to_string())?;
            }
            expect(result)?;
        }
        Ok(())
    })();
    drop(input);
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().unwrap();
    result.unwrap();
    assert!(status.success());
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

#[test]
fn last_error_keeps_the_live_throw_and_rejection() {
    let mut s = Session::new().unwrap();
    assert_eq!(s.eval("_error").unwrap(), Value::Undefined);
    s.eval("const original = new Error('kept')").unwrap();
    s.eval("21 * 2").unwrap();
    assert!(s.eval("throw original").is_err());
    assert_eq!(
        s.eval("_ === 42 && _error === original").unwrap(),
        Value::Boolean(true)
    );
    assert_eq!(s.eval("_error.message").unwrap(), Value::from("kept"));
    assert!(s.eval("throw 'bad'").is_err());
    assert_eq!(s.eval("_error").unwrap(), Value::from("bad"));
    assert!(s.eval("await Promise.reject(original)").is_err());
    assert_eq!(s.eval("_error === original").unwrap(), Value::Boolean(true));
    assert!(s.eval("null.missing").is_err());
    assert_eq!(
        s.eval("_error instanceof TypeError").unwrap(),
        Value::Boolean(true)
    );
    assert!(s.eval("throw undefined").is_err());
    assert_eq!(s.eval("_error").unwrap(), Value::Undefined);
}

#[test]
fn dot_commands_share_bindings_and_replay_complete_submissions() {
    let dir = std::env::temp_dir().join(format!("vela-repl-commands-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("dep.ts"), "export const answer = 42").unwrap();
    std::fs::write(
        dir.join("input.ts"),
        "import {answer} from './dep.ts'; const loaded = answer;",
    )
    .unwrap();
    let saved = dir.join("my session");
    let input = format!(
        ".editor\nlet counter = 0;\nfunction inc() {{ return ++counter }}\n.end\n.time inc()\n_ + 10\n.save \"{}\"\n.clear\n.load \"{}\"\ncounter\n.load {}\nloaded\n.inspect ({{a:{{b:{{c:{{deep: 87}}}}}}}})\n.inspect\n.load {}/missing.ts\n40 + 2\n.exit\n",
        saved.display(),
        saved.display(),
        dir.join("input.ts").display(),
        dir.display()
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_vela"))
        .arg("repl")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    let script = std::fs::read_to_string(&saved).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let out = String::from_utf8_lossy(&output.stdout);
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && err.contains("Cannot load") && !err.contains("error["),
        "{out}\n{err}"
    );
    assert!(script.contains("function inc()") && !script.contains(".time") && !script.contains(".save"));
    assert!(out.contains("Elapsed: ") && out.contains(" ms\n"), "{out}");
    assert_eq!(out.lines().filter(|line| *line == "11").count(), 2, "{out}");
    assert!(out.contains("11\n1\nundefined\n42\n"), "{out}");
    assert_eq!(out.matches("deep: 87").count(), 2, "{out}");
    assert!(out.ends_with("42\n"), "{out}");
}

#[test]
fn install_hints_follow_the_importer_and_only_suggest_missing_packages() {
    let dir = std::env::temp_dir().join(format!("vela-repl-install-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let project = dir.join("workspace");
    let src = project.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(dir.join("yarn.lock"), "").unwrap();
    // Isolate PATH in a child process so parallel tests keep their own environment.
    let first = dir.join("first");
    let second = dir.join("second");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    let tool = |bin: &std::path::Path, name: &str| {
        let file = bin.join(if cfg!(windows) {
            format!("{name}.cmd")
        } else {
            name.to_owned()
        });
        std::fs::write(&file, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    };
    let failure = |text: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_vela"))
            .arg("repl")
            .current_dir(&src)
            .env("PATH", std::env::join_paths([&first, &second, &first]).unwrap())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(child.stdin.take().unwrap(), "{text}").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stderr).unwrap()
    };
    #[cfg(unix)]
    std::fs::write(first.join("npm"), "").unwrap();
    let missing = "import 'vela-no-pkg'";
    let error = failure(missing);
    assert!(
        error.contains("Cannot find package") && !error.contains("install ") && !error.contains(" add "),
        "{error}"
    );
    tool(&first, "bun");
    tool(&second, "npm");
    // The nearest lockfile requests Yarn, but it isn't on PATH.
    let error = failure(missing);
    assert!(
        error.contains("`bun add vela-no-pkg` or `npm install vela-no-pkg`"),
        "{error}"
    );
    assert_eq!(error.matches("bun add").count(), 1);
    assert!(!error.contains("yarn add"));
    tool(&second, "pnpm");
    tool(&second, "yarn");
    for (lock, manager) in [
        ("package-lock.json", "npm install"),
        ("pnpm-lock.yaml", "pnpm add"),
        ("yarn.lock", "yarn add"),
        ("bun.lock", "bun add"),
        ("bun.lockb", "bun add"),
    ] {
        let file = project.join(lock);
        std::fs::write(&file, "").unwrap();
        let error = failure("import {x} from '@vela-fixture/missing/subpath'");
        assert!(
            error.contains(&format!("`{manager} @vela-fixture/missing`")),
            "{error}"
        );
        assert_eq!(
            error.matches("install ").count(),
            usize::from(manager == "npm install"),
            "{error}"
        );
        std::fs::remove_file(file).unwrap();
    }
    #[cfg(feature = "node")]
    for text in ["await import('vela-no-pkg/sub')", "require('vela-no-pkg/sub')"] {
        let error = failure(text);
        assert!(error.contains("`yarn add vela-no-pkg`"), "{error}");
    }
    std::fs::create_dir_all(project.join("node_modules/installed")).unwrap();
    for text in [
        "import './missing.ts'",
        "import 'node:missing'",
        "import 'installed/missing.js'",
        "import 'unsafe;name'",
        "import '--flag'",
        "import '#missing'",
        "import 'https://example.com/pkg'",
    ] {
        let error = failure(text);
        assert!(
            !error.contains("Install the missing package") && !error.contains("npm install"),
            "{text}: {error}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

// Reference output from Node v22.23.1 with colors off. Node's REPL also
// attaches process-specific async-hook IDs to promises; Vela omits those.
#[cfg(feature = "node")]
#[test]
fn collections_and_promises_use_the_same_inspection_in_previews_and_results() {
    let mut s = Session::new().unwrap();
    for (binding, value, expected) in [
        (
            "entries",
            "new Map([[1,'one'],[true,2],[{name:'a'},new Set([1,2])]])",
            "Map(3) { 1 => 'one', true => 2, { name: 'a' } => Set(2) { 1, 2 } }",
        ),
        (
            "unique",
            "new Set([1,2,2,3,NaN,NaN,-0,'test'])",
            "Set(6) { 1, 2, 3, NaN, 0, 'test' }",
        ),
        (
            "bytes",
            "new Uint8Array([1,2,3,4]).subarray(1,3)",
            "Uint8Array(2) [ 2, 3 ]",
        ),
        (
            "floats",
            "new Float32Array([0.1,NaN,Infinity,-0])",
            "Float32Array(4) [ 0.10000000149011612, NaN, Infinity, -0 ]",
        ),
        (
            "big",
            "new BigInt64Array([1n,-2n])",
            "BigInt64Array(2) [ 1n, -2n ]",
        ),
        ("waiting", "new Promise(()=>{})", "Promise { <pending> }"),
        (
            "resolved",
            "Promise.resolve({a:[1,2]})",
            "Promise { { a: [ 1, 2 ] } }",
        ),
        (
            "failed",
            "Promise.reject('oops'); failed.catch(()=>{})",
            "Promise { <rejected> 'oops' }",
        ),
        (
            "cycle",
            "new Map(); cycle.set('self', cycle)",
            "<ref *1> Map(1) { 'self' => [Circular *1] }",
        ),
        (
            "loopSet",
            "new Set(); loopSet.add(loopSet)",
            "<ref *1> Set(1) { [Circular *1] }",
        ),
    ] {
        s.eval_display(&format!("const {binding} = {value}"), false)
            .unwrap();
        assert_eq!(s.preview_display(binding).as_deref(), Some(expected), "{binding}");
        assert_eq!(s.eval_display(binding, false).unwrap(), expected, "{binding}");
    }
    let large = s.eval_display("new Uint8Array(105)", false).unwrap();
    assert!(
        large.starts_with("Uint8Array(105) [\n") && large.ends_with("... 5 more items\n]"),
        "{large}"
    );
}

#[cfg(feature = "node")]
#[test]
fn console_table_matches_node_column_widths_and_iteration_labels() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_vela"))
        .arg("repl")
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            "console.table([{a:'猫',b:'😄'},{a:'é',b:null}])\nconsole.table(new Map([['hi',1],[3,{x:2}]]))\n"
                .as_bytes(),
        )
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "\
┌─────────┬──────┬──────┐
│ (index) │ a    │ b    │
├─────────┼──────┼──────┤
│ 0       │ '猫' │ '😄' │
│ 1       │ 'é'  │ null │
└─────────┴──────┴──────┘
undefined
┌───────────────────┬──────┬──────────┐
│ (iteration index) │ Key  │ Values   │
├───────────────────┼──────┼──────────┤
│ 0                 │ 'hi' │ 1        │
│ 1                 │ 3    │ { x: 2 } │
└───────────────────┴──────┴──────────┘
undefined
"
    );
}
