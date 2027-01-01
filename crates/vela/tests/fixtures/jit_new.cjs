// `new` and `super()` done in one step must stop being so where that would show.
'use strict';
const log = [];
const N = 3000;
const key = o => JSON.stringify(o) + ' ' + Object.keys(o).join();

class V { constructor(x, y, z) { this.x = x; this.y = y; this.z = z; } }
class K { constructor(a) { this.a = a; this.n = 7; this.s = 'str'; this.o = {}; this.l = []; this.u = undefined; this.f = false; this.q = null; } }
function F(x) { this.x = x; this.y = 2; }
class E {}

function plain(i) { return new V(i, i + 1); }
let last;
for (let i = 0; i < N; i++) last = plain(i);
log.push(key(last), last instanceof V, last.z);
const k1 = new K(1); let k2;
for (let i = 0; i < N; i++) k2 = new K(i);
k1.o.v = 1; k1.l.push(1);
log.push(key(k2), k2.o === new K(0).o, k2.l.length);
for (let i = 0; i < N; i++) last = new F(i);
log.push(key(last), last instanceof F, last.constructor === F);
for (let i = 0; i < N; i++) last = new E();
log.push(key(last), last instanceof E);

// A setter, then a readonly property, appear on the prototype chain in the middle.
function breaks(C, change, undo) {
  let seen = '';
  for (let i = 0; i < N; i++) {
    if (i === N - 5) change(C);
    try {
      const o = new C(i, 1, 2);
      if (i >= N - 7) seen += key(o) + Object.getPrototypeOf(o).tag + ';';
    } catch (e) {
      seen += e.constructor.name + ';';
    }
  }
  undo(C);
  log.push(seen);
}
const setter = name => ({ set(v) { log.push('set ' + name + ' ' + v); }, get() { return 'got'; }, configurable: true });
class A1 { constructor(x, y, z) { this.x = x; this.y = y; this.z = z; } }
breaks(A1, C => Object.defineProperty(C.prototype, 'y', setter('y')), C => delete C.prototype.y);
class A2 { constructor(x, y, z) { this.x = x; this.y = y; this.z = z; } }
breaks(A2, () => Object.defineProperty(Object.prototype, 'z', { value: 'ro', writable: false, configurable: true }), () => delete Object.prototype.z);
class A3 { constructor(x, y) { this.x = x; this.y = y; } }
breaks(A3, C => Object.setPrototypeOf(C.prototype, { tag: 'moved', set x(v) { log.push('moved x ' + v); } }), () => {});
function A4(x) { this.x = x; }
breaks(A4, C => { C.prototype = { tag: 'new proto' }; }, () => {});
function A5(x) { this.x = x; }
breaks(A5, C => { C.prototype = 5; }, () => {});

// Derived classes: fields, super() that only stores, and a setter that appears.
class B extends V { w = 1; constructor(x) { super(x, 1, 2); this.v = x; } }
for (let i = 0; i < N; i++) last = new B(i);
log.push(key(last), last instanceof B, last instanceof V);
class B2 extends V { constructor(x) { super(x, 'b'); } }
class B3 extends V { constructor(x) { super(x); this.k = 3; } }
for (let i = 0; i < N; i++) last = [new B2(i), new B3(i), new V(i)];
log.push(last.map(key).join('|'));
class P { constructor(x, y) { this.x = x; this.y = y; } }
class Q extends P { constructor(x) { super(x, x); } }
let seen = '';
for (let i = 0; i < N; i++) {
  if (i === N - 3) Object.defineProperty(Q.prototype, 'y', setter('super y'));
  const q = new Q(i);
  if (i >= N - 5) seen += key(q) + ';';
}
log.push(seen);

// new.target, Reflect.construct, and constructors that return something.
class T { constructor() { this.t = new.target.name; } }
class U extends T {}
for (let i = 0; i < N; i++) last = [new T(), new U(), Reflect.construct(T, [], U), Reflect.construct(V, [i, 2], B)];
log.push(last.map(key).join('|'), last[2] instanceof U, last[3] instanceof B);
function R(x) { this.x = x; return x % 2 ? { other: x } : 5; }
for (let i = 0; i < N; i++) last = [new R(i), new R(i + 1)];
log.push(last.map(key).join('|'));

// A site shared by classes of differing fields.
class Base { constructor(a) { this.a = a; } }
class C1 extends Base {}
class C2 extends Base { constructor(a) { super(a); this.b = a; } }
for (let i = 0; i < N; i++) last = [new Base(i), new C1(i), new C2(i)];
log.push(last.map(key).join('|'));

// Fields stored twice.
class Twice { constructor(a, b) { this.x = null; this.y = []; this.x = a; this.y = b; this.z = {}; this.z = a; } }
class Twice2 extends Twice { constructor(a) { super(a, 2); } }
for (let i = 0; i < N; i++) last = [new Twice(i, 'b'), new Twice2(i)];
log.push(last.map(key).join('|'));

// Collections between, with what was made still held.
const held = [];
for (let i = 0; i < 300000; i++) {
  const o = new K('s' + (i % 10));
  if (i % 1000 === 0) held.push(o, new V(o.a, [i], { i }));
}
log.push(held.length, key(held[0]), key(held[599]));
// Classes that die and others made in their place.
for (let r = 0; r < 200; r++) {
  const C = r % 2 ? class { constructor(a) { this.a = a; this.r = r; } } : class { constructor(a) { this.b = r; this.a = a; } };
  for (let i = 0; i < 2000; i++) last = new C(i);
  if (r > 196) log.push(key(last));
}

// Fewer and more arguments than parameters, the same one twice, and another order.
class W { constructor(a, b, c) { this.c = c; this.a = a; this.b = b; this.d = a; } }
for (let i = 0; i < N; i++) last = [new W(), new W(i), new W(i, 2), new W(i, 2, 3, 4)];
log.push(last.map(o => Object.entries(o).join(';')).join('|'));

// More fields than an object made ahead has room for, and fields added afterwards.
class Four { constructor(a) { this.a = a; this.b = 2; this.c = 3; this.d = 4; } }
class Five { constructor(a) { this.a = a; this.b = 2; this.c = 3; this.d = 4; this.e = 5; } }
class G { constructor(a) { this.a = a; } }
const grown = [];
for (let i = 0; i < N; i++) {
  const g = new G(i), four = new Four(i);
  if (i > N - 9) { g.b = 1; g.c = 2; g.d = 3; g.e = 4; g.f = 5; four.e = i; grown.push(g, four); }
  last = [g, four, new Five(i)];
}
log.push(last.map(key).join('|'), grown.map(key).join('|'));

// What was made ahead and died is made again as another thing.
const shapes = [];
for (let i = 0; i < 400000; i++) {
  const which = i % 5;
  const o = which === 0 ? new V(i, i, i) : which === 1 ? new E() : which === 2 ? { i } : which === 3 ? new G(i) : Promise.resolve(i);
  if (which === 3 && i % 7 === 0) Object.setPrototypeOf({ __proto__: o }, o);
  if (i % 9973 === 0) shapes.push(o);
}
log.push(shapes.map(o => (o.constructor && o.constructor.name) + key(o)).join('|'));
console.log(log.join('\n'));
