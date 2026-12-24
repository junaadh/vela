const util = require('util');
const assert = require('assert');
const out = [];
const show = (v) => typeof v === 'string' ? v : JSON.stringify(v, (k, x) => typeof x === 'bigint' ? x + 'n' : typeof x === 'symbol' ? String(x) : x === undefined ? 'undef' : x);
const t = (name, f) => { try { out.push(name + ' ' + show(f())); } catch (e) { out.push(name + ' ' + e.constructor.name + ' ' + (e.code || '') + ': ' + e.message); } };
const mk = () => ({ a: 1, b: 'two', c: [1, 2, 3], d: { e: true, f: null } });
t('plain', () => util.inspect(mk()));
t('nested deep', () => util.inspect({ a: { b: { c: { d: 1 } } } }));
t('long', () => util.inspect({ text: 'x'.repeat(100), list: Array.from({ length: 120 }, (_, i) => i) }));
t('keys', () => util.inspect({ 'a b': 1, 1: 2, [Symbol('s')]: 3, __proto__x: 4, 'é': 5 }));
t('getter', () => { let c = 0; const o = { get g() { c++; return 1; }, set s(v) {} }; return [util.inspect(o), util.inspect(o, { getters: true }), c]; });
t('proxy', () => { let c = 0; const p = new Proxy(mk(), { get(a, k) { c++; return a[k]; }, ownKeys(a) { c++; return Reflect.ownKeys(a); } }); return [util.inspect(p), util.inspect(p, { showProxy: true }), c]; });
t('custom', () => util.inspect({ [util.inspect.custom]() { return 'me'; } }));
t('tag', () => util.inspect({ [Symbol.toStringTag]: 'T', a: 1 }));
t('ctor', () => { class A { constructor() { this.x = 1; } } return util.inspect([new A(), Object.create(null), Object.create(A.prototype)]); });
t('patched', () => { const k = Object.keys; const a = Array.prototype.map; let c = 0; Object.keys = function () { c++; return []; }; Array.prototype.map = () => { c++; return []; }; const r = util.inspect(mk()); Object.keys = k; Array.prototype.map = a; return [r, c]; });
t('patched proto', () => { Object.prototype.zz = 1; const r = util.inspect({ a: 1 }); delete Object.prototype.zz; return r; });
t('holes', () => util.inspect([1, , 3, , , 6]));
t('circular', () => { const o = { a: 1 }; o.self = o; return util.inspect(o); });
for (const m of ['deepStrictEqual', 'deepEqual', 'notDeepStrictEqual']) {
  t(m + ' same', () => assert[m](mk(), mk()));
  t(m + ' diff', () => assert[m](mk(), { ...mk(), c: [1, 2, 4] }));
  t(m + ' loose', () => assert[m]({ a: 1 }, { a: '1' }));
  t(m + ' proto', () => assert[m](Object.create(null), {}));
  t(m + ' order', () => assert[m]({ a: 1, b: 2 }, { b: 2, a: 1 }));
  t(m + ' holes', () => assert[m]([1, , 3], [1, undefined, 3]));
  t(m + ' nan', () => assert[m]([NaN, -0], [NaN, 0]));
  t(m + ' getter', () => { let c = 0; const g = () => ({ get a() { c++; return 1; } }); try { assert[m](g(), g()); } finally { out.push('calls ' + c); } });
  t(m + ' proxy', () => { let c = []; const p = () => new Proxy(mk(), { get(a, k) { c.push(String(k)); return a[k]; } }); try { assert[m](p(), p()); } finally { out.push('traps ' + c.join()); } });
  t(m + ' circular', () => { const a = { n: 1 }; a.s = a; const b = { n: 1 }; b.s = b; assert[m](a, b); });
}
t('isDeepStrictEqual', () => [util.isDeepStrictEqual(mk(), mk()), util.isDeepStrictEqual([1], { 0: 1 }), util.isDeepStrictEqual(new Set([1]), new Set([1]))]);
const arr = () => { const a = [1, , 3]; a.x = 4; a[Symbol.for('s')] = 5; return a; };
const keys = [0, 1, 2, 3, '0', '1', 'length', 'x', '__proto__', 'push', -1, 1.5, Symbol.for('s')];
for (const [n, mk2] of [['holey', arr], ['frozen', () => Object.freeze([1, 2])], ['sealed', () => Object.seal([1])], ['accessorIndex', () => Object.defineProperty([1, 2], 0, { get() { return 'g'; } })], ['lengthFixed', () => Object.defineProperty([1], 'length', { writable: false })], ['subclass', () => new (class A extends Array {})(1, 2)]]) {
  t(n + ' gopd', () => keys.map((k) => { const d = Object.getOwnPropertyDescriptor(mk2(), k); return d && [show(d.value), d.writable, d.enumerable, d.configurable, typeof d.get]; }));
  t(n + ' reflect', () => keys.map((k) => { const v = Reflect.get(mk2(), k); return typeof v === 'function' ? 'fn' : v; }));
  t(n + ' enumerable', () => keys.map((k) => Object.prototype.propertyIsEnumerable.call(mk2(), k)));
  t(n + ' symbols', () => [Object.getOwnPropertySymbols(mk2()), Object.getPrototypeOf(mk2()) === Array.prototype, util.inspect(mk2(), { showHidden: true })]);
}
Array.prototype[1] = 'inherited';
t('hole inherited', () => [Reflect.get([1, , 3], 1), Reflect.get([], 1), util.inspect([1, , 3])]);
delete Array.prototype[1];
const hi = Function.prototype[Symbol.hasInstance];
class K {}
t('hasInstance', () => [hi.call(K, new K()), hi.call(K, 1), hi.call(1, {}), hi.call(K.bind(null), new K()), hi.call(Array, []), hi.call(Object, () => 1), hi.call(K, new Proxy(new K(), {}))]);
t('hasInstance nonobject proto', () => { const f = function () {}; f.prototype = 1; return [hi.call(f, 1), hi.call(f, {})]; });
t('is', () => [Object.is(0, -0), Object.is(NaN, NaN), Object.is('ab', 'a' + 'b'), Object.is(1n, 1n), Object.is()]);
t('proto errors', () => Object.getPrototypeOf(null));
t('symbols errors', () => Object.getOwnPropertySymbols(undefined));
t('enumerable errors', () => Object.prototype.propertyIsEnumerable.call(null, 'a'));
console.log(out.join('\n'));
