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

/// What the library needs of others: functions of C's mathematics at most.
#[cfg(target_os = "macos")]
#[test]
fn nothing_of_vela_is_in_it() {
    let dir = folder("nothing");
    std::fs::write(dir.join("mean.ts"), "export function mean(values: Float64Array): number { let total = 0; for (let i = 0; i < values.length; i++) total += values[i]!; return total / values.length; }").unwrap();
    let made = vela(&dir, &["build", "mean.ts", "--no-runtime", "-o", "out/mean.o"]);
    assert!(made.status.success(), "{made:?}");
    let undefined = Command::new("nm").arg("-u").arg(dir.join("out/mean.o")).output().unwrap();
    assert_eq!(text(&undefined.stdout).trim(), "");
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
        ("export function f(a: number): number { const o = { a }; return o.a; }", "objects need a runtime"),
        ("export function f(a: number): number { throw a; }", "errors need a runtime"),
        ("export function f(a: number): number { return Math.sin(a); }", "Math.sin is not there yet without a runtime"),
        ("export function f(a: number): i32 { return a; }", "this number may not be an i32"),
        ("export function f(a: i32): i32 { return a + 1; }", "say how it is made one: (...) | 0"),
        ("export function f(a: f32): f32 { return a * 2; }", "this number may not be an f32"),
        ("export function f(a: number): number { if (a > 1) return 1; }", "a way through the function ends without a return"),
        ("export function f(a: number): number { const b = c; const c = 1; return b; }", "c is used before its declaration"),
        ("export function f(a: number): number { return g(a); }", "g is no function of this program"),
        ("export function f(a: i64): number { return 1; }", "i64 is not a type of programs without a runtime yet"),
        ("export function floor(a: number): number { return a; }", "C cannot have a function named floor"),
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
