//! `JSON` (`parse` with revivers and their `context`, `stringify`, `rawJSON`) and JSON
//! files imported `with { type: "json" }`. Expected output comes from Node 26; errors
//! compare by class, since their messages are Vela's own. Every case runs with and
//! without type evidence, each with and without a garbage collection at every safe
//! point.

use std::path::{Path, PathBuf};
use vela::{Options, Rt, Value};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/json")
        .join(name)
}

/// What fixture `name` gives in every configuration.
fn outcomes(name: &str) -> Vec<Result<String, String>> {
    let mut out = Vec::new();
    for gc_stress in [false, true] {
        for use_type_evidence in [false, true] {
            let mut rt = Rt::new();
            rt.set_options(Options { use_type_evidence });
            rt.set_gc_stress(gc_stress);
            out.push(
                rt.run(fixture(name))
                    .map_err(|error| error.to_string())
                    .map(|value| match value {
                        Value::String(units) => String::from_utf16_lossy(&units),
                        other => format!("{other:?}"),
                    }),
            );
        }
    }
    out
}

#[track_caller]
fn agree(name: &str, expected: &str) {
    for got in outcomes(name) {
        assert_eq!(
            got.as_deref().map(str::trim_end),
            Ok(expected.trim_end()),
            "{name}"
        );
    }
}

#[track_caller]
fn fails(name: &str, expected: &str) {
    for got in outcomes(name) {
        let error = got.expect_err(name);
        assert!(error.contains(expected), "{name}: {error}");
    }
}

#[test]
fn texts_of_one_and_two_bytes_a_unit() {
    agree("units.mjs", &std::fs::read_to_string(fixture("units.txt")).unwrap());
}

#[test]
fn json_matches_node() {
    agree(
        "probe.mjs",
        &std::fs::read_to_string(fixture("probe.txt")).unwrap(),
    );
}

#[test]
fn plain_data_matches_node() {
    agree("plain.mjs", std::fs::read_to_string(fixture("plain.txt")).unwrap().trim_end());
}

#[test]
fn records_match_node() {
    agree("records.mjs", std::fs::read_to_string(fixture("records.txt")).unwrap().trim_end());
}

#[test]
fn json_imports_share_require_s_module() {
    agree(
        "main.mjs",
        "1 true default true true name,list,__proto__,extra true",
    );
    agree("via-reexport.mjs", "vela");
}

#[test]
fn json_imports_need_their_attribute() {
    fails("missing.mjs", "ERR_IMPORT_ATTRIBUTE_MISSING");
    fails("wrong-type.mjs", "ERR_IMPORT_ATTRIBUTE_TYPE_INCOMPATIBLE");
    fails("unsupported.mjs", "ERR_IMPORT_ATTRIBUTE_UNSUPPORTED");
    fails("named.mjs", "no export named 'name'");
    fails("bad.mjs", "SyntaxError");
}
