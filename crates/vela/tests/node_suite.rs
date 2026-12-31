//! Node's own tests (test/parallel, test/sequential, test/es-module and test/module-hooks of
//! Node 26.12.1) run with `vela`.
//!
//! `tests/node/fetch.sh` puts them in `target/node-suite`; without them this test says so
//! and passes. By default it runs the tests in `tests/node/passing.txt` and fails if one
//! of them no longer passes. With `VELA_NODE_SUITE=report` it runs all of them, one at a
//! time, and rewrites `passing.txt` and `tests/node/status.md` (passes and failures per
//! module, and the commonest reasons). `VELA_NODE_SUITE=<substring>` runs only the tests
//! whose names have it and prints each one's output, `VELA_NODE_SUITE=failing:<substring>`
//! those not in `passing.txt`, a line for each. The reserved filter `flags`
//! measures tests with supported flags without rewriting the baseline.
//!
//! A test passes as it does under Node's tools/test.py: it exits with 0 (a test that
//! skips itself prints `1..0 # Skipped` and counts as skipped). Node's test/common needs
//! modules Vela lacks: the runner gives its files a `require` that hands out stand-ins
//! for those (`tests/node/require-shim.js`), so only tests that use them fail.

use std::collections::BTreeMap;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(10);
/// Those that wait for something to coincide, with the time they give it themselves.
const PATIENT: &[(&str, Duration)] = &[("test-fs-read-stream-pos.js", Duration::from_secs(95))];
const MARK: &str = "// vela: patched by crates/vela/tests/node_suite.rs, 4\n";
/// How [MARK] starts in every version of the patch.
const ANY_MARK: &str = "// vela: patched by crates/vela/tests/node_suite.rs";

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("the workspace")
}

#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    Pass,
    Skip,
    Fail(String),
}

/// Gives each of test/common's files the shim's `require`, once.
fn patch_common(suite: &Path, shim: &str) {
    let common = suite.join("test/common");
    let index_path = common.join("index.js");
    let index = std::fs::read_to_string(&index_path).expect("test/common/index.js");
    if index.starts_with(ANY_MARK) && !index.starts_with(MARK) {
        let restored = Command::new("git").arg("-C").arg(suite).args(["checkout", "--", "test/common"]).status();
        assert!(restored.is_ok_and(|status| status.success()), "restoring test/common");
    }
    let mut dirs = vec![common];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).expect("test/common").flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("js") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("a test/common file");
            if text.starts_with(MARK) {
                continue;
            }
            let mut body = guard_builtin_requires(&text);
            if path == index_path {
                // Node has web storage only in a build with SQLite; Vela has it without.
                let asked = "if (hasSQLite) {\n  knownGlobals.add(globalThis.sessionStorage);";
                assert!(body.contains(asked), "test/common/index.js no longer lists sessionStorage");
                body = body.replace(asked, "if (globalThis.sessionStorage) {\n  knownGlobals.add(globalThis.sessionStorage);");
            }
            // Keep 'use strict' first, so it still applies.
            let (head, rest) = body.split_at(directive_end(&body));
            let patched = format!("{MARK}{head}{shim}\n{rest}");
            std::fs::write(&path, patched).expect("patching test/common");
        }
    }
}

/// Where the `'use strict'` line of `text` ends; 0 when code comes before it or it has none.
fn directive_end(text: &str) -> usize {
    let (mut at, mut in_comment) = (0, false);
    for line in text.split_inclusive('\n') {
        at += line.len();
        let code = line.trim();
        if in_comment || code.starts_with("/*") {
            in_comment = !code.ends_with("*/");
        } else if code == "'use strict';" {
            return at;
        } else if !code.is_empty() && !code.starts_with("//") {
            return 0;
        }
    }
    0
}

/// `require('fs')` as `__velaRequire('fs', () => require('fs'))`: the literal `require`
/// stays, for the compiler to see, and the shim hands out a stand-in when it throws.
/// Relative requires are left as they are.
fn guard_builtin_requires(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("require(") {
        let (before, after) = rest.split_at(at);
        out.push_str(before);
        let call = &after["require(".len()..];
        let preceded = before.chars().last().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == '$');
        let quote = call.chars().next().filter(|c| *c == '\'' || *c == '"');
        let literal = quote.and_then(|quote| {
            let end = call[1..].find(quote)? + 1;
            let name = &call[1..end];
            call[end + 1..].starts_with(')').then_some(name)
        });
        match literal {
            Some(name) if !preceded && !name.starts_with('.') && !name.starts_with('/') => {
                out.push_str(&format!("__velaRequire('{name}', () => require('{name}'))"));
                rest = &call[name.len() + 3..];
            }
            _ => {
                out.push_str("require(");
                rest = call;
            }
        }
    }
    out.push_str(rest);
    out
}

