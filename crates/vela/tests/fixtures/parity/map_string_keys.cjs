// Maps and Sets with string keys, which remember the last one found: after deletes, clears,
// collections and growth, and for every kind of string.
const printed = [];
const print = (...parts) => printed.push(parts.map(String).join(" "));
const out = [];
const log = (...a) => out.push(a.map(String).join(' '));
const k = 'property' + '_one', k2 = 'property' + '_two';
const m = new Map([[k, 1], [k2, 2]]);
log(m.get(k), m.get(k), m.has(k), m.get('property_one'));
// Delete, then ask again with the key just found.
log(m.get(k), m.delete(k), m.get(k), m.has(k), m.delete(k));
m.set(k, 3); log(m.get(k), [...m.keys()].join());
log(m.get(k)); m.clear(); log(m.get(k), m.has(k), m.size); m.set(k2, 5); m.set(k, 6); log(m.get(k), [...m].join());
// The same key value in two maps, alternating.
const a = new Map([['x', 0], [k, 'a']]), b = new Map([[k, 'b']]);
for (let i = 0; i < 3; i++) log(a.get(k), b.get(k));
// Holes squeezed out: positions move.
const s = new Map(); const keys = Array.from({ length: 64 }, (_, i) => 'member-' + i);
keys.forEach((x, i) => s.set(x, i));
log(s.get(keys[60]));
for (let i = 0; i < 56; i++) s.delete(keys[i]);
log(s.get(keys[60]));
s.set('member-new', 'n'); log(s.get(keys[60]), s.get('member-new'), [...s.keys()].join());
// Squeeze under a live memo and during iteration.
const it = s.keys(); log(it.next().value); s.delete(keys[57]); s.set(keys[57], 'again'); log([...it].join(), s.get(keys[57]));
// Sets, two-byte, one-unit, growing and sliced strings.
const set = new Set(); let g = 'grow-';
for (let i = 0; i < 20; i++) { g += 'x'; if (!set.has(g)) set.add(g); log(set.has(g), set.has(g.slice(0, -1))); }
const w = 'ключ-' + 'значение', long = 'ascii-part-'.repeat(20) + 'ё';
set.add(w).add(long.slice(0, 200)); log(set.has('ключ-значение'), set.has('ascii-part-'.repeat(20).slice(0, 200)), set.size);
// -0, NaN, numbers and their strings stay apart.
const n = new Map([[-0, 'z'], [NaN, 'n'], ['0', 's'], [1, 'one'], ['1', 'str']]);
log(n.get(0), n.get(-0), n.get(NaN), n.get('0'), n.get(1), n.get('1'), n.get('NaN'));
// A new map after old ones, across collections.
for (let round = 0; round < 200; round++) {
  const t = new Map(); const key = 'round-key-' + (round % 7);
  if (t.get(key) !== undefined) log('stale', round);
  t.set(key, round); if (t.get(key) !== round) log('bad', round);
  let junk = []; for (let i = 0; i < 2000; i++) junk.push('junk-' + round + '-' + i);
  const fresh = 'fresh-' + round + '-' + junk.length; t.set(fresh, 1); if (!t.has(fresh) || t.has('fresh-' + round)) log('bad2', round);
}
// Counting, as in the benchmark.
const strs = Array.from({ length: 30000 }, (_, i) => 'key' + (i % 1000));
const q = new Map(); for (const x of strs) q.set(x, (q.get(x) || 0) + 1);
log(q.size, q.get('key0'), q.get('key999'), q.get('key1000'));
print(out.join('\n'));
module.exports = printed.join("\n");
