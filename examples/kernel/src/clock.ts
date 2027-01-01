// Time, in tenths of a second: the machine's clock calls `tick`.
import { shared } from 'vela:ffi';
import type { u32 } from 'vela:ffi';

// In the assembly of each machine.
declare function wait(): void;

/** How many there were. The interrupt changes it while the rest of the kernel looks. */
const ticks = shared<u32>(0);

export function tick(): void {
  ticks.value = (ticks.value + 1) >>> 0;
}

/** Sleeps for so many tenths of a second. */
export function sleep(tenths: u32): void {
  const end = (ticks.value + tenths) >>> 0;
  while (ticks.value < end) wait();
}

export const time = (): u32 => ticks.value;
