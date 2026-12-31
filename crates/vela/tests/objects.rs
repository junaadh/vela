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
        "Cannot read properties of undefined (reading 'x')",
    );
    fails("const n = null; n.x;", "Cannot read properties of null (reading 'x')");
    fails(
        "function f(o) { o.x = 1; } f(5);",
        "Cannot create property 'x' on number '5'",
    );
    fails("1 in 2;", "Cannot use 'in' operator to search for '1' in 2");
}

/// Attributes: non-enumerable class methods and error properties, `Object.freeze`, `seal`,
/// `preventExtensions`, `defineProperty` and descriptors, frozen arrays, spread skipping
/// what is not enumerable.
#[test]
fn property_attributes() {
    agree(
        "class P { constructor() { this.a = 1; } m() { return 1; } static s() { return 2; } } function run() { const out = []; const p = new P(); out.push(Object.keys(p).join(), Object.keys(P.prototype).join(\"+\"), Object.getOwnPropertyNames(P.prototype).join(\"+\"), Object.keys(P).join(\"+\")); const k = []; for (const key in p) { k.push(key); } out.push(k.join()); const e = new RangeError(\"bad\"); out.push(Object.keys(e).length, e.message, Object.getOwnPropertyNames(e).join(\"+\"), JSON_like(Object.getOwnPropertyDescriptor(e, \"message\"))); const f = Object.freeze({ x: 1, y: { z: 2 } }); try { f.x = 2; } catch (err) { out.push(err.name); } try { f.w = 2; } catch (err) { out.push(err.name); } try { delete f.x; } catch (err) { out.push(err.name); } f.y.z = 3; out.push(f.x, f.y.z, Object.isFrozen(f), Object.isFrozen({}), Object.isSealed(Object.seal({ q: 1 })), Object.isExtensible(Object.preventExtensions({}))); const s = Object.seal({ v: 1 }); s.v = 5; out.push(s.v); try { delete s.v; } catch (err) { out.push(err.name); } const o = {}; Object.defineProperty(o, \"hidden\", { value: 7 }); out.push(o.hidden, Object.keys(o).length, JSON_like(Object.getOwnPropertyDescriptor(o, \"hidden\"))); try { o.hidden = 8; } catch (err) { out.push(err.name); } try { Object.defineProperty(o, \"hidden\", { value: 9 }); } catch (err) { out.push(err.name); } Object.defineProperty(o, \"open\", { value: 1, writable: true, enumerable: true, configurable: true }); out.push(Object.keys(o).join()); const arr = Object.freeze([1, 2, 3]); try { arr.push(4); } catch (err) { out.push(err.name); } try { arr[0] = 9; } catch (err) { out.push(err.name); } out.push(arr.join(), Object.isFrozen(arr), Object.isFrozen(\"str\"), [...arr].concat([4]).length); const spread = { ...e, ...p }; out.push(Object.keys(spread).join()); return out.join(\" | \"); } function JSON_like(d) { return Object.keys(d).map((k) => k + \":\" + d[k]).join(\",\"); }",
        "a |  | constructor+m |  | a | 0 | bad | stack+message | value:bad,writable:true,enumerable:false,configurable:true | TypeError | TypeError | TypeError | 1 | 3 | true | false | true | false | 5 | TypeError | 7 | 0 | value:7,writable:false,enumerable:false,configurable:false | TypeError | TypeError | open | TypeError | TypeError | 1,2,3 | true | true | 4 | a",
    );
}

