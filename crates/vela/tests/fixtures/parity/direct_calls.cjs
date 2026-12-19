const lines = [];
const show = (value) => {
  if (typeof value === "string") return JSON.stringify(value);
  if (Object.is(value, -0)) return "-0";
  if (typeof value === "symbol" || typeof value === "function") return String(typeof value);
  if (value instanceof Map || value instanceof Set) return value.constructor.name + show([...value]);
  if (Array.isArray(value)) return "[" + value.map(show).join() + "]";
  if (typeof value === "object" && value !== null) return "{" + Reflect.ownKeys(value).map((key) => String(key) + ":" + show(value[key])).join() + "}";
  return String(value);
};
const t = (name, f) => {
  let shown;
  try { shown = show(f()); } catch (error) { shown = "throws " + error.name; }
  lines.push(name + " => " + shown);
};
const wide = String.fromCharCode(0x787, 0x7a8, 0x782), high = String.fromCharCode(233);
const revoked = (target) => { const { proxy, revoke } = Proxy.revocable(target, {}); revoke(); return proxy; };
const log = [];
const proxy = (target) => new Proxy(target, {
  ownKeys(target) { log.push("ownKeys"); return Reflect.ownKeys(target); },
  getOwnPropertyDescriptor(target, key) { log.push("descriptor " + String(key)); return Reflect.getOwnPropertyDescriptor(target, key); },
  get(target, key) { log.push("get " + String(key)); return target[key]; },
  set(target, key, value) { log.push("set " + String(key)); target[key] = value; return true; },
});
const logged = () => log.splice(0).join();
class Base { constructor() { this.own = 1; } method() {} get got() { return 1; } static fixed = 1; }
class List extends Array {}

// Array.isArray
const isArray = Array.isArray;
for (const [name, value] of Object.entries({ array: [], list: new List(), proxy: proxy([]), twice: proxy(proxy([])), revoked: revoked([]), object: { length: 0 }, string: "a", proto: Array.prototype, typed: new Uint8Array(1), undefined: undefined, null: null })) {
  t("isArray " + name, () => [Array.isArray(value), isArray(value), isArray.call(null, value)]);
}
t("isArray ()", () => Array.isArray());

// hasOwnProperty, hasOwn
const symbol = Symbol("s"), has = Object.prototype.hasOwnProperty, { hasOwn } = Object;
const owners = {
  object: { a: 1, 1: 1, [symbol]: 1, undefined: 1, "1,2": 1, get g() { throw 1; } }, array: Object.assign([1, , 3], { a: 1 }), func: Object.assign(function f(a) {}, { a: 1 }),
  arrow: () => {}, Base, instance: new Base(), bare: Object.create(null, { a: { value: 1 } }), inherits: Object.create({ a: 1 }), typed: new Uint8Array(2),
  proxy: proxy({ a: 1 }), callable: proxy(function () {}), revoked: revoked({}), string: "abc", number: 5, map: new Map([["a", 1]]), undefined: undefined, null: null,
};
for (const [name, owner] of Object.entries(owners)) {
  for (const key of ["a", "1", 1, 1.5, -0, symbol, "length", "name", "prototype", "own", "method", "got", "fixed", "g", "constructor", "__proto__", undefined, null, true, [1, 2], { toString: () => "a" }, { toString() { throw new RangeError(); } }]) {
    t("own " + name + " " + (typeof key === "object" && key !== null ? "object" : String(key)), () => [has.call(owner, key), hasOwn(owner, key), Object.hasOwn(owner, key)]);
  }
  t("own log", logged);
}
t("own method", () => [owners.object.hasOwnProperty("a"), owners.object.hasOwnProperty("b"), owners.object.hasOwnProperty()]);
t("own bare", () => owners.bare.hasOwnProperty("a"));
t("own detached", () => has("a"));
t("own replaced", () => ({ hasOwnProperty: () => "mine" }).hasOwnProperty("a"));
t("own deleted", () => { const o = { a: 1, b: 2 }; delete o.a; return [o.hasOwnProperty("a"), o.hasOwnProperty("b")]; });

// Object.keys
for (const [name, owner] of Object.entries(owners)) { t("keys " + name, () => Object.keys(owner)); t("keys log", logged); }
t("keys order", () => Object.keys({ b: 1, 2: 1, a: 1, 1: 1, [symbol]: 1 }));
t("keys fresh", () => { const o = { a: 1 }; Object.keys(o).push("b"); return Object.keys(o); });

