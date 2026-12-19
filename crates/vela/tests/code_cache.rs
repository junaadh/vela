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
        let files: Vec<_> = std::fs::read_dir(self.cache()).unwrap().map(|file| file.unwrap().path()).collect();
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
    let has_extra = || bytes(&program.pack()).windows(8).any(|part| part == b"extra.js");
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