/// Getters and setters: on classes (instance and static, through `super`), in object
/// literals and from `Object.defineProperty`; reads, writes, method calls through a
/// getter, descriptors.
#[test]
fn getters_and_setters() {
    agree(
        "class Temp { constructor(c) { this.c = c; } get f() { return this.c * 9 / 5 + 32; } set f(v) { this.c = (v - 32) * 5 / 9; } get label() { return \"T\" + this.c; } static get unit() { return \"C\"; } } class Hot extends Temp { get label() { return \"hot \" + super.label; } } function run() { const out = []; const t = new Temp(100); out.push(t.f, t.label, Temp.unit); t.f = 32; out.push(t.c, t.f); out.push(Object.keys(t).join(), Object.getOwnPropertyNames(Temp.prototype).join(\"+\")); const d = Object.getOwnPropertyDescriptor(Temp.prototype, \"f\"); out.push(typeof d.get, typeof d.set, d.enumerable, d.configurable); try { t.label = \"x\"; } catch (e) { out.push(e.name); } const o = { _v: 1, get v() { return this._v; }, set v(x) { this._v = x * 2; } }; o.v = 5; out.push(o.v, Object.keys(o).join()); let reads = 0; const counter = {}; Object.defineProperty(counter, \"n\", { get() { reads++; return reads; }, enumerable: false, configurable: true }); out.push(counter.n, counter.n, reads, Object.keys(counter).length); const k = \"dyn\"; out.push(counter[\"n\"], o[\"v\"]); const withMethod = { get fn() { return (x) => x + 1; } }; out.push(withMethod.fn(41)); const h = new Hot(10); out.push(h.label); const objs = [new Temp(0), new Temp(100)]; let sum = 0; for (const x of objs) { sum += x.f; } out.push(sum); out.push(JSON_like(Object.getOwnPropertyDescriptor(o, \"v\"))); return out.join(\" | \"); } function JSON_like(d) { return Object.keys(d).map((k) => k + \":\" + (typeof d[k] === \"function\" ? \"fn\" : d[k])).join(\",\"); }",
        "212 | T100 | C | 0 | 32 | c | constructor+f+label | function | function | false | true | TypeError | 10 | _v,v | 1 | 2 | 2 | 0 | 3 | 10 | 42 | hot T10 | 244 | get:fn,set:fn,enumerable:true,configurable:true",
    );
}

/// A setter added to a prototype after property additions were cached still runs; a
/// read-only inherited property can't be shadowed by assignment; a getter's throw
/// propagates.
#[test]
fn accessors_added_later_and_throwing() {
    agree(
        "class A {} function put(o) { o.x = 1; return o; } function run() { const log = []; for (let i = 0; i < 3; i++) { put(new A()); } Object.defineProperty(A.prototype, \"x\", { set(v) { log.push(\"set \" + v); }, get() { return \"proto\"; }, configurable: true }); const a = put(new A()); log.push(Object.keys(a).length, a.x); const frozenProto = {}; Object.defineProperty(A.prototype, \"y\", { value: 1, writable: false }); try { new A().y = 2; } catch (e) { log.push(e.name); } let thrown = \"\"; const bad = { get boom() { throw new RangeError(\"from getter\"); } }; try { bad.boom; } catch (e) { thrown = e.name + \":\" + e.message; } log.push(thrown); return log.join(\" | \"); }",
        "set 1 | 0 | proto | TypeError | RangeError:from getter",
    );
}

/// `Object.prototype`: what every object inherits (`hasOwnProperty`, `isPrototypeOf`,
/// `propertyIsEnumerable`, `toString` with its tags, `valueOf`), `instanceof Object`.
#[test]
fn object_prototype() {
    agree(
        "class P { constructor() { this.a = 1; } } function F() {} function run() { const out = []; const o = { x: 1 }; out.push(o.hasOwnProperty(\"x\"), o.hasOwnProperty(\"toString\"), \"toString\" in o, o.toString(), String(o), \"\" + o, `${o}`); out.push(new P() instanceof Object, [] instanceof Object, F instanceof Object, Object.prototype.isPrototypeOf(new P()), P.prototype.isPrototypeOf(new P())); out.push(Object.prototype.toString.call([1]), Object.prototype.toString.call(null), Object.prototype.toString.call(\"s\"), Object.prototype.toString.call(F), Object.prototype.toString.call(new RangeError(\"x\")), Object.prototype.toString.call(new P())); out.push(o.propertyIsEnumerable(\"x\"), [1].propertyIsEnumerable(0), o.valueOf() === o, \"abc\".hasOwnProperty(\"1\"), [5].hasOwnProperty(\"length\")); out.push(Object.getPrototypeOf({}) === Object.prototype, Object.getPrototypeOf(Object.prototype), Object.getPrototypeOf(F) === Function.prototype, Object.getPrototypeOf(Function.prototype) === Object.prototype); const keys = []; for (const k in { a: 1 }) { keys.push(k); } out.push(keys.join()); out.push(Object.keys(Object.prototype).length, typeof Object.prototype.hasOwnProperty, new P().constructor === P, ({}).constructor === Object); const bare = Object.create(null); out.push(\"toString\" in bare); return out.join(\" | \"); }",
        "true | false | true | [object Object] | [object Object] | [object Object] | [object Object] | true | true | true | true | true | [object Array] | [object Null] | [object String] | [object Function] | [object Error] | [object Object] | true | true | true | true | true | true |  | true | true | a | 0 | function | true | true | false",
    );
}

