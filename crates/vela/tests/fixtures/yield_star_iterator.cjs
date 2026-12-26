
// yield* reads Symbol.iterator once, calls it once, and wants an object.
let reads = 0, calls = 0;
const inner = { get [Symbol.iterator]() { reads++; return function () { calls++; let i = 0; return { next: () => ({ done: i++ > 0, value: i }) }; }; } };
const g = (function* () { return yield* inner; })();
console.log(g.next(), g.next(), reads, calls);
for (const bad of [undefined, null, 5, true, 'x'.length, {}, { [Symbol.iterator]: 1 }, { [Symbol.iterator]: () => 1 }, { [Symbol.iterator]: () => null }, Symbol(), 1n, function () {}]) {
  try { (function* () { yield* bad; })().next(); console.log('no throw'); }
  catch (e) { console.log(e.constructor.name, e.message.startsWith('Result of') ? e.message : e.message.replace(/^.* is not iterable.*$/, 'not iterable')); }
}
console.log([...(function* () { yield* 'ab'; yield* [1, 2]; yield* new Set([3]); yield* (function* () { yield 4; })(); })()]);
const own = (function* () { yield 1; })();
own[Symbol.iterator] = () => ({ next: () => ({ done: true, value: 'replaced' }) });
console.log((function* () { return yield* own; })().next());
