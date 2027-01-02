// What TypeScript says in a few words: loops over what there is, objects taken apart, tables with what is in them,
// arrays that are made where they are given, and parts of arrays.
import { bytes } from 'vela:ffi';
import type { f32, i32, u32, u64 } from 'vela:ffi';

const SCALE = 3, HALF = 1 / 2;
const PRIMES = new Uint8Array([2, 3, 5, 7, 11, 300, -1]);
const WEIGHTS = new Float64Array([0.25, -0.5, SCALE * 2, HALF, 1e300, -0, 1 / 3, NaN, Infinity]);
const SHORT = new Float32Array([0.1, 16777217, -2.5]);
const CLAMPED = new Uint8ClampedArray([-4, 300, 7]);
const LARGE = new BigUint64Array([1n, 0xffffffffffffffffn]);
const TEXT = bytes('a \'text\', ä');

class Point {
  x = 1;
  y = -2;
  kernel = new Float32Array([0.5, 1, 0.25]);
  add(by: Float64Array): void {
    for (const value of by) this.x += value;
    for (const k of this.kernel) this.y += k;
  }
}

class Named {
  id: u32 = 7;
  at = new Point();
  marks = new Uint8Array(4);
  constructor(id: u32, mark: number) {
    this.id = id;
    this.marks[1] = mark;
  }
}

/** Where results go, one after another. */
class Out {
  at: i32 = 0;
  put(to: Float64Array, value: number): void {
    to[this.at] = value;
    this.at = (this.at + 1) | 0;
  }
}

function sum(values: Float64Array): number {
  let total = 0;
  for (const value of values) total += value;
  return total;
}

function letters(text: Uint8Array): number {
  let total = 0;
  for (let letter of text) {
    if (letter === 32) continue;
    letter = letter * 2;
    total = total * 3 + letter;
  }
  return total % 1000003;
}

function set(values: Float64Array, value: number): void {
  const same = values;
  for (let i = 0; i < same.length; i++) same[i] = value + i;
}

/** By way of a part, which is the caller's array all the same. */
function clearEnd(values: Float64Array, from: number): void {
  const end = values.subarray(from);
  set(end.subarray(1), 100);
}

export function tables(to: Float64Array): void {
  const out = new Out();
  for (const prime of PRIMES) out.put(to, prime);
  for (const weight of WEIGHTS) out.put(to, weight);
  for (const one of SHORT) out.put(to, one);
  for (const one of CLAMPED) out.put(to, one);
  for (const one of LARGE) out.put(to, Number(one & 0xffffn));
  for (const one of TEXT) out.put(to, one);
  out.put(to, PRIMES.length + TEXT.length * 100);
  for (let i = 0; i < 30; i += SCALE) out.put(to, i);
  for (let i = 30; i >= 0; i -= SCALE) out.put(to, WEIGHTS[i]! > 0 ? i : -i);
}

export function apart(to: Float64Array, seed: number): void {
  const out = new Out();
  const points = [new Point(), new Point(), new Point()];
  const [first, , last] = points;
  first!.x = seed;
  const { x, y: down, kernel: [k0, , k2] } = first!;
  first!.x = 50;
  out.put(to, x + down * 10 + k0! * 100 + k2! * 1000);
  const [a, b] = WEIGHTS, { length } = WEIGHTS;
  let [c, d] = PRIMES;
  c = c! + 1;
  out.put(to, a! + b! + c + d! + length);
  last!.add(new Float64Array([seed, seed * 2, last!.y]));
  for (const { x, y } of points) {
    out.put(to, x);
    out.put(to, y);
  }
  const names = [new Named(1, 9), new Named(2, seed), new Named(3, points[0]!.x)];
  for (const { id, at, marks } of names) {
    at.x += id;
    out.put(to, at.x * marks[1]! + marks.length);
  }
  names[1]!.marks.subarray(2)[0];
  for (const mark of names[2]!.marks) out.put(to, mark);
}

export function given(to: Float64Array, seed: number): void {
  const out = new Out();
  out.put(to, sum(new Float64Array([1, 2, seed])));
  out.put(to, sum(new Float64Array(5)));
  out.put(to, sum(new Float64Array([0.1, 0.2, 0.3])));
  out.put(to, letters(bytes('some letters')) + letters(bytes('ö')));
  set(new Float64Array(8), 3);
  set(to.subarray(out.at, out.at + 3), seed);
  out.at = (out.at + 3) | 0;
  const point = new Point();
  point.add(to.subarray(0, 2));
  out.put(to, point.x);
  out.put(to, point.y);
}

/** Every way that a part can begin and end. */
export function part(to: Float64Array, values: Float64Array, from: number, until: number): void {
  const some = values.subarray(from, until);
  to[0] = some.length;
  to[1] = some.length > 0 ? some[0]! : -1;
  to[2] = sum(some);
  to[3] = values.subarray(from).length;
  const whole = (from | 0) % 20;
  to[4] = sum(values.subarray(whole));
  to[5] = sum(values.subarray(0, whole));
  to[6] = sum(values.subarray().subarray(whole, (until | 0) % 20));
}

export function change(values: Float64Array, from: number): void {
  clearEnd(values, from);
}

/** Loops that are left, and gone on with, by a name. */
export function found(values: Float64Array, wanted: number): number {
  let count = 0;
  outer: for (const one of values) {
    for (const prime of new Uint8Array([2, 3, 5])) {
      if (one === wanted) break outer;
      if (one % prime === 0) continue outer;
      if (one === prime + 1) break;
      count++;
    }
    count += 100;
  }
  rows: for (const letter of bytes('abc')) {
    for (const one of values) {
      if (one === wanted) continue rows;
      if (one > letter) break rows;
      count += 0.5;
    }
  }
  return count;
}

export function rest(a: number, b: number): number {
  return a % b;
}

export function total(values: BigUint64Array, parts: Float32Array): number {
  let all: u64 = 0n;
  for (const value of values) all = BigInt.asUintN(64, all + value);
  let small: f32 = 0;
  for (const one of parts) small = Math.fround(small + one);
  return Number(all & 0xfffffffn) + small;
}

/** Each row of a picture is a part of it, by a name that another array has around it. */
export function rows(picture: Float64Array, width: i32, out: Float64Array): void {
  const row = out;
  for (let y = 0; y * width < picture.length; y++) {
    const from = picture.subarray(y * width, (y + 1) * width);
    {
      const row = y > 0 ? 2 : 3;
      for (let x = 0; x < from.length; x++) from[x] = from[x]! * row + x;
    }
    const before = picture.subarray((y - 1) * width, y * width);
    for (let x = 0; x < width; x++) {
      const row = picture.subarray(x);
      out[y * width + x] = row[0]! + (before[x]! > 0 ? before[x]! : 0) + from[x + 1]! + from[x]!;
      row[x % 3] = row[x % 3]! + 1;
    }
    for (const value of from) row[y] = row[y]! + value;
  }
  for (let i = 0; i < row.length; i++) {
    const row = picture;
    row[i] = row[i]! - out[i]!;
  }
}