/// Key order: integer-like keys first, ascending, then the others as they were added,
/// in `Object.keys`, `for...in`, spread, `assign` and `getOwnPropertyNames`.
#[test]
fn integer_keys_come_first() {
    agree(
        "enum Color { Red, Green = 5, Blue } function run() { const out = []; const o = { b: 1, 10: \"ten\", a: 2, 2: \"two\", \"-1\": \"neg\", \"01\": \"lead\", 1.5: \"frac\", 4294967295: \"max\" }; out.push(Object.keys(o).join(), Object.values(o).join()); const k = []; for (const key in o) { k.push(key); } out.push(k.join()); out.push(Object.keys({ ...o }).join(), Object.keys(Object.assign({}, o)).join(), Object.getOwnPropertyNames(o).join()); out.push(Object.keys(Color).join(), JSONish(Object.entries({ z: 0, 3: 3, 1: 1 }))); const late = {}; late.x = 1; late[7] = 7; late[0] = 0; out.push(Object.keys(late).join()); return out.join(\" | \"); } function JSONish(entries) { return entries.map((e) => e[0] + \"=\" + e[1]).join(\",\"); }",
        "2,10,b,a,-1,01,1.5,4294967295 | two,ten,1,2,neg,lead,frac,max | 2,10,b,a,-1,01,1.5,4294967295 | 2,10,b,a,-1,01,1.5,4294967295 | 2,10,b,a,-1,01,1.5,4294967295 | 2,10,b,a,-1,01,1.5,4294967295 | 0,5,6,Red,Green,Blue | 1=1,3=3,z=0 | 0,7,x",
    );
}

/// `for...in` visits inherited enumerable keys too, each name once, the closest object's
/// own property (enumerable or not) hiding the same name further up.
#[test]
fn for_in_walks_the_prototype_chain() {
    agree(
        "class Base { constructor() { this.own = 1; } method() {} } function run() { const out = []; const proto = { inherited: 1, shadowed: 2, 5: \"five\" }; const o = Object.create(proto); o.mine = 3; o.shadowed = 4; o[1] = \"one\"; const k1 = []; for (const k in o) { k1.push(k); } out.push(k1.join()); const hidden = Object.create(proto); Object.defineProperty(hidden, \"inherited\", { value: 0, enumerable: false }); const k2 = []; for (const k in hidden) { k2.push(k); } out.push(k2.join()); const k3 = []; for (const k in new Base()) { k3.push(k); } out.push(k3.join()); const k4 = []; for (const k in [7, 8]) { k4.push(k); } out.push(k4.join()); const deep = Object.create(Object.create({ a: 1 }, { b: { value: 2, enumerable: true } })); deep.c = 3; const k5 = []; for (const k in deep) { k5.push(k); } out.push(k5.join(), Object.keys(deep).join()); return out.join(\" | \"); }",
        "1,mine,shadowed,5,inherited | 5,shadowed | own | 0,1 | c,b,a | c",
    );
}

