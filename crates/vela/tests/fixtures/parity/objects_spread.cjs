// Object spread and rest, Object.keys/entries/assign, spread calls, delete and add again.
const out = [];
const show = (v) => typeof v === "symbol" ? v.toString() : v === undefined ? "<u>" : JSON.stringify(v, (k, x) => (x === undefined ? "<u>" : x));
const log = (...a) => out.push(a.map(show).join(" "));
const caught = (f) => { try { return f(); } catch (e) { return e.constructor.name + ": " + e.message; } };
const dump = (o) => Reflect.ownKeys(o).map((k) => { const d = Object.getOwnPropertyDescriptor(o, k); return [String(k), "value" in d ? d.value : "acc", d.writable, d.enumerable, d.configurable]; });

const sym = Symbol("s");
const hidden = Object.defineProperty({ a: 1 }, "h", { value: 2, enumerable: false });
const readonly = Object.defineProperty({}, "r", { value: 3, enumerable: true });
class P { constructor() { this.a = 1; this.b = 2; } m() {} }
const sources = [{}, { a: 1, b: 2, c: 3 }, { b: 9, z: 8 }, { 2: "x", a: 1, 1: "y" }, { [sym]: 1, q: 2 }, hidden, readonly, new P(), Object.freeze({ f: 1 }), Object.create(null), [1, , 3], "ab", 5, null, undefined, { __proto__: { inherited: 1 }, own: 2 }];
for (const s of sources) {
  log(dump({ ...s }), dump({ x: 0, ...s }), dump({ ...s, a: "after" }), dump({ a: "before", c: 0, ...s }));
  log(dump(Object.assign({}, s)), dump(Object.assign({ a: 0, keep: 1 }, s)));
  if (s !== null && s !== undefined) { const { a, b: _b, ...rest } = s; log(a, dump(rest), Object.keys(s), Object.entries(s), Object.values(s)); }
}
log(dump({ ...{ a: 1 }, ...{ b: 2, a: 3 }, ...{ c: 4 } }), dump({ ["__proto__"]: 1, ...{ ["__proto__"]: 2 } }));
let order = [];
const getters = { a: 1, get g() { order.push("g"); return 2; }, b: 3 };
log(dump({ z: 0, ...getters }), dump({ ...getters }), order.length);
log(dump({ set a(v) { throw new Error("setter ran"); }, ...{ a: 5 } }), dump({ get a() { return 1; }, ...{ a: 6 } }));
log(caught(() => ({ a: 1, ...{ get x() { throw new RangeError("boom"); } } })));
const proxy = new Proxy({ p: 1, q: 2 }, { ownKeys(t) { order.push("ownKeys"); return Reflect.ownKeys(t); }, get(t, k) { order.push("get " + String(k)); return t[k]; } });
order = [];
log(dump({ k: 0, ...proxy }), order);
const many = {}; for (let i = 0; i < 200; i++) many["k" + i] = i;
log(Object.keys({ ...many }).length, Object.keys({ first: 1, ...many }).length);

const f = function (...a) { return [a, a.length, this === undefined]; };
const o = { f(...a) { return [a, this === o]; } };
const list = [1, 2, 3];
log(f(...list), o.f(...list), f(0, ...list), f(...list, 4), f(...[]), f(...[1, , 3]), f(..."hi"), f(...new Set([7])));
const iterNext = Object.getPrototypeOf([][Symbol.iterator]());
const realNext = iterNext.next;
let steps = 0;
iterNext.next = function () { steps++; return realNext.call(this); };
const patched = f(...list);
iterNext.next = realNext;
log(patched, steps);
log(caught(() => f(...5)).split(":")[0], caught(() => null.f(...list)), caught(() => o.nope(...list)));

const d = { a: 1, b: 2, c: 3 };
for (let i = 0; i < 3; i++) { log(delete d.c, Object.keys(d), d.c); d.c = i; log(dump(d)); }
for (let i = 0; i < 4; i++) { const k = Object.keys(d)[0]; log(delete d[k], Object.keys(d)); d[k] = i; log(dump(d)); }
log(delete d.b, dump(d), delete d.b, delete d.nothing, dump({ ...d }));
while (Object.keys(d).length) delete d[Object.keys(d).pop()];
log(dump(d)); d.again = 1; log(dump(d));
const big = {}; for (let i = 0; i < 20; i++) big["p" + i] = i;
for (let i = 19; i > 3; i--) delete big["p" + i];
log(dump(big), big.p2, big.p10); big.p10 = "back"; log(Object.keys(big), big.p10);
for (let i = 0; i < 3; i++) delete big["p" + i];
delete big.p10; big.tail = 1; delete big.tail; log(dump(big), "p3" in big, "p0" in big);
const twin = { x: 1, y: 2 }; const other = { x: 3 }; delete twin.y; log(Object.keys(twin), Object.keys(other), twin.y, twin.x);
const nc = Object.defineProperty({ a: 1 }, "z", { value: 1, configurable: false, enumerable: true });
log(caught(() => delete nc.z), caught(() => delete Object.freeze({ a: 1 }).a), caught(() => delete Object.seal({ a: 1 }).a), delete Object.preventExtensions({ a: 1 }).a);
log(caught(() => { const u = undefined; return delete u.a; }), caught(() => { const n = null; return delete n.a; }), caught(() => delete "abc".length), delete (5).x, caught(() => delete [].length));
log(new Function("o", "return [delete o.z, delete o.a, Object.keys(o)]")(nc));
log(delete new Proxy({ a: 1 }, {}).a, caught(() => delete new Proxy({ a: 1 }, { deleteProperty: () => false }).a));
const ta = new Uint8Array(2); ta.extra = 1;
log(delete ta.extra, caught(() => delete ta["0"]), delete ta["5"]);
const ac = { get g() { return 1; }, h: 2 }; log(delete ac.g, dump(ac));
const proto = { inherited: "yes" }; const child = Object.create(proto); child.inherited = "own"; log(child.inherited); delete child.inherited; log(child.inherited);
(function (p, q) { log(delete arguments[1], Object.keys(arguments), q, arguments.length); q = 5; log(arguments[1]); })(1, 2);
module.exports = out.join("\n");
