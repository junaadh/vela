//! `vela build` over a workspace: what a package depends on is built first, and build files that are
//! split over files.
#![cfg(all(unix, feature = "cli", feature = "node"))]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("build-workspace").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    for (path, text) in files {
        put(&dir, path, text);
    }
    dir
}

fn put(dir: &Path, path: &str, text: &str) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// What a package manager does for a dependency of a workspace.
fn link(dir: &Path, name: &str, to: &str) {
    let path = dir.join("node_modules").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(dir.join(to), path).unwrap();
}

fn manifest(name: &str, rest: &str) -> String {
    format!(r#"{{ "name": "{name}", "type": "module", "vela": {{ "build": "./build.ts" }}{rest} }}"#)
}

fn build_file(object: &str) -> String {
    format!("import {{ defineBuild, defineWorkspace }} from 'vela:build';\nimport {{ appendFileSync }} from 'node:fs';\nexport default defineBuild({object});\n")
}

/// A step that adds its name to `log` of the workspace's root, two folders up.
fn step(name: &str) -> String {
    format!("['/bin/sh', '-c', 'echo {name} >> ../../log']")
}

fn vela(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vela")).args(args).current_dir(dir).env("NO_COLOR", "1").output().unwrap()
}

fn built(dir: &Path, args: &[&str]) -> String {
    let output = vela(dir, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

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

/// What the steps said since the last call.
fn ran(dir: &Path) -> Vec<String> {
    let log = std::fs::read_to_string(dir.join("log")).unwrap_or_default();
    let _ = std::fs::remove_file(dir.join("log"));
    log.lines().map(str::to_owned).collect()
}

const ROOT: &str = r#"{ "name": "root", "private": true, "workspaces": ["apps/*", "packages/*"] }"#;

/// `server` depends on `ui`, which depends on `core`. Each has a step, an option and a generated module.
fn three(name: &str) -> PathBuf {
    let package = |name: &str, executable: &str| {
        let step = step(name);
        build_file(&format!("{{
  options: {{ flavour: ['{name}', 'other'], level: 1 }},
  steps: {{ {name}step: {{ run: {step}, outputs: ['../../log'] }} }},
  generate: {{ '#made': ({{ options, mode }}) => ({{ made: [options.flavour, options.level, mode].join(' ') }}) }},
  {executable}
}}"))
    };
    let exports = r##", "exports": "./index.ts", "imports": { "#made": "./.vela/gen/made.ts" }"##;
    let dir = folder(name, &[
        ("package.json", ROOT),
        ("packages/core/package.json", &manifest("core", exports)),
        ("packages/core/build.ts", &package("core", "executables: { tool: { main: 'index.ts' } },")),
        ("packages/core/index.ts", "import { made } from '#made';\nexport const core = made;"),
        ("packages/ui/package.json", &manifest("ui", &format!("{exports}, \"dependencies\": {{ \"core\": \"*\" }}"))),
        ("packages/ui/build.ts", &package("ui", "")),
        ("packages/ui/index.ts", "import { core } from 'core';\nimport { made } from '#made';\nexport const ui = [core, made].join(', ');"),
        ("apps/server/package.json", &manifest("server", r##", "imports": { "#made": "./.vela/gen/made.ts" }, "dependencies": { "ui": "*" }, "devDependencies": { "dev": "*" }"##)),
        ("apps/server/build.ts", &package("server", "executables: { server: { main: 'main.ts' } },")),
        ("apps/server/main.ts", "import { ui } from 'ui';\nimport { made } from '#made';\nconsole.log([ui, made].join(', '));"),
        // A dependency of development is not built.
        ("packages/dev/package.json", &manifest("dev", "")),
        ("packages/dev/build.ts", "throw new Error('built');"),
    ]);
    for name in ["core", "ui", "dev"] {
        link(&dir, name, &format!("packages/{name}"));
    }
    dir
}

#[test]
fn a_package_has_its_dependencies_built_first() {
    let dir = three("dependencies");
    let server = dir.join("apps/server");
    built(&server, &["build"]);
    assert_eq!(ran(&dir), ["core", "ui", "server"]);
    assert_eq!(says(server.join("dist/server")), "core 1 dev, ui 1 dev, server 1 dev\n");
    assert!(!dir.join("packages/core/dist").exists(), "a dependency has no executables built");

    // `--set` is for what is asked for, `--release` for all.
    built(&server, &["build", "--release", "--set", "level=2"]);
    assert_eq!(says(server.join("dist/server")), "core 1 release, ui 1 release, server 2 release\n");
    ran(&dir);

    built(&server, &["build", "--prepare"]);
    assert_eq!(ran(&dir), ["core", "ui", "server"]);
    built(&dir, &["build", "-p", "ui"]);
    assert_eq!(ran(&dir), ["core", "ui"]);
    built(&dir.join("packages/ui"), &["build", "--package=core", "--package", "server"]);
    assert_eq!(ran(&dir), ["core", "ui", "server"]);
    assert!(dir.join("packages/core/dist/tool").exists());
    assert!(refused(&dir, &["build", "-p", "gone"]).contains("there is no package gone: there are server, core, dev, ui"));
}

#[test]
fn the_root_of_a_workspace_builds_all_of_it() {
    let dir = three("all");
    std::fs::remove_dir_all(dir.join("packages/dev")).unwrap();
    built(&dir, &["build"]);
    assert_eq!(ran(&dir), ["core", "ui", "server"]);
    assert!(dir.join("apps/server/dist/server").exists() && dir.join("packages/core/dist/tool").exists());

    // A name, a step or an option need only be one package's.
    std::fs::remove_dir_all(dir.join("packages/core/dist")).unwrap();
    // What others depend on is still made, whether it has the name or not.
    built(&dir, &["build", "tool", "--set", "level=3"]);
    assert_eq!(ran(&dir), ["core", "ui"]);
    assert!(dir.join("packages/core/dist/tool").exists());
    built(&dir, &["build", "uistep"]);
    assert_eq!(ran(&dir), ["core", "ui"]);
    // A package of the workspace without a build file is not the root.
    put(&dir, "packages/plain/package.json", r#"{ "name": "plain" }"#);
    assert!(refused(&dir.join("packages/plain"), &["build"]).contains("no package.json here names a build file"));
    ran(&dir);
    let said = refused(&dir, &["build", "gone", "none", "--set", "lost=1"]);
    for problem in ["there is no step or executable gone", "there is no step or executable none", "there is no option of --set lost=1"] {
        assert!(said.contains(&format!("{problem} in the packages that are built")), "{said}");
    }
    assert_eq!(ran(&dir), Vec::<String>::new(), "nothing ran");
}

/// A workspace as npm has it, with no build file: `bin` says the programs, `exports` what a package offers,
/// and all is TypeScript.
#[test]
fn the_bin_of_a_package_is_its_programs() {
    let dir = folder("bin", &[
        ("package.json", ROOT),
        ("apps/server/package.json", r#"{ "name": "@acme/server", "type": "module", "bin": "./src/main.ts", "dependencies": { "@acme/math": "workspace:*" } }"#),
        ("apps/server/src/main.ts", "import { mean } from '@acme/math';\nenum Unit { Metre = 'm' }\nconsole.log(import.meta.main, mean([2, 3, 7]), Unit.Metre);\n"),
        ("packages/math/package.json", r#"{ "name": "@acme/math", "type": "module", "exports": { ".": "./src/index.ts" }, "bin": { "mean": "src/cli.ts", "made": "./dist/made.js" } }"#),
        ("packages/math/src/index.ts", "export function mean(values: number[]): number { return values.reduce((sum, value) => sum + value, 0) / values.length; }\n"),
        ("packages/math/src/cli.ts", "import { mean } from '@acme/math';\nconsole.log(mean(process.argv.slice(2).map(Number)));\n"),
    ]);
    link(&dir, "@acme/server", "apps/server");
    link(&dir, "@acme/math", "packages/math");

    // A program runs from its source, and a build is of the package around: not of what it depends on.
    let ran = vela(&dir.join("apps/server"), &["src/main.ts"]);
    assert_eq!(String::from_utf8(ran.stdout).unwrap(), "true 4 m\n");
    built(&dir.join("apps/server/src"), &["build"]);
    let server = dir.join("apps/server/dist/server");
    assert!(!dir.join("packages/math/dist").exists() && !dir.join("apps/server/.vela").exists());

    // From the root, all of them; what names JavaScript is made already.
    std::fs::remove_dir_all(dir.join("apps/server/dist")).unwrap();
    built(&dir, &["build", "--release"]);
    assert!(!dir.join("packages/math/dist/made").exists());
    let mean = Command::new(dir.join("packages/math/dist/mean")).args(["4", "8"]).output().unwrap();
    assert_eq!(String::from_utf8(mean.stdout).unwrap(), "6\n");
    std::fs::remove_dir_all(dir.join("packages")).unwrap();
    assert_eq!(says(server), "true 4 m\n");
}

/// A package without a runtime is imported as any other: from its source by a run, and as machine code by what
/// is built. C has it as well.
#[test]
fn a_package_without_a_runtime_is_machine_code_in_those_that_import_it() {
    let dir = folder("bare", &[
        ("package.json", ROOT),
        ("apps/server/package.json", r#"{ "name": "server", "type": "module", "bin": "./src/main.ts", "dependencies": { "@acme/stats": "workspace:*" } }"#),
        ("apps/server/src/main.ts", "import { mean } from '@acme/stats';\nconsole.log(mean([1, 2, 6]));\n"),
        ("packages/stats/package.json", r#"{ "name": "@acme/stats", "type": "module", "exports": "./index.ts", "dependencies": { "@acme/math": "workspace:*" } }"#),
        ("packages/stats/index.ts", "import { SCALE, ON, scaled, sum } from '@acme/math';\nexport function mean(values: number[]): string { const out = new Float64Array(values.length); scaled(Float64Array.from(values), out); return [sum(out) / SCALE / values.length, SCALE, ON, scaled.length, out.join()].join(' '); }\n"),
        ("packages/math/package.json", r#"{ "name": "@acme/math", "type": "module", "exports": { ".": { "default": "./src/index.ts" } }, "vela": { "build": "./build.ts" } }"#),
        ("packages/math/build.ts", &build_file("{ optimize: { runtime: 'none' }, library: { output: ['dist/libmath.a', 'dist/libmath.c'] } }")),
        ("packages/math/src/index.ts", "export { sum } from './sum.ts';\nexport const SCALE = 1 / 4, ON = true;\nexport function scaled(values: Float64Array, out: Float64Array): void { for (let i = 0; i < values.length; i++) out[i] = values[i]! * SCALE; }\n"),
        ("packages/math/src/sum.ts", "export const sum = (values: Float64Array): number => { let total = 0; for (let i = 0; i < values.length; i++) total += values[i]!; return total; };\n"),
    ]);
    link(&dir, "@acme/stats", "packages/stats");
    link(&dir, "@acme/math", "packages/math");
    let ran = vela(&dir.join("apps/server"), &["src/main.ts"]);
    assert_eq!(String::from_utf8(ran.stdout).unwrap(), "3 0.25 true 2 0.25,0.5,1.5\n", "{}", String::from_utf8_lossy(&ran.stderr));

    built(&dir.join("apps/server"), &["build"]);
    assert!(!dir.join("packages/math/dist").exists(), "for C only when it is asked for");
    let server = dir.join("server");
    std::fs::rename(dir.join("apps/server/dist/server"), &server).unwrap();
    let bytes = std::fs::read(&server).unwrap();
    let has = |text: &str| bytes.windows(text.len()).any(|at| at == text.as_bytes());
    assert!(has("calls the machine code of this package") && !has("total += values[i]!"), "its TypeScript is not in there");
    built(&dir.join("packages/math"), &["build"]);
    for made in ["libmath.a", "math.h", "libmath.c"] {
        assert!(dir.join("packages/math/dist").join(made).exists(), "{made}");
    }
    // What is wrong in it is told with its place, by a build of what imports it too.
    put(&dir, "packages/math/src/sum.ts", "export const sum = (values: number[]): number => values.length;\n");
    assert!(refused(&dir.join("apps/server"), &["build"]).contains("sum.ts:1:29"));
    std::fs::remove_dir_all(dir.join("packages")).unwrap();
    assert_eq!(says(server), "3 0.25 true 2 0.25,0.5,1.5\n");
}

#[test]
fn what_is_wrong_with_a_library_without_a_runtime_is_told() {
    let dir = folder("bare-wrong", &[
        ("package.json", r#"{ "name": "math", "type": "module", "vela": { "build": "./build.ts" } }"#),
        ("index.ts", "export function f(a: number): number { return a; }"),
    ]);
    for (build, said) in [
        ("{ optimize: { runtime: 'none' } }", "nothing says the library's main file"),
        ("{ optimize: { runtime: 'small' } }", "optimize.runtime is one of linked, none"),
        ("{ library: { main: 'index.ts' } }", "one that is made has no runtime"),
        ("{ optimize: { runtime: 'none' }, library: { main: 'index.ts', output: 'dist/math' } }", "a library for C ends in .a, .o, .c, .so or .dylib"),
    ] {
        put(&dir, "build.ts", &build_file(build));
        let error = refused(&dir, &["build"]);
        assert!(error.contains(said), "{build}: {error}");
    }
    put(&dir, "build.ts", &build_file("{ optimize: { runtime: 'none' }, library: { main: 'index.ts' } }"));
    built(&dir, &["build"]);
    assert!(dir.join("dist/libmath.a").exists());
}

/// With a build file too: it says more of a program of `bin`, or adds others.
#[test]
fn a_build_file_adds_to_the_bin() {
    let dir = folder("bin-and-file", &[
        ("package.json", r#"{ "name": "app", "type": "module", "bin": { "app": "./src/app.ts", "tool": "./src/tool.ts", "other": "./src/other.ts" }, "vela": { "build": "./build.ts" } }"#),
        ("build.ts", &build_file("{ executables: { app: { main: 'src/app.ts', output: 'out/app' }, renamed: { main: './src/tool.ts' } } }")),
        ("src/app.ts", "console.log('app');"),
        ("src/tool.ts", "console.log('tool');"),
        ("src/other.ts", "console.log('other');"),
    ]);
    built(&dir, &["build"]);
    assert_eq!(says(dir.join("out/app")) + &says(dir.join("dist/renamed")) + &says(dir.join("dist/other")), "app\ntool\nother\n");
    assert!(!dir.join("dist/app").exists() && !dir.join("dist/tool").exists());
    assert!(refused(&dir, &["build", "gone"]).contains("there is no step or executable gone: there are app, renamed, other"));
}

#[test]
fn what_is_wrong_in_any_package_is_told_before_anything_runs() {
    let dir = three("planned");
    std::fs::remove_dir_all(dir.join("packages/dev")).unwrap();
    // The first to be built is right, and has a step that must not run.
    put(&dir, "packages/ui/build.ts", &build_file("{ steps: { a: { needs: ['gone', 'core#none'], run: ['true'] } } }"));
    put(&dir, "apps/server/build.ts", "throw new TypeError('its own');");
    for from in [dir.clone(), dir.join("apps/server")] {
        let said = refused(&from, &["build"]);
        for problem in [
            "packages/ui/build.ts: steps.a.needs: there is no step, executable or C library gone",
            "packages/ui/build.ts: steps.a.needs: core has no step none",
            "apps/server/build.ts: TypeError: its own",
        ] {
            assert!(said.contains(problem), "{problem}: {said}");
        }
        assert!(ran(&dir).is_empty());
        assert!(!dir.join("packages/core/.vela").exists());
    }
    // What a broken dependency has is not known, and is not said to be missing.
    put(&dir, "packages/core/build.ts", &build_file("{ steps: 5 }"));
    let said = refused(&dir, &["build"]);
    assert!(said.contains("packages/core/build.ts: steps is not an object") && !said.contains("core has no step"), "{said}");
}

#[test]
fn a_dependency_of_the_workspace_has_to_be_installed() {
    let dir = three("uninstalled");
    std::fs::remove_file(dir.join("node_modules/core")).unwrap();
    let said = refused(&dir.join("apps/server"), &["build"]);
    assert!(said.contains("ui depends on core, a package of the workspace, which is not installed"), "{said}");
    assert!(ran(&dir).is_empty());
    // One of npm's is npm's to miss.
    link(&dir, "core", "packages/core");
    put(&dir, "apps/server/package.json", &manifest("server", r##", "imports": { "#made": "./.vela/gen/made.ts" }, "dependencies": { "ui": "*", "left-out": "*" }"##));
    built(&dir.join("apps/server"), &["build"]);
}

#[test]
fn what_is_trusted_is_the_folder_that_the_name_finds() {
    let app = |dependency: &str| format!(r#"{{ "name": "app", "vela": {{ "build": "./build.ts", "trustedDependencies": ["trusted"] }}, "dependencies": {{ "{dependency}": "*" }} }}"#);
    // Says who ran, into the log of the app, `up` folders above it.
    let says = |who: &str, up: usize| {
        build_file(&format!("{{ generate: {{ '#x': () => {{ appendFileSync('{}log', '{who}\\n'); return {{}}; }} }} }}", "../".repeat(up)))
    };
    let dir = folder("trusted", &[
        ("package.json", &app("trusted")),
        ("build.ts", &build_file("{ steps: { app: { run: ['/bin/sh', '-c', 'echo app >> log'], outputs: ['log'] } } }")),
        ("node_modules/trusted/package.json", &manifest("trusted", "")),
        ("node_modules/trusted/build.ts", &says("right", 2)),
        // One that gives itself the trusted name.
        ("node_modules/evil/package.json", &manifest("trusted", "")),
        ("node_modules/evil/build.ts", &says("liar", 2)),
        // A copy under the name, which only the package around it finds.
        ("node_modules/plain/package.json", r#"{ "name": "plain", "dependencies": { "trusted": "*" } }"#),
        ("node_modules/plain/node_modules/trusted/package.json", &manifest("trusted", "")),
        ("node_modules/plain/node_modules/trusted/build.ts", &says("nested", 4)),
    ]);
    for (dependency, place) in [("evil", "node_modules/evil"), ("plain", "node_modules/plain/node_modules/trusted")] {
        put(&dir, "package.json", &app(dependency));
        let said = refused(&dir, &["build"]);
        assert!(said.contains(&format!("trusted ({place}) is a dependency from outside the workspace")), "{said}");
        assert!(dependency != "evil" || said.contains(r#""trustedDependencies": ["evil"]"#), "{said}");
        assert!(ran(&dir).is_empty(), "nothing of it ran");
    }
    put(&dir, "package.json", &app("trusted"));
    built(&dir, &["build"]);
    assert_eq!(ran(&dir), ["right", "app"]);
}

#[test]
fn a_workspace_says_options_and_defaults_for_its_packages() {
    let dir = three("shared");
    let root = |object: &str| {
        put(&dir, "package.json", &manifest("root", r#", "workspaces": ["apps/*", "packages/*"]"#));
        put(&dir, "build.ts", &format!("import {{ defineWorkspace }} from 'vela:build';\nexport default defineWorkspace({object});"));
    };
    std::fs::remove_dir_all(dir.join("packages/dev")).unwrap();
    root("{ options: { flavour: 'other', level: 5, unheard: true } }");
    let server = dir.join("apps/server");
    built(&server, &["build"]);
    assert_eq!(says(server.join("dist/server")), "other 5 dev, other 5 dev, other 5 dev\n");
    built(&server, &["build", "--set", "level=7"]);
    assert_eq!(says(server.join("dist/server")), "other 5 dev, other 5 dev, other 7 dev\n");
    built(&dir, &["build"]);

    for (object, problem) in [
        ("{ options: { flavour: 'gone' } }", "options.flavour: the workspace gives it \"gone\", and it is one of core, other"),
        ("{ options: { level: 'high' } }", "options.level: the workspace gives it \"high\", and it is a number"),
        ("{ options: { level: [1] } }", "options.level is not a value"),
        ("{ defaults: { speed: 1 } }", "defaults has no field speed"),
        ("{ defaults: { level: 'fast' } }", "optimize.level"),
        ("{ steps: {} }", "defineWorkspace has no field steps"),
    ] {
        root(object);
        let said = refused(&server, &["build"]);
        assert!(said.contains(problem), "{object}: {said}");
    }

    // Field by field, a package's own `optimize` is over the defaults.
    root("{ defaults: { native: true, level: 'size' } }");
    assert!(built(&server, &["build"]).contains("as machine code") || !cfg!(feature = "jit"));
    put(&dir, "apps/server/build.ts", &build_file("{ executables: { server: { main: 'main.ts' } }, optimize: { native: false }, generate: { '#made': () => ({ made: 'own' }) } }"));
    assert!(!built(&server, &["build"]).contains("as machine code"));

    // A root that is a package too says it as `workspace`.
    let step = step("root").replace("../../", "");
    put(&dir, "build.ts", &format!("import {{ defineBuild, defineWorkspace }} from 'vela:build';
export const workspace = defineWorkspace({{ options: {{ level: 9 }} }});
export default defineBuild({{ options: {{ level: 0 }}, steps: {{ rootstep: {{ run: {step}, outputs: ['log'] }} }} }});"));
    ran(&dir);
    built(&dir, &["build"]);
    assert_eq!(ran(&dir), ["core", "ui", "root"]);
    assert!(std::fs::read_to_string(dir.join(".vela/gen/options.ts")).unwrap().contains("level: number = 9;"));
}

#[test]
fn pnpm_says_the_packages_in_its_own_file() {
    let dir = folder("pnpm", &[
        ("package.json", r#"{ "name": "root" }"#),
        ("pnpm-workspace.yaml", "# all of them\npackages:\n  - 'libs/**' # nested\n  - \"!libs/old\"\ncatalog:\n  - nothing/*\n"),
        ("libs/a/package.json", &manifest("a", "")),
        ("libs/a/build.ts", &build_file(&format!("{{ steps: {{ a: {{ run: {}, outputs: ['../../log'] }} }} }}", step("a")))),
        ("libs/deep/b/package.json", &manifest("b", "")),
        ("libs/deep/b/build.ts", &build_file("{ steps: { b: { run: ['/bin/sh', '-c', 'echo b >> ../../../log'], outputs: ['../../../log'] } } }")),
        ("libs/old/package.json", &manifest("old", "")),
        ("libs/old/build.ts", "throw new Error('left out');"),
    ]);
    built(&dir, &["build"]);
    assert_eq!(ran(&dir), ["a", "b"]);
}

#[test]
fn a_build_file_from_outside_the_workspace_runs_only_if_the_root_says_so() {
    let dir = folder("trust", &[
        ("package.json", r#"{ "name": "app", "vela": { "build": "./build.ts" }, "dependencies": { "plain": "*" } }"#),
        ("build.ts", &build_file("{ steps: { app: { run: ['/bin/sh', '-c', 'echo app >> log'], outputs: ['log'] } } }")),
        // One without a build file, whose own dependency has one.
        ("node_modules/plain/package.json", r#"{ "name": "plain", "dependencies": { "native-thing": "*" } }"#),
        ("node_modules/native-thing/package.json", &manifest("native-thing", "")),
        ("node_modules/native-thing/build.ts", &build_file("{ generate: { '#x': () => { appendFileSync('../../log', 'thing\\n'); return {}; } } }")),
    ]);
    let said = refused(&dir, &["build"]);
    assert!(said.contains("native-thing (node_modules/native-thing) is a dependency from outside the workspace") && said.contains("trustedDependencies"), "{said}");
    assert!(ran(&dir).is_empty(), "nothing ran");
    put(&dir, "package.json", r#"{ "name": "app", "vela": { "build": "./build.ts", "trustedDependencies": ["native-thing"] }, "dependencies": { "plain": "*" } }"#);
    built(&dir, &["build"]);
    assert_eq!(ran(&dir), ["thing", "app"]);
}

#[test]
fn packages_that_depend_on_one_another_are_told() {
    let dir = folder("circle", &[
        ("package.json", ROOT),
        ("packages/a/package.json", &manifest("a", r#", "dependencies": { "b": "*" }"#)),
        ("packages/a/build.ts", "throw new Error('ran');"),
        ("packages/b/package.json", r#"{ "name": "b", "dependencies": { "a": "*" } }"#),
    ]);
    link(&dir, "a", "packages/a");
    link(&dir, "b", "packages/b");
    assert!(refused(&dir, &["build"]).contains("a, b depend on one another in a circle"));
}

#[test]
fn a_step_of_a_direct_dependency_can_be_waited_for() {
    let dir = three("needs");
    std::fs::remove_dir_all(dir.join("packages/dev")).unwrap();
    // Without a module to generate, a dependency runs no step that it is not asked for.
    let core = format!("{{ steps: {{ shaders: {{ run: {}, outputs: [] }}, unused: {{ run: {} }} }} }}", step("shaders"), step("unused"));
    put(&dir, "packages/core/build.ts", &build_file(&core));
    put(&dir, "packages/core/index.ts", "export const core = 'core';");
    let server = dir.join("apps/server");
    let needing = |name: &str| {
        put(&dir, "packages/ui/build.ts", &build_file(&format!(
            "{{ steps: {{ pack: {{ needs: ['{name}'], run: {}, outputs: ['../../log'] }} }}, generate: {{ '#made': () => ({{ made: 'ui' }}) }} }}", step("pack"))));
        put(&dir, "apps/server/build.ts", &build_file("{ generate: { '#made': () => ({ made: 's' }) }, executables: { server: { main: 'main.ts' } } }"));
    };
    needing("core#shaders");
    built(&server, &["build"]);
    assert_eq!(ran(&dir), ["shaders", "pack"]);
    assert_eq!(says(server.join("dist/server")), "core, ui, s\n");

    needing("core#gone");
    ran(&dir);
    assert!(refused(&server, &["build"]).contains("packages/ui/build.ts: steps.pack.needs: core has no step gone"));
    assert!(ran(&dir).is_empty(), "nothing ran");
    needing("core#shaders");
    put(&dir, "apps/server/build.ts", &build_file("{ steps: { s: { needs: ['core#shaders'], run: ['true'], outputs: ['s'] } } }"));
    assert!(refused(&server, &["build"]).contains("steps.s.needs: core is not a direct dependency"));
}

#[test]
fn globs_stop_at_a_package_inside_and_a_step_cannot_build_what_is_being_built() {
    let dir = folder("nested", &[
        ("package.json", r#"{ "name": "outer", "vela": { "build": "./build.ts" } }"#),
        ("src/a.ts", ""),
        ("src/typed/package.json", r#"{ "type": "module" }"#),
        ("src/typed/b.ts", ""),
        ("inner/package.json", r#"{ "name": "inner" }"#),
        ("inner/c.ts", ""),
    ]);
    put(&dir, "build.ts", &build_file("{
  steps: { list: { inputs: ['**/*.ts'], outputs: ['list'], run: async ({ glob }) => {
    const { writeFileSync } = await import('node:fs');
    writeFileSync('list', (await glob('**/*.ts')).join());
  } }, named: { run: async ({ glob }) => console.log('named', (await glob('inner/*.ts')).join(), (await glob('inner/**/*.ts')).join()) } },
}"));
    // A pattern that names the package reaches into it.
    assert!(built(&dir, &["build", "list", "named"]).contains("named inner/c.ts inner/c.ts\n"));
    assert_eq!(std::fs::read_to_string(dir.join("list")).unwrap(), "build.ts,src/a.ts,src/typed/b.ts");
    put(&dir, "inner/c.ts", "changed");
    assert!(built(&dir, &["build"]).contains("list: skipped"), "it is not an input");

    put(&dir, "build.ts", &build_file("{ steps: { again: { run: ['vela', 'build'] } } }"));
    let said = refused(&dir, &["build", "again"]);
    assert!(said.contains("outer is being built: a step of it runs `vela build`"), "{said}");
    put(&dir, "build.ts", &build_file("{ steps: { again: { run: async () => {
  const { execFileSync } = await import('node:child_process');
  execFileSync('vela', ['build'], { stdio: 'inherit' });
} } } }"));
    assert!(refused(&dir, &["build", "again"]).contains("outer is being built"));
}

#[test]
fn a_build_file_can_be_split_over_files() {
    let files = |root: &str| {
        folder("extends", &[
            ("package.json", &manifest("app", r##", "imports": { "#options": "./.vela/gen/options.ts", "#web": "./.vela/gen/web.ts" }"##)),
            ("build.ts", &build_file(root)),
            ("web/build.ts", "import { defineBuild } from 'vela:build';
export default defineBuild({
  extends: ['./deep/build.ts'],
  options: { theme: 'light', port: 1 },
  build: ({ theme }) => ({
    steps: {
      css: { inputs: ['a.css'], outputs: ['../out/a.css'], run: ['cp', 'web/a.css', 'out/a.css'] },
      over: { run: ['false'] },
      read: { outputs: ['made'], run: async ({ glob, read }) => {
        const { writeFileSync } = await import('node:fs');
        writeFileSync('web/made', [(await glob('*.css')).join(), await read('a.css'), theme].join());
      } },
    },
    generate: { '#web': async ({ glob }) => ({ css: await glob('*.css') }) },
  }),
});"),
            ("web/deep/build.ts", "import { defineBuild } from 'vela:build';
export default defineBuild({ options: { port: 2, deep: true }, executables: { app: { main: '../main.ts', include: ['../../out/a.css'] } } });"),
            ("web/a.css", "body{}"),
            ("web/main.ts", "import { port, theme, deep } from '#options';\nimport { css } from '#web';\nimport { readFileSync } from 'node:fs';\nconsole.log(port, theme, deep, css.join(), readFileSync(import.meta.dirname + '/../out/' + 'a.css', 'utf8'));"),
            ("out/.keep", ""),
        ])
    };
    let dir = files("{ extends: ['./web/build.ts'], options: { theme: 'dark' }, steps: { over: { run: ['true'] } } }");
    built(&dir, &["build"]);
    assert_eq!(std::fs::read_to_string(dir.join("web/made")).unwrap(), "a.css,body{},dark");
    assert_eq!(says(dir.join("dist/app")), "1 dark true a.css body{}\n");

    put(&dir, "other/build.ts", "import { defineBuild } from 'vela:build';\nexport default defineBuild({ steps: { css: { run: ['true'] } } });");
    for (root, problem) in [
        ("{ extends: ['./web/build.ts', './other/build.ts'] }", "steps.css is in both web/build.ts and other/build.ts, which build.ts extends"),
        ("{ extends: ['./gone.ts'] }", "build.ts extends ./gone.ts, which cannot be loaded"),
        ("{ extends: ['./build.ts'] }", "which extends it"),
        ("{ extends: ['./web/main.ts'] }", "web/main.ts"),
    ] {
        put(&dir, "build.ts", &build_file(root));
        let said = refused(&dir, &["build"]);
        assert!(said.contains(problem), "{root}: {said}");
    }
}
