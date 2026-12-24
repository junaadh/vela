// `super.x`, `in` and calls with a spread, each run often enough to take every quick way.
const twice = (name, f) => {
  const seen = [];
  for (let i = 0; i < 3; i++) {
    let got;
    try { got = f(i); } catch (error) { got = error.name + ': ' + error.message; }
    seen.push(typeof got === 'string' ? got : JSON.stringify(got));
  }
  console.log(name, seen.every((s) => s === seen[0]) ? seen[0] : seen.join(' | '));
};
class A {
  m() { return ['A.m', this.v]; }
  get g() { return ['A.g', this.v]; }
  static s() { return ['A.s', this.name]; }
}
A.prototype.data = 'data';
class B extends A {
  v = 1;
  m() { return super.m(); }
  get g() { return super.g; }
  d() { return super.data; }
  none() { return super.none; }
  call() { return super.none(); }
  key(k) { return super[k]; }
  text() { return super.toString(); }
  arrow() { return (() => super.m())(); }
  static s() { return super.s(); }
}
const b = new B();
const all = () => [b.m(), b.g, b.d(), b.none(), b.key('data'), b.text(), b.arrow(), B.s()];
twice('super', all);
twice('no method', () => b.call());
class Wrong extends A {
  a() { super.none(); }
  b() { super['none'](); }
  c() { super.none.x(); }
  d() { super.none`x`; }
  e(k) { super[k](); }
  f() { new super.none(); }
  g() { super.none(...[1]); }
  static h() { super.none(); }
}
const wrong = new Wrong();
for (const k of 'abcdefg') twice('wrong ' + k, () => wrong[k]('q'));
twice('wrong h', () => Wrong.h());
A.prototype.data = 'other';
twice('changed', all);
A.prototype.none = 'some';
twice('added', all);
delete A.prototype.none;
twice('removed', all);
Object.defineProperty(A.prototype, 'data', { get() { return ['now a getter', this.v]; }, configurable: true });
twice('a getter', all);
Object.setPrototypeOf(B.prototype, { m() { return 'elsewhere'; }, g: 'g' });
twice('another parent', all);
Object.setPrototypeOf(B.prototype, new Proxy({ m: () => 'behind' }, { get: (t, k, r) => t[k] ?? [String(k), r === b] }));
twice('a proxy', () => [b.m(), b.g, b.d(), b.none()]);
Object.setPrototypeOf(B.prototype, null);
twice('no parent', () => b.d());
const lit = { __proto__: { x: 1, f() { return this === lit; } }, get x() { return super.x + 1; }, f() { return super.f(); } };
twice('literal', () => [lit.x, lit.f()]);
class L extends Array { get size() { return super.length; } at(i) { return super.at(i); } }
twice('array', () => { const l = new L(); l.push(5, 6); return [l.size ?? 'undefined', l.at(-1)]; });
class Fn extends Function { name2() { return super.call === Function.prototype.call; } }
twice('function', () => new Fn('return 1').name2());

