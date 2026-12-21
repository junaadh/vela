//! TC39's test262, the ECMAScript conformance suite, run with `vela`.
//!
//! `tests/test262/fetch.sh` puts it in `target/test262`; without it this test says so and
//! passes. Each test runs in its own process through `tests/test262/driver.js`, which loads the
//! harness files the test's header asks for and evaluates the test as a script (or imports
//! it, for module tests). A test that may run either way runs twice, sloppy and strict, and
//! passes when both do. Tests that need a feature listed in `tests/test262/skip-features.txt`
//! are skipped.
//!
//! - By default it runs the tests in `tests/test262/passing.txt` and fails if one no longer passes.
//! - `VELA_TEST262=<dir>` (a path under `test/`, such as `built-ins/Array`) runs the tests there
//!   and prints the counts and the commonest failures; `VELA_TEST262_VERBOSE=1` prints each one.
//! - `VELA_TEST262=report:<dir>` does the same and records the result: the entries under
//!   `<dir>` in `passing.txt` are replaced, and `tests/test262/status.md` is rewritten.
//!   `report` alone runs everything (about 52,000 tests).
//!
//! `VELA_TEST262_JOBS` sets how many tests run at once (4 by default). `VELA_TEST262_ENGINE=<node>`
//! runs the tests with another engine instead, such as real Node, to check the runner itself.

use std::collections::{BTreeMap, BTreeSet};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(10);

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("the workspace")
}

/// What a test's `/*--- ... ---*/` header says about how to run it.
#[derive(Default, Debug)]
struct Meta {
    includes: Vec<String>,
    flags: Vec<String>,
    features: Vec<String>,
    /// (phase, type)
    negative: Option<(String, String)>,
}

impl Meta {
    fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|flag| flag == name)
    }
}

