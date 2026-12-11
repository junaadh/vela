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
    fails("function f() {} new f();", "constructor");
    fails("const o = {}; new o();", "constructor");
    fails(
        "class A {} const a = new A(); a instanceof a;",
        "instanceof",
    );
    fails("class A { get x() { return 1; } }", "getters and setters");
    fails(
        "class A { m() { return super.m(); } }",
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
