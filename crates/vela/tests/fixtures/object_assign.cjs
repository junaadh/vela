'use strict';
// `Object.assign` and object spread: what is copied, in which order, and what runs or throws.
const s1 = Symbol('s1');
const s2 = Symbol('s2');
const log = [];
const describe = (value) => {
  if (value === null || typeof value !== 'object') return String(value);
  return Reflect.ownKeys(value).map((key) => {
    const d = Object.getOwnPropertyDescriptor(value, key);
    const flags = (d.writable ? 'w' : '-') + (d.enumerable ? 'e' : '-') + (d.configurable ? 'c' : '-');
    return `${String(key)}=${'value' in d ? String(d.value) : 'accessor'}:${flags}`;
  }).join(' ');
};
const show = (name, f) => {
  log.length = 0;
  let result;
  try { result = describe(f()); } catch (error) { result = `${error.name}: ${error.message}`; }
  console.log(`${name}: ${result}${log.length ? ` | ${log.join(' ')}` : ''}`);
};
// Twice: the second time is through whatever the first left in a cache.
const twice = (name, f) => { show(name, f); show(`${name}, again`, f); };
const noted = (name, target) => {
  let seen;
  try { Object.assign(target, { a: 1, x: 2, b: 3 }); } catch (error) { seen = `${error.name}: ${error.message}`; }
  console.log(`${name}: ${seen} | ${describe(target)}`);
};

