//! `vela build --no-runtime`: what a file exports, as a library for C (docs/bare.md).
#![cfg(all(unix, feature = "cli", feature = "node"))]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bare")
}

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("bare").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn vela(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vela")).args(args).current_dir(dir).env("NO_COLOR", "1").output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn cc(dir: &Path, args: &[&str]) {
    let output = Command::new("cc").args(args).current_dir(dir).output().unwrap();
    assert!(output.status.success(), "{args:?}: {}", text(&output.stderr));
}

/// The bits of what each function gives for the same inputs, run by Vela and as C; `cases.txt` is what Node
/// prints for `cases.mjs`.
#[test]
fn a_function_gives_in_c_what_it_gives_in_node() {
    let dir = folder("same");
    for name in ["kernels.ts", "helper.ts", "cases.mjs", "driver.c"] {
        std::fs::copy(fixtures().join(name), dir.join(name)).unwrap();
    }
    let expected = std::fs::read_to_string(fixtures().join("cases.txt")).unwrap();
    let run = vela(&dir, &["cases.mjs", "inputs.txt"]);
    assert!(run.status.success(), "{run:?}");
    assert!(text(&run.stdout) == expected, "Vela gives something else than Node");

    let made = vela(&dir, &["build", "kernels.ts", "--no-runtime"]);
    assert!(made.status.success(), "{}", text(&made.stderr));
    cc(&dir, &["driver.c", "libkernels.a", "-lm", "-o", "static"]);
    // And without the optimizer, told of every step that C does not define.
    assert!(vela(&dir, &["build", "kernels.ts", "--no-runtime", "-o", "program.c"]).status.success());
    cc(&dir, &["-I.", "-fsanitize=undefined", "-fno-sanitize-recover=undefined", "-ffp-contract=off", "program.c", "driver.c", "-lm", "-o", "checked"]);
    for program in ["static", "checked"] {
        let output = Command::new(dir.join(program)).arg("inputs.txt").current_dir(&dir).output().unwrap();
        assert!(output.status.success(), "{program}: {}", text(&output.stderr));
        for (at, (c, node)) in text(&output.stdout).lines().zip(expected.lines()).enumerate() {
            assert_eq!(c, node, "{program}, line {}", at + 1);
        }
        assert_eq!(text(&output.stdout).lines().count(), expected.lines().count(), "{program}");
    }
}

/// The functions of `Math`, over many numbers; `maths.txt` is what Node prints on a Mac with an ARM processor, and
/// elsewhere its last bits are others, as are Vela's.
#[test]
fn the_functions_of_math_give_the_same_to_the_last_bit() {
    let dir = folder("maths");
    for name in ["maths.ts", "maths.mjs", "maths.c"] {
        std::fs::copy(fixtures().join(name), dir.join(name)).unwrap();
    }
    let run = vela(&dir, &["maths.mjs"]);
    assert!(run.status.success(), "{run:?}");
    let expected = text(&run.stdout);
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        assert_eq!(expected, std::fs::read_to_string(fixtures().join("maths.txt")).unwrap());
    }
    let made = vela(&dir, &["build", "maths.ts", "--no-runtime"]);
    assert!(made.status.success(), "{}", text(&made.stderr));
    cc(&dir, &["maths.c", "libmaths.a", "-lm", "-o", "maths"]);
    assert_eq!(text(&Command::new(dir.join("maths")).output().unwrap().stdout), expected);
    assert!(vela(&dir, &["build", "maths.ts", "--no-runtime", "-o", "made/program.c"]).status.success());
    std::fs::copy(dir.join("maths.h"), dir.join("made/maths.h")).unwrap();
    let checked = ["-Imade", "-std=c11", "-Wall", "-Wextra", "-Werror", "-fsanitize=undefined", "-fno-sanitize-recover=undefined", "-ffp-contract=off"];
    cc(&dir, &[&checked[..], &["made/program.c", "maths.c", "-lm", "-o", "checked"]].concat());
    let output = Command::new(dir.join("checked")).output().unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
    // Where there is no system, all is its own: nothing is asked of a library of C.
    cc(&dir, &["-std=c11", "-O2", "-ffreestanding", "-fno-stack-protector", "-ffp-contract=off", "-fno-math-errno", "-c", "made/program.c", "-o", "alone.o"]);
    let names = Command::new("nm").args(["-u", "alone.o"]).current_dir(&dir).output().unwrap();
    assert_eq!(text(&names.stdout).split_whitespace().filter(|name| *name != "U" && *name != "_GLOBAL_OFFSET_TABLE_").collect::<Vec<_>>(), Vec::<&str>::new());
}

