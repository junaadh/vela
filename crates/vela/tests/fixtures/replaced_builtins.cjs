'use strict';
// Built-ins do their work whatever a program puts in place of others: each is run with every
// other method replaced, and tells which of them it asked for.
const { apply, ownKeys, defineProperty, getOwnPropertyDescriptor, getPrototypeOf } = Reflect;
let asked;
const holders = { Object, Array, String, Number, Symbol, BigInt, Math, JSON, Reflect, Map, Set, WeakMap, WeakSet, RegExp, Date, ArrayBuffer, Function };
for (const name of ownKeys(holders)) if (holders[name].prototype) holders[name + '.prototype'] = holders[name].prototype;
holders.TypedArray = getPrototypeOf(Uint8Array);
class Numbers extends Array {}
const proxy = new Proxy({ a: 1, b: 2 }, { ownKeys: () => ['b', 'a'] });
const runs = {
  'Object.defineProperties': () => Object.defineProperties({}, { a: { value: 1, enumerable: true } }),
  'Object.create': () => Object.create({}, { a: { value: 1, enumerable: true } }),
  'Object.keys': () => Object.keys(proxy),
  'Object.groupBy': () => Object.groupBy([1, 2, 3], (n) => n % 2),
  'Map.groupBy': () => Map.groupBy([1, 2, 3], (n) => n % 2).size,
  'Object.freeze': () => Object.freeze(new Proxy({ a: 1 }, {})),
  'Reflect.getOwnPropertyDescriptor': () => Reflect.getOwnPropertyDescriptor([7], { toString: () => '0' }),
  'Reflect.getPrototypeOf': () => Reflect.getPrototypeOf(new Proxy([], {})) === Array.prototype,
  'Reflect.isExtensible': () => [Reflect.isExtensible({}), Reflect.isExtensible(new Proxy({}, {}))],
  'Reflect.construct': () => Reflect.construct(function (n) { this.n = n; }, [1], class {}),
  'new of a proxy': () => new (new Proxy(function (n) { this.n = n; }, {}))(1),
  'new of a bound function': () => new (function (a, b) { this.sum = a + b; }.bind(null, 1))(2),
  'a class of arrays': () => [new Numbers(1, 2), new Numbers(1, 2) instanceof Numbers],
  'an array pattern': () => { const [first, ...rest] = [1, 2, 3]; return [first, rest]; },
  'a pattern of a Set': () => { const [first, ...rest] = new Set([1, 2, 3]); return [first, rest]; },
  'a pattern of a string': () => { const [first, ...rest] = 'abc'; return [first, rest]; },
  'rest in a parameter': () => (([first, ...rest]) => [first, rest])([1, , 3]),
  'for in': () => { const keys = []; for (const key in proxy) keys[keys.length] = key; return keys; },
  'a symbol as a weak key': () => new WeakMap().set(Symbol.iterator, 1).get(Symbol.iterator),
  'Number.isSafeInteger': () => [Number.isSafeInteger(5), Number.isSafeInteger(2 ** 53), Number.isSafeInteger(1.5)],
  'JSON.stringify': () => JSON.stringify({ get a() { return [1, { b: 2 }]; } }, null, 1),
  'JSON.parse with a reviver': () => JSON.parse('{"a":[1,2],"b":-0}', (key, value) => value),
  'JSON.parse of what is not JSON': () => { try { JSON.parse('{a'); } catch (error) { return error.name; } },
  'escape and unescape': () => [escape('é€ a'), unescape('%u20ac%E9%u12'), unescape('%uD83D%uDE00')],
  'decodeURIComponent': () => [decodeURIComponent('%C3%A9%2F%F0%9F%98%80'), encodeURIComponent('é/😀')],
  'String.prototype.split': () => 'a1b'.split(/\d/),
  'String.prototype.replace': () => 'abc'.replace(/(?<x>b)(c)/, '$<x>-$2-$01-$12'),
  'String.prototype.search': () => 'abc'.search(/c/),
  'RegExp.escape': () => RegExp.escape('a.b-\u{2028}é'),
  'Date': () => [new Date(0).toISOString(), new Date(Date.UTC(2020, 1, 31)).setUTCMonth(3), typeof new Date(0).toString()],
  'a resizable ArrayBuffer': () => [new ArrayBuffer(8, { maxByteLength: 16 }).resizable, new ArrayBuffer(8).maxByteLength],
  'DataView': () => new DataView(new ArrayBuffer(8, { maxByteLength: 16 }), 2).byteLength,
  'Uint8Array.fromHex': () => Uint8Array.fromHex('01ff'),
  'BigInt.prototype.toLocaleString': () => (-1234567n).toLocaleString(),
  'indirect eval': () => (0, eval)('var made = 1; made + 1'),
};
class Species extends Uint8Array { static get [Symbol.species]() { return Uint16Array; } }
runs['a copy of a typed array is of its own kind'] = () => {
  const from = new Species([3, 1, 2]);
  return [from.toSorted(), from.with(0, 9), from.toReversed(), from.map((n) => n)];
};
for (const name of ownKeys(holders)) for (const key of ownKeys(holders[name])) {
  const held = getOwnPropertyDescriptor(holders[name], key);
  if (key === 'constructor' || key === 'prototype' || typeof held.value !== 'function' || !held.configurable) continue;
  // A method, as they are.
  const { method } = { method(...args) { if (asked !== undefined) asked[asked.length] = name + '.' + (typeof key === 'symbol' ? 'symbol' : key); return apply(held.value, this, args); } };
  defineProperty(holders[name], key, { ...held, value: method });
}
for (const name of ownKeys(runs)) {
  asked = [];
  const made = runs[name]();
  const by = asked;
  asked = undefined;
  console.log(name, made, by);
}
(async function () {
  const seen = [];
  async function* counted() { yield 1; yield* [2, 3]; }
  asked = [];
  for await (const n of counted()) seen[seen.length] = n;
  const by = asked;
  asked = undefined;
  console.log('an async generator', seen, by.includes('Array.prototype.shift'));
})();
