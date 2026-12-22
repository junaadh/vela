'use strict';
const out = [];
const log = (...xs) => out.push(xs.map((x) => typeof x === 'string' ? x : JSON.stringify(x)).join(' '));

// The values each callback sees, and what each method gives.
const a = [1, 2, 3, 4];
log(a.map((x, i, arr) => x * i + arr.length));
log(a.filter((x) => x % 2 === 0), a.some((x) => x > 3), a.every((x) => x > 0));
log(a.find((x) => x > 2), a.findIndex((x) => x > 2), a.find((x) => x > 9), a.findIndex((x) => x > 9));
log(a.reduce((p, x) => p + x, 10), [5].reduce((p, x) => p + x, 1), [].reduce((p, x) => p + x, 7));
let seen = [];
a.forEach(function (x) { seen.push(this.k + x); }, { k: 100 });
log(seen);

// Holes are skipped, except by find and findIndex; map keeps them.
const holes = [1, , 3];
seen = [];
holes.forEach((x, i) => seen.push(i));
log(seen, holes.map((x) => x * 2).length, 1 in holes.map((x) => x * 2));
seen = [];
holes.find((x, i) => { seen.push(i); return false; });
log(seen);

// The length is read once; elements deleted before their turn are skipped.
const grow = [1, 2, 3];
seen = [];
grow.forEach((x) => { seen.push(x); grow.push(x * 10); });
log(seen, grow.length);
const shrink = [1, 2, 3, 4];
seen = [];
shrink.forEach((x, i) => { seen.push(x); if (i === 0) delete shrink[2]; });
log(seen);
const changed = [1, 2, 3];
log(changed.map((x, i) => { if (i === 0) changed[1] = 20; return x; }));

// A hole the prototype fills.
Array.prototype[1] = 'proto';
log([0, , 2].map((x) => x));
delete Array.prototype[1];

// Nested loops, and early exits.
log([1, 2].map((x) => [10, 20].map((y) => x + y)));
seen = [];
log([1, 2, 3, 4].some((x) => { seen.push(x); return x === 2; }), seen);
seen = [];
log([1, 2, 3].every((x) => { seen.push(x); return x < 2; }), seen);

// Callbacks of every kind.
log([1, 2].map(String), [1, 2].map(Math.sqrt), ['1', '2', '3'].map(Number));
function* gen() {}
log([1].map(gen).length);
log([1, 2].map((x, ...rest) => rest.length));
log([1, 2].map(function () { return arguments.length; }));
const bound = function (x) { return this.base + x; }.bind({ base: 5 });
log([1, 2].map(bound));
class K { m(x) { return x + 1; } }
log([1, 2].map(new K().m));
let total = 0;
for (let i = 0; i < 3; i++) [1, 2].forEach((x) => { total += x * i; });
log(total);

// Errors: what is thrown, where, and the frames.
try {
  [1, 2, 3].forEach((x) => { if (x === 2) throw new TypeError('two'); });
} catch (e) {
  log(e.name, e.message);
}
function viaMap() {
  return [1].map(function inner() { throw new Error('x'); });
}
try {
  viaMap();
} catch (e) {
  log(e.stack.split('\n').slice(1, 3).map((line) => line.trim().split(' (')[0]));
}
try {
  [1].map(5);
} catch (e) {
  log(e.constructor.name);
}
try {
  [].reduce((p, x) => p + x);
} catch (e) {
  log(e.constructor.name);
}

// A callback that loops itself and one that is a method of an array subclass.
class Mine extends Array {}
const m = Mine.from([1, 2, 3]);
log(m.map((x) => x * 2) instanceof Mine, m.filter((x) => x > 1).length);
log(Array.from({ length: 5 }, (_, i) => i).reduce((p, x) => p + x));

// Async callbacks run to their first await in order.
const order = [];
const done = [1, 2].map(async (x) => { order.push('start' + x); await null; order.push('end' + x); return x; });
log(order, done.length, done[0] instanceof Promise);
module.exports = out.join('\n');
