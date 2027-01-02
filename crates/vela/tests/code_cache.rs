//! Compiled code kept between runs: whatever the cache holds, a program does the same.
#![cfg(all(unix, feature = "node"))]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

struct Program {
    dir: PathBuf,
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Program {
    /// A main file and two modules: one of many functions, enough for a pack, and one whose
    /// functions nest, throw and show their text.
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("vela-code-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = Self { dir };
        let mut many = String::from("// h\u{e9}llo\n");
        for i in 0..400 {
            many += &format!(
                "exports.f{i} = function (a, b = {i}) {{ const inner = (x) => {{ const deep = () => x + a + b; return deep(); }}; if (a < 0) throw new RangeError('bad {i}'); return [inner(a), 'text {i}', `${{a}}-${{b}}`, /x{i}/g.test('x{i}'), 10n ** 20n].join(); }};\n"
            );
        }
        program.write("many.js", &many);
        program.write(
            "nest.js",
            "'use strict';\nclass Point { #x = 1; static made = 0; constructor(x) { this.#x = x; Point.made++; } get x() { return this.#x; } *each(n) { for (let i = 0; i < n; i++) yield i * this.#x; } async later() { await null; return this.#x; } }\nfunction outer(n) {\n  let count = 0;\n  return { up() { count += n; const twice = () => { const again = () => { count++; return count; }; return again() + again(); }; return twice(); }, fail() { const inner = () => { throw new Error('deep'); }; return inner(); } };\n}\nmodule.exports = { Point, outer, text: () => outer.toString().length + ':' + (function named(a) { return a; }) };\n",
        );
        program.write(
            "main.cjs",
            "const many = require('./many.js'); const { Point, outer, text } = require('./nest.js');
const from = Number(process.argv[2] ?? 0), out = [];
for (let i = from; i < from + 150; i++) out.push(many['f' + i](i), many['f' + i].toString().length);
const it = outer(from + 1); out.push(it.up(), it.up(), text(), [...new Point(3).each(4)], Point.made);
for (const f of [() => it.fail(), () => many['f' + from](-1)]) { try { f(); } catch (error) { out.push(error.stack); } }
if (from > 0) out.push(outer.call(null, 2).up.name, Object.getOwnPropertyNames(Point.prototype));
new Point(7).later().then((x) => { out.push(x); console.log(out.join('\\n')); if (from === 2) process.exit(3); });
",
        );
        program
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.dir.join(name), text).unwrap();
    }

    fn run(&self, cache: &str, from: u32) -> (Option<i32>, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_vela"))
            .arg(self.dir.join("main.cjs"))
            .arg(from.to_string())
            .env_remove("NODE_DISABLE_COMPILE_CACHE")
            .env("VELA_CODE_CACHE", cache)
            .output()
            .unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr))
    }

    /// Runs it with the cache, which must not show.
    fn check(&self, from: u32) {
        let plain = self.run("0", from);
        assert!(plain.1.contains("RangeError: bad") && plain.1.contains("nest.js:"), "{}", plain.1);
        assert_eq!(self.run(self.cache().to_str().unwrap(), from), plain, "from {from}");
    }

    /// A file in the cache last changed `days` ago.
    fn aged(&self, name: &str, days: u64) -> PathBuf {
        let path = self.cache().join(name);
        let file = std::fs::OpenOptions::new().append(true).create(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - DAY * days as u32).unwrap();
        path
    }

    fn cache(&self) -> PathBuf {
        self.dir.join("cache")
    }

    fn pack(&self) -> PathBuf {
        let files = std::fs::read_dir(self.cache()).unwrap().map(|file| file.unwrap().path());
        // The machine code beside it is not looked at here.
        let files: Vec<_> = files.filter(|file| file.extension().is_none_or(|extension| extension != "machine")).collect();
        assert_eq!(files.len(), 1, "{files:?}");
        files.into_iter().next().unwrap()
    }
}

