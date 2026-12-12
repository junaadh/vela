//! Symbols and the iterator protocol: `Symbol()`, symbol-keyed properties, and
//! `for...of`, spread and array patterns over iterables. Expected values come from Node.
//! Every case runs with and without type evidence, each with and without a garbage
//! collection at every safe point.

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

#[test]
fn symbols() {
    agree(
        r#"function run() {
  const out = [];
  const a = Symbol("tag"), b = Symbol("tag"), c = Symbol();
  out.push(typeof a, a === b, a === a, a.toString(), String(c), a.description, c.description, a == a, a != b);
  const o = { [a]: 1, plain: 2 }; o[b] = 3;
  out.push(o[a], o[b], Object.keys(o).join(), JSON_like(Object.getOwnPropertySymbols(o)), a in o, Object.getOwnPropertyNames(o).join());
  const k = []; for (const key in o) { k.push(key); } out.push(k.join());
  const copy = { ...o }; out.push(copy[a], Object.getOwnPropertySymbols(copy).length);
  out.push(Symbol.for("app") === Symbol.for("app"), Symbol.keyFor(Symbol.for("app")), Symbol.keyFor(a), typeof Symbol.iterator, Symbol.iterator.toString());
  for (const bad of [() => a + "", () => `${a}`, () => a * 2, () => new Symbol()]) { try { bad(); out.push("no"); } catch (e) { out.push(e.name); } }
  out.push(Object.prototype.toString.call(a), delete o[a], a in o, !!a);
  return out.join(" | ");
}
function JSON_like(list) { return list.map((s) => s.toString()).join(","); }"#,
        "symbol | false | true | Symbol(tag) | Symbol() | tag |  | true | true | 1 | 3 | plain | Symbol(tag),Symbol(tag) | true | plain | plain | 1 | 2 | true | app |  | symbol | Symbol(Symbol.iterator) | TypeError | TypeError | TypeError | TypeError | [object Symbol] | true | false | true",
    );
}

#[test]
fn iterator_protocol() {
    agree(
        r#"function run() {
  const out = [];
  class Range { constructor(n) { this.n = n; } [Symbol.iterator]() { let i = 0; const n = this.n; return { next: () => i < n ? { value: i++, done: false } : { value: undefined, done: true } }; } }
  const r = new Range(4);
  const seen = []; for (const x of r) { seen.push(x); } out.push(seen.join());
  out.push([...r].join(), Math.max(...r));
  const [a, , c, ...rest] = new Range(6); out.push(a, c, rest.join());
  out.push([..."héllo"].length, [..."a😀b"].length, Array.from("a😀").length, Array.from(new Range(3)).join());
  const it = [10, 20, 30][Symbol.iterator](); out.push(it.next().value, [...it].join(), it.next().done);
  out.push([...[1, 2].entries()].join("|"), [...[1, 2].keys()].join(), Array.prototype[Symbol.iterator] === Array.prototype.values);
  outer: for (const x of new Range(3)) { for (const y of new Range(3)) { if (y === 1) continue outer; if (x === 2) break outer; out.push("" + x + y); } }
  for (const ch of "a😀") { out.push(ch.length); }
  let k; for (k of new Range(2)) {} out.push(k);
  for (const bad of [() => { for (const x of 5) {} }, () => [...{}], () => { const [q] = null; }]) { try { bad(); out.push("no"); } catch (e) { out.push(e.name); } }
  function f(...args) { return args.length; } out.push(f(...new Range(5)), f(..."abc"));
  const fns = []; for (const v of new Range(3)) { fns.push(() => v); } out.push(fns.map((g) => g()).join());
  const gen = { [Symbol.iterator]() { return this; }, i: 0, next() { return this.i < 2 ? { value: this.i++, done: false } : { done: true }; } };
  out.push([...gen].join());
  return out.join(" | ");
}"#,
        "0,1,2,3 | 0,1,2,3 | 3 | 0 | 2 | 3,4,5 | 5 | 3 | 2 | 0,1,2 | 10 | 20,30 | true | 0,1|1,2 | 0,1 | true | 00 | 10 | 1 | 2 | 1 | TypeError | TypeError | TypeError | 5 | 3 | 0,1,2 | 0,1",
    );
}

#[test]
fn iteration_is_lazy() {
    // Each element is visited as the iterator yields it, and `break` stops asking.
    agree(
        r#"function run() {
  const log = [];
  const source = { i: 0, [Symbol.iterator]() { return this; }, next() { log.push("next" + this.i); return this.i < 5 ? { value: this.i++, done: false } : { value: undefined, done: true }; } };
  for (const x of source) { log.push("body" + x); if (x === 1) break; }
  return log.join();
}"#,
        "next0,body0,next1,body1",
    );
}

