// Functions of `Math` that code calls with numbers, and `**`: the same numbers to the last bit,
// and the guesses broken in the middle.
const names = ['acos', 'acosh', 'asin', 'asinh', 'atan', 'atanh', 'cbrt', 'cos', 'cosh', 'exp', 'expm1',
  'log', 'log1p', 'log10', 'log2', 'sin', 'sinh', 'tan', 'tanh', 'round', 'sign'];
const odd = [0, -0, 1, -1, 2, 0.5, -0.5, 1.5, -1.5, 2.5, -2.5, 0.49999999999999994, 3, 10, 1e-7, -1e-7,
  1e300, -1e300, 5e-324, 4503599627370495.5, -4503599627370495.5, 9007199254740993, 2147483647,
  2147483648, -2147483649, Math.PI, 710, -710, Infinity, -Infinity, NaN];
const float = new Float64Array(1), word = new BigUint64Array(float.buffer);
// The bits, so that the last one and the sign of zero show. Not a NaN's: Node's differ by how
// hot it is.
const bits = (x) => { float[0] = x; return x !== x ? 'nan' : word[0].toString(16); };
let hash = 0;
const take = (text) => { for (let i = 0; i < text.length; i++) hash = (hash * 31 + text.charCodeAt(i)) | 0; };

const ones = [
  (x) => Math.acos(x), (x) => Math.acosh(x), (x) => Math.asin(x), (x) => Math.asinh(x), (x) => Math.atan(x),
  (x) => Math.atanh(x), (x) => Math.cbrt(x), (x) => Math.cos(x), (x) => Math.cosh(x), (x) => Math.exp(x),
  (x) => Math.expm1(x), (x) => Math.log(x), (x) => Math.log1p(x), (x) => Math.log10(x), (x) => Math.log2(x),
  (x) => Math.sin(x), (x) => Math.sinh(x), (x) => Math.tan(x), (x) => Math.tanh(x), (x) => Math.round(x),
  (x) => Math.sign(x),
];
const twos = [(x, y) => Math.atan2(x, y), (x, y) => Math.pow(x, y), (x, y) => Math.hypot(x, y), (x, y) => x ** y];
const powers = [(x) => x ** 2, (x) => x ** 0.5, (x) => 2 ** x, (x) => x ** -1, (x) => x ** 3];
const all = ones.concat(powers);
for (let k = 0; k < all.length; k++) {
  const f = all[k];
  let last = '';
  for (let round = 0; round < 300; round++) for (const x of odd) last = bits(f(x));
  console.log(k, odd.map((x) => bits(f(x))).join(' '));
  take(last);
}
for (let k = 0; k < twos.length; k++) {
  const f = twos[k];
  for (let round = 0; round < 20; round++) for (const x of odd) for (const y of odd) take(bits(f(x, y)));
  console.log(k, hash, odd.map((x) => bits(f(x, 0.5))).join(' '), odd.map((y) => bits(f(-8, y))).join(' '));
}

// In loops, with what a step takes from the one before: one NaN goes into the next call.
function loops(n) {
  let sum = 0, last = -1;
  for (let i = 0; i < n; i++) {
    const x = (i % 37) * 0.25 - 4;
    last = Math.log(last);
    sum += Math.sin(x) + Math.round(x) + Math.sign(x) + Math.atan2(x, 2) + Math.pow(x, 2) + x ** 0.5 % 1;
    if (i % 5000 === 0) take(bits(last) + bits(sum));
  }
  return [sum, bits(last)];
}
console.log(loops(200000).join(' '), hash);

// Arguments that are no numbers, in the middle: converted in order, once.
const seen = [];
const object = { valueOf() { seen.push('a'); return 2; } };
const other = { valueOf() { seen.push('b'); return 3; } };
function converted(x, y) { return [Math.pow(x, y), Math.atan2(x, y), Math.hypot(x, y), Math.log(x), x ** y]; }
for (let i = 0; i < 3000; i++) converted(i, 2);
console.log(converted(object, other).join(), converted('4', true).join(), converted(null, undefined).join(), seen.join(''));
for (const bad of [1n, Symbol('s')]) {
  try { converted(bad, 2); } catch (error) { console.log(error.constructor.name); }
}
console.log((() => { let r; for (let i = 0; i < 5000; i++) r = (i < 4990 ? BigInt(0) + 3n : 2n) ** 5n; return String(r); })());

// Another function in its place, in the middle of a loop and of a caller.
const sin = Math.sin, power = Math.pow;
function swapped(n) {
  let sum = 0;
  for (let i = 0; i < n; i++) {
    if (i === n - 1000) Math.sin = (x) => x + 1;
    sum += Math.sin(i % 10);
  }
  Math.sin = sin;
  return sum;
}
const twice = (x) => Math.pow(x, 2) + Math.exp(0);
let total = 0;
for (let i = 0; i < 20000; i++) {
  if (i === 15000) Math.pow = (a, b) => a - b;
  total += twice(i % 100);
}
Math.pow = power;
console.log(swapped(100000), total);

// Objects with methods of these names, in loops: theirs are called.
const logger = { count: 0, log(x) { this.count += x; }, exp: (x) => x * 2, sign: () => 7, round: (x) => -x, pow: (a, b) => a + b };
function own(n) {
  let sum = 0;
  for (let i = 0; i < n; i++) {
    logger.log(1);
    sum += logger.exp(i) + logger.sign(i) + logger.round(i) + logger.pow(i, 1);
  }
  return sum;
}
console.log(own(100000), logger.count);
// `Math` is a name like any other where a function has its own.
function shadow(Math, n) { let sum = 0; for (let i = 0; i < n; i++) sum += Math.log(i) + Math.round(i); return sum; }
console.log(shadow(globalThis.Math, 50000), shadow({ log: () => 1, round: () => 2 }, 50000), shadow(globalThis.Math, 50000));
