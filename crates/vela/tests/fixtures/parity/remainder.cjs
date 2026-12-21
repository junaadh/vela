'use strict';
const vals = [0, -0, 1, -1, 2, -2, 3, -7, 7, 2147483647, -2147483648, 2147483648, -2147483649, 4294967296, 0.5, -0.5, 1.5, -2.5, NaN, Infinity, -Infinity, 1e21, -1e-7, 9007199254740991];
const show = (x) => (Object.is(x, -0) ? '-0' : String(x));
const out = [];
for (const a of vals) {
  const row = [];
  for (const b of vals) row.push(show(a % b));
  out.push(show(a) + ': ' + row.join(' '));
}
// Typed (number-annotated) paths and a loop, so both handlers run.
function remNum(a, b) { return a % b; }
let acc = 0;
for (let i = -50; i < 50; i++) for (let j = -7; j < 8; j++) acc += Object.is(remNum(i, j), -0) ? 1000 : remNum(i, j) || 0;
out.push('acc ' + acc);
out.push(['-4 % 2', show(-4 % 2), '4 % -2', show(4 % -2), '-2147483648 % -1', show(-2147483648 % -1), "'7' % 3", show('7' % 3)].join(' '));
module.exports = out.join('\n');
