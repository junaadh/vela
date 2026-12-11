//! Arrays: literals, indexing, length, the built-in methods, conversions, `for...of`, and
//! arrays crossing the embedding boundary. Expected values come from Node. Every case runs
//! with and without type evidence, each with and without a garbage collection at every
//! safe point.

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
    let source = format!("{source}\n\"\" + run();");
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

#[test]
fn literals_and_indexing() {
    agree(
        "function run() { const a = [1, \"two\", true, null, undefined]; return a[0] + \",\" + a[1] + \",\" + a[2] + \",\" + a[3] + \",\" + a[4] + \",\" + a[5] + \",\" + a.length + \",\" + a[\"1\"] + \",\" + a[1.5]; }",
        "1,two,true,null,undefined,undefined,5,two,undefined",
    );
}

#[test]
fn writes_and_growth() {
    agree(
        "function run() { const a = []; for (let i = 0; i < 100; i++) { a[i] = i * 2; } a[a.length] = \"end\"; let s = 0; for (let i = 0; i < 100; i++) { s += a[i]; } return s + \",\" + a.length + \",\" + a[100]; }",
        "9900,101,end",
    );
}

#[test]
fn far_writes_fill_with_undefined() {
    agree(
        "function run() { const a = [1]; a[4] = 5; return a.length + \",\" + a[2] + \",\" + a.join(\"-\"); }",
        "5,undefined,1----5",
    );
}

#[test]
fn length_assignment() {
    agree(
        "function run() { const a = [1, 2, 3, 4, 5]; a.length = 2; const b = a.length; a.length = 4; return b + \",\" + a + \",\" + a.length + \",\" + a[3]; }",
        "2,1,2,,,4,undefined",
    );
}

#[test]
fn push_and_pop() {
    agree(
        "function run() { const a = []; const n = a.push(1, 2); a.push(3); const last = a.pop(); return n + \",\" + last + \",\" + a + \",\" + a.length + \",\" + [].pop(); }",
        "2,3,1,2,2,undefined",
    );
}

#[test]
fn join_and_to_string() {
    agree(
        "function run() { const a = [1, [2, 3], null, undefined, \"x\", {}]; return a.join() + \"|\" + a.join(\" \") + \"|\" + a + \"|\" + [] + \"|\" + [[]] + \"|\" + (\"\" + [1.5, -0, 1e21]); }",
        "1,2,3,,,x,[object Object]|1 2,3   x [object Object]|1,2,3,,,x,[object Object]|||1.5,0,1e+21",
    );
}

#[test]
fn index_of_and_includes() {
    agree(
        "function run() { const a = [1, \"1\", 0 / 0, 2, 1]; return a.indexOf(1) + \",\" + a.indexOf(\"1\") + \",\" + a.indexOf(0 / 0) + \",\" + a.includes(0 / 0) + \",\" + a.indexOf(1, 1) + \",\" + a.indexOf(1, -1) + \",\" + a.includes(3) + \",\" + a.indexOf(9); }",
        "0,1,-1,true,4,4,false,-1",
    );
}

#[test]
fn slice() {
    agree(
        "function run() { const a = [0, 1, 2, 3, 4]; return a.slice(1, 3) + \"|\" + a.slice(-2) + \"|\" + a.slice() + \"|\" + a.slice(3, 1).length + \"|\" + a.slice(-100, 100).length; }",
        "1,2|3,4|0,1,2,3,4|0|5",
    );
}

#[test]
fn arrays_convert_like_their_join() {
    agree(
        "function run() { return ([1, 2] + 1) + \",\" + (+[]) + \",\" + (+[7]) + \",\" + (+[1, 2]) + \",\" + ([2] == 2) + \",\" + ([1, 2] == \"1,2\") + \",\" + ([10] < [9]) + \",\" + ([10] < 9) + \",\" + typeof [] + \",\" + ([] == []) + \",\" + !![]; }",
        "1,21,0,7,NaN,true,true,true,false,object,false,true",
    );
}

#[test]
fn for_of_arrays() {
    agree(
        "function run() { let s = \"\"; for (const x of [3, 1, 2]) { s += x; } let t = 0; const a = [1, 2, 3]; for (let v of a) { v = v * 10; t += v; } return s + \",\" + t; }",
        "312,60",
    );
}

#[test]
fn for_of_sees_pushes() {
    agree(
        "function run() { const a = [1]; let n = 0; for (const x of a) { if (x < 5) { a.push(x + 1); } n++; } return n + \",\" + a; }",
        "5,1,2,3,4,5",
    );
}

