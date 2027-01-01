//! `--disallow-code-generation-from-strings`, which `--native=only` builds with.

#![cfg(feature = "node")]

use std::process::Command;

fn vela() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vela"));
    command.current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/code_from_text")).env_remove("NODE_OPTIONS");
    command
}

/// The expected output is Node's, run with the same option.
#[test]
fn code_made_from_strings_is_refused_as_in_node() {
    let flag = "--disallow-code-generation-from-strings";
    let expected = include_str!("fixtures/code_from_text/eval.txt");
    let given = vela().args([flag, "eval.cjs"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&given.stdout), expected, "{given:?}");
    let from_environment = vela().arg("eval.cjs").env("NODE_OPTIONS", flag).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&from_environment.stdout), expected, "{from_environment:?}");
    assert!(from_environment.stderr.is_empty(), "{from_environment:?}");
    // The last of the two counts.
    let taken_back = vela().args([flag, "--no-disallow-code-generation-from-strings", "-p", "eval('1 + 1')"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&taken_back.stdout), "2\n", "{taken_back:?}");
}
