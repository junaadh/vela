// Text and numbers, to whatever the machine writes with.
import type { i32, u32 } from 'vela:ffi';
import { put } from '#machine';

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
