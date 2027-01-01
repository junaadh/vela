import { bytes } from 'vela:ffi';
import type { u32 } from 'vela:ffi';
import { allocate, release, used } from './pages.ts';
import { print, printNumber } from './uart.ts';

/** What boot.S jumps to. */
export function kmain(): void {
  const hello = bytes('hello from TypeScript, with no runtime\n');
  print(hello);

  let last: u32 = 0;
  for (let i = 0; i < 100; i++) last = allocate(i % 3);
  const gave = bytes('pages in use: ');
  line(gave, used());
  const where = bytes('the last is at: ');
  line(where, last);
  const back = bytes('given back by 1: ');
  line(back, release(1));
  line(gave, used());
  // The first that is free is the second page again.
  line(where, allocate(7));
}

function line(text: Uint8Array, value: u32): void {
  print(text);
  printNumber(value);
  const end = bytes('\n');
  print(end);
}
