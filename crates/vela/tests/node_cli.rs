//! Node startup and watch mode, checked against Node 22.
#![cfg(all(unix, feature = "node", feature = "cli"))]

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

fn vela() -> Command {
    Command::new(env!("CARGO_BIN_EXE_vela"))
}

/// The expected output is Node's.
#[test]
fn signals_reach_their_listeners() {
    let output = vela().arg("tests/fixtures/signals.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/signals.txt"), "{output:?}");
    assert_eq!(output.status.code(), Some(0));
}

/// The expected output is Node's. A signal is heard only on a turn that polls.
#[test]
fn signals_are_heard_on_the_turns_node_hears_them() {
    let expected = include_str!("fixtures/signal_turns.txt");
    for _ in 0..20 {
        let output = vela().arg("tests/fixtures/signal_turns.cjs").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{output:?}");
        assert_eq!(output.status.code(), Some(0));
    }
}

/// Descriptors as the streams of a child, and programs that do not start. The expected output is
/// Node's.
#[test]
fn a_childs_streams_are_the_descriptors_given() {
    let output = vela().arg("tests/fixtures/child_process.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/child_process.txt"), "{output:?}");
    let output = vela().arg("tests/fixtures/child_stdio.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/child_stdio.txt"), "{output:?}");
    assert_eq!(output.status.code(), Some(0));
}

/// The phase a worker's loop starts in. The expected output is Node's.
#[test]
fn a_workers_immediates_run_before_its_timers() {
    let output = vela().arg("tests/fixtures/worker_first_turn.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/worker_first_turn.txt"), "{output:?}");
}

/// The order of async functions' steps among other jobs, with and without promise hooks.
/// The expected output is Node's.
#[test]
fn async_functions_take_their_steps_in_nodes_order() {
    let output = vela().arg("tests/fixtures/async_steps.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/async_steps.txt"), "{output:?}");
}

/// The expected output is Node's.
#[test]
fn arrays_iterate_as_a_program_changed_them() {
    let output = vela().arg("tests/fixtures/array_iteration.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/array_iteration.txt"), "{output:?}");
}

/// The expected output is Node's.
#[test]
fn promise_methods_run_what_a_program_changed() {
    let output = vela().arg("tests/fixtures/promise_calls.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/promise_calls.txt"), "{output:?}");
}

/// The expected output is Node's.
#[test]
fn new_promise_gives_functions_that_act_once() {
    let output = vela().arg("tests/fixtures/promise_constructor.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/promise_constructor.txt"), "{output:?}");
}

/// The expected output is Node's.
#[test]
fn patched_promises_are_noticed() {
    let output = vela().arg("tests/fixtures/promise_patches.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/promise_patches.txt"), "{output:?}");
}

/// The expected output is Node's.
#[test]
fn collections_read_an_iterable_as_they_go() {
    let output = vela().arg("tests/fixtures/collection_iteration.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/collection_iteration.txt"), "{output:?}");
}

/// The expected output is Node's.
#[test]
fn comparison_functions_run_as_any_call() {
    let output = vela().arg("tests/fixtures/sort_comparators.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/sort_comparators.txt"), "{output:?}");
}

/// Strict functions and classes in a sloppy file, small and so large that its functions are
/// compiled from their text as they are called. The expected output is Node's.
#[test]
fn strict_code_in_a_sloppy_file_stays_strict() {
    let expected = include_str!("fixtures/strict_inside.txt");
    let small = include_str!("fixtures/strict_inside.cjs");
    let padding = |i| format!("function pad{i}(a) {{ return a + {i} + 'some text to be long enough'; }}\n");
    let large = small.to_string() + &(0..6000).map(padding).collect::<String>();
    for (name, code) in [("small", small), ("large", &large)] {
        let path = std::env::temp_dir().join(format!("vela-strict-{name}-{}.cjs", std::process::id()));
        std::fs::write(&path, code).unwrap();
        let output = vela().arg(&path).output().unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{name}: {output:?}");
    }
}

/// Comparisons with a constant and what `&&` and `||` make of them, for operands of all kinds:
/// numbers take one instruction, the rest the ones it stands for. The expected output is Node's.
#[test]
fn comparisons_convert_and_combine_as_in_node() {
    fixture_agrees("comparisons", include_str!("fixtures/comparisons.txt"));
}

/// Small functions whose calls are lowered as their bodies, for operands of all kinds, with what
/// may stand for them, their stacks and the variables they read. The expected output is Node's.
#[test]
fn small_functions_are_called_as_in_node() {
    fixture_agrees("small_functions", include_str!("fixtures/small_functions.txt"));
}

/// Operators over constants, and branches they decide.
#[test]
fn constants_are_worked_out_as_in_node() {
    fixture_agrees("constants", include_str!("fixtures/constants.txt"));
}

/// Comparisons with a constant, at its edges and on what is no number, and the constants of loops
/// with a few and with many. The expected output is Node's.
#[test]
fn held_constants_compare_as_in_node() {
    fixture_agrees("held_constants", include_str!("fixtures/held_constants.txt"));
}

/// `charCodeAt` and `codePointAt` in small functions, which are one instruction until a program
/// replaces them. The expected output is Node's.
#[test]
fn code_units_are_read_as_in_node() {
    fixture_agrees("code_units", include_str!("fixtures/code_units.txt"));
}

/// Values joined from several branches, and ones kept while their variable changes, which may
/// or may not live in one register. The expected output is Node's.
#[test]
fn registers_are_shared_only_apart() {
    fixture_agrees("shared_registers", include_str!("fixtures/shared_registers.txt"));
}

/// One call or read of the program whose method, prototype or receiver changes while it runs.
/// The expected output is Node's.
#[test]
fn calls_find_what_changed_since() {
    fixture_agrees("calls_remembered", include_str!("fixtures/calls_remembered.txt"));
}

/// Arrays copied from a `Map`, a `Set`, their iterators and other arrays. The expected output
/// is Node's.
#[test]
fn arrays_copied_from_collections_and_arrays() {
    fixture_agrees("copied_elements", include_str!("fixtures/copied_elements.txt"));
}

/// Strings found in arrays however either is held. The expected output is Node's.
#[test]
fn arrays_find_strings_however_they_are_held() {
    fixture_agrees("array_search_strings", include_str!("fixtures/array_search_strings.txt"));
}

/// `forEach` of a `Map` and a `Set`, which may change under it. The expected output is Node's.
#[test]
fn collections_visit_their_entries() {
    fixture_agrees("collection_for_each", include_str!("fixtures/collection_for_each.txt"));
}

/// `for...of` over strings, and values of every kind in templates. The expected output is Node's.
#[test]
fn strings_are_iterated_and_put_together() {
    fixture_agrees("for_of_strings", include_str!("fixtures/for_of_strings.txt"));
}

/// What `util.inspect` asks of the VM most, where it has shorter ways. The expected output is
/// Node's.
#[test]
fn what_inspect_is_made_of() {
    fixture_agrees("inspected_parts", include_str!("fixtures/inspected_parts.txt"));
}

/// `Object.getOwnPropertyDescriptors` of every kind of object. The expected output is Node's.
#[test]
fn own_descriptors_of_every_object() {
    fixture_agrees("own_descriptors", include_str!("fixtures/own_descriptors.txt"));
}

/// The slices of a `Buffer`, with plain arguments, and with ones that are converted or refused.
/// The expected output is Node's.
#[test]
fn buffer_slices_take_any_range() {
    fixture_agrees("buffer_slices", include_str!("fixtures/buffer_slices.txt"));
}

/// `substring` with every kind of position. The expected output is Node's.
#[test]
fn substring_takes_any_position() {
    fixture_agrees("substring_positions", include_str!("fixtures/substring_positions.txt"));
}

/// `String.fromCharCode` and `fromCodePoint` with codes of every kind. The expected output is
/// Node's.
#[test]
fn strings_are_made_from_any_codes() {
    fixture_agrees("string_from_codes", include_str!("fixtures/string_from_codes.txt"));
}

/// Functions that only return a captured variable, which their calls answer without entering
/// them. The expected output is Node's.
#[test]
fn functions_that_return_a_captured_variable() {
    fixture_agrees("returns_captured", include_str!("fixtures/returns_captured.txt"));
}

/// Captured variables read in pairs and counted up, of every kind of value and before they are
/// set up. The expected output is Node's.
#[test]
fn captured_variables_in_pairs() {
    fixture_agrees("captured_pairs", include_str!("fixtures/captured_pairs.txt"));
}

/// `?.` in every place, and what `(o.f)()` is called with.
#[test]
fn optional_chains_are_as_in_node() {
    fixture_agrees("optional_chains", include_str!("fixtures/optional_chains.txt"));
}

/// The VM does `codePointAt` itself, and leaves the rest to the prelude. The expected output is
/// Node's.
#[test]
fn code_point_at_is_nodes() {
    fixture_agrees("code_point_at", include_str!("fixtures/code_point_at.txt"));
}

/// `"use strict"` after a `#!` line or another directive makes the file strict, small and so large
/// that its functions are compiled from their text as they are called (prisma's command, whose
/// `eval` then found no `%callee`). The expected output is Node's.
#[test]
fn a_file_is_strict_after_its_first_line() {
    let code = r#"
function plain(a) { a = 2; return [this === undefined, arguments[0]]; }
async function evaluates(a) { const b = eval('var hidden = 1; hidden + 1'); await 0; return [b, typeof hidden]; }
console.log(...plain(1));
try { undeclared = 1; } catch (error) { console.log(error.name); }
evaluates(1).then((result) => console.log(...result), (error) => console.log(error.message));
"#;
    let padding = |i| format!("function pad{i}(a) {{ return a + {i} + 'some text to be long enough'; }}\n");
    let large: String = (0..6000).map(padding).collect();
    for start in ["#!/usr/bin/env node\n'use strict';", "'a \\' b'; 'use strict';"] {
        for (name, rest) in [("small", ""), ("large", &*large)] {
            let path = std::env::temp_dir().join(format!("vela-first-line-{name}-{}.cjs", std::process::id()));
            std::fs::write(&path, format!("{start}{code}{rest}")).unwrap();
            let output = vela().arg(&path).output().unwrap();
            let _ = std::fs::remove_file(&path);
            assert_eq!(String::from_utf8_lossy(&output.stdout), "true 1\nReferenceError\n2 undefined\n", "{start} {name}: {output:?}");
        }
    }
}

/// The expected output is Node's.
#[test]
fn sorting_compares_the_same_pairs() {
    let output = vela().arg("tests/fixtures/sort_orders.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/sort_orders.txt"), "{output:?}");
}

/// Every compressor: streams, one-shot calls, options, errors and closing. The expected
/// output is Node's.
#[test]
fn zlib_does_what_nodes_does() {
    let output = vela().args(["--no-warnings", "tests/fixtures/zlib_streams.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/zlib_streams.txt"), "{output:?}");
}

/// The WebSocket client against a server of the fixture's own: the handshake, messages of every
/// kind and size, fragments, compression, pings, closing and what is refused. The expected
/// output is Node's.
#[test]
fn websockets_talk_as_nodes_do() {
    let output = vela().args(["--no-warnings", "tests/fixtures/websocket.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/websocket.txt"), "{output:?}");
    let output = vela().args(["--no-experimental-websocket", "-p", "'WebSocket' in globalThis"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "false\n", "{output:?}");
}

/// The expected output is Node's.
#[test]
fn fetch_clones_and_buffers_do_as_nodes_do() {
    for (script, expected) in [
        ("fetch_aborts", include_str!("fixtures/fetch_aborts.txt")),
        ("fetch_bodies", include_str!("fixtures/fetch_bodies.txt")),
        ("uncloneable", include_str!("fixtures/uncloneable.txt")),
        ("pooled_buffers", include_str!("fixtures/pooled_buffers.txt")),
    ] {
        let output = vela().args(["--no-warnings", &format!("tests/fixtures/{script}.cjs")]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{script}: {output:?}");
    }
}

#[test]
fn fetch_follows_redirects_as_nodes_does() {
    let output = vela().args(["--no-warnings", "tests/fixtures/fetch_redirects.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/fetch_redirects.txt"), "{output:?}");
}

#[test]
fn subtle_crypto_keys_are_nodes() {
    let output = vela().args(["--no-warnings", "tests/fixtures/webcrypto_keys.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/webcrypto_keys.txt"), "{output:?}");
}

/// 8000 deflaters that nobody closes would take 2 GB if their engines were kept.
#[test]
fn a_forgotten_zlib_stream_is_freed() {
    let script = "const before = process.memoryUsage().rss; let made = 0;
      (function more() {
        for (let i = 0; i < 100; i++) require('zlib').createDeflate({ chunkSize: 64 }).write('abc');
        if ((made += 100) < 8000) setTimeout(more, 1);
        else console.log(process.memoryUsage().rss - before < 1.2e9);
      })();";
    let output = vela().args(["-e", script]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "true\n", "{output:?}");
}

/// The expected output is Node's.
#[test]
fn stack_traces_name_frames_as_node_does() {
    let output = vela().arg("tests/fixtures/stack_names/stack-names-edges.js").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/stack_names/expected.txt"), "{output:?}");
}

/// The expected output is Node's.
#[test]
fn sort_sees_what_its_comparator_changes() {
    let output = vela().arg("tests/fixtures/sort_edges.js").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/sort_edges.txt"), "{output:?}");
}

/// The expected output is Node's.
#[test]
fn loops_from_the_end_match_node() {
    let output = vela().arg("tests/fixtures/loops_back.js").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/loops_back.txt"), "{output:?}");
}

/// The expected output is Node's.
#[test]
fn finally_waits_and_passes_on_as_in_node() {
    let output = vela().arg("tests/fixtures/promise_finally.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/promise_finally.txt"), "{output:?}");
}

#[test]
fn a_signal_stops_a_server() {
    use std::os::unix::process::ExitStatusExt;
    // Run as from a shell, and as from one that ignores the signals itself.
    for ignored in ["", "trap '' INT TERM; "] {
        for (name, number) in [("INT", 2), ("TERM", 15)] {
            let run = |file: &str| {
                let mut child = Command::new("sh")
                    .args(["-c", &format!("{ignored}exec \"$0\" \"$@\""), env!("CARGO_BIN_EXE_vela"), file])
                    .stdout(Stdio::piped())
                    .spawn()
                    .unwrap();
                let mut lines = BufReader::new(child.stdout.take().unwrap()).lines().map(Result::unwrap);
                assert_eq!(lines.next().as_deref(), Some("up"));
                assert!(Command::new("kill").args(["-s", name, &child.id().to_string()]).status().unwrap().success());
                (lines.collect::<Vec<_>>(), child.wait().unwrap())
            };
            let (lines, status) = run("tests/fixtures/signal_server.cjs");
            assert_eq!(lines, [format!("got SIG{name}").as_str(), "closed undefined", "exit 0"], "{ignored}");
            assert_eq!(status.code(), Some(0));
            // Without a listener the signal ends the process.
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("plain.cjs");
            fs::write(&file, "console.log('up'); setTimeout(() => console.log('late'), 10000);").unwrap();
            let (lines, status) = run(file.to_str().unwrap());
            assert_eq!((lines.len(), status.signal()), (0, Some(number)), "{ignored}");
        }
    }
}

/// What an uncaught error prints, by default and as Node does. A listener sees no difference.
#[test]
fn uncaught_errors_show_the_programs_code_or_nodes_report() {
    let dir = tempfile::tempdir().unwrap();
    let dep = dir.path().join("node_modules/dep");
    fs::create_dir_all(&dep).unwrap();
    fs::write(dep.join("index.js"), "exports.parse = (x) => inner(x);\nfunction inner(x) { throw new TypeError('bad: ' + x); }\n").unwrap();
    fs::write(
        dir.path().join("main.js"),
        "const { parse } = require('dep');\nfunction load(x) {\n  try {\n    return parse(x);\n  } catch (cause) {\n    const e = new Error('cannot load', { cause });\n    e.code = 'E_LOAD';\n    throw e;\n  } finally { console.log('done'); }\n}\nload('q');\n",
    )
    .unwrap();
    let run = |args: &[&str], env: Option<&str>| {
        let mut command = vela();
        command.current_dir(dir.path()).args(args).arg("main.js").env_remove("VELA_ERRORS");
        if let Some(style) = env {
            command.env("VELA_ERRORS", style);
        }
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "done\n");
        String::from_utf8(output.stderr).unwrap()
    };
    let detailed = run(&[], None);
    for part in [
        "Error: cannot load\n",
        "main.js:6:15",
        "thrown here",
        "= code: 'E_LOAD'",
        "caused by: TypeError: bad: q\n",
        "main.js:4:12",
        "^^^^^ thrown in dep (inner)",
        "(2 in dep not shown)",
    ] {
        assert!(detailed.contains(part), "{part}: {detailed}");
    }
    assert!(!detailed.contains("node:internal"), "{detailed}");

    // Node 26.12's first lines; the frames of its own loader differ.
    let node = run(&["--errors=node"], None);
    let (place, rest) = node.split_once('\n').unwrap();
    assert!(place.ends_with("main.js:8"), "{node}");
    assert!(rest.starts_with("    throw e;\n    ^\n\nError: cannot load\n    at load ("), "{node}");
    assert!(rest.contains("  code: 'E_LOAD',\n  [cause]: TypeError: bad: q\n"), "{node}");
    assert!(rest.contains("\n\nNode.js v"), "{node}");

    assert_eq!(run(&[], Some("node")), node);
    fs::write(dir.path().join("package.json"), r#"{ "vela": { "errors": "node" } }"#).unwrap();
    assert_eq!(run(&[], None), node);
    assert_eq!(run(&["--errors=detailed"], None), detailed);
}

/// Runtime errors keep where they were thrown through `finally`, and any value has a report.
#[test]
fn uncaught_errors_keep_their_place_through_finally() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("case.cjs");
    for (source, header, place) in [
        ("const o = {};\ntry { o.a.b; } finally { o.c = 1; }", "TypeError: Cannot read properties of undefined (reading 'b')", "case.cjs:2:11"),
        ("function* g() { try { yield 1; } finally { } }\nfor (const x of g()) {\n  throw x;\n}", "Uncaught: 1", "case.cjs:3:3"),
        ("throw Symbol('q');", "Uncaught: Symbol(q)", "case.cjs:1:1"),
    ] {
        fs::write(&file, source).unwrap();
        let output = vela().arg(&file).env_remove("VELA_ERRORS").output().unwrap();
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.starts_with(header) && text.contains(place), "{source}: {text}");
    }
}

#[test]
fn node_help_keeps_compiler_options_separate() {
    for args in [vec!["--help"], vec!["run", "--help"]] {
        let output = vela().args(args).output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let (_, node) = text.split_once("Node options:").unwrap();
        for flag in [
            "--conditions",
            "--require",
            "--import",
            "--watch",
            "--enable-source-maps",
            "--env-file",
            "--check",
            "--no-warnings",
        ] {
            assert!(node.contains(flag), "{text}");
        }
        assert!(
            !node.contains("--allow <") && !node.contains("--max-steps"),
            "{text}"
        );
    }
}

/// The help tells what the switch it shows does, not its opposite, and leaves out those that do nothing.
#[test]
fn help_says_what_a_command_and_a_switch_do() {
    let help = |args: &[&str]| String::from_utf8(vela().args(args).output().unwrap().stdout).unwrap();
    let node = help(&["--help"]);
    for (switch, what) in [("--no-experimental-sqlite", "Leave out the SQLite module"), ("--no-experimental-websocket", "Leave out the WebSocket global")] {
        let (_, after) = node.split_once(switch).unwrap();
        assert!(after.lines().nth(1).unwrap().contains(what), "{after}");
    }
    assert!(!node.contains("nothing to do") && !node.contains("--gc-interval"), "{node}");
    // It is still taken.
    assert!(vela().args(["--gc-interval=5", "-e", "0"]).output().unwrap().status.success());
    for (name, shown) in [("build", true), ("dump", true), ("compile", false), ("run-ir", false), ("dis", false)] {
        assert_eq!(node.lines().any(|line| line.split_whitespace().next() == Some(name) && line.starts_with("  ")), shown, "{name}:\n{node}");
    }
    assert!(!help(&["dump", "--help"]).contains("--max-steps") && help(&["run", "--help"]).contains("--max-steps"));
    assert!(help(&["compile", "--help"]).contains("Usage: vela build"));
}

/// Vela's own command comes before a script of its name, which `run` runs.
#[test]
fn a_build_script_is_run_by_run() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("package.json"), r#"{ "scripts": { "build": "echo the script" } }"#).unwrap();
    let ran = vela().args(["run", "build"]).current_dir(dir.path()).output().unwrap();
    assert_eq!(String::from_utf8(ran.stdout).unwrap().trim(), "the script");
    let built = vela().arg("build").current_dir(dir.path()).output().unwrap();
    assert!(!built.status.success());
    let said = String::from_utf8(built.stderr).unwrap();
    assert!(said.contains("vela run build") && said.contains("names a build file"), "{said}");
}