fn bytes(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

#[test]
fn a_program_runs_the_same_from_its_pack() {
    let program = Program::new("same");
    program.check(0);
    let first = bytes(&program.pack());
    program.check(0);
    assert!(bytes(&program.pack()) == first, "a run with nothing new writes nothing");
    // Some functions are in the pack and some are not, inside ones that are among them.
    program.check(100);
    assert!(bytes(&program.pack()).len() > first.len(), "new functions are added");
    program.check(100);
    program.check(2);
    program.check(250);
}

#[test]
fn a_changed_file_is_compiled_again() {
    let program = Program::new("changed");
    program.check(0);
    let text = std::fs::read_to_string(program.dir.join("nest.js")).unwrap();
    program.write("nest.js", &text.replace("count += n", "count -= n"));
    program.check(0);
    program.check(0);
}

#[test]
fn a_damaged_pack_is_left_unread() {
    let program = Program::new("damaged");
    program.check(0);
    let good = bytes(&program.pack());
    let mut flipped = good.clone();
    let middle = flipped.len() / 2;
    flipped[middle] ^= 0x40;
    let mut other_build = good.clone();
    other_build[8] ^= 1;
    for bad in [&good[..good.len() / 2], &good[..10], &[], &flipped, &other_build] {
        std::fs::write(program.pack(), bad).unwrap();
        program.check(0);
        assert_eq!(bytes(&program.pack()).len(), good.len(), "it is replaced");
    }
}

#[test]
fn a_small_program_leaves_no_pack() {
    let program = Program::new("small");
    program.write("many.js", "for (let i = 0; i < 400; i++) exports['f' + i] = function (a) { if (a < 0) throw new RangeError('bad'); return a; };");
    program.check(0);
    assert!(!program.cache().exists());
}

#[test]
fn unused_packs_go_and_used_ones_stay() {
    let program = Program::new("unused");
    program.check(0);
    let own = program.pack();
    let code = bytes(&own);
    let name = own.file_name().unwrap().to_str().unwrap().to_owned();
    let [old, recent, part, other] =
        [("old.pack", 15), ("recent.pack", 13), ("old.1.part", 2), ("notes.txt", 99)].map(|(name, days)| program.aged(name, days));
    // Used today: nothing is looked at.
    program.check(0);
    assert!(old.exists() && part.exists());
    // Its own pack is kept whatever its age, and counts as used from now on.
    program.aged(&name, 40);
    program.check(0);
    assert!(!old.exists() && !part.exists());
    assert!(recent.exists() && other.exists());
    assert!(bytes(&own) == code);
    assert!(own.metadata().unwrap().modified().unwrap().elapsed().unwrap() < DAY);
}

#[test]
fn files_that_are_gone_leave_the_pack() {
    let program = Program::new("gone");
    let main = std::fs::read_to_string(program.dir.join("main.cjs")).unwrap();
    program.write("main.cjs", &format!("try {{ require('./extra.js'); }} catch {{}}\n{main}"));
    program.write("extra.js", "exports.extra = () => 1;");
    let extra = program.dir.join("extra.js").display().to_string();
    let has_extra = || bytes(&program.pack()).windows(extra.len()).any(|part| part == extra.as_bytes());
    program.check(0);
    assert!(has_extra());
    std::fs::remove_file(program.dir.join("extra.js")).unwrap();
    program.check(100);
    assert!(!has_extra());
}

#[test]
fn a_program_ended_by_a_signal_keeps_changed_files() {
    let program = Program::new("signal");
    program.check(0);
    let before = bytes(&program.pack());
    let text = std::fs::read_to_string(program.dir.join("many.js")).unwrap();
    program.write("many.js", &text.replace("'text ", "'changed "));
    let main = std::fs::read_to_string(program.dir.join("main.cjs")).unwrap();
    program.write("main.cjs", &format!("{main}\nif (process.argv[3]) setInterval(() => {{}}, 50);"));
    let mut server = Command::new(env!("CARGO_BIN_EXE_vela"))
        .arg(program.dir.join("main.cjs"))
        .args(["0", "stay"])
        .env_remove("NODE_DISABLE_COMPILE_CACHE")
        .env("VELA_CODE_CACHE", program.cache())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let saved = || {
        std::fs::read_dir(program.cache()).unwrap().all(|file| file.unwrap().path().extension().unwrap() == "pack")
            && bytes(&program.pack()) != before
    };
    while !saved() && start.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let written = saved();
    server.kill().unwrap();
    server.wait().unwrap();
    assert!(written);
    program.check(0);
}

/// A program of modules in a directory of its own, with one of many functions, enough for a
/// pack.
fn modules(name: &str, files: &[(&str, &str)]) -> Program {
    let dir = std::env::temp_dir().join(format!("vela-code-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let program = Program { dir: dir.canonicalize().unwrap() };
    let functions = (0..300).map(|i| {
        format!("export function p{i}(a, b) {{ let s = 0; for (let i = 0; i < a; i++) s += b * i + {i}; return {{ s, a: [a, b, s], t: `x${{s}}` }}; }}\n")
    });
    program.write("pad.mjs", &functions.collect::<String>());
    for (name, text) in files {
        program.write(name, text);
    }
    program
}

impl Program {
    fn run_file(&self, file: &str, cache: &str) -> String {
        self.run_with(file, &[("VELA_CODE_CACHE", cache)])
    }

    fn run_with(&self, file: &str, variables: &[(&str, &str)]) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_vela"))
            .arg(file)
            .current_dir(&self.dir)
            .env_remove("NODE_DISABLE_COMPILE_CACHE")
            .envs(variables.iter().copied())
            .output()
            .unwrap();
        format!("{:?}\n{}{}", out.status.code(), String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
    }

    /// What `file` prints, which is the same without the cache, with what is in it now, and
    /// with what that run left.
    fn same(&self, file: &str) -> String {
        let plain = self.run_file(file, "0");
        let cache = self.cache();
        for _ in 0..2 {
            assert_eq!(self.run_file(file, cache.to_str().unwrap()), plain, "{file}");
        }
        plain
    }
}

/// Live bindings, cycles, namespaces, top-level `await`, `import()`, `import.meta`,
/// `createRequire`, JSON and CommonJS modules, and stacks.
#[test]
fn modules_run_the_same_from_their_pack() {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kept-modules");
    let files: Vec<_> = std::fs::read_dir(from)
        .unwrap()
        .map(|file| file.unwrap().path())
        .map(|path| (path.file_name().unwrap().to_str().unwrap().to_owned(), std::fs::read_to_string(path).unwrap()))
        .collect();
    let files: Vec<_> = files.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
    let program = modules("modules", &files);
    let shown = program.same("main.mjs");
    assert!(shown.starts_with("Some(0)") && shown.contains("RangeError: deep"), "{shown}");
    let first = bytes(&program.pack());
    let has = |name: &str| first.windows(name.len()).any(|part| part == name.as_bytes());
    assert!(has("/main.mjs") && has("/live.mjs") && has("/lib.cjs"));
    program.same("main.mjs");
    assert!(bytes(&program.pack()) == first, "a run with nothing new writes nothing");
}

/// The code of a module says what each name it imports is, so it is made again when that
/// changes, though its own text did not.
#[test]
fn a_module_is_compiled_again_when_its_imports_change() {
    let main = "import './pad.mjs'; import { f, n } from './dep.mjs'; console.log(typeof f, n, typeof f === 'function' ? [1, 2].map(f) : f.p1.name, f(1));";
    let program = modules("imports", &[("main.mjs", main), ("s.mjs", "export function a() { return 'a'; } export function b() { return 'b'; }")]);
    for (dep, shown) in [
        ("export const f = (x) => x + 1; export let n = 1;", "function 1 [ 2, 3 ] 2"),
        ("export function f(x) { return x + 2; } export let n = 1;", "function 1 [ 3, 4 ] 3"),
        ("export { a as f, b as n } from './s.mjs';", "[Function: b] [ 'a', 'a' ] a"),
        ("export { b as f, b as n } from './s.mjs';", "[Function: b] [ 'b', 'b' ] b"),
        ("import * as f from './pad.mjs'; export { f }; export const n = 1;", "TypeError"),
        ("export const f = 1;", "main.mjs:1:33"),
    ] {
        program.write("dep.mjs", dep);
        let printed = program.same("main.mjs");
        assert!(printed.contains(shown), "{dep}: {printed}");
    }
}

/// How a file loads is its package's to say, and what decorators are its `tsconfig.json`'s.
#[test]
fn a_module_is_compiled_again_when_its_settings_change() {
    let program = modules(
        "settings",
        &[
            ("main.mjs", "import './pad.mjs'; import './kind.js';"),
            ("kind.js", "console.log(typeof module, this === undefined);"),
            ("main.ts", "import './pad.mjs'; const log: number[] = []; function dec(...args: any[]) { log.push(args.length); } class A { @dec m() {} } console.log(log, new A() instanceof A);"),
        ],
    );
    for (package, shown) in [(r#"{"type":"module"}"#, "undefined true"), (r#"{"type":"commonjs"}"#, "object false"), ("{}", "object false")] {
        program.write("package.json", package);
        assert!(program.same("main.mjs").contains(shown), "{package}");
    }
    for (legacy, shown) in [("false", "[ 2 ] true"), ("true", "[ 3 ] true")] {
        program.write("tsconfig.json", &format!(r#"{{"compilerOptions":{{"experimentalDecorators":{legacy}}}}}"#));
        assert!(program.same("main.ts").contains(shown), "{legacy}");
    }
}

/// A module's function that something assigned to stays what it became, whoever imports the
/// module after. The output is Node's.
#[test]
fn an_import_does_not_reset_a_function() {
    let program = modules(
        "reassigned",
        &[
            ("main.mjs", "import './pad.mjs'; import { f } from './f.mjs'; console.log(f(), f()); const m = await import('./f.mjs'); console.log(m.f(), f());"),
            ("f.mjs", "export function f() { f = () => 2; return 1; }"),
        ],
    );
    assert_eq!(program.same("main.mjs"), "Some(0)\n1 2\n2 2\n");
}

/// The files of the one directory in the compile cache `dir`.
fn entries(dir: &Path) -> Vec<PathBuf> {
    let list = |dir: &Path| {
        let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|file| file.unwrap().path()).collect();
        files.sort();
        files
    };
    let tags = list(dir);
    assert_eq!(tags.len(), 1, "{tags:?}");
    list(&tags[0])
}

/// Entries of a `NODE_COMPILE_CACHE` directory that are cut, changed, empty, another file's, or
/// changed with a header that says they are not: the program does not differ, and they are
/// written again.
#[test]
fn a_damaged_compile_cache_does_not_show() {
    let program = Program::new("directory");
    program.write("main.mjs", "import './main.cjs'; import { f } from './f.mjs'; console.log(f(1), f`a${1}`); try { f(-1); } catch (error) { console.log(error.stack); }");
    program.write("f.mjs", "export function f(x) { if (x < 0) throw new RangeError('less'); return typeof x === 'number' ? x + 1 : x.raw.join(); }");
    let dir = program.dir.join("node-cache");
    let run = || program.run_with("main.mjs", &[("NODE_COMPILE_CACHE", "node-cache")]);
    let plain = program.run_file("main.mjs", "0");
    assert!(plain.contains("RangeError: less") && plain.contains("a,"), "{plain}");
    assert_eq!(run(), plain);
    let good: Vec<(PathBuf, Vec<u8>)> = entries(&dir).into_iter().map(|path| (path.clone(), bytes(&path))).collect();
    assert!(good.len() >= 5, "{}", good.len());
    assert_eq!(run(), plain);
    let same = |what: &str| {
        for (path, whole) in &good {
            assert!(bytes(path) == *whole, "{what}: {} was written", path.display());
        }
    };
    same("nothing new");

    type Damage = fn(&[u8], &[u8]) -> Vec<u8>;
    let damages: [(&str, Damage); 7] = [
        ("empty", |_, _| Vec::new()),
        ("cut in its header", |whole, _| whole[..11].to_vec()),
        ("cut", |whole, _| whole[..whole.len() / 2].to_vec()),
        ("longer", |whole, _| [whole, b"more"].concat()),
        ("changed", |whole, _| changed(whole)),
        ("changed, with the right sum", |whole, _| summed(changed(whole))),
        ("another's code", |whole, other| summed([&whole[..20], &other[20..]].concat())),
    ];
    for (what, damage) in damages {
        for (at, (path, whole)) in good.iter().enumerate() {
            std::fs::write(path, damage(whole, &good[(at + 1) % good.len()].1)).unwrap();
        }
        assert_eq!(run(), plain, "{what}");
        assert_eq!(run(), plain, "{what}, again");
        for (path, whole) in &good {
            assert_eq!(bytes(path).len(), whole.len(), "{what}: {} is made again", path.display());
        }
    }
    assert_eq!(entries(&dir).len(), good.len(), "nothing else is left there");
}

fn changed(whole: &[u8]) -> Vec<u8> {
    let mut bytes = whole.to_vec();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0x55;
    bytes
}

/// `bytes` with the size and hash of its code in its header.
fn summed(mut bytes: Vec<u8>) -> Vec<u8> {
    let (size, sum) = (bytes.len() as u32 - 20, vela_sys::compress::zlib::crc32(0, &bytes[20..]));
    bytes[8..12].copy_from_slice(&size.to_ne_bytes());
    bytes[16..20].copy_from_slice(&sum.to_ne_bytes());
    bytes
}

/// A portable cache goes where its files go: they show their new places, and a template there
/// is not that of a file now at the old one. The output is Node's.
#[test]
fn a_portable_compile_cache_moves_with_its_files() {
    let program = modules("portable", &[]);
    let tag = "const tag = (strings) => strings; export const same = () => tag`a${1}b`; export const where = () => new Error('here').stack.split('\\n')[1].trim(); export const url = import.meta.url;";
    std::fs::create_dir_all(program.dir.join("old/lib")).unwrap();
    program.write("old/lib/tag.mjs", tag);
    program.write("old/lib/tag.cjs", "const tag = (strings) => strings; exports.same = () => tag`a${1}b`; exports.file = __filename;");
    let main = "import { createRequire } from 'node:module'; import * as a from './lib/tag.mjs'; const other = process.argv[2] ?? '../old/lib/tag.mjs'; const load = createRequire(import.meta.url);
const c = load('./lib/' + 'tag.cjs'); let b = {}, d = {}; try { b = await import(other); d = load(other.replace('mjs', 'cjs')); } catch (error) { console.log(error.code); }
console.log(a.same() === a.same(), a.same() === b.same?.(), c.same() === c.same(), c.same() === d.same?.()); const cut = (text) => text.replace(/^.*vela-code-portable-\\d+/, ''); console.log(cut(a.where()), cut(a.url), cut(c.file));";
    program.write("old/main.mjs", main);
    let run = |file: &str, dir: &str| program.run_with(file, &[("NODE_COMPILE_CACHE", dir), ("NODE_COMPILE_CACHE_PORTABLE", "1")]);
    let shown = |dir: &str, found: &str| format!("Some(0)\n{found}/{dir}/lib/tag.mjs:1:101) /{dir}/lib/tag.mjs /{dir}/lib/tag.cjs\n");
    assert_eq!(run("old/main.mjs", "old/cache"), shown("old", "true true true true\n"));
    let made = entries(&program.dir.join("old/cache"));
    let kept: Vec<_> = made.iter().map(|path| bytes(path)).collect();

    std::fs::rename(program.dir.join("old"), program.dir.join("new")).unwrap();
    std::fs::create_dir_all(program.dir.join("old/lib")).unwrap();
    program.write("old/lib/tag.mjs", tag);
    std::fs::copy(program.dir.join("new/lib/tag.cjs"), program.dir.join("old/lib/tag.cjs")).unwrap();
    for _ in 0..2 {
        assert_eq!(run("new/main.mjs", "new/cache"), shown("new", "true false true false\n"));
    }
    let moved: Vec<_> = entries(&program.dir.join("new/cache")).iter().map(|path| bytes(path)).collect();
    assert!(kept.iter().all(|one| moved.contains(one)), "what moved is used as it is");
}

/// A function that comes from the cache when it is first called makes the ones inside it anew each
/// time, though those were loaded before it. The expected output is Node's.
#[test]
fn a_kept_function_makes_new_functions_at_each_call() {
    let program = modules("fresh", &[
        ("make.mjs", "export function make(x) { function F() {} F.x = x; return F; }\nexport const arrow = (x) => { const f = () => 1; f.x = x; return f; };\n"),
        ("main.mjs", "import './pad.mjs';\nconst m = await import(['./make.mjs'][0]);\nconst [a, b, c, d] = [m.make(1), m.make(2), m.arrow(3), m.arrow(4)];\nconsole.log(a.x, b.x, c.x, d.x);"),
    ]);
    assert_eq!(program.same("main.mjs"), "Some(0)\n1 2 3 4\n");
}

/// A program whose argument says how long it works: `VELA_JIT_COUNT` tells how many functions had machine code.
struct Hot {
    dir: PathBuf,
}

impl Drop for Hot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Hot {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("vela-machine-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let hot = Self { dir };
        hot.write("i + 1");
        hot
    }

    fn write(&self, step: &str) {
        let functions: String = (0..40).map(|i| format!("function f{i}(a, b) {{ let t = {i}; for (let i = 0; i < a.length; i++) t = (t * 31 + a[i] + b) | 0; return g{i}(t) + b; }}\nfunction g{i}(x) {{ return x > 0 ? x - {i} : -x; }}\n")).collect();
        let calls: String = (0..40).map(|i| format!("  sum = (sum + f{i}(list, round)) | 0;\n")).collect();
        std::fs::write(self.dir.join("main.cjs"), format!("{functions}const list = Array.from({{ length: 50 }}, (_, i) => {step});\nlet sum = 0;\nfor (let round = 0; round < Number(process.argv[2]); round++) {{\n{calls}}}\nconsole.log(sum);\n")).unwrap();
    }

    fn cache(&self) -> PathBuf {
        self.dir.join("cache")
    }

    /// What it prints, and how many functions and loops had machine code.
    fn run(&self, rounds: u32, jit: &str) -> (String, usize) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vela"));
        command.arg(self.dir.join("main.cjs")).arg(rounds.to_string()).env_remove("NODE_DISABLE_COMPILE_CACHE").env("VELA_CODE_CACHE", self.cache()).env("VELA_JIT_COUNT", "1");
        if jit.is_empty() { command.env_remove("VELA_JIT") } else { command.env("VELA_JIT", jit) };
        let out = command.output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{said}");
        let count = said.lines().find_map(|line| line.strip_prefix("vela: ")?.strip_suffix(" functions and loops had machine code")?.parse().ok());
        (String::from_utf8_lossy(&out.stdout).into_owned(), count.unwrap_or_else(|| panic!("{said}")))
    }

    fn file(&self) -> Option<PathBuf> {
        std::fs::read_dir(self.cache()).ok()?.map(|file| file.unwrap().path()).find(|file| file.extension().is_some_and(|extension| extension == "machine"))
    }
}

/// The first run makes machine code, and the next begins with it.
#[test]
fn machine_code_is_there_for_the_next_run() {
    let hot = Hot::new("next");
    let short = hot.run(1, "0").0;
    assert_eq!(hot.run(1, ""), (short.clone(), 0), "it is over before anything is hot");
    assert!(hot.file().is_none());
    let long = hot.run(3000, "0").0;
    let (said, made) = hot.run(3000, "");
    assert!(said == long && made > 40, "{made}");
    let file = hot.file().expect("it is kept");
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o077, 0);
    }
    let (said, had) = hot.run(1, "");
    assert!(said == short && had > 40, "{had}");
    assert_eq!(hot.run(3000, "").0, long);
    // Another way to run uses none of it, and keeps none.
    let before = std::fs::read(&file).unwrap();
    assert_eq!(hot.run(1, "0"), (short.clone(), 0));
    assert_eq!(hot.run(50, "always").0, hot.run(50, "0").0);
    assert!(std::fs::read(&file).unwrap() == before);
    // Of a program that changed, the functions that are as they were still have theirs.
    hot.write("i * 2 - 7");
    let (said, had) = hot.run(1, "");
    assert!(said == hot.run(1, "0").0 && said != short && had > 40, "{had}");
}

/// Code is run as it is, so a file that is not what was written there is not used.
#[test]
fn machine_code_that_was_changed_is_not_run() {
    let hot = Hot::new("changed");
    let short = hot.run(1, "0").0;
    hot.run(3000, "");
    let file = hot.file().unwrap();
    let good = std::fs::read(&file).unwrap();
    let with = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut content = good.clone();
        change(&mut content);
        std::fs::write(&file, content).unwrap();
        hot.run(1, "")
    };
    assert!(with(&|_| {}).1 > 40);
    for at in [0, 15, 16, 31, 32, 40, good.len() / 2, good.len() - 1] {
        assert_eq!(with(&|content| content[at] ^= 1), (short.clone(), 0), "byte {at}");
    }
    for length in [0, 1, 16, 32, good.len() - 1] {
        assert_eq!(with(&|content| content.truncate(length)), (short.clone(), 0), "{length} bytes");
    }
    assert_eq!(with(&|content| content.extend(b"more")), (short.clone(), 0));
    // Where others can write, nothing is run. A longer run is right all the same.
    std::fs::write(&file, &good).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(hot.cache(), std::fs::Permissions::from_mode(0o777)).unwrap();
    assert_eq!(hot.run(1, ""), (short, 0));
    assert_eq!(hot.run(3000, "").0, hot.run(3000, "0").0);
    assert!(std::fs::read(&file).unwrap() == good);
}
