//! Decorators, which Node does not run: lowered as TypeScript lowers them, the standard
//! ones (2023-11) unless `tsconfig.json` sets `experimentalDecorators`.

use std::path::Path;
use vela::{Rt, Value};

fn run(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/decorators").join(name);
    Rt::new().run(path).unwrap()
}

#[test]
fn standard_decorators() {
    assert_eq!(
        run("standard.mjs"),
        Value::from("method s | method m | class A | w:1 | w:2 | 6 | true | 2 | 21 | 1 | sub")
    );
}

#[test]
fn experimental_decorators() {
    assert_eq!(run("legacy/main.ts"), Value::from("prop x object | call hi | 3 | true"));
}
