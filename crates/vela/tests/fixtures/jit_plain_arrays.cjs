// Elements and lengths of arrays that the second compiler's code reads and writes itself, and
// arrays that are more than it does.
const say = (name, value) => console.log(name, typeof value === 'object' ? JSON.stringify(value) : String(value));
function run(name, f, usual, ...odd) {
  const once = make => { try { say(name, f(...make())); } catch (e) { say(name, e.constructor.name); } };
  for (let i = 0; i < 3000; i++) f(...usual());
  for (const make of odd) { once(make); once(make); for (let i = 0; i < 200; i++) f(...usual()); once(make); }
  for (let i = 0; i < 3000; i++) f(...usual());
  for (const make of odd) once(make);
}
const range = n => Array.from({ length: n }, (_, i) => i);
const usual = range(100);
const odd = [
  () => [[]], () => [[1.5, -0, NaN]], () => [['a', 'b']], () => [[1, , 3]], () => [new Array(5)],
  () => { const a = range(5); a[100000] = 1; return [a]; },
  () => [Object.freeze(range(5))], () => { const a = range(5); Object.defineProperty(a, 2, { get() { return 40; }, set(v) { say('set', v); } }); return [a]; },
  () => { const a = range(5); Object.defineProperty(a, 1, { value: 9, writable: false }); return [a]; },
  () => [new Proxy(range(3), { get(t, k) { return k === 'length' ? 3 : 7; } })], () => ['text'], () => [{ length: 2, 0: 5, 1: 6 }], () => [new Uint8Array([1, 2])],
  () => [Object.preventExtensions(range(3))],
];
function sum(a) { let s = 0; for (let i = 0; i < a.length; i++) s += a[i]; return [s, a.length]; }
run('sum', sum, () => [usual], ...odd);
function past(a) { let s = 0, missing = 0; for (let i = -2; i < 12; i++) { const v = a[i]; if (v === undefined) missing++; else s = s + v; } return [s, missing]; }
run('past', past, () => [usual], ...odd);
function write(a) { for (let i = 0; i < a.length; i++) a[i] = i * 2; return [a[0], a[1], a[2], a.length]; }
run('write', write, () => [range(20)], ...odd);
function strict(a) { 'use strict'; for (let i = 0; i < a.length; i++) a[i] = i * 2; return [a[0], a[1], a[2], a.length]; }
run('strict', strict, () => [range(20)], ...odd);
function grow(a, n) { for (let i = 0; i < n; i++) a[a.length] = i; return [a.length, a[a.length - 1]]; }
run('grow', grow, () => [[], 10], () => [Object.preventExtensions([1]), 3], () => [Object.freeze([1]), 3], () => [new Array(3), 2]);
// What the prototype has where an array has nothing.
Array.prototype[7] = 'proto';
run('proto', a => [a[7], a.length], () => [range(20)], () => [[1]], () => [[]]);
run('protoGrow', grow, () => [[], 5], () => [[], 12]);
delete Array.prototype[7];
