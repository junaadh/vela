//! Strings are stored a byte per unit or two, whichever fits: no program can tell.

use std::path::Path;
use std::process::Command;
use vela::{Limits, Options, Rt, Value};

/// Every pair of one-byte and two-byte strings, through the operations that read them.
/// `widths.txt` is Node 22's output.
#[test]
fn both_widths_match_node() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/strings");
    let output = Command::new(env!("CARGO_BIN_EXE_vela")).arg(dir.join("widths.mjs")).output().unwrap();
    let expected = std::fs::read_to_string(dir.join("widths.txt")).unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{}", String::from_utf8_lossy(&output.stderr));
}

/// Text written around a long string goes into the room beside it: `nest.txt` is Node's.
#[test]
fn long_strings_with_text_around_them_match_node() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/strings");
    let output = Command::new(env!("CARGO_BIN_EXE_vela")).arg(dir.join("nest.mjs")).output().unwrap();
    let expected = std::fs::read_to_string(dir.join("nest.txt")).unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{}", String::from_utf8_lossy(&output.stderr));
}

/// A one-byte string that gets a two-byte unit moves; what shared its block stays. A
/// pattern's copy of its subject does not outlive the subject.
#[test]
fn widening_survives_collection() {
    let source = r#"
        function run() {
            const wide = String.fromCharCode(0x786);
            const base = "ab" + 1;
            const narrow = base + "c";
            const mixed = base + wide;
            const back = (mixed + "def").slice(4);
            let matched = "";
            for (let i = 0; i < 30; i++) {
                const text = "item " + i + " of a list that is longer than the short ones";
                matched = matched + /[0-9]+/.exec(text)[0];
            }
            return [narrow, mixed.length, mixed.charCodeAt(3), mixed.slice(0, 3) === base, back, matched].join();
        }
        run();
    "#;
    let digits: String = (0..30).map(|i| i.to_string()).collect();
    for stress in [false, true] {
        for use_type_evidence in [false, true] {
            let mut rt = Rt::new();
            rt.set_options(Options { use_type_evidence });
            rt.set_limits(Limits { heap_bytes: 1 << 30, steps: u64::MAX, ..Default::default() });
            rt.set_gc_stress(stress);
            let result = rt.run_source(Path::new("strings.ts"), source).map_err(|error| error.to_string());
            assert_eq!(result, Ok(Value::from(format!("ab1c,4,1926,true,def,{digits}").as_str())));
        }
    }
}
