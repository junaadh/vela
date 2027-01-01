//! Programs run with every function that reach leaves out made to throw: one that runs was
//! left out wrongly.

#![cfg(feature = "node")]

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use vela_ir::reach::{Asked, GlobalObject, reachable};
use vela_ir::{Instruction, Loc, Op, Reg, Terminator};

/// Runs `source`, cut to what `modules` and `globals` reach. It says it succeeded by leaving
/// with exit code 7.
fn succeeds(name: &str, source: &str, modules: &[&str], globals: &[&str]) -> bool {
    let dir = std::env::temp_dir().join(format!("vela-reach-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.cjs");
    std::fs::write(&file, source).unwrap();
    let modules: BTreeSet<String> = modules.iter().map(|name| (*name).into()).collect();
    let globals: BTreeSet<String> = globals.iter().map(|name| (*name).into()).collect();
    let rt = vela::Rt::new();
    let mut module = rt.compile_file(&file).unwrap();
    let reached = reachable(&module, &Asked { modules: Some(&modules), globals: Some(&globals), starts: Some(&[]) });
    let all = reachable(&module, &Asked::default()).len();
    println!("{name}: {} functions, {all} with everything asked for, {} cut", module.functions.len(), reached.len());
    // The lazy entries are recognised in what the front end makes of the bootstrap today.
    assert!(reached.len() + 2000 < all, "{name}: nothing was left out");
    for (index, function) in module.functions.iter_mut().enumerate() {
        if reached.contains(index) {
            continue;
        }
        let said = format!("left out: {}", function.name).encode_utf16().collect();
        let entry = &mut function.blocks[0];
        let thrown = Reg(entry.params.iter().map(|(reg, _)| reg.0 + 1).max().unwrap_or(0));
        entry.instructions = vec![Instruction { dst: thrown, op: Op::ConstString(said), loc: Loc::default() }];
        entry.terminator = Terminator::Throw(thrown);
        function.blocks.truncate(1);
        function.type_slots.clear();
    }
    let result = rt.run_ir(module, vela::ENTRY);
    std::fs::remove_dir_all(&dir).unwrap();
    if let Err(error) = &result {
        println!("{name}: {error}");
    }
    result.is_ok() && rt.exit_code() == Some(7)
}

#[test]
fn printing() {
    let source = "console.log(1 + 2, [new Map([[1, { a: 'b' }]]), new Error('x').message]); process.exitCode = 7;";
    assert!(succeeds("print", source, &[], &[]));
}

#[test]
fn files() {
    let source = r#"
        const fs = require('node:fs');
        const text = fs.readFileSync(__filename, 'utf8');
        fs.promises.readFile(__filename, 'utf8').then((again) => {
            if (again === text) process.exitCode = 7;
        });
    "#;
    assert!(succeeds("fs", source, &[], &[]));
}

#[test]
fn a_server_and_a_request() {
    let source = r#"
        const http = require('node:http');
        const server = http.createServer((request, response) => response.end('hello ' + request.url));
        server.listen(0, '127.0.0.1', () => {
            http.get({ host: '127.0.0.1', port: server.address().port, path: '/a' }, (response) => {
                let body = '';
                response.setEncoding('utf8');
                response.on('data', (chunk) => body += chunk);
                response.on('end', () => {
                    if (body === 'hello /a') process.exitCode = 7;
                    server.close();
                });
            });
        });
    "#;
    assert!(succeeds("http", source, &[], &[]));
}

#[test]
fn fetching() {
    let source = r#"
        const http = require('node:http');
        const server = http.createServer((request, response) => response.end('{"a":1}'));
        server.listen(0, '127.0.0.1', async () => {
            const response = await fetch('http://127.0.0.1:' + server.address().port);
            if ((await response.json()).a === 1) process.exitCode = 7;
            server.close();
        });
    "#;
    assert!(succeeds("fetch", source, &[], &["fetch"]));
}

/// The table is cut: what is only asked for as the program runs must be named.
#[test]
fn a_computed_require_needs_its_module_asked_for() {
    let source = "if (require(['node', 'zlib'].join(':')).gzipSync('a').length > 0) process.exitCode = 7;";
    assert!(succeeds("zlib-asked", source, &["node:zlib"], &[]));
    assert!(!succeeds("zlib-not-asked", source, &[], &[]));
}

/// A lazy global read by a name made as the program runs. The library itself holds the names
/// of all of them, so none is left out of today's library, asked for or not.
#[test]
fn a_computed_global() {
    let source = "const Pattern = globalThis[['URL', 'Pattern'].join('')]; if (new Pattern({ pathname: '/a' }).test('http://b/a')) process.exitCode = 7;";
    assert!(succeeds("pattern", source, &[], &["URLPattern"]));
}

/// Where library code does more with the global object than read what its text names.
const KNOWN: &[&str] = &[
    "node:internal/bootstrap/node : passed on",
    "node:internal/bootstrap/node dlopen: passed on",
    "node:internal/bootstrap/node get: passed on",
    "node:internal/bootstrap/node setReal: passed on",
    "node:internal/bootstrap/node startMain: passed on",
    "node:internal/bootstrap/node velaFreezeIntrinsics: passed on",
    "node:internal/bootstrap/node velaRunMain: passed on",
    "node:internal/fetch forEach: passed on",
    "node:internal/fetch report: passed on",
    "node:internal/main/eval_string : passed on",
    "node:internal/main/eval_string defineGlobal: passed on",
    "node:internal/structured_clone cloneLabel: passed on",
    "node:internal/structured_clone intlClass: passed on",
    "node:internal/structured_clone isDisposable: passed on",
    "node:internal/structured_clone isUncloneable: passed on",
    "node:internal/structured_clone segmentLabel: passed on",
    "node:internal/webworker installDedicatedWorkerGlobalScope: computed read",
    "node:internal/webworker installDedicatedWorkerGlobalScope: passed on",
    "node:timers/promises setImmediate: passed on",
    "node:timers/promises setInterval: passed on",
    "node:timers/promises setTimeout: passed on",
    "prelude : passed on",
    "prelude defineBuiltins: computed read",
    "prelude directEvalCall: passed on",
    "prelude globalGet: computed read",
    "prelude globalGet: passed on",
    "prelude installGlobals: passed on",
    "prelude mainGlobalGet: computed read",
    "prelude mainGlobalGet: passed on",
    "prelude mainGlobalTypeof: computed read",
    "prelude mainGlobalTypeof: passed on",
    "prelude makePrimordials: computed read",
    "prelude makePrimordials: passed on",
    "prelude setIntegrity: passed on",
    "prelude stackGetter: passed on",
];

/// What the analysis of a program counts on: Vela's library passes the global object
/// on only where it is known to read no lazy global by a name made as it runs.
#[test]
fn the_library_passes_the_global_object_on_only_where_known() {
    let dir = std::env::temp_dir().join(format!("vela-reach-{}-library", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.cjs");
    std::fs::write(&file, "").unwrap();
    let module = vela::Rt::new().compile_file(&file).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let none = BTreeSet::new();
    let reached = reachable(&module, &Asked { modules: None, globals: Some(&none), starts: None });
    assert!(reached.unread_globals().len() > 50, "the lazy globals were not found: {:?}", reached.unread_globals());
    let global = GlobalObject::of(&module);
    // What library code does with the global object besides reading what its text names.
    let mut found = BTreeSet::new();
    for function in module.functions.iter().filter(|function| function.name.starts_with('L') || function.name.starts_with("prelude:")) {
        for (block, registers) in function.blocks.iter().zip(global.registers(function)) {
            for instruction in &block.instructions {
                // Ops have no list of what they read: their text names it.
                let uses = |reg: &Reg| format!("{:?}", instruction.op).contains(&format!("{reg:?}"));
                let what = match &instruction.op {
                    // A read of a name, and the variables that are followed.
                    Op::GetProp(..) | Op::LocalInit(..) | Op::LocalSet(..) | Op::GlobalInit(..) | Op::GlobalSet(..) => continue,
                    Op::GetIndex(of, _) if registers.contains(of) => "computed read",
                    _ if registers.iter().any(uses) => "passed on",
                    _ => continue,
                };
                let file = if function.file.is_empty() { "prelude" } else { &function.file };
                found.insert(format!("{file} {}: {what}", function.js_name));
            }
        }
    }
    // Each of these was read: none reads a lazy global by a name it makes. The prelude's read by
    // name what the program names, and the bootstrap and `-e` define globals.
    let known: BTreeSet<String> = KNOWN.iter().map(|line| (*line).to_owned()).collect();
    let new: Vec<_> = found.difference(&known).collect();
    assert!(new.is_empty(), "library code does more with the global object: see that it reads no lazy global, and add it to KNOWN: {new:#?}");

}

/// A read of the global object in the library loads what it reads, and a name it only holds
/// does not.
#[test]
fn the_library_s_reads_of_globals_are_followed() {
    let source = "const http = require('node:http'); const seen = []; for (const key in http) seen.push(http[key]); if (seen.length > 10) process.exitCode = 7;";
    assert!(succeeds("http-keys", source, &["node:http"], &[]));
}

/// Whether the program `source` can reach the module of Node's library in `file`.
fn can_load(source: &str, loads: &str) -> bool {
    let reach = reach_of(source);
    let mut functions = reach.module.functions.iter().enumerate();
    functions.any(|(at, function)| function.file == loads && reach.reached.contains(at))
}

/// Whether the lazy global `name` loads in the program `source`.
fn can_read(source: &str, name: &str) -> bool {
    !reach_of(source).reached.unread_globals().contains(name)
}

fn reach_of(source: &str) -> vela::Reach {
    static PROGRAMS: AtomicUsize = AtomicUsize::new(0);
    let number = PROGRAMS.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("vela-reach-{}-starts-{number}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.cjs");
    std::fs::write(&file, source).unwrap();
    let rt = vela::Rt::new();
    let graph = rt.graph(&file, &[]).unwrap();
    let reach = rt.reach(&graph).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    reach
}

/// Only the ways a program can start are in it.
#[test]
fn a_program_reaches_only_the_starts_it_can_have() {
    let runner = "node:internal/main/test_runner";
    let evaluated = "node:internal/main/eval_string";
    let repl = "node:internal/main/repl";
    for start in [runner, evaluated, repl, "node:internal/main/check_syntax", "node:internal/main/bench_runner"] {
        assert!(!can_load("console.log(1)", start), "{start}");
    }
    // A worker runs code, and starts no test runner and no REPL.
    let worker = "const { Worker } = require('node:worker_threads'); new Worker(__filename);";
    assert!(can_load(worker, evaluated));
    assert!(!can_load(worker, runner) && !can_load(worker, repl));
    // What starts the program again gives it options of its own.
    for again in ["require('node:child_process').fork(__filename)", "require('node:cluster').fork()", "process.execve(process.execPath)"] {
        assert!(can_load(again, runner) && can_load(again, repl), "{again}");
    }
}

/// A lazy global is read by a name in any of the program's files, and by any name where the
/// global object may be had by another one.
#[test]
fn a_program_s_names_keep_lazy_globals() {
    let pattern = "CompressionStream";
    assert!(!can_read("console.log(1)", pattern));
    assert!(can_read("module.exports.CompressionStream = 1;", pattern));
    assert!(can_read("const { CompressionStream } = module;", pattern));
    // The `this` of a plain call is the global object in sloppy code.
    assert!(can_read("console.log((function () { return this; })());", pattern));
    for not in ["'use strict'; console.log((function () { return this; })());", "console.log({ me() { return this; } }.me());", "function f() { return this.a; } f();"] {
        assert!(!can_read(not, pattern), "{not}");
    }
}

/// What the library loads through `loadFor` (node:internal/util) is in a program that has one of the
/// names, that can make one up, or that has a module which calls for it.
#[test]
fn what_is_loaded_for_a_name_follows_the_program() {
    let duplexify = "node:internal/streams/duplexify";
    let glob = "node:internal/fs/glob";
    let stream = "require('node:stream'); require('node:fs');";
    for loads in [duplexify, glob] {
        assert!(!can_load(stream, loads), "{loads}");
        // A made-up name can be any method's.
        assert!(can_load(&format!("{stream} ({{}})[process.argv[2]];"), loads), "{loads}");
        // The test runner composes its reporters, and finds its files.
        assert!(can_load("require('node:test').run();", loads), "{loads}");
    }
    assert!(can_load("require('node:stream').Duplex.from('x');", duplexify));
    assert!(can_load("require('node:fs').globSync('x');", glob));
}
