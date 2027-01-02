// The cube in a terminal: each character is two dots, one above the other.
import { bytes } from 'vela:ffi';
import type { i32, u32 } from 'vela:ffi';
import { draw } from './cube.ts';
import { HEIGHT, Screen, WIDTH } from './screen.ts';

// Of the system's library of C.
declare function write(file: i32, text: Uint8Array): void;
declare function usleep(microseconds: u32): void;

const FRAMES = 300;
/** So many dots of the picture, across and down, are one on the terminal, which makes its edges smooth. */
const FINE = 4;

const screen = new Screen();

/** What is written at once. */
class Text {
  bytes = new Uint8Array(131072);
  length: i32 = 0;

  put(byte: number): void {
    this.bytes[this.length] = byte;
    this.length = (this.length + 1) | 0;
  }

  add(text: Uint8Array): void {
    for (const byte of text) this.put(byte);
  }

  number(value: i32): void {
    if (value >= 100) this.put(48 + Math.floor(value / 100));
    if (value >= 10) this.put(48 + (Math.floor(value / 10) % 10));
    this.put(48 + (value % 10));
  }

  color(channel: Float32Array, x: i32, y: i32): void {
    let sum = 0;
    for (let dy = 0; dy < FINE; dy++) for (let dx = 0; dx < FINE; dx++) sum += channel[(y + dy) * WIDTH + x + dx]!;
    // Light is not what a screen's numbers are: these are about its square root.
    this.number(Math.min(255, Math.floor(Math.sqrt(sum / (FINE * FINE)) * 255)) | 0);
  }

  dot(screen: Screen, x: i32, y: i32): void {
    this.color(screen.red, x, y);
    this.add(bytes(';'));
    this.color(screen.green, x, y);
    this.add(bytes(';'));
    this.color(screen.blue, x, y);
  }
}

const text = new Text();

export function main(): i32 {
  text.add(bytes('\x1b[2J\x1b[?25l'));
  for (let frame = 0; frame < FRAMES; frame++) {
    draw(screen, frame / 30);
    text.add(bytes('\x1b[H'));
    for (let y = 0; y < HEIGHT; y += FINE * 2) {
      for (let x = 0; x < WIDTH; x += FINE) {
        text.add(bytes('\x1b[38;2;'));
        text.dot(screen, x, y);
        text.add(bytes(';48;2;'));
        text.dot(screen, x, y + FINE);
        text.add(bytes('m▀'));
      }
      text.add(bytes('\x1b[0m\n'));
    }
    write(1, text.bytes.subarray(0, text.length));
    text.length = 0;
    usleep(33000);
  }
  text.add(bytes('\x1b[?25h'));
  write(1, text.bytes.subarray(0, text.length));
  return 0;
}
