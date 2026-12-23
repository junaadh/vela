// Generator.next entered directly, iterators' [Symbol.iterator], built-in getters read from a
// site's cache, Temporal's string getters, and split/search/replace. Synchronous; compare
// with paths42.node.txt (Node v26.12.1).
'use strict';
const out = (label, f) => {
  try { console.log(label, JSON.stringify(f(), (k, v) => v === undefined ? 'u' : typeof v === 'bigint' ? String(v) : v)); }
  catch (e) { console.log(label, 'throws', e.constructor.name); }
};
function* g(n) { for (let i = 0; i < n; i++) yield i; }
out('loop', () => { const r = []; for (let k = 0; k < 3; k++) for (const v of g(3)) r.push(v); return r; });
out('next args', () => { function* e() { const a = yield 1; const b = yield a; return b; } const it = e(); return [it.next('x'), it.next(2, 9), it.next(), it.next()]; });
out('running', () => { let it; function* s() { it.next(); } it = s(); return it.next(); });
out('throwing', () => { function* t() { throw new RangeError('x'); } let n = 0; for (let i = 0; i < 3; i++) { try { t().next(); } catch { n++; } } return n; });
out('wrong receiver', () => { const n = g(1).next; const o = { n }; return o.n(); });
out('recursion', () => { function* r() { const it = r(); it.next(); } return r().next(); });
out('iterator self', () => { const self = Object.getPrototypeOf(Object.getPrototypeOf([].values()))[Symbol.iterator]; const o = {}; return [self.call(o) === o, self.call(1), self.call(undefined), self.name, self.length]; });
const m = new Map([[1, 2], [3, 4]]), s = new Set([1]), u = new Uint32Array(new ArrayBuffer(16), 4, 2), b = new ArrayBuffer(8);
class M extends Map {}
const sub = new M([[1, 1]]);
const extra = new Map(); extra.x = 1;
const read = (o, k) => o[k];
const sizes = (o) => o.size, lengths = (o) => o.length, bytes = (o) => o.byteLength, offsets = (o) => o.byteOffset;
out('size', () => [m, s, sub, extra, { size: 9 }, { get size() { return 8; } }, m].map(sizes));
out('size wrong', () => sizes(Object.create(Map.prototype)));
out('size proxy', () => sizes(new Proxy(m, {})));
out('size weak', () => sizes(Object.setPrototypeOf(new WeakMap(), Map.prototype)));
out('size set as map', () => sizes(Object.setPrototypeOf(new Set([1]), Map.prototype)));
out('lengths', () => [u, new Uint8Array(3), [1], 'ab', u].map(lengths));
out('bytes', () => [u, b, new Uint8Array(3), new DataView(b, 2), u].map(bytes));
out('offsets', () => [u, new Uint8Array(3), new DataView(b, 2), u].map(offsets));
out('length wrong', () => lengths(Object.create(Uint8Array.prototype)));
out('bytes wrong', () => bytes(Object.create(ArrayBuffer.prototype)));
out('bytes shared', () => bytes(Object.setPrototypeOf(new SharedArrayBuffer(4), ArrayBuffer.prototype)));
out('resize', () => { const r = new ArrayBuffer(8, { maxByteLength: 16 }); const fixed = new Uint16Array(r, 2, 2), track = new Uint16Array(r, 2); const all = () => [bytes(r), lengths(fixed), bytes(fixed), offsets(fixed), lengths(track), bytes(track), offsets(track)]; const a = all(); r.resize(4); const c = all(); r.resize(1); const d = all(); r.resize(16); return [a, c, d, all()]; });
out('detached', () => { const x = new ArrayBuffer(8); const v = new Uint16Array(x, 2); const before = [bytes(x), lengths(v), offsets(v)]; x.transfer(); return [before, bytes(x), lengths(v), bytes(v), offsets(v)]; });
out('patched', () => { const d = Object.getOwnPropertyDescriptor(Map.prototype, 'size'); const r = [sizes(m)]; Object.defineProperty(Map.prototype, 'size', { get() { return 'p'; }, configurable: true }); r.push(sizes(m)); Object.defineProperty(Map.prototype, 'size', d); r.push(sizes(m)); return r; });
out('borrowed getter', () => { const o = {}; Object.defineProperty(o, 'size', { get: Object.getOwnPropertyDescriptor(Map.prototype, 'size').get }); return sizes(o); });
const T = Temporal;
const values = [new T.PlainDate(2024, 1, 2), new T.PlainDate(2024, 1, 2).withCalendar('japanese'), new T.PlainDate(2024, 5, 2).withCalendar('chinese'),
  new T.PlainDateTime(2024, 1, 2), new T.ZonedDateTime(0n, 'UTC'), new T.ZonedDateTime(0n, 'Asia/Kolkata'), new T.ZonedDateTime(0n, '-03:30'),
  new T.ZonedDateTime(0n, 'Africa/Monrovia'), new T.ZonedDateTime(0n, 'America/Argentina/ComodRivadavia'), new T.PlainYearMonth(2024, 2), new T.PlainMonthDay(2, 29)];
for (let i = 0; i < 2; i++) for (const v of values) out('strings ' + String(v), () => ['era', 'monthCode', 'calendarId', 'offset', 'timeZoneId', 'eraYear'].map((k) => read(v, k)));
for (let i = 0; i < 2; i++) out('one site', () => values.map((v) => v.calendarId + v.monthCode));
const str = 'the quick brown fox';
out('split', () => [str.split(/ /), str.split(/(q)(x)?/), str.split(/o/, 2), ''.split(/x/), ''.split(/(?:)/), 'aaa'.split(/a/), 'abc'.split(/(?:)/u), 'ab'.split(/b*/), str.split(/o/, 0)]);
out('search', () => [str.search(/o/), str.search(/z/), str.search(/O/i), str.search(/o/g), str.search(/q/y), RegExp.lastMatch]);
out('replace', () => [str.replace(/o/g, (c) => c.toUpperCase()), str.replace(/z/, () => 1), str.replace(/q/y, () => 1), str.replace(/the/y, () => 1), str.replace(/q/d, () => 2), RegExp.$_]);
out('lastIndex', () => { const re = /o/y; re.lastIndex = 2; return [str.replace(re, 'x'), re.lastIndex]; });
