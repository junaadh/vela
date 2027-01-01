//! Classes, methods and `this`: constructors, fields, inheritance and `super`, static
//! members, `instanceof`, object literal methods, and arrows that capture `this`.
//! Expected values come from Node (in strict mode). Every case runs with and without type
//! evidence, each with and without a garbage collection at every safe point.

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
fn classes_and_methods() {
    agree(
        "class Point { x: number; y: number; constructor(x: number, y: number) { this.x = x; this.y = y; } norm(): number { return this.x * this.x + this.y * this.y; } add(p: Point): Point { return new Point(this.x + p.x, this.y + p.y); } }\nfunction run() { const p = new Point(1, 2).add(new Point(3, 4)); return p.x + \",\" + p.y + \",\" + p.norm(); }",
        "4,6,52",
    );
}

#[test]
fn fields_and_defaults() {
    agree(
        "class C { a = 1; b; c = this.a + 1; constructor() { this.d = this.c * 10; } }\nfunction run() { const c = new C(); return c.a + \",\" + c.b + \",\" + c.c + \",\" + c.d; }",
        "1,undefined,2,20",
    );
}

#[test]
fn inheritance_and_super() {
    agree(
        "class Animal { name: string; constructor(name: string) { this.name = name; } speak() { return this.name + \" makes a sound\"; } kind() { return \"animal\"; } }\nclass Dog extends Animal { tricks = 0; constructor(name: string) { super(name + \"!\"); this.tricks++; } speak() { return super.speak() + \" (woof)\"; } }\nclass Puppy extends Dog {}\nfunction run() { const d = new Puppy(\"rex\"); return d.speak() + \",\" + d.kind() + \",\" + d.tricks + \",\" + (d instanceof Animal) + \",\" + (d instanceof Dog) + \",\" + (new Animal(\"x\") instanceof Dog); }",
        "rex! makes a sound (woof),animal,1,true,true,false",
    );
}

#[test]
fn statics_and_typeof() {
    agree(
        "class Counter { static count = 0; static next() { Counter.count++; return Counter.count; } }\nfunction run() { Counter.next(); Counter.next(); return Counter.count + \",\" + typeof Counter + \",\" + typeof Counter.next + \",\" + typeof new Counter(); }",
        "2,function,function,object",
    );
}

#[test]
fn class_expressions_and_constructor() {
    agree(
        "const K = class { v() { return 7; } };\nfunction run() { const k = new K(); return k.v() + \",\" + (k.constructor === K) + \",\" + (K.prototype.v === k.v); }",
        "7,true,true",
    );
}

#[test]
fn object_literal_methods() {
    agree(
        "function run() { const o = { n: 2, twice() { return this.n * 2; }, later() { const f = () => this.n + 1; return f(); } }; return o.twice() + \",\" + o.later(); }",
        "4,3",
    );
}

#[test]
fn this_in_plain_calls() {
    agree(
        "function who() { return typeof this; }\nfunction run() { const o = { who }; return who() + \",\" + o.who(); }",
        "undefined,object",
    );
}

#[test]
fn arrows_capture_this() {
    agree(
        "class Box { v = 5; get() { const inner = () => () => this.v; return inner()(); } }\nfunction run() { return \"\" + new Box().get(); }",
        "5",
    );
}

#[test]
fn inherited_reads_are_cached_and_shadowed() {
    agree(
        "class A { f() { return 1; } }\nfunction run() { const xs = [new A(), new A(), new A()]; let s = 0; for (let i = 0; i < 30; i++) { s += xs[i % 3].f(); } const o = new A(); o.f = () => 100; return s + \",\" + o.f() + \",\" + xs[0].f(); }",
        "30,100,1",
    );
}

#[test]
fn prototype_changes_are_seen() {
    agree(
        "class A { f() { return 1; } }\nfunction run() { const a = new A(); let s = a.f(); A.prototype.f = function () { return 2; }; s += a.f(); A.prototype.g = function () { return 3; }; return s + \",\" + a.g() + \",\" + (\"g\" in a); }",
        "3,3,true",
    );
}

#[test]
fn methods_recursion_and_this_after_calls() {
    agree(
        "class T { n: number; constructor(n: number) { this.n = n; } sum(): number { if (this.n === 0) return 0; const before = this.n; const rest = new T(this.n - 1).sum(); return before + rest + this.n - before; } }\nfunction run() { return \"\" + new T(10).sum(); }",
        "55",
    );
}

#[test]
fn constructor_returning_object() {
    agree(
        "class R { constructor() { return { y: 9 }; } }\nfunction run() { return new R().y + \"\"; }",
        "9",
    );
}

