// A PC with a 64-bit x86 processor: its serial port, its clock, its memory.
import type { u16, u32, u8 } from 'vela:ffi';
import { tick } from './clock.ts';

// In boot/x86.S. A PC's old hardware is not at addresses, but at ports, which have instructions of their own.
declare function writePort(port: u16, value: u8): void;
declare function readPort(port: u16): u8;
declare function handler(): u32;
declare function listen(table: Uint32Array): void;

/** Where memory is free to give away. */
export const MEMORY = 0x1000000;

// The first serial port, a 16550.
const DATA = 0x3f8;
const STATUS = 0x3fd;
const EMPTY = 1 << 5;

export function put(byte: u8): void {
  while ((readPort(STATUS) & EMPTY) === 0) {}
  writePort(DATA, byte);
}

// The two interrupt controllers, 8259s, and the clock, an 8254.
const FIRST = 0x20;
const SECOND = 0xa0;
const CLOCK = 0x40;
/** Interrupts are numbered from here, as the processor has those below for mistakes. */
const INTERRUPTS = 32;
/** The clock counts 1193182 times a second, and cannot wait for a tenth of one: this is a hundredth. */
const HUNDREDTH = 11932;

/** Where the processor goes for each interrupt: four numbers for one. */
const table = new Uint32Array((INTERRUPTS + 1) * 4);
const hundredths = new Uint32Array(1);

/** `tick` is called ten times a second from now on. */
export function startClock(): void {
  const address = handler();
  const at = INTERRUPTS * 4;
  table[at] = ((8 << 16) | (address & 0xffff)) >>> 0;
  table[at + 1] = ((address & 0xffff0000) | 0x8e00) >>> 0;

  // Both start anew, with their first numbers, and who is joined to whom.
  writePort(FIRST, 0x11);
  writePort(SECOND, 0x11);
  writePort(FIRST + 1, INTERRUPTS);
  writePort(SECOND + 1, INTERRUPTS + 8);
  writePort(FIRST + 1, 4);
  writePort(SECOND + 1, 2);
  writePort(FIRST + 1, 1);
  writePort(SECOND + 1, 1);
  // Nothing but the clock.
  writePort(FIRST + 1, 0xfe);
  writePort(SECOND + 1, 0xff);

  writePort(CLOCK + 3, 0x34);
  writePort(CLOCK, HUNDREDTH & 255);
  writePort(CLOCK, HUNDREDTH >> 8);
  listen(table);
}

/** What boot/x86.S calls for an interrupt: only the clock makes any. */
export function interrupt(): void {
  hundredths[0] = (hundredths[0]! + 1) % 10;
  if (hundredths[0] === 0) tick();
  writePort(FIRST, 0x20);
}
