// Local fields of dates and dates from fields, in zones with changes, gaps and overlaps.
const line = (...a) => console.log(...a);
const fields = (d) => [d.getTime(), d.getFullYear(), d.getMonth(), d.getDate(), d.getDay(), d.getHours(), d.getMinutes(), d.getSeconds(), d.getMilliseconds(), d.getTimezoneOffset()].join(' ');
for (const zone of ['UTC', 'America/New_York', 'Asia/Kolkata', 'Europe/London', 'Australia/Lord_Howe', 'Asia/Kathmandu', 'America/Sao_Paulo', 'Pacific/Apia', 'Africa/Casablanca']) {
  process.env.TZ = zone;
  line('==', zone);
  for (const a of [[2024, 2, 10, 1, 59, 59, 999], [2024, 2, 10, 2, 30], [2024, 2, 10, 3], [2024, 10, 3, 0, 59], [2024, 10, 3, 1, 30], [2024, 10, 3, 2], [2024, 2, 31, 1, 30], [2024, 9, 27, 1, 30], [2024, 3, 7, 1, 45], [2024, 9, 6, 2, 15], [2011, 11, 30, 12], [2011, 11, 29, 23, 59], [2018, 10, 4, 0, 30], [1985, 11, 31, 23, 59], [1986, 0, 1], [2100, 6, 1], [2300, 0, 1, 5], [1970, 0]])
    line(a.join(), fields(new Date(...a)));
  for (let t = Date.UTC(2023, 11, 15); t < Date.UTC(2025, 0, 15); t += 86400000 * 9 + 3723004) line(fields(new Date(t)));
  // Back and forth over a change.
  for (const t of [1710053999999, 1710054000000, 1730613599999, 1730613600000, 1710053999999, 1711846799999, 1711846800000]) line(t, fields(new Date(t)));
}
process.env.TZ = 'America/New_York';
const odd = [[NaN, 1], [2024, NaN], [2024, Infinity], [0, 0], [99, 11], [100, 0], [-1, 0], [-0, -0], [2024.9, 1.9, 1.9, 1.9], [2024, -1], [2024, 25, -40], [2024, 0, 1, 25, 61, 61, 1001], [275760, 8, 13], [275760, 8, 12, 19], [-271821, 3, 19], [400001, 0], [1e9, -12e9], [2024, 0, 1, 0, 0, 0, 0.5], [2024, 0, 1, 0, 0, 0, -0.5], [1969, 11, 31, 18, 59, 59, 999], [2024, 0, 1, 1, 1, 1, 1, 99], ['2024', '1'], [2024, null], [2024, undefined], [2024, { valueOf: () => 3 }], [2024, 1, 1e300], [true, false]];
for (const a of odd) { line(a.map(String).join(), fields(new Date(...a)), Object.is(new Date(...a).getTime(), -0), Date.UTC(...a)); }
line(Date.UTC(), Date.UTC(2024), Date.UTC(70), Date.UTC(1e308), Date.UTC.length);
const err = (f) => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
line(err(() => new Date(2024, 1n)), err(() => new Date(2024, Symbol())), err(() => Date.prototype.getHours.call({})), err(() => Date.prototype.getHours.call(1)), err(() => Date.prototype.getTimezoneOffset.call([])));
class Sub extends Date { constructor(...a) { super(...a); this.x = 1; } }
const s = new Sub(2024, 5, 1, 12); line(fields(s), s.x, s instanceof Sub, Object.keys(s));
line(fields(new Date(NaN)), new Date(2024, 5, 1).setMonth(0), new Date(2024, 5, 1).toString(), Date(2024, 1).length > 20);
for (const t of [-1e13, -2.5e12, -5e12, 8.64e15, -8.64e15, 4e12, 1e13, -1]) line(t, new Date(t).getFullYear(), new Date(t).getMonth(), new Date(t).getDay());
for (const a of [[9999, 6, 4], [9999, 11, 31, 23], [10000, 0, 1], [10000, 6, 4], [10399, 6, 4], [12345, 2, 12, 2, 30], [200000, 6, 1], [200000, 0, 1], [1000000, 0], [2024, 1e7], [2024, -24000, 1]]) line(a.join(), fields(new Date(...a)), new Date(2024, 0, 1).setFullYear(...a));
for (const zone of ['Europe/London', 'Asia/Kolkata', 'Asia/Karachi']) { process.env.TZ = zone; line(zone, fields(new Date(-5e12)), fields(new Date(1800, 0))); }
