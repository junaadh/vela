// new Map(array), new Set(array) and Array.from({ length }), also with changed built-ins.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
// new Map(array), new Set(array), Array.from({ length }) and with a mapper. Synchronous.
const out = [];
const log = (...a) => out.push(a.join(' '));
const json = (v) => JSON.stringify(v, (k, x) => (typeof x === 'bigint' ? x + 'n' : x));
const show = (v) => {
  if (v instanceof Map) return 'Map' + v.size + json([...v]);
  if (v instanceof Set) return 'Set' + v.size + json([...v]);
  if (Array.isArray(v)) return v.constructor.name + v.length + JSON.stringify(v) + ' keys' + Object.keys(v).length;
  return String(v);
};
const run = (name, f) => {
  try {
    log(name, show(f()));
  } catch (e) {
    log(name, 'threw', e.constructor.name, e.message.replace(/\n/g, ' / '));
  }
};
const where = (e) => e.stack.split('\n').filter((l) => l.includes('collection-from') || l.includes('Array.from'))
  .slice(0, 4).map((l) => (l.includes('Array.from') ? 'Array.from' : l.match(/:(\d+):(\d+)\)?$/).slice(1).join(':'))).join(' ');

const o = {};
for (const [name, src] of [
  ['empty', []], ['strings', [['a', 1], ['b', 2], ['a', 3]]], ['numbers', [[1, 'x'], [-0, 'z'], [0, 'y'], [NaN, 1], [NaN, 2]]],
  ['mixed', [['1', 's'], [1, 'n'], [o, 'o'], [null, 0], [undefined, 1], [true, 2], [10n, 3]]], ['short', [['only'], [], ['k', 'v', 'extra']]],
  ['bad-num', [['a', 1], 2]], ['bad-str', ['ab']], ['bad-null', [null]], ['holes', [['a', 1], , ['b', 2]]], ['object-entry', [{ 0: 'k', 1: 'v' }]],
  ['pair-with-getter', [Object.defineProperty([1, 2], 0, { get() { log(' get0'); return 'g'; } })]],
]) run('Map ' + name, () => new Map(src));
for (const [name, src] of [
  ['empty', []], ['dups', [1, 1, 2, -0, 0, NaN, NaN]], ['strings', ['b', 'a', 'b', 'x'.repeat(30), 'x'.repeat(30)]],
  ['string-first', ['s', 1, o, o]], ['number-first', [1, 's', 's']], ['undef', [undefined, null]], ['holes', [1, , 2]],
]) run('Set ' + name, () => new Set(src));
const big = Array.from({ length: 6000 }, (_, i) => ['k' + i, i]);
run('Map big', () => { const m = new Map(big); return [m.size, m.get('k5999'), m.get('k0'), [...m.keys()].slice(4095, 4098)]; });
run('Set big-dups', () => { const s = new Set(new Array(10000).fill(7)); s.add(8).add('n'); return s; });
run('Set grow-after', () => { const s = new Set([1, 2]); for (let i = 3; i < 40; i++) s.add(i); s.delete(1); return [s.size, s.has(39)]; });
run('source-unchanged', () => { const src = [['a', 1]]; const m = new Map(src); m.set('a', 2); return [src, m.get('a')]; });
run('loop-gc', () => { let t; for (let i = 0; i < 20000; i++) t = [new Map([['a' + i, [i]], ['b', i]]).get('a' + i), new Set(['s' + i, i]).size]; return t; });
run('Map array-iterator', () => new Map([['a', 1]][Symbol.iterator]()));
run('Set of string', () => new Set('hello'));
run('Map two-args', () => new Map([['a', 1]], 5));

// Patched adders and iteration are seen.
for (const [C, key] of [[Map, 'set'], [Set, 'add']]) {
  const real = C.prototype[key];
  C.prototype[key] = function (...a) { log(' patched ' + key, a.length, String(a[0])); return real.apply(this, a); };
  run('patched ' + key, () => new C(C === Map ? [[1, 2]] : [1]));
  C.prototype[key] = 1;
  run('nonfunction ' + key, () => new C([[1, 2]]));
  run('nonfunction-empty ' + key, () => new C([]));
  Object.defineProperty(C.prototype, key, { configurable: true, get() { log(' get ' + key); return real; } });
  run('getter ' + key, () => new C(C === Map ? [[1, 2], [3, 4]] : [1, 2]));
  Object.defineProperty(C.prototype, key, { configurable: true, writable: true, value: real });
}
const values = Array.prototype[Symbol.iterator];
Array.prototype[Symbol.iterator] = function* () { log(' custom iterator'); yield ['it', 'er']; };
run('Map patched-iterator', () => new Map([['a', 1]]));
run('Set patched-iterator', () => new Set([1]));
Array.prototype[Symbol.iterator] = values;
class M extends Map { set(k, v) { log(' sub set', String(k)); return super.set(k, v); } }
class S extends Set {}
run('subclass Map', () => new M([['a', 1]]));
run('subclass Set', () => new S([1, 1]));

