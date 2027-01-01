//! A package's C: compiled, checked against its `.d.ts` and linked into a library.
#![cfg(all(unix, feature = "cli", feature = "node"))]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;
use vela::cli::native::{Module, build};
use vela_front::ffi::declarations;

const HEADER: &str = r#"
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/types.h>

typedef struct Device Device;
struct Queue;
struct Queue *queue(Device *device);

Device *open_device(const char *name);
float sum(const Device *device, const float *values, size_t count);
void fill(uint8_t *bytes, void *more, const void *last, size_t count);
char *name_of(struct Device *device);
const char *version(void);
ssize_t find(const char *text, char wanted_byte[], int64_t from, uint64_t to, ptrdiff_t step);
bool flag(int8_t a, uint16_t b, int32_t c, uint32_t d, long e, double f);
void close_device(Device *device);
"#;

const SOURCE: &str = r#"
#include "device.h"
struct Device { int open; };
static struct Device only;
struct Queue *queue(Device *device) { return 0; }
Device *open_device(const char *name) { return &only; }
float sum(const Device *device, const float *values, size_t count) {
    float total = 0;
    for (size_t i = 0; i < count; i++) total += values[i];
    return total;
}
void fill(uint8_t *bytes, void *more, const void *last, size_t count) {}
char *name_of(struct Device *device) { return "gpu"; }
const char *version(void) { return "1"; }
ssize_t find(const char *text, char wanted_byte[], int64_t from, uint64_t to, ptrdiff_t step) { return -1; }
bool flag(int8_t a, uint16_t b, int32_t c, uint32_t d, long e, double f) { return true; }
void close_device(Device *device) {}
void not_declared(void) {}
"#;

const TYPES: &str = "import type { i8, u16, i32, u32, i64, u64, isize, usize, f32, Ptr } from 'vela:ffi';
export function open_device(name: string | null): Ptr<'Device'> | null;
export function queue(device: Ptr<'Device'>): Ptr<'Queue'>;
export function sum(device: Ptr<'Device'>, values: Float32Array, count: usize): f32;
export function fill(bytes: Uint8Array, more: Int16Array, last: Float64Array | null, count: usize): void;
export function name_of(device: Ptr<'Device'>): string;
export function version(): string;
export function find(text: string, wanted: Uint8Array, from: i64, to: u64, step: isize): isize;
export function flag(a: i8, b: u16, c: i32, d: u32, e: i64, f: number): boolean;
export function close_device(device: Ptr<'Device'>): void;
";

/// A package in a folder of its own.
fn package(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("native").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    for (path, text) in files {
        write(&dir, path, text);
    }
    dir
}

fn write(dir: &Path, path: &str, text: &str) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn module(json: &str) -> Module {
    serde_json::from_str(json).unwrap()
}

fn built(dir: &Path, json: &str, types: &str) -> Result<PathBuf, String> {
    let path = dir.join("device.d.ts");
    let signatures = declarations(&path, types).unwrap();
    build(&module(json), dir, &dir.join("out"), &path, &signatures).map_err(|error| error.to_string())
}

fn symbols(library: &Path) -> Vec<String> {
    let flags: &[&str] = if cfg!(target_os = "macos") { &["-g", "-U"] } else { &["-D", "--defined-only"] };
    let output = Command::new("nm").args(flags).arg(library).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let listed = String::from_utf8(output.stdout).unwrap();
    let mut names: Vec<String> = listed.lines().map(|line| line.rsplit(' ').next().unwrap().trim_start_matches('_').into()).collect();
    names.sort();
    names
}

fn changed(dir: &Path, prefix: &str) -> SystemTime {
    let entry = std::fs::read_dir(dir.join("out"))
        .unwrap()
        .map(Result::unwrap)
        .find(|entry| {
            let name = entry.file_name().into_string().unwrap();
            name.starts_with(prefix) && name.ends_with(".o")
        })
        .unwrap();
    entry.metadata().unwrap().modified().unwrap()
}

const PLAIN: &str = r#"{ "header": "device.h", "sources": ["*.c"] }"#;

#[test]
fn a_library_exports_what_is_declared() {
    let dir = package("exports", &[("device.h", HEADER), ("device.c", SOURCE)]);
    for json in [PLAIN, r#"{ "header": "device.h", "sources": ["device.c"], "level": "speed", "lto": true, "strip": true }"#] {
        let library = built(&dir, json, TYPES).unwrap();
        assert_eq!(
            symbols(&library),
            ["close_device", "fill", "find", "flag", "name_of", "open_device", "queue", "sum", "version"]
        );
    }
}

