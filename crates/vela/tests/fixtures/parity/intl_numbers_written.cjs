// Numbers the VM writes itself, and those left to internal/intl: format and formatToParts agree.
const lines = [];
const log = (...values) => lines.push(values.map(String).join(' '));
let seed = 3; const rnd = (n) => (seed = (seed * 1103515245 + 12345) % 2147483648) % n;
const vals = [0, -0, 1, -1, 0.5, -0.5, 1.5, 2.5, 0.0005, 0.0004999, -0.0001, 1e21, 1.23e25, 5e-324, 1.7976931348623157e308, NaN, Infinity, -Infinity, 999.9995, 999999.9999, 1.005, 8.345, 1e-7, 123456789.12345, 1000, 999, 0.1 + 0.2];
for (let i = 0; i < 40; i++) vals.push((rnd(2) ? 1 : -1) * rnd(1e6) / 10 ** rnd(7) * 10 ** rnd(3));
const O = [undefined, { maximumFractionDigits: 0 }, { minimumFractionDigits: 2 }, { style: 'percent' }, { style: 'percent', maximumFractionDigits: 1 }, { style: 'currency', currency: 'USD' }, { style: 'currency', currency: 'EUR', currencyDisplay: 'code' }, { style: 'currency', currency: 'JPY' }, { style: 'currency', currency: 'CHF' }, { useGrouping: false }, { style: 'currency', currency: 'USD', currencySign: 'accounting' }, { minimumFractionDigits: 20, maximumFractionDigits: 20 }, { maximumFractionDigits: 100 }, { style: 'currency', currency: 'USD', currencyDisplay: 'name' }, { minimumIntegerDigits: 3 }, { notation: 'compact' }, { roundingMode: 'halfEven' }, { roundingMode: 'halfEven', maximumFractionDigits: 0 }, { roundingMode: 'trunc' }, { roundingMode: 'trunc', maximumFractionDigits: 0, minimumIntegerDigits: 5 }, { style: 'unit', unit: 'hour', unitDisplay: 'long' }, { style: 'unit', unit: 'byte', signDisplay: 'never', maximumFractionDigits: 0 }];
for (const o of O) { const f = new Intl.NumberFormat('en-US', o); for (const v of vals) { const a = f.format(v), b = f.formatToParts(v).map((p) => p.value).join(''); log(JSON.stringify(o), v, a, a === b); } }
for (const v of vals) log(v, v.toLocaleString(), v.toLocaleString('en-US', { style: 'percent' }));
for (const type of ['cardinal', 'ordinal']) { const p = new Intl.PluralRules('en', { type }); log(vals.map((v) => p.select(v)).join(), [1, 2, 3, 4, 11, 12, 13, 21, 22, 23, 101, 111].map((v) => p.select(v)).join()); }
const r = new Intl.RelativeTimeFormat('en'); log(vals.filter(Number.isFinite).map((v) => r.format(v, 'day')).join('|'));
module.exports = lines.join('\n');
