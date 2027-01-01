//! Single executable applications: Node's `--build-sea` and `node:sea`, and `vela build`. No Node
//! at hand can make one (Homebrew's is built without it), so what is expected is what Node's source
//! (src/node_sea.cc, lib/internal/main/embedding.js) and the fixtures of its own tests say.
#![cfg(all(feature = "node", feature = "cli", any(target_os = "macos", target_os = "linux")))]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A folder with these files, and nothing else.
fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sea").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir.canonicalize().unwrap()
}

fn run(dir: &Path, program: impl AsRef<std::ffi::OsStr>, args: &[&str]) -> Output {
    let mut command = Command::new(program);
    command.current_dir(dir).args(args).env_remove("NODE_OPTIONS").env("VELA_ERRORS", "node");
    command.output().unwrap()
}

fn vela(dir: &Path, args: &[&str]) -> Output {
    run(dir, env!("CARGO_BIN_EXE_vela"), args)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Builds `dir`'s `sea-config.json`, whose output is `app`.
#[track_caller]
fn build(dir: &Path) -> PathBuf {
    let built = vela(dir, &["--build-sea", "sea-config.json"]);
    let expected = format!("Generated single executable {} + sea-config.json -> app\n", env!("CARGO_BIN_EXE_vela"));
    assert_eq!((text(&built.stdout), text(&built.stderr)), (expected, String::new()));
    dir.join("app")
}

#[track_caller]
fn prints(output: &Output, expected: &str) {
    assert_eq!(text(&output.stdout), expected, "{}", text(&output.stderr));
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
}

const MAIN: &str = r#"
const { isSea, getAsset, getRawAsset, getAssetAsBlob, getAssetKeys } = require('node:sea');
console.log(isSea(), getAssetKeys().sort(), getAsset('a', 'utf8'), getAsset('a').byteLength, getAssetAsBlob('a').size);
for (const ask of [() => getAsset('none'), () => getRawAsset(1), () => require('./x.js'), () => require('sea')]) {
  try { ask(); } catch (error) { console.log(error.code, error.message.split('\n')[0]); }
}
console.log(new Error('x').stack.split('\n')[1]);
console.log(__filename === process.execPath, require.main === module, require.cache, this === exports, module.children);
console.log(process.argv[0] === process.execPath, process.argv.slice(2), process.execArgv);
"#;

#[test]
fn a_main_script_runs_as_nodes_embedder_runs_it() {
    let config = r#"{"main":"main.js","output":"app","assets":{"a":"a.txt","b":"main.js"},"execArgv":["--no-warnings"],"execArgvExtension":"cli"}"#;
    let dir = folder("main", &[("main.js", MAIN), ("a.txt", "héllo"), ("sea-config.json", config)]);
    let app = build(&dir);
    let ran = run(Path::new("/"), &app, &["--node-options=--stack-trace-limit=5", "--flag", "run"]);
    prints(&ran, "\
true [ 'a', 'b' ] héllo 6 6
ERR_SINGLE_EXECUTABLE_APPLICATION_ASSET_NOT_FOUND Cannot find asset none for the single executable application
ERR_INVALID_ARG_TYPE The \"key\" argument must be of type string. Received type number (1)
ERR_UNKNOWN_BUILTIN_MODULE No such built-in module: ./x.js
ERR_UNKNOWN_BUILTIN_MODULE No such built-in module: sea
    at main.js:7:13
true true undefined false []
true [ '--flag', 'run' ] [ '--no-warnings', '--stack-trace-limit=5' ]
");
}

#[test]
fn the_environment_is_read_only_when_the_configuration_says_so() {
    let files = |extension: &str| format!(r#"{{"main":"main.mjs","mainFormat":"module","output":"app","execArgvExtension":"{extension}"}}"#);
    for (extension, limit, warns) in [("env", "3", false), ("none", "10", true)] {
        let main = "await null; console.log(Error.stackTraceLimit, import.meta.filename === process.execPath);";
        let dir = folder(extension, &[("main.mjs", main), ("sea-config.json", &files(extension))]);
        let app = build(&dir);
        let ran = Command::new(app).env("NODE_OPTIONS", "--stack-trace-limit=3 --no-warnings").output().unwrap();
        prints(&ran, &format!("{limit} true\n"));
        let warning = "ExperimentalWarning: Single executable application is an experimental feature and might change at any time";
        assert_eq!(text(&ran.stderr).contains(warning), warns, "{}", text(&ran.stderr));
    }
}

const VIRTUAL: &str = r#"
const fs = require('node:fs'), path = require('node:path');
console.log(__filename, module.paths, fs.readdirSync(__dirname, { recursive: true }).sort());
console.log(require('./lib/math.js').add(1, 2), require('pkg'));
console.log(fs.statSync(__dirname + '/lib').isDirectory(), fs.existsSync(__dirname + '/none'), fs.realpathSync(path.join(__dirname, 'lib/../lib')));
for (const ask of [() => fs.writeFileSync(__dirname + '/new', ''), () => fs.readFileSync(__dirname + '/none'), () => fs.readdirSync(__filename), () => require('./none')]) {
  try { ask(); } catch (error) { console.log(error.code); }
}
"#;

#[test]
fn files_are_in_a_file_system_of_their_own() {
    let config = r#"{"main":"src/main.js","output":"app","useVfs":true,"disableExperimentalSEAWarning":true,"assets":{"lib/math.js":"math.js","node_modules/pkg/index.js":"pkg.js"}}"#;
    let files = [("src/main.js", VIRTUAL), ("math.js", "exports.add = (a, b) => a + b;"), ("pkg.js", "module.exports = 'package';"), ("sea-config.json", config)];
    let app = build(&folder("virtual", &files));
    prints(&run(Path::new("/"), app, &[]), "\
/dev/null/vfs/0/main.js [ '/dev/null/vfs/0/node_modules' ] [
  'lib',
  'lib/math.js',
  'main.js',
  'node_modules',
  'node_modules/pkg',
  'node_modules/pkg/index.js'
]
3 package
true false /dev/null/vfs/0/lib
EROFS
ENOENT
ENOTDIR
MODULE_NOT_FOUND
");
}

#[test]
fn files_can_be_in_an_archive() {
    let main = "const fs = require('fs'); const read = (name) => fs.readFileSync(__dirname + '/' + name, 'utf8');
console.log(read('data/lines.txt') === 'the same line\\n'.repeat(40), read('one.txt'), read('empty.txt').length, require('./math.js').add(1, 2));";
    let config = r#"{"main":"main.js","output":"app","useVfs":true,"disableExperimentalSEAWarning":true,"vfsArchive":"files.zip"}"#;
    let dir = folder("archive", &[("main.js", main), ("sea-config.json", config)]);
    std::fs::write(dir.join("files.zip"), include_bytes!("fixtures/sea/files.zip")).unwrap();
    prints(&run(Path::new("/"), build(&dir), &[]), "true x 0 3\n");
}

/// The texts are those of node_sea.cc, but for the last two.
#[test]
fn a_configuration_that_cannot_be_is_told_of() {
    let cases = [
        ("", "Cannot read single executable configuration from none.json: no such file or directory"),
        (r#"{"output":"app"}"#, r#""main" field of c.json is not a non-empty string"#),
        (r#"{"main":"main.js"}"#, r#""output" field of c.json is not a non-empty string"#),
        (r#"{"main":"main.js","output":"app","useVfs":1}"#, r#""useVfs" field of c.json is not a Boolean"#),
        (r#"{"main":"main.js","output":"app","assets":{"a":1}}"#, r#""assets" field of c.json is not a map of strings"#),
        (r#"{"main":"main.js","output":"app","assets":{"a":"none"}}"#, "Cannot read asset none: no such file or directory"),
        (r#"{"main":"none.js","output":"app"}"#, "Cannot read main script none.js:no such file or directory"),
        (r#"{"main":"main.js","output":"app","execArgv":[1]}"#, r#""execArgv" field of c.json is not an array of strings"#),
        (r#"{"main":"main.js","output":"app","execArgvExtension":"x"}"#, r#""execArgvExtension" field of c.json must be one of "none", "env", or "cli""#),
        (r#"{"main":"main.js","output":"app","mainFormat":"x"}"#, r#""mainFormat" field of c.json must be one of "commonjs" or "module""#),
        (r#"{"main":"main.js","output":"app","useVfs":true,"useCodeCache":true}"#, r#""useVfs" is not supported when "useCodeCache" is true"#),
        (r#"{"main":"main.js","output":"app","vfsArchive":"a.zip"}"#, r#""vfsArchive" requires "useVfs" to be true"#),
        (r#"{"main":"main.js","output":"app","useVfs":true,"vfsArchive":"main.js"}"#, "vfsArchive main.js is not a ZIP archive"),
        (r#"{"main":"main.js","output":"app","useSnapshot":true}"#, r#""useSnapshot" is not supported by Vela"#),
    ];
    for (config, expected) in cases {
        let dir = folder("wrong", &[("main.js", ""), ("c.json", config)]);
        let built = vela(&dir, &["--build-sea", if config.is_empty() { "none.json" } else { "c.json" }]);
        assert_eq!((text(&built.stdout), text(&built.stderr)), (String::new(), format!("{expected}\n")));
        assert_eq!(built.status.code(), Some(1));
        assert!(!dir.join("app").exists());
    }
}

const PROGRAM: &str = r#"
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { fork } from 'node:child_process';
import { createRequire } from 'node:module';
import { Worker } from 'node:worker_threads';
import dual from 'dual';
import { linked } from 'linked';
import config from './config.json' with { type: 'json' };
import { square, type Shape } from './shape.js';
import * as sea from 'vela:sea';

enum Color { Red, Green }
const shape: Shape = { side: 3 };
const require = createRequire(import.meta.url);
console.log(process.argv.slice(1), process.execArgv, sea.isSea(), sea.root, sea.getAsset('app/data/note.txt', 'utf8'));
console.log(dual, require('dual'), linked(), config.name, square(shape), Color[1]);
console.log((await import(`./lang/${process.argv[2]}.ts`)).hello, require('./old.cjs')('b'));
console.log(readFileSync(new URL('./data/note.txt', import.meta.url), 'utf8'), readdirSync(join(import.meta.dirname, 'views')));
console.log(new Error('x').stack!.split('\n')[1]);
await new Promise((done) => new Worker(new URL('./worker.ts', import.meta.url), { workerData: 4 }).on('message', console.log).on('exit', done));
await new Promise((done) => fork(join(import.meta.dirname, 'child.ts'), ['arg']).on('message', (message) => console.log(message)).on('exit', done));
"#;

/// Everything the program loads is found, however it is loaded, and nothing is read from where it was.
#[test]
fn a_program_is_compiled_with_all_it_loads() {
    let dir = folder("program", &[
        ("app/main.ts", PROGRAM),
        ("app/package.json", r#"{"type":"module"}"#),
        ("app/shape.ts", "export interface Shape { side: number }\nexport const square = (shape: Shape): number => shape.side ** 2;"),
        ("app/config.json", r#"{"name":"configured"}"#),
        ("app/lang/en.ts", "export const hello: string = 'hello';"),
        ("app/lang/fr.ts", "export const hello: string = 'bonjour';"),
        ("app/old.cjs", "module.exports = (name) => require(`./parts/${name}.cjs`) + require('fs').readFileSync(__dirname + '/old.txt', 'utf8');"),
        ("app/old.txt", " old"),
        ("app/parts/a.cjs", "module.exports = 'part a';"),
        ("app/parts/b.cjs", "module.exports = 'part b';"),
        ("app/data/note.txt", "a note"),
        ("app/views/one.html", ""),
        ("app/views/two.html", ""),
        ("app/worker.ts", "import { parentPort, workerData } from 'node:worker_threads'; import { square } from './shape.ts'; parentPort!.postMessage(square({ side: workerData as number }));"),
        ("app/child.ts", "process.send!([process.argv.slice(1), process.env.VELA_BE_VELA ?? null]);"),
        ("app/node_modules/dual/package.json", r#"{"name":"dual","exports":{"import":"./i.mjs","require":"./r.cjs"}}"#),
        ("app/node_modules/dual/i.mjs", "export default 'imported';"),
        ("app/node_modules/dual/r.cjs", "module.exports = 'required';"),
        ("packages/linked/package.json", r#"{"name":"linked","type":"module","main":"index.ts"}"#),
        ("packages/linked/index.ts", "import dep from 'dep'; export const linked = (): string => 'linked ' + dep;"),
        ("packages/linked/node_modules/dep/package.json", r#"{"main":"lib"}"#),
        ("packages/linked/node_modules/dep/lib/index.js", "module.exports = 'dep';"),
    ]);
    std::os::unix::fs::symlink("../../packages/linked", dir.join("app/node_modules/linked")).unwrap();
    let compiled = vela(&dir, &["build", "app/main.ts", "--output", "tool", "--include", "app/child.ts", "--node-options=--stack-trace-limit=4"]);
    assert_eq!(text(&compiled.stderr), "");
    assert_eq!(compiled.status.code(), Some(0));
    std::fs::remove_dir_all(dir.join("app")).unwrap();
    std::fs::remove_dir_all(dir.join("packages")).unwrap();
    prints(&run(Path::new("/"), dir.join("tool"), &["fr"]), "\
[ '/dev/null/vfs/0/app/main.ts', 'fr' ] [ '--stack-trace-limit=4' ] true /dev/null/vfs/0 a note
imported required linked dep configured 9 Green
bonjour part b old
a note [ 'one.html', 'two.html' ]
    at file:///dev/null/vfs/0/app/main.ts:20:13
16
[ [ '/dev/null/vfs/0/app/child.ts', 'arg' ], null ]
");
}

/// Of a program neither `NODE_OPTIONS` nor arguments that are `vela`'s own are `vela`'s.
/// With `--native` its loops are machine code before it runs: here none can be made then.
#[cfg(feature = "jit")]
#[test]
fn a_program_can_have_the_machine_code_of_its_loops() {
    let files = [
        ("main.ts", "import { sum } from './sum.ts';\nimport total from './total.cjs';\nconsole.log(sum(400000), total(400000));"),
        ("sum.ts", "export function sum(n: number): number { let s = 0; for (let i = 0; i < n; i++) s += i % 3; return s; }"),
        ("total.cjs", "module.exports = (n) => { let t = 0; while (n > 0) { t = (t + n) | 0; n -= 1; } return t; };"),
    ];
    let dir = folder("native", &files);
    let compiled = vela(&dir, &["build", "main.ts", "-o", "tool", "--native"]);
    assert!(compiled.status.success(), "{compiled:?}");
    let said = text(&compiled.stdout);
    assert!(said.contains(" loops as machine code, "), "{said}");
    for mode in ["0", "ahead", "hot"] {
        let output = Command::new(dir.join("tool")).env("VELA_JIT", mode).output().unwrap();
        prints(&output, "399999 -1604178624\n");
    }
}

/// With `--native=only` a program that is not all machine code is not built, and what has none is said.
#[cfg(feature = "jit")]
#[test]
fn a_program_that_is_not_all_machine_code_can_be_refused() {
    let dir = folder("only", &[("main.ts", "import './each.cjs';"), ("each.cjs", "exports.each = function* each() {\n  yield 1;\n};")]);
    let refused = vela(&dir, &["build", "main.ts", "-o", "tool", "--native=only"]);
    let said = text(&refused.stderr);
    assert!(!refused.status.success() && !dir.join("tool").exists(), "{refused:?}");
    assert!(said.contains("tool is not built") && said.contains("each.cjs:2"), "{said}");
    std::fs::write(dir.join("main.ts"), "import vm from 'node:vm'; vm.runInThisContext('1');").unwrap();
    let said = text(&vela(&dir, &["build", "main.ts", "-o", "tool", "--native=only"]).stderr);
    assert!(said.contains("it uses node:vm, which runs code made from text"), "{said}");
    std::fs::write(dir.join("main.ts"), "const body = process.argv[2]!;\nnew Function('x', body);").unwrap();
    let said = text(&vela(&dir, &["build", "main.ts", "-o", "tool", "--native=only"]).stderr);
    assert!(said.contains("warning: a function made from text at") && said.contains("main.ts:2:"), "{said}");
    // WebAssembly is no reason: the code of its modules is made with the rest.
    std::fs::write(dir.join("add.wasm"), b"\0asm\x01\0\0\0").unwrap();
    std::fs::write(dir.join("main.ts"), "import * as add from './add.wasm';\nconsole.log(add);").unwrap();
    let said = text(&vela(&dir, &["build", "main.ts", "-o", "tool", "--native=only"]).stderr);
    assert!(!said.contains("WebAssembly"), "{said}");
}

#[test]
fn a_program_has_its_command_line_and_environment_to_itself() {
    let main = "const { Worker, isMainThread } = require('worker_threads');
console.log(isMainThread, Error.stackTraceLimit, process.argv.slice(2), process.execArgv);
if (isMainThread) new Worker(__filename);";
    let dir = folder("alone", &[("main.js", main)]);
    // By its short name.
    let built = std::process::Command::new(env!("CARGO_BIN_EXE_velac")).arg("main.js").current_dir(&dir).output().unwrap();
    assert!(built.status.success(), "{built:?}");
    for options in ["--stack-trace-limit=3", "--no-such-option"] {
        let ran = Command::new(dir.join("main")).args(["run", "--version", "-e", "1"]).env("NODE_OPTIONS", options).output().unwrap();
        prints(&ran, "true 10 [ 'run', '--version', '-e', '1' ] []\nfalse 10 [] []\n");
    }
    let vela = Command::new(dir.join("main")).args(["-p", "1 + 1"]).env("VELA_BE_VELA", "1").output().unwrap();
    prints(&vela, "2\n");
}

/// The version a workspace's root names is the program's in the executable too.
#[test]
fn a_program_of_a_workspace_follows_the_node_its_root_names() {
    let dir = folder("workspace", &[
        ("package.json", r#"{"workspaces":["apps/*"],"engines":{"node":"<23"}}"#),
        ("apps/api/package.json", r#"{"name":"api"}"#),
        ("apps/api/main.js", "console.log(typeof require('buffer').SlowBuffer);"),
    ]);
    let compiled = vela(&dir, &["build", "apps/api/main.js", "-o", "tool"]);
    assert_eq!(text(&compiled.stderr), "");
    std::fs::remove_dir_all(dir.join("apps")).unwrap();
    std::fs::remove_file(dir.join("package.json")).unwrap();
    prints(&run(Path::new("/"), dir.join("tool"), &[]), "function\n");
}

#[test]
fn what_a_program_does_not_have_is_told_of_and_fails_where_it_is_loaded() {
    let main = "try { require('./gone'); } catch (error) { console.log(error.code); }\nconsole.log(require('vela:sea').isSea());";
    let dir = folder("gone", &[("main.js", main)]);
    let compiled = vela(&dir, &["build", "main.js"]);
    assert!(text(&compiled.stderr).contains("Cannot find module './gone'"), "{}", text(&compiled.stderr));
    assert_eq!(compiled.status.code(), Some(0));
    prints(&run(Path::new("/"), dir.join("main"), &[]), "MODULE_NOT_FOUND\ntrue\n");
}
