// BigInts in compiled code: the operators the runtime does for it, over the edges of the forms a
// BigInt is kept in, and values made faster than collections free them.
const edges = [0n, 1n, -1n, 2n, -2n, 63n, 64n, -64n, 100n, 127n, 128n];
for (const power of [46n, 63n, 64n, 127n, 128n, 200n]) for (const at of [-1n, 0n, 1n]) edges.push((1n << power) + at, -(1n << power) + at);
let hash = 0;
const take = (x) => { const text = String(x); for (let i = 0; i < text.length; i++) hash = (hash * 31 + text.charCodeAt(i)) | 0; };
const shown = (f, x, y) => { try { return String(f(x, y)); } catch (error) { return error.constructor.name; } };

const ops = [
  (a, b) => a + b, (a, b) => a - b, (a, b) => a * b, (a, b) => a / b, (a, b) => a % b,
  (a, b) => a & b, (a, b) => a | b, (a, b) => a ^ b, (a, b) => a < b, (a, b) => a <= b,
  (a, b) => a > b, (a, b) => a >= b, (a, b) => a === b, (a, b) => a == b, (a, b) => a >>> b,
  (a, b) => BigInt.asUintN(64, a * b), (a, b) => BigInt.asIntN(64, a + b),
];
for (let k = 0; k < ops.length; k++) {
  for (let round = 0; round < 4; round++) for (const a of edges) for (const b of edges) take(shown(ops[k], a, b));
  console.log(k, hash, shown(ops[k], edges[40], edges[3]), shown(ops[k], 7n, -2n), shown(ops[k], 1n, 0n));
}
const shifts = [(a, b) => a << b, (a, b) => a >> b, (a, b) => a ** b];
const counts = [0n, 1n, 2n, 5n, 63n, 64n, 65n, 127n, 128n, -1n, -64n, -128n];
for (let k = 0; k < shifts.length; k++) {
  for (let round = 0; round < 30; round++) for (const a of edges) for (const b of counts) take(shown(shifts[k], a, b));
  console.log('shift', k, hash, shown(shifts[k], 3n, 40n), shown(shifts[k], -5n, -3n), shown(shifts[k], 1n, 1n << 70n));
}
// The same functions of numbers, text and a mix, after they have only seen BigInts.
for (let k = 0; k < ops.length; k++) {
  console.log(k, shown(ops[k], 7, 2), shown(ops[k], 2.5, -1), shown(ops[k], '7', 2n), shown(ops[k], 7n, 2), shown(ops[k], 7, 2n), shown(ops[k], null, 2n));
}

// Made in a loop, and enough of them to be collected: equal ones stay one value.
const M = 0xffffffffffffffffn;
function mix(n) {
  let state = 1n, sum = 0n;
  for (let i = 0; i < n; i++) {
    state = BigInt.asUintN(64, state + 0x9e3779b97f4a7c15n);
    let z = state;
    z = BigInt.asUintN(64, (z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n);
    z = (z ^ (z >> 27n)) * 0x94d049bb133111ebn & M;
    sum ^= z ^ (z >> 31n);
  }
  return sum;
}
const kept = new Map();
for (let round = 0; round < 40; round++) {
  const a = mix(20 + round), b = mix(20000);
  kept.set(a, round);
  take(a); take(b);
}
for (let round = 0; round < 40; round++) take(kept.get(mix(20 + round)));
console.log(mix(100000), hash, kept.size);

// Counters and steps of BigInts, and an error in the middle of a loop.
function count(from, to) { let n = 0n, last = from; for (let i = from; i < to; i++) { n += i; last = i; } let d = last; d--; d++; ++d; return [n, last, d, -d, ~d].join(); }
for (let i = 0; i < 300; i++) take(count(1n << 62n, (1n << 62n) + 50n));
console.log(count(0n, 100000n), count((1n << 64n) - 5n, (1n << 64n) + 5n), hash);
function divide(n) { let sum = 0n; for (let i = 0n; i < n; i++) sum += (1n << 80n) / (900n - i); return sum; }
console.log(shown(divide, 900n).length, shown(divide, 1000n));
