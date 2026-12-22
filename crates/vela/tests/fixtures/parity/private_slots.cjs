// Built-in slots belong to an object itself: not to one that inherits from it, nor to a proxy for it.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const run = (n, f) => { let r; try { r = f(); } catch (e) { r = e.name; } console.log(n, typeof r === 'symbol' ? 'sym' : String(r)); };
for (const [n, t] of Object.entries({ num: new Number(3), str: new String('ab'), bool: new Boolean(false), sym: Object(Symbol('q')), big: Object(5n), date: new Date(Date.UTC(2020, 5, 5, 12)), re: /x/g, err: new RangeError('m'), map: new Map([[1, 2]]), set: new Set([1]), wm: new WeakMap(), prom: Promise.resolve(1), buf: new ArrayBuffer(3), ta: new Uint8Array(2), dv: new DataView(new ArrayBuffer(2)) })) {
  for (const [k, v] of [['own', t], ['child', Object.create(t)], ['proxy', new Proxy(t, {})], ['arr', Object.setPrototypeOf([1], t)], ['fn', Object.setPrototypeOf(() => 1, t)]]) {
    run(n + ' ' + k + ' json', () => JSON.stringify(v)); run(n + ' ' + k + ' tag', () => Object.prototype.toString.call(v)); run(n + ' ' + k + ' space', () => JSON.stringify([1], null, v));
    for (const [C, m] of [[Number, 'valueOf'], [Number, 'toFixed'], [String, 'valueOf'], [String, 'toString'], [Boolean, 'valueOf'], [Symbol, 'valueOf'], [BigInt, 'valueOf'], [Date, 'getTime'], [Date, 'valueOf'], [Date, 'getFullYear'], [Date, 'toISOString'], [RegExp, 'exec'], [RegExp, 'compile'], [Map, 'has'], [Set, 'has'], [WeakMap, 'has'], [Promise, 'then'], [DataView, 'getInt8'], [ArrayBuffer, 'slice']]) run(n + ' ' + k + ' ' + C.name + '.' + m, () => { const r = C.prototype[m].call(v, 0); return typeof r === 'object' && r !== null ? r.constructor.name : r; });
    run(n + ' ' + k + ' newdate', () => new Date(v).getTime()); run(n + ' ' + k + ' iserr', () => Error.isError(v)); run(n + ' ' + k + ' insp', () => require('util').types.isBoxedPrimitive(v) + ' ' + require('util').types.isDate(v) + ' ' + require('util').types.isRegExp(v) + ' ' + require('util').types.isMap(v) + ' ' + require('util').types.isNativeError(v));
  }
}
}
module.exports = lines.join('\n').trimEnd();
