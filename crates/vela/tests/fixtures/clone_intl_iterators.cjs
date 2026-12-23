'use strict';
const out = (label, f) => {
  try { console.log(label, JSON.stringify(f())); }
  catch (e) { console.log(label, 'throws', e.name, e.message); }
};
const tag = (v) => {
  try { return Object.prototype.toString.call(v); }
  catch (e) { return 'tag throws ' + e.name + ' ' + e.message; }
};

const intl = [
  ['NumberFormat', () => new Intl.NumberFormat()],
  ['DateTimeFormat', () => new Intl.DateTimeFormat()],
  ['Collator', () => new Intl.Collator()],
  ['PluralRules', () => new Intl.PluralRules()],
  ['RelativeTimeFormat', () => new Intl.RelativeTimeFormat()],
  ['ListFormat', () => new Intl.ListFormat()],
  ['DisplayNames', () => new Intl.DisplayNames('en', { type: 'language' })],
  ['Locale', () => new Intl.Locale('en')],
  ['Segmenter', () => new Intl.Segmenter()],
  ['DurationFormat', () => new Intl.DurationFormat()],
];
for (const [name, make] of intl) {
  const v = make();
  console.log('intl tag', name, tag(v), v.constructor && v.constructor.name);
  out('intl clone ' + name, () => structuredClone(v));
}
class NF extends Intl.NumberFormat {}
out('intl subclass NumberFormat', () => structuredClone(new NF()));
out('intl inherit NumberFormat', () => structuredClone(Object.create(new Intl.NumberFormat())));

const iters = [
  ['array values', () => [1].values()],
  ['array keys', () => [1].keys()],
  ['array entries', () => [1].entries()],
  ['typed values', () => new Uint8Array([1]).values()],
  ['string', () => 'a'[Symbol.iterator]()],
  ['map keys', () => new Map().keys()],
  ['map values', () => new Map().values()],
  ['map entries', () => new Map().entries()],
  ['set values', () => new Set().values()],
  ['set keys', () => new Set().keys()],
  ['set entries', () => new Set().entries()],
  ['regexp string', () => 'a'.matchAll(/a/g)],
  ['helper map', () => [1].values().map((x) => x)],
  ['helper filter', () => [1].values().filter(() => true)],
  ['helper take', () => [1].values().take(1)],
  ['helper drop', () => [1].values().drop(0)],
  ['helper flatMap', () => [1].values().flatMap((x) => [x])],
  ['helper concat', () => Iterator.concat([1].values())],
  ['iterator from', () => Iterator.from([1].values())],
  ['iterator from plain', () => Iterator.from({ next() { return { done: true }; } })],
  ['generator', () => (function* () {})()],
  ['async generator', () => (async function* () {})()],
  ['segment iterator', () => new Intl.Segmenter().segment('a')[Symbol.iterator]()],
];
for (const [name, make] of iters) {
  const v = make();
  console.log('iter tag', name, tag(v), v && v.constructor && v.constructor.name);
  out('iter clone ' + name, () => structuredClone(v));
}

out('class throwing tag', () => {
  class T { a = 1; get [Symbol.toStringTag]() { throw new Error('read'); } }
  return structuredClone(new T());
});
out('plain throwing tag', () => {
  const o = { a: 1 };
  Object.defineProperty(o, Symbol.toStringTag, { get() { throw new Error('read'); } });
  return structuredClone(o);
});
out('arguments throwing tag', () => structuredClone((function () { return arguments; })(1)));
