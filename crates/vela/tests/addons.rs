//! Native addons: a C addon written against Node-API (`fixtures/addons/basic.c`), built
//! with the system's C compiler against the installed Node's own headers, does what it
//! does in Node 26. Skipped where there is no compiler or no Node headers.
#![cfg(all(feature = "napi", unix))]

use std::path::{Path, PathBuf};
use std::process::Command;
use vela::{Options, Rt, Value};

/// The directory holding `node_api.h`: `$VELA_NODE_INCLUDE`, else the `include/node` of
/// Homebrew's Node, or of the one on the `PATH` where there is none.
fn node_headers() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("VELA_NODE_INCLUDE") {
        return Some(PathBuf::from(dir));
    }
    let homebrew = "/opt/homebrew/bin/node";
    let node = if std::path::Path::new(homebrew).exists() { homebrew } else { "node" };
    let out = Command::new(node).args(["-p", "process.execPath"]).output().ok()?;
    let exec = PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
    let exec = exec.canonicalize().unwrap_or(exec);
    // `<prefix>/bin/node` and `<prefix>/include/node`, following a Homebrew cellar too.
    exec.ancestors()
        .skip(2)
        .map(|prefix| prefix.join("include/node"))
        .find(|dir| dir.join("node_api.h").is_file())
}

/// The directory holding libuv 1.53's `uv.h`, which not every Node comes with:
/// `$VELA_UV_INCLUDE`, else where it is installed.
fn uv_headers() -> Option<PathBuf> {
    let installed = ["/opt/homebrew/include", "/usr/local/include", "/usr/include"].map(PathBuf::from);
    std::env::var_os("VELA_UV_INCLUDE").map(PathBuf::from).into_iter().chain(installed).find(|dir| {
        let version = std::fs::read_to_string(dir.join("uv/version.h")).unwrap_or_default();
        version.lines().any(|line| line.split_whitespace().eq(["#define", "UV_VERSION_MINOR", "53"]))
    })
}

/// Builds `fixtures/addons/<name>.c` into a directory of its own, with the fixture's
/// script beside it: that directory, or `None` when it cannot be built here.
fn build(name: &str) -> Option<PathBuf> {
    let Some(headers) = node_headers() else {
        eprintln!("skipped: no Node headers (set VELA_NODE_INCLUDE)");
        return None;
    };
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/addons");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("addons");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(fixtures.join(format!("{name}.cjs")), dir.join(format!("{name}.cjs"))).unwrap();
    let mut cc = Command::new("cc");
    cc.arg("-shared").arg("-fPIC");
    if name == "uv" {
        let Some(uv) = uv_headers() else {
            eprintln!("skipped: no uv.h of libuv 1.53 (set VELA_UV_INCLUDE)");
            return None;
        };
        // Before Node's, which may hold an older one.
        cc.arg("-I").arg(uv);
    }
    cc.arg("-I").arg(&headers);
    if cfg!(target_os = "macos") {
        // Node-API's symbols come from the executable that loads the addon.
        cc.args(["-undefined", "dynamic_lookup"]);
    }
    // Tests that use one addon build it at once: each puts it there whole.
    let made = tempfile::tempdir_in(&dir).unwrap();
    let addon = made.path().join("addon.node");
    cc.arg("-o").arg(&addon).arg(fixtures.join(format!("{name}.c")));
    match cc.status() {
        Ok(status) if status.success() => {
            std::fs::rename(&addon, dir.join(format!("{name}.node"))).unwrap();
            Some(dir)
        }
        Ok(status) => panic!("cc failed building {name}.c: {status}"),
        Err(error) => {
            eprintln!("skipped: no C compiler ({error})");
            None
        }
    }
}