/// `__proto__`: an accessor on `Object.prototype` (a non-object set is ignored), and in a
/// literal `__proto__: value` sets the prototype, while a computed or shorthand key, a
/// method and spread make an own property.
#[test]
fn proto_accessor_and_literals() {
    agree(
        "function run() { return [[].__proto__ === Array.prototype, ({}).__proto__ === Object.prototype, (function () {}).__proto__ === Function.prototype, \"x\".__proto__ === String.prototype, (1).__proto__ === Number.prototype, Object.create(null).__proto__, \"__proto__\" in {}, ({}).hasOwnProperty(\"__proto__\")].join(); }",
        "true,true,true,true,true,,true,false",
    );
    agree(
        "class A {} class B extends A {} function run() { return (new B().__proto__ === B.prototype) + \":\" + (B.__proto__ === A); }",
        "true:true",
    );
    agree(
        "function run() { const o: any = {}; const p = { k: 1 }; o.__proto__ = p; o.__proto__ = 5; return o.k + \":\" + (Object.getPrototypeOf(o) === p); }",
        "1:true",
    );
    agree(
        "function run() { const o: any = { __proto__: { k: 2 } }; const n: any = { __proto__: null, a: 1 }; const s: any = { __proto__: 5 }; return o.k + \":\" + Object.keys(o).length + \":\" + Object.getPrototypeOf(n) + \":\" + (Object.getPrototypeOf(s) === Object.prototype); }",
        "2:0:null:true",
    );
    agree(
        "function run() { const __proto__ = 3; const a: any = { [\"__proto__\"]: 5 }; const b: any = { __proto__ }; const c: any = { ...a }; const { x, ...r }: any = { x: 1, [\"__proto__\"]: 2 }; return [a.__proto__, b.__proto__, c.__proto__, r.__proto__, Object.keys(c).join(), Object.getPrototypeOf(c) === Object.prototype].join(); }",
        "5,3,5,2,__proto__,true",
    );
    agree(
        "function run() { const d: any = Object.getOwnPropertyDescriptor(Object.prototype, \"__proto__\"); const a: any = {}; const b = Object.create(a); let r = \"\"; try { a.__proto__ = b; } catch (e) { r = e.name; } return typeof d.get + typeof d.set + d.enumerable + d.configurable + r; }",
        "functionfunctionfalsetrueTypeError",
    );
}

#[test]
fn functions_take_their_computed_keys_as_names() {
    agree(
        "const k = \"x\"; const s = Symbol(\"d\"); const e = Symbol(); function run() { const o: any = { get [k]() { return 1; }, set [s](v: any) {}, [e]() {}, [k + 2]: () => {}, [k + 3]: function named() {}, 1.5: () => {}, [\"a.b\"]() {}, [Symbol.iterator]() {}, [1 + 1]() {} }; class C { [k]() {} static [s]() {} get [e]() { return 1; } \"str\"() {} 7() {} get g() { return 1; } } let n = 0; const key = { toString() { n++; return \"t\"; } }; const p: any = { [key as any]() {} }; return [Object.getOwnPropertyDescriptor(o, \"x\")!.get!.name, Object.getOwnPropertyDescriptor(o, s)!.set!.name, JSON.stringify(o[e].name), o.x2.name, o.x3.name, o[\"1.5\"].name, o[\"a.b\"].name, o[Symbol.iterator].name, o[2].name, (C.prototype as any).x.name, (C as any)[s].name, JSON.stringify(Object.getOwnPropertyDescriptor(C.prototype, e)!.get!.name), (C.prototype as any).str.name, (C.prototype as any)[7].name, Object.getOwnPropertyDescriptor(C.prototype, \"g\")!.get!.name, p.t.name, n].join(\"|\"); }",
        "get x|set [d]|\"\"|x2|named|1.5|a.b|[Symbol.iterator]|2|x|[d]|\"get \"|str|7|get g|t|1",
    );
}

#[test]
fn proxy_keys_prototype_and_delete() {
    agree(r#"
function run() {
  const sym = Symbol("k");
  const proto = {};
  const target = {a: 1, b: 2, [sym]: 3};
  let calls = 0;
  const handler = {
    ownKeys(t) { calls++; return [sym, "b", "virtual", "a"]; },
    getPrototypeOf(t) { return this === handler && t === target ? proto : null; },
    deleteProperty(t, k) { return k === "a" && Reflect.deleteProperty(t, k); }
  };
  const p = new Proxy(target, handler);
  const out = [Reflect.ownKeys(p).map(String).join(","), Object.keys(p), Object.values(p),
    Object.getOwnPropertyNames(p), Object.getOwnPropertySymbols(p)[0] === sym,
    Object.getPrototypeOf(p) === proto, Reflect.getPrototypeOf(p) === proto,
    Object.keys({...p}), calls, Reflect.deleteProperty(p, "b"), delete p.a, "a" in target];
  for (const key in p) out.push(key);
  const fixed = Object.freeze({x: 1});
  for (const op of [() => delete p.b,
    () => Reflect.ownKeys(new Proxy({}, {ownKeys() {return ["a","a"];}})),
    () => Reflect.ownKeys(new Proxy(fixed, {ownKeys() {return [];}})),
    () => Reflect.getPrototypeOf(new Proxy(fixed, {getPrototypeOf() {return null;}})),
    () => Reflect.deleteProperty(new Proxy(fixed, {deleteProperty() {return true;}}), "x")]) {
    try { op(); out.push("missed"); } catch (e) { out.push(e.name); }
  }
  return out.join("|");
}
"#,
        "Symbol(k),b,virtual,a|b,a|2,1|b,virtual,a|true|true|true|b,a|6|false|true|false|b|TypeError|TypeError|TypeError|TypeError|TypeError",
    );
}

