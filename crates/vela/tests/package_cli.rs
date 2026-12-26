#![cfg(all(unix, feature = "cli", feature = "node"))]

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::{Command, Output};

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("node_modules/.bin")).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("package.json"),
        r#"{"scripts":{
        "dev":"probe","check":"node probe.cjs","fail":"exit 42","app.ts":"exit 1"
    }}"#,
    )
    .unwrap();
    let file = root.join("probe.cjs");
    fs::write(&file, r#"#!/usr/bin/env node
console.log(process.versions.vela, process.env.npm_lifecycle_event || "-", JSON.stringify(process.argv.slice(2)));
"#).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    symlink("../../probe.cjs", root.join("node_modules/.bin/probe")).unwrap();
    dir
}

fn invoke(dir: &tempfile::TempDir, cmd: &str, args: &[&str]) -> Output {
    Command::new(cmd)
        .current_dir(dir.path().join("src"))
        .env("PATH", "/usr/bin:/bin")
        .env_remove("npm_lifecycle_event")
        .args(args)
        .output()
        .unwrap()
}

const VELA: &str = env!("CARGO_BIN_EXE_vela");

#[test]
fn scripts_and_local_bins_run_under_vela() {
    let dir = project();
    for (exe, prefix, event) in [
        (VELA, &["run", "dev", "--"][..], "dev"),
        (VELA, &["dev"], "dev"),
        (VELA, &["run", "check"], "check"),
        (VELA, &["x", "probe"], "-"),
        (env!("CARGO_BIN_EXE_velax"), &["probe"], "-"),
    ] {
        let mut args = prefix.to_vec();
        args.extend(["--version", "two words", "$(exit 1)"]);
        let out = invoke(&dir, exe, &args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(
            stdout.contains(&format!(
                r#" {event} ["--version","two words","$(exit 1)"]"#
            )),
            "{args:?}: {stdout}"
        );
        assert!(!stdout.starts_with("undefined"));
    }
}

#[test]
fn status_files_and_missing_commands() {
    let dir = project();
    assert_eq!(invoke(&dir, VELA, &["run", "fail"]).status.code(), Some(42));
    for args in [["x", "true"], ["x", "../probe.cjs"], ["run", "missing"]] {
        assert!(!invoke(&dir, VELA, &args).status.success());
    }
    fs::write(
        dir.path().join("src/app.ts"),
        r#"const F = (async function(){}).constructor;
const f = new F("x", "return x + 1");
f(41).then(console.log);"#,
    )
    .unwrap();
    let out = invoke(&dir, VELA, &["run", "app.ts"]);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8(out.stdout).unwrap().contains("42"));
}

#[test]
fn runtime_imports_and_package_resolution() {
    let project = project();
    let root = project.path();
    let platform = root.join("node_modules/@example/tool-arm64");
    fs::create_dir_all(&platform).unwrap();
    fs::write(
        platform.join("package.json"),
        r#"{"name":"@example/tool-arm64"}"#,
    )
    .unwrap();
    fs::write(
        root.join("src/plugin file.mjs"),
        r#"
import { basename } from "node:path";
export async function plugin(path) {
  const result = await Promise.resolve(basename(path));
  try { await Promise.reject("caught"); } catch (err) { return result + "-" + err; }
}
"#,
    )
    .unwrap();
    fs::write(root.join("src/main.mjs"), r#"
import { stdin, stdout } from "node:process";
import { createRequire } from "node:module";
const require = (() => createRequire(import.meta.url))();
const id = "events";
const pkg = "@example/tool-" + "arm64";
const url = import.meta.resolve(pkg + "/package.json");
const pluginURL = new URL("./plugin file.mjs", import.meta.url).href;
const {plugin} = await import(pluginURL);
const result = await plugin("/src/loaded");
console.log(stdin === process.stdin, stdout === process.stdout, typeof require(id), url.endsWith(pkg + "/package.json"), result);
"#).unwrap();
    let out = invoke(&project, VELA, &["main.mjs"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap().trim(),
        "true true function true loaded-caught"
    );
}

#[test]
fn spread_getter_and_proxy_descriptors() {
    let dir = project();
    let out = invoke(
        &dir,
        VELA,
        &[
            "-e",
            r#"
let reads = 0;
const target = { get sum() { reads++; return function(a,b){ return a+b+this.extra; }; } };
const p = new Proxy(target, { get(obj,k) { return obj[k]; } });
Object.defineProperty(p, "extra", { value: 3 });
Object.defineProperty(p, "answer", { get() { return this.sum(...[1,2]); } });
console.log(p.answer, reads, target.extra, Object.getOwnPropertyDescriptor(p, "extra").value);
"#,
        ],
    );
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), "6 1 3 3");
}

