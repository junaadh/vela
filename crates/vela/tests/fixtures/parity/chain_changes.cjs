"use strict";
const out = [];
const show = (name, value) => out.push(name + " => " + String(value));
const attempt = (f) => { try { return f(); } catch (error) { return error.constructor.name; } };
// Warms one site up, changes something, and reads through the same site again.
function around(name, read, ...changes) {
  const seen = [];
  for (let i = 0; i < 5; i++) seen.push(attempt(read));
  for (const change of changes) {
    const result = attempt(change);
    if (typeof result === "string" && result.endsWith("Error")) seen.push(result);
    for (let i = 0; i < 3; i++) seen.push(attempt(read));
  }
  show(name, seen.join());
}
const chain = (...objects) => objects.reduceRight((proto, object) => Object.setPrototypeOf(object, proto), null);

{ const top = {}, mid = {}, low = {}, o = chain({}, low, mid, top);
  around("absent, then added at each level", () => o.x, () => { top.x = 1; }, () => { mid.x = 2; }, () => { low.x = 3; }, () => { o.x = 4; },
    () => { delete o.x; }, () => { delete low.x; }, () => { delete mid.x; }, () => { delete top.x; }); }
{ const top = { x: 1 }, mid = {}, o = chain({}, {}, {}, mid, top);
  around("deep value written", () => o.x, () => { top.x = 2; }, () => { top.x = undefined; });
  around("deep value becomes a getter", () => o.x, () => { Object.defineProperty(top, "x", { get() { return this === o; }, configurable: true }); },
    () => { Object.defineProperty(top, "x", { get: undefined }); }, () => { Object.defineProperty(top, "x", { value: 7 }); });
  around("a prototype replaced", () => o.x, () => { Object.setPrototypeOf(mid, { x: 8 }); }, () => { Object.setPrototypeOf(mid, null); }); }
{ const top = { get x() { return this.n; } }, mid = {}, o = chain({ n: 1 }, {}, mid, top);
  around("getter up the chain", () => o.x, () => { o.n = 2; }, () => { mid.x = 3; }, () => { delete mid.x; },
    () => { Object.defineProperty(top, "x", { get() { throw new RangeError("x"); } }); }); }
{ const o = { get x() { return 1; } };
  around("own getter", () => o.x, () => { Object.defineProperty(o, "x", { get: () => 2 }); }, () => { delete o.x; }, () => { o.x = 3; }); }
{ const o = { set x(v) {} }; around("setter only", () => o.x, () => { Object.defineProperty(o, "x", { get: () => 5 }); }); }
{ const top = {}, make = () => Object.create(top);
  let taken = 0;
  const add = () => { const o = make(); o.y = 1; return Object.keys(o).length; };
  around("adding, then a setter above", add, () => { Object.defineProperty(top, "y", { set(v) { taken += v; }, configurable: true }); },
    () => { Object.defineProperty(top, "y", { value: 1, writable: false, configurable: true }); }, () => { delete top.y; });
  show("setter ran", taken); }
{ const top = {}, mid = Object.create(top), o = Object.create(mid);
  const add = (target) => { target.z = target === mid ? "mid" : "other"; };
  const shaped = () => { const p = Object.create(top); add(p); return p.z; };
  around("a cached add to a prototype", () => o.z, shaped, () => add(mid), () => { delete mid.z; }, () => add(mid)); }
{ const list = [1, 2];
  around("array, absent then added", () => list.extra, () => { Array.prototype.extra = 1; }, () => { delete Array.prototype.extra; },
    () => { Object.prototype.extra = 2; }, () => { list.extra = 3; }, () => { delete list.extra; }, () => { delete Object.prototype.extra; });
  around("array with another prototype", () => list.join, () => { Object.setPrototypeOf(list, { join: 4 }); }, () => { Object.setPrototypeOf(list, null); }); }
{ const s = "text", n = 5;
  around("string, absent then added", () => s.extra, () => { String.prototype.extra = 1; }, () => { delete String.prototype.extra; },
    () => { Object.defineProperty(String.prototype, "extra", { get() { "use strict"; return typeof this; }, configurable: true }); }, () => { delete String.prototype.extra; });
  around("number, absent then added", () => n.extra, () => { Number.prototype.extra = 1; }, () => { delete Number.prototype.extra; });
  let at = s;
  around("one site, many kinds", () => at.length, () => { at = [1]; }, () => { at = 1; }, () => { at = (a, b) => a; }, () => { at = { length: 9 }; }, () => { at = null; }, () => { at = "ab"; }); }
{ const f = function () {}; let g = f;
  around("function, absent then added", () => g.extra, () => { f.extra = 1; }, () => { delete f.extra; }, () => { Function.prototype.extra = 2; },
    () => { g = () => 0; }, () => { delete Function.prototype.extra; }, () => { g = new Proxy(f, { get: () => "trap" }); }); }
{ class A { static s() { return "A"; } static get g() { return this.name; } } class B extends A {} class C extends B {}
  around("statics", () => C.s() + C.g, () => { B.s = () => "B"; }, () => { delete B.s; }, () => { Object.defineProperty(B, "g", { get: () => "own" }); }, () => { Object.setPrototypeOf(C, A); });
  const c = new C();
  around("method", () => typeof c.m === "function" ? c.m() : typeof c.m, () => { A.prototype.m = () => 1; }, () => { B.prototype.m = () => 2; }, () => { C.prototype.m = 3; }, () => { delete C.prototype.m; }); }
{ const proxy = new Proxy({}, { get: (t, key) => typeof key === "string" ? "trap " + key : undefined, has: () => true });
  const o = Object.create(proxy), p = Object.create(o);
  around("proxy up the chain", () => p.x, () => { o.x = 1; }, () => { delete o.x; }); }
{ const o = Object.create({ x: 1 });
  around("frozen and sealed", () => o.x, () => { Object.freeze(Object.getPrototypeOf(o)); }, () => { Object.freeze(o); }, () => { o.x = 2; }); }
{ const bytes = new Uint8Array([7, 8]);
  let key = "x";
  around("typed array", () => bytes[key], () => { key = "1"; }, () => { key = "2"; }, () => { key = "length"; }, () => { key = "-0"; }); }
{ const many = []; for (let i = 0; i < 40; i++) { const o = i % 3 ? Object.create({ x: "up" + i }) : { x: "own" + i }; o["k" + i] = 1; many.push(o); }
  const read = () => many.map((o) => o.x).join("");
  around("many structures at one site", read, () => { for (const o of many) Object.getPrototypeOf(o) === Object.prototype || delete Object.getPrototypeOf(o).x; },
    () => { Object.prototype.x = "!"; }, () => { delete Object.prototype.x; }); }
module.exports = out.join("\n");
