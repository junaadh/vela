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

#[test]
fn enums() {
    agree(
        "enum Color { Red, Green = 5, Blue } enum Flags { None = 0, A = 1 << 0, B = 1 << 1, AB = A | B, Neg = -B, C = Flags.AB * 2 } enum Dir { Up = \"UP\", Down = \"DOWN\" } const enum Small { X = 3 } function run() { const c: Color = Color.Blue; return [Color.Red, Color.Green, c, Color[6], Color[Color.Red], Flags.AB, Flags.Neg, Flags.C, Flags[3], Dir.Up, Dir.Down, Small.X, Object.keys(Dir).length, Object.keys(Dir).join(), typeof Color].join(\" | \"); }",
        "0 | 5 | 6 | Blue | Red | 3 | -2 | 6 | AB | UP | DOWN | 3 | 2 | Up,Down | object",
    );
}

#[test]
fn parameter_properties() {
    agree(
        "class Point { area = this.x * this.y; constructor(public x: number, private readonly y: number = 2) { this.x += 1; } sum() { return this.x + this.y; } } class Named extends Point { label: string = \"n\" + this.x; constructor(public name: string, x: number) { super(x, 10); this.name = this.name.toUpperCase(); } } function run() { const p = new Point(3); const q = new Named(\"q\", 1); return [p.x, p.area, p.sum(), q.name, q.x, q.area, q.label, Object.keys(q).join()].join(\" | \"); }",
        "4 | NaN | 6 | Q | 2 | NaN | n2 | x,y,area,name,label",
    );
}

#[test]
fn computed_enum_members_and_namespaces() {
    agree(
        "function f() { return 10; } enum E { A = f(), B = 2, C } namespace Geometry {   export const unit = 1;   export function double(x: number) { return x * 2 * unit; }   export namespace Inner { export const deep = \"d\"; } } namespace Geometry { export const extra = Geometry.double(3); } const enum Small { X = 3 } function run() { return [E.A, E.B, E.C, E[2], Geometry.double(4), Geometry.Inner.deep, Geometry.extra, Small.X, typeof Geometry].join(\" | \"); }",
        "10 | 2 | 3 | B | 8 | d | 6 | 3 | object",
    );
}

#[test]
fn for_in() {
    agree(
        "class P { constructor() { this.a = 1; this.b = 2; } m() {} } function run() { const out = []; const o = { x: 1, y: \"two\", z: [3] }; for (const k in o) { out.push(k + \"=\" + o[k]); } for (let i in [7, 8, 9]) { out.push(typeof i + i); } for (const k in new P()) { out.push(k); } for (const k in null) { out.push(\"never\"); } for (const k in undefined) { out.push(\"never\"); } for (const k in 5) { out.push(\"never\"); } for (const c in \"hi\") { out.push(c); } let last; for (last in { p: 1, q: 2 }) {} out.push(last); var v; for (v in { r: 1 }) { break; } out.push(v); const fs = []; for (const k in { s: 1, t: 2 }) { fs.push(() => k); } out.push(fs.map((f) => f()).join(\"\")); for (const [first] in { uv: 1 }) { out.push(first); } return out.join(\",\"); }",
        "x=1,y=two,z=3,string0,string1,string2,a,b,0,1,q,r,st,u",
    );
}

#[test]
fn delete() {
    agree(
        "class P { constructor() { this.a = 1; this.b = 2; this.c = 3; } } function run() { const out = []; const o = { x: 1, y: 2, z: 3 }; out.push(delete o.y, Object.keys(o).join(), o.y, \"y\" in o, o.z); o.y = 9; out.push(Object.keys(o).join()); const k = \"x\"; delete o[k]; out.push(JSON_like(o)); const p = new P(); const q = new P(); delete p.b; out.push(Object.keys(p).join(), p.c, q.b, delete p.missing); const read = (v) => v.c; for (let i = 0; i < 3; i++) { out.push(read(i % 2 ? p : q)); } const arr = [1, 2, 3]; delete arr[1]; out.push(arr.length, String(arr[1])); let err = \"\"; try { delete arr.length; } catch (e) { err = e.name; } out.push(err); try { delete null.x; } catch (e) { out.push(e.name); } out.push(delete 5); return out.join(\",\"); } function JSON_like(o) { return Object.keys(o).map((k) => k + \":\" + o[k]).join(\";\"); }",
        "true,x,z,,false,3,x,z,y,z:3;y:9,a,c,3,2,true,3,3,3,3,undefined,TypeError,TypeError,true",
    );
}

