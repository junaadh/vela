'use strict';
// A fused `new` runs a constructor that only stores its parameters without a frame:
// everything it does must stay what running the constructor does.
const { format } = require('util');
const out = [];
const log = (...a) => out.push(format(...a));

class P { constructor(x, y) { this.x = x; this.y = y; } }
let p;
for (let i = 0; i < 50; i++) p = new P(i, i * 2);
log(p, Object.keys(p), p.constructor.name, p instanceof P);
log(new P(1), new P(1, 2, 3), Object.keys(new P()));

// Out of order, and a parameter stored twice.
class Q { constructor(a, b) { this.b = b; this.a = a; this.c = a; } }
for (let i = 0; i < 20; i++) p = new Q(i, -i);
log(p, Object.keys(p));

// A setter on the prototype takes the store, from the start and when added later.
class S { constructor(a, b) { this.a = a; this.b = b; } set b(v) { log('set b', v); } }
log(new S(1, 2), new S(3, 4));
class L { constructor(a, b) { this.a = a; this.b = b; } }
for (let i = 0; i < 20; i++) p = new L(i, i);
Object.defineProperty(L.prototype, 'b', { set(v) { log('late set b', v); }, configurable: true });
log(new L(7, 8));
delete L.prototype.b;
log(new L(9, 10));

// A read-only property on the chain: strict code throws.
class R { constructor(a) { this.a = a; } }
for (let i = 0; i < 20; i++) p = new R(i);
Object.defineProperty(Object.getPrototypeOf(R.prototype), 'a', { value: 0, writable: false, configurable: true });
try { new R(1); } catch (e) { log(e.constructor.name, e.message.includes('a')); }
delete Object.prototype.a;
log(new R(2));

// A proxy on the chain sees the store.
class X { constructor(a) { this.a = a; } }
for (let i = 0; i < 20; i++) p = new X(i);
Object.setPrototypeOf(X.prototype, new Proxy({}, { set(t, k, v) { log('trap', k, v); return true; } }));
log(new X(5), Object.keys(new X(6)));

// Plain functions, and a prototype replaced along the way.
function F(v) { this.v = v; }
for (let i = 0; i < 20; i++) p = new F(i);
F.prototype = { kind: 'second' };
p = new F(1);
log(p, p.kind, Object.getPrototypeOf(p) === F.prototype);

// Subclasses, fields, closures, new.target.
class D extends P {}
for (let i = 0; i < 20; i++) p = new D(i, i);
log(p, p instanceof D, p.constructor.name);
class G { z = 3; constructor(x) { this.x = x; } }
for (let i = 0; i < 20; i++) p = new G(i);
log(p, Object.keys(p));
// A rest parameter holds an array; values, functions and objects read back as stored.
class V { constructor(...a) { this.a = a; } }
for (let i = 0; i < 20; i++) p = new V(i, 2);
log(p, new V());
// Reads whose site meets own, inherited, function, string, array and getter properties.
const base = { k: 'inherited' };
class Own { constructor(k) { this.k = k; } }
class Got { get k() { return 'got'; } }
function fk() {} fk.k = 'function';
const arr = [1]; arr.k = 'array';
const kinds = [new Own('own'), Object.create(base), new Got(), fk, arr, 'str', 5, new Proxy({}, { get: () => 'proxied' })];
const seen = [];
for (let round = 0; round < 3; round++) for (const o of kinds) seen.push(o.k);
log(seen.join());
try { let none; none.k; } catch (e) { log(e.constructor.name); }
const made = [];
for (let i = 0; i < 3; i++) { class C { constructor(q) { this.q = q; } } made.push(new C(i), new C(i + 10)); }
log(made);
class N { constructor(a) { this.a = a; this.t = new.target === N; } }
log(new N(1));
try { P(1, 2); } catch (e) { log(e.constructor.name); }
const Pr = new Proxy(P, { construct(t, args) { log('construct trap', args); return new t(...args); } });
log(new Pr(1, 2));

// A write to a property the object lacks reaches a proxy on its chain, cold or warm.
const trapping = new Proxy({}, { set(t, k, v, r) { log('chain trap', k, v, r === q); return true; } });
const q = Object.create(trapping);
q.w = 1;
log(Object.keys(q));

module.exports = out.join('\n');