fn inline_list(value: &str) -> Vec<String> {
    value.trim().trim_start_matches('[').trim_end_matches(']').split(',')
        .map(|item| item.trim().trim_matches(['\'', '"']).to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

fn parse_meta(text: &str) -> Meta {
    let mut meta = Meta::default();
    let Some(start) = text.find("/*---") else { return meta };
    let body = &text[start + 5..];
    let body = &body[..body.find("---*/").unwrap_or(body.len())];
    let mut key = String::new();
    let (mut phase, mut kind) = (String::new(), String::new());
    for line in body.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if !line.starts_with([' ', '\t']) {
            let Some((name, value)) = line.split_once(':') else { continue };
            key = name.trim().to_string();
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            match key.as_str() {
                "includes" => meta.includes = inline_list(value),
                "flags" => meta.flags = inline_list(value),
                "features" => meta.features = inline_list(value),
                _ => {}
            }
            continue;
        }
        let item = line.trim();
        match key.as_str() {
            "includes" | "flags" | "features" => {
                if let Some(item) = item.strip_prefix("- ") {
                    let item = item.trim().to_string();
                    match key.as_str() {
                        "includes" => meta.includes.push(item),
                        "flags" => meta.flags.push(item),
                        _ => meta.features.push(item),
                    }
                }
            }
            "negative" => {
                if let Some(value) = item.strip_prefix("phase:") {
                    phase = value.trim().to_string();
                } else if let Some(value) = item.strip_prefix("type:") {
                    kind = value.trim().to_string();
                }
            }
            _ => {}
        }
    }
    if !kind.is_empty() {
        meta.negative = Some((phase, kind));
    }
    meta
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Sloppy,
    Strict,
    Module,
}

fn modes(meta: &Meta) -> Vec<Mode> {
    if meta.flag("module") {
        vec![Mode::Module]
    } else if meta.flag("raw") || meta.flag("noStrict") {
        vec![Mode::Sloppy]
    } else if meta.flag("onlyStrict") {
        vec![Mode::Strict]
    } else {
        vec![Mode::Sloppy, Mode::Strict]
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    Pass,
    Skip,
    Fail(String),
}

fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Kills `pid`'s process group, so nothing the test started outlives it.
fn kill_group(pid: u32) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill").args(["-9", &format!("-{pid}")]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    #[cfg(not(unix))]
    let _ = pid;
}

struct Suite {
    vela: PathBuf,
    driver: PathBuf,
    root: PathBuf,
    scratch: PathBuf,
    skip: BTreeSet<String>,
}

impl Suite {
    fn run_mode(&self, test: &str, meta: &Meta, mode: Mode, worker: usize) -> Result<(), String> {
        let file = self.root.join("test").join(test);
        let includes: Vec<String> = meta.includes.iter().map(|name| json_string(name)).collect();
        let negative = match &meta.negative {
            Some((phase, kind)) => format!("{{\"phase\":{},\"type\":{}}}", json_string(phase), json_string(kind)),
            None => "null".into(),
        };
        let job = format!(
            "{{\"file\":{},\"harness\":{},\"includes\":[{}],\"strict\":{},\"module\":{},\"raw\":{},\"async\":{},\"negative\":{}}}",
            json_string(&file.to_string_lossy()),
            json_string(&self.root.join("harness").to_string_lossy()),
            includes.join(","),
            mode == Mode::Strict,
            mode == Mode::Module,
            meta.flag("raw"),
            meta.flag("async"),
            negative,
        );
        let log = self.scratch.join(format!("output-{worker}.txt"));
        let out = std::fs::File::create(&log).expect("the output file");
        let mut cmd = Command::new(&self.vela);
        cmd.arg(&self.driver).arg(job)
            .current_dir(&self.root)
            .stdin(Stdio::null())
            .stdout(out.try_clone().expect("the output file"))
            .stderr(out);
        #[cfg(unix)]
        cmd.process_group(0);
        let mut child = cmd.spawn().expect("vela runs");
        let pid = child.id();
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().expect("waiting on vela") {
                break Some(status);
            }
            if start.elapsed() > TIMEOUT {
                kill_group(pid);
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        kill_group(pid);
        let output = std::fs::read_to_string(&log).unwrap_or_default();
        let Some(status) = status else { return Err("timed out".into()) };
        let failure = output.lines().find_map(|line| line.strip_prefix("Test262:Fail ").or_else(|| line.strip_prefix("Test262:AsyncTestFailure:")));
        if let Some(reason) = failure {
            return Err(reason.trim().to_string());
        }
        if !status.success() {
            let line = output.lines().find(|line| line.contains("Error") || line.starts_with("error")).unwrap_or("");
            return Err(match (line, status.code()) {
                ("", Some(code)) => format!("exit code {code}"),
                ("", None) => "killed by a signal".into(),
                (line, _) => line.trim().to_string(),
            });
        }
        if meta.flag("async") && !output.contains("Test262:AsyncTestComplete") {
            return Err("async test never completed".into());
        }
        Ok(())
    }

    fn run(&self, test: &str, worker: usize) -> (Outcome, String) {
        let text = std::fs::read_to_string(self.root.join("test").join(test)).unwrap_or_default();
        let meta = parse_meta(&text);
        if meta.features.iter().any(|feature| self.skip.contains(feature)) {
            return (Outcome::Skip, String::new());
        }
        for mode in modes(&meta) {
            if let Err(reason) = self.run_mode(test, &meta, mode, worker) {
                let label = match mode {
                    Mode::Sloppy => "sloppy",
                    Mode::Strict => "strict",
                    Mode::Module => "module",
                };
                return (Outcome::Fail(general(&reason)), format!("{label}: {reason}"));
            }
        }
        (Outcome::Pass, String::new())
    }
}

/// A failure's reason made general enough to count: numbers and quoted text left out.
fn general(reason: &str) -> String {
    let mut out = String::new();
    let mut close: Option<char> = None;
    for c in reason.chars() {
        match close {
            Some(end) if c == end => {
                out.push(c);
                close = None;
            }
            Some(_) => {}
            None if c == '\'' || c == '"' || c == '`' => {
                out.push(c);
                close = Some(c);
            }
            None if c == '«' => {
                out.push(c);
                close = Some('»');
            }
            None if c.is_ascii_digit() => {
                if !out.ends_with('N') {
                    out.push('N');
                }
            }
            None => out.push(c),
        }
    }
    out.chars().take(140).collect()
}

/// Test files under `test/<dir>`, relative to `test/`, sorted. Fixtures are not tests.
fn tests_under(root: &Path, dir: &str) -> Vec<String> {
    let base = root.join("test");
    if base.join(dir).is_file() {
        return vec![dir.to_string()];
    }
    let mut found = Vec::new();
    let mut dirs = vec![base.join(dir)];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".js") && !name.contains("_FIXTURE")
                && let Ok(rel) = path.strip_prefix(&base)
            {
                found.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    found.sort();
    found
}

fn jobs() -> usize {
    std::env::var("VELA_TEST262_JOBS").ok().and_then(|val| val.parse::<usize>().ok()).filter(|n| *n > 0).unwrap_or(4)
}

/// Runs `tests` on a few threads; the outcomes come back in the same order.
fn run_all(suite: &Suite, tests: &[String], progress: bool) -> Vec<(Outcome, String)> {
    let results: Mutex<Vec<Option<(Outcome, String)>>> = Mutex::new(vec![None; tests.len()]);
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let start = Instant::now();
    std::thread::scope(|s| {
        for worker in 0..jobs().min(tests.len().max(1)) {
            let (results, next, done) = (&results, &next, &done);
            s.spawn(move || {
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    if at >= tests.len() {
                        break;
                    }
                    let result = suite.run(&tests[at], worker);
                    results.lock().unwrap()[at] = Some(result);
                    let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if progress && finished.is_multiple_of(1000) {
                        eprintln!("test262: {finished}/{} run ({:.0?})", tests.len(), start.elapsed());
                    }
                }
            });
        }
    });
    results.into_inner().unwrap().into_iter().map(|result| result.expect("every test ran")).collect()
}

fn read_list(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path).unwrap_or_default().lines().map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(String::from)
        .collect()
}

