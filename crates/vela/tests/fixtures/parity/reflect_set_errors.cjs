// Reflect.set gives false where a write is refused, and lets a setter's own error through.
const at = (run) => { try { return run(); } catch (error) { return error.constructor.name + ': ' + error.message; } };
const own = { set a(v) { throw new TypeError('own ' + v); }, set r(v) { throw new RangeError('own ' + v); }, get g() { return 1; } };
class Base { set b(v) { null.x; } set ok(v) { this.v = v; } }
const made = new (class extends Base {})();
const frozen = Object.freeze({ a: 1 });
const badKey = { toString() { throw new TypeError('key'); } };
let steps = 0;
const countedKey = { toString() { steps++; return 'a'; } };
module.exports = JSON.stringify([
  at(() => Reflect.set(own, 'a', 1)), at(() => Reflect.set(own, 'r', 1)), at(() => Reflect.set(own, 'g', 1)),
  at(() => Reflect.set(own, 'a', 1, own)), at(() => Reflect.set(Object.create(own), 'a', 2)),
  at(() => Reflect.set(made, 'b', 1)).slice(0, 9), at(() => Reflect.set(made, 'ok', 1)), made.v,
  at(() => Reflect.set(frozen, 'a', 2)), at(() => Reflect.set(frozen, 'b', 2)), at(() => Reflect.set(Object.create(frozen), 'a', 2)),
  at(() => Reflect.set({}, badKey, 1)), at(() => Reflect.set(frozen, badKey, 1)),
  at(() => Reflect.set({}, countedKey, 1)), at(() => Reflect.set(frozen, countedKey, 1)), steps,
  at(() => Reflect.set([1], 'length', 0)), at(() => Reflect.set(Object.freeze([1]), 0, 0)), at(() => Reflect.set([1], 'length', -1)),
  at(() => Reflect.set(new URL('http://a/'), 'href', 'zz')), at(() => Reflect.set(1, 'a', 1)),
], null, 1);