#[test]
fn a_signature_that_the_header_does_not_have_is_named() {
    let dir = package("mismatch", &[("device.h", HEADER), ("device.c", SOURCE)]);
    for (from, to) in [
        ("count: usize): f32", "count: u32): f32"),
        ("values: Float32Array", "values: Float64Array"),
        ("values: Float32Array, count: usize): f32", "values: Float32Array, count: usize): number"),
        ("sum(device: Ptr<'Device'>", "sum(device: Ptr<'Queue'>"),
        ("sum(device: Ptr<'Device'>", "sum(device: Ptr<'Nothing'>"),
        ("values: Float32Array, ", ""),
    ] {
        let types = TYPES.replacen(from, to, 1);
        assert_ne!(types, TYPES);
        let error = built(&dir, PLAIN, &types).unwrap_err();
        assert!(error.contains("`sum` is not as the header has it"), "{to}: {error}");
        assert!(error.contains("device.d.ts:4 says `sum("), "{to}: {error}");
    }
    // `const char *` is what a parameter is, and `string` cannot stand for another pointer.
    let error = built(&dir, PLAIN, &TYPES.replacen("sum(device: Ptr<'Device'>", "sum(device: string", 1)).unwrap_err();
    assert!(error.contains("`sum` is not as"), "{error}");
    let error = built(&dir, PLAIN, "export function nowhere(): void;").unwrap_err();
    assert!(error.contains("nowhere") && error.contains("device.d.ts:1 says `nowhere(): void`"), "{error}");
}

#[test]
fn an_enum_is_the_integer_that_the_compiler_says() {
    let header = "typedef enum { OFF, ON } Mode;\nenum Step { BACK = -1, STAY };\nMode flip(Mode mode);\nenum Step step(enum Step from);";
    let source = "#include \"device.h\"\nMode flip(Mode mode) { return !mode; }\nenum Step step(enum Step from) { return from; }";
    let dir = package("enums", &[("device.h", header), ("device.c", source)]);
    let types = "import type { i32, u32, u8 } from 'vela:ffi';\nexport function flip(mode: u32): u32;\nexport function step(from: i32): i32;";
    built(&dir, PLAIN, types).unwrap();
    for (from, to) in [("mode: u32): u32", "mode: i32): i32"), ("from: i32): i32", "from: u32): u32"), ("mode: u32", "mode: u8")] {
        let error = built(&dir, PLAIN, &types.replacen(from, to, 1)).unwrap_err();
        assert!(error.contains("is not as the header has it"), "{to}: {error}");
        assert!(error.contains("A C enum is `u32`"), "{to}: {error}");
    }
}

#[test]
fn a_function_that_nothing_defines_is_named() {
    let dir = package("missing", &[("device.h", "void here(void);\nvoid absent(void);"), ("device.c", "void here(void) {}")]);
    let error = built(&dir, PLAIN, "export function here(): void;\nexport function absent(): void;").unwrap_err();
    assert!(error.contains("the library does not have `absent`"), "{error}");
    assert!(!error.contains("does not have `here`"), "{error}");
}

#[test]
fn only_what_changed_is_compiled_again() {
    let dir = package("again", &[
        ("device.h", "int one(void);\nint two(void);"),
        ("values.h", "#define VALUE 1"),
        ("one.c", "#include \"values.h\"\nint one(void) { return VALUE; }"),
        ("two.c", "int two(void) { return 2; }"),
    ]);
    let types = "import type { i32 } from 'vela:ffi';\nexport function one(): i32;\nexport function two(): i32;";
    let all = |dir: &Path| [changed(dir, "one-"), changed(dir, "two-"), changed(dir, "check")];
    built(&dir, PLAIN, types).unwrap();
    let first = all(&dir);
    built(&dir, PLAIN, types).unwrap();
    assert_eq!(all(&dir), first);
    // A header that one source reads.
    write(&dir, "values.h", "#define VALUE (1 + 0)");
    built(&dir, PLAIN, types).unwrap();
    let second = all(&dir);
    assert_ne!(second[0], first[0]);
    assert_eq!(second[1..], first[1..]);
    // Flags are for all. A path in one is from the package's folder.
    write(&dir, "include/more.h", "");
    let flagged = r#"{ "header": "device.h", "sources": ["*.c"], "flags": ["-Iinclude", "-include", "more.h"] }"#;
    built(&dir, flagged, types).unwrap();
    let third = all(&dir);
    assert!(third.iter().zip(second).all(|(third, second)| *third != second));
    built(&dir, flagged, types).unwrap();
    assert_eq!(all(&dir), third);
    write(&dir, "include/more.h", "#define MORE 1");
    built(&dir, flagged, types).unwrap();
    assert!(all(&dir).iter().zip(third).all(|(fourth, third)| *fourth != third));
}