#[test]
fn for_of_strings_and_control() {
    agree(
        "function run() { let s = \"\"; outer: for (const c of \"abcdef\") { if (c === \"b\") continue; if (c === \"e\") break outer; s += c; } return s; }",
        "acd",
    );
}

#[test]
fn for_of_var_and_existing() {
    agree(
        "function run() { let x; for (x of [1, 2, 3]) {} for (var y of [\"a\", \"b\"]) {} return x + y; }",
        "3b",
    );
}

#[test]
fn for_of_fresh_bindings() {
    agree(
        "function run() { const fs = []; for (const x of [1, 2, 3]) { fs.push(() => x); } let s = \"\"; for (const f of fs) { s += f(); } return s; }",
        "123",
    );
}

#[test]
fn string_indexing_and_methods() {
    agree(
        "function run() { const s = \"hello\"; return s[1] + s[\"4\"] + s[9] + \",\" + s.indexOf(\"l\") + \",\" + s.indexOf(\"l\", 3) + \",\" + s.indexOf(\"\") + \",\" + s.indexOf(\"z\") + \",\" + s.includes(\"ell\") + \",\" + s.slice(1, -1) + \",\" + s.slice(-3) + \",\" + \"ab\".indexOf(\"\", 9); }",
        "eoundefined,2,3,0,-1,true,ell,llo,2",
    );
}

#[test]
fn nested_arrays_and_objects() {
    agree(
        "function run() { const grid = [[1, 2], [3, 4]]; grid[1][0] += 10; const o = {items: [1, 2]}; o.items.push(3); return grid[1][0] + \",\" + grid + \",\" + o.items.length + \",\" + o.items; }",
        "13,1,2,13,4,3,1,2,3",
    );
}

#[test]
fn methods_on_objects_call_the_property() {
    agree(
        "function run() { const o = {double: (x) => x * 2}; return \"\" + o.double(21) + o[\"double\"](1); }",
        "422",
    );
}

#[test]
fn in_on_arrays() {
    agree(
        "function run() { const a = [5, 6]; return (0 in a) + \",\" + (2 in a) + \",\" + (\"length\" in a) + \",\" + (\"1\" in a); }",
        "true,false,true,true",
    );
}

#[test]
fn arrays_in_closures() {
    agree(
        "function run() { const items = []; const add = (x) => { items.push(x); return items.length; }; add(1); add(2); return add(3) + \",\" + items; }",
        "3,1,2,3",
    );
}

#[test]
fn module_level_arrays() {
    agree(
        "const log = []; function note(x) { log.push(x); } function run() { note(\"a\"); note(\"b\"); return log.join(\"+\"); }",
        "a+b",
    );
}

#[test]
fn arrays_cross_to_the_host_as_snapshots() {
    let source = r#"const a = [1, "x", [true, null], {k: undefined}]; a.push(a.length); a;"#;
    let expected = Value::Array(vec![
        Value::Number(1.0),
        Value::from("x"),
        Value::Array(vec![Value::Boolean(true), Value::Null]),
        Value::Object(vec![("k".encode_utf16().collect(), Value::Undefined)]),
        Value::Number(4.0),
    ]);
    for typed in [false, true] {
        assert_eq!(run(source, typed, false), Ok(expected.clone()));
    }
}

#[test]
fn host_arrays_become_arrays() {
    let module = vela_front::compile_source(
        Path::new("sum.ts"),
        "export function sum(a) { let s = 0; for (const x of a) { s += x; } a.push(0); return s + a.length; }",
        Options::default(),
    )
    .unwrap();
    let program = vela::Program::new(module).unwrap();
    let input = Value::Array(vec![Value::Number(1.0), Value::Number(2.0)]);
    assert_eq!(
        Rt::new().call(&program, "0:sum", &[input]).unwrap(),
        Value::Number(6.0)
    );
}

#[test]
fn cyclic_arrays_fail_to_cross() {
    fails("const a = []; a.push(a); a;", "nested too deeply or cyclic");
}

#[test]
fn array_errors() {
    fails("const a = [1, , 2];", "array holes are unsupported");
    fails(
        "const a = [1]; const b = [...a];",
        "array spread is unsupported",
    );
    fails("[1].map((x) => x);", "unsupported array method");
    fails("\"abc\".toUpperCase();", "unsupported string method");
    fails(
        "const a = []; a.name = 1;",
        "named properties on arrays are unsupported",
    );
    fails("for (const x of {}) {}", "value is not iterable");
    fails("const a = []; a[1e9] = 1;", "array too long");
    fails("const a = []; a.length = -1;", "invalid array length");
    fails(
        "for (const [x] of [[1]]) {}",
        "destructuring is unsupported",
    );
}
