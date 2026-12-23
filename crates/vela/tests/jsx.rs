//! JSX and TSX, which Vela runs though Node does not: compiled as TypeScript's `jsx`
//! settings say (the automatic runtime from `react` unless `tsconfig.json` or a pragma
//! picks another), against a small runtime package in the fixtures. Every case runs with
//! and without type evidence, each with and without a garbage collection at every safe
//! point.

use std::path::{Path, PathBuf};
use vela::{Options, Rt, Value};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/jsx")
        .join(name)
}

#[track_caller]
fn agree(name: &str, expected: &str) {
    for gc_stress in [false, true] {
        for use_type_evidence in [false, true] {
            let mut rt = Rt::new();
            rt.set_options(Options { use_type_evidence });
            rt.set_gc_stress(gc_stress);
            let got = rt.run(fixture(name)).map_err(|error| error.to_string());
            assert_eq!(got, Ok(Value::from(expected)), "{name}");
        }
    }
}

#[test]
fn the_default_runtime_is_react_s() {
    // No `jsx` setting: `react/jsx-runtime`, which these fixtures do not have.
    let error = Rt::new().run(fixture("default/app.jsx")).unwrap_err().to_string();
    assert!(error.contains("react/jsx-runtime"), "{error}");
}

#[test]
fn automatic_runtime() {
    agree(
        "app.tsx",
        r#"<h1 title="t">Hello, vela!</h1><ul class="nums"><li>2</li><li>4</li><li>6</li></ul><button type="submit">go</button> 7,8"#,
    );
}

#[test]
fn tsconfig_picks_the_runtime() {
    agree("classic/app.tsx", r#"a:{"href":"x"}:2 frag:null:1"#);
    agree("dev/app.jsx", "source");
}

#[test]
fn pragmas_pick_the_runtime() {
    agree("pragma.jsx", "b/xy");
}

#[test]
fn errors_point_into_the_jsx_file() {
    agree("stack.tsx", "at Object.Boom [as type] (stack.tsx:2:9)");
}
