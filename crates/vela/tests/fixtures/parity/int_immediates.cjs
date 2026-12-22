// Small integer constants that an operator holds itself (`add.imm`, `rem.imm`,
// `eq.imm`, ...): every kind of left operand must give what JavaScript gives.
const f = (x) => [x + 1, x - 1, x * 2, x % 3, x === 3, x === 0, x * 0, Object.is(x * 0, -0), x % -3, x + 32767, x * -32768];
const values = [3, -3, 0, -0, 2.5, '3', 'a', null, undefined, true, { valueOf() { return 4; } }, [5], -2147483648, 2147483647, NaN, Infinity, 10n];
const out = values.map((v) => {
  try {
    return JSON.stringify(f(v));
  } catch (e) {
    return e.constructor.name;
  }
});
let s = 0;
for (let i = 0; i < 1000; i++) s = (s * 31 + 7) % 1009;
out.push(s, [1, 2, 3, 6, 9].filter((x) => x % 3 === 0).join());
try {
  ({ valueOf() { throw new RangeError('from valueOf'); } }) % 3;
} catch (e) {
  out.push(e.constructor.name + ': ' + e.message);
}
module.exports = out.join('\n');
