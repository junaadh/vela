// Functions called again from places that called others: what is remembered of one is never another's.
const vm = require('node:vm');
const call = (f, ...rest) => f(rest[0], rest[1]);
const method = (o) => o.m(1);
const read = (o) => o.value;
const write = (o, v) => { o.value = v; };
// Closures made, called, dropped and collected, others made in their place.
let sum = 0;
for (let round = 0; round < 6; round++) {
  for (let i = 0; i < 3000; i++) {
    const kind = i % 4;
    const f = kind === 0 ? (a) => a + i : kind === 1 ? function (a, b = 2) { return a * b + i; } : kind === 2 ? (...all) => all.length + i : (a) => { let t; if (a > 5) t = i; return t; };
    const got = call(f, 3);
    const want = kind === 0 ? 3 + i : kind === 1 ? 6 + i : kind === 2 ? 2 + i : undefined;
    if (got !== want) throw new Error(`round ${round} ${i}: ${got} for ${want}`);
    sum += got ?? 0;
  }
  globalThis.gc?.();
}
console.log(sum);
// One place, methods that change by assignment, by prototype and by class.
class A { m(x) { return ['A', x, this.n]; } get value() { return 'A' + this.n; } set value(v) { this.n = v; } }
class B extends A { m(x) { return ['B', ...super.m(x)]; } get value() { return 'B' + super.value; } }
const a = new A(), b = new B(); a.n = 1; b.n = 2;
for (let i = 0; i < 3; i++) console.log(method(a), method(b), read(a), read(b));
A.prototype.m = function (x) { return ['changed', x, this.n]; };
console.log(method(a), method(b));
a.m = (x) => ['own', x]; console.log(method(a)); delete a.m; console.log(method(a));
write(a, 5); write(b, 6); console.log(read(a), read(b));
Object.defineProperty(A.prototype, 'value', { get: () => 'redefined', configurable: true });
console.log(read(a), read(b)); try { (function () { 'use strict'; a.value = 1; })(); } catch (e) { console.log(e.name); }
// Too few and too many arguments, `arguments`, `this` of sloppy and strict functions.
function many(p, q, r) { return [p, q, r, arguments.length]; }
for (let i = 0; i < 3; i++) console.log(many(), many(1), many(1, 2, 3, 4));
function sloppy() { return this === globalThis; } function strict() { 'use strict'; return this; }
for (let i = 0; i < 3; i++) console.log(sloppy(), strict(), sloppy.call(1), strict.call(1), { sloppy, strict }.strict() !== undefined);
// Functions of other contexts through the same place, and ours called from theirs.
const context = vm.createContext({ call, ours: (x) => [x, typeof process] });
const theirs = vm.runInContext('(x) => [x, typeof process, call(ours, 1), call((y) => typeof process + y, 2)]', context);
for (let i = 0; i < 3; i++) console.log(call((x) => [x, typeof process], i), call(theirs, i), call((x) => typeof process, i));
// Code made while running, called from the same place.
for (let i = 0; i < 3; i++) console.log(call(new Function('a', 'b', `return [a, b, ${i}]`), 1, 2), call(eval(`(a) => a + ${i}`), 1));
// No room left, and going on after it.
let depth = 0; const deep = () => { depth++; deep(); };
for (let i = 0; i < 2; i++) { depth = 0; try { deep(); } catch (e) { console.log(e instanceof RangeError, e.message, depth > 1000); } }
console.log(call((x) => x, 'after'));
// Generators and async functions between plain calls.
function* g(x) { yield call((y) => y + 1, x); yield call(function () { return this === globalThis; }); }
console.log([...g(1)], [...g(2)]);
(async () => { for (let i = 0; i < 3; i++) console.log(await call(async (x) => { await null; return x + i; }, 10)); })();
