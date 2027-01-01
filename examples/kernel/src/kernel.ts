import { bytes } from 'vela:ffi';
import type { u32 } from 'vela:ffi';
import { startClock } from '#machine';
import { sleep, time } from './clock.ts';
import { allocate, release, used } from './pages.ts';
import { print, printNumber } from './print.ts';

// What the assembly calls has to be exported from here.
export { interrupt } from '#machine';

/** What boot/arm.S and boot/x86.S jump to. */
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

  startClock();
  const tick = bytes('tenths of a second: ');
  for (let i = 0; i < 3; i++) {
    sleep(2);
    line(tick, time());
  }
}

function line(text: Uint8Array, value: u32): void {
  print(text);
  printNumber(value);
  const end = bytes('\n');
  print(end);
}
