"use strict";
// Listing and copying objects: keys kept per structure, whole copies, and writes through
// computed keys. copied_objects.txt is what Node gives.
const log = [], sym = Symbol("s");
const show = (v) => { try { return JSON.stringify(Object.getOwnPropertyDescriptors(v)) + Object.getOwnPropertySymbols(v).length + (Object.getPrototypeOf(v) === Object.prototype) + Object.isExtensible(v); } catch (e) { return e.name; } };
const tried = (name, f) => { let r; try { r = f(); } catch (e) { r = e.name; } log.push(name + ": " + r); };
class Point { constructor() { this.x = 1; this.y = 2; } get sum() { return 3; } }
const wide = {}; for (let i = 0; i < 200; i++) wide["k" + i] = i;
const sources = {
  empty: () => ({}), plain: () => ({ a: 1, b: "two", c: null }), indexes: () => ({ b: 1, 2: "x", a: 2, 1: "y" }), symbol: () => ({ a: 1, [sym]: 2, b: 3 }),
  getter: () => ({ a: 1, get b() { return this.a + 1; }, c: 3 }), hidden: () => Object.defineProperty({ a: 1, c: 2 }, "b", { value: 9 }), frozen: () => Object.freeze({ a: 1, b: 2 }),
  sealed: () => Object.seal({ a: 1 }), readonly: () => Object.defineProperty({ a: 1 }, "r", { value: 2, enumerable: true }), instance: () => new Point(), bare: () => Object.assign(Object.create(null), { a: 1 }),
  inherited: () => Object.create({ up: 1 }, { own: { value: 2, enumerable: true, writable: true, configurable: true } }), array: () => [1, , 3], named: () => Object.assign([1], { n: 2 }), text: () => "ab", wide: () => wide,
  deleted: () => { const o = { a: 1, b: 2, c: 3 }; delete o.a; return o; }, first: () => { const o = {}; for (let i = 0; i < 12; i++) o["p" + i] = i; delete o.p0; return o; }, proto: () => JSON.parse('{"a":1,"__proto__":{"z":1},"b":2}'),
  proxy: () => new Proxy({ a: 1, b: 2 }, { ownKeys: (t) => Reflect.ownKeys(t).reverse() }), typed: () => new Uint8Array([5, 6]), date: () => Object.assign(new Date(0), { d: 1 }), fn: () => Object.assign(() => 1, { f: 1 }), none: () => null, undef: () => undefined, number: () => 5,
};
const targets = { fresh: () => ({}), full: () => ({ b: 0, z: 1 }), bare: () => Object.create(null), instance: () => new Point(), frozen: () => Object.freeze({}), sealed: () => Object.seal({ a: 0 }), setter: () => ({ set a(v) { log.push("set " + v); } }), readonly: () => Object.defineProperty({}, "b", { value: 1 }), array: () => [7], overProto: () => Object.create({ set b(v) { log.push("up " + v); } }) };
for (const [s, source] of Object.entries(sources)) {
  for (const again of [1, 2]) {
    tried(s + " keys", () => Object.keys(source()).join());
    tried(s + " spread", () => show({ ...source() })); tried(s + " after", () => show({ q: 1, ...source(), a: 7 })); tried(s + " twice", () => show({ ...source(), ...source() }));
    tried(s + " rest", () => { const { a, ...rest } = source(); return show(rest); }); tried(s + " in", () => { const k = []; for (const n in source()) k.push(n); return k.join(); });
  }
  for (const [t, target] of Object.entries(targets)) if (s !== "proto" || t !== "array") tried(s + " to " + t, () => show(Object.assign(target(), source())));
  tried(s + " many", () => show(Object.assign({}, source(), null, { a: "last", n: 1 }, source())));
}
// What keys gives is the caller's own.
const one = { a: 1, b: 2 }, keys = Object.keys(one); keys.push("c"); keys[0] = "z"; log.push(Object.keys(one).join(), Object.keys({ a: 3, b: 4 }).join());
const copy = { ...one }; copy.a = 9; copy.c = 1; log.push(JSON.stringify([one, copy])); const self = { a: 1 }; Object.assign(self, self, { b: 2 }, self); log.push(JSON.stringify(self));
// A setter that appears on the prototype takes later writes, whole copies among them.
const put = (o, k, v) => { o[k] = v; return o; };
for (let i = 0; i < 3; i++) put(put({}, "late", i), "more", i);
const late6 = { late: 6, x: 1 }, late7 = { late: 7 };
Object.defineProperty(Object.prototype, "late", { configurable: true, set(v) { log.push("late " + v); } });
log.push(show(put({}, "late", 5)), show(Object.assign({}, late6)), show({ ...late7 })); delete Object.prototype.late;
log.push(show(put({}, "late", 8)), show(Object.assign({}, { late: 9, x: 1 })));
// Computed keys on objects that answer for them.
const bytes = new Uint8Array(4), under = Object.create(Uint8Array.prototype); for (let i = 0; i < 3; i++) tried("typed " + i, () => { const k = ["1", "x", "-0", "9"]; for (const n of k) { try { put(under, n, 3); } catch (e) { log.push(n + e.name); } put(bytes, n, 4); } return Object.keys(bytes).join() + [...bytes] + bytes.x + bytes["1"]; });
for (const [t, target] of Object.entries(targets)) tried("put " + t, () => { const o = target(); for (const k of ["a", "b", "a", "length", "0", "c"]) { try { put(o, k, k + 1); } catch (e) { log.push(t + " " + k + " " + e.name); } } return show(o); });
const chain = Object.create({ v: 1 }); const read = (o, k) => o[k]; log.push(read(chain, "v"), read(chain, "v")); Object.getPrototypeOf(chain).v = 2; log.push(read(chain, "v")); chain.v = 3; log.push(read(chain, "v")); delete chain.v; log.push(read(chain, "v")); delete Object.getPrototypeOf(chain).v; log.push(read(chain, "v"));
// Number keys are not strings the key cache may know.
const numbered = { first: "wrong", 0: "zero", 7: "seven" }; for (const n of [0, 7, -0, 1.5, 0]) log.push(read(numbered, n)); put(numbered, 0, "set"); put(numbered, 2, "two"); log.push(show(numbered), read({ first: 1 }, 0));
const many = {}; for (let i = 0; i < 3000; i++) put(many, "key" + i, i); let sum = 0; for (const k in many) sum += read(many, k); log.push(sum, Object.keys(many).length, Object.keys({ ...many }).length);
for (const text of ["css-a", "ccc css- css-b", "-".repeat(40) + "css-c" + "c".repeat(40) + "css-d", "cs", "", "s-css-"]) { const r = /css-([a-z]+)/g, found = []; let m; while ((m = r.exec(text)) !== null) found.push(m.index + m[1]); log.push(found.join(), text.replace(/ab|css-/g, "<$&>"), text.search(/css-/), text.split(/css-/).length); }
module.exports = log.join("\n");