#[test]
fn proxy_prototypes_participate_in_instanceof() {
    agree(
        r#"function run() {
          class C {}
          const p = new Proxy({x: 1, y: 2}, {
            getPrototypeOf() { return C.prototype; },
            ownKeys() { return ["y"]; }
          });
          const child = Object.create(p);
          const keys = [];
          for (const key in child) keys.push(key);
          return [p instanceof C, child instanceof C, C.prototype.isPrototypeOf(p), keys].join();
        }"#,
        "true,true,true,y",
    );
}

#[test]
fn proxy_descriptors_and_integrity() {
    agree(
        r#"
function run() {
  const out = [];
  const proto = {};
  const target = {};
  const handler = {
    isExtensible(t) { return Reflect.isExtensible(t); },
    preventExtensions(t) { return Reflect.preventExtensions(t); },
    setPrototypeOf(t, v) { return Reflect.setPrototypeOf(t, v); },
    ownKeys(t) { return ["virtual", ...Reflect.ownKeys(t)]; },
    getOwnPropertyDescriptor(t, k) {
      if (k === "virtual") return {value: 42, enumerable: true, configurable: true};
      return Reflect.getOwnPropertyDescriptor(t, k);
    },
    defineProperty(t, k, d) {
      out.push(this === handler, k, Object.keys(d).join(","));
      return Reflect.defineProperty(t, k, d);
    }
  };
  const p = new Proxy(target, handler);
  out.push(Object.isExtensible(p), Object.setPrototypeOf(p, proto) === p, Object.getPrototypeOf(target) === proto);
  Object.defineProperty(p, "x", { value: 1, enumerable: true, configurable: true });
  out.push(target.x, Object.keys(p), Object.hasOwn(p, "virtual"), Object.getOwnPropertyDescriptor(p, "virtual").value);
  delete handler.ownKeys;
  delete handler.getOwnPropertyDescriptor;
  Object.freeze(p);
  out.push(Object.isFrozen(target), Object.isFrozen(p), Object.isExtensible(p));
  const deny = new Proxy({}, {
    defineProperty() {return false;}, preventExtensions() {return false;}, setPrototypeOf() {return false;}
  });
  out.push(Reflect.defineProperty(deny, "x", {}), Reflect.preventExtensions(deny), Reflect.setPrototypeOf(deny, null));
  const fixed = Object.freeze({x: 2});
  for (const op of [
    () => Object.preventExtensions(deny), () => Object.setPrototypeOf(deny, null),
    () => Object.defineProperty(deny, "x", {}),
    () => Reflect.isExtensible(new Proxy(fixed, {isExtensible() {return true;}})),
    () => Reflect.preventExtensions(new Proxy({}, {preventExtensions() {return true;}})),
    () => Reflect.setPrototypeOf(new Proxy(fixed, {setPrototypeOf() {return true;}}), null),
    () => Object.hasOwn(new Proxy(fixed, {getOwnPropertyDescriptor() {}}), "x"),
    () => Reflect.defineProperty(new Proxy(fixed, {defineProperty() {return true;}}), "x", {value: 3})
  ]) {
    try { op(); out.push("missed"); } catch(e) { out.push(e.name); }
  }
  return out.join("|");
}
        "#,
        "true|true|true|true|x|value,enumerable,configurable|1|virtual,x|true|42|true|x|writable,configurable|true|true|false|false|false|false|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError",
    );
}

