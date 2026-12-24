// Number to string: decimals of few places, their neighbours and everything around the
// limits of that form, by every way a program converts one.
const out = [];
const view = new DataView(new ArrayBuffer(8));
const beside = (n, by) => {
  view.setFloat64(0, n);
  view.setBigUint64(0, view.getBigUint64(0) + by);
  return view.getFloat64(0);
};
const values = [
  0.1, 0.5, 1.5, 57.5, 100.25, 0.000001, 0.0000015, 0.0000001, 0.123456, 0.1234567, 1.000001, 123456.789,
  999999.999999, 999999999.999999, 1000000000.000001, 12345678901.5, 1e15 + 0.5, 4503599627370495.5,
  0.1 + 0.2, 1 / 3, 2 / 3, Math.PI, 1.005, 8.345, 1.23e-7, 5e-324, 1.7976931348623157e308,
  9007199254740992, 1e21, 1e-7, NaN, Infinity, 0, -0,
];
for (const value of values) {
  const near = value === 0 || !Number.isFinite(value) || value === 5e-324 || value > 1e300
    ? [value]
    : [value, beside(value, 1n), beside(value, -1n)];
  for (const positive of near) {
    for (const n of [positive, -positive]) {
      out.push([String(n), n.toString(), n.toString(10), '' + n, `<${n}>`, 'x' + n + 'y', `${n}|${n}`, JSON.stringify([n]), [n, n].join()].join(' '));
    }
  }
}
let sum = 0;
const add = (text) => {
  for (let i = 0; i < text.length; i++) sum = (sum * 31 + text.charCodeAt(i)) % 1000000007;
};
for (let i = -20000; i <= 20000; i++) {
  add(String(i / 1000));
  add('' + i / 1000000);
  add(`${i * 0.1}`);
  add(String(i * 1.01 + 0.005));
}
out.push('sum ' + sum);

module.exports = out.join('\n');
