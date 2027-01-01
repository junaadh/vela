// Bigints of 64 bits: each operation, by a number.
import { objects, shared } from 'vela:ffi';
import type { i32, i64, u32, u64, u8 } from 'vela:ffi';

export const PRIME = 0x100000001b3n;
const OFFSET: u64 = 0xcbf29ce484222325n;
const HIGH = 1n << 63n;
const last = new BigUint64Array(4);
const count = shared<u64>(0n);

class Range {
  from: u64 = 0n;
  to: i64 = -1n;
  used = false;

  size(): u64 { return BigInt.asUintN(64, this.to) - (this.from & 0xffn) * 0n; }
}
const ranges = objects(Range, 4);

export function whole(which: i32, a: u64, b: u64, n: u32): u64 {
  switch (which) {
    case 0: return BigInt.asUintN(64, a + b);
    case 1: return BigInt.asUintN(64, a - b);
    case 2: return BigInt.asUintN(64, a * b);
    case 3: return b === 0n ? a : a / b;
    case 4: return b === 0n ? a : a % b;
    case 5: return a & b;
    case 6: return a | b;
    case 7: return a ^ b;
    case 8: return BigInt.asUintN(64, ~a);
    case 9: return BigInt.asUintN(64, -a);
    case 10: return BigInt.asUintN(64, a << BigInt(n));
    case 11: return a >> BigInt(n);
    case 12: return BigInt.asUintN(64, a << 13n) | a >> 51n;
    case 13: return (a * b + a) & 0xffffffffffn;
    case 14: return BigInt.asUintN(48, a) + BigInt.asUintN(1, b);
    case 15: return a / 10n + a % 10n + a / (1n << 40n);
    case 16: return BigInt(n) * BigInt(n) + BigInt(n);
    case 17: return a > b ? a - b : b - a;
    case 18: { let c: u64 = a >> 1n; c += b >> 1n; c++; c ^= HIGH; c >>= 3n; c |= 1n; c--; return c; }
    case 19: return BigInt.asUintN(64, a * b * a + b * 0x9e3779b97f4a7c15n - (a << 7n));
    case 20: return BigInt.asUintN(64, (a & b) * -1n + (a | -1n) + (a ^ -5n) + (-3n & b) + (-7n | -a));
    case 21: return 2n ** 64n - 1n - (a >> 1n);
    default: return PRIME;
  }
}

export function below(which: i32, a: i64, b: i64, c: u64, n: u32): i64 {
  switch (which) {
    case 0: return BigInt.asIntN(64, a + b);
    case 1: return BigInt.asIntN(64, a - b);
    case 2: return BigInt.asIntN(64, a * b);
    case 3: return b === 0n ? a : BigInt.asIntN(64, a / b);
    case 4: return b === 0n ? a : a % b;
    case 5: return a & b;
    case 6: return a | b;
    case 7: return a ^ b;
    case 8: return ~a;
    case 9: return BigInt.asIntN(64, -a);
    case 10: return BigInt.asIntN(64, a << BigInt(n));
    case 11: return a >> BigInt(n);
    case 12: return BigInt.asIntN(13, a) + BigInt.asIntN(1, b) + BigInt.asIntN(63, a);
    case 13: return a / 1000n + a % 1000n + a / -7n + a % -7n;
    case 14: return (a >> 60n) * 5n + (b >> 62n);
    case 15: return BigInt.asIntN(64, c) ^ a;
    case 16: return BigInt(n | 0) * -3n;
    case 17: return a & 0xffn;
    case 18: return BigInt((a < b ? 1 : 0) + (a <= b ? 2 : 0) + (a > b ? 4 : 0) + (a >= b ? 8 : 0) + (a === b ? 16 : 0) + (a !== b ? 32 : 0));
    case 19: return BigInt((a < c ? 1 : 0) + (a <= c ? 2 : 0) + (c > a ? 4 : 0) + (a >= c ? 8 : 0) + (a === c ? 16 : 0) + (c !== a ? 32 : 0));
    case 20: return BigInt((c < HIGH ? 1 : 0) + (c ? 2 : 0) + (!a ? 4 : 0));
    case 21: switch (a) { case 0n: return 1n; case -1n: return 2n; case 1n: return 3n; default: return 4n; }
    default: return 0n;
  }
}

export function numbers(a: u64, b: i64): number {
  return Number(a) + Number(b) * 3 + Number(a & 0xfffffn) + Number(b >> 20n);
}

/** FNV-1a. */
export function hash(bytes: Uint8Array): u64 {
  let sum: u64 = OFFSET;
  for (let i = 0; i < bytes.length; i++) sum = BigInt.asUintN(64, (sum ^ BigInt(bytes[i]!)) * PRIME);
  return sum;
}

/** Arrays: what is written is kept by its last 64 bits, and what is written beside them is not. */
export function arrays(out: BigInt64Array, x: BigUint64Array, k: u64): u64 {
  let sum: u64 = 0n;
  for (let i = 0; i < x.length; i++) {
    out[i] = x[i]! * k;
    sum ^= x[i]!;
  }
  out[out.length] = 1n;
  if (out.length > 0) { out[0]! += 5n; out[0]!++; }
  last[3] = -1n;
  return sum ^ last[3]!;
}

export function kept(at: u8, a: u64, b: i64): u64 {
  const range = ranges[at & 3]!;
  range.from = a;
  range.to = b;
  range.used = true;
  count.value = BigInt.asUintN(64, count.value + 1n);
  return BigInt.asUintN(64, range.size() + range.from) ^ count.value;
}

/** What 64 bits do not hold stops the program, and so does dividing by 0. */
export function stops(which: i32, a: u64, b: u64, c: i64): u64 {
  switch (which) {
    case 0: return a + b;
    case 1: return a - b;
    case 2: return a * b;
    case 3: return a / b;
    case 4: { let d: i64 = c; d -= 1n; return BigInt.asUintN(64, d); }
    case 5: return last[Number(a & 7n)]!;
    case 6: { let d: u64 = a; d++; return d; }
    default: return 0n;
  }
}
