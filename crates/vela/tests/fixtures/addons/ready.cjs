// Thread-safe functions that threads call, beside 3000 that nobody calls and that do not keep
// the program running; and the names of an object with a prototype. ready.txt is what Node prints.
'use strict';
const { threads, abort, idle, names } = require('./ready.node');

for (let i = 0; i < 3000; i++) idle(() => { throw new Error('nobody calls it'); });

const run = (start, ...rest) => new Promise((resolve) => {
  const got = [];
  start((value) => got.push(value), (waiting) => resolve([got, waiting]), ...rest);
});

(async () => {
  const [got, waiting] = await run(threads, 500);
  const counts = new Map();
  for (const value of got) counts.set(value, (counts.get(value) ?? 0) + 1);
  console.log(got.length, counts.size, [...counts.values()].every((count) => count === 3), waiting);
  console.log(...await run(abort));
  // Two at once: each has its own calls and its own end.
  const both = await Promise.all([run(threads, 40), run(threads, 60)]);
  console.log(...both.map(([calls]) => calls.length), both.map(([calls]) => Math.max(...calls)));

  const parent = { shared: 1, above: 2, 7: 0 };
  const child = Object.create(parent, { hidden: { value: 1 }, above: { value: 2 }, own: { value: 3, enumerable: true } });
  child.shared = child[3] = child[Symbol('s')] = 0;
  console.log(names(child), names([1, 2]), names({}));
  const large = names(Object.fromEntries(Array.from({ length: 5000 }, (_, i) => ['k' + i, i])));
  console.log(large.length, large[4999]);
})();
