// Operators on BigInts: across the small, 64-bit and large ranges, and their errors.
const out = [];
const log = (...a) => out.push(a.map(String).join(' '));
const err = f => { try { log(f()); } catch (e) { log(e.constructor.name); } };
// Literals in loops, small and too big for a value, across collections.
let t = 1n; for (let i = 0; i < 2000; i++) t = (t * 31n + 7n) % 1000003n; log(t, typeof t);
let big = 0n, junk;
for (let i = 0; i < 3000; i++) {
  big += 123456789012345678901234567890n;
  junk = { s: 'junk-' + i, b: BigInt(i) * 99999999999999999999n, a: new Array(50).fill(i) };
  if (big !== BigInt(i + 1) * 123456789012345678901234567890n) log('bad', i);
}
log(big);
// A loop that never runs, one that runs once, a literal only in a branch.
for (let i = 0; i < 0; i++) log(170141183460469231731687303715884105727n);
for (let i = 0; i < 4; i++) if (i === 2) log(170141183460469231731687303715884105727n, -0n, 0n === -0n);
// Outside loops, called from one.
const f = x => x * 340282366920938463463374607431768211456n + 70368744177663n;
for (let i = 0n; i < 4n; i++) log(f(i), f(-i));
// The edges of the inline form, 2^63 and 2^64.
for (const x of [70368744177663n, 70368744177664n, -70368744177664n, -70368744177665n, 9223372036854775807n, 18446744073709551615n]) {
  log(x, x + 1n, x - 1n, x * x, x / -7n, x % -7n, -x, ~x, x >> 3n, x << 3n, x & 255n, BigInt.asIntN(64, x), BigInt.asUintN(64, x));
}
for (let i = 0; i < 3; i++) {
  err(() => 1n / 0n); err(() => 1n % 0n); err(() => 2n ** -1n); err(() => 1n + 1); err(() => 1n * 2);
  err(() => 1n >>> 0n); err(() => +1n); err(() => 1n << -2n); err(() => 8n >> -100n); err(() => -8n >> 1000000n); err(() => 1n << 2000000000n);
}
for (let i = 0; i < 2; i++) log(1n == 1, 1n === 1, 1n < 1.5, 2n > '1', '10' == 10n, 18446744073709551616n == '18446744073709551616', 5n + 'x', !!0n);
const m = new Map(), o = {};
for (let i = 0; i < 3; i++) { m.set(99999999999999999999n, i); m.set(7n, i); o[99999999999999999999n] = i; o[7n] = i; }
log(m.size, m.get(99999999999999999999n), m.get(7n), Object.keys(o).join());
function* g() { for (let i = 0; i < 3; i++) yield 123456789012345678901234567890n + BigInt(i); }
for (const v of g()) log(v);
module.exports = out.join("\n");