/// `built-ins/Array/from/x.js` is counted under `built-ins/Array`.
fn area(test: &str) -> String {
    test.split('/').take(2).collect::<Vec<_>>().join("/")
}

fn under(test: &str, dir: &str) -> bool {
    let dir = dir.trim_end_matches('/');
    dir.is_empty() || test == dir || test.starts_with(&format!("{dir}/"))
}

#[test]
fn test262() {
    let workspace = workspace();
    let root = workspace.join("target/test262");
    if !root.join("harness/assert.js").is_file() {
        eprintln!("test262: the suite is not fetched; run tests/test262/fetch.sh");
        return;
    }
    let scratch = std::env::temp_dir().join(format!("vela-test262-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("a scratch directory");
    let here = workspace.join("tests/test262");
    let suite = Suite {
        vela: std::env::var_os("VELA_TEST262_ENGINE").map_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_vela")), PathBuf::from),
        driver: here.join("driver.js"),
        root: root.clone(),
        scratch: scratch.clone(),
        skip: read_list(&here.join("skip-features.txt")).into_iter().collect(),
    };
    let passing_path = here.join("passing.txt");
    let passing = read_list(&passing_path);
    let mode = std::env::var("VELA_TEST262").unwrap_or_default();
    if mode.is_empty() {
        let results = run_all(&suite, &passing, false);
        let mut lost = Vec::new();
        for (test, (outcome, detail)) in passing.iter().zip(&results) {
            if *outcome != Outcome::Pass {
                eprintln!("--- {test}: {detail}");
                lost.push(test.clone());
            }
        }
        let _ = std::fs::remove_dir_all(&scratch);
        assert!(lost.is_empty(), "{} test262 tests no longer pass: {lost:?}", lost.len());
        return;
    }
    let (record, dir) = match mode.strip_prefix("report") {
        Some(rest) => (true, rest.strip_prefix(':').unwrap_or(rest).to_string()),
        None => (false, mode.clone()),
    };
    let tests = tests_under(&root, &dir);
    assert!(!tests.is_empty(), "test262: no tests under test/{dir}");
    let start = Instant::now();
    eprintln!("test262: running {} tests under test/{dir} with {} at a time", tests.len(), jobs());
    let results = run_all(&suite, &tests, true);
    let verbose = std::env::var_os("VELA_TEST262_VERBOSE").is_some();

    let mut areas: BTreeMap<String, [usize; 3]> = BTreeMap::new();
    let mut reasons: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let mut passed = Vec::new();
    for (test, (outcome, detail)) in tests.iter().zip(&results) {
        let counts = areas.entry(area(test)).or_default();
        match outcome {
            Outcome::Pass => {
                counts[0] += 1;
                passed.push(test.clone());
            }
            Outcome::Skip => counts[1] += 1,
            Outcome::Fail(reason) => {
                counts[2] += 1;
                reasons.entry(reason.clone()).or_default().push(test);
                if verbose {
                    println!("FAIL {test}: {detail}");
                }
            }
        }
    }
    let mut ranked: Vec<(&String, &Vec<&str>)> = reasons.iter().collect();
    ranked.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(b.0)));
    println!("\n| area | pass | skip | fail |\n|---|---|---|---|");
    for (name, [pass, skip, fail]) in &areas {
        println!("| {name} | {pass} | {skip} | {fail} |");
    }
    println!("\nCommonest failures:");
    for (reason, tests) in ranked.iter().take(40) {
        println!("{:>6}  {reason}  (e.g. {})", tests.len(), tests[0]);
    }
    let failed: usize = areas.values().map(|counts| counts[2]).sum();
    let skipped: usize = areas.values().map(|counts| counts[1]).sum();
    println!("\ntest262: {} pass, {skipped} skip, {failed} fail of {} under test/{dir} in {:.0?}", passed.len(), tests.len(), start.elapsed());

    if record {
        let lost: Vec<&String> = passing.iter().filter(|test| under(test, &dir) && !passed.contains(test)).collect();
        let mut all: BTreeSet<String> = passing.iter().filter(|test| !under(test, &dir)).cloned().collect();
        all.extend(passed.iter().cloned());
        let mut text = String::from("# test262 tests that pass (written by crates/vela/tests/test262.rs in report mode)\n");
        for test in &all {
            text.push_str(test);
            text.push('\n');
        }
        std::fs::write(&passing_path, text).expect("passing.txt");
        write_status(&suite, &here, &all, &ranked, &dir);
        println!("test262: recorded; {} under test/{dir} that passed before no longer do: {lost:?}", lost.len());
    }
    let _ = std::fs::remove_dir_all(&scratch);
}

