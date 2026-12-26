// Object.prototype.toString of every kind of value: the fixed texts, a tag's own, and
// that they compare and concatenate as any string.
const toString = Object.prototype.toString;
const args = (function () { return arguments; })(1);
const tagged = (value, tag) => Object.defineProperty(value, Symbol.toStringTag, { value: tag, configurable: true });
const values = [
  undefined, null, true, 1, -0, 'a', '', Symbol('s'), 1n, {}, [], [1, 2], function () {}, () => 1, class A {},
  async () => 1, function* () {}, new String('a'), new Number(1), new Boolean(false), Object(Symbol('s')), Object(1n),
  new Error('e'), new TypeError('t'), /a/, new Date(0), args, new Map(), new Set(), new WeakMap(), Promise.resolve(),
  Math, JSON, new Int8Array(1), new ArrayBuffer(1), new Proxy([], {}), new Proxy({}, {}), new Proxy(function () {}, {}),
  Array.prototype, Object.create(null), Object.create(Array.prototype), tagged([], 'T'), tagged([], 1),
  tagged({}, 'Array'), tagged({}, undefined), tagged({}, ''), tagged(function () {}, 'F'), tagged(function () {}, {}),
  tagged(new Date(0), null), class extends Array {}.of(1), new (class extends Error {})(),
];
for (let round = 0; round < 3; round++) {
  console.log(values.map((value) => toString.call(value)).join('\n'));
}
const array = toString.call([]);
console.log(array === '[object Array]', array + '!', array.length, array.slice(8, -1), typeof array);
console.log(toString.call([]) === toString.call([1]), toString.call({}) === '[object Object]');
const keys = { [array]: 1 };
console.log(keys['[object Array]'], new Set([array, toString.call([2])]).size, eval('toString.call([])'));
Array.prototype[Symbol.toStringTag] = 'Mine';
console.log(toString.call([]));
delete Array.prototype[Symbol.toStringTag];
console.log(toString.call([]), String([1, [2]]), new Function('return Object.prototype.toString.call([])')());
