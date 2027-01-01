import { bytes } from 'vela:ffi';
import type { u32 } from 'vela:ffi';
import { print, printNumber } from './uart.ts';

/** What boot.S jumps to. `pages`: which page each page of memory is, filled here. */
export function kmain(pages: Uint32Array): void {
  const hello = bytes('hello from TypeScript, with no runtime\n');
  print(hello);
  for (let i = 0; i < pages.length; i++) pages[i] = i * 4096;

  const pagesText = bytes('pages: ');
  print(pagesText);
  printNumber(pages.length >>> 0);
  const sumText = bytes(', checksum: ');
  print(sumText);
  printNumber(checksum(pages));
  const end = bytes('\n');
  print(end);
}

function checksum(words: Uint32Array): u32 {
  let sum: u32 = 0;
  for (let i = 0; i < words.length; i++) sum = (Math.imul(sum, 31) + words[i]!) >>> 0;
  return sum;
}
