import type { f32, f64, i32, u32, usize } from 'vela:ffi';
import { clamp, SCALE } from './helper.ts';

export function mean(values: Float64Array, count: usize): f64 {
  let total = 0;
  for (let i = 0; i < count; i++) total += values[i]!;
  return total / count;
}
export function sum(a: Float64Array, n: i32): f64 { let t = 0; for (let r = 0; r < n; r++) for (let i = 0; i < a.length; i++) t += a[i]!; return t; }
export function saxpy(out: Float32Array, x: Float32Array, k: f32): void {
  for (let i = 0; i < out.length; i++) out[i] += x[i]! * k;
}
export function single(out: Float32Array, x: Float32Array, k: f32): void {
  for (let i = 0; i < out.length; i++) out[i] = out[i]! + Math.fround(x[i]! * k);
}
export function hash(bytes: Uint8Array, seed: i32): i32 {
  let h: i32 = seed;
  for (let i = 0; i < bytes.length; i++) { h = Math.imul(h ^ bytes[i]!, 16777619); h = (h + i) | 0; }
  return h;
}
export function mandel(x: number, y: number, limit: i32): i32 {
  let a = 0, b = 0;
  for (let i = 0; i < limit; i++) {
    const t = a * a - b * b + x;
    b = 2 * a * b + y; a = t;
    if (a * a + b * b > 4) return i;
  }
  return limit;
}
export const calls = (n: i32): number => { let h = 0; for (let i = 0; i < n; i++) h = add(h, i); return h; };
function add(a: number, b: number): number { return (a * 31 + b) % 1000003; }
function next(state: Uint32Array): u32 {
  let x: u32 = state[0]! >>> 0;
  x = (x ^ (x << 13)) >>> 0; x = (x ^ (x >>> 17)) >>> 0; x = (x ^ (x << 5)) >>> 0;
  state[0] = x; return x;
}
/** Order matters: each call changes what the other reads. */
export function order(state: Uint32Array): number { return next(state) - next(state) * 2 + state[0]! / (next(state) + 1); }
export function odd(a: Float64Array, i: number, v: number): number {
  a[i] = v; a[a.length] = 1; a[-1] = 2;
  return a[i]! + (a[0]! | 0) + (a[99]! > 0 || a[1]! > 0 ? 1 : 0) + clamp(v, -5, 5) * SCALE;
}
export function ints(a: Int32Array, k: number): number {
  let low: number = Infinity, t: i32 = 0;
  outer: for (let i = a.length - 1; i >= 0; i--) {
    for (let j = 0; j <= i; j += 2) { if (a[j]! === a[i]! && j !== i) continue outer; if (a[j]! > 1e9) break outer; }
    low = Math.min(low, a[i]!, k); t = (t + a[i]! * 3) | 0; a[i] = a[i]! * 1.5 + k; a[i]++;
  }
  return low + t;
}
export function shape(x: number): number {
  return Math.round(x) + Math.floor(x) * 2 + Math.ceil(x) * 3 + Math.trunc(x) * 5 + Math.abs(x) + Math.fround(x) + (x >> 3) + (x >>> 29) + (x << 5) + (~x) + Math.clz32(x) + (x % 7) + Math.max(x, -0, 1) + 1 / Math.min(0, -0) * 0;
}
export function pixels(out: Uint8ClampedArray, w: i32, h: i32): void {
  const row = new Float64Array(8);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    row[x & 7] = x * y / 3 - 10;
    out[y * w + x] = row[x & 7]!;
  }
}
export function while_(n: number): number { let c = 0; while (n !== 1) { n = n % 2 === 0 ? n / 2 : n * 3 + 1; c++; if (c > 5000) break; } do { c += 0.5; } while (c < 3); return c; }
export function divided(a: usize, b: u32, c: number): number {
  let sum = 0;
  if (b > 0) { const q = (a / b) >>> 0; sum += q + Math.floor(a / b) + Math.trunc(a / b) * 2 + (a / b | 0) + Math.ceil(a / b); }
  return sum + Math.floor(a / c) + (c / (b + 1) | 0) + a / (b + 1) + Math.floor(c / 3) + (b % 7) * (b % 5);
}
export function chosen(x: number, k: i32): number {
  let sum = 0;
  for (let i = 0; i < 6; i++) {
    switch ((k + i) & 7) {
      case 0: sum += 1;
      case 1: sum += 10; break;
      default: sum += 100;
      case 3: { const y = sum * 2; sum = y; break; }
      case 4: if (i === 2) continue; sum -= 3; break;
      case 5: for (let j = 0; j < 3; j++) { if (j === 1) continue; if (j === 2) break; sum += j + 0.5; } break;
    }
    sum = sum * 2 + 1;
  }
  switch (x) { case 0: return sum; case 1.5: return -sum; case NaN: return 7; default: return sum + named(x & 3); }
}
function named(k: i32): number { switch (k) { case 1: return 11; case 2: case 3: return 23; default: return 0; } }
export function mixed(a: Float64Array, b: Int32Array, c: Uint8Array, n: number, k: i32): number {
  let total = 0, hash: i32 = 0;
  for (let i = 0; i < n; i++) { if (i === k) continue; if (b[i] === 7) break; total += a[i]! * 2; hash = (hash * 31 + b[i]!) | 0; }
  for (let i = k & 3; i <= n; i += 2) { a[i] = b[i]! + c[i]!; c[i] = total; }
  outer: for (let j = 0; j < 3; j++) for (let i = 0; i < a.length; i++) { if (c[i] === 9) break outer; if (c[i] === 8) continue outer; total += a[i]! - b[i + j]!; }
  for (let i = 0; i < a.length * 2 - 1; i++) hash = (hash ^ b[i]!) + i | 0;
  return total + hash;
}

/** Indexes that go up evenly with the inner counter, some of them past the ends, and one of a name that is there twice. */
export function nested(out: Uint8Array, x: Float64Array, w: i32, h: i32, by: number): number {
  let sum = 0;
  const at = 2;
  for (let y = 0; y < h; y++) {
    for (let i = 0; i < w; i++) {
      const place = (y * w + i) * 2;
      out[place] = (x[y * w + i]! * 3 + x[place + 1]!) | 0;
      sum += x[i * by + y]! > 1 ? x[(i << 1) - y]! : 1;
      if (i % 3 === 1) { const at = i * w + y; sum += x[at]!; }
      sum += x[at]! * 2;
      if (sum !== sum) sum = 0;
    }
    for (let i = 1; i <= w; i += 2) out[out.length - i * 2 - y] = y * w - i;
  }
  return sum;
}