#[test]
fn delete_errors() {
    fails(
        "let x = 1; delete x;",
        "deleting a variable is not allowed in strict mode",
    );
    fails(
        "\"abc\".length; delete \"abc\"[0];",
        "Cannot delete property '0' of [object String]",
    );
}

#[test]
fn arguments_object() {
    agree(
        "function sum() { let total = 0; for (let i = 0; i < arguments.length; i++) { total += arguments[i]; } return total; } function first(a, b = 10, ...rest) { return [a, b, rest.length, arguments.length].join(\"/\"); } function viaArrow() { const f = () => arguments[0]; return f(); } function shadowedInside() { function inner() { return arguments.length; } return inner(1, 2, 3) + arguments.length; } const o = { m() { return Array.from(arguments).join(\"+\"); } }; class K { static s(x) { return x + arguments.length; } } function spreadArgs() { return [...arguments].join(\",\"); } function patternArgs() { const [a, b = 9] = arguments; return \"\" + a + \",\" + b; } class ArgBase { constructor(a, b) { this.v = \"\" + a + \",\" + b; } } class ArgChild extends ArgBase { constructor() { super(...arguments); } } function run() { return [sum(), sum(1, 2, 3), first(1), first(1, undefined, 3, 4), viaArrow(\"arrow\"), shadowedInside(9), o.m(\"a\", \"b\"), K.s(5, 6), [...(function () { return arguments; })(7, 8)].join(), spreadArgs(1, 2), patternArgs(3), new ArgChild(4, 5).v].join(\" | \"); }",
        "0 | 6 | 1/10/0/1 | 1/10/2/4 | arrow | 4 | a+b | 7 | 7,8 | 1,2 | 3,9 | 4,5",
    );
}

#[test]
fn default_derived_constructor_forwards_every_argument() {
    agree(
        "class A { constructor(...xs) { this.n = xs.length; this.last = xs[xs.length - 1]; } } class B extends A {} class C extends B { m() { return 1; } } function run() { const c = new C(1, 2, 3, 4, 5, 6, 7, 8, 9, 10); const b = new B(); return c.n + \",\" + c.last + \",\" + b.n; }",
        "10,10,0",
    );
}

#[test]
fn undeclared_names_and_constants_fail_when_they_run() {
    agree(
        "function run() { const out = []; out.push(typeof nope, typeof (nope2)); if (false) { neverDefined(); } try { missing + 1; } catch (e) { out.push(e.name, e instanceof ReferenceError); } try { alsoMissing = 5; } catch (e) { out.push(e.name); } const c = 1; try { c = 2; } catch (e) { out.push(e.name); } try { c++; } catch (e) { out.push(e.name); } let calls = 0; try { c += (calls++, 1); } catch (e) { out.push(e.name, calls); } try { for (c of [1]) {} } catch (e) { out.push(e.name); } return out.join(); }",
        "undefined,undefined,ReferenceError,true,ReferenceError,TypeError,TypeError,TypeError,1,TypeError",
    );
}

#[test]
fn parameters_bind_in_order() {
    agree(
        "function f(a = b, b = 2) { return a + \",\" + b; }\nfunction g(a, b = a * 10, c = a + b) { return [a, b, c].join(\"/\"); }\nfunction run() { const out = []; try { f(); } catch (e) { out.push(e.name); } out.push(f(1)); try { f(undefined, 5); } catch (e) { out.push(e.name); } return out.join(\" | \") + \" | \" + g(1) + \" | \" + g(1, 2); }",
        "ReferenceError | 1,2 | ReferenceError | 1/10/11 | 1/2/3",
    );
    agree(
        "function f([a, b], c = a + b, { d } = { d: c * 2 }) { return [a, b, c, d].join(\"/\"); } const g = ({ x }, y = x) => x + y; function h(a = b, [b] = [1]) { return a + b; } function k(...[p, q]) { return p + q; } class C { constructor({ v }, w = v) { this.s = v + w; } } function run() { const out = [f([1, 2]), f([1, 2], 10), f([1, 2], 3, { d: 4 }), g({ x: 5 }), g({ x: 5 }, 1), k(3, 4), new C({ v: 2 }).s]; try { h(); } catch (e) { out.push(e.name); } return out.join(\" | \"); }",
        "1/2/3/6 | 1/2/10/20 | 1/2/3/4 | 10 | 6 | 7 | 4 | ReferenceError",
    );
}