#[test]
fn runtime_required_files_import_node_builtins() {
    // A file a computed `require` loads is compiled at run time: its `import()` still
    // finds Node's modules, default exports included.
    let dir = project();
    let src = dir.path().join("src");
    fs::write(src.join("dep.mjs"), "import process from 'node:process'; export default typeof process.env;").unwrap();
    fs::write(src.join("inner.cjs"), "import('./dep.mjs').then((ns) => console.log('loaded', ns.default));").unwrap();
    fs::write(src.join("outer.cjs"), "const file = './inner.cjs'; require(file);").unwrap();
    let out = invoke(&dir, VELA, &["outer.cjs"]);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8(out.stdout).unwrap().contains("loaded object"));
}

#[test]
fn process_binding_has_constants() {
    let dir = project();
    fs::write(
        dir.path().join("src/binding.cjs"),
        r#"
const c = process.binding("constants");
let error = "";
try { process.binding("nope"); } catch (err) { error = err.message; }
console.log(c === process.binding("constants"), c.fs.O_CREAT === require("fs").constants.O_CREAT, c.os.errno.ENOENT, typeof c.zlib.Z_OK, error);
"#,
    )
    .unwrap();
    let out = invoke(&dir, VELA, &["binding.cjs"]);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8(out.stdout).unwrap().contains("true true 2 number No such module: nope"));
}