twice('plain', () => Object.assign({}, { a: 1, b: 2 }));
twice('no prototype', () => Object.assign({ __proto__: null }, null, { a: 1, b: 2 }));
twice('nullish sources', () => Object.assign({ a: 1 }, undefined, null, { b: 2 }));
twice('several', () => Object.assign({ a: 1 }, { b: 2, a: 3 }, { c: 4, b: 5 }));
twice('symbols and indexes', () => Object.assign({}, { [s1]: 1, b: 2, 7: 3, [s2]: 4, 1: 5, a: 6 }));
twice('the same, spread', () => ({ ...{ [s1]: 1, b: 2, 7: 3, [s2]: 4, 1: 5, a: 6 } }));
twice('order of sets', () => {
  const target = {};
  for (const key of ['1', '7', 'a', 'b', s1, s2]) Object.defineProperty(target, key, { set(v) { log.push(`${String(key)}=${v}`); } });
  return Object.assign(target, { [s1]: 1, b: 2, 7: 3, [s2]: 4, 1: 5, a: 6 }) && {};
});
twice('hidden properties', () => Object.assign({}, Object.defineProperties({ a: 1 }, {
  hidden: { value: 2 }, getter: { get() { log.push('ran'); return 3; } }, readOnly: { value: 4, enumerable: true },
})));
twice('getters', () => Object.assign({}, { a: 1, get b() { log.push('b'); return 2; }, c: 3 }));
twice('getter that removes', () => Object.assign({}, { get a() { delete this.b; return 1; }, b: 2, c: 3 }));
twice('getter that throws', () => { const t = {}; try { Object.assign(t, { a: 1, get b() { throw new Error('no'); }, c: 3 }); } catch { log.push('threw'); } return t; });
twice('inherited is not copied', () => Object.assign({}, Object.assign(Object.create({ a: 1 }), { b: 2 })));
class Private { #x = 1; y = 2; has() { return #x in this; } }
twice('private fields', () => { const t = Object.assign({}, new Private()); log.push(String(Private.prototype.has.call(t))); return t; });
twice('private fields, spread', () => ({ ...new Private() }));

twice('listeners', () => { const a = Object.assign([1, 2], { [s1]: 0 }); log.push(String(a.length)); return a; });
twice('array of names', () => Object.assign([1, 2], { a: 1, b: 2 }));
twice('array of indexes', () => { const a = Object.assign([1, 2], { 1: 'b', 3: 'd' }); log.push(String(a.length)); return a; });
twice('array length', () => Object.assign([1, 2, 3], { length: 1 }));
twice('array source', () => Object.assign({}, ['a', , 'c']));
twice('array source with names', () => Object.assign({}, Object.assign(['a'], { b: 1 })));
twice('string source', () => Object.assign({}, 'ab', 5, true, s1));
twice('string target', () => Object.assign('ab', { c: 1 }) && {});
show('string target, its index', () => Object.assign('ab', { 0: 'x' }));
twice('number target', () => { const n = Object.assign(5, { a: 1 }); log.push(typeof n, String(n.a)); return {}; });
show('undefined target', () => Object.assign(undefined, {}));
show('null target', () => Object.assign(null, {}));
twice('function target', () => { const f = Object.assign(() => {}, { a: 1, b: 2 }); log.push(String(f.a), String(f.b)); return {}; });
show('function target, its name', () => Object.assign(function named() {}, { name: 'x' }));
twice('function source', () => Object.assign({}, Object.assign(function f() {}, { a: 1 })));
twice('typed array target', () => { const t = Object.assign(new Uint8Array(3), { 0: 257, 2: 5, 9: 1, a: 1 }); log.push(String(t.a)); return t; });
twice('typed array source', () => Object.assign({}, new Uint8Array([7, 8])));
twice('typed array source with names', () => ({ ...Object.assign(new Uint8Array([7]), { a: 1 }) }));

twice('setter of the target', () => Object.assign({ a: 0, set b(v) { log.push(`b=${v}`); } }, { a: 1, b: 2, c: 3 }));
twice('inherited setter', () => Object.assign(Object.create({ set b(v) { log.push(`b=${v}`); this.got = v; } }), { a: 1, b: 2, c: 3 }));
twice('inherited value', () => Object.assign(Object.create({ b: 0 }), { a: 1, b: 2 }));
twice('__proto__ of the source', () => { const t = Object.assign({}, JSON.parse('{"a":1,"__proto__":{"inherited":2}}')); log.push(String(t.inherited)); return t; });
twice('__proto__, spread', () => { const t = { ...JSON.parse('{"a":1,"__proto__":{"inherited":2}}') }; log.push(String(t.inherited)); return t; });
twice('setter that adds to the source', () => {
  const source = { a: 1, b: 2 };
  return Object.assign({ set a(v) { source.late = 1; delete source.b; } }, source);
});

noted('frozen', Object.freeze({ a: 0 }));
noted('sealed', Object.seal({ a: 0, b: 0 }));
noted('not extensible', Object.preventExtensions({ a: 0 }));
noted('empty, not extensible', Object.preventExtensions({}));
noted('read-only', Object.defineProperty({}, 'x', { value: 0, enumerable: true }));
noted('getter only', { get x() { return 0; } });
noted('inherited read-only', Object.create(Object.freeze({ x: 0 })));
noted('inherited getter only', Object.create({ get x() { return 0; } }));
noted('frozen array', Object.freeze([1]));
noted('sealed array', Object.seal([1]));
noted('array, inherited read-only', Object.setPrototypeOf([1], Object.freeze({ x: 0 })));

const traps = (target) => new Proxy(target, {
  get(t, key, r) { log.push(`get ${String(key)}`); return Reflect.get(t, key, r); },
  set(t, key, v, r) { log.push(`set ${String(key)}`); return Reflect.set(t, key, v, r); },
  ownKeys(t) { log.push('ownKeys'); return Reflect.ownKeys(t); },
  getOwnPropertyDescriptor(t, key) { log.push(`gopd ${String(key)}`); return Reflect.getOwnPropertyDescriptor(t, key); },
  defineProperty(t, key, d) { log.push(`define ${String(key)}`); return Reflect.defineProperty(t, key, d); },
});
show('proxy source', () => Object.assign({}, traps({ a: 1, [s1]: 2 })));
show('proxy source, spread', () => ({ ...traps({ a: 1, [s1]: 2 }) }));
show('proxy target', () => { Object.assign(traps({ a: 0 }), { a: 1, b: 2 }); return {}; });
show('proxy prototype', () => { Object.assign(Object.create(traps({})), { a: 1 }); return {}; });

twice('mapped arguments', () => (function (a, b) { Object.assign(arguments, { 0: 'x', c: 1 }); log.push(String(a), String(b)); return arguments; })(1, 2));
twice('sloppy arguments', () => new Function('a', 'Object.assign(arguments, { 0: "x" }); return { a };')(1));
twice('onto itself', () => { const o = { a: 1, b: 2 }; return Object.assign(o, o); });
twice('many', () => { const big = {}; for (let i = 0; i < 300; i++) big[`k${i}`] = i; return { n: Object.keys(Object.assign({}, big)).length, last: Object.assign({ z: 1 }, big).k299 }; });

// A prototype that others read through, filled after they did.
const proto = {};
const child = Object.create(proto);
const read = () => child.later;
for (let i = 0; i < 100; i++) read();
Object.assign(proto, { later: 'seen' });
show('a prototype filled', () => ({ later: read() }));
const chained = Object.create(proto);
const set = () => Object.assign(Object.create(proto), { fresh: 1 });
for (let i = 0; i < 100; i++) set();
Object.defineProperty(proto, 'fresh', { set(v) { log.push(`fresh=${v}`); }, configurable: true });
show('a setter that came later', set);
Object.assign(Object.prototype, { polluted: 1 });
show('Object.prototype', () => ({ polluted: chained.polluted }));
delete Object.prototype.polluted;
Object.assign(Object.prototype, { 5: 'five' });
show('Object.prototype, an index', () => ({ hole: [][5] }));
delete Object.prototype[5];
Object.defineProperty(Array.prototype, 'named', { set(v) { log.push(`named=${v}`); }, configurable: true });
show('Array.prototype setter', () => Object.assign([], { named: 1, other: 2 }));
delete Array.prototype.named;
Object.freeze(Object.prototype);
noted('Object.prototype frozen', {});
show('Object.prototype frozen, toString', () => Object.assign({}, { toString: 1 }));
