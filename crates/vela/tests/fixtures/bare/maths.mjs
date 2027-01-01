// Prints, for each function of maths.ts, a sum over the bits of what it gives for many numbers: as maths.c does.
import { maths } from './maths.ts';
let state = 0;
const word = () => { state ^= state << 13; state ^= state >>> 17; state ^= state << 5; return state >>> 0; };
const f = new Float64Array(1), u = new Uint32Array(f.buffer);
const edges = [0, -0, 1, -1, 0.5, -0.5, 2, NaN, Infinity, -Infinity, 5e-324, 1.7976931348623157e308, 710.3, -745.2, 22, 65520];
const sizes = [1, 4, 100, 2000, 1e-9, 1e6, 1e22, 1e300];
const number = () => {
  const kind = word() % 8;
  if (kind === 0) return edges[word() % 16];
  if (kind === 1) { u[0] = word(); u[1] = word(); return f[0]; }
  if (kind === 2) return (word() % 400) - 200;
  const size = sizes[word() % 8];
  return (word() / 4294967296 - 0.5) * size;
};
for (let which = 0; which < 26; which++) {
  let sum = 2166136261;
  state = 88172645;
  for (let i = 0; i < 20000; i++) {
    const x = number(), y = number();
    f[0] = maths(which, x, y);
    if (f[0] !== f[0]) u[0] = u[1] = 1;
    sum = Math.imul(Math.imul(sum ^ u[0], 16777619) ^ u[1], 16777619);
  }
  console.log(which, (sum >>> 0).toString(16));
}
