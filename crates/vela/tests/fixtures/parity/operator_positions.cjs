// An operator's errors point where V8 points: a binary expression at its operator, a
// compound assignment at its right operand's position.
const big = 1n;
let s = 2;
const a = 3;
const o = { x: 2 };
const arr = [2];
const where = (f) => {
  try {
    f();
    return 'no error';
  } catch (e) {
    return e.constructor.name + ' ' + e.stack.split('\n')[1].replace(/^.*:(\d+:\d+)\)?$/, '$1');
  }
};
module.exports = [
  where(() => s + big),
  where(() => s = s * big),
  where(() => { s += big; }),
  where(() => { s += a + big; }),
  where(() => s /* c */ - big),
  where(() => { s -= (big); }),
  where(() => { o.x *= big; }),
  where(() => { arr[0] %= big; }),
  where(() => (s) + big),
  where(() => big
    + s),
].join('\n');