#[test]
fn errors() {
    fails("const f = () => 1; new f();", "constructor");
    fails("const o = {}; new o();", "constructor");
    fails(
        "class A {} const a = new A(); a instanceof a;",
        "instanceof",
    );
    fails(
        "class A { m() { return function () { return super.m(); }; } }",
        "super outside a method",
    );
    fails(
        "class A {} class B extends A { constructor() { super(); function f() { super(); } } }",
        "super outside a derived class",
    );
}

#[test]
fn field_inits_kept_when_observable() {
    agree(
        "class A { x: number; y: number; constructor(v: number) { this.x = this.y; this.y = v; } }\nclass B { x: number; y: number; constructor(v: number) { this.y = v; this.x = v + 1; } }\nfunction run() { const a = new A(1); const b = new B(2); return a.x + \",\" + a.y + \",\" + b.x + \",\" + b.y + \",\" + (\"x\" in a); }",
        "undefined,1,3,2,true",
    );
}

#[test]
fn instances_outgrow_the_hint() {
    agree(
        "class P { a: number; constructor(a: number) { this.a = a; } }\nfunction run() { let s = 0; for (let i = 0; i < 20; i++) { const p = new P(i); if (i % 3 === 0) { p.b = i; p.c = i; p.d = i; p.e = i; p.f = i; } s += p.a + (p.f === undefined ? 0 : p.f); } return \"\" + s; }",
        "253",
    );
}

#[test]
fn cached_method_targets_change() {
    agree(
        "class A { m() { return 1; } }\nclass B { m() { return 2; } }\nfunction run() { const xs = [new A(), new B(), { m: () => 3 }, { m: function () { return this.k; }, k: 4 }]; let s = \"\"; for (let r = 0; r < 3; r++) { for (const x of xs) { s += x.m(); } } return s; }",
        "123412341234",
    );
}

/// Functions are objects: properties, `length`, `name` and `prototype`; `new` on plain
/// functions; a fresh function per evaluation; `call`, `apply`, `bind`; static members
/// inherited by subclasses; `instanceof` with functions and arrays.
#[test]
fn functions_are_objects() {
    agree(
        "function Point(x, y) { this.x = x; this.y = y; } Point.prototype.norm = function () { return Math.sqrt(this.x * this.x + this.y * this.y); }; Point.origin = function () { return new Point(0, 0); }; class Base { static make() { return new this(); } static kind = \"base\"; who() { return \"base\"; } } class Derived extends Base { who() { return \"derived\"; } } function add(a, b, c = 1) { return a + b + c; } function run() { const out = []; const p = new Point(3, 4); out.push(p.norm(), p instanceof Point, Point.origin().x, Object.keys(p).join(), p.constructor === Point); out.push(add.length, add.name, (() => 1).name, Point.name, Derived.name, Base.length, typeof Point.prototype, Object.getOwnPropertyNames(add).join()); out.push(Derived.make().who(), Derived.kind, Object.getPrototypeOf === undefined); const make = () => () => 1; out.push(make() === make(), add === add); const counter = function count() { count.calls = (count.calls || 0) + 1; return count.calls; }; counter(); counter(); out.push(counter.calls); out.push(add.call(null, 1, 2), add.apply(null, [1, 2, 3]), add.bind(null, 10)(1), add.bind(null, 1).name, add.bind(null, 1).length); const obj = { v: 7, get() { return this.v; } }; const unbound = obj.get; out.push(unbound.call({ v: 9 }), obj.get.bind({ v: 11 })()); out.push(add instanceof Function, Derived instanceof Function, [] instanceof Array, p instanceof Object === undefined); try { new (() => 1)(); } catch (e) { out.push(e.name); } try { ({}) instanceof 5; } catch (e) { out.push(e.name); } return out.join(\" | \"); }",
        "5 | true | 0 | x,y | true | 2 | add |  | Point | Derived | 0 | object | length,name,prototype | derived | base | false | false | true | 2 | 4 | 6 | 12 | bound add | 1 | 9 | 11 | true | true | true | false | TypeError | TypeError",
    );
}

/// `Object.getPrototypeOf`, `setPrototypeOf` and `create`.
#[test]
fn prototypes() {
    agree(
        "function run() { const out = []; class A { hi() { return \"A\"; } } class B extends A {} const b = new B(); out.push(Object.getPrototypeOf(b) === B.prototype, Object.getPrototypeOf(B) === A, Object.getPrototypeOf(B.prototype) === A.prototype, Object.getPrototypeOf([]) === Array.prototype); const proto = { greet() { return \"hi \" + this.n; } }; const o = Object.create(proto); o.n = \"o\"; out.push(o.greet(), Object.getPrototypeOf(o) === proto, Object.keys(o).join()); const bare = Object.create(null); out.push(Object.getPrototypeOf(bare)); const swapped = Object.setPrototypeOf({ n: \"s\" }, proto); out.push(swapped.greet()); try { Object.setPrototypeOf(proto, o); } catch (e) { out.push(e.name); } const withProps = Object.create(proto, { n: { value: \"w\", enumerable: true } }); out.push(withProps.greet(), Object.keys(withProps).join()); function F() {} out.push(Object.getPrototypeOf(new F()) === F.prototype, Object.getPrototypeOf(F) === Object.getPrototypeOf(A)); return out.join(\" | \"); }",
        "true | true | true | true | hi o | true | n |  | hi s | TypeError | hi w | n | true | true",
    );
}

