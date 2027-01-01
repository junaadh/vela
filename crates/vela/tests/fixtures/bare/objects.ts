import { objects } from 'vela:ffi';
import type { f32, i32, u16, u32, u8 } from 'vela:ffi';
import { Point } from './point.ts';

/** A page of memory, as a table of a kernel has them. */
export class Page {
  address: u32 = 0;
  users: u16 = 0;
  used = false;
  age = 1.5;
  place = new Point();
  readonly marks = new Uint8Array(6);

  take(by: u32): boolean {
    if (this.used && this.users >= 3) return false;
    this.users = (this.users + 1) & 65535;
    this.used = true;
    this.address = (this.address + by) >>> 0;
    this.marks[this.users] = by;
    this.place.move(by / 3, -1);
    return true;
  }
  drop(): void {
    if (this.users > 0) this.users = (this.users - 1) & 65535;
    this.used = this.users !== 0;
    this.age *= 0.75;
  }
  sum(): number {
    let total = this.address + this.users * 7 + this.age + this.place.x - this.place.y + (this.used ? 0.5 : 0);
    for (let i = 0; i < this.marks.length; i++) total += this.marks[i]! * (i + 1);
    return total;
  }
}

class Random {
  state: u32 = 1;
  calls: i32 = 0;
  constructor(seed: u32, turns: i32) { this.state = (seed * 2 + 1) >>> 0; for (let i = 0; i < turns; i++) this.next(); }
  next(): u32 {
    this.calls = (this.calls + 1) | 0;
    this.state = (Math.imul(this.state, 1664525) + 1013904223) >>> 0;
    return this.state >>> 3;
  }
}

// There from the start, and for good: each call goes on with what the last one left.
const pages = objects(Page, 8);
const other = new Page();
const seen = new Uint32Array(4);

function pick(from: readonly Page[], random: Random): u32 { seen[random.calls & 3]!++; return (random.next() % from.length) >>> 0; }
function older(a: Page, b: Page): boolean { return a.age < b.age; }

export function turn(seed: u32): number {
  const random = new Random(seed, 2);
  const mine = objects(Page, 3);
  let total = 0;
  for (let i = 0; i < 20; i++) {
    const page = pages[pick(pages, random)]!;
    const same = pages[random.next() % 8]!;
    const one = (random.next() & 1) === 0 ? page : other;
    if (one.take(random.next() % 1000)) total += 1; else one.drop();
    // Two names of one object: what is done by one is seen by the other.
    same.place.x = page.place.x + 1;
    if (page === same) total += page.place.x;
    page.marks[random.next() % 9] += 3;
    pages[pick(pages, random)]!.age += random.next() % 5;
    mine[i % 3]!.take(page.address & 255);
    const fresh = new Page();
    fresh.take(i);
    total += fresh.sum() + mine[i % 3]!.sum();
  }
  for (let i = 0; i < pages.length; i++) total = (total * 3 + pages[i]!.sum()) % 1e9;
  return total + other.sum() + seen[1]! + (older(pages[0]!, pages[1]!) ? 1 : 2);
}

export function fill(points: readonly Point[], scale: f32): i32 {
  let made: i32 = 0;
  for (let i = 0; i < points.length; i++) { const p = points[i]!; p.move(i * scale, i); if (p.x > 2) made = (made + 1) | 0; }
  return made;
}
export function far(point: Point): number { return Math.sqrt(point.x * point.x + point.y * point.y); }
