// Prints a sum over the bits of what lists.ts gives, for each of some numbers; lists.c does the same.
import { run } from './lists.ts';
const f = new Float64Array(1), u = new Uint32Array(f.buffer);
for (const by of [0, 1, 2, -1, 0.5, NaN, 3, 1e9]) {
  let sum = 2166136261;
  for (let seed = 0; seed < 200; seed++) {
    for (const h of [-1, 0, 1, 3, 6, 14]) {
      f[0] = run(seed, h, by);
      if (f[0] !== f[0]) u[0] = u[1] = 1;
      sum = Math.imul(Math.imul(sum ^ u[0], 16777619) ^ u[1], 16777619);
    }
  }
  console.log(by, (sum >>> 0).toString(16));
}