/// An addon in the executable of a program is loaded as from its file.
#[cfg(feature = "cli")]
#[test]
fn a_compiled_program_has_its_addons() {
    let Some(built) = build("basic") else { return };
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("compiled-addon");
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["basic.cjs", "basic.node"] {
        std::fs::copy(built.join(name), dir.join(name)).unwrap();
    }
    let vela = env!("CARGO_BIN_EXE_vela");
    let main = "require('./basic.cjs'); console.log('loaded', process.dlopen !== undefined);";
    std::fs::write(dir.join("main.cjs"), main).unwrap();
    let run = |program: &str, args: &[&str]| Command::new(program).args(args).current_dir(&dir).output().unwrap();
    let plain = run(vela, &["main.cjs"]);
    let compiled = run(vela, &["compile", "main.cjs", "-o", "app"]);
    assert!(compiled.status.success(), "{compiled:?}");
    std::fs::remove_file(dir.join("basic.node")).unwrap();
    let ran = run(dir.join("app").to_str().unwrap(), &[]);
    assert_eq!(String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&plain.stdout), "{ran:?}");
    assert!(ran.status.success() && String::from_utf8_lossy(&ran.stdout).contains("loaded true"), "{ran:?}");
}

#[test]
fn a_c_addon_runs_as_in_node() {
    let Some(dir) = build("basic") else { return };
    // What Node 26 prints for `fixtures/addons/basic.cjs`, line by line; Node's
    // buffers are Buffers and Vela's Uint8Arrays, which the fixture shows alike.
    let expected = [
        r#"keys: "add,greet,kinds,map,attempt,make,numbers,bigints,bytes,keys,promise,props,errors,version,Counter,answer""#,
        "answer: 42",
        "add: 5.5",
        r#"add.name/length: "/0""#,
        "add throws: TypeError(add wants two numbers, EINVAL)",
        r#"greet: "hello, wörld (6 bytes)""#,
        r#"kinds: ["undefined", "null", "boolean", "number", "string", "symbol", "object", "function", "bigint", "object"]"#,
        "map: [10, 21, 32]",
        "map throws through: RangeError(two)",
        "attempt ok: {value: 5}",
        "attempt caught: {caught: Error(boom)}",
        "attempt caught value: {caught: 17}",
        r#"make: {int: -7, latin1: "café", utf16: "π≈3", yes: true, none: null, big: -9007199254740993n, huge: -18446744073709551616n, escapeTwice: true}"#,
        "numbers 3.9: [3, 3, 3]",
        "numbers -1: [-1, 4294967295, -1]",
        "numbers 2**32+5: [5, 5, 4294967301]",
        "numbers NaN: [0, 0, 0]",
        "numbers 1e20: [1661992960, 1661992960, 9223372036854776000]",
        "numbers string: Error(A number was expected, CHECK)",
        r#"bigints 5n: "5 1 5 1""#,
        r#"bigints -1n: "-1 1 18446744073709551615 0""#,
        r#"bigints 2n**64n+3n: "3 0 3 0""#,
        "counter: [6, 7, 7]",
        r#"counter set: [41, true, "counter"]"#,
        r#"counter proto: "constructor,count,increment""#,
        "Counter(): TypeError(Counter needs new)",
        "increment on {}: TypeError(Illegal invocation)",
        "subclass: 3",
        "bytes: {sum: 9, type: 1, offset: 1, reversed: u8[4,3,2], u16: u16[513,1027]}",
        "bytes wrote: u8[1,99,3,4]",
        r#"keys: {forIn: ["3", "b", "inherited"], own: ["3", "b", "hidden"], all: [3, "b", "hidden", Symbol(s)]}"#,
        r#"props: {got: 1, flags: "has=1 own=1 deleted=1 same=1"}"#,
        r#"props inherited: {got: 9, flags: "has=1 own=0 deleted=1 same=1"}"#,
        "props by object key: Error(A string or symbol was expected, CHECK)",
        "errors: [Error(made, E_CODE), TypeError(made), RangeError(made, E_CODE), true, 3]",
        "version: 1",
        "require again: true",
        r#"resolved: "yes""#,
        "rejected: Error(no)",
    ];
    for stress in [false, true] {
        for use_type_evidence in [false, true] {
            let mut rt = Rt::new();
            rt.set_options(Options { use_type_evidence });
            rt.set_gc_stress(stress);
            let got = rt.run(dir.join("basic.cjs")).map_err(|error| error.to_string());
            let want = Value::Array(expected.iter().map(|&line| Value::from(line)).collect());
            assert_eq!(got, Ok(want), "GC stress: {stress}, types: {use_type_evidence}");
        }
    }
}

#[cfg(feature = "node")]
#[test]
fn worker_delivers_buffers_in_order_and_releases_the_loop() {
    let Some(dir) = build("worker") else { return };
    let got = Rt::new().run(dir.join("worker.cjs")).unwrap();
    assert_eq!(got, Value::Array(vec![Value::from("first"), Value::from("second")]));
}