#[test]
fn startup_order_and_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, code: &str| fs::write(dir.path().join(name), code).unwrap();
    fs::create_dir(dir.path().join("sub")).unwrap();
    write("another.cjs", "console.log('second',globalThis.foo)");
    write("base", "PROBE=one\nKEPT=file\n");
    write("second", "export PROBE='two # three'\n");
    write(
        "pre.cjs",
        "console.log('require', process.env.PROBE, process.env.KEPT); globalThis.foo = 'ok';",
    );
    write(
        "pre.mjs",
        "console.log('import',globalThis.foo); await Promise.resolve(); console.log('after');",
    );
    write(
        "sub/entry.cjs",
        "console.log('script',globalThis.foo,process.argv.slice(2).join(' '),process.execArgv.join(' '));",
    );
    let options = [
        "--env-file=base",
        "--env-file-if-exists",
        "second",
        "--import",
        "./pre.mjs",
        "-r",
        "./pre.cjs",
        "--require=./another.cjs",
    ];
    for run in [false, true] {
        let mut command = vela();
        if run {
            command.args(["run", "-A", "all"]);
        }
        command
            .current_dir(dir.path())
            .env_remove("PROBE")
            .env("KEPT", "parent")
            .args(options)
            .arg("sub/entry.cjs");
        if run {
            command.arg("--");
        }
        let output = command.arg("--watch").output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!(
                "require two # three parent\nsecond ok\nimport ok\nafter\nscript ok --watch {}\n",
                options.join(" ")
            )
        );
    }
    let url = format!("file://{}/pre.mjs", dir.path().display());
    let output = vela()
        .current_dir(dir.path())
        .args(["--import", &url, "--import", &url, "-p", "42"])
        .output()
        .unwrap();
    assert_eq!(output.stdout, b"import undefined\nafter\n42\n");
}

#[test]
fn invalid_startup_flags_do_not_execute() {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        vec!["--watch"],
        vec!["--watch", "-e", "console.log(1)"],
        vec!["--env-file=missing", "-p", "1"],
        vec!["--import"],
    ] {
        let output = vela().current_dir(dir.path()).args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(9));
        assert!(output.stdout.is_empty());
    }
    let output = vela()
        .current_dir(dir.path())
        .args(["--env-file-if-exists=missing", "-p", "1"])
        .output()
        .unwrap();
    assert_eq!(output.stdout, b"1\n");
    assert_eq!(
        output.stderr,
        b"missing not found. Continuing without it.\n"
    );
}

/// Node ignores what follows `=` for a switch, and its warning DEP0168 has one spelt so.
#[test]
fn a_switch_takes_a_value_and_ignores_it() {
    let source = "process.emitWarning('told'); console.log('ran')";
    for (switch, told) in [("--no-warnings=true", false), ("--no-warnings=false", false), ("--warnings=false", true)] {
        let output = vela()
            .args(["--force-node-api-uncaught-exceptions-policy=true", switch, "-e", source])
            .output()
            .unwrap();
        assert_eq!(output.stdout, b"ran\n", "{switch}: {output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stderr).contains("told"), told, "{switch}: {output:?}");
    }
}

#[test]
fn watch_restarts_after_a_dependency_changes() {
    // On the command line, then in NODE_OPTIONS, which the supervised program reads too.
    for (flag, in_environment) in [("--watch", false), ("--watch-path=.", false), ("--watch", true), ("--watch-path=.", true)] {
        let dir = tempfile::tempdir().unwrap();
        let dep = dir.path().join("dep.mjs");
        fs::write(&dep, "console.log('one')").unwrap();
        fs::write(dir.path().join("main.mjs"), "import './dep.mjs'; console.log(process.execArgv.join(' '),process.argv.slice(2).join(' '));").unwrap();
        let mut command = vela();
        command.current_dir(dir.path()).env_remove("NODE_OPTIONS");
        if in_environment {
            command.env("NODE_OPTIONS", flag);
        } else {
            command.arg(flag);
        }
        let mut child = command
            .args(["--watch-preserve-output", "main.mjs", "--watch"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        // The lines of a run, up to what the supervisor says at its end.
        let run = || {
            let mut lines = Vec::new();
            while !lines.last().is_some_and(|line: &String| line.starts_with("Completed")) {
                let Ok(line) = rx.recv_timeout(Duration::from_secs(10)) else { break };
                lines.push(line);
            }
            lines.join("\n")
        };
        let first = run();
        fs::write(&dep, "console.log('two')").unwrap();
        let second = run();
        vela_node::send_signal(child.id(), 15);
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while child.try_wait().unwrap().is_none() {
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        child.wait().unwrap();
        // Node's lines.
        let rest = "--watch-preserve-output --watch\nCompleted running 'main.mjs --watch'. Waiting for file changes before restarting...";
        assert_eq!(first, format!("one\n{rest}"), "{flag}");
        let changed = dep.canonicalize().unwrap();
        assert_eq!(
            second,
            format!("Change detected in '{}'\nRestarting 'main.mjs --watch'\ntwo\n{rest}", changed.display()),
            "{flag}"
        );
    }
}

/// The expected output is Node's.
#[test]
fn node_options_are_read_as_node_reads_them() {
    let output = vela().env_remove("NODE_OPTIONS").arg("tests/fixtures/node_options.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/node_options.txt"), "{output:?}");
    assert_eq!(output.status.code(), Some(0));
}

/// `vela run` and `vela repl` run the program themselves.
#[test]
fn node_options_reach_run_and_the_repl() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("pre.cjs"), "console.log('pre')").unwrap();
    fs::write(dir.path().join("main.cjs"), "console.log('main', process.execArgv.length)").unwrap();
    let options = "--require ./pre.cjs --title=x --input-type=commonjs";
    let output = vela().current_dir(dir.path()).env("NODE_OPTIONS", options).args(["run", "main.cjs"]).output().unwrap();
    assert_eq!(output.stdout, b"pre\nmain 0\n", "{output:?}");
    let output = vela()
        .current_dir(dir.path())
        .env("NODE_OPTIONS", options)
        .arg("repl")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.stdout, b"pre\n", "{output:?}");
}

#[test]
fn source_map_switches_and_stack_locations() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("mapped.cjs");
    let map = r#"{"version":3,"sources":["original.ts"],"names":[],"mappings":";;AACA"}"#;
    fs::write(dir.path().join("mapped.cjs.map"), map).unwrap();
    for url in [
        "mapped.cjs.map".to_owned(),
        "data:application/json;base64,eyJ2ZXJzaW9uIjozLCJzb3VyY2VzIjpbIm9yaWdpbmFsLnRzIl0sIm5hbWVzIjpbXSwibWFwcGluZ3MiOiI7O0FBQ0EifQ==".to_owned(),
    ] {
        let text = r#"const m = require('node:module')
console.log(process.sourceMapsEnabled, Object.isFrozen(m.getSourceMapsSupport()))
console.log(new Error('mapped').stack.split('\n')[1].includes('original.ts:2:1'))
console.log(m.findSourceMap(__filename).findEntry(2, 0).originalLine)
process.setSourceMapsEnabled(false)
console.log(process.sourceMapsEnabled)
try { process.setSourceMapsEnabled(1) } catch (e) { console.log(e.code) }
process.setSourceMapsEnabled(true)
console.log(JSON.stringify(m.getSourceMapsSupport()))
//# sourceMappingURL="#;
        fs::write(&script, format!("{text}{url}\n")).unwrap();
        let out = vela()
            .arg("--enable-source-maps")
            .arg(&script)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"true true\ntrue\n1\nfalse\nERR_INVALID_ARG_TYPE\n{\"enabled\":true,\"nodeModules\":true,\"generatedCode\":true}\n");
    }
}

#[test]
fn utf8_stream_writes_multibyte_data_and_closes() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("stream.cjs");
    fs::write(
        &script,
        r#"
const fs = require('node:fs');
try { new fs.Utf8Stream({ dest: false }) } catch (e) { console.log(e.code) }
const sync = process.argv[3] === 'sync';
const s = new fs.Utf8Stream({ dest: process.argv[2], append: false, sync, minLength: 16 });
s.on('finish', () => console.log('finish'));
s.on('close', () => console.log(fs.readFileSync(process.argv[2], 'utf8')));
function write() {
  console.log(s.write('héllo 👋'), s.contentMode);
  if (sync) s.flushSync();
  s.end();
}
if (sync) write(); else s.on('ready', write);
"#,
    )
    .unwrap();
    for mode in ["sync", "async"] {
        let out = vela()
            .arg(&script)
            .arg(dir.path().join(mode))
            .arg(mode)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(
            out.stdout,
            "ERR_INVALID_ARG_TYPE\ntrue utf8\nfinish\nhéllo 👋\n".as_bytes()
        );
    }
}

#[test]
fn english_list_formats_used_by_remix() {
    let out = vela()
        .args([
            "-e",
            r#"
      const names = ['a', 'b', 'c'];
      const and = new Intl.ListFormat('en', {style:'long',type:'conjunction'});
      console.log(and.format(names), and.formatToParts(names)[3].value.trim());
      console.log(new Intl.ListFormat('en', {type:'disjunction'}).format(names));
      console.log(new Intl.ListFormat('en', {style:'short'}).format(['a','b']));
      console.log(new Intl.ListFormat('en', {style:'narrow', type:'unit'}).format(names));
      try { and.format([1]) } catch (e) { console.log(e.name) }
    "#,
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.stdout, b"a, b, and c , and\na, b, or c\na & b\na b c\nTypeError\n",
        "{out:?}"
    );
}

/// The expected output is Node's. Compiling happens off the main thread.
#[test]
fn wasm_promises_settle_as_in_node() {
    let output = vela().arg("tests/fixtures/wasm_promises.mjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/wasm_promises.txt"), "{output:?}");
    assert_eq!(output.status.code(), Some(0));
}

/// The expected output is Node's.
#[test]
fn wasm_streams_from_responses() {
    let output = vela().arg("tests/fixtures/wasm_streaming.mjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/wasm_streaming.txt"), "{output:?}");
    assert_eq!(output.status.code(), Some(0));
}

/// The expected output is Node's.
#[test]
fn shared_buffers_and_atomics_work_between_workers() {
    let output = vela().arg("tests/fixtures/shared_workers.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/shared_workers.txt"), "{output:?}");
    assert_eq!(output.status.code(), Some(0));
}

/// The expected output is Node's.
#[test]
fn message_ports_keep_the_program_running_as_in_node() {
    let output = vela().arg("tests/fixtures/message_ports.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/message_ports.txt"), "{output:?}");
    assert_eq!(output.status.code(), Some(0));
}

/// The expected output is Node's.
#[test]
fn a_worker_ends_when_nothing_listens() {
    let output = vela().arg("tests/fixtures/worker_ends.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/worker_ends.txt"), "{output:?}");
    assert_eq!(output.status.code(), Some(0));
}

/// What WebAssembly can reach and what a call gives, of a module compiled while the program runs
/// and of one whose code an executable has. The expected output is Node's.
#[test]
fn wasm_keeps_to_its_sandbox() {
    let expected = include_str!("fixtures/wasm_sandbox.txt");
    file_agrees("wasm_sandbox/main.cjs", expected);
    let app = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("wasm_sandbox_app");
    let built = vela().args(["build", "--native", "tests/fixtures/wasm_sandbox/main.cjs", "-o"]).arg(&app).output().unwrap();
    assert!(built.status.success(), "{built:?}");
    assert!(String::from_utf8_lossy(&built.stdout).contains("1 WebAssembly modules as machine code"), "{built:?}");
    let output = Command::new(&app).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{output:?}");
}

#[test]
fn wasm_growth_detaches_cached_views() {
    let out = vela()
        .args([
            "-e",
            r#"
      const memory = new WebAssembly.Memory({initial:1});
      const first = new Uint8Array(memory.buffer);
      first[0] = 42;
      memory.grow(0);
      console.log(first.byteLength, new Uint8Array(memory.buffer)[0]);
      // (memory (export "memory") 1) (func (export "grow") (result i32)
      //   i32.const 1 memory.grow)
      const bytes = new Uint8Array([0,97,115,109,1,0,0,0,1,5,1,96,0,1,127,
        3,2,1,0,5,3,1,0,1,7,17,2,6,109,101,109,111,114,121,2,0,
        4,103,114,111,119,0,0,10,8,1,6,0,65,1,64,0,11]);
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
      const view = new Int32Array(api.memory.buffer);
      view[0] = 7;
      console.log(api.grow(), view.byteLength, new Int32Array(api.memory.buffer)[0]);
    "#,
        ])
        .output()
        .unwrap();
    assert_eq!(out.stdout, b"0 42\n1 0 7\n", "{out:?}");
}

#[test]
fn number_format_can_be_called_without_new() {
    let out = vela()
        .args([
            "-e",
            r#"
        const f = Intl.NumberFormat('en-US', {style:'currency',currency:'mvr'});
        const format = f.format;
        console.log(f instanceof Intl.NumberFormat, format(-1234.5));
        console.log(new Intl.NumberFormat('en-US').format(1234));
    "#,
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.stdout,
        "true -MVR\u{a0}1,234.50\n1,234\n".as_bytes(),
        "{out:?}"
    );
}

#[test]
fn node_heap_limit_is_applied_to_runtime_allocations() {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("heap.cjs");
    fs::write(&entry, "globalThis.live = new Uint8Array(16 * 1024 * 1024); for (let i = 0; i < 3; i++) gc(); console.log(live.length);").unwrap();
    for prefix in [vec![], vec!["run"]] {
        let out = vela()
            .args(&prefix)
            .args(["--expose-gc", "--max-old-space-size=8"])
            .arg(&entry)
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("heap limit exceeded"),
            "{out:?}"
        );
        let out = vela()
            .args(&prefix)
            .args(["--expose-gc", "--max_old_space_size=64"])
            .arg(&entry)
            .output()
            .unwrap();
        assert_eq!(out.stdout, b"16777216\n", "{out:?}");
    }
}

