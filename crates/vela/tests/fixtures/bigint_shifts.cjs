'use strict';
// BigInt shifts around and past 128 bits, and by counts past every BigInt.
const show = (value) => console.log(String(value));
const edges = [0n, 1n, 3n, (1n << 32n) - 1n, 1n << 63n, (1n << 64n) - 1n, 1n << 64n, 12345678901234567890n,
  (1n << 96n) + 7n, 1n << 126n, (1n << 127n) - 1n, 1n << 127n, (1n << 128n) - 1n, 1n << 200n];
const values = edges.flatMap((n) => [n, -n, -n - 1n]);
for (const a of values) {
  show([0n, 1n, 31n, 63n, 64n, 65n, 127n, 128n, 129n, 300n].flatMap((c) => [a << c, a >> c, a << -c, a >> -c]).join());
  for (const c of [1n << 64n, 1n << 130n, -(1n << 64n), -(1n << 130n), (1n << 127n) - 1n, -(1n << 127n)]) {
    for (const shift of [() => a << c, () => a >> c]) {
      try { show(shift()); } catch (error) { show(error.constructor.name + ' ' + error.message); }
    }
  }
}
