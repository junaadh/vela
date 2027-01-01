// Prints what each operation of big.ts gives for many bigints, as a sum: as big.c does.
import * as big from './big.ts';
let state = 88172645;
const word = () => { state ^= state << 13; state ^= state >>> 17; state ^= state << 5; return state >>> 0; };
const edges = [0n, 1n, 2n, 10n, 0xffn, 0x7fffffffn, 0xffffffffn, 1n << 32n, 1n << 53n, (1n << 63n) - 1n, 1n << 63n, (1n << 63n) + 1n, (1n << 64n) - 1n, (1n << 64n) - 2n, 7n, (1n << 64n) - 1000n];
const number = () => {
  const kind = word() % 4;
  if (kind === 0) return edges[word() % 16];
  const made = BigInt(word()) << 32n | BigInt(word());
  return kind === 1 ? made >> BigInt(word() % 64) : made;
};
let sum = 0n;
const add = (value) => { sum = BigInt.asUintN(64, (sum ^ BigInt.asUintN(64, value)) * 0x100000001b3n); };
const say = (name) => { console.log(name, sum.toString(16)); sum = 0n; };
const int = (value) => BigInt.asIntN(64, value);
for (let which = 0; which < 23; which++) {
  for (let i = 0; i < 5000; i++) add(big.whole(which, number(), number(), word() % 70));
  say('whole ' + which);
  for (let i = 0; i < 5000; i++) { const a = int(number()), b = int(number()); add(big.below(which, a, b, number(), word() % 70)); }
  say('below ' + which);
}
const f = new Float64Array(1), u = new BigUint64Array(f.buffer);
for (let i = 0; i < 5000; i++) { const a = number(); f[0] = big.numbers(a, int(number())); add(u[0]); }
say('numbers');
for (let i = 0; i < 50; i++) { const bytes = new Uint8Array(word() % 100); for (let j = 0; j < bytes.length; j++) bytes[j] = word(); add(big.hash(bytes)); }
say('hash');
for (let i = 0; i < 500; i++) {
  const x = new BigUint64Array(word() % 12), out = new BigInt64Array(word() % 12);
  for (let j = 0; j < x.length; j++) x[j] = number();
  add(big.arrays(out, x, number()));
  for (let j = 0; j < out.length; j++) add(out[j]);
}
say('arrays');
for (let i = 0; i < 500; i++) { const a = number(); add(big.kept(word() & 255, a, int(number()))); }
say('kept');
for (const [which, a, b, c] of [[0, 5n, 6n, 0n], [1, 6n, 5n, 0n], [2, 1n << 32n, (1n << 32n) - 1n, 0n], [3, 7n, 2n, 0n], [4, 0n, 0n, 1n - (1n << 63n)], [5, 3n, 0n, 0n], [6, (1n << 64n) - 2n, 0n, 0n]]) add(big.stops(which, a, b, c));
say('stops');
