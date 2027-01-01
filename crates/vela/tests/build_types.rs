//! What an editor and `tsc` are told of `vela:build`, `vela:ffi` and `vela:sea`.
#![cfg(all(unix, feature = "cli", feature = "node"))]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BUILD: &str = "import { defineBuild } from 'vela:build';
export default defineBuild({
  options: { channel: ['stable', 'beta'], trace: false },
  steps: { css: { run: ['true'] } },
  build: ({ channel, trace }) => {
    const name: 'stable' | 'beta' = channel;
    const on: boolean = trace;
    return { executables: { server: { main: 'src/main.ts', output: `dist/${name}${on}`, needs: ['css'] } } };
  },
});
";

const TSCONFIG: &str = r#"{
  "compilerOptions": { "strict": true, "noEmit": true, "target": "esnext", "module": "preserve", "types": [], "allowImportingTsExtensions": true },
  "include": [".vela/types", "build.ts", "src"]
}"#;

fn package(name: &str, build: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("types").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let manifest = r##"{ "name": "app", "type": "module", "imports": { "#options": "./.vela/gen/options.ts" }, "vela": { "build": "./build.ts" } }"##;
    let main = "import { channel } from '#options';\nimport { isSea, root } from 'vela:sea';\nimport sea from 'vela:sea';\n\
                import type { Ptr, i64 } from 'vela:ffi';\ndeclare const device: Ptr<'Device'>;\nconst size: i64 = 1n;\n\
                console.log(channel, isSea(), root, sea.getAssetKeys, device, size);\n";
    for (path, text) in [("package.json", manifest), ("tsconfig.json", TSCONFIG), ("build.ts", build), ("src/main.ts", main)] {
        std::fs::write(dir.join(path), text).unwrap();
    }
    dir
}

fn vela(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vela")).args(args).current_dir(dir).env("NO_COLOR", "1").output().unwrap()
}

fn prepared(dir: &Path) -> String {
    let output = vela(dir, &["build", "--prepare"]);
    assert!(output.status.success(), "{output:?}");
    std::fs::read_to_string(dir.join(".vela/types/vela.d.ts")).unwrap()
}

#[test]
fn a_build_writes_the_declarations_of_what_is_public() {
    let dir = package("written", BUILD);
    let types = prepared(&dir);
    for said in [
        "declare module 'vela:build' {",
        "export function defineBuild<",
        "export interface Native<",
        "declare module 'vela:ffi' {",
        "export interface Ptr<Name extends string> {",
        "declare module 'vela:sea' {",
        "export function isSea(): boolean;",
        "export function getAsset(key: string): ArrayBuffer;",
        "export const root: string | undefined;",
    ] {
        assert!(types.contains(said), "{said}:\n{types}");
    }
    for internal in ["function plan(", "Asked", "Planned", "vela:build_run", "vela:foreign", "vela:node", "primordials"] {
        assert!(!types.contains(internal), "{internal}:\n{types}");
    }
    // Every type of `vela:ffi` is in it.
    let source = include_str!("../../vela-node/own/ffi.ts");
    for line in source.lines().filter(|line| line.starts_with("export type ")) {
        assert!(types.contains(line), "{line}");
    }
    assert_eq!(std::fs::read_to_string(dir.join(".vela/.gitignore")).unwrap(), "*\n");

    let file = dir.join(".vela/types/vela.d.ts");
    let changed = || std::fs::metadata(&file).unwrap().modified().unwrap();
    let first = changed();
    prepared(&dir);
    assert_eq!(changed(), first, "one as it was is not written again");
    std::fs::write(&file, "old").unwrap();
    assert_eq!(prepared(&dir), types);
}

#[test]
fn they_are_there_for_a_step_and_not_for_a_wrong_build_file() {
    let dir = package("steps", &BUILD.replacen("['true']", "['test', '-f', '.vela/types/vela.d.ts']", 1));
    let output = vela(&dir, &["build", "--step", "css"]);
    assert!(output.status.success(), "{output:?}");
    // Nothing is done for a build file that is wrong.
    let dir = package("wrong", "export default { optons: 1 };");
    assert!(!vela(&dir, &["build", "--prepare"]).status.success());
    assert!(!dir.join(".vela").exists());
}

/// TypeScript's folder: `VELA_TYPESCRIPT`, or one in a `node_modules` around the repository.
fn typescript() -> Option<PathBuf> {
    let around = || Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|folder| folder.join("node_modules/typescript")).find(|at| at.is_dir());
    std::env::var_os("VELA_TYPESCRIPT").map(PathBuf::from).or_else(around)
}

#[test]
fn typescript_checks_a_build_file() {
    let Some(typescript) = typescript() else {
        eprintln!("no TypeScript in node_modules and no VELA_TYPESCRIPT: tsc is not run");
        return;
    };
    let dir = package("checked", BUILD);
    prepared(&dir);
    let tsc = typescript.join("bin/tsc");
    let check = |build: &str| {
        std::fs::write(dir.join("build.ts"), build).unwrap();
        let output = vela(&dir, &[tsc.to_str().unwrap(), "-p", "."]);
        (output.status.success(), format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)))
    };
    let (ok, said) = check(BUILD);
    assert!(ok, "{said}");
    for (from, to, says) in [
        ("run: ['true']", "run: ['true'], output: []", "'output' does not exist"),
        ("options:", "optons: {}, options:", "'optons' does not exist"),
        ("needs: ['css']", "needs: ['scss']", "\"scss\""),
        ("run: ['true']", "run: ['true'], needs: ['nope']", "Type '\"nope\"' is not assignable"),
        // What an option is, as `--set` can change it.
        ("const on: boolean", "const on: string", "Type 'boolean' is not assignable to type 'string'"),
        ("'stable' | 'beta' = channel", "'stable' = channel", "is not assignable to type '\"stable\"'"),
    ] {
        let wrong = BUILD.replacen(from, to, 1);
        assert_ne!(wrong, BUILD);
        let (ok, said) = check(&wrong);
        assert!(!ok && said.contains(says), "{to}: {said}");
    }
}
