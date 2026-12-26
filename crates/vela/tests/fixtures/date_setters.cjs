'use strict';
const zones = ['UTC', 'America/New_York', 'Australia/Lord_Howe', 'Pacific/Apia'];
const times = [0, -1, 1710054000000, 1699164000000, -62198755200000, 8.64e15, NaN, 1325239200000];
const names = ['Milliseconds', 'Seconds', 'Minutes', 'Hours', 'Date', 'Month', 'FullYear'];
const values = [[0], [5], [-1], [1.9], [-1.9], [70], [2], [1e9], [NaN], [Infinity], [2024, 1, 29], [1, 2, 3, 4], [24, 60, 60, 1000], []];
for (const zone of zones) {
  process.env.TZ = zone;
  for (const name of names) {
    for (const set of ['set' + name, 'setUTC' + name]) {
      const out = [];
      for (const t of times) {
        for (const given of values) {
          const d = new Date(t);
          const result = d[set](...given);
          if (!Object.is(result, d.getTime())) out.push('differs');
          out.push(result);
        }
      }
      console.log(zone, set, out.join(' '));
    }
  }
}
process.env.TZ = 'UTC';
// Arguments that run the program's code are converted once, in order, also for an invalid date.
const log = [];
const v = (name, n) => ({ valueOf() { log.push(name); return n; } });
for (const t of [0, NaN]) {
  new Date(t).setHours(v('h', 1), v('m', 2), v('s', 3), v('ms', 4), v('extra', 5));
  new Date(t).setMonth(v('month', 1), v('day', 2), v('extra', 3));
  new Date(t).setDate(v('date', 3));
}
console.log(log.join());
// The time is read before the arguments are converted.
const e = new Date(0);
console.log(e.setHours({ valueOf() { e.setTime(1e12); return 1; } }), e.getTime());
class Sub extends Date {}
console.log(new Sub(0).setUTCDate(9), Object.freeze(new Date(0)).setUTCDate(10));
const extra = new Date(0);
extra.own = 1;
console.log(extra.setUTCFullYear(2000), extra.toISOString());
// The class only: V8 words the receiver's message differently.
for (const bad of [{}, null, Object.create(Date.prototype), new Proxy(new Date(0), {})]) {
  try { Date.prototype.setDate.call(bad, 1); } catch (error) { console.log(error.constructor.name); }
}
for (const bad of [1n, Symbol('s')]) {
  try { new Date(0).setDate(bad); } catch (error) { console.log(error.constructor.name, error.message); }
}
