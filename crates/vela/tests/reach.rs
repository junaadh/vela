//! Programs run with every function that reach leaves out made to throw: one that runs was
//! left out wrongly.

#![cfg(feature = "node")]

use std::collections::BTreeSet;
use vela_ir::reach::{Asked, reachable};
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
    let reached = reachable(&module, &Asked { modules: Some(&modules), globals: Some(&globals) });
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