#[test]
fn proxy_assignment() {
    agree(
        r#"
function run() {
  const log = [];
  const t = { x: 1, set y(v) { log.push(this === p, v); } };
  const p = new Proxy(t, {
    getOwnPropertyDescriptor(o,k) { log.push("get",k); return Reflect.getOwnPropertyDescriptor(o,k); },
    defineProperty(o,k,d) { log.push("define",k,Object.keys(d)); return Reflect.defineProperty(o,k,d); }
  });
  p.x = 2;
  p.z = 3;
  p.y = 4;
  log.push(t.x,t.z);
  const no = new Proxy({}, {set() {return false;}});
  const blocked = new Proxy({}, {defineProperty() {return false;}});
  log.push(Reflect.set(no,"k",5),Reflect.set(blocked,"k",5));
  const fixed = new Proxy(Object.freeze({a:1}), {set(){return true;}});
  log.push(Reflect.set(fixed,"a",1));
  for (const op of [()=> no.k = 5, ()=> blocked.k = 5, ()=> Reflect.set(fixed,"a",2),
      ()=> Reflect.set(new Proxy({}, {set(){throw new TypeError("trap");}}),"a",2)]) {
    try { op(); log.push("miss"); } catch(e) { log.push(e.name); }
  }
  return log.join("|");
}
        "#,
        "get|x|define|x|value|get|z|define|z|value,writable,enumerable,configurable|true|4|2|3|false|false|true|TypeError|TypeError|TypeError|TypeError",
    );
}

#[test]
fn callable_proxies() {
    agree(
        r#"
function run() {
  const log = [];
  function Box(x) {
    if (!new.target) return this.base + x;
    this.x = x;
    this.c = new.target;
  }
  const h = {
    apply(t, self, args) {
      log.push(this === h, t === Box, self.base, args.length);
      return Reflect.apply(t, self, args);
    },
    construct(t, args, ctor) {
      log.push(this === h, t === Box, ctor === p);
      return Reflect.construct(t, args, ctor);
    }
  };
  const p = new Proxy(Box, h);
  const obj = {base:5, p};
  log.push(typeof p, p.name, p.length, obj.p(4), p.call(obj,6));
  const b = new p(9);
  log.push(b.x, b.c === p, b instanceof Box, b instanceof p);
  const direct = new Proxy(Box, {});
  const d = new direct(8);
  log.push(d.x, d.c === direct, Reflect.apply(direct,obj,[3]));
  const pair = Proxy.revocable(x=>x+1, {});
  log.push(pair.proxy(2));
  const bad = new Proxy(Box, {construct(){return 0;}});
  for (const op of [()=>new pair.proxy(), ()=>new bad(), ()=>{pair.revoke();pair.proxy(0);}, ()=>pair.proxy.name]) {
    try { op(); log.push("miss"); } catch(e) { log.push(e.name); }
  }
  return log.join("|");
}
        "#,
        "true|true|5|1|true|true|5|1|function|Box|1|9|11|true|true|true|9|true|true|true|8|true|8|3|TypeError|TypeError|TypeError|TypeError",
    );
}

#[test]
fn proxy_construct_prototype_reads() {
    agree(
        r#"
function run() {
  function C() {this.ctor = new.target;}
  const log = [];
  const h = {
    get(t,k,r) {log.push(k); return Reflect.get(t,k,r);},
    construct(t,args,ctor) {log.push(ctor === p); return {x:args[0]};}
  };
  const p = new Proxy(C,h);
  log.push(new p(1).x, Reflect.construct(p,[2]).x);
  delete h.construct;
  log.push(new p().ctor === p, Reflect.construct(p,[]).ctor === p);
  return log.join("|");
}
        "#,
        "true|true|1|2|prototype|prototype|true|true",
    );
}

/// Also where the steps of a run are taken anew, every 65,536 of them.
#[test]
fn a_getter_that_gives_a_method_runs_once_for_each_call() {
    let source = "let gets = 0, calls = 0;
        const o = { get m() { gets++; return () => { calls++; return 1; }; } };
        const call = (x: any) => x.m(1);
        for (let i = 0; i < 300000; i++) call(o);
        gets === 300000 && calls === 300000 ? 'once' : `${gets} and ${calls}`";
    let result = vela::Rt::new().run_source(std::path::Path::new("getter.ts"), source).unwrap();
    assert_eq!(result, vela::Value::from("once"));
}