#[test]
fn static_fields_are_defined_not_set() {
    // Over the class's own read-only `name` and `length`, and past an inherited setter.
    agree(
        "const log = []; class A { static name = null; static length = 5; static set s(v) { log.push(v); } } class B extends A { static name = \"b\"; static s = 1; static [\"na\" + \"me2\"] = 2; } function run() { const d = Object.getOwnPropertyDescriptor(A, \"name\"); return [A.name, A.length, B.name, B.s, B.name2, log.length, d.writable, d.enumerable, d.configurable].map(String).join(); }",
        "null,5,b,1,2,0,true,true,true",
    );
    fails("class C { static prototype = 1; }", "Cannot redefine property: prototype");
}

#[test]
fn field_initializers_do_not_see_the_constructor() {
    agree(
        "const a = 1; class A { x = a; f = () => a; constructor(a) { var b = a; this.p = b; } } class B extends A { y = a; constructor(a) { super(a); this.q = a; } } function run() { const n = new B(5); return [n.x, n.f(), n.p, n.y, n.q].join(); }",
        "1,1,5,1,5",
    );
}

#[test]
fn closures_capture_through_classes() {
    agree(
        "function make(base, k) { const u = 7, late = () => v; let v = 3; return class Own extends base { #p = u; static s = k; static { this.t = late(); } [k]() { return [this.#p, k, Own === this.constructor, super.who()].join(); } get g() { return () => this.#p + v; } }; } class Base { who() { return 'base'; } } function run() { const C = make(Base, 'key'); const c = new C(); return [c.key(), c.g(), C.s, C.t].join(); }",
        "7,key,true,base,10,key,3",
    );
}

#[test]
fn a_shadowed_name_is_not_the_outer_one() {
    agree(
        "function run() { let x = 1; const f = () => { let x = 2; return () => x; }; const g = (a = x) => { var x = 5; return a + x; }; const h = function x() { return typeof x; }; { let x = 9; } const loops = []; for (let x = 0; x < 2; x++) loops.push(() => x); for (const x of [7]) loops.push(() => x); return [f()(), g(), h(), x, ...loops.map((l) => l())].join(); }",
        "2,6,function,1,0,1,7",
    );
}

#[test]
fn finally_and_switch_see_their_own_scope() {
    agree(
        "const a = 1, z = 3, log = []; function f(q) { try { let a = 9; if (q) return a; } finally { log.push(a); } } function g() { for (const a of [5]) { try { const a = 6; continue; } finally { log.push(a); } } } function s() { switch (z) { case 3: let z = 4; return z; } } function run() { log.length = 0; f(1); f(0); g(); return [...log, s()].join(); }",
        "1,1,5,4",
    );
}

/// A direct `eval` anywhere binds `new.target` in the module: a derived constructor
/// must not take that one for its own, and passes its own on when anything may run
/// before `super()`.
#[test]
fn super_passes_on_its_own_new_target() {
    agree(
        "eval(\"0\"); class P { constructor(x) { this.x = x; this.t = new.target.name; } } class Q extends P { constructor(x) { super(x); } } const o = { get g() { return new P(0).x + 5; }, valueOf() { new P(0); return 1; } }; class G extends P { constructor() { super(o.g); } } class V extends P { constructor() { const v = +o; super(v); } } class D extends P { constructor(a = new P(2)) { super(a.x); } } class E extends P { constructor() { eval(\"super(o.g)\"); } } function outer() { const t = new.target; class R extends P { constructor() { super(2); } } return new R(); } function keys() { class A { [new.target ? \"new\" : \"call\"]() {} } return [Object.getOwnPropertyNames(A.prototype)[1]]; } function ext() { class A extends (new.target ? Q : P) {} return [Object.getPrototypeOf(A).name]; } function run() { const all = [new Q(1), new G(), new V(), new D(), new E(), outer()].map((p) => p.t + p.x); return [...all, keys()[0], new keys()[0], ext()[0], new ext()[0]].join(); }",
        "Q1,G5,V1,D2,E5,R2,call,new,P,Q",
    );
}
