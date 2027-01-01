// The pages of memory, and who has them: a table of objects, as a kernel keeps one.
import { objects } from 'vela:ffi';
import type { u16, u32 } from 'vela:ffi';
import { MEMORY } from '#machine';

export const PAGE_SIZE = 4096;

/** What is known of a page. In memory it is a structure of C. */
export class Page {
  address: u32 = 0;
  owner: u16 = 0;
  used = false;
}

// There from the start, and for good.
const pages = objects(Page, 256);
const counted = new Uint32Array(1);

/** Gives `owner` a page that is free: its address, and 0 when there is none. */
export function allocate(owner: u16): u32 {
  for (let i = 0; i < pages.length; i++) {
    const page = pages[i]!;
    if (page.used) continue;
    page.used = true;
    page.owner = owner;
    page.address = (MEMORY + i * PAGE_SIZE) >>> 0;
    counted[0] = counted[0]! + 1;
    return page.address;
  }
  return 0;
}

/** Takes back all that `owner` has: how many pages it was. */
export function release(owner: u16): u32 {
  let count: u32 = 0;
  for (let i = 0; i < pages.length; i++) {
    const page = pages[i]!;
    if (!page.used || page.owner !== owner) continue;
    page.used = false;
    count = (count + 1) >>> 0;
  }
  counted[0] = counted[0]! - count;
  return count;
}

export const used = (): u32 => counted[0]! >>> 0;
