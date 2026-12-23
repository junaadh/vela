// The paths Temporal's speed changes touched: values, errors and the order of reads.
// Synchronous; compare with temporal_fast.node.txt (Node v26.12.1).
'use strict';
const T = Temporal;
const show = (v) => Array.isArray(v) ? JSON.stringify(v.map(String)) : String(v);
const out = (label, f) => {
  try { console.log(label, show(f())); }
  catch (e) { console.log(label, 'throws', e.constructor.name); }
};
const log = [];
const spy = (o) => new Proxy(o, { get(t, k, r) { log.push(String(k)); return Reflect.get(t, k, r); } });
const reads = (f) => { log.length = 0; let r; try { r = String(f()); } catch (e) { r = e.constructor.name; } return r + ' ' + log.join(','); };
const d = new T.PlainDate(2020, 1, 31), dt = new T.PlainDateTime(2020, 1, 31, 1, 2, 3, 4, 5, 6), tm = new T.PlainTime(1, 2),
  z = T.ZonedDateTime.from('2020-03-07T12:00[America/New_York]'), i = new T.Instant(0n), ym = new T.PlainYearMonth(2020, 1), md = new T.PlainMonthDay(2, 29), du = T.Duration.from('PT5H');
for (const [n, v] of Object.entries({ d, dt, tm, z, i, ym, md, du })) out(n, () => [v.toString(), v.toJSON(), String(v)]);
out('lengths', () => [T.PlainDate, T.PlainTime, T.PlainDateTime, T.ZonedDateTime, T.Duration, T.Instant, T.PlainYearMonth, T.PlainMonthDay].map((c) => c.length));
out('ctor time', () => [new T.PlainTime(), new T.PlainTime(1, undefined, 3), new T.PlainDateTime(2020, 1, 2, undefined, 5)]);
out('ctor duration', () => [new T.Duration(), new T.Duration(undefined, 1, 0, 2)]);
out('ctor refs', () => [new T.PlainYearMonth(2020, 2, 'iso8601', 5).toString({ calendarName: 'always' }), new T.PlainMonthDay(2, 3, 'iso8601', 2001).toString({ calendarName: 'always' })]);
out('ctor bad month', () => new T.PlainDate(2020, 13, 1));
out('ctor bad day', () => new T.PlainDate(2021, 2, 29));
out('ctor big', () => new T.PlainDate(2020, 257, 1));
out('ctor infinite', () => new T.PlainDate(Infinity, 1, 1));
out('ctor calendar', () => new T.PlainDate(2020, 1, 1, 5));
out('ctor order', () => { const seen = []; const v = (n, x) => ({ valueOf() { seen.push(n); return x; } }); new T.PlainDateTime(v('y', 2020), v('m', 1), v('d', 1), v('h', 1), v('mi', 1), v('s', 1)); new T.Duration(v('a', 1), v('b', 1)); return seen; });
for (const [n, v] of Object.entries({ d, dt, z, i, ym, tm, du })) {
  console.log(n, 'add reads', reads(() => v.add(spy({ days: 1 }))));
  console.log(n, 'add time reads', reads(() => v.add(spy({ hours: 1 }))));
  console.log(n, 'subtract reads', reads(() => v.subtract(spy({ months: 1 }))));
  out(n + ' add duration', () => v.add(du));
  out(n + ' add empty', () => v.add({}));
  out(n + ' add mixed signs', () => v.add({ days: 1, hours: -1 }));
  out(n + ' add huge', () => v.add({ years: 1e20 }));
}
out('add wrong receiver', () => d.add.call(tm, { days: 1 }));
console.log('add wrong receiver reads', reads(() => d.add.call(tm, spy({ days: 1 }))));
console.log('add options order', reads(() => d.add(spy({ days: 1 }), spy({ overflow: 'reject' }))));
for (const [n, v] of Object.entries({ d, dt, z, i, ym, tm })) {
  const other = v.add(n === 'ym' ? { months: 14 } : { hours: n === 'd' ? 2400 : 50 });
  out(n + ' until', () => [v.until(other), v.since(other), v.until(String(other)), other.until(v), v.until(v)]);
  out(n + ' compare', () => { const C = v.constructor; return [C.compare(v, other), C.compare(other, v), C.compare(v, v), C.compare(String(v), other)]; });
}
const jp = d.withCalendar('japanese');
out('until calendars', () => d.until(jp));
out('since calendars', () => d.since(jp));
out('compare calendars', () => T.PlainDate.compare(d, jp));
out('until wrong receiver', () => d.until.call(dt, d));
out('compare wrong', () => T.PlainDate.compare({}, d));
out('toString wrong', () => d.toString.call(dt));
out('toJSON wrong', () => d.toJSON.call({}));
console.log('from reads', reads(() => T.PlainDate.from(spy({ year: 2020, month: 1, day: 31 }))));
console.log('dt from reads', reads(() => T.PlainDateTime.from(spy({ year: 2020, month: 1, day: 31, hour: 1 }), spy({ overflow: 'reject' }))));
console.log('zoned from reads', reads(() => T.ZonedDateTime.from(spy({ year: 2020, month: 1, day: 31, timeZone: 'UTC' }), spy({}))));
console.log('with reads', reads(() => d.with(spy({ day: 2 }))));
console.log('duration from reads', reads(() => T.Duration.from(spy({ years: 1, nanoseconds: 2 }))));
console.log('duration with reads', reads(() => du.with(spy({ days: 2 }))));
console.log('round reads', reads(() => du.round(spy({ largestUnit: 'hours', relativeTo: spy({ year: 2020, month: 1, day: 1 }) }))));
out('parse surrogate', () => T.PlainDate.from('2020-01-31\u{d800}'));
out('parse unicode', () => T.PlainDate.from('2020-01-31é'));
out('parse minus sign', () => T.PlainDate.from('−002020-01-31'));
out('reentrant', () => T.PlainDate.from({ year: 2020, get month() { return T.PlainDate.from({ year: 1, month: 2, day: 3 }).month; }, day: 4 }));