const has = (k, o) => k in o;
const sym = Symbol('s');
const plain = { a: undefined, 1: 1, [sym]: 0, get acc() { throw 0; } };
twice('in', () => ['a', 'b', 1, '1', 2, sym, 'acc', 'toString', '__proto__'].map((k) => has(k, plain)));
twice('in null', () => ['a', 'toString'].map((k) => has(k, Object.create(null))));
twice('in array', () => [0, '0', 2, 'length', 'map', -1, '-0'].map((k) => has(k, [1, , 3])));
twice('in hole', () => has(1, [1, , 3]));
twice('in function', () => ['name', 'call', 'nope', 'prototype'].map((k) => has(k, has)));
twice('in class', () => ['prototype', 's', 'nope'].map((k) => has(k, B)));
twice('in string', () => [0, 'length', 5, 'at'].map((k) => has(k, new String('ab'))));
twice('in text', () => has('length', 'ab'));
twice('in nothing', () => [has('x', null)]);
twice('in arguments', () => (function () { return [0, '1', 2, 'length', 'callee'].map((k) => has(k, arguments)); })(1, 2));
// These two are alike but for what they are.
Uint8Array.prototype[0] = 'zero';
Uint8Array.prototype['1.5'] = 'half';
const typedKeys = [0, '0', 1, '1.5', '-0', 'length', 'nope'];
const like = Object.create(Uint8Array.prototype), typed = new Uint8Array(0), two = new Uint8Array(2);
twice('typed', () => [like, typed, two, like, typed].map((o) => typedKeys.map((k) => has(k, o))));
delete Uint8Array.prototype[0];
delete Uint8Array.prototype['1.5'];
twice('typed after', () => [like, typed, two].map((o) => typedKeys.map((k) => has(k, o))));
const log = [];
const watched = new Proxy({ a: 1 }, { has(t, k) { log.push(k); return k in t; } });
twice('proxy', () => [has('a', watched), has('b', watched), has('b', Object.create(watched)), log.length > 0]);
console.log(log.join());
const proto = {}, kid = Object.create(proto);
twice('before', () => has('late', kid));
proto.late = 1;
twice('after', () => has('late', kid));
delete proto.late;
twice('gone', () => has('late', kid));
kid.late = 1;
twice('own', () => has('late', kid));
Object.setPrototypeOf(kid, { other: 1 });
twice('moved', () => [has('late', kid), has('other', kid)]);
twice('process.env', () => [has('SURELY_NOT_SET_HERE', process.env), has('toString', process.env)]);
class P { #p = 1; static has(o) { return #p in o; } }
twice('private', () => [P.has(new P()), P.has({})]);

function sloppy(a, b) { return [typeof this, this === globalThis, a, b]; }
function strict(a, b) { 'use strict'; return [this === undefined ? 'undefined' : 'this', a, b]; }
function count() { return [arguments.length, ...arguments]; }
function rest(a, ...r) { return [a, r]; }
const arrow = (a, b = 2) => [a, b];
const bound = strict.bind('t', 0);
const natives = { max: Math.max, String };
const lists = { two: [1, 2], none: [], hole: [, 2], many: [1, 2, 3, 4], set: new Set([1, 2]), text: 'ab', no: 5 };
for (const [name, f] of Object.entries({ sloppy, strict, count, rest, arrow, bound, max: natives.max, String, Date: (...a) => typeof Date(...a), B })) {
  for (const [list, values] of Object.entries(lists)) {
    twice('spread ' + name + ' ' + list, () => [f(...values), f(0, ...values), f(0, 9, 8, ...values), f(...values, 7), f(...values, ...values)]);
  }
}
twice('method', () => { const o = { v: 1, f(a, b) { return [this.v, a, b]; } }; return [o.f(...lists.two), o['f'](0, ...lists.two)]; });
twice('is no function', () => { const x = {}; x.y(...lists.two); });
twice('order', () => { const seen = []; const t = (v) => (seen.push(v), v); count(t(1), ...[t(2), t(3)], t(4)); return seen; });
twice('new', () => { class Q { constructor(...a) { this.a = a; } } class R extends Q { constructor(...a) { super(...a, 1); } } return [new Q(...lists.two), new R(...lists.two)]; });
function deep(n, ...r) { return n === 0 ? r.length : deep(...[n - 1, ...r]); }
twice('deep', () => deep(1000, 1, 2));
twice('overflow', () => { const f = () => f(...lists.two); try { f(); } catch (e) { return e.name; } });
Array.prototype[Symbol.iterator] = new Proxy(Array.prototype[Symbol.iterator], {});
twice('another iterator', () => strict(...lists.two));
function thrower() { throw new Error('here'); }
function viaSpread() { thrower(...lists.two); }
twice('trace', () => { try { viaSpread(); } catch (e) { return e.stack.split('\n').slice(1, 3).map((l) => l.trim().replace(/\(.*[\\/]/, '(')).join(', '); } });