#[test]
fn errors_of_the_compiler_are_shown() {
    let dir = package("broken", &[("device.h", "void here(void);"), ("device.c", "void here(void) { oops }")]);
    let error = built(&dir, PLAIN, "export function here(): void;").unwrap_err();
    assert!(error.contains("device.c:1:") && error.contains("oops"), "{error}");
}

#[test]
fn what_cannot_be_linked_is_said() {
    let dir = package("refused", &[("device.h", ""), ("device.c", "")]);
    let error = built(&dir, r#"{ "header": "device.h", "sources": ["none*.c"] }"#, "").unwrap_err();
    assert!(error.contains("no source matches"), "{error}");
    if cfg!(target_os = "macos") {
        let error = built(&dir, r#"{ "header": "device.h", "macos": { "link": { "script": "a.ld" } } }"#, "").unwrap_err();
        assert!(error.contains("takes no linker scripts"), "{error}");
    }
    assert!(serde_json::from_str::<Module>(r#"{ "headers": "device.h" }"#).is_err());
    // Said by pkg-config, or of it where it is not installed.
    let error = built(&dir, r#"{ "header": "device.h", "link": { "pkgConfig": ["vela_no_such_package"] } }"#, "").unwrap_err();
    assert!(error.contains("vela_no_such_package"), "{error}");
}

#[test]
fn the_types_are_a_module() {
    let program = "await import('vela:ffi');\nimport type { f32 } from 'vela:ffi';\nconst x: f32 = 1;\nconsole.log(x);";
    let dir = package("types", &[("main.mts", program)]);
    let output = Command::new(env!("CARGO_BIN_EXE_vela")).arg("main.mts").current_dir(dir).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "1\n");
}

#[test]
fn libraries_and_objects_are_linked_in() {
    let dir = package("linked", &[
        ("device.h", "double root(double of);\nint kept(void);"),
        ("kept.c", "int kept(void) { return 1; }"),
        ("device.c", "#include <math.h>\ndouble root(double of) { return sqrt(of); }"),
    ]);
    // A static library: its member is taken though nothing calls it.
    for (program, args) in [("cc", &["-fPIC", "-c", "kept.c", "-o", "kept.o"][..]), ("ar", &["rcs", "libkept.a", "kept.o"])] {
        assert!(Command::new(program).args(args).current_dir(&dir).status().unwrap().success());
    }
    let json = r#"{
        "header": "device.h", "sources": ["device.c"],
        "link": { "libraries": ["m"], "searchPaths": ["."] },
        "macos": { "link": { "libraries": ["kept"] } },
        "linux": { "link": { "libraries": ["kept"] } }
    }"#;
    let types = "import type { i32 } from 'vela:ffi';\nexport function root(of: number): number;\nexport function kept(): i32;";
    assert_eq!(symbols(&built(&dir, json, types).unwrap()), ["kept", "root"]);
}

#[cfg(target_os = "macos")]
#[test]
fn frameworks_and_objective_c() {
    let header = "#include <CoreFoundation/CoreFoundation.h>\n#include <stdint.h>\n\
                  int64_t length(const char *text);\nCFStringRef made(const char *text);\nint answer(void);";
    let source = "#include \"device.h\"\n\
                  CFStringRef made(const char *text) { return CFStringCreateWithCString(0, text, kCFStringEncodingUTF8); }\n\
                  int64_t length(const char *text) { CFStringRef s = made(text); CFIndex n = CFStringGetLength(s); CFRelease(s); return n; }";
    let objective = "#import <Foundation/Foundation.h>\nint answer(void) { return (int)[@\"42\" integerValue]; }";
    let dir = package("frameworks", &[("device.h", header), ("device.c", source), ("answer.m", objective)]);
    let types = "import type { i32, i64, Ptr } from 'vela:ffi';\n\
                 export function length(text: string): i64;\n\
                 export function made(text: string): Ptr<'__CFString'>;\n\
                 export function answer(): i32;";
    let json = r#"{
        "header": "device.h", "sources": ["*.c"], "link": { "frameworks": ["CoreFoundation"] },
        "macos": { "sources": ["*.m"], "link": { "frameworks": [{ "name": "Foundation", "weak": true }] } }
    }"#;
    assert_eq!(symbols(&built(&dir, json, types).unwrap()), ["answer", "length", "made"]);
}
