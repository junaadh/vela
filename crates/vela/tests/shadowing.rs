//! Shadowing: inner blocks, closures, parameters and `catch` reusing an outer name, and
//! locals named like module functions. Expected values come from Node (in strict mode). Every case runs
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
fn block_shadowing() {
    agree(
        "function run() { const out = []; const x = 1; { const x = 2; out.push(x); { let x = 3; out.push(x); } out.push(x); } out.push(x); for (let i = 0; i < 2; i++) { const x = i * 10; out.push(x); } return out.join(); }",
        "2,3,2,1,0,10",
    );
}

#[test]
fn closures_see_the_inner_binding() {
    agree(
        "function run() { let x = \"outer\"; const fs = []; { let x = \"inner\"; fs.push(() => x); x = \"inner2\"; } fs.push(() => x); const g = (x) => x + \"!\"; return fs.map((f) => f()).join() + \",\" + g(\"param\") + \",\" + x; }",
        "inner2,outer,param!,outer",
    );
}

#[test]
fn catch_and_params_shadow() {
    agree(
        "function f(e) { try { throw new Error(\"thrown\"); } catch (e) { return e.message; } }\nfunction g(v) { const h = (v) => v * 2; return h(v + 1) + v; }\nfunction run() { const e = \"kept\"; let msg = \"\"; try { null.x; } catch (e) { msg = e.name; } return f(\"p\") + \",\" + g(1) + \",\" + msg + \",\" + e; }",
        "thrown,5,TypeError,kept",
    );
}

#[test]
fn locals_shadow_module_functions() {
    agree(
        "function helper() { return \"module\"; }\nfunction run() { const a = helper(); { const helper = () => \"local\"; return a + \",\" + helper(); } }",
        "module,local",
    );
}

#[test]
fn typed_shadowing() {
    agree(
        "function run() { let total: number = 0; for (let i = 0; i < 5; i++) { const total = i * 2; if (total > 100) { return -1; } } let s: string = \"a\"; { let s = 5; s = s + 1; total += s; } return total + s; }",
        "6a",
    );
}

#[test]
fn var_and_functions() {
    agree(
        "function outer() { return \"outer\"; }\nfunction run() { const out = []; function inner() { function outer() { return \"nested\"; } return outer(); } out.push(inner(), outer()); var v = 1; { let v2 = v; out.push(v2); } const f = () => { var v = 5; return v; }; out.push(f(), v); return out.join(); }",
        "nested,outer,1,5,1",
    );
}

#[test]
fn typed_inner_differs() {
    agree(
        "function run() { let n = 1; const parts = []; for (let i = 0; i < 3; i++) { let n = \"s\" + i; parts.push(n); } n = n + 1; { let n = [1, 2]; parts.push(n.length); } { const n = { k: 3 }; parts.push(n.k); } return parts.join() + \",\" + (n * 2); }",
        "s0,s1,s2,2,3,4",
    );
}

#[test]
fn loop_closures() {
    agree(
        "function run() { const fs = []; let i = 100; for (let i = 0; i < 3; i++) { const j = i; fs.push(() => i + j); } for (const i of [7, 8]) { fs.push(() => i); } return fs.map((f) => f()).join() + \",\" + i; }",
        "0,2,4,7,8,100",
    );
}

#[test]
fn class_shadowing() {
    agree(
        "class P { v() { return \"P\"; } }\nfunction run() { const a = new P().v(); { class P { v() { return \"inner\"; } } return a + \",\" + new P().v(); } }",
        "P,inner",
    );
}

#[test]
fn mutation_hits_the_right_binding() {
    agree(
        "function run() { let x = 1; const bump = () => { x += 1; }; { let x = 10; x += 5; bump(); bump(); { let x = 0; bump(); } return x + \",\" + read(); } function read() { return \"r\"; } }",
        "15,r",
    );
}

#[test]
fn prelude_names() {
    agree(
        "function run() { const Math = { max: () => \"mine\" }; const String = (v) => \"S\" + v; const parseInt = 7; return Math.max(1, 2) + String(1) + parseInt; }",
        "mineS17",
    );
}

#[test]
fn vars_in_closures() {
    agree(
        "function run() { var v = 1; const f = () => { var v = 5; var w = v + 1; return w; }; function g(p) { var p; var q = p * 2; return q; } return f() + \",\" + g(3) + \",\" + v; }",
        "6,6,1",
    );
}

#[test]
fn one_scope_cannot_declare_a_name_twice() {
    fails(
        "let a = 1; let a = 2;",
        "`a` is already declared in this module",
    );
    fails(
        "function g() { let a = 1; { let b = 2; let b = 3; } } g();",
        "`b` is already declared in this scope",
    );
    fails(
        "function f(x) { let x = 1; } f(1);",
        "`x` is already declared in this scope",
    );
}

/// In a function's own scope, a function declaration may repeat a parameter, a `var` or
/// another function declaration: one binding, which the last function declaration
/// initializes before the body runs (Node in strict mode). Module scope and blocks are
/// lexical, where a repeat is an error.
#[test]
fn function_declarations_repeat_var_and_parameter_names() {
    agree(
        "function run() { var h = 1; function h() {} return typeof h; }",
        "number",
    );
    agree(
        "function run() { function h() {} var h; return typeof h; }",
        "function",
    );
    agree(
        "function run() { function h() { return 1; } function h() { return 2; } return h(); }",
        "2",
    );
    agree(
        "function g(a) { function a() {} return typeof a; } function run() { return g(5); }",
        "function",
    );
    agree(
        "function run() { var r = f(); var f = 3; function f() { return \"called\"; } return r + \":\" + f; }",
        "called:3",
    );
    agree(
        "function run() { var h = 1; function h() { return h; } var k = h; h = 7; return k + \":\" + h; }",
        "1:7",
    );
    fails(
        "function g() { let h; function h() {} } g();",
        "`h` is already declared in this scope",
    );
    fails(
        "function g() { function h() {} let h; } g();",
        "`h` is already declared in this scope",
    );
    fails(
        "function g() { { function h() {} function h() {} } } g();",
        "`h` is already declared in this scope",
    );
    fails(
        "var f = 1; function f() {}",
        "`f` is already declared in this module",
    );
}

#[test]
fn var_reuses_parameters_when_arguments_is_read() {
    agree(
        "function f(r) { const before = arguments[0]; for (var i = 0; i < 1; i++) { var r = i + 3; }
         return [before, r, arguments[0]].join(); } function run() { return f(2); }",
        "2,3,2",
    );
}
