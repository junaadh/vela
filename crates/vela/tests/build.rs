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
        ("{ executables: { a: { main: 'main.ts' } } }", &["c"], "there is no step or executable c: there are a"),
        ("{ extends: 5 }", &[], "extends is not a list of texts"),
        ("{ executables: { a: { main: 'main.ts' } }, optimize: { native: 'all' } }", &[], "optimize.native is one of true, false, only"),
        ("{}", &[], "it names no executables"),
        ("{ steps: { a: { run: ['true'] }, b: { run: ['true'] } } }", &[], "its steps have no outputs, and so run only when they are asked for, as `vela build a`: there are a, b"),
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
    assert!(refused(&dir, &["build", "main.ts", "--set", "a=1"]).contains("--package are for a build file"));
    assert!(refused(&dir, &["build", "-o", "x"]).contains("the build file says them"));
}

/// A build file that is this object.
fn defined(dir: &Path, object: &str) {
    std::fs::write(dir.join("build.ts"), format!("import {{ defineBuild }} from 'vela:build';\nexport default defineBuild({object});")).unwrap();
}

/// What the build printed, when it did all it was asked.
fn printed(dir: &Path, args: &[&str]) -> String {
    let output = vela(dir, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn put(dir: &Path, path: &str, text: &str) {
    std::fs::write(dir.join(path), text).unwrap();
}

/// A command that says in `log` that it ran, and then does `rest`.
fn step(name: &str, rest: &str) -> String {
    format!("['/bin/sh', '-c', 'echo {name} >> log; {rest}']")
}

#[test]
fn steps_run_in_the_order_their_files_and_needs_give() {
    let dir = folder("order", &[("package.json", MANIFEST), ("main.ts", "console.log('main');"), ("in.txt", "text")]);
    let (first, second, sign, other, start) = (
        step("first", "mkdir -p mid && cp in.txt mid/a.txt"),
        step("second", "mkdir -p out && cp mid/a.txt out/b.txt"),
        step("sign", "cp dist/server signed"),
        step("other", "true"),
        step("start", "dist/server >> log"),
    );
    // Declared in the opposite order of the one they must run in.
    defined(&dir, &format!("{{
  steps: {{
    sign: {{ needs: ['server'], run: {sign}, outputs: ['signed'] }},
    start: {{ needs: ['server', 'other'], run: {start} }},
    second: {{ run: {second}, inputs: ['mid/**/*.txt'], outputs: ['out/b.txt'] }},
    other: {{ run: {other} }},
    first: {{ run: {first}, inputs: ['in.txt'], outputs: ['mid/a.txt'] }},
  }},
  executables: {{ server: {{ main: 'main.ts', output: 'dist/server', include: ['out'] }}, bare: {{ main: 'main.ts' }} }},
}}"));
    printed(&dir, &["build"]);
    // What says nothing of what it writes is a command, which has to be asked for.
    assert_eq!(read(&dir, "log"), "first\nsecond\nsign\n");
    assert_eq!(std::fs::read(dir.join("signed")).unwrap(), std::fs::read(dir.join("dist/server")).unwrap());
    assert!(dir.join("dist/bare").exists());

    // Naming an executable runs what it needs, and no more.
    let again = |args: &[&str]| {
        for path in ["log", "mid", "out", "dist", ".vela"] {
            let _ = std::fs::remove_file(dir.join(path));
            let _ = std::fs::remove_dir_all(dir.join(path));
        }
        printed(&dir, args);
        std::fs::read_to_string(dir.join("log")).unwrap_or_default()
    };
    assert_eq!(again(&["build", "server"]), "first\nsecond\n");
    assert!(dir.join("dist/server").exists() && !dir.join("dist/bare").exists());
    assert_eq!(again(&["build", "second"]), "first\nsecond\n");
    assert!(!dir.join("dist").exists());
    assert_eq!(again(&["build", "sign", "other"]), "other\nfirst\nsecond\nsign\n");
    assert!(dir.join("dist/server").exists() && !dir.join("dist/bare").exists());
    assert_eq!(again(&["build", "start"]), "first\nsecond\nother\nstart\nmain\n");
    assert_eq!(again(&["build", "other", "bare"]), "other\n");
    assert!(!dir.join("dist/server").exists() && dir.join("dist/bare").exists());
    assert_eq!(again(&["build", "bare"]), "");

    assert_eq!(again(&["build", "--prepare"]), "first\nsecond\n");
    assert!(!dir.join("dist").exists(), "--prepare builds no executable");
    assert_eq!(again(&["build", "--prepare", "server"]), "first\nsecond\n");
    assert!(refused(&dir, &["build", "--prepare", "sign"]).contains("sign needs an executable"));
    assert!(refused(&dir, &["build", "gone"]).contains("there is no step or executable gone: there are sign, start, second, other, first, server, bare"));
}

#[test]
fn what_is_wrong_in_steps_is_all_told_before_anything_runs() {
    let dir = folder("steps-wrong", &[("package.json", MANIFEST), ("main.ts", "")]);
    let ran = step("ran", "true");
    defined(&dir, &format!("{{
  steps: {{
    ok: {{ run: {ran} }},
    a: {{ run: ['true'], needs: ['gone', 'b'] }},
    b: {{ run: ['true'], needs: ['a'] }},
    c: {{ run: ['true'], outputs: ['x'] }},
    d: {{ run: ['true'], outputs: ['./x'] }},
    e: {{ run: ['true'], needs: ['e'] }},
    f: {{ run: ['true'], inputs: ['g.out'], outputs: ['f.out'] }},
    g: {{ run: ['true'], inputs: ['*.out'], outputs: ['g.out'] }},
    h: {{ run: 'echo' }},
    server: {{ run: ['true'], colour: 1 }},
  }},
  generate: {{ routes: () => ({{}}), '#options': () => ({{}}), '#../x': () => ({{}}), '#n': 5 }},
  options: {{ o: true }},
  executables: {{ server: {{ main: 'main.ts', needs: ['nothing'] }} }},
}}"));
    let said = refused(&dir, &["build"]);
    for problem in [
        "steps.a.needs: there is no step, executable or C library gone",
        "steps.a, steps.b wait for one another in a circle",
        "steps.d and steps.c have the same output, x",
        "steps.e waits for itself",
        "steps.f, steps.g wait for one another in a circle",
        "steps.h.run is not a command",
        "steps.server has no field colour",
        "generate['routes']: the name of a module",
        "generate['#options']: #options is made of the options",
        "generate['#../x']: the name of a module",
        "generate['#n'] is not a function",
        "server is the name of two parts",
        "executables.server.needs: there is no step, executable or C library nothing",
    ] {
        assert!(said.contains(&format!("build.ts: {problem}")), "{problem}: {said}");
    }
    assert!(!dir.join("log").exists() && !dir.join(".vela").exists() && !dir.join("dist").exists());
}

/// `native: 'only'` refuses a program that is not all machine code, which none is as yet.
#[cfg(feature = "jit")]
#[test]
fn a_build_file_can_ask_for_machine_code_only() {
    let dir = folder("only", &[("package.json", MANIFEST), ("main.ts", "export function* each() {\n  yield 1;\n}\n")]);
    defined(&dir, "{ executables: { a: { main: 'main.ts' } }, optimize: { native: 'only' } }");
    let said = refused(&dir, &["build"]);
    assert!(said.contains("not all of it has machine code") && said.contains("main.ts:2"), "{said}");
    assert!(!dir.join("dist/a").exists());
}

/// What `new Function` would make while the program runs, a step makes before: as in docs/build.md.
#[test]
fn a_step_makes_code_that_the_program_imports() {
    let dir = folder("code", &[
        ("package.json", MANIFEST),
        ("schema.json", r#"{"fields":["name","text"]}"#),
        ("main.ts", "import { check } from './check.ts';\nconsole.log(check({ name: 'a', text: 'b' }), check({ name: 'a', text: 1 }));"),
        ("build.ts", "import { defineBuild } from 'vela:build';
import { writeFileSync } from 'node:fs';
export default defineBuild({
  steps: {
    check: {
      inputs: ['schema.json'],
      outputs: ['check.ts'],
      run: async ({ read }) => {
        const tests = JSON.parse(await read('schema.json')).fields.map((name: string) => `typeof value.${name} === 'string'`);
        writeFileSync('check.ts', `export const check = (value: any): boolean => ${tests.join(' && ')};\\n`);
      },
    },
  },
  executables: { app: { main: 'main.ts', needs: ['check'] } },
});"),
    ]);
    built(&dir, &["build"]);
    assert_eq!(says(dir.join("dist/app")), "true false\n");
}

#[test]
fn a_step_that_fails_or_writes_nothing_stops_the_build() {
    let dir = folder("fails", &[("package.json", MANIFEST), ("main.ts", "")]);
    let (bad, later) = (step("bad", "exit 7"), step("later", "true"));
    defined(&dir, &format!("{{ steps: {{ bad: {{ run: {bad} }}, later: {{ run: {later}, needs: ['bad'] }} }}, executables: {{ a: {{ main: 'main.ts', needs: ['later'] }} }} }}"));
    let output = vela(&dir, &["build"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("build.ts: steps.bad: /bin/sh ended with code 7"), "{output:?}");
    assert_eq!(read(&dir, "log"), "bad\n");
    assert!(!dir.join("dist").exists());

    defined(&dir, "{ steps: { empty: { run: ['true'], outputs: ['made'] } } }");
    assert!(refused(&dir, &["build"]).contains("steps.empty did not write made"));
    defined(&dir, "{ steps: { none: { run: ['no-such-command'] } } }");
    assert!(refused(&dir, &["build", "none"]).contains("steps.none: cannot run no-such-command"));
    defined(&dir, "{ steps: { thrown: { run: () => { throw new TypeError('in a step'); } } } }");
    let said = refused(&dir, &["build", "thrown"]);
    assert!(said.contains("steps.thrown: TypeError: in a step"), "{said}");
}

#[test]
fn a_step_sees_few_variables_and_the_packages_commands() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("environment", &[
        ("package.json", "{}"),
        ("node_modules/.bin/tool", "#!/bin/sh\necho above\n"),
        ("node_modules/.bin/other", "#!/usr/bin/env node\nconsole.log('by node');\n"),
        ("app/package.json", MANIFEST),
        ("app/node_modules/.bin/tool", "#!/bin/sh\necho own\n"),
    ]);
    for path in ["node_modules/.bin/tool", "node_modules/.bin/other", "app/node_modules/.bin/tool"] {
        std::fs::set_permissions(dir.join(path), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let app = dir.join("app");
    let seen = "echo ${SHOWN-none} ${HIDDEN-none} ${HOME:+home} > seen; tool >> seen; other >> seen";
    defined(&app, &format!("{{ steps: {{
  command: {{ run: ['/bin/sh', '-c', '{seen}'], env: ['SHOWN'], outputs: ['seen'] }},
  function: {{ run: async () => {{
    const {{ writeFileSync }} = await import('node:fs');
    const {{ execFileSync }} = await import('node:child_process');
    writeFileSync('function', [process.env.SHOWN, process.env.HIDDEN ?? 'none', execFileSync('tool', {{ encoding: 'utf8' }})].join(' '));
  }}, env: ['SHOWN'], outputs: ['function'] }},
  after: {{ run: () => console.log(process.env.HIDDEN), needs: ['function'] }},
}}, generate: {{ '#all': () => ({{ hidden: process.env.HIDDEN }}) }} }}"));
    let output = Command::new(env!("CARGO_BIN_EXE_vela")).args(["build", "command", "after"]).current_dir(&app)
        .env("SHOWN", "shown").env("HIDDEN", "hidden").env("NO_COLOR", "1").output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(read(&app, "seen"), "shown none home\nown\nby node\n");
    assert_eq!(read(&app, "function"), "shown none own\n");
    // Only while a step runs.
    assert!(read(&app, ".vela/gen/all.ts").contains("export const hidden = \"hidden\";"));
}

#[test]
fn modules_are_generated_after_the_steps_and_before_the_executables() {
    let manifest = r##"{ "name": "app", "type": "module", "imports": { "#routes": "./.vela/gen/routes.ts" }, "vela": { "build": "./build.ts" } }"##;
    let dir = folder("generate", &[
        ("package.json", manifest),
        ("main.ts", "import { routes, deep } from '#routes';\nconsole.log(routes.join(), deep.a[1]);"),
        ("src/b.ts", ""),
    ]);
    defined(&dir, "{
  steps: { more: { run: ['/bin/sh', '-c', 'echo > src/a.ts'], outputs: ['src/a.ts'] } },
  generate: { '#routes': async ({ glob, read, mode }) => ({ routes: await glob('src/*.ts'), deep: { a: [mode, null, 1.5, true] }, main: (await read('main.ts')).length }) },
  executables: { app: { main: 'main.ts', output: 'app' } },
}");
    printed(&dir, &["build"]);
    assert_eq!(says(dir.join("app")), "src/a.ts,src/b.ts null\n");
    let module = dir.join(".vela/gen/routes.ts");
    assert!(read(&dir, ".vela/gen/routes.ts").contains("export const deep = {\"a\":[\"dev\",null,1.5,true]};\n"));
    let before = std::fs::metadata(&module).unwrap().modified().unwrap();
    printed(&dir, &["build", "--prepare"]);
    assert_eq!(std::fs::metadata(&module).unwrap().modified().unwrap(), before);

    // A step that reads a module waits for it.
    defined(&dir, "{
  steps: { copy: { run: ['cp', '.vela/gen/x.ts', 'copy'], inputs: ['.vela/gen/x.ts'], outputs: ['copy'] } },
  generate: { '#x': () => ({ one: 1 }) },
}");
    printed(&dir, &["build"]);
    assert!(read(&dir, "copy").contains("export const one = 1;"));

    for (made, problem) in [
        ("({ a: () => 1 })", "generate['#x'].a is not a JSON value"),
        ("({ a: { b: [1, undefined] } })", "generate['#x'].a.b[1] is not a JSON value"),
        ("({ a: new Date(0) })", "generate['#x'].a is not a JSON value"),
        ("({ a: 0 / 0 })", "generate['#x'].a is not a JSON value"),
        ("({ 'a-b': 1 })", "generate['#x'].a-b: a module cannot export this name"),
        ("5", "generate['#x'] did not return an object"),
    ] {
        defined(&dir, &format!("{{ generate: {{ '#x': () => {made} }} }}"));
        let said = refused(&dir, &["build"]);
        assert!(said.contains(problem), "{made}: {said}");
    }
}

#[test]
fn a_step_is_skipped_when_nothing_it_depends_on_changed() {
    let dir = folder("cache", &[("package.json", MANIFEST), ("src/a.txt", "a"), ("main.ts", "")]);
    let file = |flag: &str| {
        let (copy, after) = (step("copy", &format!("cat src/*.txt > out; : {flag}")), step("after", "cp out last"));
        defined(&dir, &format!("{{ steps: {{
  copy: {{ run: {copy}, inputs: ['src'], outputs: ['out'], env: ['V'] }},
  after: {{ run: {after}, needs: ['copy'], outputs: ['last'] }},
  always: {{ run: ['/bin/sh', '-c', 'echo always >> log'] }},
}} }}"));
    };
    let ran = |variable: &str| {
        let _ = std::fs::remove_file(dir.join("log"));
        let output = Command::new(env!("CARGO_BIN_EXE_vela")).args(["build", "after", "always"]).current_dir(&dir).env("V", variable).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        (read(&dir, "log"), String::from_utf8(output.stdout).unwrap())
    };
    let all = "copy\nafter\nalways\n";
    file("one");
    assert_eq!(ran("1").0, all);
    assert_eq!(ran("1"), ("always\n".to_owned(), "copy: skipped, nothing changed\nafter: skipped, nothing changed\n".to_owned()));
    put(&dir, "src/a.txt", "changed");
    assert_eq!(ran("1").0, all, "an input");
    put(&dir, "src/b.txt", "b");
    assert_eq!(ran("1").0, all, "a new input");
    assert_eq!(ran("2").0, all, "a variable, and so what needs it");
    file("two");
    assert_eq!(ran("2").0, all, "the command");
    put(&dir, "last", "touched");
    assert_eq!(ran("2").0, "after\nalways\n", "an output");
    std::fs::remove_file(dir.join("out")).unwrap();
    assert_eq!(ran("2").0, "copy\nalways\n", "a missing output, made as before");
}

#[test]
fn a_function_step_is_skipped_when_what_it_read_is_as_it_was() {
    let dir = folder("cache-function", &[
        ("package.json", MANIFEST),
        ("part.ts", "export const mark = 'one';"),
        ("read.txt", "r"),
        ("g/a", "a"),
        ("unread.txt", "u"),
        ("later.ts", "export {};"),
    ]);
    std::fs::write(dir.join("build.ts"), "import { defineBuild } from 'vela:build';
import { appendFileSync, writeFileSync } from 'node:fs';
import { mark } from './part.ts';
export default defineBuild({
  options: { o: 'x' },
  steps: {
    f: { outputs: ['g/out'], run: async ({ glob, read, mode, options }) => {
      appendFileSync('log', 'f ');
      await import('./later.ts');
      writeFileSync('g/out', [mark, mode, options.o, await read('read.txt'), (await glob('g/*')).length].join());
    } },
  },
});").unwrap();
    let ran = |args: &[&str]| {
        let _ = std::fs::remove_file(dir.join("log"));
        printed(&dir, &[&["build"], args].concat());
        dir.join("log").exists()
    };
    assert!(ran(&[]));
    // The second run finds its own output where it globs, which is not a change.
    assert!(!ran(&[]));
    put(&dir, "unread.txt", "changed");
    assert!(!ran(&[]));
    for (path, text) in [("read.txt", "changed"), ("g/a", "changed"), ("g/b", "b"), ("part.ts", "export const mark = 'two';"), ("later.ts", "export const a = 1;")] {
        put(&dir, path, text);
        assert!(ran(&[]), "{path}");
        assert!(!ran(&[]), "{path}");
    }
    assert!(ran(&["--release"]));
    assert!(ran(&["--set", "o=y"]));
    let build = read(&dir, "build.ts") + "\n// changed";
    put(&dir, "build.ts", &build);
    assert!(ran(&["--set", "o=y"]));
}

const NATIVE: &str = r##"{
  "name": "app", "type": "module",
  "imports": { "#counter": { "types": "./native/counter.d.ts", "default": "./.vela/gen/counter.js" } },
  "vela": { "build": "./build.ts" }
}"##;
const COUNTER: &str = "import type { Ptr, i32, usize } from 'vela:ffi';
export function counter_new(from: i32): Ptr<'Counter'>;
export function counter_next(counter: Ptr<'Counter'>): i32;
export function counter_free(counter: Ptr<'Counter'>): void;
export function sum(values: Float64Array, count: usize): number;
export function greeting(): string;
";
const HEADER: &str = "#include <stddef.h>
#include <stdint.h>
typedef struct Counter Counter;
Counter *counter_new(int32_t from);
int32_t counter_next(Counter *counter);
void counter_free(Counter *counter);
double sum(const double *values, size_t count);
const char *greeting(void);
";
const SOURCE: &str = "#include <stdlib.h>
#include \"counter.h\"
#include \"greeting.h\"
struct Counter { int32_t count; };
Counter *counter_new(int32_t from) { Counter *made = malloc(sizeof *made); made->count = from; return made; }
int32_t counter_next(Counter *counter) { return counter->count++; }
void counter_free(Counter *counter) { free(counter); }
double sum(const double *values, size_t count) { double all = 0; for (size_t i = 0; i < count; i++) all += values[i]; return all; }
const char *greeting(void) { return GREETING; }
";

/// A package with a C library, a part of which a step writes.
#[cfg(feature = "ffi")]
fn with_c(name: &str) -> PathBuf {
    let dir = folder(name, &[
        ("package.json", NATIVE),
        ("greeting.txt", "hello from C"),
        ("native/counter.d.ts", COUNTER),
        ("native/counter.h", HEADER),
        ("native/counter.c", SOURCE),
        ("src/main.ts", "import { counter_new, counter_next, counter_free, sum, greeting } from '#counter';
const counter = counter_new(41);
counter_next(counter);
console.log(counter_next(counter), sum(new Float64Array([1, 2.5]), 2), greeting());
counter_free(counter);"),
    ]);
    put(&dir, "build.ts", "import { writeFileSync } from 'node:fs';
import { defineBuild } from 'vela:build';
export default defineBuild({
  steps: {
    greeting: {
      run: async ({ read }) => writeFileSync('native/greeting.h', `#define GREETING ${JSON.stringify(await read('greeting.txt'))}\\n`),
      inputs: ['greeting.txt'], outputs: ['native/greeting.h'],
    },
  },
  native: { '#counter': { header: 'native/counter.h', sources: ['native/*.c'], needs: ['greeting'] } },
  executables: { app: { main: 'src/main.ts' } },
});");
    dir
}

#[cfg(feature = "ffi")]
#[test]
fn a_program_calls_the_c_of_its_package() {
    let dir = with_c("c");
    // By name, so only what it needs is done.
    built(&dir, &["build", "app"]);
    let program = dir.parent().unwrap().join("c-app");
    std::fs::rename(dir.join("dist/app"), &program).unwrap();
    let kept = dir.with_file_name("c-kept");
    let _ = std::fs::remove_dir_all(&kept);
    std::fs::rename(&dir, &kept).unwrap();
    // The library is in the executable.
    assert_eq!(says(program), "42 3.5 hello from C\n");
    std::fs::rename(&kept, &dir).unwrap();

    // A changed input goes through the step, the C and the program.
    put(&dir, "greeting.txt", "hello again");
    built(&dir, &["build", "--release"]);
    assert_eq!(says(dir.join("dist/app")), "42 3.5 hello again\n");
}

#[cfg(feature = "ffi")]
#[test]
fn what_is_prepared_runs_without_an_executable() {
    let dir = with_c("c_prepared");
    built(&dir, &["build", "--prepare"]);
    assert!(!dir.join("dist").exists());
    assert_eq!(printed(&dir, &["src/main.ts"]), "42 3.5 hello from C\n");
}

#[cfg(feature = "ffi")]
#[test]
fn a_c_library_that_is_wrong_stops_the_build() {
    let dir = with_c("c_wrong");
    put(&dir, "native/counter.d.ts", &COUNTER.replace("from: i32", "from: usize"));
    let said = refused(&dir, &["build"]);
    assert!(said.contains("`counter_new` is not as the header has it: native/counter.d.ts:2 says"), "{said}");
    put(&dir, "native/counter.d.ts", &COUNTER.replace("from: i32", "from: any").replace("count: usize", "count?: usize"));
    let said = refused(&dir, &["build"]);
    assert!(said.contains("`any` is not a C type") && said.contains("parameter `count` is optional"), "{said}");
    assert!(!dir.join("dist").exists());

    // Told with the rest, before anything is done.
    put(&dir, "package.json", &NATIVE.replace("counter.js", "other.js"));
    defined(&dir, "{ native: {
  '#counter': { header: 1, sourcs: [], level: 'fast', link: { library: [] }, needs: ['nothing'] }, 'counter': {},
} }");
    let said = refused(&dir, &["build"]);
    for problem in [
        "native['#counter'] has no field sourcs",
        "native['#counter'].header is not a text",
        "native['#counter'].level is one of none, speed, size",
        "native['#counter'].link has no field library",
        "native['#counter']: package.json has to say where it is, \"imports\": { \"#counter\": { \"types\": \"./its-functions.d.ts\", \"default\": \"./.vela/gen/counter.js\" } }",
        "native['counter']: the name of a C library is # and letters, digits, - or _",
    ] {
        assert!(said.contains(problem), "{problem}\n{said}");
    }
}

/// A link of the whole program takes the runtime as a library, which tests do not build.
#[cfg(feature = "ffi")]
fn can_link_whole() -> bool {
    let library = Path::new(env!("CARGO_BIN_EXE_vela")).with_file_name("libvela_runtime.a");
    if !library.is_file() {
        eprintln!("skipped: no {}; make it with `cargo build --release -p vela-runtime`", library.display());
    }
    library.is_file()
}

/// A package with C in a source, in a static library and, on macOS, in a framework, and a function
/// that runs long enough to have machine code.
#[cfg(feature = "ffi")]
fn whole(name: &str, link: &str) -> PathBuf {
    let dir = folder(name, &[
        ("package.json", r##"{
  "name": "app", "type": "module",
  "imports": { "#counter": { "types": "./native/counter.d.ts", "default": "./.vela/gen/counter.js" } },
  "vela": { "build": "./build.ts" }
}"##),
        ("native/counter.d.ts", "import type { i32 } from 'vela:ffi';
export function twice(value: i32): i32;
export function kept(value: i32): i32;
export function framework_length(): i32;
"),
        ("native/counter.h", "#include <stdint.h>
int32_t twice(int32_t value);
int32_t kept(int32_t value);
int32_t framework_length(void);
"),
        ("native/counter.c", "#include \"counter.h\"
int32_t twice(int32_t value) { return value * 2; }
#ifdef __APPLE__
#include <CoreFoundation/CoreFoundation.h>
int32_t framework_length(void) { return (int32_t)CFStringGetLength(CFSTR(\"four\")); }
#else
int32_t framework_length(void) { return 4; }
#endif
"),
        ("archive/kept.c", "#include <stdint.h>
int32_t kept(int32_t value) { return value + 1; }
"),
        ("src/main.ts", "import { twice, kept, framework_length } from '#counter';
function mix(a: number, b: number) { return (a * 31 + b) % 1000003; }
function run(n: number) { let h = 0; for (let i = 0; i < n; i++) h = mix(h, i); return h; }
let all = 0;
for (let k = 0; k < 40; k++) all = mix(all, run(20000));
console.log(twice(21), kept(41), framework_length(), all);
"),
    ]);
    for command in [["cc", "-c", "kept.c", "-o", "kept.o"].as_slice(), &["ar", "rcs", "libkept.a", "kept.o"]] {
        assert!(Command::new(command[0]).args(&command[1..]).current_dir(dir.join("archive")).status().unwrap().success());
    }
    put(&dir, "build.ts", &format!("import {{ defineBuild }} from 'vela:build';
export default defineBuild({{
  native: {{ '#counter': {{
    header: 'native/counter.h', sources: ['native/*.c'], link: {{ objects: ['archive/libkept.a'] }},
    macos: {{ link: {{ frameworks: ['CoreFoundation'] }} }},
  }} }},
  executables: {{ app: {{ main: 'src/main.ts' }} }},
  optimize: {{ native: true, link: '{link}' }},
}});"));
    dir
}

/// What the program prints, with no machine code made while it runs, and how much it had.
#[cfg(feature = "ffi")]
fn ran_ahead(program: &Path) -> (String, usize) {
    let output = Command::new(program).current_dir("/").env("VELA_JIT", "ahead").env("VELA_JIT_COUNT", "1").output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stderr).unwrap();
    let count = said.split_whitespace().find_map(|word| word.parse().ok()).expect("a count");
    (String::from_utf8(output.stdout).unwrap(), count)
}

#[cfg(feature = "ffi")]
fn has_table(program: &Path) -> bool {
    let flags: &[&str] = if cfg!(target_os = "macos") { &["-g", "-U"] } else { &["-D", "--defined-only"] };
    let output = Command::new("nm").args(flags).arg(program).output().unwrap();
    String::from_utf8_lossy(&output.stdout).contains("vela_native_table")
}

#[cfg(feature = "ffi")]
#[test]
fn a_whole_program_is_linked_with_its_machine_code_and_c() {
    if !can_link_whole() {
        return;
    }
    // Node 26 gives the last of these for the same functions.
    let expected = "42 42 4 901202\n";
    for (link, linked) in [("whole", true), ("separate", false)] {
        let dir = whole(&format!("link_{link}"), link);
        built(&dir, &["build"]);
        let program = dir.with_file_name(format!("link_{link}-app"));
        std::fs::rename(dir.join("dist/app"), &program).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        // The table is in the executable only when it is linked there, and then the program's
        // own archive is empty: code that runs ahead comes from it.
        assert_eq!(has_table(&program), linked, "{link}");
        let (said, count) = ran_ahead(&program);
        assert_eq!(said, expected, "{link}");
        assert!(count > 0, "{link}: no machine code was run");
    }
}

#[cfg(feature = "ffi")]
#[test]
fn one_symbol_in_two_c_libraries_stops_a_whole_link() {
    if !can_link_whole() {
        return;
    }
    let dir = folder("link_twice", &[
        ("package.json", r##"{
  "name": "app", "type": "module",
  "imports": {
    "#a": { "types": "./a.d.ts", "default": "./.vela/gen/a.js" },
    "#b": { "types": "./b.d.ts", "default": "./.vela/gen/b.js" }
  },
  "vela": { "build": "./build.ts" }
}"##),
        ("a.d.ts", "export function a(): number;"),
        ("b.d.ts", "export function b(): number;"),
        ("a.h", "double a(void);"),
        ("b.h", "double b(void);"),
        ("a.c", "double helper(void) { return 1; }\ndouble a(void) { return helper(); }\n"),
        ("b.c", "double helper(void) { return 2; }\ndouble b(void) { return helper(); }\n"),
        ("main.ts", "import { a } from '#a';\nimport { b } from '#b';\nconsole.log(a(), b());\n"),
    ]);
    let build = |link: &str| {
        put(&dir, "build.ts", &format!("import {{ defineBuild }} from 'vela:build';
export default defineBuild({{
  native: {{ '#a': {{ header: 'a.h', sources: ['a.c'] }}, '#b': {{ header: 'b.h', sources: ['b.c'] }} }},
  executables: {{ app: {{ main: 'main.ts' }} }},
  optimize: {{ link: '{link}' }},
}});"));
    };
    // Apart, each library has its own.
    build("separate");
    built(&dir, &["build"]);
    assert_eq!(says(dir.join("dist/app")), "1 2\n");
    build("whole");
    let said = refused(&dir, &["build"]);
    assert!(said.contains("`helper` is defined by both app#a and app#b"), "{said}");

    build("both");
    let said = refused(&dir, &["build"]);
    assert!(said.contains("optimize.link is one of whole, separate"), "{said}");
}

#[cfg(feature = "ffi")]
#[test]
fn a_whole_link_says_how_to_make_a_missing_library() {
    let dir = folder("link_missing", &[("main.ts", "console.log(1);")]);
    let output = Command::new(env!("CARGO_BIN_EXE_vela"))
        .args(["build", "--link-whole", "main.ts"])
        .current_dir(&dir)
        .env("VELA_RUNTIME_LIBRARY", dir.join("none.a"))
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("none.a, which VELA_RUNTIME_LIBRARY names"), "{said}");
    assert!(!dir.join("main").exists());
}

/// The system's check of a library that it has not seen takes long, so the one in an executable is kept
/// between runs; what is kept is not believed.
#[cfg(feature = "ffi")]
#[test]
fn the_c_library_of_an_executable_is_kept_between_runs() {
    let dir = with_c("c_cached");
    built(&dir, &["build", "app"]);
    let cache = dir.join("cache");
    let run = || {
        let output = Command::new(dir.join("dist/app")).env("VELA_CODE_CACHE", &cache).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout), "42 3.5 hello from C\n", "{output:?}");
        let mut files: Vec<_> = std::fs::read_dir(cache.join("libraries")).unwrap().map(|entry| entry.unwrap().path()).collect();
        assert_eq!(files.len(), 1, "{files:?}");
        files.remove(0)
    };
    let file = run();
    let (made, content) = (std::fs::metadata(&file).unwrap().modified().unwrap(), std::fs::read(&file).unwrap());
    assert_eq!(run(), file);
    assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), made);
    std::fs::write(&file, "not a library").unwrap();
    assert_eq!(run(), file);
    assert_eq!(std::fs::read(&file).unwrap(), content);

    // Nowhere to keep it.
    let output = Command::new(dir.join("dist/app")).env("VELA_CODE_CACHE", "0").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "42 3.5 hello from C\n", "{output:?}");
}

#[test]
fn two_builds_of_a_package_at_once_do_not_mix() {
    let dir = folder("at_once", &[
        ("package.json", MANIFEST),
        ("build.ts", "import { defineBuild } from 'vela:build';
export default defineBuild({ options: { who: 'none' }, build: ({ who }) => ({
  steps: { slow: { run: ['sh', '-c', 'touch started; sleep 2'] } },
  executables: { app: { main: 'main.ts', output: 'out/' + who, needs: ['slow'] } },
}) });"),
        ("main.ts", "import { who } from '#options';\nconsole.log(who);\n"),
    ]);
    let first = Command::new(env!("CARGO_BIN_EXE_vela")).args(["build", "--set", "who=first"]).current_dir(&dir).spawn().unwrap();
    // The first has its options written, and has not compiled with them yet.
    while !dir.join("started").exists() {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let second = vela(&dir, &["build", "--set", "who=second"]);
    assert!(second.status.success(), "{second:?}");
    assert!(String::from_utf8_lossy(&second.stderr).contains("waiting for another"), "{second:?}");
    assert!(first.wait_with_output().unwrap().status.success());
    assert_eq!(says(dir.join("out/first")), "first\n");
    assert_eq!(says(dir.join("out/second")), "second\n");
}

#[test]
fn a_step_sees_that_what_it_wrote_in_a_package_of_its_own_is_gone() {
    let dir = folder("written_package", &[("package.json", MANIFEST), ("make.sh", "mkdir -p gen/client
echo '{\"name\":\"client\"}' > gen/client/package.json
echo made > gen/client/index.js
echo top > gen/top
")]);
    for outputs in ["'gen'", "'gen/**'"] {
        defined(&dir, &format!("{{ steps: {{ client: {{ run: ['sh', 'make.sh'], outputs: [{outputs}] }} }} }}"));
        built(&dir, &["build"]);
        std::fs::remove_dir_all(dir.join("gen/client")).unwrap();
        built(&dir, &["build"]);
        assert_eq!(read(&dir, "gen/client/index.js"), "made\n", "{outputs}");
    }
}

#[test]
fn a_step_that_went_on_without_a_file_runs_again_when_it_is_there() {
    let dir = folder("optional_read", &[("package.json", MANIFEST)]);
    defined(&dir, "{ steps: { s: { outputs: ['out.txt'], run: async ({ read }) => {
  const text = await read('optional.txt').catch(() => 'default');
  (await import('node:fs')).writeFileSync('out.txt', text);
} } } }");
    built(&dir, &["build"]);
    assert_eq!(read(&dir, "out.txt"), "default");
    assert!(printed(&dir, &["build"]).contains("skipped"));
    put(&dir, "optional.txt", "given");
    built(&dir, &["build"]);
    assert_eq!(read(&dir, "out.txt"), "given");
}

#[test]
fn a_generated_module_has_the_names_its_data_has() {
    let manifest = r##"{ "name": "app", "type": "module", "imports": { "#data": "./.vela/gen/data.ts" }, "vela": { "build": "./build.ts" } }"##;
    let data = r#"{"__proto__":1,"a":{"b":2,"__proto__":{"x":",\"__proto__\":"}}}"#;
    let dir = folder("proto", &[("package.json", manifest), ("main.ts", "import { data } from '#data';\nconsole.log(JSON.stringify(data));\n")]);
    put(&dir, "data.json", data);
    put(&dir, "build.ts", "import { readFileSync } from 'node:fs';
import { defineBuild } from 'vela:build';
export default defineBuild({ generate: { '#data': () => ({ data: JSON.parse(readFileSync('data.json', 'utf8')) }) } });");
    built(&dir, &["build", "--prepare"]);
    // As Node prints what it parsed.
    assert_eq!(printed(&dir, &["main.ts"]), format!("{data}\n"));
}

#[cfg(all(feature = "ffi", target_os = "macos"))]
#[test]
fn a_whole_link_has_what_objective_c_needs() {
    if !can_link_whole() {
        return;
    }
    let dir = folder("link_objc", &[
        ("package.json", r##"{ "name": "app", "type": "module", "imports": { "#a": { "types": "./a.d.ts", "default": "./.vela/gen/a.js" } }, "vela": { "build": "./build.ts" } }"##),
        ("a.d.ts", "export function a(): number;"),
        ("a.h", "double a(void);"),
        ("a.m", "#include <objc/runtime.h>\n#include \"a.h\"\ndouble a(void) { return objc_getClass(\"Nothing\") == 0; }\n"),
        ("main.ts", "import { a } from '#a';\nconsole.log(a());\n"),
    ]);
    defined(&dir, "{ native: { '#a': { header: 'a.h', sources: ['a.m'] } }, executables: { app: { main: 'main.ts' } }, optimize: { link: 'whole' } }");
    built(&dir, &["build"]);
    assert_eq!(says(dir.join("dist/app")), "1\n");
}

#[test]
fn a_release_leaves_out_what_the_options_make_unreachable() {
    let main = r##"import { trace, on, channel, level, name as title } from '#options';
import { shadowed, assigned, again, inner } from './other.ts';
import { effect } from './effect.ts';
import { listed } from './listed.ts';
import './late.ts';
console.log('main');

if (trace) {
  var hoisted = 1;
  const dead = await import('./dead.ts');
  await import('./missing.ts');
  require('./required.ts');
} else {
  console.log('else');
}
console.log(typeof hoisted, hoisted);
if (on) console.log('on');
else await import('./missing.ts');
console.log(trace ? effect() : 'no', on ? 'yes' : await import('./missing.ts'), trace && (await import('./missing.ts')));
console.log(on || (await import('./missing.ts')), level ?? (await import('./missing.ts')));
console.log(channel === 'stable' ? 'stable' : await import('./missing.ts'), channel !== 'stable' && (await import('./missing.ts')));
console.log(!trace, trace || 'or', on && 'and', title || 'empty', (trace ? 1 : 2) + level);

// A branch is a value and no more: no receiver, no name, no direct eval, no quiet typeof.
const object = { method() { return this === object; } };
console.log((on ? object.method : null)(), (trace ? null : function () {}).name === '', (on && object.method)());
const local = 1;
console.log((on ? eval : null)('typeof local'));
try { console.log(typeof (on ? nowhere : 0)); } catch (error) { console.log(error.name); }

console.log(typeof trace, typeof (on ? trace : 0), { trace }, ({ trace: 1 }).trace, [trace, on]);
trace: for (;;) break trace;
on: if (on) break on;
console.log(shadowed(true), assigned(), again, inner(), listed());

(function () {
  if (!on) {
    var [later, { deep }] = [1, { deep: 2 }];
    for (var index in {}) {}
    function nope() {}
  }
  console.log(later, deep, index);
})();
function* generator() { if (trace) yield 1; }
console.log([...generator()]);

function thrower() {
  if (!trace) {} else {
    console.log(channel, local);
  }
  const captured = () => local;
  if (trace) captured();
  throw new Error('here ' + (trace ? 'yes' : captured()));
}
try { thrower(); } catch (error) { console.log(error.stack); }
console.log(thrower.toString());
"##;
    let other = "import { trace, on } from '#options';
export function shadowed(trace: boolean) { return trace ? 'shadow true' : 'shadow false'; }
export function assigned() {
  try { if (trace) trace = true; else on = false; } catch (error) { return error.name; }
}
export { trace as again } from '#options';
export function inner() {
  { let on = false; if (on) return 'wrong'; }
  return [on ? 'outer' : 'wrong', eval('var trace = 5; trace'), eval('trace')].join();
}";
    let manifest = r##"{
  "name": "app", "type": "module",
  "imports": { "#settings": "./.vela/gen/options.ts", "#options": "./.vela/gen/options.ts" },
  "vela": { "build": "./build.ts" }
}"##;
    let dir = folder("constants", &[
        ("package.json", manifest),
        ("build.ts", "import { defineBuild } from 'vela:build';
export default defineBuild({
  options: { trace: false, on: true, channel: ['stable', 'beta'], level: 0, name: '' },
  executables: { app: { main: 'main.ts', output: 'app' } },
});"),
        ("main.ts", main),
        ("other.ts", other),
        ("effect.ts", "console.log('effect loaded');\nexport const effect = () => 'effect';"),
        // A module that awaits keeps its place among the others when the await is left out.
        ("late.ts", "import { on } from '#settings';\nif (!on) await null;\nconsole.log('late');"),
        ("listed.ts", "import { trace } from '#options';\nexport const option = trace;\nexport function listed() { enum trace { A = 1 } return trace ? 'enum true' : 'enum false'; }"),
        ("dead.ts", "export default 'dead';"),
        ("required.ts", "export default 'required';"),
    ]);
    let build = |args: &[&str]| {
        let output = vela(&dir, &[&["build"], args].concat());
        assert!(output.status.success(), "{output:?}");
        (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap(), says(dir.join("app")))
    };
    let (made, warned, dev) = build(&[]);
    assert!(warned.contains("Cannot find module") && warned.contains("missing.ts'"), "{warned}");
    let (released, quiet, release) = build(&["--release"]);
    assert_eq!(quiet, "", "what only left out code imports is not looked for");
    assert_eq!(release, dev);
    for line in ["effect loaded\n", "else\nundefined undefined\non\nno yes false\ntrue 0\n", "false true false\nundefined\nReferenceError\n", "TypeError", "shadow true", "enum true"] {
        assert!(dev.contains(line), "{line}: {dev}");
    }
    assert!(dev.contains("main.ts:"), "{dev}");
    let files = |said: &str| said.split_once(" files,").and_then(|(before, _)| before.rsplit(' ').next()?.parse::<usize>().ok()).unwrap();
    assert!(files(&released) < files(&made), "dead.ts and required.ts are left out: {made} {released}");
}