#[path = "../src/cli/node_args.rs"]
#[allow(dead_code)]
mod node_args;

/// Forward every supported directive, keeping order and original spellings.
/// Report missing capabilities before launching a partially configured test.
fn test_flags(text: &str) -> Result<Vec<&str>, String> {
    let mut parser = node_args::runtime_options()
        .arg(clap::Arg::new("import").long("import"))
        .arg(clap::Arg::new("env-file").long("env-file"))
        .arg(clap::Arg::new("conditions").long("conditions").short('C'))
        .arg(clap::Arg::new("require").long("require").short('r'));
    let mut args = Vec::new();
    let mut missing = Vec::new();
    let mut given = text.lines().take(30)
        .filter_map(|line| line.trim().strip_prefix("// Flags:"))
        .flat_map(str::split_whitespace)
        .peekable();
    while let Some(arg) = given.next() {
        let option = arg.starts_with('-') && arg != "--";
        if option && parser.try_get_matches_from_mut([arg]).is_ok() {
            args.push(arg);
        } else if option
            && let Some(value) = given.next_if(|value| parser.try_get_matches_from_mut([arg, value]).is_ok())
        {
            // Its value is the next word.
            args.extend([arg, value]);
        } else {
            missing.push(arg);
        }
    }
    if missing.is_empty() { Ok(args) } else { Err(missing.join(" ")) }
}

fn worker_count() -> usize {
    if let Ok(val) = std::env::var("VELA_NODE_SUITE_JOBS")
        && let Ok(n) = val.parse::<usize>()
        && n > 0
    {
        return n;
    }
    std::thread::available_parallelism().map_or(4, |n| n.get().clamp(1, 5))
}

/// Kills `pid`'s process group. The test is its own group (`process_group(0)`), so this
/// also takes the children it spawned, which otherwise survive the parent and hold ports
/// for the next test.
fn kill_group(pid: u32) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-9", &format!("-{pid}")])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(unix))]
    let _ = pid;
}

