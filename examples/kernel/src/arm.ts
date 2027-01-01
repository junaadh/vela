// QEMU's `virt` machine with a 64-bit ARM processor: its serial port, its clock, its memory.
import { register } from 'vela:ffi';
import type { u32, u8 } from 'vela:ffi';
import { tick } from './clock.ts';

// In boot/arm.S.
declare function listen(): void;
declare function frequency(): u32;
declare function alarm(ticks: u32): void;

/** Where memory is free to give away. */
export const MEMORY = 0x41000000;

// The serial port, a PL011.
const DATA = register<u32>(0x09000000);
const FLAGS = register<u32>(0x09000018);
const FULL = 1 << 5;

export function put(byte: u8): void {
  while ((FLAGS.value & FULL) !== 0) {}
  DATA.value = byte;
}

// The interrupt controller, a GIC.
const CONTROLLER = register<u32>(0x08000000);
const ENABLED = register<u32>(0x08000100);
const PROCESSOR = register<u32>(0x08010000);
const PRIORITY = register<u32>(0x08010004);
const WHICH = register<u32>(0x0801000c);
const DONE = register<u32>(0x08010010);
/** The number of the clock's interrupt. */
const CLOCK = 30;

const tenth = (): u32 => (frequency() / 10) >>> 0;

/** `tick` is called ten times a second from now on. */
export function startClock(): void {
  CONTROLLER.value = 1;
  ENABLED.value = (1 << CLOCK) >>> 0;
  PRIORITY.value = 0xff;
  PROCESSOR.value = 1;
  alarm(tenth());
  listen();
}

/** What boot/arm.S calls for an interrupt. */
export function interrupt(): void {
  const which = WHICH.value;
  if ((which & 1023) === CLOCK) {
    tick();
    alarm(tenth());
  }
  DONE.value = which;
}
