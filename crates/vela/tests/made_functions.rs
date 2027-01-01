//! `new Function` with texts that are written out is compiled with the program in a build for
//! release or with machine code. Such an executable runs it with
//! code made from text refused, as with `--native=only`, and prints what Node prints without that.
//! A program that is given the option itself throws, as in Node.

use std::path::Path;
use std::process::{Command, Output};

/// What `--native=only` adds to an executable, which no program can be built with yet.
const REFUSING: &str = "--refuse-code-from-text";

fn run(dir: &Path, program: impl AsRef<std::ffi::OsStr>, args: &[&str]) -> Output {
    let mut command = Command::new(program);
    command.current_dir(dir).args(args).env_remove("NODE_OPTIONS").env("VELA_ERRORS", "node");
    command.output().unwrap()
}

/// A folder with `files`.
fn folder(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, content) in files {
        std::fs::write(dir.path().join(name), content).unwrap();
    }
    dir
}

/// Builds `main` in `dir` with `options` and runs it: whether it succeeded, and what it printed.
#[track_caller]
fn ran(dir: &Path, main: &str, options: &[&str]) -> (bool, String, String) {
    let args = [&["build", main, "-o", "app"], options].concat();
    let built = run(dir, env!("CARGO_BIN_EXE_vela"), &args);
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let ran = run(dir, dir.join("app"), &[]);
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (ran.status.success(), text(ran.stdout), text(ran.stderr))
}

/// What the executable of `main`, built with `options`, prints.
#[track_caller]
fn built_main(main: &str, files: &[(&str, &str)], options: &[&str]) -> String {
    let dir = folder(files);
    let (success, stdout, stderr) = ran(dir.path(), main, options);
    assert!(success, "{stderr}");
    stdout
}

#[track_caller]
fn built(files: &[(&str, &str)], options: &[&str]) -> String {
    built_main("main.mjs", files, options)
}

const CASES: &str = r#"const out = (...a) => console.log(...a);
const a = new Function('a', 'b', 'return a + b');
out('1', a(1, 2), a.name, a.length, String(a));
const one = Function('a, b = 1', 'return a + b');
out('2', one(1), one.length, one.name, String(one));
const g = new globalThis.Function('return this === globalThis');
out('3', g(), globalThis.Function('return typeof this')());
const secret = 1; let other = 2;
function inside() { const local = 3; return new Function('return typeof secret + typeof other + typeof local')(); }
out('4', inside());
const make = () => new Function('x', 'return x');
out('5', make() === make(), make()(7), make().prototype !== undefined, make() instanceof Function, Object.getPrototypeOf(make()) === Function.prototype);
const P = new Function('v', 'this.v = v');
out('6', new P(5).v, new P(1) instanceof P, P.prototype.constructor === P);
out('7', new Function('"use strict"; return this')(), new Function('return arguments.length')(1, 2, 3), new Function()(), String(new Function()));
try { out('8 before'); new Function('return ('); } catch (e) { out('8', e.name, e instanceof SyntaxError) }
try { new Function('a', '"use strict"; with (a) {}') } catch (e) { out('9', e.name) }
try { new Function('a) {', '}') } catch (e) { out('10', e.name) }
function neverRuns() { new Function('}{') }
out('11', typeof neverRuns, new Function('a', 'b', 'return a' + '+b')(2, 3), new Function(`a`, 'return a')(4));
out('12', new Function('return typeof require + typeof __filename')());
out('13', new Function('undeclared = 5; return globalThis.undeclared')());
const t = new Function('x', 'throw new Error("boom")');
try { t() } catch (e) { out('14', e.stack.split('\n').slice(0, 2).join('|').replace(/\(eval at (\S+) \(.*?:(\d+):(\d+)\)/, '(eval at $1 (F:$2:$3)')) }
function build() { return new Function('throw new TypeError("up")') }
class K { method() { return Function('throw 1, new Error("m")') } }
for (const f of [build(), new K().method()]) { try { f() } catch (e) { out('15', e.stack.split('\n')[1].trim().replace(/\(.*?:(\d+):(\d+)\), /, '(F:$1:$2), ')) } }
const F = Function;
out('16', new F('return 16')(), F('return 16')());
out('17', (true ? new Function('return 1') : 0)(), [new Function('return 2'), new Function('return 3')].map((f) => f()).join());
out('18', new Function('n', 'let s = 0; for (const x of [n, n]) s += x; return (() => s)()')(9));
async function later() { await 0; return new Function('return 19')(); }
out('19', await later());
"#;

/// Node 26's output of [CASES].
const NODE_CASES: &str = concat!(r#"1 3 anonymous 2 function anonymous(a,b
) {
return a + b
}
2 2 1 anonymous function anonymous(a, b = 1
) {
return a + b
}
3 true object
4 undefinedundefinedundefined
5 false 7 true true true
6 5 true true
7 undefined 3 undefined function anonymous(
) {

}
8 before
8 SyntaxError true
9 SyntaxError
10 SyntaxError
11 function 5 4
12 undefinedundefined
13 5
14 Error: boom|    at eval (eval at <anonymous> (F:23:11), <anonymous>:3:7)
15 at eval (F:25:27), <anonymous>:3:7)
15 at eval (F:26:29), <anonymous>:3:10)
16 16 16
17 1 2,3
18 18
19 19"#, "\n");