/// Rewrites status.md: per area, how many tests there are, are skipped and pass (from
/// passing.txt), and the commonest failures of the last report.
fn write_status(suite: &Suite, here: &Path, passing: &BTreeSet<String>, ranked: &[(&String, &Vec<&str>)], dir: &str) {
    let mut areas: BTreeMap<String, [usize; 3]> = BTreeMap::new();
    for test in tests_under(&suite.root, "") {
        let counts = areas.entry(area(&test)).or_default();
        counts[0] += 1;
        let text = std::fs::read_to_string(suite.root.join("test").join(&test)).unwrap_or_default();
        if parse_meta(&text).features.iter().any(|feature| suite.skip.contains(feature)) {
            counts[1] += 1;
        } else if passing.contains(&test) {
            counts[2] += 1;
        }
    }
    let total: usize = areas.values().map(|counts| counts[0]).sum();
    let skipped: usize = areas.values().map(|counts| counts[1]).sum();
    let mut status = format!(
        "# test262 under Vela\n\nTC39's test262 at the commit in `tests/test262/fetch.sh`, run by\n`crates/vela/tests/test262.rs` (see there for how). Written by its report mode.\n\n\
         | | tests |\n|---|---|\n| total | {total} |\n| pass | {} |\n| skip | {skipped} |\n| fail or not run | {} |\n\n",
        passing.len(),
        total - skipped - passing.len(),
    );
    status.push_str(&format!("## Commonest failures under test/{dir} (last report)\n\n| tests | reason | e.g. |\n|---|---|---|\n"));
    for (reason, tests) in ranked.iter().take(40) {
        status.push_str(&format!("| {} | {} | {} |\n", tests.len(), reason.replace('|', "\\|"), tests[0]));
    }
    status.push_str("\n## By area\n\n| area | pass | skip | of |\n|---|---|---|---|\n");
    for (name, [all, skip, pass]) in &areas {
        status.push_str(&format!("| {name} | {pass} | {skip} | {all} |\n"));
    }
    std::fs::write(here.join("status.md"), status).expect("status.md");
}
