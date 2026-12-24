'use strict';
// Built-ins made by `new`, and collections nothing was put in yet.
const v8 = require('node:v8');
const util = require('node:util');
const show = (name, make) => {
  try {
    console.log(name, make());
  } catch (error) {
    console.log(name, error.name + ': ' + error.message);
  }
};

const each = (value) => {
  const seen = [];
  value.forEach((item, key, whole) => seen.push([item, key, whole === value]));
  return seen;
};
for (const make of [() => new Map(), () => new Set(), () => new Map(null), () => new Set(undefined), () => new Map([]), () => new Set('')]) {
  show('inspect', () => util.inspect(make(), { showHidden: true }));
  show('size', () => make().size);
  show('has', () => [make().has(1), make().delete(1), make().clear()]);
  show('each', () => each(make()));
  show('spread', () => [[...make()], [...make().keys()], [...make().values()], [...make().entries()]]);
  show('clone', () => structuredClone(make()));
  show('serialize', () => v8.deserialize(v8.serialize(make())));
  show('serialized', () => v8.serialize(make()).toString('hex'));
  show('shared', () => {
    const one = make();
    const [a, b] = structuredClone([one, one]);
    return [a === b, a];
  });
  show('json', () => JSON.stringify(make()));
  show('types', () => [util.types.isMap(make()), util.types.isSet(make()), Object.prototype.toString.call(make())]);
  show('keys', () => [Reflect.ownKeys(make()), Object.isExtensible(make())]);
  show('equal', () => util.isDeepStrictEqual(make(), make()));
}
show('get', () => new Map().get(1));
show('getOrInsert', () => { const m = new Map(); return [m.getOrInsert(1, 2), m.getOrInsertComputed(3, (k) => k * 2), m]; });

// Iterators made before the first entry see it.
{
  const map = new Map();
  const set = new Set();
  const iterators = [map.entries(), map.keys(), map[Symbol.iterator](), set.values(), set.entries()];
  // Showing one that is at its end finishes it.
  const shown = [map.entries(), set.values()];
  console.log(shown);
  map.set(-0, 'zero').set(NaN, 'nan');
  set.add(-0).add(NaN).add(0);
  console.log(iterators.map((iterator) => [...iterator]), Object.is([...set][0], 0), map.get(NaN));
  console.log(shown.map((iterator) => [...iterator]));
  const late = new Set();
  const seen = [];
  late.add(1);
  for (const item of late) {
    seen.push(item);
    if (item < 20) late.add(item + 1);
    if (item % 3 === 0) late.delete(item);
  }
  console.log(seen.length, late.size, [...late].join());
}

// Frozen objects still take entries.
{
  const map = Object.freeze(new Map());
  const set = Object.freeze(new Set());
  map.set('a', 1);
  set.add('b');
  console.log(map, set);
  const extra = Object.assign(new Map(), { note: 1 });
  extra.set(1, extra.size);
  console.log(extra);
}

// Copies of empty ones are their own.
{
  const from = new Map();
  const copy = new Map(from);
  const set = new Set();
  const other = new Set(set);
  copy.set(1, 1);
  other.add(1);
  console.log(from, copy, set, other);
  const cloned = structuredClone(from);
  cloned.set(2, 2);
  from.set(3, 3);
  console.log(from, cloned);
}

for (const method of ['union', 'intersection', 'difference', 'symmetricDifference', 'isSubsetOf', 'isSupersetOf', 'isDisjointFrom']) {
  const one = new Set([1, 2]);
  show(method, () => [new Set()[method](new Set()), new Set()[method](one), one[method](new Set()), one[method](new Map([[2, 3]]))]);
}
show('groupBy', () => [Map.groupBy([], (x) => x), Map.groupBy([1, 2, 3, 4, 5], (x) => x % 2)]);

// Subclasses and other ways to construct.
{
  class Named extends Map {
    constructor(name, items) {
      super(items);
      this.name = name;
    }
    set(key, value) {
      return super.set(key, value + '!');
    }
  }
  class Bare extends Set {}
  const named = new Named('n', [[1, 'a']]);
  const empty = new Named('e');
  empty.set(1, 'b');
  console.log(named, empty, new Bare(), new Bare([1]), new Bare() instanceof Set);
  console.log(Reflect.construct(Map, [], Named) instanceof Named, Reflect.construct(Set, [], Object) instanceof Set);
  show('no add', () => Reflect.construct(Set, [[1]], Object));
  const made = Object.create(new Map());
  show('inherits', () => made.size);
  show('proxied', () => new Proxy(new Map(), {}).size);
}
for (const [name, make] of Object.entries({
  Map: () => Map(), Set: () => Set(), WeakMap: () => WeakMap(), Promise: () => Promise(),
  number: () => new Map(5), odd: () => new Map([1]), text: () => new Set(5), weak: () => new WeakSet([1]),
  weakKey: () => new WeakMap().set(1, 1), receiver: () => Map.prototype.get.call(new Set(), 1),
  ref: () => new WeakRef(1), regexp: () => new RegExp('('), array: () => new Array(-1), view: () => new Uint8Array(-1),
  date: () => new Date(NaN).toISOString(), symbol: () => new Symbol(), proxy: () => new Proxy(1, {}),
})) show(name, make);

// What an iterable throws, and what is closed.
{
  const log = [];
  const items = (bad) => ({
    [Symbol.iterator]: () => ({
      next: () => (log.push('next'), { done: false, value: bad }),
      return: () => (log.push('return'), {}),
    }),
  });
  show('closes', () => new Map(items(1)));
  const add = Set.prototype.add;
  Set.prototype.add = function (value) {
    log.push('add ' + value);
    if (value === 2) throw new RangeError('two');
    return add.call(this, value);
  };
  show('patched', () => new Set([1, 2, 3]));
  show('patched empty', () => new Set());
  Set.prototype.add = add;
  console.log(log.join());
}

// In a loop, with the results used at once and kept.
{
  const kept = [];
  let total = 0;
  for (let i = 0; i < 60000; i++) {
    const map = new Map();
    const set = new Set();
    if (i % 3 === 0) map.set(i, { i }).set('k' + i, i);
    if (i % 5 === 0) set.add('s' + i);
    total += map.size + set.size + new Date(i).getTime() % 2;
    if (i % 6000 === 0) kept.push(map, set, new WeakMap([[map, i]]).get(map));
  }
  console.log(total, kept);
  const large = new Map();
  for (let i = 0; i < 1000; i++) large.set('key' + i, i);
  for (let i = 0; i < 1000; i += 2) large.delete('key' + i);
  for (let i = 0; i < 1000; i += 4) large.set('key' + i, -i);
  console.log(large.size, [...large].slice(498, 503), large.get('key999'), large.get('key4'), large.get('key2'));
}

// Where a constructor that throws was called.
function make(iterable) {
  return new Map(
    iterable,
  );
}
try {
  make([1]);
} catch (error) {
  console.log(error.stack.split('\n').slice(0, 3).map((line) => line.replace(/\(.*[\\/]/, '(')).join('\n'));
}
