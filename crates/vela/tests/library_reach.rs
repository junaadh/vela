//! Which functions of Vela's own library a program runs (`VELA_RAN`), the truth for an analysis of
//! what it can reach.

#![cfg(feature = "node")]

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The programs in `fixtures/reach`, which between them use much of the library, and the code each
/// ends with.
const PROGRAMS: &[(&str, i32)] = &[
    ("console.cjs", 0),
    ("inspect.cjs", 0),
    ("fs-sync.cjs", 0),
    ("fs-promises.mjs", 0),
    ("streams.cjs", 0),
    ("http.cjs", 0),
    ("net.cjs", 0),
    ("zlib.cjs", 0),
    ("crypto.cjs", 0),
    ("url.cjs", 0),
    ("fetch.mjs", 0),
    ("events.cjs", 0),
    ("timers.mjs", 0),
    ("worker.cjs", 0),
    ("child.cjs", 0),
    ("readline.cjs", 0),
    ("assert.cjs", 1),
    ("uncaught.cjs", 1),
    ("rejection.mjs", 1),
    ("exit.cjs", 3),
    ("async-hooks.cjs", 0),
    ("intl.cjs", 0),
    ("import.mjs", 0),
    ("clone-abort.cjs", 0),
    ("runner.cjs", 1),
    ("commonjs.cjs", 0),
    ("typescript.ts", 0),
    ("globals.cjs", 0),
    ("starts.cjs", 0),
];

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/reach")
}

/// `vela` in the fixtures' folder, which nothing from outside tells what to do.
fn vela() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vela"));
    command.current_dir(fixtures()).env_remove("NODE_OPTIONS").env_remove("VELA_RAN");
    command
}

/// What a run of `fixture` wrote to the file `VELA_RAN` names: a block of names for the program and
/// one for each of its workers.
fn blocks(fixture: &str) -> (Output, Vec<Vec<String>>) {
    let mut command = vela();
    command.arg(fixture);
    listed(command, fixture)
}

/// The same of `command`, which runs `fixture`.
fn listed(mut command: Command, fixture: &str) -> (Output, Vec<Vec<String>>) {
    // Tests run side by side, and each has a list of its own.
    static LISTS: AtomicUsize = AtomicUsize::new(0);
    let list = LISTS.fetch_add(1, Ordering::Relaxed);
    let list = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ran-{}-{list}-{fixture}", std::process::id()));
    let _ = std::fs::remove_file(&list);
    let output = command.env("VELA_RAN", &list).output().unwrap();
    let text = std::fs::read_to_string(&list).unwrap_or_else(|error| panic!("{fixture}: no list: {error}: {output:?}"));
    let _ = std::fs::remove_file(&list);
    let mut blocks = vec![Vec::new()];
    for line in text.lines() {
        match line {
            "" => blocks.push(Vec::new()),
            name => blocks.last_mut().expect("there is one").push(name.to_owned()),
        }
    }
    assert!(blocks.pop().is_some_and(|after| after.is_empty()), "{fixture}: the last block has no end");
    (output, blocks)
}

/// The library functions that ran in `fixture`, in any of its threads.
fn ran(fixture: &str) -> BTreeSet<String> {
    blocks(fixture).1.into_iter().flatten().collect()
}

/// The names of all functions `vela dump ir` prints of `fixture`.
fn dumped(fixture: &str) -> HashSet<String> {
    let output = vela().args(["dump", "ir", fixture]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let module = vela_ir::text::parse(&String::from_utf8(output.stdout).unwrap()).unwrap();
    module.functions.iter().map(|function| function.name.to_string()).collect()
}

#[test]
fn the_functions_that_ran_are_listed() {
    let known = dumped("console.cjs");
    for &(fixture, code) in PROGRAMS {
        let (output, blocks) = blocks(fixture);
        assert_eq!(output.status.code(), Some(code), "{fixture}: {output:?}");
        assert!(!blocks.is_empty(), "{fixture}");
        for block in &blocks {
            let unique: HashSet<&String> = block.iter().collect();
            assert_eq!(unique.len(), block.len(), "{fixture}: a name twice");
            let unknown: Vec<&String> = block.iter().filter(|name| !known.contains(*name)).collect();
            assert!(unknown.is_empty(), "{fixture}: not in `vela dump ir`: {unknown:?}");
        }
        let all: BTreeSet<&String> = blocks.iter().flatten().collect();
        assert!(all.len() > 100, "{fixture}: {}", all.len());
        println!("{fixture}: {} library functions ran", all.len());
    }
}

/// What ran is among what the analysis says can run, for the program and what it starts.
#[test]
fn what_ran_can_be_reached() {
    for &(fixture, _) in PROGRAMS {
        let rt = vela::Rt::new();
        let graph = rt.graph(&fixtures().join(fixture), &[]).unwrap();
        let reach = rt.reach(&graph).unwrap();
        let can: HashSet<&str> = reach.module.functions.iter().enumerate().filter(|&(at, _)| reach.reached.contains(at)).map(|(_, function)| function.name.as_str()).collect();
        let ran = ran(fixture);
        let missed: Vec<&String> = ran.iter().filter(|name| !can.contains(name.as_str())).collect();
        println!("{fixture}: {} ran, {} can, of {}; unknown: {:?}", ran.len(), can.len(), reach.module.functions.len(), reach.asked.unknown.iter().map(|unknown| (unknown.line, unknown.reason)).collect::<Vec<_>>());
        assert!(missed.is_empty(), "{fixture}: ran and is left out: {missed:?}");
    }
}

/// The same of the executable `vela build` makes of each program, which starts by its own way.
#[test]
fn what_ran_in_an_executable_can_be_reached() {
    let executable = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("reach-{}", std::process::id()));
    for &(fixture, code) in PROGRAMS {
        let built = vela().args(["build", fixture, "--output"]).arg(&executable).output().unwrap();
        assert!(built.status.success(), "{fixture}: {built:?}");
        let mut command = Command::new(&executable);
        command.current_dir(fixtures()).env_remove("NODE_OPTIONS");
        let (output, blocks) = listed(command, fixture);
        assert_eq!(output.status.code(), Some(code), "{fixture}: {output:?}");
        let rt = vela::Rt::new();
        let graph = rt.graph(&fixtures().join(fixture), &[]).unwrap();
        let reach = rt.reach(&graph).unwrap();
        let can: HashSet<&str> = reach.module.functions.iter().enumerate().filter(|&(at, _)| reach.reached.contains(at)).map(|(_, function)| function.name.as_str()).collect();
        let ran: BTreeSet<&String> = blocks.iter().flatten().collect();
        assert!(ran.len() > 100, "{fixture}: {}", ran.len());
        let missed: Vec<&&String> = ran.iter().filter(|name| !can.contains(name.as_str())).collect();
        assert!(missed.is_empty(), "{fixture}: ran in the executable and is left out: {missed:?}");
    }
    std::fs::remove_file(&executable).unwrap();
}

/// A worker adds a list of its own.
#[test]
fn a_worker_lists_what_it_ran() {
    assert_eq!(blocks("worker.cjs").1.len(), 2);
}

/// What runs only in some programs is listed only for them.
#[test]
fn the_list_follows_the_program() {
    let (console, zlib) = (ran("console.cjs"), ran("zlib.cjs"));
    assert!(zlib.difference(&console).count() > 20);
}
