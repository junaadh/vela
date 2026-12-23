// What `process.stdin` and `tty.ReadStream` are in place of Node's handle-backed streams:
// reads a descriptor on the host's pool, one read at a time and only when asked.
// Vela's own, not a port. As with Node's handle, a read that waits while the stream is
// paused or `unref`'d does not keep the program alive.

import { Buffer } from 'node:buffer';
import { read } from 'node:fs';
import Readable from 'node:internal/streams/readable';
import type { ErrnoException } from 'node:internal/errors';
import { adjustKeepAlive, cancelReadable, waitReadable } from 'vela:node/process';

const { PromisePrototypeThen, Symbol } = primordials;

const CHUNK = 65536;

/** The descriptor read. Node's streams over a handle have no `fd` property. */
export const kDescriptor: unique symbol = Symbol('kDescriptor') as typeof kDescriptor;

export class DescriptorReadStream extends Readable {
  readonly [kDescriptor]: number;
  #reading = false;
  // The read waits for the descriptor, which does not block, to have something.
  #waiting = false;
  #referenced = true;
  // Whether the read that waits was said not to keep the program alive.
  #released = false;

  constructor(fd: number, options?: Record<string, unknown>) {
    super(options);
    this[kDescriptor] = fd;
    const update = (): void => this.#update();
    this.on('pause', update);
    this.on('resume', update);
  }

  _read(): void {
    if (this.#reading) return;
    this.#reading = true;
    const buffer = Buffer.allocUnsafeSlow(CHUNK);
    read(this[kDescriptor], buffer, 0, CHUNK, null, (err: ErrnoException | null, count: number) => {
      if (err?.code === 'EAGAIN' && !this.destroyed) {
        this.#waiting = true;
        PromisePrototypeThen(waitReadable(this[kDescriptor]), () => {
          this.#waiting = false;
          this.#reading = false;
          this.#update();
          if (!this.destroyed) this._read();
        }, (failure: unknown) => {
          this.#waiting = false;
          this.#reading = false;
          this.#update();
          this.destroy(failure as Error);
        });
        return;
      }
      this.#reading = false;
      this.#update();
      if (this.destroyed) return;
      if (err) this.destroy(err);
      else this.push(count === 0 ? null : buffer.subarray(0, count));
    });
    this.#update();
  }

  _destroy(err: Error | null, callback: (err?: Error | null) => void): void {
    this.#referenced = false;
    this.#update();
    if (this.#waiting) cancelReadable(this[kDescriptor]);
    callback(err);
  }

  ref(): this {
    this.#referenced = true;
    this.#update();
    return this;
  }

  unref(): this {
    this.#referenced = false;
    this.#update();
    return this;
  }

  #update(): void {
    // A stream read through 'readable' does not flow either, but is not paused.
    const paused = this.isPaused() && this.listenerCount('readable') === 0;
    const release = this.#reading && (!this.#referenced || paused);
    if (release === this.#released) return;
    this.#released = release;
    adjustKeepAlive(release ? -1 : 1);
  }
}
