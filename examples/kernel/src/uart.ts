// The serial port of QEMU's `virt` machine, a PL011.
import { register } from 'vela:ffi';
import type { i32, u32, u8 } from 'vela:ffi';

const DATA = register<u32>(0x09000000);
const FLAGS = register<u32>(0x09000018);
const FULL = 1 << 5;

export function put(byte: u8): void {
  while ((FLAGS.value & FULL) !== 0) {}
  DATA.value = byte;
}

export function print(text: Uint8Array): void {
  for (let i = 0; i < text.length; i++) put(text[i]!);
}

export function printNumber(value: u32): void {
  const digits = new Uint8Array(10);
  let rest: u32 = value;
  let count: i32 = 0;
  for (let i = 0; i < 10; i++) {
    digits[i] = 48 + (rest % 10);
    rest = (rest / 10) >>> 0;
    if (rest === 0) { count = i; break; }
  }
  for (let i = 9; i >= 0; i--) if (i <= count) put(digits[i]! & 255);
}
