// Values as V8 shows them in messages, and what proxies, set methods and groupBy refuse.
for (const f of [encodeURI, parseInt, parseFloat, isNaN, escape, unescape, decodeURIComponent, eval, isFinite]) { let r; try { new f('1'); r = 'made'; } catch (e) { r = e.message; } console.log(f.name, r, 'prototype' in f); }
try { Set.prototype.union.call(new Set, { size: 1, has: 1 }); } catch (e) { console.log(e.message) }
try { Set.prototype.union.call(new Set, { size: 1, has() {}, keys: 5 }); } catch (e) { console.log(e.message) }
try { Set.prototype.union.call(new Set, { size: 1, has() {}, keys() { return 5 } }); } catch (e) { console.log(e.message) }
try { Set.prototype.union.call(new Set, { size: 1, has() {}, keys() { return { next: 5 } } }); } catch (e) { console.log(e.message) }
try { Set.prototype.union.call(new Set, { size: 1, has() {}, keys() { return { next() { return 5 } } } }); } catch (e) { console.log(e.message) }
for (const s of [-1, -Infinity, -0.5, '-3']) try { console.log(new Set([1]).union({ size: s, has() {}, keys() { return [][Symbol.iterator]() } }).size); } catch (e) { console.log(e.name, e.message) }
const o = (name, f) => { try { console.log(name, f()); } catch (e) { console.log(name, e.name + ': ' + e.message); } };
const rv = Proxy.revocable({}, {}); rv.revoke();
o('r get', () => rv.proxy.x); o('r set', () => { 'use strict'; rv.proxy.x = 1; }); o('r has', () => 'x' in rv.proxy); o('r del', () => delete rv.proxy.x); o('r keys', () => Object.keys(rv.proxy)); o('r gopd', () => Object.getOwnPropertyDescriptor(rv.proxy, 'x')); o('r def', () => Object.defineProperty(rv.proxy, 'x', {})); o('r gpo', () => Object.getPrototypeOf(rv.proxy)); o('r spo', () => Object.setPrototypeOf(rv.proxy, null)); o('r ext', () => Object.isExtensible(rv.proxy)); o('r pe', () => Object.preventExtensions(rv.proxy));
o('trap', () => new Proxy({}, { get: 1 }).a); o('trap set', () => { new Proxy({}, { set: 'x' }).a = 1; }); o('trap has', () => 'a' in new Proxy({}, { has: {} })); o('trap keys', () => Object.keys(new Proxy({}, { ownKeys: [] })));
o('g', () => Object.groupBy(null, 1)); o('g', () => Object.groupBy([], 1)); o('g', () => Object.groupBy([], {})); o('g', () => Object.groupBy(undefined, () => 1)); o('m', () => Map.groupBy(null, 1)); o('m', () => Map.groupBy([], 'x')); o('g', () => Object.groupBy(5, () => 1)); o('g', () => Object.groupBy({}, () => 1));
o('dv', () => DataView.prototype.getInt8.call([])); o('dv', () => DataView.prototype.getInt8.call({})); o('dv', () => DataView.prototype.getInt8.call(new Map)); o('dv', () => DataView.prototype.getInt8.call(5)); o('dv', () => DataView.prototype.getInt8.call(new Date(0)));
{
const o = (name, f) => { try { console.log(name, f()); } catch (e) { console.log(name, e.name + ': ' + e.message); } };
for (const s of [-1.5, -0.9, -1e30, { valueOf() { return -2; } }]) o('size', () => new Set([1]).union({ size: s, has() {}, keys() { return [][Symbol.iterator](); } }).size);
for (const s of [NaN, undefined, 'x', Infinity]) for (const m of ['union', 'isSubsetOf']) o(m, () => new Set([1])[m]({ size: s, has() { return true; }, keys() { return [][Symbol.iterator](); } }));
o('no has', () => new Set([1]).union({ size: 1 })); o('null keys', () => new Set([1]).union({ size: 1, has() {}, keys: null }));
o('next', () => new Set([1]).isSupersetOf({ size: 1, has() {}, keys() { return {}; } })); o('next big', () => new Set([1]).isSupersetOf({ size: 5, has() {}, keys() { return {}; } }));
o('result', () => new Set([1]).union({ size: 1, has() {}, keys() { return { next() { return 7; } }; } }));
o('str', () => new Set([1]).union('ab')); o('undef', () => new Set([1]).isDisjointFrom()); o('recv', () => Set.prototype.union.call([], new Set));
class P {} const nul = Object.create(null); class T { get [Symbol.toStringTag]() { return 'Tag'; } } const U = { [Symbol.toStringTag]: 'Uu' }; class V { toString() { return 'v!'; } }
for (const [n, v] of Object.entries({ arr: [], date: new Date(0), re: /a/g, map: new Map, p: new P, nul, t: new T, U, v: new V, err: new RangeError('boo'), fn: function q() {}, cls: P, ta: new Uint8Array(2), dv: new DataView(new ArrayBuffer(1)), prom: Promise.resolve(), args: (function () { return arguments; })(), num: Object(1), str: Object('s'), sym: Symbol('d'), big: 3n, s: 'txt', und: undefined, gen: (function* () {})(), px: new Proxy({}, {}), pxa: new Proxy([], {}), ob: { toString: null }, json: JSON, math: Math, g: globalThis, own: { constructor: 5 }, errP: Object.create(new Error('in')) }))
  { o(n, () => Map.prototype.get.call(v, 1)); o(n + ' cb', () => Object.groupBy([], v)); o(n + ' trap', () => new Proxy({}, { get: v }).x); }
for (const h of [{ get: 1 }, new (class H { get = 1; }), Object.assign([], { get: 1 })]) o('h', () => new Proxy({}, h).x);
const fz = Object.freeze({ a: 1, s: 'q', o: {}, l: [1], n: null, y: Symbol('k'), [Symbol('z')]: 1 });
for (const k of Reflect.ownKeys(fz)) { o(String(k), () => new Proxy(fz, { get: () => 'other' })[k]); o('r', () => Reflect.get(new Proxy(fz, { get: () => [1, 2] }), k)); }
o('acc', () => new Proxy(Object.freeze({ set a(v) {} }), { get: () => 2 }).a); o('acc ok', () => new Proxy(Object.freeze({ set a(v) {} }), { get: () => undefined }).a);
o('eval', () => [eval.name, eval.length, Object.getOwnPropertyNames(eval), Object.getOwnPropertyNames(parseInt), String(parseInt)]);
}
