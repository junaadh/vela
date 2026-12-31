//! `vela build` with a build file: `vela:build`, the options, and the executables it makes.
#![cfg(all(unix, feature = "cli", feature = "node"))]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MANIFEST: &str = r##"{
  "name": "app", "type": "module",
  "imports": { "#options": "./.vela/gen/options.ts" },
  "vela": { "build": "./build.ts" }
}"##;

fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("build").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn vela(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vela")).args(args).current_dir(dir).env("NO_COLOR", "1").output().unwrap()
}

fn built(dir: &Path, args: &[&str]) {
    let output = vela(dir, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
}

/// What the build says it cannot do.
fn refused(dir: &Path, args: &[&str]) -> String {
    let output = vela(dir, args);
    assert!(!output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stderr).unwrap()
}

fn says(program: PathBuf) -> String {
    let output = Command::new(program).current_dir("/").output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn options_and_mode_reach_the_build_file_and_the_program() {
    let dir = folder("options", &[
        ("package.json", MANIFEST),
        ("build.ts", "import { defineBuild } from 'vela:build';
export default defineBuild({
  options: { channel: ['stable', 'beta'], trace: false, port: 80, title: 'an \"app\"' },
  build: ({ channel, mode, target }) => {
    const beta: 'stable' | 'beta' = channel;
    console.log(beta, mode, target.os === process.platform);
    return {
      executables: {
        server: { main: 'src/main.ts', output: `out/${channel}/server`, include: ['data'], nodeOptions: '--stack-trace-limit=3' },
        tool: { main: 'src/tool.ts' },
      },
    };
  },
});"),
        ("src/main.ts", "import { readFileSync } from 'node:fs';
import { channel, trace, port, title } from '#options';
console.log(channel, trace, port, title, Error.stackTraceLimit, readFileSync(import.meta.dirname + '/../data/' + ['no', 'te'].join('') + '.txt', 'utf8'));"),
        ("src/tool.ts", "console.log('tool');"),
        ("data/note.txt", "a note"),
    ]);
    // From a folder inside, as npm finds a package.
    let output = vela(&dir.join("src"), &["build"]);
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8(output.stdout).unwrap().starts_with("stable dev true\n"));
    assert_eq!(says(dir.join("out/stable/server")), "stable false 80 an \"app\" 3 a note\n");
    assert_eq!(says(dir.join("dist/tool")), "tool\n");
    let options = dir.join(".vela/gen/options.ts");
    assert!(std::fs::read_to_string(&options).unwrap().contains("export const channel: \"stable\" | \"beta\" = \"stable\";\n"));
    assert_eq!(std::fs::read_to_string(dir.join(".vela/.gitignore")).unwrap(), "*\n");

    // One that is as it was is not written again.
    let before = std::fs::metadata(&options).unwrap().modified().unwrap();
    std::fs::remove_file(dir.join("dist/tool")).unwrap();
    built(&dir, &["build", "server"]);
    assert_eq!(std::fs::metadata(&options).unwrap().modified().unwrap(), before);
    assert!(!dir.join("dist/tool").exists(), "only what is named is built");

    let output = vela(&dir, &["build", "server", "--release", "--set", "channel=beta", "--set=trace", "--set=port=8080"]);
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(said.starts_with("beta release true\n"), "{said}");
    #[cfg(feature = "jit")]
    assert!(said.contains(" loops as machine code"), "{said}");
    assert_eq!(says(dir.join("out/beta/server")), "beta true 8080 an \"app\" 3 a note\n");
}

#[test]
fn what_is_wrong_in_a_build_file_is_told_before_anything_is_built() {
    let file = |text: &str| format!("import {{ defineBuild }} from 'vela:build';\nexport default defineBuild({text});");
    let dir = folder("wrong", &[("package.json", MANIFEST), ("main.ts", "")]);
    for (text, args, problem) in [
        ("{ executables: { a: { main: 'main.ts', ouput: 'x' } } }", &[][..], "executables.a has no field ouput"),
        ("{ executables: { a: {} } }", &[], "executables.a.main is not a text"),
        ("{ executables: { a: null } }", &[], "executables.a is not an object"),
        ("{ executables: { a: { main: 'main.ts', output: 'x' }, b: { main: 'main.ts', output: 'x' } } }", &[], "executables.b and executables.a have the same output, x"),
        ("{ executables: { a: { main: 'main.ts' } } }", &["c"], "there is no executable c: there are a"),
        ("{ steps: {} }", &[], "steps: Vela does not have this part of build files yet"),
        ("{}", &[], "it names no executables"),
        ("{ options: { mode: true } }", &[], "options.mode: an option cannot have this name"),
        ("{ options: { a: [] } }", &[], "options.a is not"),
        ("{ options: { a: ['x', 'y'] } }", &["--set", "a=z"], "--set a=z: it is one of x, y"),
        ("{ options: { a: 1 } }", &["--set", "a=one"], "--set a=one: it is a number"),
        ("{ options: { a: 1 } }", &["--set", "b=1"], "--set b: the options are a"),
        ("{ executables: {}, build: () => ({ executables: {} }) }", &[], "executables is there twice"),
        ("{ build: () => 5 }", &[], "what build returns is not an object"),
    ] {
        std::fs::write(dir.join("build.ts"), file(text)).unwrap();
        let said = refused(&dir, &[&["build"], args].concat());
        assert!(said.contains(&format!("build.ts: {problem}")), "{text}: {said}");
    }
    assert!(!dir.join("dist").exists() && !dir.join(".vela").exists());

    std::fs::write(dir.join("build.ts"), "export const a = 1;").unwrap();
    assert!(refused(&dir, &["build"]).contains("it has no default export made with defineBuild"));
    std::fs::write(dir.join("build.ts"), "throw new TypeError('its own');").unwrap();
    assert!(refused(&dir, &["build"]).contains("its own"));
    std::fs::write(dir.join("build.ts"), "process.exit(0);").unwrap();
    assert!(refused(&dir, &["build"]).contains("ended the process before it was read"));
    std::fs::remove_file(dir.join("build.ts")).unwrap();
    assert!(refused(&dir, &["build"]).contains("which package.json names as vela.build"));
}

#[test]
fn a_file_is_built_as_without_a_build_file() {
    let dir = folder("file", &[("package.json", MANIFEST), ("build.ts", "throw new Error('not read');"), ("main.ts", "console.log('alone');")]);
    built(&dir, &["build", "main.ts", "-o", "alone"]);
    assert_eq!(says(dir.join("alone")), "alone\n");
    assert!(refused(&dir, &["build", "main.ts", "--set", "a=1"]).contains("--set are for a build file"));
    assert!(refused(&dir, &["build", "-o", "x"]).contains("the build file says them"));
}