/// Runs `fixtures/addons/<name>.cjs` with `args`, the addon beside it, in the `vela`
/// command.
#[cfg(feature = "node")]
fn run(dir: &Path, name: &str, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_vela"))
        .args(["--no-warnings", "--expose-gc"])
        .arg(dir.join(format!("{name}.cjs")))
        .args(args)
        .output()
        .unwrap()
}

/// [run] prints what Node 26 does, `<name>.txt`.
#[cfg(feature = "node")]
fn prints_as_node(name: &str) {
    let Some(dir) = build(name) else { return };
    let output = run(&dir, name, &[]);
    let expected = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/addons/{name}.txt"));
    assert_eq!(String::from_utf8_lossy(&output.stdout), std::fs::read_to_string(expected).unwrap(), "{output:?}");
    assert_eq!(output.status.code(), Some(0));
}

/// `napi_async_work`: threads, order, how many at once, cancelling, errors, and the loop kept.
#[cfg(feature = "node")]
#[test]
fn async_work_runs_on_a_pool() {
    prints_as_node("work");
}

/// Weak references, finalizers, instance data and cleanup hooks: when each runs, and that
/// an exit the program or an exception forced runs none of them.
#[cfg(feature = "node")]
#[test]
fn what_an_addon_holds_lives_as_in_node() {
    prints_as_node("life");
    let Some(dir) = build("life") else { return };
    for (how, code) in [("exit", 3), ("throw", 1)] {
        let output = run(&dir, "life", &[how]);
        assert_eq!(String::from_utf8_lossy(&output.stdout), format!("-- end\nexit {code}\n"), "{output:?}");
        assert_eq!(output.status.code(), Some(code));
    }
}

/// Array buffers on an addon's memory, shared ones, detaching, and views made and described.
#[cfg(feature = "node")]
#[test]
fn buffers_are_on_the_addons_memory_as_in_node() {
    prints_as_node("buffers");
}

/// The members of a class, and values returned out of closed handle scopes, as C++ addons do.
#[cfg(feature = "node")]
#[test]
fn classes_and_closed_scopes_are_as_in_node() {
    prints_as_node("classes");
}

/// libuv's functions on the program's own loop: handles in Node's phases, what they keep alive,
/// other threads, and what a callback throws.
#[cfg(feature = "node")]
#[test]
fn libuv_handles_run_on_the_loop_as_in_node() {
    prints_as_node("uv");
    let Some(dir) = build("uv") else { return };
    let output = run(&dir, "uv", &["throws"]);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "loop 0, the default 1\nidle 0\ncaught from idle 0\ntimer 3, active 0\n", "{output:?}");
}

/// `tty` streams on a terminal an addon opened, as node-pty's.
#[cfg(feature = "node")]
#[test]
fn a_terminal_of_an_addon_is_read_as_in_node() {
    prints_as_node("terminal");
}

/// Calls and constructions both ways, what they throw, the stacks they show, and properties
/// and text read from C, also after a program replaced the globals.
#[cfg(feature = "node")]
#[test]
fn calls_cross_as_in_node() {
    prints_as_node("calls");
}

/// Async contexts, callback scopes, async work and thread-safe functions, as `async_hooks` and
/// `AsyncLocalStorage` see them, and what callbacks that throw do.
#[cfg(feature = "node")]
#[test]
fn callbacks_run_in_their_async_context_as_in_node() {
    prints_as_node("async");
}

/// An addon finds the system libraries that Node has, though it is not linked with them.
#[cfg(all(feature = "node", target_os = "macos"))]
#[test]
fn addons_find_the_libraries_node_is_linked_with() {
    prints_as_node("system");
}

/// Thread-safe functions called from threads, beside thousands that wait; and property names.
#[cfg(feature = "node")]
#[test]
fn threads_call_functions_as_in_node() {
    prints_as_node("ready");
}

/// `napi_run_script`, objects made with their properties, and cleanup hooks that end later.
#[cfg(feature = "node")]
#[test]
fn scripts_and_asynchronous_cleanup_run_as_in_node() {
    let Some(dir) = build("more") else { return };
    let output = run(&dir, "more", &["threads"]);
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/addons/more.txt"), "{output:?}");
}