#[test]
fn made_functions_are_as_made_when_the_program_runs() {
    assert_eq!(built(&[("main.mjs", CASES)], &["--constant-options", REFUSING]), NODE_CASES);
}

#[cfg(feature = "jit")]
#[test]
fn made_functions_with_machine_code() {
    assert_eq!(built(&[("main.mjs", CASES)], &["--native", REFUSING]), NODE_CASES);
}

#[test]
fn a_replaced_or_shadowed_function_is_called_as_written() {
    let program = r#"const real = Function;
const order = [];
const f = () => new Function('return 1');
globalThis.Function = function (...a) { order.push(a.join()); return { a }; };
console.log(f().a, new globalThis.Function('x').a, Function('y').a, order);
globalThis.Function = real;
console.log(f()());
{ const Function = (x) => 'mine ' + x; console.log(Function('z')); }
const shadow = (Function) => new Function('return 2');
console.log(typeof shadow(class { constructor(s) { this.s = s } }), shadow(real)());
"#;
    let node = concat!(r#"[ 'return 1' ] [ 'x' ] [ 'y' ] [ 'return 1', 'x', 'y' ]
1
mine z
object 2"#, "\n");
    assert_eq!(built(&[("main.mjs", program)], &["--constant-options"]), node);
}

#[test]
fn a_made_function_says_in_its_stack_who_made_it() {
    let program = r#"const show = (f) => { try { f() } catch (e) { console.log(e.stack.split('\n')[1].trim().replace(/file:\/\/\/[^:]*\//g, '')) } };
const top = new Function('throw new Error("a")');
show(top);
function build() { return new Function('throw new Error("b")') }
show(build());
class K { method() { return Function('x', 'throw new Error("c")') } }
show(new K().method());
const obj = { run: () => new Function('\n  throw new Error("e")') };
show(obj.run());
export default function () { return new Function('throw new Error("f")') }
[1].forEach(function () { show(new Function('throw new Error("g")')) });
"#;
    let node = concat!(r#"at eval (eval at <anonymous> (main.mjs:2:13), <anonymous>:3:7)
at eval (eval at build (main.mjs:4:27), <anonymous>:3:7)
at eval (eval at method (main.mjs:6:29), <anonymous>:3:7)
at eval (eval at run (main.mjs:8:26), <anonymous>:4:9)
at eval (eval at <anonymous> (main.mjs:11:32), <anonymous>:3:7)"#, "\n");
    assert_eq!(built(&[("main.mjs", program)], &["--constant-options", REFUSING]), node);
}

#[test]
fn a_module_that_is_imported_has_its_functions_compiled() {
    let files = [
        ("main.mjs", "import { add } from './lib.ts';\nconsole.log(add(2, 3), String(add));\n"),
        ("lib.ts", "export const add = new Function('a', 'b', 'return a + b') as (a: number, b: number) => number;\n"),
    ];
    assert_eq!(built(&files, &["--constant-options", REFUSING]), "5 function anonymous(a,b\n) {\nreturn a + b\n}\n");
}

/// A `require`d file is kept by itself, and one an ES module imports is linked with it.
#[test]
fn commonjs_files_have_their_functions_compiled() {
    let dep = r#"const body = 'return x * 2';
const make = new Function('x', body);
exports.twice = make;
exports.text = String(make);
exports.build = function () { return Function('a', 'return a + "!"') };
exports.inner = () => new Function('return () => 1')().toString();
try { new Function('}{') } catch (e) { exports.bad = e.name }
// A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. 
"#;
    let required = r#"const d = require('./dep.cjs');
console.log(d.twice(4), d.build()('a'), d.text, d.inner(), d.bad);
console.log(new Function('return "entry"')());
try { new Function('throw new Error("top")')() } catch (e) { console.log(e.stack.split('\n')[1].trim().replace(/\/.*\//, '')) }
"#;
    assert_eq!(built_main("main.cjs", &[("main.cjs", required), ("dep.cjs", dep)], &["--constant-options", REFUSING]), concat!(r#"8 a! function anonymous(x
) {
return x * 2
} () => 1 SyntaxError
entry
at eval (eval at <anonymous> (main.cjs:4:7), <anonymous>:3:7)"#, "\n"));
    let imported = r#"import d from './dep.cjs';
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
console.log(d.twice(5), d.text, require('./dep.cjs').build()('b'));
"#;
    assert_eq!(built(&[("main.mjs", imported), ("dep.cjs", dep)], &["--constant-options", REFUSING]), concat!(r#"10 function anonymous(x
) {
return x * 2
} b!"#, "\n"));
}

#[cfg(feature = "jit")]
#[test]
fn commonjs_files_with_machine_code() {
    let files = [("main.cjs", r#"const d = require('./dep.cjs');
console.log(d.twice(4), d.build()('a'), d.text, d.inner(), d.bad);
console.log(new Function('return "entry"')());
try { new Function('throw new Error("top")')() } catch (e) { console.log(e.stack.split('\n')[1].trim().replace(/\/.*\//, '')) }
"#), ("dep.cjs", r#"const body = 'return x * 2';
const make = new Function('x', body);
exports.twice = make;
exports.text = String(make);
exports.build = function () { return Function('a', 'return a + "!"') };
exports.inner = () => new Function('return () => 1')().toString();
try { new Function('}{') } catch (e) { exports.bad = e.name }
// A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. A file of this length is compiled as its functions are called, unless it has such calls. 
"#)];
    assert_eq!(built_main("main.cjs", &files, &["--native", REFUSING]), concat!(r#"8 a! function anonymous(x
) {
return x * 2
} () => 1 SyntaxError
entry
at eval (eval at <anonymous> (main.cjs:4:7), <anonymous>:3:7)"#, "\n"));
}

const CONSTS: &str = r#"const head = 'return ';
const name = 'a';
const body = head + name;
const sum = `${body} + ${'b'}`;
const early = () => new Function(late);
try { early() } catch (e) { console.log(e.constructor.name) }
const late = 'return "late"';
console.log(new Function(name, 'b', sum)(1, 2), String(new Function(name, body)), early()());
try { new Function(never); const never = 'return 1' } catch (e) { console.log(e.name) }
{ const scoped = 'return "inner"'; console.log(new Function(scoped)()); }
"#;

#[test]
fn texts_of_consts_are_known() {
    assert_eq!(built(&[("main.mjs", CONSTS)], &["--constant-options", REFUSING]), concat!(r#"ReferenceError
3 function anonymous(a
) {
return a
} late
ReferenceError
inner"#, "\n"));
}

/// A `const` of a block is not the global of its name outside it.
#[test]
fn a_const_is_followed_in_its_scope_alone() {
    let program = "globalThis.elsewhere = 'return \"global\"';\n{ const elsewhere = 'return \"block\"'; console.log(new Function(elsewhere)()); }\nconsole.log(new Function(elsewhere)());\n";
    assert_eq!(built(&[("main.mjs", program)], &["--constant-options"]), "block\nglobal\n");
}

/// The program's own option is not the build's: nothing is compiled ahead, and the calls throw
/// where Node's do.
#[test]
fn the_option_given_to_the_program_refuses_written_texts() {
    let dir = folder(&[("main.mjs", CONSTS)]);
    let option = "--node-options=--disallow-code-generation-from-strings";
    let (status, stdout, stderr) = ran(dir.path(), "main.mjs", &["--constant-options", option]);
    assert_eq!((status, stdout.as_str()), (false, concat!(r#"ReferenceError"#, "\n")), "{stderr}");
    assert!(stderr.contains("EvalError: Code generation from strings disallowed") && stderr.contains("main.mjs:8:13"), "{stderr}");
}

#[test]
fn the_option_in_a_build_file_refuses_written_texts() {
    let manifest = r#"{ "name": "app", "type": "module", "vela": { "build": "./build.ts" } }"#;
    let program = "try { new Function('return 1')() } catch (e) { console.log(e.name) }\n";
    for (options, said) in [("", "ran\n"), ("nodeOptions: '--disallow-code-generation-from-strings'", "EvalError\n")] {
        let build = format!("import {{ defineBuild }} from 'vela:build';\nexport default defineBuild({{ executables: {{ app: {{ main: 'main.mjs', output: 'app', {options} }} }} }});\n");
        let program = program.replace("new Function('return 1')()", "console.log(new Function('return \"ran\"')())");
        let dir = folder(&[("package.json", manifest), ("build.ts", &build), ("main.mjs", &program)]);
        let built = run(dir.path(), env!("CARGO_BIN_EXE_vela"), &["build", "--release"]);
        assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
        let ran = run(dir.path(), dir.path().join("app"), &[]);
        assert_eq!(String::from_utf8_lossy(&ran.stdout), said);
    }
}

/// The places the warnings of `--native=only` name, as file, line and column.
#[cfg(feature = "jit")]
#[track_caller]
fn told(files: &[(&str, &str)], options: &[&str]) -> Vec<String> {
    let dir = folder(files);
    let args = [&["build", "main.mjs", "-o", "app", "--native=only"], options].concat();
    let built = run(dir.path(), env!("CARGO_BIN_EXE_vela"), &args);
    let stderr = String::from_utf8_lossy(&built.stderr).into_owned();
    stderr
        .lines()
        .filter_map(|line| line.strip_prefix("warning: a ")?.split_once(" at ")?.1.rsplit_once('/'))
        .filter_map(|(_, place)| place.split_once(' ').map(|(place, _)| place.to_owned()))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// What is left to the run is told, and a text that is wrong is not: it throws the same.
#[cfg(feature = "jit")]
#[test]
fn only_tells_of_the_calls_that_are_not_compiled() {
    let program = "import c from './c.cjs';\ntry { new Function('}{') } catch {}\nnew Function('return new Function(\"\")');\nlet body = 'return 1';\nnew Function(body);\nnew Function('return 2');\nc();\n";
    let files = [
        ("main.mjs", program),
        ("c.cjs", "module.exports = () => new Function('return 3')();\nmodule.exports.load = () => import('node:fs');\n"),
    ];
    assert_eq!(told(&files, &[]), ["c.cjs:1:24", "main.mjs:3:1", "main.mjs:5:1"]);
}

#[cfg(feature = "jit")]
#[test]
fn only_tells_of_every_call_of_a_program_given_the_option() {
    let option = "--node-options=--disallow-code-generation-from-strings";
    assert_eq!(told(&[("main.mjs", "new Function('return 1');\n")], &[option]), ["main.mjs:1:1"]);
}

#[cfg(feature = "jit")]
#[test]
fn only_tells_of_function_reached_another_way() {
    let program = "Function.call(null, 'return 1');\nReflect.construct(Function, ['return 1']);\nFunction.apply(null, ['return 1']);\n";
    assert_eq!(told(&[("main.mjs", program)], &[]), ["main.mjs:1:1", "main.mjs:2:19", "main.mjs:3:1"]);
}
