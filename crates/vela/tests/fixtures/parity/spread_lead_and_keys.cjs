const out = [];
const t = (n, f) => { try { out.push(n + ' ' + JSON.stringify(f())); } catch (e) { out.push(n + ' ! ' + e.name + ': ' + e.message); } };
const f = (...a) => a, g = function (a, b, c) { return [a, b, c, arguments.length]; };
t('reassigned in the spread', () => { let x = 1; return f(x, ...((x = 2), [x])); });
t('reassigned by the iterator', () => { let x = 1; const it = { *[Symbol.iterator]() { x = 5; yield x; } }; return f(x, x + 1, ...it); });
t('order', () => { const log = []; const s = (n) => (log.push(n), n); f(s(1), s(2), ...(s(3), { [Symbol.iterator]() { log.push('it'); return [4][Symbol.iterator](); } })); return log; });
t('string', () => f(0, ...'añ😀'));
t('empty', () => g(1, 2, ...[]));
t('holes', () => g(1, ...[, 3]));
t('few', () => g(1, 2, 3, ...[4, 5]));
t('this', () => { const o = { n: 7, m(a, ...r) { return [this.n, a, r]; } }; return o.m(1, ...[2, 3]); });
t('Date', () => typeof Date(1, ...[2]));
t('new', () => { class A { constructor(...a) { this.a = a; } } return new A(1, ...[2]); });
t('super', () => { class A { constructor(...a) { this.a = a; } } class B extends A { constructor(x, ...r) { super(x, ...r); } } return new B(1, 2, 3); });
t('bound', () => f.bind(null, 0)(1, ...[2]));
t('call', () => f.call(null, 1, ...[2, 3]));
t('max', () => Math.max(3, ...[9, 4]));
t('push', () => { const a = [1]; a.push(2, ...[3, 4]); return a; });
t('many', () => f(1, ...Array(70000).fill(1)).length);
t('not a function', () => { const n = 1; return n(1, ...[2]); });
const a = [10, 20, 30]; a['4294967296'] = 'big'; a['01'] = 'lead'; a['-0'] = 'neg';
for (const k of ['0', '2', '3', '01', '00', '-0', '', '1.0', '1e0', '4294967295', '4294967296', '4294967297', '18446744073709551616', '99999999999', ' 1'])
  t('key ' + JSON.stringify(k), () => [a[k] === undefined ? 'undefined' : a[k], k in a]);
{ const h = [1, , 3]; Array.prototype[1] = 'proto'; t('hole', () => [h['1'], h[1]]); const seen = []; for (const k in h) seen.push(k, h[k]); t('for in hole', () => seen); delete Array.prototype[1]; }
{ const seen = []; const o = Object.create({ p: 1, q: 2 }, { q: { value: 1, enumerable: false }, r: { value: 3, enumerable: true } }); for (const k in o) seen.push(k); t('shadowed', () => seen); }
{ const seen = []; const l = [1, 2, 3, 4]; for (const k in l) { seen.push(k); if (k === '1') l.length = 3; } t('shorter', () => seen); }
{ const seen = []; Object.prototype.zz = 1; for (const k in { a: 1 }) seen.push(k); for (const k in [1]) seen.push(k); for (const k in 'ab') seen.push(k); for (const k in 5) seen.push(k); for (const k in function () {}) seen.push(k); delete Object.prototype.zz; t('inherited', () => seen); }
{ const seen = []; for (const k in new Proxy([1, 2], {})) seen.push(k); for (const k in new Uint8Array(2)) seen.push(k); t('proxy, typed', () => seen); }
t('entries', () => Object.entries({ b: 1, 2: 'x', a: { c: 1 } }).concat(Object.values({ x: 1, y: [2] }), Object.entries(['p', 'q'])));
module.exports = out.join('\n');
