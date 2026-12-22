'use strict';
// `next` of Map and Set iterators and the text of `${x}`, which the VM does itself.
const out = [];
const log = (...a) => out.push(require('util').format(...a));
const m = new Map([['a', 1], ['b', 2], ['c', 3]]), s = new Set([1, 'x', null, NaN, -0]);
log([...m], [...m.keys()], [...m.values()], [...m.entries()], [...s], [...s.entries()]);
const it = m[Symbol.iterator]();
const r = it.next(); log(r, Object.keys(r), Object.getOwnPropertyDescriptors(r), Object.getPrototypeOf(r) === Object.prototype);
r.value = 'changed'; r.extra = 1; delete r.done; log(r, it.next(), it.next(), it.next(), it.next());
// Changes while walking: deleted, added, cleared, then reused after the end.
const seen = []; for (const [k, v] of m) { seen.push(k + v); if (k === 'a') { m.delete('b'); m.set('d', 4); } if (k === 'd') m.set('e', 5); } log(seen.join());
const big = new Set(Array.from({ length: 100 }, (_, i) => i)); let n = 0;
for (const v of big) { big.delete(v); if (v < 200) big.add(v + 100); n++; } log(n, big.size);
const cleared = new Map([[1, 1], [2, 2]]), ci = cleared.keys(); ci.next(); cleared.clear(); cleared.set(9, 9); log(ci.next(), ci.next()); cleared.set(10, 1); log(ci.next());
// Wrong receivers, a shared next, and a replaced one.
const { next } = m.values();
const ended = [][Symbol.iterator](); ended.next();
const types = require('util').types;
log([[1].values(), [1].entries(), [1].keys(), new Map().keys(), new Set().keys()].map(i => [types.isMapIterator(i), types.isSetIterator(i)]).join(' '));
for (const bad of [undefined, null, 1, 'x', {}, [], [].values(), ended, 'x'[Symbol.iterator](), new Map(), Object.create(m.values()), new Proxy(m.values(), {}), new Set([1]).values()]) { try { next.call(bad); log('no error'); } catch (e) { log(e.constructor.name); } }
log(next.call(new Map([[7, 8]]).entries()));
const proto = Object.getPrototypeOf(new Set().values()), own = proto.next;
proto.next = function () { const q = own.call(this); return q.done ? q : { value: ['wrapped', q.value], done: false }; };
log([...new Set([1, 2])]); proto.next = own; log([...new Set([1, 2])]);
// Results are the program's own: none is shared.
const all = []; const ki = new Set([1, 2, 3]).values(); for (let q; !(q = ki.next()).done;) all.push(q); log(all);
// Text.
const values = [0, -0, 1, -1, 1.5, 1e21, 1e-7, 123456789012, NaN, Infinity, -Infinity, 2 ** 31, true, false, null, undefined, 'str', '', 10n, [1, [2, 3]], {}, { toString() { return 'T'; }, valueOf() { return 'V'; } }, { [Symbol.toPrimitive](h) { return h; } }, () => 1];
log(values.map(v => `<${v}>`).join(' '));
log(values.map(v => String(v)).join(' '));
try { `${Symbol('q')}`; } catch (e) { log(e.constructor.name); }
try { `${Object.create(null)}`; } catch (e) { log(e.constructor.name); }
let long = 0; for (let i = 0; i < 20000; i++) long += `${i * 1000003}:${i / 8}`.length; log(long);
// Templates of many parts: order of conversion, wide and long texts, growing in place.
const order = []; const o = n => ({ toString() { order.push('s' + n); return 'o' + n; } }); const g = n => (order.push('e' + n), o(n));
log(`${g(1)}-${g(2)}-${g(3)}`, order.join());
try { `a${(order.push('x'), Symbol())}b${order.push('never')}`; } catch (e) { log(e.constructor.name, order.slice(-1)); }
log(``, `${1}`, `${1}${2}`, `${''}${''}${''}`.length, `${'é'}${'日本'}${String.fromCharCode(0xd83d)}${String.fromCharCode(0xde00)}${1.5}${null}`, `${true}${-0}${undefined}${10n}`);
log(`${1}${2}${3}${4}${5}${6}${7}${8}${9}${10}${11}${12}${13}${14}${15}${16}${17}${'ü'}${'日'}|${20}`);
let grow = 'start-of-a-text-that-is-long-enough-to-grow'; const old = grow;
for (let i = 0; i < 3000; i++) grow = `${grow}${i},${i % 7 === 0 ? 'ж' : 'z'}`; log(old, grow.length, grow.slice(-20), grow.slice(40, 70));
const both = 'x'.repeat(50), pair = `${both}<${both}>`, again = `${both}[${both}]`; log(pair, again, both);
function* gen() { return `${yield 1}/${yield 2}/${yield 3}`; } const gi = gen(); gi.next(); gi.next('a'); gi.next('b'); log(gi.next('c').value);
const typed = (a, b) => `${a}:${b}:${a + b}`; log(typed(1, 2), typed('p', 'q'), typed(1.25, null));
module.exports = out.join('\n');