#[test]
fn maps_and_sets() {
    agree(
        r#"function run() {
  const out = [];
  const m = new Map([[1, "a"], ["1", "b"]]);
  m.set(NaN, "nan").set(-0, "zero").set(m, "self");
  out.push(m.size, m.get(1), m.get("1"), m.get(NaN), m.get(0), m.has(-0), m.get(m), m.get({}), [...m.keys()].map(String).join());
  out.push(m.delete("1"), m.delete("1"), m.size, Object.is([...m.keys()][2], 0));
  const order = new Map(); order.set("b", 1).set("a", 2).set("b", 3); out.push([...order].join("|"));
  const live = new Map([[1, 1], [2, 2], [3, 3]]); const seen = [];
  for (const [k] of live) { seen.push(k); if (k === 1) { live.delete(2); live.set(4, 4); } }
  out.push(seen.join());
  const it = live.entries(); live.clear(); live.set(9, 9); out.push(String(it.next().value), it.next().done);
  let fe = []; new Map([["x", 1]]).forEach(function (v, k, map) { fe.push(k + v + (map instanceof Map) + (this === undefined)); }); out.push(fe.join());
  out.push(Object.prototype.toString.call(m), Object.prototype.toString.call(m.entries()), String(new Set().values()), typeof m, Object.keys(m).length, Object.getOwnPropertySymbols(m).length, JSON_keys(m));
  const g = Map.groupBy([1, 2, 3, 4], (x) => x % 2 ? "odd" : "even"); out.push(g.get("odd").join(), g.get("even").join());
  const s = new Set([1, 2, 2, "2", NaN, NaN]); out.push(s.size, s.has(NaN), [...s].join(), s.add(3) === s, s.delete(1), [...s.entries()][0].join());
  out.push([...new Set("hello")].join(""), new Set([1, 2, 3]).union(new Set([3, 4])).size, [...new Set([1, 2, 3]).intersection(new Set([2, 3, 4]))].join(), [...new Set([1, 2, 3]).difference(new Set([2]))].join(), [...new Set([1, 2]).symmetricDifference(new Set([2, 3]))].join());
  out.push(new Set([1]).isSubsetOf(new Set([1, 2])), new Set([1, 2]).isSupersetOf(new Set([2])), new Set([1]).isDisjointFrom(new Set([2])), new Set([1, 2]).isSubsetOf(new Map([[1, 1]])));
  out.push(Set.prototype.keys === Set.prototype.values, Set.prototype[Symbol.iterator] === Set.prototype.values, Map.prototype[Symbol.iterator] === Map.prototype.entries);
  for (const bad of [() => Map.prototype.get.call({}, 1), () => new Map([1]), () => new WeakMap().set(1, 1), () => new WeakSet().add("x"), () => Map(), () => new Set(5)]) { try { bad(); out.push("no"); } catch (e) { out.push(e.name); } }
  const k = {}; const wm = new WeakMap([[k, 1]]); out.push(wm.get(k), wm.has({}), wm.delete(k), wm.has(k), String(wm));
  class Counter extends Map { inc(key) { this.set(key, (this.get(key) ?? 0) + 1); return this; } }
  const c = new Counter(); c.inc("a").inc("a"); out.push(c.get("a"), c instanceof Map, c.size);
  const big = new Map(); for (let i = 0; i < 100; i++) { big.set("k" + i, i); } for (let i = 0; i < 90; i++) { big.delete("k" + i); } for (let i = 100; i < 110; i++) { big.set("k" + i, i); }
  out.push(big.size, big.get("k95"), big.get("k105"), [...big.values()].slice(0, 3).join());
  return out.join(" | ");
}
function JSON_keys(o) { return Object.getOwnPropertyNames(o).length; }"#,
        "5 | a | b | nan | zero | true | self |  | 1,1,NaN,0,[object Map] | true | false | 4 | true | b,3|a,2 | 1,3,4 | 9,9 | true | x1truetrue | [object Map] | [object Map Iterator] | [object Set Iterator] | object | 0 | 0 | 0 | 1,3 | 2,4 | 4 | true | 1,2,2,NaN | true | true | 2,2 | helo | 4 | 2,3 | 1,3 | 1,3 | true | true | true | false | true | true | true | TypeError | TypeError | TypeError | TypeError | TypeError | TypeError | 1 | false | true | false | [object WeakMap] | 2 | true | 1 | 20 | 95 | 105 | 90,91,92",
    );
}