#[test]
fn call_site_methods_can_be_forwarded_by_stack_mappers() {
    let out = vela().args(["-e", r#"
        Error.prepareStackTrace = (_, frames) => {
          const frame = frames[0], proto = Object.getPrototypeOf(frame);
          return [Object.hasOwn(frame,'isNative'), proto.isNative.call(frame), typeof proto.getFileName.call(frame)].join(',');
        };
        console.log(new Error().stack);
    "#]).output().unwrap();
    assert_eq!(out.stdout, b"false,false,string\n", "{out:?}");
}

#[test]
fn commonjs_slow_buffer_follows_node_target() {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("buffer.cjs");
    fs::write(
        &entry,
        r#"
        const { SlowBuffer, Buffer } = require('node:buffer');
        console.log(typeof SlowBuffer);
        if (SlowBuffer) console.log(Buffer.isBuffer(SlowBuffer(3)), new SlowBuffer(3).length);
    "#,
    )
    .unwrap();
    for (version, expected) in [("22", "function\ntrue 3\n"), ("26", "undefined\n")] {
        let out = vela()
            .args(["run", "--node", version])
            .arg(&entry)
            .output()
            .unwrap();
        assert_eq!(out.stdout, expected.as_bytes(), "{out:?}");
    }
}

#[cfg(feature = "napi")]
#[test]
fn package_installers_can_select_a_node_api_binary() {
    let out = vela()
        .args([
            "-p",
            "process.versions.napi + '/' + process.versions.modules",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.stdout,
        format!("{}/147\n", vela_napi::NAPI_VERSION).as_bytes(),
        "{out:?}"
    );
}

#[test]
fn async_hook_dispatch_preserves_snapshot() {
    let out = vela()
        .args([
            "-e",
            r#"
const { AsyncResource, createHook } = require('async_hooks');
const calls = [];
const first = createHook({init(id,type) {
  if (type === 'test') { calls.push(1); second.disable(); }
}});
const second = createHook({init(id,type) {
  if (type === 'test') calls.push(2);
}});
first.enable().enable();
second.enable();
new AsyncResource('test');
new AsyncResource('test');
first.disable();
console.log(calls.join(','));
"#,
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"1,2,1\n", "{out:?}");
}

#[test]
fn promisified_signatures_reject_changed_messages() {
    let out = vela().args(["-e", r#"
const c = require('node:crypto');
const {promisify} = require('node:util');
(async()=>{
 for(const [type,options,alg] of [['ed25519',{},null],['ec',{namedCurve:'prime256v1'},'sha256'],['ec',{namedCurve:'secp384r1'},'sha384']]){
  const {publicKey,privateKey}=await promisify(c.generateKeyPair)(type,options);
  const msg=Buffer.from('abc');
  const sig=await promisify(c.sign)(alg,msg,privateKey);
  console.log(publicKey.asymmetricKeyType,await promisify(c.verify)(alg,msg,publicKey,sig),c.verify(alg,Buffer.from('other'),publicKey,sig));
 }
})().catch(e=>{console.error(e.stack);process.exitCode=1})
"#]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        out.stdout, b"ed25519 true false\nec true false\nec true false\n",
        "{out:?}"
    );
}

#[test]
fn collection_iterators_survive_polyfill_prototype_repair() {
    let out = vela()
        .args([
            "-e",
            r#"
        const base = Object.getPrototypeOf(Object.getPrototypeOf([].keys()));
        for (const collection of [new Set([1]), new Map([[1, 2]])]) {
            const proto = Object.getPrototypeOf(collection.keys());
            console.log(Object.hasOwn(proto, 'next'), Object.getPrototypeOf(proto) === base);
            Object.setPrototypeOf(proto, base);
            console.log([...collection.keys()].join());
        }
    "#,
        ])
        .output()
        .unwrap();
    assert_eq!(out.stdout, b"true true\n1\ntrue true\n1\n", "{out:?}");
}

#[test]
fn await_reads_then_through_proxy_traps_and_array_properties() {
    let out = vela()
        .args([
            "-e",
            r#"
(async () => {
  let reads = 0;
  const query = new Proxy({}, {get(target, key) {
    if (key === 'then') {
      reads++;
      return resolve => resolve(42);
    }
  }});
  const array = Object.assign([], {then(resolve) {resolve(21)}});
  console.log(await query, await Promise.resolve(query), await array, reads);
  const bad = new Proxy({}, {get() {throw new RangeError('query')}});
  try { await bad; } catch (err) { console.log(err.name); }
})();
"#,
        ])
        .output()
        .unwrap();
    assert_eq!(out.stdout, b"42 42 21 2\nRangeError\n", "{out:?}");
}

#[test]
fn decoded_strings_and_views_keep_lengths_past_24_bits() {
    let out = vela()
        .args([
            "-e",
            r#"
const n = 1 << 24;
const input = Buffer.alloc(n + 3, 97);
input[0] = 98;
input[n] = 99;
const text = new TextDecoder().decode(input);
const a = text.slice(0, n - 1);
const b = a + 'z';
const c = b + '!';
console.log(text.length, text[0], text[n], a.length, b.length, c.length, c.slice(-2));
console.log(('x' + text).slice(n, n + 3), text.slice(1).length, text.slice(0,n).length);
const first = text + 'x';
const later = first + 'y';
const branch = first + 'z';
console.log(text.length, first.slice(-2), later.slice(-2), branch.slice(-2));
"#,
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.stdout,
        b"16777219 b c 16777215 16777216 16777217 z!\naca 16777218 16777216\n16777219 ax xy xz\n",
        "{out:?}"
    );
}

#[test]
fn fork_respects_piped_stderr_with_inherited_stdout() {
    let dir = tempfile::tempdir().unwrap();
    let child = dir.path().join("child.cjs");
    let parent = dir.path().join("parent.cjs");
    fs::write(&child, "process.stderr.write('response\\n');").unwrap();
    fs::write(
        &parent,
        r#"
const child = require('child_process').fork(process.argv[2], [], {
  stdio: ['pipe','inherit','pipe','ipc']
});
console.log(child.stdout === null, child.stderr === child.stdio[2]);
child.stderr.on('data', b => process.stdout.write(b));
child.stdin.end();
"#,
    )
    .unwrap();
    let out = vela().arg(parent).arg(child).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"true true\nresponse\n", "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn inherited_constructor_keeps_callable_identity_after_gc() {
    let out = vela()
        .args([
            "--expose-gc",
            "-e",
            r#"
function Derived() {}
function setup(value) {
  function Base() { this.value = value; }
  Object.setPrototypeOf(Derived, Base);
  const obj = Object.create(Base);
  console.log(Object.getPrototypeOf(obj) === Base, Reflect.getPrototypeOf(Derived) === Base);
}
setup(42);
gc();
const instance = Reflect.construct(Object.getPrototypeOf(Derived), [], Derived);
console.log(instance instanceof Derived, instance.value);
"#,
        ])
        .output()
        .unwrap();
    assert_eq!(out.stdout, b"true true\ntrue 42\n", "{out:?}");
}

#[test]
fn boxed_string_search_converts_the_receiver_once() {
    let out = vela().args(["-e", r#"
const s = new String('a/b');
console.log(s.includes('/'), s.indexOf('b'), s.includes('/',2));
const receiver = {toString() {return 'a/b'}, indexOf(){throw Error('unexpected')}};
console.log(String.prototype.includes.call(receiver,'/'), String.prototype.indexOf.call(receiver,'b'));
"#]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"true 2 false\ntrue 2\n", "{out:?}");
}

#[test]
fn text_encoder_exact_buffer_and_partial_code_points() {
    let out = vela()
        .args([
            "-e",
            r#"
const encoder = new TextEncoder();
const encoded = encoder.encode('a📜\ud800');
console.log(encoded.byteLength, encoded.buffer.byteLength, encoded.join(','));
for (const n of [0,1,4,5,7,8]) {
 const target = new Uint8Array(12).fill(1);
 const {read,written} = encoder.encodeInto('a📜\ud800',target.subarray(2,2+n));
 console.log(read,written,target[2+written]);
}
"#,
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        out.stdout,
        b"8 8 97,240,159,147,156,239,191,189\n0 0 1\n1 1 1\n1 1 1\n3 5 1\n3 5 1\n4 8 1\n",
        "{out:?}"
    );
}

#[test]
fn large_property_deletions_preserve_slot_order_and_reinsertions() {
    let out = vela()
        .args([
            "-e",
            r#"
const o = Object.create(null);
for(let i=0;i<2048;i++) o['k'+i] = i;
for(let i=0;i<2000;i++) {
 if (o['k'+i] !== i) throw new Error('value');
 delete o['k'+i];
}
o.k0=100;
delete o.k2000;
console.log(Object.keys(o).length, Object.keys(o)[0], o.k0, o.k2001, o.k1999);
"#,
        ])
        .output()
        .unwrap();
    assert_eq!(out.stdout, b"48 k2001 100 2001 undefined\n", "{out:?}");
}

#[test]
fn array_string_conversion_calls_element_to_string() {
    let out = vela()
        .args([
            "-e",
            "console.log(String([{toString(){return '.group'}}]));",
        ])
        .output()
        .unwrap();
    assert_eq!(out.stdout, b".group\n", "{out:?}");
}

#[test]
fn deferred_modules_keep_nested_functions_and_captures() {
    let dir = tempfile::tempdir().unwrap();
    let module = "module.exports = x => { let n = x; return function next() { return ++n; }; };";
    for file in ["a.cjs", "b.cjs"] {
        fs::write(dir.path().join(file), module).unwrap();
    }
    let script = r#"
        const load = name => require('./' + name + '.cjs');
        const a = load('a'), b = load('b');
        const first = a(10), second = b(20);
        console.log(first(), second(), first(), a(30)(), first.toString());
    "#;
    fs::write(dir.path().join("main.cjs"), script).unwrap();
    let output = vela()
        .current_dir(dir.path())
        .env("VELA_EAGER", "0")
        .arg("main.cjs")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        "11 21 12 31 function next() { return ++n; }"
    );
}

#[test]
fn functions_are_compiled_from_their_text() {
    let dir = tempfile::tempdir().unwrap();
    let module = r#"exports.make = start => {
  let n = start;
  class Counter { #step = 2; next() { n += this.#step; return () => [n, this.#step, arguments.length]; } }
  return { counter: new Counter(), read: function read(a, b = 1) { return n; }, fail() { throw new TypeError('late'); } };
};
exports.where = () => { const dir = () => eval('__dirname'); return dir() === __dirname; };
exports.lazy = function* ({ from, to } = { from: 0, to: 3 }) { for (let i = from; i < to; i++) yield (() => i * i)(); };
exports.wait = async x => { const inner = async () => (await x) + 1; return inner(); };
"#;
    for file in ["a.cjs", "b.cjs", "c.cjs"] {
        fs::write(dir.path().join(file), module).unwrap();
    }
    let script = r#"const files = ['a', 'b', 'c'].map(name => require('./' + name + '.cjs'));
(async () => {
  for (let round = 0; round < 2; round++) {
    for (const [at, file] of files.entries()) {
      const made = file.make(at * 10);
      const then = made.counter.next(1);
      let failed;
      try { made.fail(); } catch (error) { failed = error; }
      const line = failed.stack.split('\n')[1].match(/([abc]\.cjs:\d+:\d+)/)[1];
      console.log(then().join(), made.read(), made.read.length, failed instanceof TypeError, line,
        file.where(), [...file.lazy()].join(), await file.wait(at), made.read.toString());
    }
  }
})();
"#;
    fs::write(dir.path().join("main.cjs"), script).unwrap();
    // What Node 22 prints.
    let round = "\
2,2,1 2 1 true a.cjs:4:96 true 0,1,4 1 function read(a, b = 1) { return n; }
12,2,1 12 1 true b.cjs:4:96 true 0,1,4 2 function read(a, b = 1) { return n; }
22,2,1 22 1 true c.cjs:4:96 true 0,1,4 3 function read(a, b = 1) { return n; }
";
    for eager in ["", "0"] {
        let output = vela().current_dir(dir.path()).env("VELA_EAGER", eager).arg("main.cjs").output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(String::from_utf8(output.stdout).unwrap(), round.repeat(2), "VELA_EAGER={eager}");
    }
}

/// Headers, Request, Response and FormData: what they take, refuse and send, and the
/// bodies they read back. The expected output is Node's.
#[test]
fn fetch_classes_do_what_nodes_do() {
    let output = vela().args(["--no-warnings", "tests/fixtures/fetch_classes.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/fetch_classes.txt"), "{output:?}");
}

/// The expected output is Node's.
#[test]
fn structured_clone_copies_host_objects_and_moves_ports() {
    let output = vela().args(["--no-warnings", "tests/fixtures/clone_hosts.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/clone_hosts.txt"), "{output:?}");
}

/// RSA with SHA-3, OAEP labels and the JWK of a `KeyObject`. The expected output is Node's.
#[test]
fn crypto_rsa_has_nodes_hashes_labels_and_jwks() {
    fixture_agrees("crypto_rsa", include_str!("fixtures/crypto_rsa.txt"));
}

/// Key generation, encrypted, JWK and raw keys, and their errors. The expected output is Node's.
#[test]
fn crypto_keys_are_made_written_and_read_as_nodes_are() {
    fixture_agrees("crypto_keys", include_str!("fixtures/crypto_keys.txt"));
}

/// Key files with more than one block, a label of another structure, or BER. The expected
/// output is Node's.
#[test]
fn crypto_key_files_are_read_as_openssl_reads_them() {
    fixture_agrees("crypto_key_files", include_str!("fixtures/crypto_key_files.txt"));
}

/// `checkPrime`, `generatePrime` and `randomUUIDv7`. The expected output is Node's.
#[test]
fn primes_and_uuid_v7_are_nodes() {
    fixture_agrees("crypto_prime", include_str!("fixtures/crypto_prime.txt"));
}

/// Diffie-Hellman objects and DH keys. The expected output is Node's.
#[test]
fn diffie_hellman_is_nodes() {
    fixture_agrees("crypto_dh", include_str!("fixtures/crypto_dh.txt"));
}

/// The Web IDL converters of Web Crypto, as `internal/crypto/webidl`. The expected output is Node's.
#[test]
fn crypto_webidl_converts_as_nodes_does() {
    let args = ["--expose-internals", "--no-warnings", "tests/fixtures/crypto_webidl.cjs"];
    let output = vela().args(args).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/crypto_webidl.txt"), "{output:?}");
}

/// `node:stream/iter` with its flag. The expected output is Node's.
#[test]
fn iterable_streams_are_nodes() {
    let args = ["--experimental-stream-iter", "--no-warnings", "tests/fixtures/stream_iter.cjs"];
    let output = vela().args(args).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/stream_iter.txt"), "{output:?}");
}

/// `node:vfs` with its flag: a mounted file system through `node:fs`. The expected output is Node's.
#[test]
fn a_virtual_file_system_is_nodes() {
    let args = ["--experimental-vfs", "--no-warnings", "tests/fixtures/vfs.cjs"];
    let output = vela().args(args).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/vfs.txt"), "{output:?}");
}

/// Without its flag there is no `node:vfs`. The expected output is Node's.
#[test]
fn a_virtual_file_system_needs_its_flag() {
    fixture_agrees("vfs_withheld", include_str!("fixtures/vfs_withheld.txt"));
}

/// `node:zlib/iter`, and what zstd says of a `pledgedSrcSize`. The expected output is Node's.
#[test]
fn iterable_compression_is_nodes() {
    let args = ["--experimental-stream-iter", "--no-warnings", "tests/fixtures/zlib_iter.cjs"];
    let output = vela().args(args).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/zlib_iter.txt"), "{output:?}");
}

/// `pull`, `pullSync` and `writer` of a FileHandle. The expected output is Node's.
#[test]
fn iterable_file_handles_are_nodes() {
    let args = ["--experimental-stream-iter", "--no-warnings", "tests/fixtures/file_handle_iter.cjs"];
    let output = vela().args(args).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/file_handle_iter.txt"), "{output:?}");
}

/// Without the flag there is no such built-in: Node's errors, for what the compiler links and
/// for what is found when it runs.
#[test]
fn iterable_streams_need_their_flag() {
    let source = r#"
        const { builtinModules, isBuiltin } = require('module');
        const code = (run) => { try { return typeof run(); } catch (error) { return error.code; } };
        console.log(code(() => require('stream/iter')), code(() => require('node:stream/iter')));
        console.log(['stream/iter', 'node:stream/iter', 'node:zlib/iter', 'node:nope'].map((id) => code(() => require(id))).join(' '));
        console.log(process.getBuiltinModule('stream/iter'), builtinModules.includes('stream/iter'), isBuiltin('node:stream/iter'));
        console.log(process.getBuiltinModule('zlib/iter'), builtinModules.includes('zlib/iter'), isBuiltin('node:zlib/iter'));
        const shown = (error) => console.log(error.code, error.message.split(' imported')[0]);
        const imports = () => import('stream/iter').catch(shown).then(() => import('node:stream/iter')).catch(shown);
        require('fs/promises').open(process.execPath).then((handle) => { console.log(handle.pull, handle.pullSync, handle.writer); return handle.close(); }).then(imports);
    "#;
    let expected = "MODULE_NOT_FOUND ERR_UNKNOWN_BUILTIN_MODULE\n\
        MODULE_NOT_FOUND ERR_UNKNOWN_BUILTIN_MODULE ERR_UNKNOWN_BUILTIN_MODULE ERR_UNKNOWN_BUILTIN_MODULE\n\
        undefined false false\n\
        undefined false false\n\
        undefined undefined undefined\n\
        ERR_MODULE_NOT_FOUND Cannot find package 'stream'\n\
        ERR_UNKNOWN_BUILTIN_MODULE No such built-in module: node:stream/iter\n";
    for flags in [&[][..], &["--experimental-stream-iter", "--no-experimental-stream-iter"]] {
        let output = vela().args(flags).args(["-e", source]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{output:?}");
    }
    let output = vela().args(["-e", "require('stream/iter').text('on').then(console.log)"]).env("NODE_OPTIONS", "--experimental-stream-iter").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "on\n", "{output:?}");
}

/// `createMac` and `getMacs`, with published CMAC, Poly1305 and SipHash vectors. The expected
/// output is Node's.
#[test]
fn macs_are_nodes() {
    fixture_agrees("crypto_mac", include_str!("fixtures/crypto_mac.txt"));
}

/// `Hash`, `Hmac` and the one-shot `hash`. The expected output is Node's.
#[test]
fn hashes_are_nodes() {
    fixture_agrees("crypto_hash", include_str!("fixtures/crypto_hash.txt"));
}

/// `pbkdf2` and `hkdf`: what they refuse, and in which order. The expected output is Node's.
#[test]
fn key_derivations_are_nodes() {
    fixture_agrees("crypto_kdf", include_str!("fixtures/crypto_kdf.txt"));
}

/// `tls.checkServerIdentity` and `tls.convertALPNProtocols`. The expected output is Node's.
#[test]
fn server_identity_is_nodes() {
    fixture_agrees("tls_identity", include_str!("fixtures/tls_identity.txt"));
}

/// `createSecureContext`: what it refuses, and a CA added to a context. The expected output is Node's.
#[test]
fn secure_contexts_are_nodes() {
    fixture_agrees("tls_context", include_str!("fixtures/tls_context.txt"));
}

/// The chains of certificates that a TLS peer accepts, and the errors of the others. The expected output is Node's.
#[test]
fn chains_of_certificates_are_checked_as_in_node() {
    fixture_agrees("tls_chains", include_str!("fixtures/tls_chains.txt"));
}

/// A session of HTTP/2 closes when its peer is gone and its writes fail at once, over TLS as well.
/// The expected output is Node's.
#[test]
fn an_http2_session_closes_without_its_peer() {
    fixture_agrees("http2_peer_gone", include_str!("fixtures/http2_peer_gone.txt"));
}

/// Sessions, tickets, protocols, certificates by name, clients' certificates, and data around the
/// end, for both versions. The expected output is Node's.
#[test]
fn both_ends_of_tls_agree_as_in_node() {
    fixture_agrees("tls_sessions", include_str!("fixtures/tls_sessions.txt"));
}

/// The options for TLS on the command line. The expected output is Node's.
#[test]
fn tls_options_on_the_command_line() {
    let print = |args: &[&str], what: &str| {
        let output = vela().args(args).args(["-p", what]).env_remove("NODE_EXTRA_CA_CERTS").output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    };
    let versions = "tls.DEFAULT_MIN_VERSION + ' ' + tls.DEFAULT_MAX_VERSION";
    assert_eq!(print(&[], versions), "TLSv1.2 TLSv1.3");
    assert_eq!(print(&["--tls-min-v1.3"], versions), "TLSv1.3 TLSv1.3");
    assert_eq!(print(&["--tls-max-v1.2", "--tls-min-v1.0"], versions), "TLSv1 TLSv1.2");
    let ciphers = "tls.DEFAULT_CIPHERS + ' ' + crypto.constants.defaultCipherList";
    assert_eq!(print(&["--tls-cipher-list=ABC"], ciphers), "ABC ABC");
    let output = vela().args(["--tls-min-v1.3", "--tls-max-v1.2", "-p", "1"]).output().unwrap();
    assert_eq!(output.status.code(), Some(9));
    assert!(String::from_utf8_lossy(&output.stderr).ends_with("either --tls-min-v1.3 or --tls-max-v1.2 can be used, not both\n"), "{output:?}");
}

/// `NODE_EXTRA_CA_CERTS` adds to the certificates that are trusted by default, and only to those.
#[test]
fn extra_certificates_are_trusted() {
    let folder = std::env::temp_dir().join(format!("vela-extra-ca-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let extra = folder.join("ca.pem");
    let print = |extra: &std::path::Path| {
        let what = "['extra', 'bundled'].map((type) => tls.getCACertificates(type).length > 0).join() + ' ' + \
                    (tls.getCACertificates().length - tls.rootCertificates.length)";
        let output = vela().args(["-p", what]).env("NODE_EXTRA_CA_CERTS", extra).output().unwrap();
        (String::from_utf8_lossy(&output.stdout).trim().to_string(), String::from_utf8_lossy(&output.stderr).to_string())
    };
    let made = vela()
        .args(["-e", "fs.writeFileSync(process.argv[1], require('./tests/fixtures/tls_chains.json').certs.root)"])
        .arg(&extra)
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    assert_eq!(print(&extra), ("true,true 1".to_string(), String::new()));
    let (counted, warned) = print(&folder.join("missing.pem"));
    assert_eq!(counted, "false,true 0");
    assert!(warned.starts_with("Warning: Ignoring extra certs from"), "{warned}");
    std::fs::remove_dir_all(&folder).unwrap();
}

/// DSA keys and signatures, and RSA without padding. The expected output is Node's.
#[test]
fn dsa_is_nodes() {
    fixture_agrees("crypto_dsa", include_str!("fixtures/crypto_dsa.txt"));
}

/// The expected output is Node's.
#[test]
fn subtle_crypto_wraps_and_tells_what_it_supports() {
    let output = vela().args(["--no-warnings", "tests/fixtures/subtle_crypto.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/subtle_crypto.txt"), "{output:?}");
}

/// Which usages each algorithm's keys can have, and that a key does only what it was made
/// for, whatever is written over its properties. The expected output is Node's.
#[test]
fn subtle_crypto_holds_a_key_to_its_usages() {
    fixture_agrees("webcrypto_usages", include_str!("fixtures/webcrypto_usages.txt"));
}

/// `crypto` and its keys refuse wrong receivers and mixed EC keys, and changed built-in
/// prototypes do not reach them. The expected output is Node's.
#[test]
fn webcrypto_guards_are_nodes() {
    fixture_agrees("webcrypto_guards", include_str!("fixtures/webcrypto_guards.txt"));
}

/// Every algorithm of `crypto.subtle`: its key formats, operations and refusals, and what
/// `supports` says of them. The expected output is Node's.
#[test]
fn subtle_crypto_has_nodes_algorithms() {
    fixture_agrees("webcrypto_algorithms", include_str!("fixtures/webcrypto_algorithms.txt"));
}

/// Imports are linked in the order of their local names, as in V8, so the error for several
/// missing ones names the same one every time. The expected output is Node's.
#[test]
fn the_missing_import_named_is_v8s() {
    fixture_agrees("import_missing_order", include_str!("fixtures/import_missing_order.txt"));
}

/// Published test vectors through `crypto.subtle`.
#[test]
fn subtle_crypto_agrees_with_published_vectors() {
    fixture_agrees("webcrypto_vectors", include_str!("fixtures/webcrypto_vectors.txt"));
}

/// `node:crypto`'s elliptic curves: `createECDH`, `diffieHellman`, `sign` with every hash and
/// both `dsaEncoding`s, and the key pairs. The expected output is Node's.
#[test]
fn crypto_has_nodes_elliptic_curves() {
    fixture_agrees("crypto_curves", include_str!("fixtures/crypto_curves.txt"));
}

/// The expected output is Node's.
#[test]
fn string_methods_have_nodes_lengths_and_names() {
    let output = vela().arg("tests/fixtures/string_shapes.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/string_shapes.txt"), "{output:?}");
}

/// The receivers of methods with all kinds of names, in stack traces. The expected output is Node's.
#[test]
fn stack_traces_name_the_receiver_of_an_identifier() {
    file_agrees("stack_receivers.mjs", include_str!("fixtures/stack_receivers.txt"));
}

/// The files loaded at first and later reach a parent that watches them. The expected output is Node's.
#[test]
fn a_program_tells_which_files_it_loads() {
    file_agrees("watch_reports.mjs", include_str!("fixtures/watch_reports.txt"));
}

/// `import()` of files that the program makes and changes first. The expected output is Node's.
#[test]
fn an_import_is_read_when_it_is_reached() {
    file_agrees("import_when_reached.mjs", include_str!("fixtures/import_when_reached.txt"));
}

/// Reserved words as the names of exports and imports. The expected output is Node's.
#[test]
fn any_word_names_an_export() {
    file_agrees("export_names/main.mjs", include_str!("fixtures/export_names.txt"));
}

/// WeakMap, WeakSet, WeakRef, FinalizationRegistry and what Node builds on them, over
/// collections. The expected output is Node's.
#[test]
fn what_is_held_weakly_dies() {
    let output = vela().args(["--expose-gc", "tests/fixtures/weak_references.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/weak_references.txt"), "{output:?}");
}

#[test]
fn a_frame_that_waits_holds_nothing_of_earlier_calls() {
    let output = vela().args(["--expose-gc", "tests/fixtures/suspended_frames.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/suspended_frames.txt"), "{output:?}");
}

/// The expected output is Node's.
#[test]
fn a_collection_frees_what_variables_let_go_of() {
    let output = vela().args(["--expose-gc", "tests/fixtures/gc_releases.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/gc_releases.txt"), "{output:?}");
}

/// Functions entered through what was remembered of them, or of others before: Node's output.
#[test]
fn a_call_enters_the_function_it_names() {
    let output = vela().args(["--expose-gc", "tests/fixtures/call_targets.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/call_targets.txt"), "{output:?}");
}

/// `String` objects, which share their structures by length: the expected output is Node's.
#[test]
fn string_objects_have_their_characters() {
    let output = vela().arg("tests/fixtures/string_wrappers.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/string_wrappers.txt"), "{output:?}");
}

/// Hashes of every short path through what normalizes them, both kinds: Node's output.
#[test]
fn paths_normalize_as_in_node() {
    let output = vela().arg("tests/fixtures/path_normalize.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/path_normalize.txt"), "{output:?}");
}

/// Searches of strings and arrays, and what a new `Map` or `Set` answers. The expected output is Node's.
#[test]
fn searches_find_what_node_finds() {
    fixture_agrees("searches", include_str!("fixtures/searches.txt"));
}

/// `JSON.stringify` of dates, whose methods may be replaced. The expected output is Node's.
#[test]
fn dates_are_written_as_json() {
    fixture_agrees("json_dates", include_str!("fixtures/json_dates.txt"));
}

/// The parts of every short path, and what a path that is none throws: Node's output.
#[test]
fn parts_of_paths_are_those_of_node() {
    fixture_agrees("path_parts", include_str!("fixtures/path_parts.txt"));
}

/// `readFile` of files of every kind and size, and its errors: Node's output.
#[test]
fn files_read_in_one_go_as_in_node() {
    fixture_agrees("read_file_job", include_str!("fixtures/read_file_job.txt"));
}

/// `path.relative` between paths of every kind: Node's output.
#[test]
fn relative_paths_are_those_of_node() {
    fixture_agrees("path_relative", include_str!("fixtures/path_relative.txt"));
}

/// `TextDecoder.decode`, of all the bytes and in parts, and what it refuses: Node's output.
#[test]
fn text_decodes_at_once_and_in_parts() {
    let output = vela().arg("tests/fixtures/decode_at_once.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/decode_at_once.txt"), "{output:?}");
}

/// What `bind` makes, called and constructed, and the short strings joined and cut on the way:
/// the expected output is Node's.
#[test]
fn bound_functions_call_as_in_node() {
    let output = vela().arg("tests/fixtures/bound_calls.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/bound_calls.txt"), "{output:?}");
}

/// Where a match can start is found without the engine. The expected output is Node's.
#[test]
fn a_search_skips_to_where_a_match_can_start() {
    fixture_agrees("regexp_starts", include_str!("fixtures/regexp_starts.txt"));
}

/// Loops in loops end, and characters past U+FFFF are matched whole or by halves. The
/// expected output is Node's.
#[test]
fn regular_expressions_repeat_groups_and_match_pairs() {
    fixture_agrees("regexp_pairs", include_str!("fixtures/regexp_pairs.txt"));
    fixture_agrees("regexp_groups", include_str!("fixtures/regexp_groups.txt"));
}

/// Groups in a lookbehind keep their names, though it goes from right to left. The expected
/// output is Node's.
#[test]
fn lookbehinds_have_their_groups_by_name() {
    fixture_agrees("regexp_lookbehinds", include_str!("fixtures/regexp_lookbehinds.txt"));
}

/// Classes with every flag, what is said of patterns that are none, and hashes of what 3000 random
/// patterns find. The expected output is Node's.
#[test]
fn regular_expressions_read_patterns_as_node_does() {
    fixture_agrees("regexp_classes", include_str!("fixtures/regexp_classes.txt"));
    fixture_agrees("regexp_messages", include_str!("fixtures/regexp_messages.txt"));
    fixture_agrees("regexp_random", include_str!("fixtures/regexp_random.txt"));
}

/// A search for `^` with `m` goes from one line to the next. The expected output is Node's.
#[test]
fn a_search_for_the_start_of_a_line_skips_the_line() {
    fixture_agrees("regexp_lines", include_str!("fixtures/regexp_lines.txt"));
}

/// Plain data of any length is written in one go, and the rest as before. The expected output is
/// Node's.
#[test]
fn long_json_text_is_nodes() {
    fixture_agrees("json_long", include_str!("fixtures/json_long.txt"));
}

/// Long strings that share their storage stay as they were. The expected output is Node's.
#[test]
fn long_strings_made_of_each_other_do_not_change() {
    fixture_agrees("shared_strings", include_str!("fixtures/shared_strings.txt"));
}

/// Loops over long runs in random patterns, and one of Tailwind's: hashes of Node's matches.
#[test]
fn regular_expressions_go_through_long_runs() {
    let output = vela().arg("tests/fixtures/regexp_runs.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/regexp_runs.txt"), "{output:?}");
}

/// Proxies where only ordinary objects were before: the expected output is Node's.
#[test]
fn a_proxy_runs_its_traps_at_a_place_that_met_plain_objects() {
    let output = vela().arg("tests/fixtures/proxy_sites.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/proxy_sites.txt"), "{output:?}");
}

/// Names that classic scripts of one global, and eval code, declare twice: Node's output.
#[test]
fn scripts_check_what_is_declared() {
    let output = vela().arg("tests/fixtures/script_declarations.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/script_declarations.txt"), "{output:?}");
}

/// 'destroy' hooks run in the check phase, also for resources that were collected.
/// The names a program sees of `node:async_hooks` are Node's, and none of the library's own.
#[test]
fn async_hooks_exports_only_what_node_does() {
    let source = "import * as hooks from 'node:async_hooks'; console.log(Object.keys(hooks.default).join()); \
        console.log(Object.keys(hooks).filter((name) => name !== 'module.exports').join())";
    let output = vela().args(["--input-type=module", "-e", source]).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "AsyncLocalStorage,createHook,executionAsyncId,triggerAsyncId,executionAsyncResource,asyncWrapProviders,AsyncResource\n\
         AsyncLocalStorage,AsyncResource,asyncWrapProviders,createHook,default,executionAsyncId,executionAsyncResource,triggerAsyncId\n",
        "{output:?}"
    );
}

#[test]
fn async_hooks_hear_of_destroyed_resources() {
    let output = vela().args(["--expose-gc", "tests/fixtures/async_destroy.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/async_destroy.txt"), "{output:?}");
}

/// Runs `code` from stdin: what it prints and its exit code.
fn from_stdin(args: &[&str], code: &str) -> (String, Option<i32>) {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = vela().args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(code.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    (String::from_utf8_lossy(&output.stdout).into_owned(), output.status.code())
}

/// A program given on stdin, as Node's internal/main/eval_stdin runs it.
#[test]
fn programs_run_from_stdin() {
    let argv = "console.log(process.argv.slice(1), process.execArgv.length, typeof process._eval)";
    assert_eq!(from_stdin(&[], argv), ("[] 0 string\n".into(), Some(0)));
    assert_eq!(from_stdin(&["-", "a", "b"], argv), ("[ '-', 'a', 'b' ] 0 string\n".into(), Some(0)));
    let module = "import { sep } from 'node:path'; console.log(typeof sep, await 1)";
    assert_eq!(from_stdin(&[], module), ("string 1\n".into(), Some(0)));
    assert_eq!(from_stdin(&["--input-type=module"], module), ("string 1\n".into(), Some(0)));
    assert_eq!(from_stdin(&[], "const x: number = 4; console.log(x)"), ("4\n".into(), Some(0)));
    assert_eq!(from_stdin(&["-p"], "1 + 2"), ("3\n".into(), Some(0)));
    assert_eq!(from_stdin(&["-p", "-"], "1 + 2"), ("3\n".into(), Some(0)));
    assert_eq!(from_stdin(&[], "#!/usr/bin/env node\nprocess.exitCode = 3"), (String::new(), Some(3)));
    assert_eq!(from_stdin(&[], ""), (String::new(), Some(0)));
    assert_eq!(from_stdin(&[], "throw 1").1, Some(1));
}

/// Node's exit codes for a main module that still awaits when nothing is left to run.
#[test]
fn an_unsettled_top_level_await_exits_with_13() {
    let ends = "process.on('exit', (code) => console.log(code, process.exitCode));";
    let wait = "await new Promise(() => {});";
    let module = |code: &str| from_stdin(&["--input-type=module"], code);
    assert_eq!(module(&format!("{ends}{wait}")), ("13 13\n".into(), Some(13)));
    assert_eq!(module(&format!("{ends}process.exitCode = 4;{wait}")), ("4 4\n".into(), Some(4)));
    assert_eq!(module(&format!("process.on('exit', () => {{ process.exitCode = 5; }});{wait}")).1, Some(5));
}

/// Node's warning has the place each module waits at, and `--no-warnings` silences it. The
/// expected text is Node's.
#[test]
fn an_unsettled_top_level_await_is_shown_where_it_waits() {
    let dir = std::path::absolute("tests/fixtures/unsettled").unwrap();
    let run = |args: &[&str]| {
        let output = vela().args(args).current_dir(&dir).env("VELA_ERRORS", "node").output().unwrap();
        assert_eq!(output.status.code(), Some(13), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    let shown = |name: &str, line: u32, code: &str, caret: &str| {
        format!("Warning: Detected unsettled top-level await at file://{}/{name}:{line}\n{code}\n{caret}^\n\n\n\n", dir.display())
    };
    let looped = shown("loop.mjs", 1, "for await (const x of [new Promise(() => {})]) {}", "                 ");
    let value = shown("value.mjs", 2, "\tconst z = [q, await Promise.race([])];", "\t              ");
    assert_eq!(run(&["main.mjs"]), looped + &value);
    let code = "await new Promise(() => {})";
    assert_eq!(run(&["--input-type=module", "-e", code]), shown("[eval1]", 1, code, ""));
    assert_eq!(run(&["--no-warnings", "main.mjs"]), "");
    assert_eq!(run(&["--no-warnings", "--input-type=module", "-e", code]), "");
}

/// A module given as code is `[eval1]` in the working directory, as in Node.
#[test]
fn an_evaluated_module_has_nodes_name() {
    let dir = std::env::current_dir().unwrap();
    let (dir, code) = (dir.display(), "console.log(import.meta.url, import.meta.filename, import.meta.dirname);");
    let expected = format!("file://{dir}/[eval1] {dir}/[eval1] {dir}\n");
    assert_eq!(from_stdin(&["--input-type=module"], code), (expected.clone(), Some(0)));
    assert_eq!(from_stdin(&["--input-type=module-typescript"], &format!("const a: number = 1; {code}")), (expected, Some(0)));
    assert_eq!(from_stdin(&["--input-type=commonjs-typescript"], "const a: number = 1; console.log(typeof require, a)"), ("function 1\n".into(), Some(0)));
}

/// Members a built-in loads only when asked for are named exports for ES modules.
#[test]
fn es_modules_import_every_member_of_a_builtin_by_name() {
    let output = vela().arg("tests/fixtures/builtin_names.mjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/builtin_names.txt"), "{output:?}");
}

fn fixture_agrees(name: &str, expected: &str) {
    file_agrees(&format!("{name}.cjs"), expected);
}

fn file_agrees(file: &str, expected: &str) {
    let output = vela().args(["--no-warnings", &format!("tests/fixtures/{file}")]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{output:?}");
    assert!(output.status.code().is_some(), "it was killed: {output:?}");
}

/// `TextDecoder`'s encodings but UTF-8: what every pair of bytes decodes to, the longer codes,
/// and streams with their errors and what is kept after them. The expected output is Node's.
#[test]
fn text_decoder_decodes_what_nodes_does() {
    fixture_agrees("text_decoder_legacy", include_str!("fixtures/text_decoder_legacy.txt"));
}

/// `URLPattern`: construction, members, matching and errors. The expected output is Node's.
#[test]
fn url_pattern_does_what_nodes_does() {
    fixture_agrees("url_pattern", include_str!("fixtures/url_pattern.txt"));
    fixture_agrees("url_pattern_exec", include_str!("fixtures/url_pattern_exec.txt"));
    fixture_agrees("url_pattern_syntax", include_str!("fixtures/url_pattern_syntax.txt"));
    fixture_agrees("url_pattern_spec", include_str!("fixtures/url_pattern_spec.txt"));
}

/// `Storage` and `sessionStorage`. The expected output is Node's.
#[test]
fn web_storage_does_what_nodes_does() {
    fixture_agrees("web_storage", include_str!("fixtures/web_storage.txt"));
    fixture_agrees("web_storage_inspect", include_str!("fixtures/web_storage_inspect.txt"));
}

/// `structuredClone` of instances, arrays with properties, expressions and buffers; the
/// `RegExp` statics; `next()` of a generator. The expected output is Node's.
#[test]
fn clones_regexp_statics_and_generators_are_nodes() {
    for (name, expected) in [
        ("clone_instances", include_str!("fixtures/clone_instances.txt")),
        ("clone_marks", include_str!("fixtures/clone_marks.txt")),
        ("regexp_legacy", include_str!("fixtures/regexp_legacy.txt")),
        ("generator_next", include_str!("fixtures/generator_next.txt")),
    ] {
        fixture_agrees(name, expected);
    }
}

/// The paths of Temporal that skip steps: values, errors and the order of reads. The
/// expected output is Node's.
#[test]
fn temporal_reads_and_throws_in_nodes_order() {
    fixture_agrees("temporal_fast", include_str!("fixtures/temporal_fast.txt"));
    fixture_agrees("temporal_getters", include_str!("fixtures/temporal_getters.txt"));
}

/// Built-in getters, `next` of a generator and `split`, where the VM skips steps. The
/// expected output is Node's.
#[test]
fn getters_generators_and_split_are_nodes() {
    fixture_agrees("getters_generators_split", include_str!("fixtures/getters_generators_split.txt"));
}

/// `structuredClone` refuses `Intl` objects, iterators and async generators. The expected
/// output is Node's.
#[test]
fn clones_refuse_intl_objects_and_iterators() {
    fixture_agrees("clone_intl_iterators", include_str!("fixtures/clone_intl_iterators.txt"));
}

/// `-e`, `-p` and standard input run as a script of the global scope, named `[eval]` or
/// `[stdin]`. The expected output is Node's.
#[test]
fn evaluated_code_is_a_global_script() {
    let cases: &[(&[&str], &str)] = &[
        (&["-e", "var a = 1; function f() {} console.log(globalThis.a, typeof globalThis.f, this === globalThis, __filename, __dirname, require.main, module.id)"], "1 function true [eval] . undefined [eval]"),
        (&["-e", "console.log(new Error('q').stack.split('\\n').slice(0, 2).join('|'))"], "Error: q|    at [eval]:1:13"),
        (&["-e", "console.log(process.argv.length, process.argv.slice(1), process.execArgv.length)", "a", "b"], "3 [ 'a', 'b' ] 2"),
        (&["-e", "x = 5; console.log(delete globalThis.x, typeof x)"], "true undefined"),
        (&["-e", "const c = 1; setTimeout(() => console.log(c, eval('c')), 1)"], "1 1"),
        (&["-e", "console.log(Object.keys(globalThis).includes('require'), process.mainModule, typeof os.cpus)"], "true undefined function"),
        (&["-e", "import path from 'node:path'; console.log(typeof path.join, typeof require)"], "function undefined"),
        (&["-p", "var q = 3; q * 2"], "6"),
        (&["-p", "({ a: 1 })"], "{ a: 1 }"),
        (&["-p", "undefined"], "undefined"),
    ];
    for (args, expected) in cases {
        let output = vela().args(*args).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout), format!("{expected}\n"), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
    }
    let output = vela().args(["-e", "let a = 1;\nnull.x"]).output().unwrap();
    let report = String::from_utf8_lossy(&output.stderr);
    assert!(report.contains("--> [eval]:2:6") && report.contains("null.x") && !report.contains("wrapper"), "{report}");
    // As Node prints it: the line that threw first, not where the library ran the code.
    let output = vela().args(["--errors", "node", "-e", "let a = 1;\nnull.x"]).output().unwrap();
    let report = String::from_utf8_lossy(&output.stderr);
    let expected = "[eval]:2\nnull.x\n     ^\n\nTypeError: Cannot read properties of null (reading 'x')\n    at [eval]:2:6\n    at runScriptInThisContext (node:internal/vm:";
    assert!(report.trim_start().starts_with(expected), "{report}");
    // A module's frames have its URL, where `[` is `%5B`: `assert` finds the line still.
    let code = "import assert from 'assert'; assert.ok(1 === 2)";
    let output = vela().args(["--input-type", "module", "-e", code]).output().unwrap();
    let report = String::from_utf8_lossy(&output.stderr);
    assert!(report.contains("falsy value") && report.contains("assert.ok(1 === 2)"), "{report}");
}

/// What the VM does itself for typed arrays, Buffers and regular expressions, and what it
/// leaves to the library. The expected output is Node's.
#[test]
fn direct_buffers_and_regexps_are_nodes() {
    for (name, expected) in [
        ("typed_construct", include_str!("fixtures/typed_construct.txt")),
        ("function_text", include_str!("fixtures/function_text.txt")),
        ("date_local", include_str!("fixtures/date_local.txt")),
        ("date_setters", include_str!("fixtures/date_setters.txt")),
        ("sequence_classes", include_str!("fixtures/sequence_classes.txt")),
        ("buffer_text", include_str!("fixtures/buffer_text.txt")),
        ("match_arrays", include_str!("fixtures/match_arrays.txt")),
        ("regexp_flags", include_str!("fixtures/regexp_flags.txt")),
        ("date_receivers", include_str!("fixtures/date_receivers.txt")),
        ("bigint_shifts", include_str!("fixtures/bigint_shifts.txt")),
        ("bigint_products", include_str!("fixtures/bigint_products.txt")),
        ("short_pieces", include_str!("fixtures/short_pieces.txt")),
        ("repeated_first", include_str!("fixtures/repeated_first.txt")),
        ("subclass_of_builtin", include_str!("fixtures/subclass_of_builtin.txt")),
        ("late_frames", include_str!("fixtures/late_frames.txt")),
        ("yield_star_iterator", include_str!("fixtures/yield_star_iterator.txt")),
        ("method_call_many_shapes", include_str!("fixtures/method_call_many_shapes.txt")),
        ("matchall_taken_whole", include_str!("fixtures/matchall_taken_whole.txt")),
        ("direct_sets", include_str!("fixtures/direct_sets.txt")),
        ("direct_uri", include_str!("fixtures/direct_uri.txt")),
        ("direct_typed", include_str!("fixtures/direct_typed.txt")),
        ("direct_dataview", include_str!("fixtures/direct_dataview.txt")),
        ("direct_groupby", include_str!("fixtures/direct_groupby.txt")),
        ("direct_proxy", include_str!("fixtures/direct_proxy.txt")),
        ("shown_values", include_str!("fixtures/shown_values.txt")),
        ("match_all", include_str!("fixtures/match_all.txt")),
        ("vm_builtins_45", include_str!("fixtures/vm_builtins_45.txt")),
        ("vm_builtins_46", include_str!("fixtures/vm_builtins_46.txt")),
        ("refused_writes", include_str!("fixtures/refused_writes.txt")),
        ("vm_builtins_47_inspect", include_str!("fixtures/vm_builtins_47_inspect.txt")),
        ("vm_builtins_47_json", include_str!("fixtures/vm_builtins_47_json.txt")),
        ("vm_builtins_47_groupby", include_str!("fixtures/vm_builtins_47_groupby.txt")),
        ("vm_builtins_47_buffer", include_str!("fixtures/vm_builtins_47_buffer.txt")),
        ("vm_builtins_47_proxy_set", include_str!("fixtures/vm_builtins_47_proxy_set.txt")),
        ("paths48_apply", include_str!("fixtures/paths48_apply.txt")),
        ("paths48_case", include_str!("fixtures/paths48_case.txt")),
        ("paths48_forin", include_str!("fixtures/paths48_forin.txt")),
        ("paths48_nullproto", include_str!("fixtures/paths48_nullproto.txt")),
        ("paths48_strings", include_str!("fixtures/paths48_strings.txt")),
        ("readdir_order", include_str!("fixtures/readdir_order.txt")),
        ("webstreams_edges", include_str!("fixtures/webstreams_edges.txt")),
        ("webstreams_order", include_str!("fixtures/webstreams_order.txt")),
        ("queuingstrategies_edges", include_str!("fixtures/queuingstrategies_edges.txt")),
        ("wide_objects", include_str!("fixtures/wide_objects.txt")),
        ("from_async_ticks", include_str!("fixtures/from_async_ticks.txt")),
        ("json_replacer_stacks", include_str!("fixtures/json_replacer_stacks.txt")),
        ("date_locale_kept", include_str!("fixtures/date_locale_kept.txt")),
        ("regexp_paths", include_str!("fixtures/regexp_paths.txt")),
    ] {
        fixture_agrees(name, expected);
    }
}

/// `Intl.DateTimeFormat`: ranges, the calendars and an offset of zero. The expected
/// output is Node's.
#[test]
fn date_ranges_and_calendars_are_nodes() {
    for (name, expected) in [
        ("intl_date_ranges", include_str!("fixtures/intl_date_ranges.txt")),
        ("intl_calendar_times", include_str!("fixtures/intl_calendar_times.txt")),
        ("intl_islamic", include_str!("fixtures/intl_islamic.txt")),
        ("intl_offset_zero", include_str!("fixtures/intl_offset_zero.txt")),
        ("intl_regions", include_str!("fixtures/intl_regions.txt")),
        ("intl_region_dates", include_str!("fixtures/intl_region_dates.txt")),
        ("intl_region_numbers", include_str!("fixtures/intl_region_numbers.txt")),
        ("intl_range_widths", include_str!("fixtures/intl_range_widths.txt")),
        ("intl_rounding_priority", include_str!("fixtures/intl_rounding_priority.txt")),
        ("intl_numbering_systems", include_str!("fixtures/intl_numbering_systems.txt")),
        ("intl_locale_keywords", include_str!("fixtures/intl_locale_keywords.txt")),
        ("intl_calendar_ranges", include_str!("fixtures/intl_calendar_ranges.txt")),
        ("intl_hebrew_months", include_str!("fixtures/intl_hebrew_months.txt")),
        ("intl_iso8601", include_str!("fixtures/intl_iso8601.txt")),
        ("intl_iso8601_temporal", include_str!("fixtures/intl_iso8601_temporal.txt")),
        ("intl_zone_history", include_str!("fixtures/intl_zone_history.txt")),
    ] {
        fixture_agrees(name, expected);
    }
}

/// `node:dgram` over its handle: order, errors and sizes. The expected output is Node's.
#[test]
fn datagram_sockets_behave_as_in_node() {
    fixture_agrees("dgram_port", include_str!("fixtures/dgram_port.txt"));
}

/// `Object.defineProperty` and `Reflect.defineProperty` of a typed array's elements, and symbols
/// whose descriptions are numbers. The expected output is Node's.
#[test]
fn typed_array_elements_are_defined_as_nodes() {
    fixture_agrees("typed_define", include_str!("fixtures/typed_define.txt"));
}

/// Reads, writes and `in` of proxies, with and without traps. The expected output is Node's.
#[test]
fn proxies_are_nodes() {
    fixture_agrees("proxy_paths", include_str!("fixtures/proxy_paths.txt"));
}

/// Traces of functions called through `call`, bound functions and proxies. The expected output is
/// Node's.
#[test]
fn traces_name_the_receiver_passed_on() {
    fixture_agrees("receiver_traces", include_str!("fixtures/receiver_traces.txt"));
}

/// Proxies called, constructed and made. The expected output is Node's.
#[test]
fn proxies_are_called_as_nodes() {
    fixture_agrees("proxy_calls", include_str!("fixtures/proxy_calls.txt"));
}

/// `Function`, `GeneratorFunction` and their kin. The expected output is Node's.
#[test]
fn functions_are_made_from_source_as_nodes() {
    fixture_agrees("dynamic_functions", include_str!("fixtures/dynamic_functions.txt"));
}

/// The properties of the built-ins. The expected output is Node's.
#[test]
fn builtins_have_nodes_shapes() {
    fixture_agrees("builtin_shapes", include_str!("fixtures/builtin_shapes.txt"));
}

/// Collections nothing was put in yet, and built-ins made by `new`. The expected output is
/// Node's.
#[test]
fn collections_are_made_as_nodes() {
    fixture_agrees("collection_construct", include_str!("fixtures/collection_construct.txt"));
}

/// `call`, `apply` and `instanceof` with every kind of function, receiver, list and class. The
/// expected output is Node's.
#[test]
fn call_apply_and_instanceof_are_nodes() {
    fixture_agrees("call_apply_instanceof", include_str!("fixtures/call_apply_instanceof.txt"));
}

/// `super.x`, `in` and calls with a spread, of every kind of object and function. The expected
/// output is Node's.
#[test]
fn super_in_and_spread_are_nodes() {
    fixture_agrees("super_in_spread", include_str!("fixtures/super_in_spread.txt"));
}

/// Defaults in declarations, assignments, parameters, loops and `catch`. The expected output
/// is Node's.
#[test]
fn defaults_are_named() {
    fixture_agrees("default_names", include_str!("fixtures/default_names.txt"));
}

/// What `vm` scripts declare: seen by other scripts, functions and the program as it changes,
/// also when one script runs in several contexts. The expected output is Node's.
#[test]
fn scripts_share_their_names() {
    fixture_agrees("vm_script_names", include_str!("fixtures/vm_script_names.txt"));
}

/// `s[i]` and `===` of strings kept in every way. The expected output is Node's.
#[test]
fn string_units_are_read_and_compared() {
    fixture_agrees("string_units", include_str!("fixtures/string_units.txt"));
}

/// Domains around requests, promises, timers and ticks, handlers that throw (exit code 7) and
/// `--abort-on-uncaught-exception`. The expected output is Node's.
#[test]
fn domains_follow_asynchronous_work() {
    fixture_agrees("domains", include_str!("fixtures/domains.txt"));
}

/// Scripts of `node:vm`: names shared between them and with the sandbox, places with offsets,
/// `compileFunction`, cached data and `import()`. The expected output is Node's.
#[test]
fn vm_scripts_work_as_in_node() {
    fixture_agrees("vm_scripts", include_str!("fixtures/vm_scripts.txt"));
}

/// A script compiled once runs in several contexts. The expected output is Node's.
#[test]
fn vm_scripts_run_again() {
    fixture_agrees("vm_script_reruns", include_str!("fixtures/vm_script_reruns.txt"));
}

/// The place of a name that is not defined. The expected output is Node's.
#[test]
fn undefined_names_are_where_node_says() {
    fixture_agrees("name_positions", include_str!("fixtures/name_positions.txt"));
}

/// Code that does not parse: V8's messages, and the source line with a caret above the
/// stack of what `require` throws. The expected output is Node's.
#[test]
fn syntax_errors_read_as_in_node() {
    fixture_agrees("syntax_errors", include_str!("fixtures/syntax_errors.txt"));
}

/// What a program may not say twice, where or how, with the place of each. The expected output
/// is Node's.
#[test]
fn early_errors_are_nodes() {
    fixture_agrees("early_errors", include_str!("fixtures/early_errors.txt"));
}

/// Array patterns: closed iterators, the order of their steps, and names without a value yet.
/// The expected output is Node's.
#[test]
fn array_patterns_step_as_in_node() {
    fixture_agrees("pattern_steps", include_str!("fixtures/pattern_steps.txt"));
}

/// `for...of` over maps and sets, array patterns over arrays and iterators, and prototypes of
/// literals. The expected output is Node's.
#[test]
fn walks_and_patterns_are_nodes() {
    fixture_agrees("walks", include_str!("fixtures/walks.txt"));
}

/// Loops and patterns over a program's own iterators and the built-in ones, stepped by hand,
/// changed or ended early. The expected output is Node's.
#[test]
fn iterators_are_nodes() {
    fixture_agrees("iterators", include_str!("fixtures/iterators.txt"));
}

/// `caller`, `using` in loops, optional calls, templates, BigInt keys and `__proto__:`. The
/// expected output is Node's.
#[test]
fn smaller_rules_of_the_language_are_kept() {
    fixture_agrees("language_rules", include_str!("fixtures/language_rules.txt"));
}

/// Two `export *` with different bindings of a name, imported statically and by `import()`. The
/// expected output is Node's.
#[test]
fn conflicting_star_exports_are_no_exports() {
    file_agrees("star_conflicts/main.mjs", include_str!("fixtures/star_conflicts.txt"));
}

/// Arrays of rest parameters count towards a collection, and one there keeps the call.
#[test]
fn rest_arrays_are_collected() {
    fixture_agrees("rest_collected", include_str!("fixtures/rest_collected.txt"));
}

/// A bound function's own properties are made when they are first used. The expected output is
/// Node's.
#[test]
fn bound_functions_are_nodes() {
    fixture_agrees("bound_functions", include_str!("fixtures/bound_functions.txt"));
}

/// The expected output is Node's.
#[test]
fn dgram_sends_every_view_and_binds_with_only_a_callback() {
    fixture_agrees("dgram_views", include_str!("fixtures/dgram_views.txt"));
}

/// `access` and `copyFile` modes, recursive `readdir` names and a failed write. The expected
/// output is Node's.
#[test]
fn file_arguments_are_checked_as_node_does() {
    fixture_agrees("fs_args", include_str!("fixtures/fs_args.txt"));
}

/// `process.stdout` sent to a file is a stream, and the console's lines keep their order with
/// its writes. The expected output is Node's.
#[test]
fn stdout_to_a_file_is_a_stream() {
    fixture_agrees("stdout_file", include_str!("fixtures/stdout_file.txt"));
}

/// `fs.Dir` over an open folder. The expected output is Node's.
#[test]
fn directories_are_read_through_a_handle() {
    fixture_agrees("fs_dir", include_str!("fixtures/fs_dir.txt"));
}

/// What `fs.watch` tells of each change, which depends on the system. The expected output is Node's.
#[cfg(target_os = "macos")]
#[test]
fn watches_tell_what_node_tells() {
    fixture_agrees("fs_watch_events", include_str!("fixtures/fs_watch_events.txt"));
}

/// `fs.watch` and `fs.watchFile`. The expected output is Node's.
#[test]
fn files_are_watched_as_node_does() {
    fixture_agrees("fs_watch", include_str!("fixtures/fs_watch.txt"));
}

/// What `fs.rmSync` cannot remove. The expected output is Node's on macOS.
#[cfg(target_os = "macos")]
#[test]
fn what_cannot_be_removed_fails_as_in_node() {
    fixture_agrees("fs_rm", include_str!("fixtures/fs_rm.txt"));
}

/// `readdir` of a Buffer, `COPYFILE_EXCL`, `mkdtempDisposableSync`. The expected output is Node's.
#[test]
fn fs_details_are_as_in_node() {
    fixture_agrees("fs_details", include_str!("fixtures/fs_details.txt"));
}

/// The copies of `fs.cp` and `fs.cpSync`, and those they refuse. The expected output is macOS's:
/// its words and errnos.
#[cfg(target_os = "macos")]
#[test]
fn trees_are_copied_as_in_node() {
    fixture_agrees("fs_cp", include_str!("fixtures/fs_cp.txt"));
    fixture_agrees("fs_cp_paths", include_str!("fixtures/fs_cp_paths.txt"));
}

/// `fs.glob` and `path.matchesGlob`. The expected output is Node's.
#[test]
fn globs_match_as_in_node() {
    fixture_agrees("fs_glob", include_str!("fixtures/fs_glob.txt"));
}

/// `node:dns` against a name server of the test's own. The expected output is Node's.
#[test]
fn name_servers_are_asked_as_node_does() {
    fixture_agrees("dns_resolve", include_str!("fixtures/dns_resolve.txt"));
}

/// The callbacks of `node:fs` run as their requests. The expected output is Node's.
#[test]
fn fs_callbacks_run_as_their_requests() {
    fixture_agrees("fs_hooks", include_str!("fixtures/fs_hooks.txt"));
}

/// Ticks and promise jobs run after the callback of each request. The expected output is Node's.
#[test]
fn each_request_callback_is_a_turn() {
    fixture_agrees("request_callbacks", include_str!("fixtures/request_callbacks.txt"));
}

/// `process.execve`, `loadEnvFile`, the environment's flags and other members. The expected
/// output is Node's.
#[test]
fn process_members_are_as_in_node() {
    fixture_agrees("process_parts", include_str!("fixtures/process_parts.txt"));
}

/// Users, groups and ends of the process: `setuid` and its like, `execve`, `_fatalException`. The
/// expected output is Node's.
#[test]
fn process_credentials_are_as_in_node() {
    fixture_agrees("process_credentials", include_str!("fixtures/process_credentials.txt"));
}

/// The options of `net`'s family autoselection. The expected output is Node's.
#[test]
fn family_autoselection_takes_node_options() {
    fixture_agrees("net_family_flags", include_str!("fixtures/net_family_flags.txt"));
}

/// What a `Worker`'s parent hears of its errors, and what a worker may not do. The expected
/// output is Node's.
#[test]
fn worker_errors_reach_the_parent() {
    fixture_agrees("worker_errors", include_str!("fixtures/worker_errors.txt"));
}

/// Message ports, broadcast channels and the surface of `Worker`. The expected output is Node's.
#[test]
fn ports_and_workers_behave_as_in_node() {
    fixture_agrees("worker_ports", include_str!("fixtures/worker_ports.txt"));
}

/// `createCipheriv`, `createDecipheriv` and `getCipherInfo`: tags, states, errors, encodings. The
/// expected output is Node's.
#[test]
fn ciphers_are_nodes() {
    fixture_agrees("ciphers", include_str!("fixtures/ciphers.txt"));
}

/// Certificates that go to a worker and come back. The expected output is Node's.
#[test]
fn certificates_reach_a_worker() {
    fixture_agrees("worker_certificates", include_str!("fixtures/worker_certificates.txt"));
}

/// `node:zlib`'s limits and node_zlib.cc's errors. The expected output is Node's.
#[test]
fn zlib_limits_are_as_in_node() {
    fixture_agrees("zlib_limits", include_str!("fixtures/zlib_limits.txt"));
}

/// `node:zlib`'s ZIP archive API. The expected output is Node's.
#[test]
fn zip_archives_are_as_in_node() {
    fixture_agrees("zlib_zip", include_str!("fixtures/zlib_zip.txt"));
}

/// Web streams and abort signals move with a message or a clone. The expected output is Node's.
#[test]
fn streams_and_signals_are_transferred() {
    fixture_agrees("stream_transfer", include_str!("fixtures/stream_transfer.txt"));
}

/// A FileHandle and WebAssembly's objects in a message. The expected output is Node's.
#[test]
fn file_handles_are_transferred() {
    fixture_agrees("handle_transfer", include_str!("fixtures/handle_transfer.txt"));
}

/// What V8 says of a proxy whose traps lie. The expected output is Node's.
#[test]
fn proxies_say_which_trap_lied() {
    fixture_agrees("proxy_invariants", include_str!("fixtures/proxy_invariants.txt"));
}

/// The errors of private methods and accessors on an object without them. The expected output is Node's.
#[test]
fn private_methods_check_their_class() {
    fixture_agrees("private_brands", include_str!("fixtures/private_brands.txt"));
}

/// Encoders, consumers, proxies' keys and literal evals. The expected output is Node's.
#[test]
fn small_gaps_nodes_tests_found() {
    fixture_agrees("small_node_gaps", include_str!("fixtures/small_node_gaps.txt"));
}

/// A response body comes off the socket as it is read. The expected output is Node's.
#[test]
fn a_fetch_body_waits_for_its_reader() {
    fixture_agrees("fetch_body_pressure", include_str!("fixtures/fetch_body_pressure.txt"));
}

/// `close` says whether there was an error, and a server hears of a client that left. The expected output is Node's.
#[test]
fn socket_close_says_whether_there_was_an_error() {
    fixture_agrees("socket_close", include_str!("fixtures/socket_close.txt"));
}

/// Sockets and servers of `node:net`: order, errors, sizes. The expected output is Node's.
#[test]
fn sockets_behave_as_in_node() {
    fixture_agrees("net_port", include_str!("fixtures/net_port.txt"));
}

/// The parser, messages, refusals and clients that leave, of `node:http`. The expected output is Node's.
#[test]
fn http_behaves_as_in_node() {
    fixture_agrees("http_port", include_str!("fixtures/http_port.txt"));
}

#[test]
fn built_ins_have_the_frames_node_shows() {
    fixture_agrees("builtin_frames", include_str!("fixtures/builtin_frames.txt"));
    fixture_agrees("library_frames", include_str!("fixtures/library_frames.txt"));
}

/// `import()` of a name only running tells: one instance of each module whoever asks,
/// cycles, URLs, whose `import()` it is, options and errors. The expected output is Node's.
#[test]
fn computed_import_shares_modules_as_node_does() {
    let run = |main: &str| {
        let output = vela().args(["--no-warnings", &format!("tests/fixtures/computed_import/{main}.mjs")]).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(run("main"), include_str!("fixtures/computed_import.txt"));
    // The entry in a cycle, with and without a top-level `await`.
    let ring = "main b ReferenceError\nring c\nring b ReferenceError\nring a\nmain a\n";
    assert_eq!(run("main_ring"), ring);
    assert_eq!(run("main_ring_sync"), ring);
}

/// The expected output is Node's.
#[test]
fn an_import_call_takes_no_spread_and_no_new() {
    fixture_agrees("import_syntax", include_str!("fixtures/import_syntax.txt"));
}

/// Each step of an `import()` is on the microtask it is on in Node, for literal and computed
/// names: modules that await, fail, form cycles, are CommonJS, built in, or loaded before by
/// a static import or `require`. The expected output is Node's.
#[test]
fn import_settles_on_the_microtask_node_does() {
    let mut found = String::new();
    for main in ["literal.cjs", "computed.mjs"] {
        let output = vela().args(["--no-warnings", &format!("tests/fixtures/import_ticks/{main}")]).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        found.push_str(&String::from_utf8(output.stdout).unwrap());
    }
    assert_eq!(found, include_str!("fixtures/import_ticks.txt"));
}

/// The expected output is Node's.
#[test]
fn views_follow_their_buffer() {
    fixture_agrees("buffer_views", include_str!("fixtures/buffer_views.txt"));
}

/// The expected output is Node's.
#[test]
fn with_resolvers_makes_a_promise_and_its_functions() {
    fixture_agrees("with_resolvers", include_str!("fixtures/with_resolvers.txt"));
}

/// The expected output is Node's.
#[test]
fn new_bind_and_strings_take_their_short_ways() {
    fixture_agrees("made_things", include_str!("fixtures/made_things.txt"));
}

/// The expected output is Node's.
#[test]
fn a_worker_is_online_whatever_it_loads() {
    fixture_agrees("worker_online", include_str!("fixtures/worker_online.txt"));
}

/// Constructors that only store values, which run without a frame, and array literals. The
/// expected output is Node's.
#[test]
fn constructors_that_only_store_values() {
    fixture_agrees("new_initializers", include_str!("fixtures/new_initializers.txt"));
}

/// The expected output is Node's.
#[test]
fn generators_step_as_iterators() {
    fixture_agrees("generator_steps", include_str!("fixtures/generator_steps.txt"));
}

/// The expected output is Node's.
#[test]
fn for_of_reads_next_once_and_checks_results() {
    fixture_agrees("for_of_protocol", include_str!("fixtures/for_of_protocol.txt"));
}

/// The expected output is Node's.
#[test]
fn fill_sets_what_was_a_hole() {
    fixture_agrees("array_fill", include_str!("fixtures/array_fill.txt"));
}

/// `new Array` made at once, and collection iterators spread at once. The expected output is Node's.
#[test]
fn array_lengths_and_spreads_are_nodes() {
    fixture_agrees("array_length_spread", include_str!("fixtures/array_length_spread.txt"));
}

/// Each kind's element conversions, and views that share, move and lose bytes. The expected
/// output is Node's.
#[test]
fn typed_elements_are_nodes() {
    fixture_agrees("typed_elements", include_str!("fixtures/typed_elements.txt"));
}

/// A literal's property defined again, and class fields over properties an object has. The
/// expected output is Node's.
#[test]
fn properties_defined_again_are_nodes() {
    fixture_agrees("define_again", include_str!("fixtures/define_again.txt"));
}

/// A worker whose loop spends its steps inside `new` still answers. The expected output is
/// Node's.
#[test]
fn workers_spinning_in_new_answer() {
    fixture_agrees("worker_spins_making", include_str!("fixtures/worker_spins_making.txt"));
}

/// `Math.max` and `Math.min` over zeros, NaNs and ties. The expected output is Node's.
#[test]
fn math_extremes_are_nodes() {
    fixture_agrees("math_extremes", include_str!("fixtures/math_extremes.txt"));
}

/// Spread of collections, their iterators and strings, patched and not. The expected output
/// is Node's.
#[test]
fn spread_of_collections_is_nodes() {
    fixture_agrees("spread_collections", include_str!("fixtures/spread_collections.txt"));
}

/// The methods of typed arrays that call back: species, detached and resized buffers, what
/// the callback returns, traces. The expected output is Node's.
#[test]
fn typed_array_callbacks_are_nodes() {
    fixture_agrees("typed_callbacks", include_str!("fixtures/typed_callbacks.txt"));
}

#[test]
fn object_to_string_texts() {
    fixture_agrees("object_to_string_texts", include_str!("fixtures/object_to_string_texts.txt"));
}

#[test]
fn atomics_order_is_nodes() {
    fixture_agrees("atomics_order", include_str!("fixtures/atomics_order.txt"));
}

#[test]
fn collection_copy_guards_are_nodes() {
    fixture_agrees("collection_copy_guards", include_str!("fixtures/collection_copy_guards.txt"));
}

#[test]
fn promise_hook_dispatch_is_nodes() {
    fixture_agrees("promise_hook_dispatch", include_str!("fixtures/promise_hook_dispatch.txt"));
}

#[test]
fn async_hook_sequences_are_nodes() {
    fixture_agrees("async_hook_sequence", include_str!("fixtures/async_hook_sequence.txt"));
}

#[test]
fn finally_values_are_nodes() {
    fixture_agrees("finally_values", include_str!("fixtures/finally_values.txt"));
}

/// The expected output is Node's, its bytes too: they are V8's format.
#[test]
fn serialized_values_are_v8s_bytes() {
    fixture_agrees("serialize", include_str!("fixtures/serialize.txt"));
}

/// Through a worker's port and an 'advanced' child's channel. The expected output is Node's.
#[test]
fn messages_arrive_as_they_were_sent() {
    fixture_agrees("serialize_messages", include_str!("fixtures/serialize_messages.txt"));
}

/// Views compare by their bytes, whatever their size. The expected output is Node's.
#[test]
fn views_are_equal_by_their_bytes() {
    fixture_agrees("view_equality", include_str!("fixtures/view_equality.txt"));
}

/// The expected output is Node's.
#[test]
fn a_clusters_workers_share_a_port_and_end() {
    fixture_agrees("cluster", include_str!("fixtures/cluster.txt"));
}

/// Calls into another file and back: traces, `catch` and `finally`, generators and async
/// functions, classes, functions compiled late, the depth at which recursion ends and `vm`
/// contexts. The expected output is Node's.
#[test]
fn calls_between_files_are_like_calls_within_one() {
    fixture_agrees("between_files", include_str!("fixtures/between_files.txt"));
}

/// What the loader moves, skips and joins: constants made before a loop, stores nothing
/// reads, conditions asked twice, returned constants, passes over an array, uncleared
/// variables. The expected output is Node's.
#[test]
fn what_the_loader_leaves_out_does_not_show() {
    fixture_agrees("loader_passes", include_str!("fixtures/loader_passes.txt"));
}

/// With `Function.prototype.apply` and others of that name. The expected output is Node's.
#[test]
fn apply_takes_the_arguments_a_function_got() {
    fixture_agrees("apply_arguments", include_str!("fixtures/apply_arguments.txt"));
}

/// However deep, and whichever way its `try` is left. The expected output is Node's.
#[test]
fn a_finally_is_one_piece_of_code() {
    fixture_agrees("finally_once", include_str!("fixtures/finally_once.txt"));
}

/// The expected output is Node's.
#[test]
fn a_finally_breaks_the_loops_around_it() {
    fixture_agrees("finally_leaves", include_str!("fixtures/finally_leaves.txt"));
}

/// Branches in a function too long for them to reach each other: `if`s, loops and a `switch`
/// around thousands of statements.
#[test]
fn branches_reach_across_a_long_function() {
    let filler = "n = n + 1; if (n % 7 === 3) n += 2; ".repeat(6000);
    let source = format!("function f(a) {{ let n = 0; for (let i = 0; i < 2; i++) {{ if (a) {{ {filler} }} else {{ n -= 1; }} }} return n; }} console.log(f(1), f(0));");
    let short = "function f(a) { let n = 0; for (let i = 0; i < 2; i++) { if (a) { for (let k = 0; k < 6000; k++) { n = n + 1; if (n % 7 === 3) n += 2; } } else { n -= 1; } } return n; } console.log(f(1), f(0));";
    let run = |source: &str| {
        let output = vela().args(["-e", source]).output().unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr)
    };
    assert_eq!(run(&source), run(short));
}

/// Histograms and their export, user timing, timerified functions, what `fetch` reports and a
/// monitor that keeps nothing alive. The expected output is Node's.
#[test]
fn perf_hooks_measures_what_nodes_does() {
    fixture_agrees("perf_hooks", include_str!("fixtures/perf_hooks.txt"));
}

/// `--test`: files in processes of their own and in one, what the options select, reporters,
/// reruns, global setup, mocked classes and watching. The expected output is Node's.
#[test]
fn test_runs_files_as_nodes_does() {
    fixture_agrees("test_runner_cli", include_str!("fixtures/test_runner_cli.txt"));
}

/// `module.enableCompileCache`, `flushCompileCache` and `getCompileCacheDir`, the variables for
/// them, and what `NODE_DEBUG_NATIVE` shows of the cache. The expected output is Node's.
#[test]
fn the_compile_cache_is_nodes() {
    fixture_agrees("compile-cache", include_str!("fixtures/compile-cache.txt"));
}

/// On macOS nothing can be made in `/`, and Node says of a directory there that it does not exist.
#[cfg(target_os = "macos")]
#[test]
fn a_directory_that_cannot_be_made_in_the_root_does_not_exist() {
    let code = "try { fs.mkdirSync('/vela-none/x', { recursive: true }) } catch (error) { console.log(error.message) }";
    let output = vela().args(["-e", code]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "ENOENT: no such file or directory, mkdir '/vela-none/x'\n", "{output:?}");
}

/// A worker ends with its parent, whether that exits, is killed or has nothing left to do, and
/// whether the worker waits, is busy or has one of its own. The expected output is Node's.
#[test]
fn a_worker_ends_with_its_parent() {
    fixture_agrees("worker_parent_gone", include_str!("fixtures/worker_parent_gone.txt"));
}

/// Also with one that exits while the worker starts, when it can no longer be watched but is
/// still the parent. The expected output is Node's.
#[test]
fn a_worker_ends_with_a_parent_that_is_exiting() {
    fixture_agrees("worker_parent_exits", include_str!("fixtures/worker_parent_exits.txt"));
}

/// What each sync call of `node:fs` throws when it fails, the paths it takes, and that a failure
/// is told once. The expected output is Node's.
#[test]
fn a_sync_fs_call_fails_as_nodes_does() {
    fixture_agrees("fs_failures", include_str!("fixtures/fs_failures.txt"));
}

/// Work for the thread pool runs while the program goes on, and what a request's callback throws
/// is uncaught. The expected output is Node's.
#[test]
fn work_for_the_thread_pool_starts_at_once() {
    fixture_agrees("pool_starts_at_once", include_str!("fixtures/pool_starts_at_once.txt"));
}

/// Files and ciphers share as many threads as libuv has, by `UV_THREADPOOL_SIZE`, also when the
/// program sets it before the first work; watching a file takes none. The expected output is Node's.
#[test]
fn files_and_ciphers_share_libuvs_threads() {
    fixture_agrees("thread_pool_size", include_str!("fixtures/thread_pool_size.txt"));
}

/// Copies within a buffer and between two, and `subarray`, also of a view that follows its
/// buffer's length. The expected output is Node's.
#[test]
fn typed_arrays_copy_and_share_their_bytes() {
    fixture_agrees("typed_copies", include_str!("fixtures/typed_copies.txt"));
}

/// The BigInt fields of a stat are those of the plain one. The expected output is Node's.
#[test]
fn a_stat_with_bigints_agrees_with_a_plain_one() {
    fixture_agrees("stat_bigint", include_str!("fixtures/stat_bigint.txt"));
}

/// `super` where there is none is an error when the text is compiled, also in a function that is
/// never called. The expected output is Node's.
#[test]
fn a_misplaced_super_is_an_early_error() {
    fixture_agrees("misplaced_super", include_str!("fixtures/misplaced_super.txt"));
}

/// `workerData`, environment data, arguments, variables and code reach a worker, and are not in its
/// environment, its command line or a file, nor in what a program it starts gets. The expected
/// output is Node's.
#[test]
fn what_a_worker_is_given_stays_private() {
    fixture_agrees("worker_start", include_str!("fixtures/worker_start.txt"));
}

/// The files made for a worker go though its parent was killed and could not remove them.
#[test]
fn a_worker_leaves_no_files() {
    let dir = std::env::temp_dir().join(format!("vela-worker-files-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = "const { Worker } = require('worker_threads'); \
                  new Worker('setInterval(() => {}, 100)', { eval: true }).on('online', () => process.kill(process.pid, 'SIGKILL'));";
    let output = Command::new(env!("CARGO_BIN_EXE_vela")).args(["-e", source]).env("TMPDIR", &dir).output().unwrap();
    assert_eq!(output.status.code(), None, "{output:?}");
    let left = || std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name()).collect::<Vec<_>>();
    // The worker hears of it a moment later.
    let started = std::time::Instant::now();
    while !left().is_empty() && started.elapsed().as_secs() < 10 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(left().is_empty(), "{:?}", left());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Keys in messages to and from a worker and in its `workerData`, and what cannot be sent.
/// The expected output is Node's.
#[test]
fn keys_reach_a_worker() {
    fixture_agrees("worker_keys", include_str!("fixtures/worker_keys.txt"));
}

/// `v8.GCProfiler`: its shape, two at a time, and beside an observer. The expected output is Node's.
#[test]
fn gc_profiler_tells_of_collections() {
    fixture_agrees("gc_profiler", include_str!("fixtures/gc_profiler.txt"));
}

/// Functions first called in each way there is, which is when a module's are compiled: by a
/// call, a built-in, a class, a generator, a promise and a timer; and the places in their
/// errors. The expected output is Node's.
#[test]
fn functions_are_compiled_when_they_are_first_called() {
    file_agrees("first_calls.mjs", include_str!("fixtures/first_calls.txt"));
}

/// The validators most calls go through: the errors of a wrong value and the frames shown.
/// The expected output is Node's.
#[test]
fn common_validators_throw_nodes_errors() {
    fixture_agrees("validators_common", include_str!("fixtures/validators_common.txt"));
}

/// Objects that outgrow the room they were made with, at store sites that remember the growth.
/// The expected output is Node's.
#[test]
fn objects_outgrow_their_room() {
    fixture_agrees("object_growth", include_str!("fixtures/object_growth.txt"));
}

/// A class's fields are defined, whatever is there or inherited, and what stops that is told at
/// the field's value. The expected output is Node's.
#[test]
fn class_fields_are_defined() {
    fixture_agrees("class_fields", include_str!("fixtures/class_fields.txt"));
}

/// The rules for what a proxy's traps say of a property. The expected output is Node's.
#[test]
fn proxies_descriptors_are_checked() {
    fixture_agrees("proxy_descriptors", include_str!("fixtures/proxy_descriptors.txt"));
}

/// Stores of one constructor for several classes, some with a setter or a read-only property up
/// the chain. The expected output is Node's.
#[test]
fn stores_of_a_shared_constructor_ask_each_class() {
    fixture_agrees("shared_stores", include_str!("fixtures/shared_stores.txt"));
}

/// What a TLS socket sends of strings in every encoding, alone and corked. The expected output is
/// Node's.
#[test]
fn tls_sends_strings_in_their_encoding() {
    fixture_agrees("tls_writes", include_str!("fixtures/tls_writes.txt"));
}

/// `module.registerHooks`: the order of its calls and their contexts, modules of its own, chains
/// and `deregister`, wrong results, and `require`. The expected output is Node's.
#[test]
fn registered_hooks_load_modules_as_in_node() {
    for (file, expected) in [
        ("order.cjs", include_str!("fixtures/module_hooks/order_cjs.txt")),
        ("virtual.mjs", include_str!("fixtures/module_hooks/virtual_mjs.txt")),
        ("chain.cjs", include_str!("fixtures/module_hooks/chain_cjs.txt")),
        ("invalid.cjs", include_str!("fixtures/module_hooks/invalid_cjs.txt")),
        ("invalid.mjs", include_str!("fixtures/module_hooks/invalid_mjs.txt")),
        ("mocks.cjs", include_str!("fixtures/module_hooks/mocks_cjs.txt")),
    ] {
        assert_eq!(module_hooks(&[file]), expected, "{file}");
    }
}

/// The main file is loaded after `--require` and `--import`, through the hooks they registered.
/// The expected output is Node's.
#[test]
fn the_main_file_is_loaded_after_preloads() {
    let mut got = String::new();
    for main in ["entry.mjs", "entry.cjs", "main.mjs", "main_esm.js", "main_ts.cts"] {
        for (flag, name) in [("--import", "preload.mjs"), ("--require", "preload.cjs"), ("--import", "no_hooks.mjs"), ("--require", "no_hooks.cjs")] {
            let preload = format!("./{name}");
            got += &format!("== {flag} {preload} {main}\n{}", module_hooks(&[flag, &preload, main]));
        }
    }
    assert_eq!(got, include_str!("fixtures/module_hooks/preloads.txt"));
}

/// `require` of TypeScript with a computed name. The expected output is Node's.
#[test]
fn require_loads_typescript_as_it_runs() {
    assert_eq!(module_hooks(&["require_ts.cjs"]), include_str!("fixtures/module_hooks/require_ts_cjs.txt"));
}

/// The compile cache never gives a file what a hook made of it, nor a hook the file.
#[test]
fn hooked_sources_are_not_cached_as_the_file() {
    let cache = tempfile::tempdir().unwrap();
    let run = |preload: &str| {
        let output = vela()
            .current_dir("tests/fixtures/module_hooks")
            .env("NODE_COMPILE_CACHE", cache.path())
            .args(["--no-warnings", "--require", preload, "entry.cjs"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().lines().find(|line| line.starts_with("hello")).map(str::to_owned)
    };
    for _ in 0..2 {
        assert_eq!(run("./no_hooks.cjs").as_deref(), Some("hello WORLD WORLD true false"));
        assert_eq!(run("./preload.cjs").as_deref(), Some("hello hooks hooks true false"));
    }
}

/// A main file loaded after a preload that does not find an import, reported with its line.
#[test]
fn a_missing_import_after_a_preload_shows_its_line() {
    for flags in [["--import", "./no_hooks.mjs"], ["--require", "./no_hooks.cjs"]] {
        let output = vela().current_dir("tests/fixtures/module_hooks").args(flags).arg("imports_gone.mjs").output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let report = String::from_utf8_lossy(&output.stderr);
        assert!(report.contains(" --> imports_gone.mjs:1:1") && report.contains("1 | import './gone.mjs';"), "{report}");
    }
}

/// `require` of ES modules: what it finds and refuses, that one which threw throws the same
/// again, the cycles Node refuses, and `--no-require-module` with its older name. The expected
/// output is Node's.
#[test]
fn require_of_es_modules_is_nodes() {
    let run = |args: &[&str]| {
        let output = vela().current_dir("tests/fixtures/require_esm").arg("--no-warnings").args(args).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(run(&["main.cjs"]), include_str!("fixtures/require_esm/main.txt"));
    assert_eq!(run(&["--experimental-require-module", "main.cjs"]), include_str!("fixtures/require_esm/main.txt"));
    for flag in ["--no-require-module", "--no-experimental-require-module"] {
        assert_eq!(run(&[flag, "refused.cjs"]), include_str!("fixtures/require_esm/refused.txt"), "{flag}");
    }
    assert_eq!(run(&["cycle/run.cjs"]), include_str!("fixtures/require_esm/cycle.txt"));
}

/// Targets of `exports` and `imports`, `data:` URLs, import attributes and files that come late or
/// go. The expected output is Node's.
#[test]
fn modules_are_found_as_in_node() {
    let output = vela().current_dir("tests/fixtures/module_resolution").args(["--no-warnings", "main.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/module_resolution/main.txt"), "{output:?}");
    let output = vela().arg("tests/fixtures/module_resolution/then.mjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "1 1 0\n", "{output:?}");
}

/// Why an ES module that uses `require`, `module` and the like failed, that `require` of one that
/// awaits is refused wherever it is found, and the origin an uncaught error of the main module has.
/// The expected output is Node's.
#[test]
fn modules_written_as_commonjs_say_so() {
    let output = vela().arg("tests/fixtures/written_as_commonjs/run.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/written_as_commonjs.txt"), "{output:?}");
}

/// `--experimental-print-required-tla` and `--trace-require-module`. The expected output is Node's.
#[test]
fn the_flags_that_trace_required_modules() {
    let run = |args: &[&str]| vela().current_dir("tests/fixtures/required_awaits").args(args).output().unwrap();
    let shown = |args: &[&str]| String::from_utf8(run(args).stdout).unwrap();
    assert_eq!(shown(&["--experimental-print-required-tla", "main.cjs"]), include_str!("fixtures/required_awaits/shown.txt"));
    assert_eq!(shown(&["main.cjs"]), include_str!("fixtures/required_awaits/hidden.txt"));
    assert_eq!(shown(&["--trace-require-module=all", "warned.cjs"]), include_str!("fixtures/required_awaits/all.txt"));
    assert_eq!(shown(&["--trace-require-module=no-node-modules", "warned.cjs"]), include_str!("fixtures/required_awaits/own.txt"));
    assert_eq!(shown(&["--trace-require-module=all", "warned_late.cjs"]), include_str!("fixtures/required_awaits/late.txt"));
    assert_eq!(shown(&["warned.cjs"]), "");
    for flag in ["--trace-require-module=1", "--trace-require-module="] {
        assert_eq!(run(&[flag, "warned.cjs"]).status.code(), Some(9), "{flag}");
    }
    let output = run(&["--errors=node", "--experimental-print-required-tla", "fails.cjs"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("c.mjs:1\n\n") && stderr.contains("await q;\n         ^\n\n"), "{stderr}");
}

/// An entry that failed is not one still waiting: what a listener handled ends with 0. The
/// expected output is Node's.
#[test]
fn a_handled_failure_of_the_main_file_is_no_unsettled_await() {
    let output = vela().arg("tests/fixtures/handled_entry.mjs").output().unwrap();
    assert_eq!((String::from_utf8_lossy(&output.stdout).as_ref(), output.status.code()), ("handled x\nexit 0\n", Some(0)));
    assert!(output.stderr.is_empty(), "{output:?}");
    let output = vela().arg("tests/fixtures/unsettled_after_throw.mjs").output().unwrap();
    assert_eq!((String::from_utf8_lossy(&output.stdout).as_ref(), output.status.code()), ("handled tick\nexit 13\n", Some(13)));
    assert_eq!(module_hooks(&["--require", "./handles.cjs", "throws.mjs"]), "boom undefined\n");
    assert_eq!(module_hooks(&["--require", "./handles.cjs", "imports_gone.mjs"]), "Cannot find module ERR_MODULE_NOT_FOUND\n");
}

/// `import * as` and `import()` of a built-in module have no `'module.exports'`, and `require`
/// gives the default export. The expected output is Node's.
#[test]
fn builtin_namespaces_are_nodes() {
    file_agrees("builtin_namespaces.mjs", include_str!("fixtures/builtin_namespaces.txt"));
}

fn module_hooks(args: &[&str]) -> String {
    let output = vela().current_dir("tests/fixtures/module_hooks").arg("--no-warnings").args(args).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The events of sockets are among those `performance.nodeTiming.uvMetricsInfo` counts. The
/// expected output is Node's.
#[test]
fn the_loop_counts_the_events_of_sockets() {
    fixture_agrees("loop_events", include_str!("fixtures/loop_events.txt"));
}

/// A port sent to a worker, or on to another, takes what waits on it along, closes with the worker
/// and is read while blocked. The expected output is Node's.
#[test]
fn message_ports_cross_to_workers() {
    file_agrees("port_to_worker.mjs", include_str!("fixtures/port_to_worker.txt"));
    file_agrees("port_between_workers.mjs", include_str!("fixtures/port_between_workers.txt"));
    file_agrees("port_transfer_list.mjs", include_str!("fixtures/port_transfer_list.txt"));
    // Larger than a socket holds, while who sent it, or who gets it, blocks.
    file_agrees("port_large_messages.mjs", include_str!("fixtures/port_large_messages.txt"));
}

/// What `--permission` refuses, in each form of a call, and what its channels tell of it. The
/// expected output is Node's.
#[test]
fn the_permission_model_refuses_what_nodes_does() {
    let output = vela().args(["--permission", "--no-warnings", "tests/fixtures/permission_denied.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/permission_denied.txt"), "{output:?}");
}

/// What `require`, `import` and tracing say of a file `--permission` refuses. The expected output is
/// Node's.
#[test]
fn a_refused_module_says_which_permission_it_needs() {
    fixture_agrees("permission_loads", include_str!("fixtures/permission_loads.txt"));
}

/// What the flags of the permission model grant, and what children and workers get of them. The
/// expected output is Node's.
#[test]
fn the_flags_of_the_permission_model_grant_what_nodes_do() {
    fixture_agrees("permission_flags", include_str!("fixtures/permission_flags.txt"));
}

/// `object[symbol]` and `object.name` where the symbol or the object is a module's own name.
/// The expected output is Node's.
#[test]
fn module_names_are_read_with_the_access_after_them() {
    fixture_agrees("module_symbols", include_str!("fixtures/module_symbols.txt"));
}

/// The hooks `module.register` runs on a thread of their own: what they are given and answer for
/// `import` and `require`, alone, with those of `registerHooks`, from preloads and in workers. The
/// expected output is Node's.
#[test]
fn registered_hooks_answer_as_in_node() {
    let cases: &[(&str, &[&str])] = &[
        (include_str!("fixtures/module_register/answers.txt"), &["answers.mjs"]),
        (include_str!("fixtures/module_register/chain.txt"), &["chain.mjs"]),
        (include_str!("fixtures/module_register/with_sync.txt"), &["with_sync.mjs"]),
        (include_str!("fixtures/module_register/in_worker.txt"), &["in_worker.mjs"]),
        (include_str!("fixtures/module_register/formats.txt"), &["formats.mjs"]),
        (include_str!("fixtures/module_register/refused.txt"), &["refused.mjs"]),
        (include_str!("fixtures/module_register/mapped.txt"), &["mapped.mjs"]),
        (include_str!("fixtures/module_register/pid.txt"), &["pid.mjs"]),
        (include_str!("fixtures/module_register/unsettled.txt"), &["unsettled.mjs"]),
        (include_str!("fixtures/module_register/import_esm.txt"), &["--import", "./regpre.mjs", "preloaded.mjs"]),
        (include_str!("fixtures/module_register/import_cjs.txt"), &["--import", "./regpre.mjs", "preloaded.cjs"]),
        (include_str!("fixtures/module_register/require_esm.txt"), &["--require", "./preload.cjs", "preloaded.mjs"]),
        (include_str!("fixtures/module_register/require_cjs.txt"), &["--require", "./preload.cjs", "preloaded.cjs"]),
        (include_str!("fixtures/module_register/permitted.txt"), &["--permission", "--allow-fs-read=*", "--allow-worker", "in_worker.mjs"]),
        (include_str!("fixtures/module_register/port_permission.txt"), &["--permission", "--allow-fs-read=*", "--allow-worker", "port_permission.mjs"]),
        (include_str!("fixtures/module_register/loader_esm.txt"), &["--loader", "./second.mjs", "preloaded.mjs"]),
        (include_str!("fixtures/module_register/loader_cjs.txt"), &["--experimental-loader=./second.mjs", "preloaded.cjs"]),
        (include_str!("fixtures/module_register/loader_import.txt"), &["--loader", "./second.mjs", "--import", "./b.mjs", "preloaded.mjs"]),
        (include_str!("fixtures/module_register/loader_worker.txt"), &["--loader", "./second.mjs", "pid.mjs"]),
        (include_str!("fixtures/module_register/loader_exits.txt"), &["--loader", "./exits.mjs", "preloaded.mjs"]),
        (include_str!("fixtures/module_register/loader_throws.txt"), &["--loader", "./throws.mjs", "preloaded.mjs"]),
        (include_str!("fixtures/module_register/folder.txt"), &["folder.mjs"]),
        (include_str!("fixtures/module_register/special.txt"), &["special.mjs"]),
        (include_str!("fixtures/module_register/loader_absent.txt"), &["--loader", "./virtual.mjs", "./absent"]),
        (include_str!("fixtures/module_register/eval_hooked.txt"), &["--import", "data:text/javascript,import { registerHooks } from 'node:module'; registerHooks({ resolve(s, c, n) { console.log('asked for', s); return n(s, c); } });", "--input-type=module", "--eval", r#"import { b } from "./b.mjs"; console.log("evaluated", b);"#]),
        (include_str!("fixtures/module_register/eval_loader.txt"), &["--loader", "./second.mjs", "--input-type=module", "--eval", r#"import * as b from "./b.mjs"; console.log(Object.keys(b)); await import("./b.mjs");"#]),
        (include_str!("fixtures/module_register/eval_parent.txt"), &["--import", "data:text/javascript,import { registerHooks } from 'node:module'; registerHooks({ resolve(s, c, n) { console.log(s, 'for', c.parentURL?.split('/').pop()); return n(s, c); } });", "--input-type=module", "--eval", r#"import "./b.mjs"; await import("./b.mjs?2"); console.log(import.meta.url.split('/').pop());"#]),
        (include_str!("fixtures/module_register/eval_exits.txt"), &["--loader", "./exits.mjs", "--input-type=module", "--eval", r#"import "data:exit"; console.log("never");"#]),
        (include_str!("fixtures/module_register/eval_unparsed.txt"), &["--import", "./b.mjs", "--input-type=module", "--eval", "let a = ;"]),
        (include_str!("fixtures/module_register/eval_plain.txt"), &["--require", "./plain.cjs", "--input-type=module", "--eval", r#"import "./b.mjs"; console.log(import.meta.main, import.meta.dirname === process.cwd(), typeof require);"#]),
    ];
    for (expected, args) in cases {
        let output = vela().current_dir("tests/fixtures/module_register").arg("--no-warnings").args(*args).output().unwrap();
        let got = format!("{}exit {}\n", String::from_utf8_lossy(&output.stdout), output.status.code().unwrap());
        assert_eq!(got, *expected, "{args:?}: {output:?}");
    }
}

/// `module.register` starts a worker: `--permission` refuses it without `--allow-worker`.
#[test]
fn registering_hooks_needs_the_permission_for_workers() {
    let args = ["--errors=node", "--no-warnings", "--permission", "--allow-fs-read=*", "chain.mjs"];
    let output = vela().current_dir("tests/fixtures/module_register").args(args).output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(stderr.contains("Use --allow-worker") && stderr.contains("permission: 'WorkerThreads'"), "{stderr}");
}

/// The report of an uncaught error shows no generated code for a place a source map names.
#[test]
fn a_mapped_place_is_not_shown_in_the_generated_code() {
    let output = vela().current_dir("tests/fixtures/module_register").args(["--enable-source-maps", "map.cjs"]).output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("map.ts:2:9") && !stderr.contains(" --> "), "{stderr}");
}

/// `Object.assign` and object spread of ordinary and exotic sources and targets. The
/// expected output is Node's.
#[test]
fn object_assign_copies_as_in_node() {
    fixture_agrees("object_assign", include_str!("fixtures/object_assign.txt"));
}

/// A direct `eval` sees what the code around it does, and declares its `var`s there. The expected
/// output is Node's.
#[test]
fn a_direct_eval_sees_its_callers_scope() {
    fixture_agrees("direct_eval", include_str!("fixtures/direct_eval.txt"));
    fixture_agrees("direct_eval_declares", include_str!("fixtures/direct_eval_declares.txt"));
    fixture_agrees("direct_eval_scripts", include_str!("fixtures/direct_eval_scripts.txt"));
    fixture_agrees("direct_eval_again", include_str!("fixtures/direct_eval_again.txt"));
    file_agrees("direct_eval.mjs", include_str!("fixtures/direct_eval_module.txt"));
}

/// The frames of eval code say where it was called, or its `sourceURL`. The expected output is Node's.
#[test]
fn errors_of_eval_code_say_where_it_is() {
    fixture_agrees("direct_eval_stacks", include_str!("fixtures/direct_eval_stacks.txt"));
    fixture_agrees("eval_frames", include_str!("fixtures/eval_frames.txt"));
}

/// Indirect eval code is global code with bindings of its own. The expected output is Node's.
#[test]
fn an_indirect_eval_is_global_code() {
    fixture_agrees("eval_values", include_str!("fixtures/eval_values.txt"));
}

/// The frames under ticks, microtasks and generators. The expected output is Node's.
#[test]
fn frames_under_jobs_are_nodes() {
    fixture_agrees("job_frames", include_str!("fixtures/job_frames.txt"));
}

/// What a `delete` that fails says, and where. The expected output is Node's.
#[test]
fn failed_deletes_are_nodes() {
    fixture_agrees("delete_failures", include_str!("fixtures/delete_failures.txt"));
}

/// The frames of generators' `next`, `throw` and `return`. The expected output is Node's.
#[test]
fn generators_are_named_as_in_node() {
    fixture_agrees("generator_names", include_str!("fixtures/generator_names.txt"));
}

/// `push` and `pop` of arrays that refuse. The expected output is Node's.
#[test]
fn refused_pushes_and_pops_are_nodes() {
    fixture_agrees("push_refused", include_str!("fixtures/push_refused.txt"));
}

/// Calls of methods whose names are reserved words. The expected output is Node's.
#[test]
fn method_calls_are_where_node_says() {
    fixture_agrees("method_places", include_str!("fixtures/method_places.txt"));
}

/// Arrays with few elements for their length, up to 2^32 - 1. The expected output is Node's.
#[test]
fn sparse_arrays_are_nodes() {
    fixture_agrees("array_sparse", include_str!("fixtures/array_sparse.txt"));
}

/// Which elements the array methods see where there are holes. The expected output is Node's.
#[test]
fn array_methods_skip_holes_as_nodes_do() {
    fixture_agrees("array_holes", include_str!("fixtures/array_holes.txt"));
}

/// A name a function's body declares is another than the one its parameters read. The expected
/// output is Node's.
#[test]
fn parameters_have_a_scope_of_their_own() {
    fixture_agrees("parameter_scopes", include_str!("fixtures/parameter_scopes.txt"));
}

/// What runs, by its id, trigger and resource: scopes of callbacks and of `AsyncResource`,
/// one in the other, and after an error nobody caught. The expected output is Node's.
#[test]
fn async_scopes_nest_and_end_as_in_node() {
    fixture_agrees("async_scopes", include_str!("fixtures/async_scopes.txt"));
}

/// Other threads read the certificates once `node:tls` is loaded: which ones, as Node says with
/// `NODE_DEBUG_NATIVE=crypto`; one the program itself may not read; and a file that is not there.
#[test]
fn certificates_are_loaded_by_other_threads() {
    let cert = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/module_symbols.cjs");
    let run = |args: &[&str], extra: &str, code: &str| {
        let output = vela().args(args).args(["-e", code]).env("NODE_EXTRA_CA_CERTS", extra).env("NODE_DEBUG_NATIVE", "http2, crypto").output().unwrap();
        assert!(output.status.success());
        let mut lines: Vec<String> = String::from_utf8(output.stderr).unwrap().lines().map(str::to_owned).collect();
        lines.sort();
        (String::from_utf8(output.stdout).unwrap(), lines)
    };
    let started = |what: &str| format!("Started loading {what} root certificates off-thread");
    let ask = "const tls = require('tls'); for (const type of ['bundled', 'extra', 'system']) tls.getCACertificates(type); console.log(tls.getCACertificates('extra').length)";
    assert_eq!(run(&[], cert, ask), ("0\n".into(), vec![started("bundled"), started("extra")]));
    assert_eq!(run(&["--use-system-ca"], cert, ask), ("0\n".into(), vec![started("bundled"), started("extra"), started("system")]));
    assert_eq!(run(&["--use-openssl-ca"], cert, ask), ("0\n".into(), vec![]));
    assert_eq!(run(&["--permission"], cert, ask), ("0\n".into(), vec![started("bundled"), started("extra")]));
    let missing = "Warning: Ignoring extra certs from `/no/such`, load failed: error:80000002:system library::No such file or directory";
    assert_eq!(run(&[], "/no/such", ask), ("0\n".into(), vec![started("bundled"), started("extra"), missing.into()]));
}

/// `Error.prepareStackTrace` is a function before the program sets one. The expected output is
/// Node's.
#[test]
fn error_prepare_stack_trace_has_a_default() {
    file_agrees("prepare_stack_trace_default.mjs", include_str!("fixtures/prepare_stack_trace_default.txt"));
}

/// What a worker writes to descriptor 1 is there at once, as is what a program it starts writes,
/// while its parent waits. The expected output is Node's.
#[test]
fn a_worker_has_the_programs_stdout() {
    file_agrees("worker_descriptor_1.mjs", include_str!("fixtures/worker_descriptor_1.txt"));
}

/// `process.moduleLoadList` names a built-in module once it ran. The expected output is Node's.
#[test]
fn module_load_list_names_what_ran() {
    file_agrees("module_load_list.cjs", include_str!("fixtures/module_load_list.txt"));
}

/// `require.resolve` takes only a list as `paths`; the format of an empty file. The expected output
/// is Node's.
#[test]
fn require_paths_are_a_list() {
    file_agrees("require_paths.cjs", include_str!("fixtures/require_paths.txt"));
}

/// The warning of `--experimental-loader`, with what to write instead.
#[test]
fn the_loader_flag_says_what_replaces_it() {
    let output = vela().current_dir("tests/fixtures/module_register").args(["--loader", "./second.mjs", "preloaded.mjs"]).output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(r#"register("./second.mjs", pathToFileURL("./"));'"#), "{stderr}");
}

/// What a listener of 'exit' throws is an uncaught error like others. The expected output is Node's.
#[test]
fn a_listener_of_exit_may_throw() {
    fixture_agrees("exit_listener_throws", include_str!("fixtures/exit_listener_throws.txt"));
}

/// Diagnostic reports: what is in one, the switches and names of `process.report` and of the
/// command line, the files, and what stderr says. The expected output is Node's.
#[test]
fn diagnostic_reports_are_laid_out_as_nodes() {
    fixture_agrees("process_report", include_str!("fixtures/process_report.txt"));
}

/// What modules that cannot be linked throw, caught and uncaught: a name another module does not
/// export, a file or package that is not there, and code that does not parse, with their places.
/// The expected output is Node's.
#[test]
fn modules_that_cannot_be_linked_throw_what_nodes_do() {
    file_agrees("link_errors/main.mjs", include_str!("fixtures/link_errors.txt"));
}

/// Heap snapshots: the format, what the program's objects look like in one, the errors, the
/// permission, and the flags that write one on a signal or when the heap is full. The expected
/// output is Node's.
#[test]
fn heap_snapshots_are_in_v8s_format() {
    fixture_agrees("heap_snapshot", include_str!("fixtures/heap_snapshot.txt"));
}

/// What the parent of a worker hears when the worker's program does not compile. The expected
/// output is Node's.
#[test]
fn a_worker_that_does_not_compile_tells_its_parent() {
    fixture_agrees("worker_uncompiled", include_str!("fixtures/worker_uncompiled.txt"));
}

/// `.wasm` files as ES modules: instances, live globals, source phase imports, and what is
/// refused. The expected output is Node's.
#[test]
fn wasm_files_are_modules() {
    file_agrees("wasm_modules/main.mjs", include_str!("fixtures/wasm_modules.txt"));
}

/// `import.meta.resolve`, with and without the flag for its second argument. The expected output
/// is Node's.
#[test]
fn import_meta_resolve_is_nodes() {
    file_agrees("import_meta_resolve.mjs", include_str!("fixtures/import_meta_resolve.txt"));
}

/// `module.findPackageJSON` and `module.runMain`. The expected output is Node's.
#[test]
fn packages_are_found_and_main_can_be_replaced() {
    fixture_agrees("find_package_json", include_str!("fixtures/find_package_json.txt"));
}

/// `module.syncBuiltinESMExports`. The expected output is Node's.
#[test]
fn imports_of_built_ins_are_synced() {
    file_agrees("sync_builtins/main.mjs", include_str!("fixtures/sync_builtins.txt"));
}

/// `module.stripTypeScriptTypes`. The expected output is Node's.
#[test]
fn types_are_stripped() {
    file_agrees("strip_types.cjs", include_str!("fixtures/strip_types.txt"));
}

/// `--entry-url`: the program is a URL. The expected output is Node's.
#[test]
fn the_program_may_be_a_url() {
    let run = |url: &str| {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/entry_url");
        let output = vela().current_dir(dir).args(["--no-warnings", "--entry-url", url, "x"]).output().unwrap();
        (String::from_utf8(output.stdout).unwrap(), output.status.code())
    };
    let worker = "worker true 1\n";
    assert_eq!(run("entry.mjs?a=b#c"), (format!("/entry.mjs?a=b#c true false [ 'entry.mjs?a=b#c', 'x' ]\n{worker}"), Some(0)));
    assert_eq!(run("./entr%79.mjs"), (format!("/entry.mjs true false [ './entr%79.mjs', 'x' ]\n{worker}"), Some(0)));
    assert_eq!(run("required.cjs"), ("main [ 'required.cjs', 'x' ]\n".into(), Some(0)));
    assert_eq!(run("data:text/javascript,console.log(import.meta.main)"), ("true\n".into(), Some(0)));
    assert_eq!(run("none%20.mjs"), (String::new(), Some(1)));
}

/// `mock.module` of node:test. The expected output is Node's.
#[test]
fn modules_are_mocked() {
    let run = |options: &[&str]| {
        let output = vela().args(options).arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mock_module/main.mjs")).output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(run(&["--no-warnings", "--experimental-test-module-mocks"]), include_str!("fixtures/mock_module.txt"));
    assert_eq!(run(&[]), "no mock.module\n");
}

/// `Module.runMain`: a main file that runs, or that a preload imported, is not loaded again.
/// The expected output is Node's.
#[test]
fn the_main_file_is_loaded_once() {
    let mut shown = String::new();
    for args in [
        &["again.mjs"][..],
        &["again.cjs"],
        &["other.cjs"],
        &["-r", "./hooks.cjs", "again.mjs"],
        &["-r", "./hooks.cjs", "--import", "./dep.mjs", "dep.mjs"],
        &["-r", "./hooks.cjs", "--import", "./plain.cjs", "plain.cjs"],
        &["--import", "./dep.mjs", "dep.mjs"],
    ] {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/run_main");
        let output = vela().current_dir(dir).arg("--no-warnings").args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
        shown.push_str(&format!("$ {}\n{}", args.join(" "), String::from_utf8_lossy(&output.stdout)));
    }
    assert_eq!(shown, include_str!("fixtures/run_main.txt"));
}

/// `import text from "./a.txt" with { type: "text" }`, with and without hooks. The expected output is
/// Node's.
#[test]
fn text_is_imported_as_in_node() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/import_text");
    let mut shown = String::new();
    for args in [
        &["--experimental-import-text", "main.mjs"][..],
        &["--experimental-import-text", "hooks.mjs"],
        &["--experimental-import-text", "register.mjs"],
        &["hooks.mjs"],
        &["register.mjs"],
    ] {
        let output = vela().current_dir(dir).arg("--no-warnings").args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
        shown.push_str(&format!("$ {}\n{}", args.join(" "), String::from_utf8_lossy(&output.stdout)));
    }
    assert_eq!(shown, include_str!("fixtures/import_text.txt"));
}

/// `import defer * as x from "./x.mjs"`, with and without hooks. The expected output is Node's, but for
/// `import.defer()`, at which Node 26 crashes.
#[test]
fn modules_are_deferred_as_in_node() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/import_defer");
    let run = |args: &[&str]| {
        let output = vela().current_dir(dir).arg("--no-warnings").args(args).output().unwrap();
        (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap(), output.status.code())
    };
    let mut shown = String::new();
    for file in ["namespace.mjs", "triggers.mjs", "order.mjs", "late.mjs", "require.cjs", "hooks.mjs", "register.mjs"] {
        let (stdout, stderr, code) = run(&["--js-defer-import-eval", file]);
        assert_eq!(code, Some(0), "{file}: {stderr}");
        shown.push_str(&format!("$ {file}\n{stdout}"));
    }
    assert_eq!(shown, include_str!("fixtures/import_defer.txt"));

    let (stdout, stderr, _) = run(&["--js-defer-import-eval", "dynamic.mjs"]);
    assert_eq!(stdout, include_str!("fixtures/import_defer_dynamic.txt"), "{stderr}");
    // What cannot be linked is an error before anything runs.
    let (stdout, stderr, code) = run(&["--js-defer-import-eval", "unlinked.mjs"]);
    assert!(stderr.contains("export named 'nope'") && stdout.is_empty() && code == Some(1), "{stderr}");
    for (file, said) in [("order.mjs", "Unexpected token '*'"), ("dynamic.mjs", "Unexpected identifier 'defer'")] {
        let (stdout, stderr, code) = run(&[file]);
        assert!(stderr.contains(said) && stdout.is_empty() && code == Some(1), "{stderr}");
    }
}

/// `node:bench` and `--bench`. The expected output is Node's.
#[test]
fn benchmarks_run_as_in_node() {
    let run = |options: &[&str]| {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/bench");
        let output = vela().current_dir(dir).arg("--no-warnings").args(options).output().unwrap();
        (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap(), output.status.code())
    };
    let shown = |options: &[&str]| {
        let (stdout, _, code) = run(options);
        (stdout, code)
    };
    assert_eq!(shown(&["--experimental-bench", "--bench", "one.cjs"]), (include_str!("fixtures/bench_spec.txt").into(), Some(1)));
    let together = ["--experimental-bench", "--bench", "--bench-isolation=none", "--bench-samples=1", "--bench-name-pattern=module|plain", "one.cjs", "two.mjs"];
    assert_eq!(shown(&together), (include_str!("fixtures/bench_none.txt").into(), Some(0)));
    assert_eq!(shown(&["--experimental-bench", "run.cjs"]), (include_str!("fixtures/bench_run.txt").into(), Some(0)));

    let refused = |options: &[&str], message: &str| {
        let (_, stderr, code) = run(options);
        assert!(stderr.ends_with(&format!(": {message}\n")), "{options:?}: {stderr}");
        assert_eq!(code, Some(9), "{options:?}");
    };
    refused(&["--bench", "one.cjs"], "--experimental-bench is required to use --bench or related options");
    refused(&["--bench-samples=1", "one.cjs"], "--experimental-bench is required to use --bench or related options");
    refused(&["--experimental-bench", "--bench", "--bench-samples=0", "one.cjs"], "--bench-samples must be greater than 0");
    refused(&["--experimental-bench", "--bench", "--test", "one.cjs"], "either --bench or --test can be used, not both");
    refused(&["--experimental-bench", "--bench", "--watch", "one.cjs"], "either --bench or --watch can be used, not both");
    let (_, stderr, code) = run(&["two.mjs"]);
    assert!(stderr.contains("No such built-in module: node:bench") && code == Some(1), "{stderr}");
}

/// The expected output is Node's.
#[test]
fn internal_modules_have_a_default_export() {
    let run = |options: &[&str]| {
        let output = vela().args(options).arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/internal_default.mjs")).output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(run(&["--expose-internals"]), "/other.mjs module function strip\n");
    assert_eq!(run(&["--expose-internals", "--no-strip-types"]), "/other.mjs module function false\n");
    assert_eq!(run(&[]), "");
}

/// The expected output is Node's.
#[test]
fn package_targets_may_have_a_query() {
    let output = vela().arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/exports_query/main.mjs")).output().unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "\
a.mjs?k=v a.mjs#Key a.mjs?k=v#h a.mjs own.mjs?x=1#y false
a a.mjs?k=v true
b a.mjs#Key true
c a.mjs?k=v#h true
plain a.mjs true
a.mjs?k=v#h own.mjs?x=1#y
c.cjs c.cjs
ERR_MODULE_NOT_FOUND gone.mjs?k=v
");
}

/// The expected output is Node's.
#[test]
fn modules_are_linked_by_hand() {
    let output = vela()
        .args(["--no-warnings", "--experimental-vm-modules", "--js-source-phase-imports"])
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/vm_modules.cjs"))
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), include_str!("fixtures/vm_modules.txt"));
    let without = vela().args(["-p", "typeof require('vm').SourceTextModule"]).output().unwrap();
    assert_eq!(String::from_utf8(without.stdout).unwrap(), "undefined\n");
}

/// The expected output is Node's.
#[test]
fn a_built_in_is_required_and_imported() {
    let output = vela().arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/required_and_imported.cjs")).output().unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "true function true function\n");
}

/// The browsers' `Worker`. The expected output is Node's.
#[test]
fn web_workers_run_scripts() {
    let output = vela()
        .args(["--no-warnings", "--experimental-web-worker"])
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/web_worker/main.cjs"))
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), include_str!("fixtures/web_worker.txt"));
    let without = vela().args(["-p", "typeof Worker"]).output().unwrap();
    assert_eq!(String::from_utf8(without.stdout).unwrap(), "undefined\n");
}

/// The expected output is Node's.
#[test]
fn a_package_map_says_where_packages_are() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/package_map");
    let run = |args: &[&str]| vela().current_dir(folder).args(args).output().unwrap();
    let mut shown = run(&["--no-warnings", "--experimental-package-map", "map.json", "app/index.mjs"]).stdout;
    for map in ["absent", "empty", "host", "json", "missing", "none", "null", "number", "scheme", "twice", "url"] {
        shown.extend(run(&["--no-warnings", "--experimental-package-map", &format!("bad/{map}.json"), "broken.cjs", map]).stdout);
    }
    assert_eq!(String::from_utf8(shown).unwrap(), include_str!("fixtures/package_map.txt"));
    for args in [["-e", "require('./one/index.cjs')"], ["--input-type=module", "-eimport './one/index.mjs'"]] {
        let output = run(&[&["--experimental-package-map=map.json"], &args[..]].concat());
        assert_eq!(String::from_utf8(output.stderr).unwrap().matches("ExperimentalWarning: Package maps").count(), 1, "{args:?}");
    }
}

/// The expected output is Node's.
#[test]
fn a_created_require_finds_what_require_does() {
    let output = vela().arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/created_require/main.mjs")).output().unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), include_str!("fixtures/created_require.txt"));
}

/// The expected output is Node's.
#[test]
fn the_resolver_warns_and_hints_as_node_does() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/resolver_warnings");
    let run = |args: &[&str]| vela().current_dir(folder).args(args).output().unwrap();
    let mut shown = String::new();
    for line in String::from_utf8(run(&["run.mjs"]).stderr).unwrap().lines() {
        let line = line.strip_prefix("(node:").and_then(|line| line.split_once(')')).map_or(line.into(), |(_, line)| format!("(node){line}"));
        shown += &format!("{}\n", line.replace("`vela --", "`node --"));
    }
    for file in ["run.mjs", "hint.mjs"] {
        shown += &String::from_utf8(run(&["--no-warnings", file]).stdout).unwrap();
    }
    assert_eq!(shown.replace(&format!("{folder}/"), "/"), include_str!("fixtures/resolver_warnings.txt"));
}

/// The expected output is Node's.
#[test]
fn links_lead_where_they_do_in_node() {
    fixture_agrees("linked_paths", include_str!("fixtures/linked_paths.txt"));
}

/// A request is resolved once for a folder. The expected output is Node's.
#[test]
fn a_request_is_resolved_once() {
    fixture_agrees("requests_again", include_str!("fixtures/requests_again.txt"));
}

#[test]
fn the_library_knows_the_loader_s_options() {
    let options = "for (const name of ['--conditions', '--addons', '--preserve-symlinks']) console.log(require('internal/options').getOptionValue(name))";
    let output = vela().args(["--expose-internals", "--conditions=a", "--no-addons", "--preserve-symlinks", "-e", options]).output().unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "[ 'a' ]\nfalse\ntrue\n");
}

/// The expected output is Node's.
#[test]
fn ports_not_in_a_message_arrive_with_it() {
    let output = vela().arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/worker_unnamed_ports.cjs")).output().unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "[ 2, true ]\nexit 0\n");
}

/// `--process-timeout`. The expected output is Node's.
#[test]
fn a_program_ends_at_its_process_timeout() {
    fixture_agrees("process_timeout", include_str!("fixtures/process_timeout.txt"));
}

/// Reports, heap snapshots and statistics of workers, busy or not. The expected output is Node's.
#[test]
fn workers_answer_while_their_scripts_run() {
    fixture_agrees("worker_asked", include_str!("fixtures/worker_asked.txt"));
}

/// Built-ins that ask for no method a program put in the place of another. The expected output
/// is Node's.
#[test]
fn built_ins_do_not_call_replaced_ones() {
    fixture_agrees("replaced_builtins", include_str!("fixtures/replaced_builtins.txt"));
}

/// `arguments.length` where nothing else of `arguments` is read, and where something is. The
/// expected output is Node's.
#[test]
fn arguments_are_counted() {
    fixture_agrees("arguments_count", include_str!("fixtures/arguments_count.txt"));
}

/// `--allow-natives-syntax`. The expected output is Node's.
#[test]
fn the_engines_functions_are_called() {
    let run = |options: &[&str]| vela().args(options).arg("tests/fixtures/natives_syntax.cjs").output().unwrap();
    let output = run(&["--allow-natives-syntax"]);
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/natives_syntax.txt"), "{output:?}");
    // Nor is code that was kept with the flag used without it.
    let output = run(&[]);
    assert!(output.stdout.is_empty() && String::from_utf8_lossy(&output.stderr).contains("SyntaxError"), "{output:?}");
}

/// `--config-file` and `.env` files with `NODE_OPTIONS`. The expected output is Node's.
#[test]
fn a_configuration_file_has_options() {
    file_agrees("config_file/main.cjs", include_str!("fixtures/config_file.txt"));
}

/// `--random-seed`: V8's numbers. The expected output is Node's.
#[test]
fn a_seed_gives_the_same_numbers() {
    let output = vela().args(["--random-seed=17", "tests/fixtures/random_seed.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), include_str!("fixtures/random_seed.txt"));
}

/// `-p` takes the next argument unless that is an option, and options go on after it, as in Node.
#[test]
fn options_go_on_after_the_code_to_print() {
    let shown = |args: &[&str]| String::from_utf8(vela().args(args).output().unwrap().stdout).unwrap();
    let code = "process.argv.slice(1).join() + '|' + process.title";
    assert_eq!(shown(&["-p", code, "--title", "it", "a", "--", "b"]), "a,--,b|it\n");
    assert_eq!(shown(&["-p", code, "--title=it", "--", "a", "--", "b"]), "a,--,b|it\n");
    assert_eq!(shown(&["-p", "--title=it", "-e", code, "a"]), "a|it\n");
    let output = vela().args(["--env-filex=1", "a.js"]).output().unwrap();
    assert_eq!(output.status.code(), Some(9));
    assert!(String::from_utf8(output.stderr).unwrap().contains(": bad option: --env-filex=1\n"));
}

/// The classes `structuredClone` knows without loading them. The expected output is Node's.
#[test]
fn clones_know_the_library_s_classes() {
    fixture_agrees("clone_classes", include_str!("fixtures/clone_classes.txt"));
}

/// When a typed array asks for its species. The expected output is Node's.
#[test]
fn typed_arrays_ask_for_a_species_as_v8() {
    fixture_agrees("typed_species", include_str!("fixtures/typed_species.txt"));
}

/// Modules that import one another in a chain, longer than the native stack could follow. The
/// expected output is Node's, for a chain of 300: it overflows its own stack at a thousand.
#[test]
fn a_chain_of_imports_may_be_as_long_as_it_likes() {
    for count in ["300", "5000"] {
        let output = vela().args(["tests/fixtures/import_chain.cjs", count]).output().unwrap();
        assert_eq!(String::from_utf8(output.stdout).unwrap(), include_str!("fixtures/import_chain.txt"), "{count}");
    }
}

/// What a trace calls the receiver of a method that `call`, `apply`, `Reflect.apply` or a bound
/// function runs. The expected output is Node's.
#[test]
fn a_borrowed_method_is_its_receiver_s_in_traces() {
    fixture_agrees("borrowed_methods", include_str!("fixtures/borrowed_methods.txt"));
}

/// What a trace calls functions and classes whose `name` is not the one in their code. The expected output is Node's.
#[test]
fn a_function_is_called_by_its_name_now_in_traces() {
    fixture_agrees("given_names", include_str!("fixtures/given_names.txt"));
}

/// Where the read of a method fails that follows a call or a `?.`: at the `.`, not at the name. The expected output is Node's.
#[test]
fn a_method_read_after_a_call_fails_at_the_dot() {
    fixture_agrees("dotted_reads", include_str!("fixtures/dotted_reads.txt"));
}

#[test]
fn predicate_callbacks_stop_at_the_match() {
    fixture_agrees("predicate_callbacks_stop_at_the_match", include_str!("fixtures/predicate_callbacks_stop_at_the_match.txt"));
}

#[test]
fn patterns_bind_from_argument_slots() {
    fixture_agrees("patterns_bind_from_argument_slots", include_str!("fixtures/patterns_bind_from_argument_slots.txt"));
}

#[test]
fn rest_length_observes_the_array_when_needed() {
    fixture_agrees("rest_length_observes_the_array_when_needed", include_str!("fixtures/rest_length_observes_the_array_when_needed.txt"));
}

#[test]
fn async_generator_requests_keep_job_order() {
    fixture_agrees("async_generator_requests_keep_job_order", include_str!("fixtures/async_generator_requests_keep_job_order.txt"));
}

#[test]
fn promise_reactions_keep_their_observable_steps() {
    fixture_agrees("promise_reactions_keep_their_observable_steps", include_str!("fixtures/promise_reactions_keep_their_observable_steps.txt"));
}

#[test]
fn iterator_reads_and_closes_in_order() {
    fixture_agrees("iterator_reads_and_closes_in_order", include_str!("fixtures/iterator_reads_and_closes_in_order.txt"));
}

#[test]
fn template_sites_keep_identity_and_receiver() {
    fixture_agrees("template_sites_keep_identity_and_receiver", include_str!("fixtures/template_sites_keep_identity_and_receiver.txt"));
}

#[test]
fn bound_arguments_follow_the_receiver() {
    fixture_agrees("bound_arguments_follow_the_receiver", include_str!("fixtures/bound_arguments_follow_the_receiver.txt"));
}

#[test]
fn array_pattern_positions() {
    fixture_agrees("array_pattern_positions", include_str!("fixtures/array_pattern_positions.txt"));
}

/// Flags of V8 and Node that change nothing here are taken, as Node takes them.
#[test]
fn flags_about_the_collector_are_taken() {
    let flags = [
        "--no-concurrent-array-buffer-sweeping", "--noconcurrent_recompilation", "--gc-interval=100", "--stress-compaction",
        "--predictable-gc-schedule", "--debug-arraybuffer-allocations", "--enable-sharedarraybuffer-per-context", "--no-maglev",
        "--zero-fill-buffers", "--no-async-context-frame",
    ];
    let output = vela().args(flags).args(["-p", "process.execArgv.slice(0, 10).join(' ')"]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), flags.join(" "));
}

#[test]
fn disable_proto_takes_the_accessor_away() {
    file_agrees("disable_proto.cjs", include_str!("fixtures/disable_proto.txt"));
}

/// What Node warns of around `require`. The expected output is Node's.
#[test]
fn require_warns_as_node_does() {
    file_agrees("require_warnings.cjs", include_str!("fixtures/require_warnings.txt"));
}

/// `require` after a program replaced `Object` and others. The expected output is Node's.
#[test]
fn require_works_after_globals_are_replaced() {
    file_agrees("replaced_object.cjs", include_str!("fixtures/replaced_object.txt"));
}

#[test]
fn utf8_stream_takes_a_write_that_says_nothing() {
    file_agrees("utf8_stream_write.cjs", include_str!("fixtures/utf8_stream_write.txt"));
}

#[test]
fn require_and_workers_are_published_to_channels() {
    file_agrees("module_channels.cjs", include_str!("fixtures/module_channels.txt"));
}

/// What runs after a handled throw of a timer or an immediate. The expected output is Node's.
#[test]
fn a_throw_in_a_callback_is_followed_as_in_node() {
    file_agrees("uncaught_in_callbacks.cjs", include_str!("fixtures/uncaught_in_callbacks.txt"));
}

/// The requests of files under way. The expected output is Node's.
#[test]
fn requests_of_files_are_listed() {
    file_agrees("active_requests.cjs", include_str!("fixtures/active_requests.txt"));
}

/// The `module.import` tracing channel. The expected output is Node's.
#[test]
fn imports_are_published_to_the_channel() {
    file_agrees("module_import_channel.cjs", include_str!("fixtures/module_import_channel.txt"));
}

/// `--frozen-intrinsics`: what is frozen and what may still be overridden. The expected output is Node's.
#[test]
fn frozen_intrinsics_are_frozen_as_in_node() {
    let output = vela().args(["--no-warnings", "--frozen-intrinsics", "tests/fixtures/frozen_intrinsics.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/frozen_intrinsics.txt"), "{output:?}");
}

/// `--trace-exit` says where `process.exit()` was called from.
#[test]
fn trace_exit_shows_where_the_program_left() {
    let output = vela().args(["--trace-exit", "tests/fixtures/trace_exit.cjs"]).output().unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    let mut lines = said.lines();
    assert!(lines.next().is_some_and(|line| line.ends_with("WARNING: Exited the environment with code 0")), "{said}");
    assert!(said.contains("at leave ("), "{said}");
}

/// `--trace-env` names what the program does with `process.env`, in Node's words.
#[test]
fn trace_env_names_each_access() {
    let output = vela().env_clear().args(["--trace-env", "tests/fixtures/trace_env.cjs"]).output().unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    let traced: Vec<&str> = said.lines().filter(|line| line.contains("VELA_") || line.ends_with("variables")).collect();
    assert_eq!(traced, [
        r#"[--trace-env] set "VELA_TRACED""#,
        r#"[--trace-env] get "VELA_TRACED""#,
        r#"[--trace-env] get "VELA_ABSENT""#,
        r#"[--trace-env] query "VELA_TRACED""#,
        r#"[--trace-env] delete "VELA_TRACED""#,
        "[--trace-env] enumerate environment variables",
    ], "{said}");
}

/// A program that replaced `String`, `Object.keys` and the like still has `require`,
/// `process.env`, `console` and the rest. The expected output is Node's.
#[test]
fn replaced_built_ins_leave_the_library_working() {
    file_agrees("replaced_globals.cjs", include_str!("fixtures/replaced_globals.txt"));
}

/// What `--require` names loads with `module.isPreloading`, from a parent that has Node's
/// lookup paths. The expected output is Node's.
#[test]
fn preloaded_modules_know_they_are_preloaded() {
    let output = vela().args(["--require", "./tests/fixtures/preload_state_first.cjs", "tests/fixtures/preload_state.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/preload_state.txt"), "{output:?}");
}

/// A working directory that was removed. The expected output is Node's.
#[test]
fn a_removed_working_directory_is_told_as_in_node() {
    file_agrees("cwd_removed.cjs", include_str!("fixtures/cwd_removed.txt"));
}

/// With `-i`, what `--require` names runs before the REPL says anything, as in Node.
#[test]
fn preloads_run_before_the_repl() {
    let mut child = vela()
        .env("NODE_REPL_HISTORY", "")
        .args(["-i", "--require", "./tests/fixtures/preload_state_first.cjs"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), b".exit\n").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("preload true true\n"), "{output:?}");
}

/// What a program puts in `require.cache` under a built-in's name is what `require` of the
/// name gives, but not of its `node:` spelling. The expected output is Node's.
#[test]
fn require_cache_stands_for_a_built_in() {
    file_agrees("require_cache_builtin.cjs", include_str!("fixtures/require_cache_builtin.txt"));
}

/// `node:sea` outside a single executable application. The expected output is Node's.
#[test]
fn sea_is_not_one_here() {
    file_agrees("sea_outside.cjs", include_str!("fixtures/sea_outside.txt"));
}

/// A shared buffer arrives whatever its number is. The expected output is Node's.
#[test]
fn many_shared_buffers_reach_the_parent() {
    let output = vela().arg("tests/fixtures/many_shared_buffers.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "3000 0\n", "{output:?}");
}

/// `node:sqlite`: databases, statements, functions, tables, sessions and backups. The expected output is Node's.
#[test]
fn sqlite_does_what_nodes_does() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sqlite");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let output = vela().arg("tests/fixtures/sqlite.cjs").arg(&folder).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/sqlite.txt"), "{output:?}");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

/// A database still open is closed when its program ends by itself, which leaves nothing of SQLite's log
/// beside it. After `process.exit()` or a throw the log stays, as in Node.
#[test]
fn an_open_database_is_closed_at_the_end() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sqlite_wal");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    for (how, code, has_log) in [("end", 0, false), ("exit", 0, true), ("throw", 1, true)] {
        let database = folder.join(how);
        let output = vela().arg("tests/fixtures/sqlite_wal.cjs").arg(&database).arg(how).output().unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        assert_eq!(folder.join(format!("{how}-wal")).exists(), has_log, "{how}");
    }
}

/// `--no-experimental-sqlite` takes `node:sqlite` away, and it has no name without `node:`.
#[test]
fn sqlite_can_be_taken_away() {
    let code = "try { require(process.argv[1]) } catch (e) { console.log(e.code) }; console.log(require('module').isBuiltin(process.argv[1]))";
    for (args, said) in [
        (&["-e", code, "node:sqlite"][..], "true\n"),
        (&["-e", code, "sqlite"], "MODULE_NOT_FOUND\nfalse\n"),
        (&["--no-experimental-sqlite", "-e", code, "node:sqlite"], "ERR_UNKNOWN_BUILTIN_MODULE\nfalse\n"),
    ] {
        let output = vela().args(args).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout), said, "{output:?}");
    }
}

/// The default of a parameter can spread, or assign to a pattern. The expected output is Node's.
#[test]
fn a_default_parameter_spreads() {
    fixture_agrees("default_parameter_spread", include_str!("fixtures/default_parameter_spread.txt"));
}

/// A key that Web Crypto made is known as one before the program loads `node:crypto` by itself.
#[test]
fn a_web_crypto_key_is_known_as_one() {
    file_agrees("web_crypto_key_kind.cjs", include_str!("fixtures/web_crypto_key_kind.txt"));
}

/// `-c` and `--check` check the syntax in the library, after what `--require` names. The expected output is Node's.
#[test]
fn check_syntax_is_nodes() {
    file_agrees("check_syntax.cjs", include_str!("fixtures/check_syntax.txt"));
}

/// `postMessageToThread`, between the main thread and workers of workers. The expected output is Node's.
#[test]
fn post_message_to_thread_is_nodes() {
    file_agrees("post_to_thread.cjs", include_str!("fixtures/post_to_thread.txt"));
}

/// `BroadcastChannel` reaches the program's other threads. The expected output is Node's.
#[test]
fn broadcast_reaches_workers() {
    file_agrees("broadcast_threads.cjs", include_str!("fixtures/broadcast_threads.txt"));
}

/// `--check` reads TypeScript as TypeScript, which Node does not, and reports what does not parse
/// as any code that does not compile: the class once, as Node's report has it.
#[test]
fn a_broken_typescript_file_fails_the_check_once() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("broken.ts");
    std::fs::write(&file, "const a: = 1;\n").unwrap();
    for errors in ["node", "detailed"] {
        let output = Command::new(env!("CARGO_BIN_EXE_vela")).arg("--check").arg(&file).env("VELA_ERRORS", errors).output().unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{said}");
        assert_eq!(said.matches("SyntaxError: ").count(), 1, "{said}");
    }
}

/// A program's own `Module.wrap` and `Module.wrapper` wrap what is loaded after. The expected
/// output is Node's.
#[test]
fn a_replaced_module_wrapper_is_used() {
    fixture_agrees("module_wrapper", include_str!("fixtures/module_wrapper.txt"));
}

/// What `require.cache` has under a built-in's name stands for a literal `require` of it too.
/// The expected output is Node's.
#[test]
fn require_cache_stands_for_a_literal_require() {
    fixture_agrees("require_cache_literal", include_str!("fixtures/require_cache_literal.txt"));
}

#[test]
fn expose_gc_set_by_the_program_gives_new_contexts_gc() {
    fixture_agrees("vm_gc", include_str!("fixtures/vm_gc.txt"));
}

#[test]
fn stack_read_inside_prepare_stack_trace_is_the_plain_text() {
    fixture_agrees("stack_nested", include_str!("fixtures/stack_nested.txt"));
}

#[test]
fn stack_traces_name_receivers_by_what_made_them() {
    fixture_agrees("stack_receiver_makers", include_str!("fixtures/stack_receiver_makers.txt"));
}
