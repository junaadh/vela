//! `primordials`: what trusted sources (the prelude, Node's ported modules) call the
//! built-ins through, unaffected by what a program patches, and out of its reach.

use std::path::PathBuf;
use vela::{Rt, Value};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/primordials").join(name)
}

#[test]
fn trusted_sources_keep_the_original_built_ins() {
    let probe = std::fs::read_to_string(fixture("probe.ts")).unwrap();
    let mut rt = Rt::new();
    rt.add_source("probe:primordials", probe);
    let got = rt.run(fixture("program.mjs")).map_err(|error| error.to_string());
    assert_eq!(got, Ok(Value::from("ab|Q|5|2|true| ; ab|Q|5|2|true| ; undefined")));
}
