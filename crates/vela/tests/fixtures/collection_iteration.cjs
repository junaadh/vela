// What collections, fromEntries and groupBy read from an iterable, and when they close it.
const out = []; const L = (...a) => out.push(a.map(String).join(' '));
const it = (n, f) => ({ [Symbol.iterator]() { let i = 0; L('iter'); return { next() { L('next', i); return i < n ? { value: f(i++), done: false } : { value: undefined, done: true }; }, return() { L('return'); return {}; } }; } });
const T = (n, f) => { try { L(n, f()); } catch (e) { L(n, e.name, e.message); } };
class S extends Set { add(v) { L('add', v); if (v === 1) throw new Error('stop'); return super.add(v); } }
T('set order', () => new S(it(3, (i) => i)).size); T('map bad entry', () => new Map(it(3, (i) => (i ? 5 : [1, 2]))).size); T('weak bad', () => new WeakSet(it(3, (i) => (i ? 5 : {})))); T('weakmap bad', () => new WeakMap(it(2, () => [1, 1])));
T('entries', () => JSON.stringify(Object.fromEntries(it(2, (i) => ['k' + i, i])))); T('entries bad', () => Object.fromEntries(it(3, () => 5)));
T('groupBy', () => { const g = Object.groupBy(it(3, (i) => i), (v) => { L('key', v); if (v === 1) throw new Error('g'); return v; }); return Object.keys(g); }); T('Map.groupBy', () => { const g = Map.groupBy(it(3, (i) => i), (v) => { L('key', v); if (v === 1) throw new Error('g'); return v; }); return g.size; });
for (const bad of [5, true, {}, Symbol('q'), () => {}]) { T('Set of', () => new Set(bad)); T('Map of', () => new Map(bad)); T('fromEntries of', () => Object.fromEntries(bad)); T('groupBy of', () => Object.groupBy(bad, () => 1)); }
class G extends Set { add(v) { if (v < 3) arr.push(v + 10); return super.add(v); } } const arr = [1, 2, 3]; T('grows', () => [...new G(arr)].join());
const old = Array.prototype[Symbol.iterator]; Array.prototype[Symbol.iterator] = function* () { for (let i = 0; i < this.length; i++) yield Array.isArray(this[i]) ? this[i] : this[i] * 2; };
const r = [new Set([1, 2]).has(4), new Map([[1, 2]]).get(1), Object.keys(Object.groupBy([1, 2], (v) => v)).length, Map.groupBy([1, 2], (v) => v).has(4), new WeakSet([[1]]) instanceof WeakSet]; Array.prototype[Symbol.iterator] = old; L(r[0], r[1], r[2], r[3], r[4]);
T('pairs', () => JSON.stringify([...new Map([[1, 2, 3], ['a', { b: 1 }], [1, 4]])])); T('short', () => JSON.stringify([...new Map([[1], [], [, 2]])])); T('object pairs', () => JSON.stringify([...new Map([{ 0: 'k', 1: 'v' }])])); T('no pair', () => new Map([[1, 2], 3]));
const set = Map.prototype.set; Map.prototype.set = function (k, v) { L('set', k, v); return set.call(this, k, v); }; new Map([[1, 2]]); Map.prototype.set = set; class M extends Map { set(k, v) { L('M', k); return super.set(k, v); } } T('sub', () => new M([[1, 2]]).size);
console.log(out.join('\n'));