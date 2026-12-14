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
