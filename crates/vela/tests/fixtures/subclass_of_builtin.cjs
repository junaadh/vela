'use strict';
// new of a subclass of a built-in that has no constructor of its own.
const show = (value) => console.log(JSON.stringify(value));
const tried = (work) => {
  try { show(work()); } catch (error) { show([error.name, error.message]); }
};
const about = (made) => [Object.getPrototypeOf(made).constructor.name, made.constructor.name, Object.keys(made)];
class U extends Uint8Array {}
class V extends U {}
class F extends Float64Array { tag = 'field'; seen = this.length; }
class A extends Array {}
class M extends Map {}
class S extends Set {}
class D extends Date {}
class R extends RegExp {}
const ab = new ArrayBuffer(16);
for (const C of [U, V]) {
  for (const args of [[], [0], [3], [ab], [ab, 4], [ab, 4, 8], [[1, 2, 3]], [new Uint16Array([300, 2])], ['4'], [{ length: 2 }], [undefined, 1]]) {
    tried(() => { const made = new C(...[], ...args); return [about(made), Array.from(made), made.byteOffset]; });
    const [a, b, c] = args;
    tried(() => {
      const made = args.length === 0 ? new C() : args.length === 1 ? new C(a) : args.length === 2 ? new C(a, b) : new C(a, b, c);
      return [about(made), Array.from(made), made.byteOffset, made instanceof C, made instanceof Uint8Array];
    });
  }
  for (const bad of [() => new C(-1), () => new C(ab, 3, 100), () => new C(ab, 17), () => new C(1n), () => new C(Symbol())]) tried(bad);
}
tried(() => { const f = new F(3); return [about(f), f.tag, f.seen, f.length]; });
tried(() => { const a = new A(3); return [about(a), a.length, a instanceof A]; });
tried(() => [new A(1, 2).join(), new A().length, new A('x').length]);
tried(() => new A(-1));
tried(() => { const m = new M([[1, 2]]); return [about(m), m.get(1), new M().size]; });
tried(() => [new S([1, 1]).size, new D(0).getTime(), new R('a+', 'g').source, about(new R('x')), about(new D(1))]);
tried(() => new R('('));
tried(() => new U(new Proxy([1, 2], { get(t, k) { console.log('read', String(k)); return t[k]; } })).length);
// new.target and its prototype.
const other = { kind: 'other' };
Object.setPrototypeOf(other, Uint8Array.prototype);
class P extends Uint8Array {}
tried(() => Object.getPrototypeOf(Reflect.construct(P, [2], V)) === V.prototype);
tried(() => Object.getPrototypeOf(Reflect.construct(Uint8Array, [2], P)) === P.prototype);
function G() {}
tried(() => { G.prototype = other; const made = Reflect.construct(U, [2], G); return [Object.getPrototypeOf(made) === other, made.length]; });
const B = function () {}.bind();
Object.defineProperty(B, 'prototype', { get() { console.log('prototype read'); return U.prototype; } });
tried(() => Reflect.construct(U, [1], B).length);
// A parent that changes.
class Q extends Uint8Array {}
tried(() => new Q(2).length);
Object.setPrototypeOf(Q, Int16Array);
tried(() => { const made = new Q(2); return [made.length, made.byteLength, made instanceof Uint8Array]; });
Object.setPrototypeOf(Q, Array);
tried(() => { const made = new Q(2); return [made.length, Array.isArray(made)]; });
Object.setPrototypeOf(Q, Uint8Array.bind(null, ab));
tried(() => new Q(2).byteOffset);
Object.setPrototypeOf(Q, new Proxy(Uint8Array, { construct(t, args, target) { console.log('trap', args.length, target.name); return Reflect.construct(t, args, target); } }));
tried(() => new Q(2).length);
Object.setPrototypeOf(Q, class { constructor(n) { this.n = n; } });
tried(() => new Q(2));
for (const parent of [Math.max, () => {}, null, {}]) {
  tried(() => { Object.setPrototypeOf(Q, parent); return new Q(2); });
}
Object.setPrototypeOf(Q, Uint8Array);
tried(() => new Q(2).length);
// The frames of what a built-in throws.
for (const bad of [() => new V(-1), () => new V(ab, 100), () => new R('('), () => new A(-1), () => new M(1), () => new F(-1)]) {
  try { bad(); } catch (error) {
    show(error.stack.split('\n').slice(1).map((line) => line.trim().replace(/ \(.*| \/.*/, '')).filter((line) => !/Module|node:|^at (async )?$/.test(line)).slice(0, 3));
  }
}
