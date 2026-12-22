// Sloppy functions on primitives see an object as `this`, however they are called.
const out = []; const t = function () { return this; };
Number.prototype.t = String.prototype.t = Boolean.prototype.t = Symbol.prototype.t = BigInt.prototype.t = t;
for (const v of [5, 'ab', true, Symbol('z'), 7n]) { const o = v.t(); out.push(typeof o, Object.prototype.toString.call(o), o.valueOf() === v, v.t() === v.t(), o === Object(o), o.constructor.name); }
out.push(t() === globalThis, t.call(null) === globalThis, t.call(undefined) === globalThis, typeof t.apply(3), typeof t.bind(4)(), [1].map(t, 8)[0] instanceof Number);
function two() { const a = this, b = (() => this)(); return a === b && this === this; } out.push(two.call(5), two.call('x'));
function strict() { 'use strict'; return typeof this; } out.push(strict.call(5), strict.call(undefined));
class K { m() { return typeof this; } } out.push(K.prototype.m.call(5));
String.prototype.len = function () { return this.length + this[0] + (this == 'ab') + (this === 'ab'); }; out.push('ab'.len());
function* gen() { yield typeof this; } out.push(gen.call(1).next().value); async function as() { out.push(typeof this); } as.call(1);
function put() { this.x = 1; return this.x; } out.push(put.call(5));
function un() { try { return typeof this; } finally {} } out.push(un.call(1)); const obj = { get g() { return typeof this; } }; out.push(Reflect.get(obj, 'g', 5));
Object.defineProperty(Number.prototype, 'g', { get() { return typeof this; }, set(v) { out.push(typeof this + v); }, configurable: true });
out.push((5).g, (5)['g']); (5).g = 1; (5)['g'] = 2; out.push(Reflect.get(Number.prototype, 'g', 5));
function Made() { this.a = typeof this; } out.push(new Made().a, Reflect.construct(Made, []).a);
module.exports = out.join('\n');