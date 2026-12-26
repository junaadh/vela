'use strict';
// matchAll taken whole, by spread, Array.from and a pattern's rest.
const show = (value) => console.log(JSON.stringify(value));
const tried = (work) => {
  try { show(work()); } catch (error) { show([error.name, error.message]); }
};
const full = (m) => [Array.from(m), m.index, m.input.length, m.groups ? Object.entries(m.groups) : null, m.indices ? Array.from(m.indices) : null];
const text = 'a1 b2 c3 \u{1f600} d4';
const all = (re, s = text) => {
  const it = () => s.matchAll(re);
  const spread = [...it()].map(full);
  const from = Array.from(it()).map(full);
  const [first, ...rest] = it();
  const [a, b] = it();
  const used = it();
  const once = [...used].length;
  return [spread, JSON.stringify(from) === JSON.stringify(spread), first && full(first), rest.length, a && a[0], b && b[0], once, [...used].length, used.next(), re.lastIndex];
};
for (const re of [/\d/g, /(\w)(\d)/g, /(?<l>[a-z])(?<d>\d)/g, /x/g, /(?:)/g, /(?:)/gu, /a*/g, /\d/gd, /\d/gy, /[a-z]\d /giy, /./gs]) tried(() => all(re));
for (const [re, s] of [[/a*b/g, 'a'.repeat(200) + 'b' + 'a'.repeat(100)], [/o/g, 'o'.repeat(3000)]]) tried(() => [[...s.matchAll(re)].length, Array.from(s.matchAll(re)).length]);
tried(() => { const it = text.matchAll(/\d/g); it.next(); return [[...it].map((m) => m[0]), it.next()]; });
tried(() => { const it = text.matchAll(/\d/g); return [Array.from(it, (m) => m[0]), Array.from(it)]; });
tried(() => { class A extends Array {} const made = A.from(text.matchAll(/\d/g)); return [made.constructor.name, made.length]; });
tried(() => Array.from({ [Symbol.iterator]() { const it = text.matchAll(/\d/g); return it; } }).length);
tried(() => { const re = /\d/g; re.lastIndex = 4; const it = text.matchAll(re); re.lastIndex = 0; return [[...it].map((m) => m.index), re.lastIndex]; });
tried(() => [...RegExp.prototype[Symbol.matchAll].call(/\d/, text)].map((m) => m[0]));
tried(() => [RegExp.lastMatch, RegExp.$1, [...'xy'.matchAll(/(y)/g)].length, RegExp.lastMatch, RegExp.$1]);
// A collection is no iterator, having no `next`: its items are not taken for one. The
// engines word this differently.
for (const work of [() => Array.from({ [Symbol.iterator]() { return new Set([1]); } }), () => [...{ [Symbol.iterator]() { return new Map(); } }]]) {
  try { show(work()); } catch (error) { show(error.name); }
}
// What the program may have replaced, each on its own iterator and then for all.
const proto = Object.getPrototypeOf(''.matchAll(/x/g));
const iteratorProto = Object.getPrototypeOf(proto);
const next = proto.next;
const both = (it) => [[...it()].length, Array.from(it()).length];
const patched = (object, key, value, work) => {
  const before = Object.getOwnPropertyDescriptor(object, key);
  Object.defineProperty(object, key, { configurable: true, writable: true, value });
  try { tried(work); } finally { if (before) Object.defineProperty(object, key, before); else delete object[key]; }
};
const digits = () => text.matchAll(/\d/g);
let calls = 0;
patched(proto, 'next', function () { calls++; return next.call(this); }, () => [both(digits), calls]);
patched(proto, 'next', () => ({ done: true }), () => both(digits));
tried(() => { const it = digits(); it.next = () => ({ done: true }); return [...it]; });
tried(() => { const it = digits(); it.extra = 1; return [...it].length; });
patched(proto, Symbol.iterator, function () { return [9][Symbol.iterator](); }, () => [[...digits()], Array.from(digits())]);
patched(iteratorProto, 'return', function () { console.log('return'); return { done: true }; }, () => { const [a] = digits(); return [a[0], both(digits)]; });
patched(RegExp.prototype, 'exec', function () { calls++; return null; }, () => [both(digits), calls]);
tried(() => { const it = digits(); const exec = RegExp.prototype.exec; RegExp.prototype.exec = () => null; const none = [...it]; RegExp.prototype.exec = exec; return none; });
const species = Object.getOwnPropertyDescriptor(RegExp, Symbol.species);
Object.defineProperty(RegExp, Symbol.species, { configurable: true, get() { console.log('species'); return function (source, flags) { return new RegExp('[a-z]', flags); }; } });
tried(() => both(digits));
Object.defineProperty(RegExp, Symbol.species, species);
class R extends RegExp { exec(s) { console.log('exec'); return super.exec(s); } }
tried(() => [...'11'.matchAll(new R('1', 'g'))].length);
show(both(digits));
