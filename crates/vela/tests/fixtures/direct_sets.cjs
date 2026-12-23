const out = [];
const t = (name, f) => { try { const r = f(); out.push(name + ' ' + (typeof r === 'string' ? r : JSON.stringify(r, (k, v) => typeof v === 'bigint' ? v + 'n' : Object.is(v, -0) ? '-0' : typeof v === 'number' && !isFinite(v) ? String(v) : v))); } catch (e) { out.push(name + ' ' + e.constructor.name + (e.code ? ' ' + e.code : '') + ': ' + e.message); } };
const names = ['union', 'intersection', 'difference', 'symmetricDifference', 'isSubsetOf', 'isSupersetOf', 'isDisjointFrom'];
const show = (r) => r instanceof Set ? [...r] : r;
const a = () => new Set([1, 2, 3, -0, NaN, 'x']);
const others = { set: () => new Set([3, 4, 0, NaN]), empty: () => new Set(), map: () => new Map([[2, 1], [9, 1]]), like: () => ({ size: 2, has: (v) => v === 1, keys: () => [1, 5].values() }) };
for (const n of names) for (const [k, o] of Object.entries(others)) t(n + ' ' + k, () => show(a()[n](o())));
for (const n of names) {
  t(n + ' receiver', () => Set.prototype[n].call({}, new Set()));
  t(n + ' arg', () => a()[n](5));
  t(n + ' array', () => a()[n]([1]));
  t(n + ' nan size', () => a()[n]({ size: undefined, has() {}, keys() {} }));
  t(n + ' negative size', () => a()[n]({ size: -1, has() {}, keys() {} }));
  t(n + ' order', () => { const log = []; a()[n]({ get size() { log.push('size'); return 1; }, get has() { log.push('has'); return () => false; }, get keys() { log.push('keys'); return () => [7].values(); } }); return log; });
  t(n + ' own has', () => { const o = new Set([1]); let c = 0; o.has = () => { c++; return false; }; return [show(a()[n](o)), c]; });
  t(n + ' own size', () => { const o = new Set([1]); Object.defineProperty(o, 'size', { get() { return 100; } }); return show(a()[n](o)); });
  t(n + ' subclass', () => { class S extends Set { keys() { return [42].values(); } has() { return true; } } return show(a()[n](new S([1]))); });
  t(n + ' subclass this', () => { class S extends Set { add() { throw new Error('add'); } has() { throw new Error('has'); } } const s = new S(); const r = Set.prototype[n].call(s, new Set([1])); return [show(r), r instanceof S]; });
  t(n + ' mutate', () => { const s = a(); return [show(s[n]({ size: 100, has: (v) => { s.delete(2); s.add('new'); return v === 1; }, keys: () => [1].values() })), [...s]]; });
}
for (const [proto, key] of [[Set.prototype, 'has'], [Set.prototype, 'add'], [Set.prototype, 'values'], [Set.prototype, Symbol.iterator], [Object.getPrototypeOf(new Set().values()), 'next']]) {
  const was = Object.getOwnPropertyDescriptor(proto, key);
  let c = 0;
  Object.defineProperty(proto, key, { ...was, value: function (...x) { c++; return was.value.apply(this, x); } });
  const res = names.map((n) => { c = 0; const r = a()[n](new Set([3])); const count = c; return [n, count, r]; });
  Object.defineProperty(proto, key, was);
  t('patched ' + String(key), () => res.map(([n, count, r]) => [n, count, show(r)]));
}
console.log(out.join('\n'));
