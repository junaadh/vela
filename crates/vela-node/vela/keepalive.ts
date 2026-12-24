// A handle's ref state. An in-flight host call on an unref'd handle does not keep
// the process alive (Node's `ref` / `unref` on servers, sockets, and child processes).

import { adjustKeepAlive } from 'vela:node/process';

export class KeepAlive {
  #refed = true;
  #inflight = 0;

  hasRef(): boolean {
    return this.#refed;
  }

  ref(): void {
    if (this.#refed) return;
    this.#refed = true;
    if (this.#inflight !== 0) adjustKeepAlive(this.#inflight);
  }

  unref(): void {
    if (!this.#refed) return;
    this.#refed = false;
    if (this.#inflight !== 0) adjustKeepAlive(-this.#inflight);
  }

  /** The host call `promise` counts toward this handle's ref. */
  track<T>(promise: Promise<T>): Promise<T> {
    this.#inflight++;
    if (!this.#refed) adjustKeepAlive(-1);
    const done = (): void => {
      this.#inflight--;
      if (!this.#refed) adjustKeepAlive(1);
    };
    return promise.then(
      (value) => {
        done();
        return value;
      },
      (err: unknown) => {
        done();
        throw err;
      },
    );
  }
}
