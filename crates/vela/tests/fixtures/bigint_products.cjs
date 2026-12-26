'use strict';
// BigInt products, sums and differences around and past 128 bits.
const show = (value) => console.log(String(value));
const edges = [0n, 1n, 3n, (1n << 32n) - 1n, 1n << 63n, (1n << 64n) - 1n, 1n << 64n, 12345678901234567890n,
  (1n << 96n) + 7n, 1n << 126n, (1n << 127n) - 1n, 1n << 127n, (1n << 128n) - 1n, 1n << 200n];
const values = edges.flatMap((n) => [n, -n, -n - 1n]);
for (const a of values) {
  const row = [];
  for (const b of values) row.push(a * b, a + b, a - b);
  show(row.join());
}
const product = 12345678901234567890n * 98765432109876543210n;
show([product === 12345678901234567890n * 98765432109876543210n, new Map([[product, 'found']]).get(98765432109876543210n * 12345678901234567890n)]);
