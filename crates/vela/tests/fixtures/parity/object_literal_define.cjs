'use strict';
// Object literals define their properties: what the prototype has does not matter.
const out = [];
const say = (...args) => out.push(args.map(a => (typeof a === 'string' ? a : JSON.stringify(a))).join(' '));
const log = [];
Object.defineProperty(Object.prototype, 'trap', { set(v) { log.push('setter ' + v); }, get() { return 'proto'; }, configurable: true });
Object.defineProperty(Object.prototype, 'fixed', { value: 'proto', writable: false, configurable: true });
function make(i) { return { trap: i, fixed: i + 1, plain: i + 2 }; }
for (let i = 0; i < 5; i++) {
  const o = make(i);
  log.push(JSON.stringify(Object.getOwnPropertyDescriptors(o)));
}
say(log.join('\n'));
delete Object.prototype.trap;
delete Object.prototype.fixed;

// Duplicate keys, accessor then data, data then accessor, in a loop so the cache is warm.
for (let i = 0; i < 3; i++) {
  const a = { x: 1, y: 2, x: 3 };
  const b = { get x() { return 'g'; }, x: i };
  const c = { x: i, get x() { return 'g' + i; } };
  say(Object.keys(a), a.x, JSON.stringify(Object.getOwnPropertyDescriptor(b, 'x')), c.x, Object.getOwnPropertyDescriptor(c, 'x').get !== undefined);
}

// Numeric-looking names, __proto__ forms, key order.
for (let i = 0; i < 3; i++) {
  const n = { b: 1, '1': 'one', a: 2, '0': 'zero', '-1': 'neg', '01': 'lead' };
  const p = { __proto__: { inherited: i }, own: 1 };
  const __proto__ = 'short';
  const q = { __proto__ };
  const r = { ['__proto__']: 'computed' };
  say(Object.keys(n).join(), p.inherited, Object.keys(p).join(), Object.keys(q).join(), q.__proto__, Object.getPrototypeOf(r) === Object.prototype, Object.keys(r).join());
}

// The same site makes objects of other shapes: spread first, and a frozen source.
function shaped(extra) { return { ...extra, k: 1, m: 2 }; }
say(JSON.stringify([shaped({}), shaped({ k: 0 }), shaped({ z: 9 }), shaped(Object.freeze({ m: 5 }))]));

// Static class fields and methods are defined too.
class S { static a = 1; static b = 2; static ['c'] = 3; }
say(Object.keys(S).join(), S.a + S.b + S.c);

// A literal still works after Object.prototype stops being extensible.
Object.preventExtensions(Object.prototype);
const late = { x: 1, y: 2 };
say(late.x + late.y, Object.isExtensible(late));
module.exports = out.join('\n');
