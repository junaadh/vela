// Strings used as computed keys, which remember their key: grown strings, two-byte ones,
// prototypes, accessors, frozen objects, proxies and collections.
const out = [];
const log = (...a) => out.push(a.map(String).join(' '));
// Long keys (above 5 units), so each string is a heap string that remembers its atom.
const base = 'property';
let s = base + '_one';
const o = {};
o[s] = 1; log(o[s], o[s]);
// The string grows in place; the shorter one keeps its text.
const t = s + '_more';
o[t] = 2; log(o[s], o[t], o['property_one'], o['property_one_more']);
let grow = base + '-';
for (let i = 0; i < 40; i++) { grow += 'x'; o[grow] = i; if (o[grow] !== i) log('bad', i); }
log(Object.keys(o).length, o[grow.slice(0, 12)]);
// Two-byte keys.
let w = 'ключ-' + 'значение'; o[w] = 'w'; const w2 = w + '!'; o[w2] = 'w2'; log(o[w], o[w2]);
// One key string over many objects, shapes, and prototypes.
const k = 'shared' + '_key';
const proto = { [k]: 'inherited' };
const child = Object.create(proto);
log(child[k], child[k]); proto[k] = 'changed'; log(child[k]);
child[k] = 'own'; log(child[k], proto[k]); delete child[k]; log(child[k]);
// Setters, getters, frozen, non-writable.
let seen = [];
const acc = { set property_set(v) { seen.push(v); }, get property_set() { return 'got'; } };
const ks = 'property' + '_set';
for (let i = 0; i < 3; i++) { acc[ks] = i; log(acc[ks]); }
log(seen.join());
const fr = { [k]: 1 }; fr[k] = 2; Object.freeze(fr); fr[k] = 3; log(fr[k]);
(function () { 'use strict'; try { fr[k] = 4; } catch (e) { log(e.constructor.name); } })();
const ro = Object.defineProperty({}, k, { value: 7 }); ro[k] = 8; log(ro[k]);
// Array, typed array, string, proxy and symbol targets.
const arr = [1, 2]; arr[k] = 'a'; log(arr[k], arr.length);
const ta = new Uint8Array(2); ta[k] = 'ta'; ta['1'] = 5; log(ta[k], ta[1], ta['-0'], ta['1.5']);
let hits = 0; const p = new Proxy({}, { get: () => ++hits, set: () => (hits += 10, true) });
p[k] = 1; log(p[k], p[k], hits);
const sym = Symbol('z'); const so = {}; so[sym] = 1; so[sym] = 2; log(so[sym], Object.keys(so).length);
// Object.prototype patched after a site has cached.
const q = {}; const late = 'later' + '_added'; log(q[late]);
Object.prototype[late] = 'from proto'; log(q[late]); q[late] = 'mine'; log(q[late]); delete Object.prototype[late];
// Dictionary-like use with fresh and reused strings, across collections.
const strs = Array.from({ length: 3000 }, (_, i) => 'key-' + (i % 1000));
for (let round = 0; round < 3; round++) {
  const d = {};
  for (const x of strs) d[x] = (d[x] || 0) + 1;
  for (let i = 0; i < 20000; i++) { const junk = 'junk' + i + '-' + round; d[junk] = i; delete d[junk]; }
  log(round, Object.keys(d).length, d['key-7'], d[strs[1500]]);
}
module.exports = out.join('\n');
