// The clock: an interrupt ten times a second, by way of the interrupt controller of QEMU's `virt` machine.
import { register, shared } from 'vela:ffi';
import type { u32 } from 'vela:ffi';

// In boot.S.
declare function listen(): void;
declare function wait(): void;
declare function frequency(): u32;
declare function alarm(ticks: u32): void;

const CONTROLLER = register<u32>(0x08000000);
const ENABLED = register<u32>(0x08000100);
const PROCESSOR = register<u32>(0x08010000);
const PRIORITY = register<u32>(0x08010004);
const WHICH = register<u32>(0x0801000c);
const DONE = register<u32>(0x08010010);
/** The number of the clock's interrupt. */
const CLOCK = 30;

/** How many there were. The interrupt changes it while the rest of the kernel looks. */
const ticks = shared<u32>(0);

const tenth = (): u32 => (frequency() / 10) >>> 0;

export function startClock(): void {
  CONTROLLER.value = 1;
  ENABLED.value = (1 << CLOCK) >>> 0;
  PRIORITY.value = 0xff;
  PROCESSOR.value = 1;
  alarm(tenth());
  listen();
}

/** What boot.S calls for an interrupt. */
export function interrupt(): void {
  const which = WHICH.value;
  if ((which & 1023) === CLOCK) {
    ticks.value = (ticks.value + 1) >>> 0;
    alarm(tenth());
  }
  DONE.value = which;
}

/** Sleeps for so many tenths of a second. */
export function sleep(tenths: u32): void {
  const end = (ticks.value + tenths) >>> 0;
  while (ticks.value < end) wait();
}

export const time = (): u32 => ticks.value;