/// Bigints of 64 bits; `big.txt` is what Node prints. What these do not hold stops the program.
#[test]
fn bigints_of_64_bits_give_the_same() {
    let dir = folder("big");
    for name in ["big.ts", "big.mjs", "big.c"] {
        std::fs::copy(fixtures().join(name), dir.join(name)).unwrap();
    }
    let expected = std::fs::read_to_string(fixtures().join("big.txt")).unwrap();
    assert_eq!(text(&vela(&dir, &["big.mjs"]).stdout), expected);
    let made = vela(&dir, &["build", "big.ts", "--no-runtime"]);
    assert!(made.status.success(), "{}", text(&made.stderr));
    cc(&dir, &["-Wall", "-Wextra", "-Werror", "big.c", "libbig.a", "-o", "big"]);
    assert_eq!(text(&Command::new(dir.join("big")).output().unwrap().stdout), expected);
    for which in 0..7 {
        let output = Command::new(dir.join("big")).arg(which.to_string()).output().unwrap();
        assert!(output.status.code().is_none() && output.stdout.is_empty(), "{which}: {output:?}");
    }
    assert!(vela(&dir, &["build", "big.ts", "--no-runtime", "-o", "made/program.c"]).status.success());
    std::fs::copy(dir.join("big.h"), dir.join("made/big.h")).unwrap();
    cc(&dir, &["-Imade", "-fsanitize=undefined", "-fno-sanitize-recover=undefined", "-ffp-contract=off", "made/program.c", "big.c", "-o", "checked"]);
    let output = Command::new(dir.join("checked")).output().unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

/// Loops over arrays in objects whose other fields change, or may; `lists.txt` is what Node prints.
#[test]
fn loops_see_what_changes_in_objects() {
    let dir = folder("lists");
    for name in ["lists.ts", "lists.mjs", "lists.c"] {
        std::fs::copy(fixtures().join(name), dir.join(name)).unwrap();
    }
    let expected = std::fs::read_to_string(fixtures().join("lists.txt")).unwrap();
    assert_eq!(text(&vela(&dir, &["lists.mjs"]).stdout), expected);
    let made = vela(&dir, &["build", "lists.ts", "--no-runtime"]);
    assert!(made.status.success(), "{}", text(&made.stderr));
    cc(&dir, &["lists.c", "liblists.a", "-lm", "-o", "lists"]);
    assert_eq!(text(&Command::new(dir.join("lists")).output().unwrap().stdout), expected);
}

/// Loops over what there is, objects taken apart, tables with what is in them, and parts of arrays; `words.txt` is what
/// Node prints.
#[test]
fn what_is_said_in_a_few_words_gives_the_same() {
    let dir = folder("words");
    for name in ["words.ts", "words.mjs", "words.c"] {
        std::fs::copy(fixtures().join(name), dir.join(name)).unwrap();
    }
    let expected = std::fs::read_to_string(fixtures().join("words.txt")).unwrap();
    assert_eq!(text(&vela(&dir, &["words.mjs"]).stdout), expected);
    let made = vela(&dir, &["build", "words.ts", "--no-runtime"]);
    assert!(made.status.success(), "{}", text(&made.stderr));
    cc(&dir, &["words.c", "libwords.a", "-lm", "-o", "words"]);
    assert_eq!(text(&Command::new(dir.join("words")).output().unwrap().stdout), expected);
    assert!(vela(&dir, &["build", "words.ts", "--no-runtime", "-o", "made/program.c"]).status.success());
    std::fs::copy(dir.join("words.h"), dir.join("made/words.h")).unwrap();
    cc(&dir, &["-Imade", "-Wall", "-Wextra", "-Werror", "-fsanitize=undefined", "-fno-sanitize-recover=undefined", "-ffp-contract=off", "made/program.c", "words.c", "-lm", "-o", "checked"]);
    assert_eq!(text(&Command::new(dir.join("checked")).output().unwrap().stdout), expected);
}

/// Objects, in tables and in one another, with methods and under two names; `objects.txt` is what Node prints.
#[test]
fn objects_are_structures_of_c() {
    let dir = folder("objects");
    for name in ["objects.ts", "point.ts", "objects.mjs", "objects.c"] {
        std::fs::copy(fixtures().join(name), dir.join(name)).unwrap();
    }
    let expected = std::fs::read_to_string(fixtures().join("objects.txt")).unwrap();
    assert_eq!(text(&vela(&dir, &["objects.mjs"]).stdout), expected);
    let made = vela(&dir, &["build", "objects.ts", "--no-runtime"]);
    assert!(made.status.success(), "{}", text(&made.stderr));
    cc(&dir, &["objects.c", "libobjects.a", "-lm", "-o", "objects"]);
    assert_eq!(text(&Command::new(dir.join("objects")).output().unwrap().stdout), expected);
    assert!(vela(&dir, &["build", "objects.ts", "--no-runtime", "-o", "made/program.c"]).status.success());
    cc(&dir, &["-I.", "-fsanitize=undefined", "-fno-sanitize-recover=undefined", "-ffp-contract=off", "made/program.c", "objects.c", "-lm", "-o", "checked"]);
    assert_eq!(text(&Command::new(dir.join("checked")).output().unwrap().stdout), expected);

    // JavaScript would throw for an object that is not there.
    std::fs::write(dir.join("there.ts"), "import { objects } from 'vela:ffi';\nclass A { x = 5; }\nconst all = objects(A, 4);\nexport function at(i: number): number { return all[i]!.x; }\n").unwrap();
    std::fs::write(dir.join("there.c"), "#include \"there.h\"\n#include <stdlib.h>\nint main(int n, char **v) { return (int)at(atof(v[1])); }\n").unwrap();
    assert!(vela(&dir, &["build", "there.ts", "--no-runtime"]).status.success());
    cc(&dir, &["there.c", "libthere.a", "-lm", "-o", "there"]);
    assert_eq!(Command::new(dir.join("there")).arg("3").status().unwrap().code(), Some(5));
    for none in ["4", "-1", "1.5"] {
        assert_eq!(Command::new(dir.join("there")).arg(none).status().unwrap().code(), None, "it stops at {none}");
    }
}

/// What the library needs of others: functions of C's mathematics at most.
#[test]
fn nothing_of_vela_is_in_it() {
    let dir = folder("nothing");
    std::fs::write(dir.join("mean.ts"), "export function mean(values: Float64Array): number { let total = 0; for (let i = 0; i < values.length; i++) total += values[i]!; return total / values.length; }").unwrap();
    let made = vela(&dir, &["build", "mean.ts", "--no-runtime", "-o", "out/mean.o"]);
    assert!(made.status.success(), "{made:?}");
    let undefined = Command::new("nm").arg("-u").arg(dir.join("out/mean.o")).output().unwrap();
    // On Linux what can be in a shared library says so.
    assert_eq!(text(&undefined.stdout).replace("U _GLOBAL_OFFSET_TABLE_", "").trim(), "");
    let header = std::fs::read_to_string(dir.join("out/mean.h")).unwrap();
    assert!(header.contains("double mean(const double *values, size_t values_length);"), "{header}");
}

#[test]
fn what_needs_a_runtime_is_refused_with_its_place() {
    let dir = folder("refused");
    let types = "import type { i32, f32, i64 } from 'vela:ffi';\n";
    for (code, said) in [
        ("export function f(a: any): number { return 1; }", "a value of any type needs a runtime"),
        ("export function f(a: number[]): number { return 1; }", "an array that grows needs a runtime"),
        ("export function f(a: string): number { return 1; }", "a string needs a runtime"),
        ("export function f(a): number { return 1; }", "the type of a is not said"),
        ("export function f(a: number) { return 1; }", "what f returns is not said"),
        ("export async function f(a: number): number { return 1; }", "a function that waits needs a runtime"),
        ("export function f(a: number): number { console.log(a); return a; }", "console.log needs a runtime"),
        ("export function f(a: number): number { const o = { a }; return o.a; }", "an object that is not of a class needs a runtime"),
        ("export function f(a: number): number { throw a; }", "errors need a runtime"),
        ("export function f(a: number): number { return a * Math.random(); }", "Math.random is not there without a runtime"),
        ("export function f(a: number): i32 { return a; }", "this number may not be an i32"),
        ("export function f(a: i32): i32 { return a + 1; }", "say how it is made one: (...) | 0"),
        ("export function f(a: f32): f32 { return a * 2; }", "this number may not be an f32"),
        ("export function f(a: number): number { if (a > 1) return 1; }", "a way through the function ends without a return"),
        ("export function f(a: number): number { const b = c; const c = 1; return b; }", "c is used before its declaration"),
        ("export function f(a: number): number { return g(a); }", "g is no function of this program"),
        ("export function f(a: bigint): number { return 1; }", "a bigint of any size needs a runtime"),
        ("export function f(a: i64): i64 { return a * 2n + 1n; }", "say how it is made one: BigInt.asIntN(64, ...)"),
        ("export function f(a: i64): boolean { return a + 1n > a; }", "a bigint here may be more than 64 bits hold"),
        ("export function f(a: i64): i64 { return a >> a; }", "a shift by less than 0 goes the other way"),
        ("export function f(a: i64, b: i32): i64 { return a + b; }", "a bigint and a number are not mixed"),
        ("export function f(a: i64): number { return a; }", "say that it is made one: Number(...)"),
        ("export function f(a: number): i64 { return BigInt(a); }", "this number may be a fraction, of which there is no bigint"),
        ("export function f(a: i64): i64 { let b = 0n; b += a; return b; }", "the type of b is not said"),
        ("export function f(a: i64): i64 { return a >>> 1n; }", "bigints have no >>>"),
        ("export function floor(a: number): number { return a; }", "C cannot have a function named floor"),
        ("import { register } from 'vela:ffi'; const R = register<number>(1); export function f(): number { return 1; }", "a register is one of the whole types"),
        ("import { register } from 'vela:ffi'; const R = register<i32>(4); export function f(a: number): void { R.value = a; }", "this number may not be an i32"),
        ("import { shared } from 'vela:ffi'; export function f(): void { const a = shared<i32>(0); a.value = 1; }", "what is shared is there for all"),
        ("import { shared } from 'vela:ffi'; const a = shared<number>(0); export function f(): number { return a.value; }", "shared has one of the whole types"),
        ("declare function floor(a: number): number; export function f(a: number): number { return floor(a); }", "C cannot have a function named floor"),
        ("import { bytes } from 'vela:ffi'; export function f(): number { return bytes('a') + 1; }", "an array has a name here"),
        ("export function f(): number { const a = [1, 2]; return a[0]!; }", "say what it has: new Float64Array([1, 2, 3])"),
        ("export function f(a: number): number { const b = [a, ...[a]]; return 1; }", "an array that grows needs a runtime"),
        ("export function f(a: Float64Array): number { const [b, ...c] = a; return b!; }", "taking an object apart needs a runtime"),
        ("export function f(a: number): number { for (const b of a) return b; return 1; }", "this is no typed array"),
        ("const a = new Float64Array([1, Math.sin(1)]); export function f(): number { return a[0]!; }", "nothing runs when a program starts"),
        ("const a = new Float64Array([1, 2]); const b = a[0]!; export function f(): number { a[0] = 5; return b; }", "can change while the program runs"),
        ("class A { x = Math.sin(1); } const a = new A(); export function f(): number { return a.x; }", "what A has at first is made by code"),
        ("class A { x = 0; } class B { x = 0; } export function f(): number { const a = [new A(), new B()]; return 1; }", "the objects of a table are all of one class"),
        ("class A { x = 0; } export function f(a: readonly A[]): number { const b = a.subarray(1); return 1; }", "a part of a table is a new array"),
        ("export function main(a: i32): i32 { return a; }", "main is where a program starts"),
        ("class A { x = 0; } export function f(): A { const a = new A(); return a; }", "an object that is returned has to be kept somewhere"),
        ("class A { x = 0; } export function f(a: A, b: A): void { let c = a; c = b; }", "an object has one name here"),
        ("class A { x: i32 = 0; } export function f(a: A): void { a.x = a.x + 1; }", "this number may not be an i32"),
        ("class A { x = 0; } export function f(a: A): number { return a.y; }", "A has no field y"),
        ("class A { x = 0; } export function f(a: A): void { a.g(); }", "A has no method g"),
        ("class A { x: number; } export function f(a: A): number { return a.x; }", "x has no value at first"),
        ("class A { x = 0; } class B extends A {} export function f(a: B): number { return 1; }", "a class that extends another needs a runtime"),
        ("class A { x = 0; constructor(x: number) { this.x = x; } } const a = new A(1); export function f(): number { return a.x; }", "an object outside functions is one of a class without a constructor"),
        ("class A { x = 0; } export function f(a: readonly A[], b: A): void { a[0] = b; }", "a table always has the same objects"),
        ("export function f(a: number): number { switch (a) { case g(): return 1; default: return 2; } } function g(): number { return 1; }", "a case here is a number that is known"),
        ("export function f(a: number): number { switch (a) { case 1: return 1; } }", "a way through the function ends without a return"),
        ("import { readFileSync } from 'node:fs'; export function f(a: number): number { return a; }", "'node:fs' is a part of Vela's runtime"),
        ("let count = 0; export function f(): number { return count; }", "a variable outside functions is state"),
        ("console.log(1); export function f(): number { return 1; }", "code outside functions runs when a program starts"),
        ("function f(): number { return 1; }", "it exports no function"),
    ] {
        std::fs::write(dir.join("main.ts"), format!("{types}{code}\n")).unwrap();
        let output = vela(&dir, &["build", "main.ts", "--no-runtime"]);
        let error = text(&output.stderr);
        assert!(!output.status.success() && error.contains(said), "{code}: {error}");
        assert!(said == "it exports no function" || error.contains("main.ts:2:"), "{code}: no place: {error}");
    }
    assert!(!dir.join("libmain.a").exists() && !dir.join("main.h").exists());
    // All of it is told at once.
    std::fs::write(dir.join("main.ts"), "export function f(a: any): number { return 1; }\nexport function g(a: string): number { return 1; }\n").unwrap();
    assert!(text(&vela(&dir, &["build", "main.ts", "--no-runtime"]).stderr).contains("2 problems"));
}

/// A program of this system: C starts it, and calls TypeScript.
#[test]
fn an_executable_can_be_without_a_runtime() {
    let dir = folder("program");
    for (name, text) in [
        ("package.json", r#"{ "name": "add", "type": "module", "vela": { "build": "./build.ts" } }"#),
        ("build.ts", "import { defineBuild } from 'vela:build';\nexport default defineBuild({ optimize: { runtime: 'none' }, executables: { add: { main: 'add.ts', sources: ['main.c'] } } });\n"),
        ("add.ts", "import type { i32 } from 'vela:ffi';\ndeclare function log2of(values: Int32Array, by: i32): i32;\nexport function add(a: i32, b: i32): i32 { const both = new Int32Array(2); both[0] = a; both[1] = b; return (log2of(both, 1) + both[0]!) | 0; }\n"),
        ("main.c", "#include <stdio.h>\n#include \"program.h\"\nint32_t log2of(int32_t *values, size_t length, int32_t by) { int32_t was = values[1]; values[0] += by; return was - by * (int)length + 1; }\nint main(void) { printf(\"%d\\n\", add(40, 2)); return 0; }\n"),
    ] {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let made = vela(&dir, &["build"]);
    assert!(made.status.success(), "{}", text(&made.stderr));
    assert_eq!(text(&Command::new(dir.join("dist/add")).output().unwrap().stdout), "42\n");
    // It says so itself.
    std::fs::write(dir.join("build.ts"), "import { defineBuild } from 'vela:build';\nexport default defineBuild({ executables: { add: { main: 'add.ts', sources: ['main.c'] } } });\n").unwrap();
    assert!(text(&vela(&dir, &["build"]).stderr).contains("executables.add.sources is for an executable without a runtime"));
}

/// A program that is all TypeScript: its `main` is C's.
#[test]
fn a_program_starts_at_its_main() {
    let dir = folder("main");
    let build = |fields: &str| std::fs::write(dir.join("build.ts"), format!("import {{ defineBuild }} from 'vela:build';\nexport default defineBuild({{ optimize: {{ runtime: 'none' }}, executables: {{ app: {{ main: 'app.ts'{fields} }} }} }});\n")).unwrap();
    std::fs::write(dir.join("package.json"), r#"{ "name": "app", "type": "module", "vela": { "build": "./build.ts" } }"#).unwrap();
    build("");
    let app = |main: &str| std::fs::write(dir.join("app.ts"), format!("import {{ bytes }} from 'vela:ffi';\nimport type {{ i32 }} from 'vela:ffi';\ndeclare function write(file: i32, text: Uint8Array): void;\n{main}\n")).unwrap();
    app("export function main(): i32 { write(1, bytes('hello\\n')); return 3; }");
    let made = vela(&dir, &["build"]);
    assert!(made.status.success(), "{}", text(&made.stderr));
    let ran = Command::new(dir.join("dist/app")).output().unwrap();
    assert_eq!((ran.status.code(), text(&ran.stdout)), (Some(3), "hello\n".into()));
    app("export function main(): void { write(1, bytes('hello')); }");
    assert!(vela(&dir, &["build"]).status.success());
    let ran = Command::new(dir.join("dist/app")).output().unwrap();
    assert_eq!((ran.status.code(), text(&ran.stdout)), (Some(0), "hello".into()));
    // For C it would be one `main` too many.
    assert!(text(&vela(&dir, &["build", "app.ts", "--no-runtime"]).stderr).contains("exports main, where a program starts, and this is a library"));
    app("export function start(): void { write(1, bytes('hello')); }");
    assert!(text(&vela(&dir, &["build"]).stderr).contains("is where the program starts: export function main(): i32"));
    // The setting is for all of the package: it never has a runtime unsaid.
    app("export function main(): void { console.log(1); }");
    assert!(text(&vela(&dir, &["build"]).stderr).contains("console.log needs a runtime"));
    build(", include: ['data']");
    assert!(text(&vela(&dir, &["build"]).stderr).contains("executables.app.include is for an executable with a runtime, and optimize.runtime is none"));
}

/// The first pictures of examples/cube are those that Node makes: a sum over what it prints.
#[test]
fn a_cube_turns_as_it_does_in_node() {
    let dir = folder("cube");
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/cube");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    for path in ["package.json", "build.ts", "src/screen.ts", "src/cube.ts"] {
        std::fs::copy(example.join(path), dir.join(path)).unwrap();
    }
    let main = std::fs::read_to_string(example.join("src/main.ts")).unwrap();
    std::fs::write(dir.join("src/main.ts"), main.replace("const FRAMES = 300;", "const FRAMES = 20;")).unwrap();
    let made = vela(&dir, &["build"]);
    assert!(made.status.success(), "{}", text(&made.stderr));
    let ran = Command::new(dir.join("dist/cube")).output().unwrap();
    let sum = ran.stdout.iter().fold(0x811c_9dc5_u32, |sum, byte| (sum ^ u32::from(*byte)).wrapping_mul(0x0100_0193));
    assert!(ran.status.success());
    assert_eq!((ran.stdout.len(), sum), (1_316_448, 0x5896_1a6d));
}

/// Whether `program` is here and does what it is asked.
fn has(program: &str, args: &[&str]) -> bool {
    Command::new(program).args(args).output().is_ok_and(|output| output.status.success())
}

/// The kernel of examples/kernel on its two machines, where there is a compiler for them, and QEMU to be them.
#[test]
fn a_kernel_boots_into_typescript() {
    let dir = folder("kernel");
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/kernel");
    for path in ["package.json", "build.ts"] {
        std::fs::copy(example.join(path), dir.join(path)).unwrap();
    }
    for folder in ["boot", "src"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        for file in std::fs::read_dir(example.join(folder)).unwrap() {
            let file = file.unwrap();
            std::fs::copy(file.path(), dir.join(folder).join(file.file_name())).unwrap();
        }
    }
    // Each has its own memory, of which the pages are: conditions say which file is the machine's.
    let machines = [
        ("arm", &["qemu-system-aarch64", "-M", "virt", "-cpu", "cortex-a57"][..], 0x4100_0000),
        ("x86", &["qemu-system-x86_64", "-no-reboot"][..], 0x100_0000),
    ];
    for (machine, qemu, memory) in machines {
        let made = vela(&dir, &["build", machine]);
        if ["there is no linker for", "makes code for this machine only"].iter().any(|missing| text(&made.stderr).contains(missing)) {
            eprintln!("left out: {}", text(&made.stderr));
            continue;
        }
        assert!(made.status.success(), "{}", text(&made.stderr));
        // It is built without fractions: what has one is told, and not in the words of the C compiler.
        let pages = std::fs::read_to_string(dir.join("src/pages.ts")).unwrap();
        std::fs::write(dir.join("src/pages.ts"), pages.replace("counted[0] = counted[0]! + 1", "counted[0] = counted[i]! + 1")).unwrap();
        let error = text(&vela(&dir, &["build", machine]).stderr);
        assert!(error.contains("an element here may not be there") && error.contains("src/pages.ts:27:") && !error.contains("program.c"), "{error}");
        std::fs::write(dir.join("src/pages.ts"), pages).unwrap();
        assert!(vela(&dir, &["build", machine]).status.success());
        if !has(qemu[0], &["--version"]) {
            eprintln!("built, and not started: there is no QEMU");
            continue;
        }
        // One that does not come to its end is stopped.
        let kernel = format!("dist/{machine}.elf");
        let ran = Command::new("perl")
            .args(["-e", "alarm 60; exec @ARGV"])
            .args(qemu)
            .args(["-nographic", "-kernel", &kernel])
            .current_dir(&dir)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(ran.status.success(), "{ran:?}");
        // A PC's firmware writes before it.
        let said = text(&ran.stdout).replace('\r', "");
        let said = &said[said.find("hello").unwrap_or(0)..];
        let (last, second) = (memory + 99 * 4096, memory + 4096);
        assert_eq!(said, format!("hello from TypeScript, with no runtime\npages in use: 100\nthe last is at: {last}\ngiven back by 1: 33\npages in use: 67\nthe last is at: {second}\ntenths of a second: 2\ntenths of a second: 4\ntenths of a second: 6\n"));
    }
}
