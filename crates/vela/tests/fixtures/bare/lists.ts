import type { i32, u32 } from 'vela:ffi';
class Inner { width: i32 = 4; cells = new Float64Array(40); }
export class List {
  length: i32 = 5;
  width: i32 = 4;
  size = 3;
  data = new Float64Array(40);
  bytes = new Uint8Array(40);
  inner = new Inner();

  grow(): void { if (this.length < 12) this.length = (this.length + 1) | 0; }
  widen(): void { this.width = (this.width + 1) | 0; }

  /** Its own length goes down while it counts. */
  shrink(): number { let n = 0; for (let i = 0; i < this.length; i++) { n += this.data[i]! + 1; if (i % 2 === 0) this.length = (this.length - 1) | 0; } return n; }
  /** A call changes it. */
  grown(): number { let n = 0; for (let i = 0; i < this.length; i++) { n += this.data[i * 2]! + 1; this.grow(); } return n; }
  /** What the index is made of changes in the loop. */
  moved(h: i32): number {
    let n = 0;
    for (let y = 0; y < h; y++) for (let x = 0; x < 5; x++) { n += this.data[y * this.width + x]! + 1; if (x === 2) this.width = (this.width + y) | 0; if (n !== n) n = 7; }
    return n;
  }
  called(h: i32): number {
    let n = 0;
    for (let y = 0; y < h; y++) for (let x = 0; x < 3; x++) { n += this.data[y * this.width + x]!; if (n !== n) n = 3; this.widen(); if (this.width > 9) this.width = 2; }
    return n;
  }
  even(h: i32, by: number): number {
    let n = 0;
    for (let y = 0; y < h; y++) {
      for (let x = 0; x < this.width; x++) {
        this.data[y * this.width + x]! += x * by;
        this.bytes[(y * this.width + x) * this.size - 2] = y + x;
        n += Math.floor(this.inner.cells[y * this.inner.width + x]! + this.data[y * by + x]!);
        if (n !== n) n = 1;
      }
    }
    return n;
  }
}
/** Small methods, whose arguments are made before what they do. */
class Grid {
  width: i32 = 4;
  turn: i32 = 1;
  cells = new Float64Array(40);
  out = new Float64Array(40);

  at(x: i32, y: i32): number { return this.cells[y * this.width + x]!; }
  put(x: i32, y: i32, value: number): void { this.out[y * this.width + x] = value; }
  inside(x: i32, y: i32): number {
    if (x < 0 || x >= this.width) return 0;
    const place = y * this.width + x;
    return place < 40 ? this.cells[place]! : -1;
  }
  twice(value: number): number { return value * value + value; }
  next(): number { this.turn = (this.turn * 5 + 1) & 15; return this.turn; }
  after(value: number): number { return this.next() * 100 + value; }
  first(value: number, unused: number): number { return value; }
  widen(by: i32): void { this.width = (by & 3) + 3; }

  run(h: i32, by: number): number {
    let sum = 0;
    for (let y = 0; y < h; y++) {
      for (let x = 0; x < this.width; x++) this.put(x, y, this.at(x - 1, y) + this.at(x, y) * 2 + this.inside(x + 1, y));
      for (let x = 0; x < 5; x++) {
        sum += this.after(this.turn) + this.twice(this.cells[x + y]!) + this.first(this.turn, this.next());
        if (x === 3) this.widen(y);
        sum += this.at(x, y) * by;
        if (sum !== sum) sum = 5;
      }
    }
    for (let i = 0; i < 40; i++) if (this.out[i]! > -1e9) sum += this.out[i]! * i;
    return sum + this.width;
  }
}

/** The same object by two names. */
export function two(a: List, b: List, h: i32): number {
  let n = 0;
  for (let y = 0; y < h; y++) for (let x = 0; x < 4; x++) { n += a.data[y * a.width + x]!; b.width = (b.width ^ 1) | 0; if (n !== n) n = 2; }
  for (let i = 0; i < a.length; i++) { b.length = (b.length - 1) | 0; n += a.inner.cells[i]! + b.data.length; }
  return n;
}
export function run(seed: u32, h: i32, by: number): number {
  const list = new List();
  const other = new List();
  for (let i = 0; i < 40; i++) { list.data[i] = (seed + i * 7) % 23; list.inner.cells[i] = (seed * 3 + i) % 11; other.data[i] = i; }
  list.width = seed % 9;
  list.length = seed % 14;
  const grid = new Grid();
  for (let i = 0; i < 40; i++) grid.cells[i] = (seed * 5 + i * 3) % 17;
  grid.width = (seed % 5) + 1;
  let sum = grid.run(h, by) + list.even(h, by) * 3 + list.moved(h) + list.called(h) * 5 + list.grown() * 7 + list.shrink() * 11;
  sum += two(list, list, h) * 13 + two(list, other, h) * 17;
  for (let i = 0; i < 40; i++) sum = sum * 1.01 + list.data[i]! + list.bytes[i]! * 2;
  return sum + list.width + list.length * 2 + other.width * 4 + other.length * 8;
}
