//! What a program asks for ([vela_front::asked]).

use std::fs;
use std::path::PathBuf;
use vela_front::LoaderConfig;
use vela_front::asked::{Asked, Reason, asked};
use vela_front::graph::graph;

/// A folder with these files, of which the first is the main one.
fn run_with(test: &str, files: &[(&str, &str)], loader: &LoaderConfig) -> Asked {
    let folder = std::env::temp_dir().join(format!("vela-asked-{}-{test}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    for (name, text) in files {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let main: PathBuf = folder.join(files[0].0);
    let graph = graph(&main, &[], loader).unwrap();
    let asked = asked(&graph, loader);
    let _ = fs::remove_dir_all(&folder);
    asked
}

fn run(test: &str, files: &[(&str, &str)]) -> Asked {
    run_with(test, files, &LoaderConfig::default())
}

/// What a CommonJS file with this code asks for.
fn script(test: &str, code: &str) -> Asked {
    run(test, &[("main.js", code)])
}

fn modules(asked: &Asked) -> Vec<&str> {
    asked.modules.iter().map(String::as_str).collect()
}

fn reasons(asked: &Asked) -> Vec<Reason> {
    asked.unknown.iter().map(|unknown| unknown.reason).collect()
}

#[test]
fn every_way_of_loading_a_module() {
    let asked = run(
        "ways",
        &[
            (
                "main.mjs",
                "import fs from 'fs';\nimport 'node:path';\nexport { join } from 'url';\nexport * from 'util';\n\
                 await import('os');\nawait import(Math.random() ? 'zlib' : 'node:dns');\n\
                 import { createRequire } from 'module';\nconst load = createRequire(import.meta.url);\n\
                 load('tls'); load.resolve('net');\nprocess.getBuiltinModule('http');\n\
                 const name = 'https';\nload(name);\nimport './lib.cjs';\nimport dependency from 'dep';\n",
            ),
            ("lib.cjs", "const events = require('events');\nmodule.require('stream');\nrequire.main.require('tty');\n"),
            ("node_modules/dep/index.js", "module.exports = require('string_decoder');\n"),
        ],
    );
    let expected = [
        "node:dns", "node:events", "node:fs", "node:http", "node:https", "node:module", "node:net", "node:os",
        "node:path", "node:stream", "node:string_decoder", "node:tls", "node:tty", "node:url", "node:util", "node:zlib",
    ];
    assert_eq!(modules(&asked), expected);
    assert!(asked.unknown.is_empty(), "{:?}", asked.unknown);
}

#[test]
fn files_that_only_a_made_require_or_a_joined_path_names() {
    let asked = run(
        "made",
        &[
            (
                "main.mjs",
                "import module from 'node:module';\nimport { Worker } from 'worker_threads';\n\
                 const load = module.createRequire(import.meta.url);\nload('./a.cjs');\n\
                 new Worker(new URL('./worker.js', import.meta.url));\n",
            ),
            ("a.cjs", "require(require('path').join(__dirname, 'b.js'));\nrequire(require.resolve('./c'));\n"),
            ("b.js", "require('os')"),
            ("c.js", "require('zlib')"),
            ("worker.js", "require('dns')"),
        ],
    );
    for name in ["node:os", "node:zlib", "node:dns"] {
        assert!(asked.modules.contains(name), "{name}: {:?}", asked.modules);
    }
    assert!(asked.unknown.is_empty(), "{:?}", asked.unknown);
}

#[test]
fn relative_patterns_are_files_of_the_program() {
    let asked = run(
        "pattern",
        &[("main.js", "require('./commands/' + process.argv[2] + '.js');"), ("commands/a.js", "require('os')")],
    );
    assert!(asked.modules.contains("node:os"));
    assert!(asked.unknown.is_empty(), "{:?}", asked.unknown);
}

#[test]
fn typescript_and_jsx() {
    let asked = run(
        "types",
        &[
            ("main.tsx", "import type { Stats } from 'fs';\nimport os = require('os');\nimport './other';\nlet value: WeakRef<Stats> | undefined;\nos.cpus(value);\n"),
            ("other.tsx", "enum Kind { A }\nexport const kind: Kind = Kind.A;\nexport const view = <div title=\"x\">{fetch}</div>;\n"),
        ],
    );
    assert!(asked.modules.contains("node:os") && !asked.modules.contains("node:fs"), "{:?}", asked.modules);
    assert!(asked.globals.contains("fetch"));
    assert!(!asked.globals.contains("WeakRef") && !asked.globals.contains("div"), "{:?}", asked.globals);
}

#[test]
fn globals_are_free_names_and_properties_of_the_global_object() {
    let asked = script(
        "globals",
        "const local = 1; function f(Blob) { const require = Blob; require(local); }\n\
         fetch; globalThis.crypto; global['File']; const { navigator } = window; self.process.version;\n\
         const root = typeof self === 'object' && self || Function('return this')();\nroot.Intl;\n\
         globalThis.answer = 1; globalThis[fetch] = 2; delete globalThis[local];\n\
         Object.defineProperty(globalThis, 'Event', {}); 'URL' in globalThis;\n",
    );
    for name in ["fetch", "crypto", "File", "navigator", "process", "Intl"] {
        assert!(asked.globals.contains(name), "{name}: {:?}", asked.globals);
    }
    assert!(!asked.globals.contains("local") && !asked.globals.contains("Blob"), "{:?}", asked.globals);
    assert!(asked.unknown.is_empty(), "{:?}", asked.unknown);
}

#[test]
fn ordinary_code_has_no_unknown() {
    let asked = script(
        "ordinary",
        "const fs = require('fs');\nif (typeof require === 'function' && require.main === module) fs.statSync(__filename);\n\
         module.exports = { fs, process };\nprocess.env[fs.name] = 1;\nfunction f() { return arguments[0]; }\n\
         const load = typeof require === 'function' ? require : null;\nif (load) load('os');\n\
         eval('require(\"tls\")'); new Function('a', 'return a + require(\"net\")');\n\
         x instanceof Function; Function.prototype.call.bind(f); this.constructor.name;\n\
         require.cache[__filename]; delete require.cache[require.resolve('./main.js')];\n",
    );
    assert_eq!(modules(&asked), ["node:fs", "node:net", "node:os", "node:tls"]);
    assert!(asked.unknown.is_empty(), "{:?}", asked.unknown);
}

#[test]
fn what_can_only_name_data_or_a_symbol() {
    let asked = script(
        "data",
        "const key = Symbol.for('key'); globalThis[key]; global[Symbol.iterator]; global[key] = 1;\n\
         require(x + '.json'); require(require('path').join(x, 'package.json')); require(`${x}/tsconfig.json`);\n\
         Function.call.bind(Object.prototype.hasOwnProperty); Object.keys(require.extensions);\n\
         require.extensions['.js'].length;\n",
    );
    assert!(asked.unknown.is_empty(), "{:?}", asked.unknown);
}

#[test]
fn bindings_by_a_constant_name() {
    let asked = script(
        "binding",
        "const old = process.binding && process.binding('util'); process.binding('constants');",
    );
    assert_eq!(modules(&asked), ["node:crypto", "node:fs", "node:os", "node:zlib"]);
    assert!(asked.unknown.is_empty(), "{:?}", asked.unknown);
}

#[test]
fn what_keeps_the_modules_from_being_known() {
    use Reason::*;
    let cases = [
        ("require(process.argv[2])", ComputedRequire),
        ("require('node:' + x)", ComputedRequire),
        ("require(`${x}`)", ComputedRequire),
        ("module.require(x)", ComputedRequire),
        ("anything.require(x)", ComputedRequire),
        ("process.getBuiltinModule(x)", ComputedRequire),
        ("const { createRequire } = require('module'); createRequire('/elsewhere/a.js')('dependency')", ComputedRequire),
        ("import(x)", ComputedImport),
        ("f(require)", RequireValue),
        ("const a = [require]", RequireValue),
        ("module.exports = require", RequireValue),
        ("exports.load = module.require", RequireValue),
        ("require.apply(null, x)", RequireValue),
        ("const r = require; f({ r })", RequireValue),
        ("module[x]('fs')", ComputedMember),
        ("process[x]", ComputedMember),
        ("f(require('module'))", LoaderValue),
        ("f(process.getBuiltinModule)", LoaderValue),
        ("require('module')._load('fs')", LoaderInternal),
        ("module.constructor._load(x)", LoaderInternal),
        ("require.extensions['.txt'] = f", LoaderHook),
        ("require('module').prototype.require = f", LoaderInternal),
        ("require('module')._resolveFilename = f", LoaderHook),
        ("require('module').register('./hooks.mjs')", LoaderHook),
        ("globalThis[x]", ComputedGlobal),
        ("f(globalThis)", GlobalValue),
        ("({ ...global })", GlobalValue),
        ("Object.keys(globalThis)", GlobalValue),
        ("for (const k in globalThis) k", GlobalValue),
        ("eval(x)", Eval),
        ("(0, eval)(x)", Eval),
        ("f(eval)", Eval),
        ("new Function(x)", FunctionText),
        ("Function.call(this, x)", FunctionText),
        ("const extensions = require.extensions; f(extensions)", LoaderHook),
        ("let key = Symbol(); key = x; globalThis[key]", ComputedGlobal),
        ("Function('a', x)", FunctionText),
        ("const F = Function; f(F)", FunctionText),
        ("f.constructor.constructor('return 1')", FunctionText),
        ("require('vm')", RunsText),
        ("const { Worker } = require('worker_threads'); new Worker(x)", Worker),
        ("const { Worker } = require('worker_threads'); new Worker('1', { eval: true })", Worker),
        ("require('child_process').fork(x)", Worker),
        ("process.binding(x)", Binding),
        ("f(process.binding)", Binding),
        ("const { binding } = process", Binding),
        ("process._linkedBinding('fs')", Binding),
        ("process.dlopen(module, x)", Addon),
        ("arguments[1]('fs')", WrapperArguments),
    ];
    for (at, (code, reason)) in cases.into_iter().enumerate() {
        let asked = script(&format!("unknown{at}"), code);
        assert!(reasons(&asked).contains(&reason), "{code}: {:?}", asked.unknown);
        assert_eq!(asked.any_module(), !reason.globals_only(), "{code}: {:?}", asked.unknown);
        assert!(asked.any_global(), "{code}");
    }
}

#[test]
fn es_module_loaders_passed_on() {
    for (at, code) in [
        "import { createRequire } from 'module'; export const load = createRequire(import.meta.url);",
        "import { createRequire } from 'module'; const load = createRequire(import.meta.url); export { load };",
        "import { createRequire } from 'module'; export default createRequire(import.meta.url);",
        "export { createRequire } from 'module';",
    ]
    .into_iter()
    .enumerate()
    {
        let asked = run(&format!("passed{at}"), &[("main.mjs", code)]);
        assert!(asked.any_module(), "{code}");
    }
}

#[test]
fn where_the_unknown_is() {
    let asked = run("place", &[("main.js", "const a = 1;\n  require(a + b);\n")]);
    let [unknown] = &asked.unknown[..] else { panic!("{:?}", asked.unknown) };
    assert_eq!((unknown.line, unknown.column, unknown.reason), (2, 11, Reason::ComputedRequire));
    assert!(unknown.file.ends_with("main.js"));
}

#[test]
fn preloaded_modules() {
    let loader = LoaderConfig { require: vec!["dns".into()], ..Default::default() };
    let asked = run_with("preload", &[("main.js", "")], &loader);
    assert_eq!(modules(&asked), ["node:dns"]);
}

/// Each of these loads `os` when it runs.
#[test]
fn indirect_ways_still_name_the_module_or_an_unknown() {
    let cases = [
        "var require; require('os')",
        "new require('os')",
        "let a = module; a = require; a('os')",
        "let r = Math.random() > 2 ? module : require; r('os')",
        "let a = module || require; a('os')",
        "r = require; require('./other')",
        "Object.getPrototypeOf(module).require.call(module, 'os')",
        "module.__proto__.require.call(module, 'os')",
        "Object.getOwnPropertyDescriptor(module.__proto__, 'require').value.call(module, 'os')",
        "const AF = Object.getPrototypeOf(async function () {}).constructor; AF('return process.getBuiltinModule(\"os\")')()",
        "const G = (function* () {}).constructor; G('return process.getBuiltinModule(\"os\")')().next()",
        "(() => {})['construct' + 'or']('return process.getBuiltinModule(\"os\")')()",
        "const { constructor: F } = function () {}; F('return process.getBuiltinModule(\"os\")')()",
        "const f = function () {}; const F = f.constructor; F('return process.getBuiltinModule(\"os\")')()",
        "function F() { return new.target.constructor } new F()('return process.getBuiltinModule(\"os\")')()",
        "[].map.constructor('return process.getBuiltinModule(\"os\")')()",
        "require.constructor('return process.getBuiltinModule(\"os\")')()",
        "Function.prototype.constructor('return process.getBuiltinModule(\"os\")')()",
        "const id = (x) => x; id(globalThis).eval('process.getBuiltinModule(\"os\")')",
        "const k = ['ev', 'al'].join(''); globalThis[k]('process.getBuiltinModule(\"os\")')",
        "const f = (q) => q.mainModule.constructor._load('os'); f(process)",
        "with (process) { getBuiltinModule('os') }",
        "require('child_process').execFileSync(process.execPath, ['child.js'])",
        "require('child_process').spawnSync(process.execPath, ['-e', 'require(\"os\")'])",
        "require('child_process').execSync(process.execPath + ' child.js')",
        "const cmd = `\"${process.execPath}\" child.js`; require('child_process').execSync(cmd)",
        "const run = (bin, args) => require('child_process').spawnSync(bin, args); const a = ['child.js']; run(process.execPath, a)",
        "const cb = (m) => m.createRequire(__filename)('os'); import('module').then(cb)",
        "const f = async (p) => (await p).createRequire(__filename)('os'); f(import('module'))",
        "import('module')?.then((m) => m.createRequire(__filename)(process.argv[2]))",
        "(function (a) { arguments[0]('os') })(require)",
        "(function (f) { f = (r) => r('os'); f(require) })(() => {})",
        "var k; k = Symbol(); k = 'pro' + 'cess'; require('os'); globalThis[k].mainModule.require(process.argv[2])",
        "var n = 'path'; n = 'os'; require(n)",
        "var n = 'os'; if (0) { var n = 'path' } require(n)",
        "var n = 'path'; for (n of ['os']); require(n)",
        "var n = 'path'; [n] = ['os']; require(n)",
        "let n = 'path'; function set() { n = 'os' } set(); require(n)",
    ];
    for (at, code) in cases.into_iter().enumerate() {
        let asked = script(&format!("indirect{at}"), code);
        assert!(asked.modules.contains("node:os") || asked.any_module(), "{code}: {:?} {:?}", asked.modules, asked.unknown);
    }
}

#[test]
fn modules_that_are_still_told_exactly() {
    let cases = [
        "(function (factory) { factory(require) })(function (load) { load('os') })",
        "(function (factory) { factory.call(this, require, exports) })(function (require) { require('os') })",
        "(function (factory) { if (typeof define === 'function') define(['require'], factory); else factory(require) })(function (require) { require('os') })",
        "import('module').then(({ createRequire }) => createRequire(__filename)('os'))",
        "var name = 'os'; require(name)",
        "const define = Object.defineProperty; define(globalThis, 'x', { value: 1 }); require('os')",
        "const key = '__' + process.pid; globalThis[key] = 1; global[`app.${key}`]; require('os')",
        "const gl = Object.assign(globalThis, {}); gl.process.version; require('os')",
        "module.require('os'); path.join(process.execPath, x); console.log(process.execPath)",
        "require('child_process').spawnSync('git', ['status']); require('os')",
        "const define = Object.defineProperty.bind(Object); define(globalThis, 'x', {}); require('os')",
        "var key; if (typeof Symbol === 'function') key = Symbol.for('q'); else key = '___a.queue'; global[key] = []; require('os')",
        "messages.push('node at ' + process.execPath, more); require('os')",
    ];
    for (at, code) in cases.into_iter().enumerate() {
        let asked = script(&format!("exact{at}"), code);
        assert!(asked.modules.contains("node:os"), "{code}: {:?}", asked.modules);
        assert!(!asked.any_module(), "{code}: {:?}", asked.unknown);
    }
}

#[test]
fn globals_reached_through_this_and_the_global_object() {
    let cases = [
        "(function () { return this })().structuredClone",
        "function f() { return this.structuredClone } f()",
        "function f() { const { structuredClone: s } = this; return s } f()",
        "function g() { return this } g().structuredClone",
        "Object.defineProperty(globalThis, 'x', {}).structuredClone",
        "globalThis.valueOf().structuredClone",
        "Object(globalThis).structuredClone",
        "Reflect.get(globalThis, 'structuredClone')",
        "declare const structuredClone: any; structuredClone",
    ];
    for (at, code) in cases.into_iter().enumerate() {
        let name = if code.starts_with("declare") { "main.cts" } else { "main.js" };
        let asked = run(&format!("this{at}"), &[(name, code)]);
        assert!(asked.globals.contains("structuredClone") || asked.any_global(), "{code}: {:?}", asked.globals);
    }
}

#[test]
fn a_declared_require_is_the_wrappers() {
    let asked = run("declared", &[("main.cts", "declare const require: any; require('os')")]);
    assert!(asked.modules.contains("node:os"), "{:?}", asked.modules);
}

#[test]
fn a_file_of_another_extension_that_require_runs() {
    let asked = run("extension", &[("main.js", "require('./tool.txt')"), ("tool.txt", "require('os')")]);
    assert!(asked.modules.contains("node:os"), "{:?}", asked.modules);
}

#[test]
fn what_loader_modules_pass_on_by_name() {
    for (at, code) in [
        "export { getBuiltinModule } from 'node:process';",
        "export { fork as start } from 'node:child_process';",
        "export * from 'node:process';",
    ]
    .into_iter()
    .enumerate()
    {
        let asked = run(&format!("again{at}"), &[("main.mjs", code)]);
        assert!(asked.any_module(), "{code}");
    }
}

#[test]
fn jsx_factories_and_runtimes() {
    let config = r#"{ "compilerOptions": { "jsx": "react", "jsxFactory": "structuredClone" } }"#;
    let asked = run("factory", &[("main.tsx", "export const view = <div />;"), ("tsconfig.json", config)]);
    assert!(asked.globals.contains("structuredClone"), "{:?}", asked.globals);
    let pragma = "/** @jsxRuntime classic */\n/** @jsx structuredClone */\nexport const view = <div />;";
    let asked = run("pragma", &[("main.jsx", pragma)]);
    assert!(asked.globals.contains("structuredClone"), "{:?}", asked.globals);
    let asked = run(
        "runtime",
        &[
            ("main.cjs", "require('./view.tsx')"),
            ("view.tsx", "export const view = <div />;"),
            ("tsconfig.json", r#"{ "compilerOptions": { "jsxImportSource": "lib" } }"#),
            ("node_modules/lib/package.json", r#"{ "exports": { "./jsx-runtime": "./run.js" } }"#),
            ("node_modules/lib/run.js", "require('os'); exports.jsx = () => 1;"),
        ],
    );
    assert!(asked.modules.contains("node:os"), "{:?} {:?}", asked.modules, asked.unknown);
}

#[test]
fn preloads_are_found_from_the_working_directory() {
    let folder = std::env::current_dir().unwrap().join(format!(".asked-preload-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("preload.js"), "require('dns')").unwrap();
    let name = folder.file_name().unwrap().to_str().unwrap();
    let loader = LoaderConfig { require: vec![format!("./{name}/preload.js")], ..Default::default() };
    let asked = run_with("cwd", &[("main.js", "")], &loader);
    let _ = fs::remove_dir_all(&folder);
    assert!(asked.modules.contains("node:dns"), "{:?}", asked.modules);
}

/// A program that reads a property by a name that cannot be told may come to any method, which
/// an index of an array, a symbol or a name it has in full does not.
#[test]
fn a_property_read_by_a_name_made_as_the_program_runs() {
    for (test, code, computed) in [
        ("index", "const a = [1]; for (let i = 0; i < a.length; i++) a[i]; a[0]; a[a.length - 1]; a[Math.floor(1.5)];", false),
        ("index-while", "let at = 0, sum = 0; const a = [1]; while (at < 1) { sum += a[at]; at += 1; }", false),
        ("symbol", "const s = Symbol(); ({})[s]; [][Symbol.iterator];", false),
        ("literal", "const o = {}; o['a']; o[Math.random() ? 'b' : 'c']; const d = 'd'; o[d];", false),
        ("parameter", "function f(o, k) { return o[k]; }", true),
        ("joined", "const o = 1; o[process.argv[2] + 'Stream'];", true),
        ("for-in", "for (const k in Math) Math[k];", true),
        ("later-text", "let at = 0; [][at]; at = String(at); [][at];", true),
        ("added-text", "let at = 0; at += process.argv[2]; [][at];", true),
        ("pattern", "const k = process.argv[2]; const { [k]: v } = {};", true),
        ("reflect", "Reflect.get({}, process.argv[2]);", true),
        ("written", "const o = {}; o[process.argv[2]] = 1;", false),
    ] {
        assert_eq!(script(test, code).computed, computed, "{code}");
    }
}
