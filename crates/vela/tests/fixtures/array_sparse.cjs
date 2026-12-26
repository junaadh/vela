// Arrays with few elements for their length, and lengths up to 2^32 - 1.
const util = require('node:util');
const v8 = require('node:v8');
const own = (a) => Object.keys(a).join() + '|' + a.length;
const attempt = (run) => { try { return run(); } catch (error) { return error.name + ': ' + error.message; } };
const far = () => { const a = []; a[1e9] = 'far'; a[3] = 'c'; a.named = 1; a[1] = undefined; a[5e8] = 'm'; return a; };
const near = () => { const a = [2, , 1]; a[9000] = 'z'; a[5000] = 'y'; return a; };
const show = (name, value) => console.log(name, value);

show('far', far());
show('keys', own(far()));
show('entries', JSON.stringify(Object.entries(far())));
show('all', Reflect.ownKeys(far()).join());
{ const keys = []; for (const key in far()) keys.push(key); show('for-in', keys.join()); }
{ const a = far(), keys = []; for (const key in a) { keys.push(key); if (key === '1') { delete a[5e8]; a[7] = 1; } } show('for-in, changed', keys.join()); }
{ const a = far(); show('in', [3 in a, 1 in a, 4 in a, '1000000000' in a, 1e9 + 1 in a, a.hasOwnProperty(5e8), a[4], a[5e8], a['3'], a.at(-1)].join()); }

const edges = [];
edges[4294967294] = 'last';
edges[4294967295] = 'no index';
show('edges', [own(edges), attempt(() => edges.push(1)), edges[4294967295], edges.length].join());
edges.length = 4294967294;
show('push', [edges.push('x'), attempt(() => edges.push('y', 'z')), own(edges)].join());
for (const code of ['new Array(4294967296)', '[].length = -1', 'a.concat([1])', 'a.length = 4294967296', 'a.toReversed.call({ length: 2 ** 32 })']) {
  show(code, attempt(() => { const a = []; a.length = 4294967295; return own(Object(new Function('a', 'return ' + code)(a))); }));
}

{ const a = far(); a.length = 5; show('shorter', own(a)); a.length = 0; a.push(1, 2); show('empty', own(a)); }
{ const a = new Array(1e8); a[5] = 1; show('new Array', own(a) + a.indexOf(1)); }
{ const a = far(); delete a[1e9]; delete a[4]; show('delete', own(a)); }
{ const a = []; for (let i = 20000; i >= 0; i--) a[i] = i; show('filled from the end', a.length + ' ' + a.reduce((x, y) => x + y) + ' ' + a.indexOf(777)); }
{ const a = []; for (let i = 0; i < 1000; i++) a[i * 4e6] = { i }; for (let i = 0; i < 2e5; i++) ({ i: [i] }); let sum = 0; for (const key in a) sum += a[key].i; show('kept', a.length + ' ' + sum); }

{ const a = near(); show('sort', own(a.sort()) + a.slice(0, 5)); }
{ const a = near(); show('sort by', own(a.sort((x, y) => (x < y ? 1 : -1)))); }
{ const a = near(); a[7] = undefined; show('sort undefined', own(a.sort())); }
{ const a = near(); show('shift', a.shift() + own(a)); show('unshift', a.unshift('p', 'q') + own(a)); show('pop', a.pop() + own(a)); }
{ const a = near(); show('splice', own(a.splice(1, 5000, 'new')) + ' ' + own(a)); show('splice end', own(a.splice(-10)) + ' ' + own(a)); }
{ const a = near(); show('reverse', own(a.reverse())); show('concat', own(a.concat([1, , 2], a))); show('slice', own(a.slice(2, 5000))); }
{ const a = near(); show('copyWithin', own(a.copyWithin(1, 4999, 5003))); show('fill', own(a.fill(0, 8990, 9010)).slice(-30)); }
{ const a = near(), seen = []; a.forEach((x, i) => { seen.push(i); if (i === 0) { a[100] = 'n'; delete a[5000]; } }); show('forEach', seen.join()); }
{ const a = near(); show('map', own(a.map((x) => x)) + ' ' + own(a.filter(() => true)) + ' ' + own(a.flat()) + ' ' + own(a.flatMap((x) => [x, x]))); }
{ const a = near(); show('reduce', a.reduce((x, y) => x + y) + ' ' + a.reduceRight((x, y) => x + y) + ' ' + a.some((x) => x === 'y') + ' ' + a.every((x) => x)); }
{ const a = near(); show('search', [a.indexOf('z'), a.lastIndexOf(1), a.includes(undefined), a.indexOf(undefined), a.findIndex((x) => x === undefined), a.findLastIndex((x) => x === 1)].join()); }
{ const a = near(); show('copies', [own(a.toSorted()).length, own(a.toReversed()).length, own(a.toSpliced(1, 2)).length, own(a.with(3, 1)).length].join()); }