// Object.assign
const setter = { set a(value) { log.push("setter " + value); }, get a() { return 0; } };
const hidden = Object.defineProperty({ a: 1 }, "b", { value: 2, enumerable: false });
t("assign", () => Object.assign({}, { b: 1, 2: 2, a: 3, 1: 4, [symbol]: 5 }, null, undefined, { a: 6 }, hidden));
t("assign same", () => { const o = { a: 1 }; return [Object.assign(o) === o, Object.assign(o, { b: 2 }) === o, o]; });
t("assign to itself", () => { const o = { a: 1 }; return Object.assign(o, { a: 2, b: 3 }, o, { c: o.a }); });
t("assign getter", () => Object.assign({}, { get a() { log.push("getter"); return 1; } }));
t("assign getter throws", () => { const o = {}; try { Object.assign(o, { a: 1 }, { get b() { throw new Error(); }, c: 1 }); } catch {} return o; });
t("assign setter", () => Object.assign(setter, { a: 5 }) === setter);
t("assign inherited setter", () => Object.assign(Object.create(setter), { a: 6 }));
t("assign log", logged);
t("assign __proto__", () => { const o = Object.assign({}, JSON.parse('{"__proto__":{"z":1},"a":1}')); return [Object.keys(o), o.z]; });
t("assign read only", () => { const o = Object.defineProperty({}, "b", { value: 1, configurable: true }); try { Object.assign(o, { a: 1, b: 2, c: 3 }); } catch (error) { return [error.name, o]; } });
t("assign frozen", () => Object.assign(Object.freeze({ a: 1 }), { a: 2 }));
t("assign frozen, nothing", () => Object.assign(Object.freeze({ a: 1 }), {}));
t("assign not extensible", () => { const o = Object.preventExtensions({ a: 1 }); try { Object.assign(o, { a: 2, b: 3 }); } catch (error) { return [error.name, o]; } });
t("assign names of Object.prototype", () => { const o = Object.assign({}, { toString: 1, constructor: 2 }); return [Object.keys(o), o.toString, o.constructor]; });
t("assign from others", () => Object.assign({}, "ab", [7, , 8], 5, true, new Uint8Array([1, 2]), new Base(), () => {}, new Map([[1, 2]]), new String("xyz")));
t("assign to others", () => [Object.assign([1, 2], [3]), Object.assign(new Base(), { own: 2, x: 3 }), Object.assign(5, { a: 1 }).a, Object.assign(Object.create(null), { a: 1 }).a]);
t("assign from class", () => Object.assign({}, Base));
t("assign proxy", () => Object.assign(proxy({ a: 1 }), proxy({ b: 2 })));
t("assign log", logged);
t("assign nothing", () => Object.assign());
t("assign null", () => Object.assign(null, { a: 1 }));
t("assign many", () => Object.keys(Object.assign({}, Object.fromEntries(Array.from({ length: 60 }, (_, i) => ["k" + i, i])), { k3: 1, z: 1 })).length);
t("assign then change", () => { const from = { a: 1 }, to = Object.assign({}, from); to.a = 2; to.b = 3; return [from, to]; });

// Strings
const texts = ["", "abc", "ABC", "a" + high + "c", wide + "abc", "abc" + wide, "a longer string that is not stored in the value itself"];
for (const text of texts) {
  for (const part of ["", "a", "abc", "abcd", high + "c", wide, "itself", "a longer string that is not"]) {
    t("starts " + texts.indexOf(text) + " " + part.length, () => [text.startsWith(part), text.endsWith(part), text.startsWith(part, 1), text.endsWith(part, 2), text.startsWith(part, undefined), text.endsWith(part, undefined), text.endsWith(part, NaN), text.startsWith(part, -5)]);
  }
  for (const at of [0, 1, 2, 2.9, -0, -0.5, -1, 3, 1e9, NaN, Infinity, -Infinity, undefined, null, true, "1", "x", { valueOf: () => 1 }]) {
    t("at " + texts.indexOf(text) + " " + String(at), () => [text.charAt(at), text.charCodeAt(at)]);
  }
  t("no position", () => [text.charAt(), text.charCodeAt()]);
  t("case", () => [text.toLowerCase(), text.toUpperCase(), text.toLowerCase().toLowerCase() === text.toLowerCase()]);
}
t("case, special", () => [String.fromCharCode(0xdf).toUpperCase(), String.fromCharCode(0x130).toLowerCase().length, (high + "A").toUpperCase(), String.fromCharCode(255).toUpperCase().charCodeAt(0)]);
t("starts converts", () => ["1a".startsWith(1), "undefined".startsWith(), "null".endsWith(null), "x".startsWith({ toString: () => "x" })]);
t("starts RegExp", () => "a".startsWith(/a/));
t("ends RegExp", () => "a".endsWith(/a/));
for (const name of ["startsWith", "endsWith", "charAt", "charCodeAt", "toLowerCase", "toUpperCase"]) {
  const f = String.prototype[name];
  for (const target of ["abc", 12, true, null, undefined, ["a", "b"], { toString: () => "Xy" }, new String("abc")]) t(name + " on " + (target === null ? "null" : typeof target), () => f.call(target, "1"));
  t(name + " detached", () => (0, f)("a"));
}

