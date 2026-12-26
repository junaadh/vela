//! Destructuring and spread: patterns in declarations, parameters, assignments,
//! `for...of` heads and `catch`; spread in array literals, calls, `new`, `super` and object
//! literals; object rest. Expected values come from Node (in strict mode). Every case runs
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
fn object_patterns() {
    agree(
        "function run() { const o = { a: 1, b: { c: 2, d: [3, 4] }, \"e f\": 5 }; const { a, b: { c, d: [, x] = [] }, \"e f\": ef, z = 9 } = o; return a + \",\" + c + \",\" + x + \",\" + ef + \",\" + z; }",
        "1,2,4,5,9",
    );
}

#[test]
fn array_patterns_defaults_and_rest() {
    agree(
        "function run() { const [a, b = 10, ...rest] = [1, undefined, 3, 4]; const [p, [q, r] = [7, 8]] = [5]; const [s, ...t] = \"hey\"; return a + \",\" + b + \",\" + rest.length + \":\" + rest.join(\"\") + \",\" + p + q + r + \",\" + s + t; }",
        "1,10,2:34,578,he,y",
    );
}

#[test]
fn a_step_that_throws_closes_the_iterator() {
    agree(
        "function run() { const log = []; const it = () => { let n = 0; return { [Symbol.iterator]() { return { next() { log.push(\"n\"); return { done: false, value: n++ ? undefined : {} }; }, return() { log.push(\"r\"); return {}; } }; } }; }; const boom = () => { throw \"x\"; }; const o = { set p(v) { log.push(\"set\"); } }; try { const [a, b = boom()] = it(); } catch (e) { log.push(e); } try { [o[boom()]] = it(); } catch (e) { log.push(e); } [o.p, o.p] = it(); const [{ q }, r = [1]] = it(); return log.join() + q + r; }",
        "n,n,r,x,r,x,n,set,n,set,r,n,n,rundefined1",
    );
}

#[test]
fn object_rest() {
    agree(
        "function run() { const { a, ...others } = { a: 1, b: 2, c: 3 }; let ks = 0; for (const k of [others.a, others.b, others.c]) { ks = ks + (k === undefined ? 100 : k); } return a + \",\" + ks; }",
        "1,105",
    );
}

#[test]
fn parameters_and_arrows() {
    agree(
        "function area({ w, h = 2 }: { w: number; h?: number }) { return w * h; }\nconst sum = ([x, y]: number[]) => x + y;\nfunction run() { const pick = ({ n }) => n; return area({ w: 3 }) + \",\" + area({ w: 3, h: 4 }) + \",\" + sum([5, 6]) + \",\" + pick({ n: \"k\" }); }",
        "6,12,11,k",
    );
}

#[test]
fn assignment_patterns() {
    agree(
        "function run() { let a = 1, b = 2; [a, b] = [b, a]; const o = { x: 0, y: 0 }; ({ p: o.x, q: o.y } = { p: 7, q: 8 }); let r; const v = ([r] = [42]); return a + \",\" + b + \",\" + o.x + \",\" + o.y + \",\" + r + \",\" + v.length; }",
        "2,1,7,8,42,1",
    );
}

#[test]
fn for_of_and_catch_patterns() {
    agree(
        "function run() { let s = \"\"; for (const [k, v] of [[\"a\", 1], [\"b\", 2]]) { s += k + v; } let t = 0; let m, n; for ([m, n] of [[1, 2], [3, 4]]) { t += m * n; } let msg = \"\"; try { throw { code: 7, why: \"bad\" }; } catch ({ code, why }) { msg = why + code; } return s + \",\" + t + \",\" + msg; }",
        "a1b2,14,bad7",
    );
}

#[test]
fn closures_capture_destructured() {
    agree(
        "function run() { const fs = []; for (const { i } of [{ i: 1 }, { i: 2 }, { i: 3 }]) { fs.push(() => i * 10); } let s = 0; for (const f of fs) { s += f(); } return \"\" + s; }",
        "60",
    );
}

#[test]
fn array_spread() {
    agree(
        "function run() { const a = [2, 3]; const b = [1, ...a, 4, ...\"xy\", ...[]]; return b.length + \":\" + b.join(\",\"); }",
        "6:1,2,3,4,x,y",
    );
}

#[test]
fn call_spread() {
    agree(
        "function f(a, b, c) { return a + \"-\" + b + \"-\" + c; }\nclass P { x; y; constructor(x, y) { this.x = x; this.y = y; } }\nclass Q extends P { constructor() { super(...[1, 2]); } }\nfunction run() { const xs = [1, 2]; const o = { m(a, b) { return this.k + a + b; }, k: 10 }; const arr = [0]; arr.push(...xs, 3); const p = new P(...xs); const q = new Q(); return f(...xs, 3) + \",\" + f(...[9]) + \",\" + o.m(...xs) + \",\" + arr.join(\"\") + \",\" + p.x + p.y + \",\" + q.x + q.y; }",
        "1-2-3,9-undefined-undefined,13,0123,12,12",
    );
}

#[test]
fn object_spread() {
    agree(
        "function run() { const base = { a: 1, b: 2 }; const o = { ...base, b: 3, ...{ c: 4 }, ...null, ...[5] }; return o.a + \",\" + o.b + \",\" + o.c + \",\" + o[0]; }",
        "1,3,4,5",
    );
}

#[test]
fn object_rest_leaves_out_computed_keys() {
    agree(
        "function run() { let i = 0; const { [(i++, \"a\")]: v, ...r } = { a: 1, b: 2, c: 3 }; return v + \",\" + Object.keys(r).join(\"\") + \",\" + i; }",
        "1,bc,1",
    );
}

#[test]
fn errors() {
    fails("const [a] = 5;", "not iterable");
    fails("const [a] = {};", "not iterable");
    fails("const x = [...5];", "not iterable");
    fails("function f(a) { return a; } f(...{});", "Spread syntax requires ...iterable[Symbol.iterator] to be a function");
    fails("function f(a) { return a; } f(...{}, 1);", "not iterable");
}

#[test]
fn rest_parameters() {
    agree(
        "function f(a, ...rest) { return a + \":\" + rest.length + \":\" + rest.join(\",\"); }\nconst g = (...xs) => xs.length;\nclass P { v; constructor(...vs) { this.v = vs.join(\"\"); } }\nclass Q extends P { constructor(...args) { super(...args, \"!\"); } }\nfunction run() { const o = { m(...ys) { return ys.length; } }; return f(1) + \"|\" + f(1, 2, 3) + \"|\" + g() + g(1, 2) + \"|\" + o.m(...[1, 2, 3]) + \"|\" + new Q(\"a\", \"b\").v + \"|\" + f(...[7, 8, 9]); }",
        "1:0:|1:2:2,3|02|3|ab!|7:2:8,9",
    );
}

#[test]
fn rest_parameters_in_closures_and_loops() {
    agree(
        "function run() { let total = 0; const add = (...ns) => { for (const n of ns) { total += n; } return ns; }; for (let i = 0; i < 50; i++) { add(i, i, i); } const r = add(); return total + \",\" + r.length; }",
        "3675,0",
    );
}

#[test]
fn host_calls_fill_rest_parameters() {
    let program = vela_front::compile_source(
        Path::new("case.ts"),
        "export function count(first, ...more) { return first + more.length; }",
        Default::default(),
    )
    .unwrap();
    let program = vela::Program::new(program).unwrap();
    let args = [Value::Number(10.0), Value::Number(1.0), Value::Number(2.0)];
    assert_eq!(
        Rt::new().call(&program, "0:count", &args).unwrap(),
        Value::Number(12.0)
    );
}