const count = (...given) => given.length;
{ const a = near(); show('spread', [[...a].length, count(...a), count.apply(null, a), own([...a]).length, Math.max(...a.slice(0, 2000))].join()); }
{ const [x, y, z, ...rest] = near(); show('pattern', [x, y, z, own(rest)].join()); const { length, 5000: five, ...others } = near(); show('object pattern', length + five + JSON.stringify(others)); }
{ const iterator = far().entries(); iterator.next(); show('iterator', JSON.stringify([iterator.next(), iterator.next(), far().keys().next(), far().values().next()])); }
{ let n = 0; for (const x of near()) if (x === undefined) n++; show('for-of', n); }
{ const a = near(); show('text', [JSON.stringify(a).length, String(a).length, a.join('').length, JSON.stringify({ a: near() }, null, 1).length, String([a, 1]).length].join()); }
show('assign', JSON.stringify([Object.assign({}, near()), { ...near() }]) + own(Object.assign([], near())) + own(Array.from(near())).length);

for (const make of [far, near]) {
  const a = make();
  a.push({ deep: a });
  show('clone', util.inspect(structuredClone(a)));
  const bytes = v8.serialize(a);
  show('serialize', bytes.toString('hex') + own(v8.deserialize(bytes)));
}

'use strict';
const strictly = (code, a) => attempt(() => new Function('a', '"use strict"; return ' + code)(a));
for (const restrict of ['preventExtensions', 'seal', 'freeze']) {
  const a = Object[restrict](near());
  show(restrict, ['a.push(1)', 'a[0] = 5', 'a[1] = 5', 'a[9000] = 5', 'a[1e6] = 5', 'delete a[5000]', 'a.length = 6000', 'a.length = 3', 'a.pop()', 'a.length = 20000', 'a.shift()', 'a.sort()'].map((code) => strictly(code, a)).join('\n') + own(a) + Object.isSealed(a) + Object.isFrozen(a));
}
{
  const a = near();
  Object.defineProperty(a, 7000, { get: () => 'got', enumerable: true, configurable: true });
  Object.defineProperty(a, 1e6, { value: 'fixed', enumerable: false });
  show('described', [own(a), a[7000], a[1e6], strictly('a[1000000] = 1', a), strictly('a[7000] = 1', a), strictly('a.length = 0', a), own(a), JSON.stringify(Object.getOwnPropertyDescriptors(a))].join());
  const seen = [];
  a.forEach((x, i) => seen.push(i + ':' + x));
  a.reduceRight((_, x, i) => seen.push(i + ':' + x), 0);
  show('described, seen', seen.join() + own(structuredClone(a)) + JSON.stringify([...a].filter((x) => x)));
  Object.defineProperty(a, 7000, { value: 'plain', writable: true });
  a[7000] += '!';
  show('plain again', a[7000] + own(a));
}
{
  const a = [1, 2, 3];
  Object.defineProperty(a, 'length', { writable: false });
  show('fixed length', strictly('a[5000] = 1', a) + strictly('a.push(1)', a) + own(a));
  const b = near();
  Object.defineProperty(b, 'length', { value: 5001, writable: false });
  show('fixed later', strictly('a[6000] = 1', b) + strictly('a.length = 1', b) + strictly('a[4000] = 1', b) + own(b));
  const c = [1, 2, 3];
  Object.defineProperty(c, 2, { configurable: false });
  show('fixed element', strictly('a.length = 0', c) + strictly('a.pop()', c) + own(c));
}
{
  class Kind extends Array {}
  const a = new Kind();
  a[1e6] = 'k';
  show('subclass', util.inspect(a) + own(a.map((x) => x + x)) + own(a.slice(999999)));
  const o = Object.create(far());
  show('as prototype', [o.length, o[5e8], 5e8 in o, 6 in o, (o[3] = 'mine', own(o))].join());
}
{
  const a = near();
  Array.prototype[4000] = 'up';
  show('inherited', [a[4000], 4000 in a, a.indexOf('up'), own(a.slice(3999, 4002)), a.map((x) => x)[4000], strictly('a[4000] = 1', a)].join());
  delete Array.prototype[4000];
}
{
  // Appended to until enough of it is there for slots again.
  const a = [];
  a[2000] = 2000;
  const lost = [];
  for (let i = 2001; i < 4000; i++) {
    a[i] = i;
    if (a[i] !== i || a.length !== i + 1) lost.push(i);
  }
  const b = [];
  b[2000] = 2000;
  while (b.length < 4000) b.push(b.length);
  const filled = (list) => [list.length, list.reduce((n, x, i) => n + (x === i), 0), 1999 in list, list[2666], list[3999]].join();
  show('filled at the end', [lost.length, filled(a), filled(b)].join('|'));
}
