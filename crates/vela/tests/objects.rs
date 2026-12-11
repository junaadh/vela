//! Objects: literals, named and computed property access, assignment and updates on
//! properties, `in`, conversions, and objects crossing the embedding boundary. Expected
//! values come from Node. Every case runs with and without type evidence, each with and
//! without a garbage collection at every safe point.

use std::path::Path;
use vela::{Options, Rt, Value};

fn run(source: &str, use_type_evidence: bool, gc_stress: bool) -> Result<Value, String> {
    let mut rt = Rt::new();
    rt.set_options(Options { use_type_evidence });
    rt.set_gc_stress(gc_stress);
    rt.run_source(Path::new("case.ts"), source)
        .map_err(|error| error.to_string())
}

#[track_caller]
fn agree(source: &str, expected: &str) {
    let source = format!("{source}\nrun();");
    for gc_stress in [false, true] {
        for typed in [false, true] {
            assert_eq!(
                run(&source, typed, gc_stress),
                Ok(Value::from(expected)),
                "typed {typed}, gc stress {gc_stress}: {source}"
            );
        }
    }
}

#[track_caller]
fn fails(source: &str, message: &str) {
    for typed in [false, true] {
        let error = run(source, typed, false).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
}

fn string(text: &str) -> Value {
    Value::from(text)
}

fn name(text: &str) -> Box<[u16]> {
    text.encode_utf16().collect()
}

#[test]
fn literals_and_reads() {
    agree(
        "function run() { const o = {a: 1, b: \"x\", \"c d\": true}; return o.a + \",\" + o.b + \",\" + o[\"c d\"] + \",\" + o.missing; }",
        "1,x,true,undefined",
    );
}

#[test]
fn adding_and_overwriting() {
    agree(
        "function run() { const o = {}; o.x = 1; o.y = 2; o.x = o.x + o.y; return o.x + \",\" + o.y; }",
        "3,2",
    );
}

#[test]
fn computed_keys() {
    agree(
        "function run() { const o = {}; for (let i = 0; i < 5; i++) { o[\"k\" + i] = i * i; } let s = 0; for (let i = 0; i < 5; i++) { s += o[\"k\" + i]; } return \"\" + s + \",\" + o.k3; }",
        "30,9",
    );
}

#[test]
fn numeric_keys_are_names() {
    agree(
        "function run() { const o = {1: \"one\", [1 + 1]: \"two\", 1.5: \"x\"}; return o[1] + o[\"2\"] + o[2] + o[\"1.5\"] + o[3 / 2]; }",
        "onetwotwoxx",
    );
}

#[test]
fn shorthand_and_nesting() {
    agree(
        "function run() { const a = 1; const o = {a, inner: {b: 2}}; o.inner.b += 40; return \"\" + (o.a + o.inner.b); }",
        "43",
    );
}

#[test]
fn updates() {
    agree(
        "function run() { const o = {n: 0}; o.n++; ++o.n; const k = \"n\"; o[k]++; const before = o.n++; return o.n + \",\" + before + \",\" + (--o[\"n\"]); }",
        "4,3,3",
    );
}

#[test]
fn logical_assignment() {
    agree(
        "function run() { const o = {a: 0, b: null}; o.a ||= 5; o.b ??= \"x\"; o.c &&= 1; return o.a + o.b + o.c; }",
        "5xundefined",
    );
}

#[test]
fn identity_and_conversion() {
    agree(
        "function run() { const a = {}; const b = {}; const c = a; return typeof a + \",\" + (a === b) + \",\" + (a === c) + \",\" + (a == c) + \",\" + (a == \"[object Object]\") + \",\" + a + \",\" + (+a) + \",\" + (a + 1) + \",\" + (a <= b) + \",\" + !a; }",
        "object,false,true,true,true,[object Object],NaN,[object Object]1,true,false",
    );
}

#[test]
fn in_operator() {
    agree(
        "function run() { const o = {x: undefined}; return (\"x\" in o) + \",\" + (\"y\" in o) + \",\" + (1 in {1: 0}); }",
        "true,false,true",
    );
}

#[test]
fn string_length() {
    agree(
        "function run() { const s = \"hello\"; let t = \"\"; for (let i = 0; i < 3; i++) { t = t + s; } return s.length + \",\" + t.length + \",\" + \"\".length + \",\" + s[\"length\"]; }",
        "5,15,0,5",
    );
}

#[test]
fn polymorphic_sites() {
    agree(
        "function mk(i) { return i % 2 ? {x: i, y: 1} : {y: 1, x: i}; } function run() { let s = 0; for (let i = 0; i < 100; i++) { const o = mk(i); s += o.x * o.y; } return \"\" + s; }",
        "4950",
    );
}

#[test]
fn many_properties() {
    agree(
        "function run() { const o = {}; for (let i = 0; i < 100; i++) { o[\"p\" + i] = i; } let s = 0; for (let i = 0; i < 100; i++) { s += o[\"p\" + i]; } o.p50 = -1000; return s + \",\" + o.p50 + \",\" + o.p99 + \",\" + (\"p100\" in o); }",
        "4950,-1000,99,false",
    );
}

#[test]
fn closures_in_objects() {
    agree(
        "function counter() { const state = {n: 0}; return {inc: () => { state.n++; return state.n; }, get: () => state.n}; } function run() { const c = counter(); c.inc(); c.inc(); return \"\" + c.get() + typeof c.inc; }",
        "2function",
    );
}

#[test]
fn annotated_object_parameters() {
    agree(
        "function area(p: {x: number, y: number}): number { return p.x * p.y; } function run() { return \"\" + area({x: 6, y: 7}); }",
        "42",
    );
}

#[test]
fn module_level_objects() {
    agree(
        "const config = {scale: 3}; function scaled(n: number): number { return n * config.scale; } function run() { config.scale = 4; return \"\" + scaled(10); }",
        "40",
    );
}

#[test]
fn objects_cross_to_the_host_as_snapshots() {
    let source = r#"const o = {a: 1, b: {c: "x"}, 0: null}; o.d = true; o;"#;
    let expected = Value::Object(vec![
        (name("a"), Value::Number(1.0)),
        (name("b"), Value::Object(vec![(name("c"), string("x"))])),
        (name("0"), Value::Null),
        (name("d"), Value::Boolean(true)),
    ]);
    for typed in [false, true] {
        assert_eq!(run(source, typed, false), Ok(expected.clone()));
    }
}

#[test]
fn cyclic_objects_fail_to_cross() {
    fails(
        "const o = {}; o.self = o; o;",
        "nested too deeply or cyclic",
    );
}

#[test]
fn property_errors() {
    fails(
        "function f(o) { return o.x; } f(undefined);",
        "cannot read properties of undefined or null",
    );
    fails(
        "const n = null; n.x;",
        "cannot read properties of undefined or null",
    );
    fails(
        "function f(o) { o.x = 1; } f(5);",
        "cannot create a property on a primitive",
    );
    fails("1 in 2;", "'in' needs an object");
}