fn run_one(vela: &Path, suite: &Path, test: &str, scratch: &Path, worker_id: usize) -> (Outcome, String) {
    let path = suite.join(test);
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let flags = match test_flags(&text) {
        Ok(flags) => flags,
        Err(flags) => return (Outcome::Fail(format!("needs node flags: {flags}")), String::new()),
    };
    let log = scratch.join(format!("output-{worker_id}.txt"));
    let file = std::fs::File::create(&log).expect("the output file");
    // Node's `test/common/tmpdir.js` roots its temp dir at `NODE_TEST_DIR`. One directory
    // per test, so parallel workers don't share `.tmp.<id>` or leftover sockets.
    let test_dir = scratch.join(format!("{worker_id}-{}", test.replace('/', "_")));
    let _ = std::fs::remove_dir_all(&test_dir);
    std::fs::create_dir_all(&test_dir).expect("the test directory");
    let mut cmd = Command::new(vela);
    cmd.args(flags).arg(&path)
        .current_dir(suite)
        .env("NODE_SKIP_FLAG_CHECK", "1")
        // Tests read what an uncaught error prints.
        .env("VELA_ERRORS", "node")
        .env("TEST_SERIAL_ID", worker_id.to_string())
        .env("NODE_TEST_DIR", &test_dir)
        // The agent sandbox sets these. They force every stream colorless, so
        // Node's TTY color tests fail. Node's suite assumes they are unset.
        .env_remove("FORCE_COLOR")
        .env_remove("NO_COLOR")
        .env_remove("NODE_DISABLE_COLORS")
        // Certificates of this machine's own, which tests that count them do not know of.
        .env_remove("NODE_EXTRA_CA_CERTS")
        .env("TERM", "xterm-256color")
        .stdin(Stdio::null())
        .stdout(file.try_clone().expect("the output file"))
        .stderr(file);
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = cmd.spawn().expect("vela runs");
    let pid = child.id();
    let start = Instant::now();
    let limit = PATIENT.iter().find(|(name, _)| test.ends_with(name)).map_or(TIMEOUT, |&(_, limit)| limit);
    let status = loop {
        if let Some(status) = child.try_wait().expect("waiting on vela") {
            break Some(status);
        }
        if start.elapsed() > limit {
            kill_group(pid);
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    // The parent has exited (or been killed). Anything still in its group is a leak.
    kill_group(pid);
    let _ = std::fs::remove_dir_all(&test_dir);
    let output = std::fs::read_to_string(&log).unwrap_or_default();
    let outcome = match status {
        None => Outcome::Fail("timed out".into()),
        Some(status) if status.success() => {
            if output.contains("1..0 # Skipped") { Outcome::Skip } else { Outcome::Pass }
        }
        Some(status) => Outcome::Fail(reason(&output, status.code())),
    };
    #[cfg(unix)]
    if matches!(outcome, Outcome::Fail(_)) {
        let tmp = suite.join(format!("test/.tmp.{worker_id}"));
        if tmp.exists() {
            let _ = Command::new("chmod")
                .args(["-R", "u+rwx"])
                .arg(&tmp)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    (outcome, output)
}

/// A failure's reason, made general enough to count: its first error line, without what
/// is particular to the test (paths, numbers, quoted text).
fn reason(output: &str, code: Option<i32>) -> String {
    let line = output
        .lines()
        .find(|line| line.starts_with("error[") || line.starts_with("error:") || line.contains("Error:") || line.contains("Error ["))
        .map(str::trim)
        .unwrap_or("");
    if line.is_empty() {
        return match code {
            Some(code) => format!("exit code {code}"),
            None => "killed by a signal".into(),
        };
    }
    let mut general = String::new();
    let mut quote: Option<char> = None;
    for c in line.chars() {
        match quote {
            Some(q) if c == q => {
                general.push(c);
                quote = None;
            }
            Some(_) => {}
            None if c == '\'' || c == '`' || c == '"' => {
                general.push(c);
                quote = Some(c);
            }
            None if c.is_ascii_digit() => {
                if !general.ends_with('N') {
                    general.push('N');
                }
            }
            None => general.push(c),
        }
    }
    general.chars().take(140).collect()
}

/// `test-<module>-...`: the module a test is about.
fn module_of(test: &str) -> String {
    let name = test.rsplit('/').next().unwrap_or(test);
    let name = name.strip_prefix("test-").unwrap_or(name);
    name.split(['-', '.']).next().unwrap_or(name).to_string()
}

fn all_tests(suite: &Path) -> Vec<String> {
    let mut tests = Vec::new();
    for dir in ["test/parallel", "test/sequential", "test/es-module", "test/module-hooks"] {
        let Ok(entries) = std::fs::read_dir(suite.join(dir)) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("test-") && (name.ends_with(".js") || name.ends_with(".mjs") || name.ends_with(".cjs")) {
                tests.push(format!("{dir}/{name}"));
            }
        }
    }
    tests.sort();
    tests
}

#[test]
fn node_suite() {
    let root = workspace();
    let suite = root.join("target/node-suite");
    if !suite.join("test/parallel").is_dir() {
        eprintln!("node_suite: Node's tests are not fetched; run tests/node/fetch.sh");
        return;
    }
    let vela = PathBuf::from(env!("CARGO_BIN_EXE_vela"));
    let shim = std::fs::read_to_string(root.join("tests/node/require-shim.js")).expect("the shim");
    patch_common(&suite, &shim);
    // `tmpdir.js` goes by the real path, and --permission by what it is told.
    let temporary = std::env::temp_dir();
    let scratch = temporary.canonicalize().unwrap_or(temporary).join(format!("vela-node-suite-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("a scratch directory");
    let passing_path = root.join("tests/node/passing.txt");
    let passing: Vec<String> = std::fs::read_to_string(&passing_path)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(String::from)
        .collect();
    let mode = std::env::var("VELA_NODE_SUITE").unwrap_or_default();
    match mode.as_str() {
        "" => {
            let parallel: Vec<usize> = passing
                .iter()
                .enumerate()
                .filter_map(|(i, t)| t.starts_with("test/parallel/").then_some(i))
                .collect();
            let sequential: Vec<usize> = passing
                .iter()
                .enumerate()
                .filter_map(|(i, t)| (!t.starts_with("test/parallel/")).then_some(i))
                .collect();
            let next = &AtomicUsize::new(0);
            let regressed: &Mutex<Vec<(usize, String, String)>> = &Mutex::new(Vec::new());
            let vela_ref = &vela;
            let suite_ref = &suite;
            let scratch_ref = &scratch;
            let passing_ref = &passing;
            let parallel_ref = &parallel;
            let jobs = worker_count().min(parallel.len().max(1));
            std::thread::scope(|s| {
                for worker_id in 0..jobs {
                    s.spawn(move || {
                        loop {
                            let pos = next.fetch_add(1, Ordering::Relaxed);
                            if pos >= parallel_ref.len() {
                                break;
                            }
                            let idx = parallel_ref[pos];
                            let test = &passing_ref[idx];
                            let (outcome, output) = run_one(vela_ref, suite_ref, test, scratch_ref, worker_id);
                            if let Outcome::Fail(reason) = outcome {
                                regressed.lock().unwrap().push((idx, test.clone(), format!("({reason})\n{output}")));
                            }
                        }
                    });
                }
            });
            for idx in sequential {
                let test = &passing[idx];
                let (outcome, output) = run_one(&vela, &suite, test, &scratch, 0);
                if let Outcome::Fail(reason) = outcome {
                    regressed.lock().unwrap().push((idx, test.clone(), format!("({reason})\n{output}")));
                }
            }
            let mut regressed = regressed.lock().unwrap();
            regressed.sort_by_key(|(idx, _, _)| *idx);
            for (_, test, output) in regressed.iter() {
                eprintln!("--- {test}\n{output}");
            }
            let names: Vec<String> = regressed.iter().map(|(_, t, _)| t.clone()).collect();
            assert!(names.is_empty(), "{} of Node's tests no longer pass: {names:?}", names.len());
        }
        "report" | "flags" => report(&root, &suite, &vela, &scratch, &passing, mode == "flags"),
        // The tests not in `passing.txt` whose names have what follows, a line for each.
        wanting if wanting.starts_with("failing:") => {
            let filter = &wanting["failing:".len()..];
            let mut tests = all_tests(&suite);
            tests.retain(|test| test.contains(filter) && !passing.contains(test));
            let next = AtomicUsize::new(0);
            std::thread::scope(|s| {
                for worker in 0..worker_count() {
                    let (next, tests, vela, suite, scratch) = (&next, &tests, &vela, &suite, &scratch);
                    s.spawn(move || {
                        while let Some(test) = tests.get(next.fetch_add(1, Ordering::Relaxed)) {
                            let (outcome, _) = run_one(vela, suite, test, scratch, worker);
                            println!("{test}: {}", format!("{outcome:?}").chars().take(300).collect::<String>());
                        }
                    });
                }
            });
        }
        filter => {
            for test in all_tests(&suite).iter().filter(|test| test.contains(filter)) {
                let (outcome, output) = run_one(&vela, &suite, test, &scratch, 0);
                println!("=== {test}: {outcome:?}\n{output}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
}

fn report(root: &Path, suite: &Path, vela: &Path, scratch: &Path, before: &[String], flags_only: bool) {
    let mut tests = all_tests(suite);
    if flags_only {
        tests.retain(|test| {
            let source = std::fs::read_to_string(suite.join(test)).unwrap_or_default();
            test_flags(&source).is_ok_and(|args| args.iter().any(|arg| *arg != "--expose-internals"))
        });
    }
    let total = tests.len();
    let parallel_indices: Vec<usize> = tests
        .iter()
        .enumerate()
        .filter_map(|(i, t)| t.starts_with("test/parallel/").then_some(i))
        .collect();
    let sequential_indices: Vec<usize> = tests
        .iter()
        .enumerate()
        .filter_map(|(i, t)| (!t.starts_with("test/parallel/")).then_some(i))
        .collect();

    let results: Mutex<Vec<(usize, Outcome)>> = Mutex::new(Vec::with_capacity(total));
    let done = AtomicUsize::new(0);
    let pass_count = AtomicUsize::new(0);
    let start = Instant::now();
    let jobs = worker_count();
    eprintln!("node_suite: running {total} tests with {jobs} parallel workers");

    let next = &AtomicUsize::new(0);
    let results_ref = &results;
    let done_ref = &done;
    let pass_ref = &pass_count;
    let tests_ref = &tests;
    let parallel_ref = &parallel_indices;
    std::thread::scope(|s| {
        for worker_id in 0..jobs {
            s.spawn(move || {
                loop {
                    let pos = next.fetch_add(1, Ordering::Relaxed);
                    if pos >= parallel_ref.len() {
                        break;
                    }
                    let idx = parallel_ref[pos];
                    let (outcome, _) = run_one(vela, suite, &tests_ref[idx], scratch, worker_id);
                    if matches!(outcome, Outcome::Pass) {
                        pass_ref.fetch_add(1, Ordering::Relaxed);
                    }
                    results_ref.lock().unwrap().push((idx, outcome));
                    let finished = done_ref.fetch_add(1, Ordering::Relaxed) + 1;
                    if finished.is_multiple_of(250) {
                        eprintln!(
                            "node_suite: {finished}/{total} run, {} pass ({:.0?})",
                            pass_ref.load(Ordering::Relaxed),
                            start.elapsed()
                        );
                    }
                }
            });
        }
    });

    for idx in sequential_indices {
        let (outcome, _) = run_one(vela, suite, &tests[idx], scratch, 0);
        if matches!(outcome, Outcome::Pass) {
            pass_count.fetch_add(1, Ordering::Relaxed);
        }
        results.lock().unwrap().push((idx, outcome));
        let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
        if finished.is_multiple_of(250) {
            eprintln!(
                "node_suite: {finished}/{total} run, {} pass ({:.0?})",
                pass_count.load(Ordering::Relaxed),
                start.elapsed()
            );
        }
    }

    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(idx, _)| *idx);

    let mut passed = Vec::new();
    let mut skipped = 0;
    let mut modules: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut reasons: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (idx, outcome) in results {
        let test = &tests[idx];
        let entry = modules.entry(module_of(test)).or_default();
        entry.1 += 1;
        match outcome {
            Outcome::Pass => {
                entry.0 += 1;
                passed.push(test.clone());
            }
            Outcome::Skip => skipped += 1,
            Outcome::Fail(reason) => reasons.entry(reason).or_default().push(test.clone()),
        }
    }
    if flags_only {
        for test in &passed {
            println!("PASS {test}");
        }
        for (reason, names) in &reasons {
            eprintln!("{} failures: {reason} ({})", names.len(), names[0]);
        }
        eprintln!("node_suite flags: {total} tests, {} passed, {skipped} skipped, {} failed",
            passed.len(), total - passed.len() - skipped);
        return;
    }
    let lost: Vec<&String> = before.iter().filter(|test| !passed.contains(test)).collect();
    let mut text = String::from("# Passing tests from Node 26.12.1's suite (written by node_suite.rs in report mode)\n");
    for test in &passed {
        text.push_str(test);
        text.push('\n');
    }
    std::fs::write(root.join("tests/node/passing.txt"), text).expect("passing.txt");

    let failed = tests.len() - passed.len() - skipped;
    let mut status = format!(
        "# Node's test suite under Vela\n\nNode 26.12.1's test/parallel, test/sequential, test/es-module and test/module-hooks, run by\n`crates/vela/tests/node_suite.rs` (see there for how). Written by its report mode.\n\n\
         | | tests |\n|---|---|\n| total | {} |\n| pass | {} |\n| skip | {} |\n| fail | {} |\n\n",
        tests.len(),
        passed.len(),
        skipped,
        failed,
    );
    let mut ranked: Vec<(&String, &Vec<String>)> = reasons.iter().collect();
    ranked.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(b.0)));
    status.push_str("## Commonest failures\n\n| tests | reason | e.g. |\n|---|---|---|\n");
    for (reason, tests) in ranked.iter().take(60) {
        let example = tests[0].rsplit('/').next().unwrap_or("");
        status.push_str(&format!("| {} | {} | {} |\n", tests.len(), reason.replace('|', "\\|"), example));
    }
    status.push_str("\n## By module\n\n| module | pass | of |\n|---|---|---|\n");
    let mut by_size: Vec<(&String, &(usize, usize))> = modules.iter().collect();
    by_size.sort_by(|a, b| b.1 .1.cmp(&a.1 .1).then(a.0.cmp(b.0)));
    for (module, (pass, total)) in by_size {
        status.push_str(&format!("| {module} | {pass} | {total} |\n"));
    }
    std::fs::write(root.join("tests/node/status.md"), status).expect("status.md");
    eprintln!(
        "node_suite: {} pass, {} skip, {} fail of {} in {:.0?}; {} that passed before no longer do: {:?}",
        passed.len(),
        skipped,
        failed,
        tests.len(),
        start.elapsed(),
        lost.len(),
        lost
    );
}