// Map and Set
const key = {}, map = new Map([["a", 1], [NaN, 2], [0, 3], [key, 4], ["undefined", 5]]), set = new Set(["a", NaN, -0, key]);
for (const [name, value] of Object.entries({ a: "a", b: "b", nan: NaN, zero: 0, minus: -0, key, other: {}, undefined: undefined, joined: "a" + "" })) t("map " + name, () => [map.get(value), map.has(value), set.has(value)]);
t("map set", () => { const m = new Map(); return [m.set("a", 1) === m, m.set(-0, 2).set(undefined), m.size, Object.is([...m.keys()][1], 0)]; });
t("set add", () => { const s = new Set(); return [s.add("a") === s, s.add("a").add(-0).add(undefined), s.size]; });
t("map while iterating", () => { const m = new Map([[1, 1]]), seen = []; for (const [k] of m) { seen.push(k); if (k < 4) m.set(k + 1, 1); } return seen; });
class Counted extends Map { get(k) { return "my " + super.get(k); } }
t("map subclass", () => [new Counted([["a", 1]]).get("a"), new Counted([["a", 1]]).has("a")]);
for (const [name, f] of Object.entries({ get: Map.prototype.get, has: Map.prototype.has, set: Map.prototype.set, sethas: Set.prototype.has, add: Set.prototype.add })) {
  for (const target of [map, set, {}, Object.create(map), proxy(map), new WeakMap(), null, undefined, "a"]) t("map " + name + " on others", () => { f.call(target, "a"); return "fine"; });
  t("map detached " + name, () => (0, f)("a"));
}
map.delete("a"); t("map deleted", () => [map.get("a"), map.has("a")]); map.clear(); t("map cleared", () => map.has(NaN));

// Function.prototype.call
function strict(a, b) { "use strict"; return [this, a, b, arguments.length]; }
t("call", () => [strict.call(), strict.call(7), strict.call(7, 1), strict.call(7, 1, 2, 3)]);
t("call bound", () => strict.bind(1, 2).call(3, 4));
t("call arrow", () => [((a) => a).call(1, 2)]);
t("call method", () => Base.prototype.method.call(1));
t("call generator", () => [...(function* (a) { yield this.x; yield a; }).call({ x: 1 }, 2)]);
t("call nothing", () => Function.prototype.call.call({}));
t("call call", () => Function.prototype.call.call(strict, 1, 2, 3));
t("call proxy", () => new Proxy(strict, { apply: (f, self, args) => ["apply", self, args] }).call(1, 2));
t("call throws", () => (function () { throw new RangeError(); }).call());
t("call own call", () => Object.assign(() => "f", { call: () => "own" }).call());
t("call super", () => { function A(x) { this.x = x; } function B(x) { A.call(this, x); this.y = 1; } return new B(3); });
t("call deep", () => { const down = function (n) { return n === 0 ? this.end : down.call(this, n - 1); }; return down.call({ end: "end" }, 500); });
t("call too deep", () => { const down = function () { return down.call(this); }; return down.call(1); });
t("call stack", () => { "use strict"; function inner() { return new Error().stack.split("\n").slice(1, 3).map((line) => /inner|outer/.exec(line)?.[0]); } function outer() { return inner.call(1); } return outer.call(2); });
t("call async", () => (async function () { return this; }).call(1) instanceof Promise);
t("apply", () => strict.apply(1, [2, 3]));

// Replaced by the program, then put back.
for (const [object, name, call] of [[Array, "isArray", () => Array.isArray([])], [Object.prototype, "hasOwnProperty", () => ({ a: 1 }).hasOwnProperty("a")], [Object, "keys", () => Object.keys({ a: 1 })], [String.prototype, "startsWith", () => "abc".startsWith("a")], [String.prototype, "charCodeAt", () => "abc".charCodeAt(0)], [Map.prototype, "get", () => new Map([[1, 2]]).get(1)], [Function.prototype, "call", () => strict.call(1)]]) {
  const original = Object.getOwnPropertyDescriptor(object, name);
  t("before " + name, call);
  Object.defineProperty(object, name, { ...original, value: () => "replaced" });
  let now; try { now = call(); } finally { Object.defineProperty(object, name, original); }
  t("replaced " + name, () => now);
  t("after " + name, call);
}
module.exports = lines.join("\n");
