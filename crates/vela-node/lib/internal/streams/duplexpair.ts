// Ported from Node.js v26.12.1, lib/internal/streams/duplexpair.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  Symbol,
} = primordials;

import Duplex, { type Duplex as DuplexInstance, type DuplexOptions } from 'node:internal/streams/duplex';
import type { WriteCallback } from 'node:internal/streams/writable';
import assert from 'node:internal/assert';

const kCallback: unique symbol = Symbol('Callback') as typeof kCallback;
const kInitOtherSide: unique symbol = Symbol('InitOtherSide') as typeof kInitOtherSide;

class DuplexSide extends Duplex {
  #otherSide: DuplexSide | null = null;
  [kCallback]: WriteCallback | null;

  constructor(options?: DuplexOptions) {
    super(options);
    this[kCallback] = null;
    this.#otherSide = null;
  }

  [kInitOtherSide](otherSide: DuplexSide): void {
    // Ensure this can only be set once, to enforce encapsulation.
    if (this.#otherSide === null) {
      this.#otherSide = otherSide;
    } else {
      assert(this.#otherSide === null);
    }
  }

  _read(): void {
    const callback = this[kCallback];
    if (callback) {
      this[kCallback] = null;
      callback();
    }
  }

  _write(chunk: unknown, _encoding: string, callback: WriteCallback): void {
    assert(this.#otherSide !== null);
    assert(this.#otherSide[kCallback] === null);
    if (chunk != null && typeof chunk === 'object' && 'length' in chunk && chunk.length === 0) {
      process.nextTick(callback);
    } else if (typeof chunk === 'string' && chunk.length === 0) {
      process.nextTick(callback);
    } else {
      this.#otherSide.push(chunk);
      this.#otherSide[kCallback] = callback;
    }
  }

  _final(callback: WriteCallback): void {
    this.#otherSide!.on('end', callback);
    this.#otherSide!.push(null);
  }

  _destroy(err: unknown, callback: (err?: unknown) => void): void {
    const otherSide = this.#otherSide;

    if (otherSide !== null && !otherSide.destroyed) {
      // Use nextTick to avoid crashing the current execution stack (like HTTP parser)
      process.nextTick(() => {
        if (otherSide.destroyed) return;

        if (err) {
          // Destroy the other side, without passing the 'err' object.
          // This closes the other side gracefully so it doesn't hang,
          // but prevents the "Unhandled error" crash.
          otherSide.destroy();
        } else {
          // Standard graceful close
          otherSide.push(null);
        }
      });
    }

    callback(err);
  }
}

function duplexPair(options?: DuplexOptions): [DuplexInstance, DuplexInstance] {
  const side0 = new DuplexSide(options);
  const side1 = new DuplexSide(options);
  side0[kInitOtherSide](side1);
  side1[kInitOtherSide](side0);
  return [side0, side1];
}

export default duplexPair;
export { duplexPair };
