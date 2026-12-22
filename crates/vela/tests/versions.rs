//! Target versions: Node 18 on and TypeScript 4.0 on. The built-ins a program sees are
//! the target Node's (MDN's browser-compat-data's versions; Node 22's checked against
//! Node 22.23), and syntax newer than the target warns (`too-new-for-target`) but runs.
//! Ranges from `engines` and the `typescript` dependency that Vela does not follow run
//! as the nearest version it does.

use std::path::{Path, PathBuf};
use vela::{Options, Rt, TargetConfig, Value};

fn fixture(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/versions")
        .join(path)
}

/// Runs `path` as `node` and `typescript` (when given), with and without type
/// evidence; its value and the lints it reported.
#[track_caller]
fn run(
    path: &str,
    node: Option<&str>,
    typescript: Option<&str>,
) -> (Result<Value, String>, Vec<String>) {
    let mut results = Vec::new();
    for use_type_evidence in [false, true] {
        let mut rt = Rt::new();
        rt.set_options(Options { use_type_evidence });
        let mut target = TargetConfig::new();
        if let Some(range) = node {
            target.node(range).unwrap();
        }
        if let Some(range) = typescript {
            target.typescript(range).unwrap();
        }
        rt.set_target(target);
        let value = rt.run(fixture(path)).map_err(|error| error.to_string());
        let lints = rt
            .take_diagnostics()
            .iter()
            .map(|diagnostic| format!("{}@{}", diagnostic.lint, diagnostic.line))
            .collect::<Vec<_>>();
        results.push((value, lints));
    }
    assert_eq!(results[0], results[1], "{path}: typed and generic differ");
    results.pop().unwrap()
}

#[test]
fn built_ins_are_the_target_nodes() {
    for (node, expected) in [
        (
            "18",
            "undefined undefined undefined undefined undefined undefined 2 SyntaxError true",
        ),
        (
            "20",
            "function undefined undefined undefined undefined undefined 2 v ok true",
        ),
        (
            "21",
            "function undefined undefined function undefined undefined 3 v ok true",
        ),
        (
            "22",
            "function function undefined function function undefined 3 v ok true",
        ),
        (
            "23",
            "function function function function function undefined 3 v ok true",
        ),
        (
            "24",
            "function function function function function function 3 v ok true",
        ),
    ] {
        let (value, _) = run("probe.ts", Some(node), None);
        assert_eq!(value, Ok(Value::from(expected)), "Node {node}");
    }
}

#[test]
fn newer_syntax_warns_and_runs() {
    // The `v` flag literal still runs on Node 18, where `new RegExp("a", "v")` throws.
    let (_, lints) = run("probe.ts", Some("18"), None);
    assert_eq!(lints, ["too-new-for-target@7"]);
    let (_, lints) = run("probe.ts", Some("20"), None);
    assert!(lints.is_empty(), "{lints:?}");
    // `with` from Node 18.20 and 20.10; `assert` until 22.
    for (node, expected) in [
        ("18.19", vec!["too-new-for-target@1"]),
        ("18.20", vec![]),
        ("19", vec!["too-new-for-target@1"]),
        ("20.9", vec!["too-new-for-target@1"]),
        ("21", vec![]),
        ("22", vec!["too-new-for-target@2"]),
    ] {
        let (value, lints) = run("attributes.mjs", Some(node), None);
        assert_eq!(value, Ok(Value::Number(2.0)), "Node {node}");
        assert_eq!(lints, expected, "Node {node}");
    }
}

#[test]
fn package_json_ranges_outside_what_vela_follows_run_as_the_nearest() {
    // `engines.node: ^18` is Node 18.20; `typescript: ^4.5.2` is TypeScript 4.9, so
    // `satisfies` is fine and `toSorted` is not there.
    let (value, lints) = run("old/main.ts", None, None);
    assert_eq!(value, Ok(Value::from("1,2,3:2")));
    assert!(lints.is_empty(), "{lints:?}");
    let (value, lints) = run("old/main.ts", None, Some("4.8"));
    assert_eq!(value, Ok(Value::from("1,2,3:2")));
    assert_eq!(lints, ["too-new-for-target@3"]);
}

#[test]
fn flags_outside_what_vela_follows_are_errors() {
    let mut target = TargetConfig::new();
    assert!(
        target
            .node("16")
            .unwrap_err()
            .contains("allows no Node version")
    );
    assert!(
        target
            .typescript("3.9")
            .unwrap_err()
            .contains("allows no TypeScript version")
    );
    assert!(target.node("18.0").is_ok());
    assert!(target.typescript("4.0").is_ok());
}

#[test]
fn built_ins_newer_than_the_target_are_missing() {
    for (node, expected) in [
        ("22", "undefined,undefined,undefined"),
        ("24", "function,undefined,undefined"),
        ("26", "function,function,function"),
    ] {
        let (value, _) = run("newer_built_ins.mjs", Some(node), None);
        assert_eq!(value, Ok(Value::from(expected)), "Node {node}");
    }
}

#[test]
fn import_meta_has_the_target_nodes_properties() {
    for (node, expected) in [
        ("18.0", "url"),
        ("18", "resolve,url"),
        ("20.5", "url"),
        ("20.6", "resolve,url"),
        ("20", "dirname,filename,resolve,url"),
        ("21.1", "resolve,url"),
        ("22.17", "dirname,filename,resolve,url"),
        ("22", "dirname,filename,main,resolve,url"),
        ("24.1", "dirname,filename,resolve,url"),
        ("24", "dirname,filename,main,resolve,url"),
    ] {
        let (value, _) = run("meta.mjs", Some(node), None);
        assert_eq!(value, Ok(Value::from(expected)), "Node {node}");
    }
}
