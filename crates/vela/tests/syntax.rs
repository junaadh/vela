//! Smaller pieces of syntax: optional chaining, ... Expected values come from Node (in strict mode). Every case runs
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
fn optional_chaining() {
    agree(
        "class Box { constructor(v) { this.v = v; } get() { return this.v; } } function run() { const o = { a: { b: { c: 7 } }, arr: [1, 2, 3], f: (x) => x * 2, box: new Box(5), n: null }; const nul = null; let u; let calls = 0; const side = () => { calls++; return \"k\"; }; const out = [ o?.a?.b?.c, o.a?.b.c, o.x?.y.z, nul?.a, u?.a.b.c, nul?.[side()], calls, o.arr?.[1], o.arr?.length, o.f?.(4), o.g?.(4), o.box?.get(), o.box.get?.(), o.n?.get(), o.arr?.map((x) => x + 1).join(), \"abc\"?.toUpperCase(), (nul?.a)?.b, o.missing?.(), u?.(), typeof o.nothing?.deep, o?.[\"a\"]?.[\"b\"]?.c, ]; return out.join(\" | \") + \" | \" + calls; }",
        "7 | 7 |  |  |  |  | 0 | 2 | 3 | 8 |  | 5 | 5 |  | 2,3,4 | ABC |  |  |  | undefined | 7 | 0",
    );
}

#[test]
fn optional_chaining_in_closures_and_typed_code() {
    agree(
        "function run() { const users = [{ name: \"a\", address: { zip: 10 } }, { name: \"b\" }, null]; const zips = users.map((u) => u?.address?.zip ?? -1); let total: number = 0; for (const u of users) { total += u?.address?.zip ?? 0; } const pick = (o, k) => o?.[k]?.toString(); return zips.join() + \",\" + total + \",\" + pick({ x: 12 }, \"x\") + \",\" + pick(null, \"x\"); }",
        "10,-1,-1,10,12,undefined",
    );
}

#[test]
fn optional_chain_is_not_a_target() {
    fails(
        "let o = {}; o?.a = 1;",
        "The left-hand side of an assignment expression must be a variable or a property access.",
    );
}
