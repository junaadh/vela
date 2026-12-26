// `Math.max` and `Math.min` of numbers: every pair and triple of the awkward ones.
const values = [0, -0, 1, -1, 0.5, 2147483647, -2147483648, 4294967296, Infinity, -Infinity, NaN];
const show = (n) => (Object.is(n, -0) ? '-0' : String(n));
for (const a of values) {
  const line = [];
  for (const b of values) line.push(show(Math.max(a, b)) + '/' + show(Math.min(a, b)));
  console.log(show(a), line.join(' '));
}
for (const a of values) for (const b of values) {
  console.log([values.map((c) => show(Math.max(...[a, b, c]))).join(), values.map((c) => show(Math.min(a, b, c))).join()].join(' '));
}
console.log(show(Math.max()), show(Math.min()), show(Math.max(1, '2')), show(Math.min(...[3, , 1])), show(Math.max(NaN, { valueOf() { console.log('converted'); return 9; } })));
