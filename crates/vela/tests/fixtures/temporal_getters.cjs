// Getters read without a host call, until/since with text, from fields, Now.instant, Date's
// UTC getters, toTemporalInstant and DateTimeFormat. Synchronous; compare with
// temporal_getters.node.txt (Node v26.12.1).
'use strict';
const T = Temporal;
const out = (label, f) => {
  try { const v = f(); console.log(label, Array.isArray(v) ? JSON.stringify(v.map((x) => typeof x === 'bigint' ? String(x) : x === undefined ? 'u' : x)) : String(v)); }
  catch (e) { console.log(label, 'throws', e.constructor.name); }
};
const values = [new T.PlainDate(2020, 12, 31), new T.PlainDate(2020, 1, 1).withCalendar('japanese'), new T.PlainTime(1, 2, 3, 4, 5, 6),
  new T.PlainDateTime(2021, 3, 4, 5, 6), T.ZonedDateTime.from('2020-03-08T12:00[America/New_York]'), T.Duration.from('-P1Y2M3W4DT5H6M7.008009010S'),
  new T.Instant(-1n), new T.PlainYearMonth(2020, 2), new T.PlainMonthDay(2, 29)];
for (const v of values) {
  const proto = Object.getPrototypeOf(v);
  const names = Object.getOwnPropertyNames(proto).filter((n) => Object.getOwnPropertyDescriptor(proto, n).get);
  // Twice, so that the second read is from the site's cache.
  for (let i = 0; i < 2; i++) out(proto[Symbol.toStringTag], () => names.map((n) => v[n]));
  out(proto[Symbol.toStringTag] + ' wrong', () => Object.create(proto)[names[1]]);
  out(proto[Symbol.toStringTag] + ' call', () => names.map((n) => Object.getOwnPropertyDescriptor(proto, n).get.call(v)));
}
const d = new T.PlainDate(2020, 1, 31);
out('getter other class', () => Object.getOwnPropertyDescriptor(T.PlainDate.prototype, 'year').get.call(new T.PlainDateTime(2020, 1, 1)));
out('getter no class', () => Object.getOwnPropertyDescriptor(T.PlainDate.prototype, 'year').get.call({}));
out('one site', () => [d, { year: 1 }, { get year() { return 2; } }, new T.PlainYearMonth(1999, 1), d].map((o) => o.year));
for (const [v, s] of [[d, '2021-03-04'], [new T.PlainTime(1), '02:30'], [new T.PlainDateTime(2020, 1, 1), '2020-02-02T01:00'],
  [values[4], '2021-01-01T00:00[America/New_York]'], [new T.Instant(0n), '2020-01-01T00:00Z'], [values[7], '2021-05']]) {
  const tag = v[Symbol.toStringTag];
  out(tag + ' until text', () => [String(v.until(s)), String(v.since(s))]);
  out(tag + ' until bad', () => v.until('nonsense'));
  out(tag + ' wrong receiver', () => v.until.call({}, 'nonsense'));
  out(tag + ' from text', () => String(v.constructor.from(s)));
}
out('until other calendar', () => d.until('2021-03-04[u-ca=japanese]'));
out('until other zone', () => values[4].until('2021-01-01T00:00[Europe/London]', { largestUnit: 'days' }));
out('until other zone plain', () => String(values[4].until('2021-01-01T00:00[Europe/London]')));
out('duration from text', () => [String(T.Duration.from('PT1H')), String(T.Duration.from(T.Duration.from('PT1H')))]);
const seen = [];
const bag = (o) => new Proxy(o, { get(t, k) { seen.push('get ' + String(k)); const v = t[k]; return v === undefined || typeof v !== 'number' ? v : { valueOf() { seen.push('valueOf ' + k); return v; } }; } });
const from = (o, options) => { seen.length = 0; let r; try { r = String(T.PlainDate.from(bag(o), options)); } catch (e) { r = e.constructor.name; } return r + ' | ' + seen.join(','); };
out('from fields', () => from({ year: 2020, month: 1, day: 31 }));
out('from code', () => from({ year: 2020, monthCode: 'M02', day: 3 }));
out('from disagree', () => from({ year: 2020, month: 1, monthCode: 'M02', day: 3 }));
out('from constrain', () => from({ year: 2021, month: 14, day: 99 }));
out('from reject', () => from({ year: 2021, month: 2, day: 29 }, { overflow: 'reject' }));
out('from no year', () => from({ month: 2, day: 2 }));
out('from no day', () => from({ year: 1, month: 2 }));
out('from empty', () => from({}));
out('from zero', () => from({ year: 1, month: 0, day: 1 }));
out('from infinity', () => from({ year: Infinity, month: 1, day: 1 }));
out('from bad code', () => from({ year: 2020, monthCode: 'x', day: 1 }));
out('from bad options', () => from({ year: 2020, month: 1, day: 1 }, 1));
out('from calendar', () => from({ calendar: 'japanese', era: 'reiwa', eraYear: 2, month: 1, day: 1 }));
out('now', () => [T.Now.instant.name, T.Now.instant.length, 'prototype' in T.Now.instant, Object.keys(T.Now).length, Object.getOwnPropertyNames(T.Now).join(), T.Now.instant() instanceof T.Instant, T.Now.instant.call(null, 1) instanceof T.Instant]);
out('now new', () => new T.Now.instant());
out('toTemporalInstant', () => [String(new Date(0).toTemporalInstant()), String(new Date(-1).toTemporalInstant()), String(new Date(8.64e15).toTemporalInstant())]);
out('toTemporalInstant again', () => String(new Date(5).toTemporalInstant()));
out('toTemporalInstant invalid', () => new Date(NaN).toTemporalInstant());
out('toTemporalInstant wrong', () => Date.prototype.toTemporalInstant.call({}));
const utc = ['getUTCFullYear', 'getUTCMonth', 'getUTCDate', 'getUTCDay', 'getUTCHours', 'getUTCMinutes', 'getUTCSeconds', 'getUTCMilliseconds'];
for (const t of [0, -1, 1580479506007, -62198755200001, 8.64e15, -8.64e15, NaN]) out('utc ' + t, () => utc.map((n) => new Date(t)[n]()));
out('utc wrong', () => Date.prototype.getUTCDay.call({}));
class D extends Date { getUTCDay() { return 'own ' + super.getUTCDay(); } }
out('utc subclass', () => new D(0).getUTCDay());
const f = new Intl.DateTimeFormat('en-US', { timeZone: 'America/New_York' }), g = new Intl.DateTimeFormat('en-US', { timeZone: 'Asia/Kolkata', timeZoneName: 'short', hour: 'numeric', minute: '2-digit' }),
  h = new Intl.DateTimeFormat('en-US', { dateStyle: 'full', timeStyle: 'full', timeZone: 'America/New_York' });
for (const t of [1580479506007, 1720000000000]) out('format ' + t, () => [f.format(t), g.format(t), h.format(t), f.format(new Date(t))]);
out('format number forms', () => [f.format('0'), f.format(true), f.format(null), f.format({ valueOf: () => 0 }), f.format({ [Symbol.toPrimitive]: (hint) => hint.length })]);
out('format bigint object', () => f.format({ valueOf: () => 1n }));
out('format bigint', () => f.format(1n));
out('format object', () => f.format({}));
