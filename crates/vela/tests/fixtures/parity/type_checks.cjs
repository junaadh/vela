// The tests of `util.types` the VM answers from the value: every kind of value against each,
// wrappers and their prototypes, imitations, proxies and patched built-ins.
const { types } = require('util');
const out = [];
class MyDate extends Date {}
class MyMap extends Map {}
class MyError extends Error {}
function args() { return arguments; }
const revoked = Proxy.revocable(new Date(), {});
revoked.revoke();
const values = {
  undefined: undefined, null: null, number: 1, string: 's', boolean: true, symbol: Symbol('s'), bigint: 1n,
  object: {}, bare: Object.create(null), array: [], function: () => 1, class: class {},
  date: new Date(0), invalid: new Date(NaN), myDate: new MyDate(), datePrototype: Date.prototype,
  regexp: /a/g, made: new RegExp('b'), regexpPrototype: RegExp.prototype,
  map: new Map(), myMap: new MyMap(), mapPrototype: Map.prototype, set: new Set([1]), setPrototype: Set.prototype,
  weakMap: new WeakMap(), weakSet: new WeakSet(), weakRef: new WeakRef({}), mapIterator: new Map().values(),
  error: new Error('e'), myError: new MyError(), typeError: (() => { try { null.x; } catch (e) { return e; } })(),
  errorPrototype: Error.prototype, errorLike: Object.create(Error.prototype), captured: (() => { const o = {}; Error.captureStackTrace(o); return o; })(),
  numberBox: new Number(0), stringBox: new String(''), booleanBox: new Boolean(false), symbolBox: Object(Symbol()), bigintBox: Object(1n),
  numberPrototype: Number.prototype, stringPrototype: String.prototype, booleanPrototype: Boolean.prototype,
  symbolPrototype: Symbol.prototype, bigintPrototype: BigInt.prototype,
  mapLike: Object.create(Map.prototype), dateLike: Object.create(Date.prototype), tagged: { [Symbol.toStringTag]: 'Date' },
  arguments: args(1), process: process.env,
  proxyDate: new Proxy(new Date(), {}), proxyMap: new Proxy(new Map(), {}), proxyError: new Proxy(new Error(), {}),
  proxyNumber: new Proxy(new Number(1), {}), proxyFunction: new Proxy(() => 1, {}), revoked: revoked.proxy,
};
const tests = ['isDate', 'isRegExp', 'isMap', 'isSet', 'isWeakMap', 'isWeakSet', 'isNativeError', 'isBoxedPrimitive', 'isArgumentsObject'];
const run = (label) => {
  for (const [name, value] of Object.entries(values)) {
    out.push(label + name + ' ' + tests.map((test) => (types[test](value) ? 1 : 0)).join(''));
  }
};
run('');
out.push(tests.map((test) => types[test]()).join());
Date.prototype.getTime = Map.prototype.has = Set.prototype.has = () => 1;
Object.defineProperty(RegExp.prototype, 'source', { get: () => 'x', configurable: true });
run('patched ');

module.exports = out.join('\n');