// Array.from with a length.
for (const n of [0, 1, 3, -1, 2.7, NaN, '3', true, null, undefined, {}]) run('len ' + (typeof n) + ' ' + String(n), () => Array.from({ length: n }));
run('len-huge', () => Array.from({ length: 1e10 }));
run('len-2^20', () => { const a = Array.from({ length: 1 << 20 }); return [a.length, 1048575 in a]; });
run('len-over', () => { const a = Array.from({ length: (1 << 20) + 1 }); return [a.length, 1048576 in a]; });
run('dense', () => { const a = Array.from({ length: 3 }); a.push(1); return [0 in a, 2 in a, a.length, a.indexOf(undefined)]; });
run('with-index', () => Array.from({ length: 2, 0: 'a' }));
run('extra-prop', () => Array.from({ length: 2, x: 1 }));
run('getter-length', () => Array.from({ get length() { log(' get length'); return 2; } }));
run('getter-length-map', () => Array.from({ get length() { log(' get length'); return 2; } }, (v, i) => i));
run('inherited', () => Array.from(Object.create({ length: 2 })));
run('null-proto', () => Array.from(Object.assign(Object.create(null), { length: 2 })));
run('iterable', () => Array.from({ length: 2, [Symbol.iterator]: null }));
run('proxy', () => Array.from(new Proxy({ length: 1 }, { get(t, k) { log(' trap', String(k)); return t[k]; } })));
Object.prototype[1] = 'proto1';
run('proto-index', () => Array.from({ length: 3 }));
run('proto-index-map', () => Array.from({ length: 3 }, (v, i) => v + ':' + i));
delete Object.prototype[1];
Object.prototype[Symbol.iterator] = function* () { yield 'from-iterator'; };
run('proto-iterator', () => Array.from({ length: 3 }));
run('proto-iterator-map', () => Array.from({ length: 3 }, (v) => v));
delete Object.prototype[Symbol.iterator];

// The mapper form.
run('map-index', () => Array.from({ length: 4 }, (_, i) => i * i));
run('map-args', () => Array.from({ length: 2 }, function (...a) { return [a.length, a[0] === undefined, a[1], typeof this]; }));
run('map-arguments', () => Array.from({ length: 2 }, function () { return arguments.length; }));
run('map-three-params', () => Array.from({ length: 3 }, (a, b, c) => [typeof a, b, typeof c]));
run('map-this', () => Array.from({ length: 2 }, function () { return this.k; }, { k: 'T' }));
run('map-strict-this', () => Array.from({ length: 1 }, function () { 'use strict'; return this; }, 5));
run('map-empty', () => Array.from({ length: 0 }, () => log(' never')));
run('map-returns-undefined', () => Array.from({ length: 2 }, () => {}));
run('map-Number', () => Array.from({ length: 3 }, Number));
run('map-String', () => Array.from({ length: 3 }, String));
run('map-Boolean', () => Array.from({ length: 2 }, Boolean));
run('map-Math', () => Array.from({ length: 2 }, Math.max));
run('map-bound', () => Array.from({ length: 2 }, function (a, v, i) { return this.k + a + i; }.bind({ k: 'b' }, 'x')));
run('map-class', () => Array.from({ length: 1 }, class {}));
run('map-nonfunction', () => Array.from({ length: 1 }, 5));
run('map-null', () => Array.from({ length: 1 }, null));
run('map-undefined', () => Array.from({ length: 2 }, undefined));
run('map-bad-source', () => Array.from(null, (v) => v));
run('map-array', () => Array.from([1, 2], (v, i) => v + i));
run('map-closure', () => { let sum = 0; const r = Array.from({ length: 1000 }, (_, i) => (sum += i)); return [sum, r.length, r[999]]; });
run('map-alloc', () => Array.from({ length: 20000 }, (_, i) => 'v' + i).slice(-2));
run('mutate-source', () => {
  const src = { length: 4 };
  return Array.from(src, (v, i) => {
    if (i === 0) { src[1] = 'set'; src.length = 100; }
    if (i === 1) Object.defineProperty(src, 2, { get() { log(' get 2'); return 'got'; }, configurable: true });
    return String(v) + i;
  });
});
run('mutate-proto', () => {
  const r = Array.from({ length: 4 }, (v, i) => { if (i === 1) Object.prototype[2] = 'late'; return String(v); });
  delete Object.prototype[2];
  return r;
});
run('nested', () => Array.from({ length: 2 }, (_, i) => Array.from({ length: 2 }, (_, j) => new Map([[i, j]]).get(i))));
run('throws-midway', () => Array.from({ length: 5 }, (_, i) => { log(' at', i); if (i === 2) throw new RangeError('stop'); return i; }));
run('after-throw', () => Array.from({ length: 2 }, (_, i) => i));
run('deep', () => { const f = () => Array.from({ length: 1 }, f); return f(); });
run('after-deep', () => Array.from({ length: 1 }, (_, i) => i));
run('in-generator', () => { function* g() { yield Array.from({ length: 2 }, (_, i) => i); yield new Set([3]).size; } return [...g()]; });
class A extends Array {}
run('subclass', () => A.from({ length: 2 }));
run('subclass-map', () => A.from({ length: 2 }, (v, i) => i));
run('call-other', () => Array.from.call(Object, { length: 2 }, (v, i) => i));
run('call-null', () => Array.from.call(null, { length: 2 }, (v, i) => i));
run('value-call', () => { const from = Array.from; return from({ length: 2 }, (v, i) => i); });
run('call-array', () => Array.from.call(Array, { length: 2 }, (v, i) => i));
run('apply', () => Array.from.apply(Array, [{ length: 2 }, (v, i) => i]));
run('spread', () => Array.from(...[{ length: 2 }, (v, i) => i]));
run('as-callback', () => [{ length: 1 }].map((x) => Array.from(x, () => 'cb')));

console.log(out.join('\n'));
}
module.exports = lines.join('\n').trimEnd();
