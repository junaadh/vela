// Prints, for random inputs, the bits of what each function gives. The same inputs are in cases.txt for C.
import * as k from './kernels.ts';
import { writeFileSync } from 'node:fs';
let seed = 12345; const rnd = () => { seed = (Math.imul(seed, 1103515245) + 12345) | 0; return (seed >>> 0) / 4294967296; };
const specials = [0, -0, 1, -1, 0.5, -0.5, 1.5, 2.5, -2.5, 0.49999999999999994, NaN, Infinity, -Infinity, 2147483647, 2147483648, -2147483648, -2147483649, 4294967295, 4294967296, 1e10, -1e10, 9007199254740991, 9007199254740993, 1e21, -1e300, 5e-324, 255, 255.5, 254.5, 1e9 + 7];
const num = () => { const r = rnd(); return r < 0.4 ? specials[Math.floor(rnd() * specials.length)] : r < 0.6 ? Math.floor(rnd() * 200) - 100 : (rnd() - 0.5) * 10 ** Math.floor(rnd() * 24 - 4); };
const int = (a, b) => a + Math.floor(rnd() * (b - a));
const f = new Float64Array(1), u = new BigUint64Array(f.buffer);
const bits = (x) => { f[0] = Number(x); return x !== x ? 'nan' : u[0].toString(16); };
const raw = (x) => { f[0] = x; return u[0].toString(16); };
const input = [], out = [];
const put = (name, result, args, ...arrays) => { input.push([name, ...args.map(raw), ...arrays.flatMap((a) => [a.length, ...a].map(raw))].join(' ')); return result; };
const show = (name, r, ...arrays) => out.push([name, r === undefined ? '-' : bits(r), ...arrays.flatMap((a) => [...a].map(bits))].join(' '));
const arr = (T, n) => T.from({ length: n }, T === Float64Array || T === Float32Array ? num : () => (rnd() - 0.5) * 2 ** 33);
for (let i = 0; i < 60; i++) {
  const a = arr(Float64Array, int(1, 9)); let n = int(0, 12); put('mean', 0, [n], a); show('mean', k.mean(a, n));
  const o = arr(Float32Array, int(1, 9)), x = arr(Float32Array, int(1, 9)), kk = Math.fround(num()); put('saxpy', 0, [kk], o, x); k.saxpy(o, x, kk); show('saxpy', undefined, o);
  const so = arr(Float32Array, int(1, 40)), sx = arr(Float32Array, int(1, 40)); put('single', 0, [kk], so, sx); k.single(so, sx, kk); show('single', undefined, so);
  const b = arr(Uint8Array, int(1, 20)), s = num() | 0; put('hash', 0, [s], b); show('hash', k.hash(b, s));
  const mx = rnd() * 3 - 2, my = rnd() * 2 - 1, l = int(1, 200); put('mandel', 0, [mx, my, l]); show('mandel', k.mandel(mx, my, l));
  n = int(0, 50); put('calls', 0, [n]); show('calls', k.calls(n));
  const st = arr(Uint32Array, 1); put('order', 0, [], st); show('order', k.order(st), st);
  const oa = arr(Float64Array, int(1, 6)), oi = rnd() < 0.5 ? int(-2, 8) : int(-20, 80) / 10, ov = num(); put('odd', 0, [oi, ov], oa); show('odd', k.odd(oa, oi, ov), oa);
  const ia = arr(Int32Array, int(1, 8)), ik = num(); put('ints', 0, [ik], ia); show('ints', k.ints(ia, ik), ia);
  const sh = num(); put('shape', 0, [sh]); show('shape', k.shape(sh));
  const w = int(1, 9), h = int(1, 9), p = arr(Uint8ClampedArray, int(1, 90)); put('pixels', 0, [w, h], p); k.pixels(p, w, h); show('pixels', undefined, p);
  const da = rnd() < 0.5 ? int(0, 1000) : Math.floor(rnd() * 2 ** int(1, 53)), db = rnd() < 0.3 ? int(0, 12) : arr(Uint32Array, 1)[0], dc = num(); put('divided', 0, [da, db, dc]); show('divided', k.divided(da, db, dc));
  const cx = num(), ck = int(-20, 20); put('chosen', 0, [cx, ck]); show('chosen', k.chosen(cx, ck));
  const ma = arr(Float64Array, int(0, 12)), mb = arr(Int32Array, int(0, 12)).map((x) => x % 16), mc = arr(Uint8Array, int(0, 12)).map((x) => x % 12), mn = rnd() < 0.5 ? int(-2, 14) : num() > 20 ? 13.5 : rnd() * 14 - 1, mk = int(-3, 9); put('mixed', 0, [mn, mk], ma, mb, mc); show('mixed', k.mixed(ma, mb, mc, mn, mk), ma, mb, mc);
  const na = arr(Uint8Array, int(0, 40)), nx = arr(Float64Array, int(0, 40)).map((v) => v % 50), nw = int(-1, 9), nh = int(0, 7), nb = rnd() < 0.6 ? int(-2, 9) : num(); put('nested', 0, [nw, nh, nb], na, nx); show('nested', k.nested(na, nx, nw, nh, nb), na);
  const wn = rnd() < 0.2 ? num() : int(1, 200); put('while_', 0, [wn]); show('while_', k.while_(wn));
}
writeFileSync(process.argv[2], input.join('\n') + '\n'); console.log(out.join('\n'));
