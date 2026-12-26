// Copyright Joyent, Inc. and other Node contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.

// a transform stream is a readable/writable stream where you do
// something with the data.  Sometimes it's called a "filter",
// but that's not a great name for it, since that implies a thing where
// some bits pass through, and others are simply ignored.  (That would
// be a valid example of a transform, of course.)

// Ported from Node.js v26.12.1, lib/internal/streams/transform.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  ObjectSetPrototypeOf,
  ReflectGet,
  Symbol,
  Boolean,
} = primordials;

import { codes } from 'node:internal/errors';
const {
  ERR_METHOD_NOT_IMPLEMENTED,
} = codes;
import Duplex, {
  type Duplex as DuplexInstance,
  type DuplexConstructor,
  type DuplexOptions,
} from 'node:internal/streams/duplex';
import { getHighWaterMark } from 'node:internal/streams/state';
import type { WriteCallback } from 'node:internal/streams/writable';

const kCallback: unique symbol = Symbol('kCallback') as typeof kCallback;

/** Callback passed to `_transform()` and `_flush()`. */
export type TransformCallback = (error?: Error | null, data?: unknown) => void;

/** Options accepted by `new Transform(options)`. */
export interface TransformOptions extends DuplexOptions {
  transform?(this: Transform, chunk: unknown, encoding: string, callback: TransformCallback): void;
  flush?(this: Transform, callback: TransformCallback): void;
}

/** A Node.js `Transform` stream. */
export interface Transform extends DuplexInstance {
  [kCallback]: WriteCallback | null;
  _transform(chunk: unknown, encoding: string, callback: TransformCallback): void;
  _flush?(callback: TransformCallback): void;
  _final(cb?: WriteCallback): void;
}

export interface TransformConstructor extends Omit<DuplexConstructor, 'prototype'> {
  new (options?: TransformOptions): Transform;
  (this: Transform | unknown, options?: TransformOptions): Transform | void;
  readonly prototype: Transform;
}

const Transform: TransformConstructor = function(
  this: Transform,
  options?: TransformOptions,
): Transform | void {
  if (!(this instanceof Transform))
    return new Transform(options);

  // TODO (ronag): This should preferably always be
  // applied but would be semver-major. Or even better;
  // make Transform a Readable with the Writable interface.
  const readableHighWaterMark = options ?
    getHighWaterMark({ objectMode: Boolean(ReflectGet(this, 'objectMode')) }, options, 'readableHighWaterMark', true) :
    null;
  if (readableHighWaterMark === 0 && options) {
    // A Duplex will buffer both on the writable and readable side while
    // a Transform just wants to buffer hwm number of elements. To avoid
    // buffering twice we disable buffering on the writable side.
    options = {
      ...options,
      highWaterMark: null,
      readableHighWaterMark,
      writableHighWaterMark: options.writableHighWaterMark || 0,
    };
  }

  Duplex.call(this, options);

  // We have implemented the _read method, and done the other things
  // that Readable wants before the first _read call, so unset the
  // sync guard flag.
  this._readableState.sync = false;

  this[kCallback] = null;

  if (options) {
    if (typeof options.transform === 'function')
      this._transform = options.transform;

    if (typeof options.flush === 'function')
      this._flush = options.flush;
  }

  // When the writable side finishes, then flush out anything remaining.
  // Backwards compat. Some Transform streams incorrectly implement _final
  // instead of or in addition to _flush. By using 'prefinish' instead of
  // implementing _final we continue supporting this unfortunate use case.
  this.on('prefinish', prefinish);
} as TransformConstructor;

ObjectSetPrototypeOf(Transform.prototype, Duplex.prototype);
ObjectSetPrototypeOf(Transform, Duplex);

function final(this: Transform, cb?: WriteCallback): void {
  if (typeof this._flush === 'function' && !this.destroyed) {
    this._flush((er, data) => {
      if (er) {
        if (cb) {
          cb(er);
        } else {
          this.destroy(er);
        }
        return;
      }

      if (data != null) {
        this.push(data);
      }
      this.push(null);
      if (cb) {
        cb();
      }
    });
  } else {
    this.push(null);
    if (cb) {
      cb();
    }
  }
}

function prefinish(this: Transform): void {
  if (this._final !== final) {
    final.call(this);
  }
}

Transform.prototype._final = final;

Transform.prototype._transform = function(
  this: Transform,
  _chunk: unknown,
  _encoding: string,
  _callback: TransformCallback,
): void {
  throw new ERR_METHOD_NOT_IMPLEMENTED('_transform()');
};

Transform.prototype._write = function(
  this: Transform,
  chunk: unknown,
  encoding: string,
  callback: WriteCallback,
): void {
  const rState = this._readableState;
  const wState = this._writableState;
  const length = rState.length;

  this._transform(chunk, encoding, (err, val) => {
    if (err) {
      callback(err);
      return;
    }

    if (val != null) {
      this.push(val);
    }

    if (rState.ended) {
      // If user has called this.push(null) we have to
      // delay the callback to properly propagate the new
      // state.
      process.nextTick(callback);
    } else if (
      wState.ended || // Backwards compat.
      length === rState.length || // Backwards compat.
      rState.length < rState.highWaterMark
    ) {
      callback();
    } else {
      this[kCallback] = callback;
    }
  });
};

Transform.prototype._read = function(this: Transform): void {
  if (this[kCallback]) {
    const callback = this[kCallback];
    this[kCallback] = null;
    callback();
  }
};

export default Transform;
export { Transform };