#[test]
fn files_loaded_at_runtime_share_one_program() {
    let dir = project();
    let src = dir.path().join("src");
    // Paths the compiler cannot see, so that these load while the program runs.
    fs::write(
        src.join("ping.cjs"),
        "const path = './pong.cjs'; const pong = require(path);
         exports.ping = n => n === 0 ? 'done' : pong.pong(n - 1);
         exports.twice = (f, x) => f(f(x));",
    )
    .unwrap();
    fs::write(
        src.join("pong.cjs"),
        "const path = './ping.cjs';
         exports.pong = n => n === 0 ? 'done' : require(path).ping(n - 1);
         exports.fail = function fail() { throw new Error('from pong'); };
         exports.steps = function* (n) { for (let i = 0; i < n; i++) yield i * 1.5; };
         exports.later = async function later(v) { await null; return v + 1n; };",
    )
    .unwrap();
    // `body` runs while the functions it calls are added after it.
    fs::write(
        src.join("body.cjs"),
        "const a = './ping.cjs', b = './pong.cjs';
         const ping = require(a), pong = require(b);
         let sum = 0;
         for (let i = 0; i < 500; i++) {
             const f = new Function('a', 'const list = [' + i + ', 2.5, \"s' + i + '\"]; try { if (a % 7 === 0) throw { a }; return list[0] + list.length; } catch (e) { return -e.a; }');
             sum += ping.twice(f, i);
         }
         let trace = '';
         try { pong.fail(); } catch (e) { trace = e.stack.split('\\n')[1].trim().split(' ')[1] + ' ' + /pong\\.cjs:3:\\d+/.test(e.stack); }
         pong.later(41n).then(v => console.log(ping.ping(200), sum, trace, [...pong.steps(3)].join(), v));",
    )
    .unwrap();
    fs::write(src.join("start.cjs"), "const path = './body.cjs'; require(path);").unwrap();
    let out = invoke(&dir, VELA, &["start.cjs"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(text.lines().next(), Some("done 90250 Object.fail true 0,1.5,3 42n"), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn functions_compile_when_first_called_in_files_with_imports() {
    let dir = project();
    let src = dir.path().join("src");
    // Compiled together, some of them before (the built-ins): each function left for later
    // has to find its own file's code.
    let calls: String = (0..40).map(|i| format!("export function f{i}(n) {{ const g = () => join('a', String(n + {i})); return g(); }}\n")).collect();
    fs::write(src.join("dep.mjs"), format!("import {{ join }} from 'node:path';\n{calls}")).unwrap();
    fs::write(
        src.join("lib.mjs"),
        "import { inspect } from 'node:util'; import * as dep from './dep.mjs'; import { EventEmitter } from 'node:events';
         export class Box extends EventEmitter { #v = 4; get v() { return this.#v; } show() { return inspect({ v: this.v }); } }
         export const all = () => Object.keys(dep).filter(k => k[0] === 'f').map(k => dep[k](1)).length + dep.f39(1);",
    )
    .unwrap();
    fs::write(src.join("bad.cjs"), "exports.never = () => { const inner = () => { let a; let a; }; };").unwrap();
    fs::write(
        src.join("start.cjs"),
        "const lib = './lib.mjs', bad = './bad.cjs';
         const { Box, all } = require(lib);
         let early = 'no error'; try { require(bad); } catch (e) { early = /already been declared/.test(e.message); }
         console.log(new Box().show(), all(), early);",
    )
    .unwrap();
    // All of it at once, what is usual, and as little as can be.
    for eager in ["1", "", "0"] {
        let out = Command::new(VELA).current_dir(&src).arg("start.cjs").env("VELA_EAGER", eager).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        let expected = format!("{{ v: 4 }} 40{} true", std::path::Path::new("a").join("40").display());
        assert_eq!(text.trim(), expected, "VELA_EAGER={eager}: {}", String::from_utf8_lossy(&out.stderr));
    }
}

/// The expected line is Node's.
#[test]
fn a_forked_child_that_exits_with_messages_unread_leaves_the_parent_running() {
    let dir = project();
    fs::write(
        dir.path().join("src/fork.cjs"),
        "if (process.argv[2] !== 'child') {
             const child = require('child_process').fork(__filename, ['child']);
             const seen = [];
             child.on('error', (e) => seen.push('event ' + e.code + ' ' + e.syscall));
             // More than a pipe holds, to a child that reads nothing.
             const big = 'x'.repeat(1_000_000);
             child.send(big);
             child.send(big, (e) => seen.push('callback ' + e?.code));
             child.on('exit', (code) => setTimeout(() => console.log(code, seen.join(', ')), 50));
         }",
    )
    .unwrap();
    let out = invoke(&dir, VELA, &["fork.cjs"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(text.lines().next(), Some("0 callback undefined"), "{}", String::from_utf8_lossy(&out.stderr));
}

/// What `vela main.cjs` prints, with `files` beside it.
#[track_caller]
fn printed(files: &[(&str, &str)]) -> String {
    let dir = project();
    let src = dir.path().join("src");
    for (name, text) in files {
        let path = src.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let out = invoke(&dir, VELA, &["main.cjs"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn required_files_keep_their_positions() {
    let text = printed(&[
        ("main.cjs", "const f = './' + 'lib.cjs'; console.log(require(f));"),
        (
            "lib.cjs",
            "#!/usr/bin/env node\nif (!module) return;\nconst at = (e) => /lib\\.cjs:(\\d+:\\d+)/.exec(e.stack)[1];\nmodule.exports = at(new Error('x')) + ' ' + /Object\\.<anonymous>/.test(new Error('y').stack);",
        ),
    ]);
    assert_eq!(text.trim(), "4:21 true");
}

#[test]
fn code_that_does_not_parse_at_runtime_is_a_syntax_error() {
    let text = printed(&[
        (
            "main.cjs",
            "const bad = './' + 'bad.cjs';
             for (const run of [() => eval('{'), () => new Function('a b', ''), () => require(bad)]) {
                 try { run(); } catch (e) { console.log(e instanceof SyntaxError, e.name, /bad\\.cjs:2\\n/.test(e.stack)); }
             }",
        ),
        ("bad.cjs", "let a;\nlet a;\n"),
    ]);
    assert_eq!(text, "true SyntaxError false\ntrue SyntaxError false\ntrue SyntaxError true\n");
}

#[test]
fn names_reexported_from_a_required_file_can_be_imported() {
    // What `react`'s index.js does.
    let text = printed(&[
        ("main.cjs", "import('./app.mjs');"),
        ("app.mjs", "import { useState } from 'reactish'; console.log(useState);"),
        ("node_modules/reactish/package.json", r#"{ "name": "reactish", "main": "index.js" }"#),
        ("node_modules/reactish/index.js", "if (process.env.NOPE) module.exports = require('./a.js'); else module.exports = require('./b.js');"),
        ("node_modules/reactish/a.js", "exports.useState = 'a';"),
        ("node_modules/reactish/b.js", "exports.useState = 'b';"),
    ]);
    assert_eq!(text.trim(), "b");
}

#[test]
fn a_large_entry_is_the_main_module() {
    let padding = "// padding\n".repeat(4000);
    let main = format!("{padding}console.log(require.main === module, module.id, module.parent, __filename === process.argv[1], /main\\.cjs:4001:\\d+/.test(new Error('x').stack));\nprocess.on('exit', () => console.log('exit'));");
    assert_eq!(printed(&[("main.cjs", &main)]), "true . null true true\nexit\n");
}

#[test]
fn errors_the_vm_finds_can_be_caught() {
    let text = printed(&[(
        "main.cjs",
        "const revoked = () => { const r = Proxy.revocable({}, {}); r.revoke(); return r.proxy; };
         for (const run of [
             () => Map.prototype.get.call({}, 1), () => new Proxy(1, {}), () => new Proxy({}, { get: 1 }).x,
             () => revoked().x, () => Object.keys(revoked()), () => Object.setPrototypeOf(Object.freeze({}), {}),
         ]) {
             try { run(); console.log('ran'); } catch (e) { console.log(e.name); }
         }",
    )]);
    assert_eq!(text, "TypeError\n".repeat(6));
}

/// npm links workspaces at the root, alongside dependencies hoisted out
/// of the app. Node with tsx resolves aliases relative to the app config.
#[test]
fn workspace_paths_and_hoisted_reexports() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for (path, source) in [
        ("package.json", r#"{"workspaces":["apps/*","packages/*"]}"#),
        ("apps/api/package.json", r#"{"type":"module","name":"api"}"#),
        ("apps/api/tsconfig.json", r#"{"compilerOptions":{
            "moduleResolution":"Bundler",
            "paths":{"~/*":["./src/*"],"~/lib/*":["./missing/*","./lib/*"],"~/exact":["./exact.ts"]}
        }}"#),
        ("apps/api/src/lib/x.ts", "export const n = 0;"),
        ("apps/api/lib/x.ts", "export const n = 42;"),
        ("apps/api/exact.ts", "export default 7;"),
        ("apps/api/src/nested/main.ts", r#"
            import { n } from "~/lib/x";
            import exact from "~/exact";
            import plugin from "dep/plugin";
            import { Client } from "data";
            console.log(n, exact, plugin, Client);"#),
        ("packages/data/package.json", r#"{"name":"data","main":"index.js"}"#),
        ("packages/data/index.js", "module.exports = {...require('.generated/client/default')};"),
        ("node_modules/.generated/client/default.js", "module.exports = {...require('.')};"),
        ("node_modules/.generated/client/index.js", "exports.Client = 'hoisted';"),
        ("node_modules/dep/plugin.js", "module.exports = 'deep';"),
    ] {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, source).unwrap();
    }
    symlink("../packages/data", root.join("node_modules/data")).unwrap();
    let run = || Command::new(VELA).current_dir(root).arg("apps/api/src/nested/main.ts").output().unwrap();
    let output = run();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.stdout, b"42 7 deep hoisted\n");

    // Extension probing must never bypass an explicit exports map.
    fs::write(root.join("node_modules/dep/package.json"), r#"{"exports":{"./plugin":null}}"#).unwrap();
    let denied = run();
    assert!(!denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stderr).contains("ERR_PACKAGE_PATH_NOT_EXPORTED"));
}

#[test]
fn inherited_paths_keep_the_declaring_configs_base() {
    let dir = project();
    fs::create_dir_all(dir.path().join("config/lib")).unwrap();
    fs::write(dir.path().join("config/lib/value.ts"), "export default 12;").unwrap();
    fs::write(dir.path().join("config/base.json"), r#"{"compilerOptions":{
        "baseUrl":"./lib", "paths":{"@value":["value"]}
    }}"#).unwrap();
    fs::create_dir(dir.path().join("src/node_modules")).unwrap();
    symlink("../config", dir.path().join("node_modules/tsconfig")).unwrap();
    fs::write(dir.path().join("config/node.json"), r#"{"extends":"./base"}"#).unwrap();
    fs::write(dir.path().join("src/tsconfig.json"), r#"{"extends":"tsconfig/node.json"}"#).unwrap();
    fs::write(dir.path().join("src/main.ts"),
        "import a from '@value'; import b from 'value'; console.log(a, b);").unwrap();
    let output = invoke(&dir, VELA, &["main.ts"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.stdout, b"12 12\n");
}

#[test]
fn util_named_encoders_match_the_default_export() {
    let dir = project();
    fs::write(dir.path().join("src/main.mjs"), "
        import util, { TextEncoder, TextDecoder } from 'util';
        console.log(TextEncoder === util.TextEncoder, TextDecoder === util.TextDecoder);
    ").unwrap();
    let output = invoke(&dir, VELA, &["main.mjs"]);
    assert_eq!(output.stdout, b"true true\n");
}

#[test]
fn inherited_config_origins_and_workspace_scopes() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("src/main.ts"), "import './a/main.ts'; import './b/main.ts';").unwrap();
    fs::write(root.join("base.json"), r#"{"compilerOptions":{"paths":{"@val":["./wrong"]}}}"#).unwrap();
    for name in ["a", "b"] {
        let base = root.join("src").join(name);
        fs::create_dir_all(base.join("cfg")).unwrap();
        fs::write(base.join("tsconfig.json"), "\u{feff}{/* 🐚 */\"extends\":[\"../../base\",\"./cfg/base.dev\",],}").unwrap();
        fs::write(base.join("cfg/base.dev.json"), r#"{"compilerOptions":{
          "paths":{"@val":["./value.ts"]}, // relative to this config
        }}"#).unwrap();
        fs::write(base.join("cfg/value.ts"), format!("export default '{name}'")).unwrap();
        fs::write(base.join("main.ts"), r#"import val from '@val';
            console.log(val, import.meta.resolve('@val').endsWith('/' + val + '/cfg/value.ts'));"#).unwrap();
    }
    let out = invoke(&dir, VELA, &["main.ts"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"a true\nb true\n");
}

#[test]
fn tsconfig_diagnostics_have_local_spans_and_respect_levels() {
    let dir = project();
    let root = dir.path().join("src");
    fs::write(root.join("main.ts"), "import './other.ts';").unwrap();
    fs::write(root.join("other.ts"), "export const x = 1;").unwrap();
    fs::write(root.join("tsconfig.json"), "{\n  \"extends\": \"./base\"\n}").unwrap();
    fs::write(root.join("base.json"), "{\n  /* é */ \"extends\": \"./tsconfig\",\n  \"compilerOptions\": {\"paths\": 1}\n}").unwrap();
    let out = invoke(&dir, VELA, &["run", "-D", "invalid-tsconfig", "main.ts"]);
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(!out.status.success(), "{err}");
    assert_eq!(err.matches("circular tsconfig").count(), 1, "{err}");
    assert!(err.contains("base.json:2:22"), "{err}");
    assert!(err.contains("base.json:3:32"), "{err}");
    let out = invoke(&dir, VELA, &["run", "-A", "all", "main.ts"]);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
}

#[test]
fn config_package_can_select_its_entry() {
    let dir = project();
    let package = dir.path().join("node_modules/@org/config");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("package.json"), r#"{"tsconfig":"./base.json"}"#).unwrap();
    fs::write(package.join("base.json"), r#"{"compilerOptions":{"paths":{"alias":["./value.ts"]}}}"#).unwrap();
    fs::write(package.join("value.ts"), "export default 42;").unwrap();
    fs::write(dir.path().join("src/tsconfig.json"), r#"{"extends":"@org/config"}"#).unwrap();
    fs::write(dir.path().join("src/main.ts"), "import v from 'alias'; console.log(v);").unwrap();
    let out = invoke(&dir, VELA, &["main.ts"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"42\n");
}

#[test]
fn node_resolution_probes_legacy_package_files_and_directories() {
    let dir = project();
    let dep = dir.path().join("node_modules/widgets");
    fs::create_dir_all(dep.join("icons")).unwrap();
    fs::write(dep.join("icons/index.js"), "exports.icon = 3").unwrap();
    fs::write(dep.join("plugin.js"), "module.exports = 4").unwrap();
    fs::write(dir.path().join("src/main.ts"), "import { icon } from 'widgets/icons'; import plugin from 'widgets/plugin'; console.log(icon, plugin)").unwrap();
    for mode in ["node", "Node10", "NodeNext"] {
        fs::write(dir.path().join("src/tsconfig.json"), format!(r#"{{"compilerOptions":{{"moduleResolution":"{mode}"}}}}"#)).unwrap();
        let out = invoke(&dir, VELA, &["main.ts"]);
        if mode == "NodeNext" {
            assert!(String::from_utf8_lossy(&out.stderr).contains("ERR_UNSUPPORTED_DIR_IMPORT"), "{out:?}");
        } else {
            assert_eq!(out.stdout, b"3 4\n", "{out:?}");
        }
    }
}

#[test]
fn relative_require_uses_package_main_before_index() {
    let dir = project();
    let package = dir.path().join("src/lib");
    fs::create_dir_all(package.join("configure")).unwrap();
    fs::write(package.join("package.json"), r#"{"main":"./entry.js"}"#).unwrap();
    fs::write(package.join("entry.js"), "module.exports = 42").unwrap();
    fs::write(package.join("index.js"), "module.exports = 0").unwrap();
    fs::write(package.join("configure/probe.js"), "module.exports = require('../')").unwrap();
    fs::write(dir.path().join("src/main.cjs"), r#"
        const path = './lib';
        console.log(require('./lib/configure/probe'), require(path), require.resolve(path).endsWith('/entry.js'));
    "#).unwrap();
    let out = invoke(&dir, VELA, &["main.cjs"]);
    assert_eq!(out.stdout, b"42 42 true\n", "{out:?}");
}

/// What Node 22 and 26 print too.
#[test]
fn require_remembers_what_it_found() {
    let dir = project();
    fs::write(dir.path().join("src/main.cjs"), include_str!("fixtures/resolved_files.cjs")).unwrap();
    let out = invoke(&dir, VELA, &["main.cjs"]);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "a/one.js e/x.js MODULE_NOT_FOUND d/index.js a/one.js a/one.js e/x.js e/y.js c/index.js d/index.js a/one.js s.js i.js MODULE_NOT_FOUND MODULE_NOT_FOUND a/one.js\n", "{out:?}");
}

#[test]
fn direct_eval_captures_commonjs_wrapper_bindings() {
    let dir = project();
    let root = dir.path().join("src");
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(root.join("nested/probe.cjs"), r#"
        module.exports = () => [
            eval(" __dirname ") === __dirname,
            eval("__filename") === __filename,
            eval("require")("./value") === 42,
            eval("module").exports === module.exports,
            eval("exports") === exports
        ].join(",");
    "#).unwrap();
    fs::write(root.join("nested/value.js"), "module.exports = 42;").unwrap();
    fs::write(root.join("main.cjs"), r#"
        const name = "./nested/probe.cjs";
        console.log(require(name)());
        const local = 39;
        console.log(eval("require('./nested/value')"), eval("local + 3"), eval("require.main === module"));
        function shadow(eval) { return eval("__dirname") }
        console.log(shadow(x => x), eval("__dirname") === __dirname);
        const old = globalThis.eval;
        globalThis.eval = x => x;
        console.log(eval("__filename"));
        globalThis.eval = old;
    "#).unwrap();
    let out = invoke(&dir, VELA, &["main.cjs"]);
    assert_eq!(out.stdout, b"true,true,true,true,true\n42 42 true\n__dirname true\n__filename\n", "{out:?}");
}

#[test]
fn bin_link_uses_the_consuming_workspace_target() {
    let dir = project();
    let package = dir.path().join("node_modules/cli");
    fs::create_dir_all(&package).unwrap();
    fs::write(dir.path().join("package.json"), r#"{"engines":{"node":"18.x"}}"#).unwrap();
    fs::write(package.join("package.json"), r#"{"engines":{"node":">=22"}}"#).unwrap();
    fs::write(package.join("cli.js"), "console.log(typeof Array.prototype.toSorted)").unwrap();
    symlink("../cli/cli.js", dir.path().join("node_modules/.bin/cli")).unwrap();
    let entry = "../node_modules/.bin/cli";
    assert_eq!(invoke(&dir, VELA, &[entry]).stdout, b"undefined\n");
    assert_eq!(invoke(&dir, VELA, &["--preserve-symlinks-main", entry]).stdout, b"undefined\n");
}

#[test]
fn a_package_that_names_no_target_has_its_workspaces() {
    let dir = project();
    let root = dir.path();
    for app in ["src", "apps/api", "apps/own"] {
        fs::create_dir_all(root.join(app)).unwrap();
        fs::write(root.join(app).join("main.cjs"), "console.log(typeof require('buffer').SlowBuffer)").unwrap();
    }
    fs::write(root.join("apps/api/package.json"), r#"{"name":"api"}"#).unwrap();
    fs::write(root.join("apps/own/package.json"), r#"{"engines":{"node":"26"}}"#).unwrap();
    let run = |entry: &str| String::from_utf8(invoke(&dir, VELA, &[entry]).stdout).unwrap();
    // A package.json above that is no workspace's says nothing of the packages below it.
    fs::write(root.join("package.json"), r#"{"engines":{"node":"<23"}}"#).unwrap();
    assert_eq!(run("../apps/api/main.cjs"), "undefined\n");
    fs::write(root.join("pnpm-workspace.yaml"), "packages: ['apps/*']\n").unwrap();
    assert_eq!(run("../apps/api/main.cjs"), "function\n");
    fs::remove_file(root.join("pnpm-workspace.yaml")).unwrap();
    fs::write(root.join("package.json"), r#"{"workspaces":["apps/*"],"engines":{"node":"<23"}}"#).unwrap();
    assert_eq!(run("../apps/api/main.cjs"), "function\n");
    assert_eq!(run("../apps/own/main.cjs"), "undefined\n");
}

#[test]
fn runtime_imports_use_the_entry_library_on_older_targets() {
    let dir = project();
    let root = dir.path().join("src");
    fs::write(root.join("main.cjs"), r#"
        const file = './load.cjs';
        require(file)().then(config => console.log(config.default.port, typeof Float16Array));
    "#).unwrap();
    fs::write(root.join("load.cjs"), r#"
        module.exports = async () => import(require('url').pathToFileURL(__dirname + '/config.cjs').href);
    "#).unwrap();
    fs::write(root.join("config.cjs"), "module.exports = { port: 9001 };").unwrap();
    let out = invoke(&dir, VELA, &["run", "--node", "22", "main.cjs"]);
    assert_eq!(out.stdout, b"9001 undefined\n", "{out:?}");
}
