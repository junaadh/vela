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

// Ported from Node.js v26.12.1, lib/stream.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  ObjectDefineProperty,
  ObjectKeys,
  ReflectApply,
} = primordials;

import { promisify } from 'node:internal/util';
const customPromisify = promisify.custom;

import {
  streamReturningOperators,
  promiseReturningOperators,
} from 'node:internal/streams/operators';
import { codes } from 'node:internal/errors';
const {
  ERR_ILLEGAL_CONSTRUCTOR,
} = codes;
import compose from 'node:internal/streams/compose';
import { setDefaultHighWaterMark, getDefaultHighWaterMark } from 'node:internal/streams/state';
import { pipeline, type PipelineOptions, type PipelineCallback } from 'node:internal/streams/pipeline';
import { destroyer } from 'node:internal/streams/destroy';
import { eos, type EosOptions, type EosCallback } from 'node:internal/streams/end-of-stream';
import { FastBuffer } from 'node:internal/buffer';
import type { BufferType } from 'node:buffer';
import promises from 'node:stream/promises';
import {
  isDestroyed,
  isDisturbed,
  isErrored,
  isReadable,
  isWritable,
  type NodeStream,
  type WebStreamLike,
} from 'node:internal/streams/utils';
import { isArrayBufferView, isUint8Array } from 'node:internal/util/types';
import {
  Stream as LegacyStream,
  type PipeDestination,
  type PipeOptions,
  type Stream as StreamInstance,
  type StreamConstructor,
} from 'node:internal/streams/legacy';
import Readable, {
  type Readable as ReadableInstance,
  type ReadableConstructor,
  type ReadableOptions,
} from 'node:internal/streams/readable';
import Writable, {
  type Writable as WritableInstance,
  type WritableConstructor,
  type WritableOptions,
} from 'node:internal/streams/writable';
import Duplex, {
  type Duplex as DuplexInstance,
  type DuplexConstructor,
  type DuplexOptions,
} from 'node:internal/streams/duplex';
import Transform, {
  type Transform as TransformInstance,
  type TransformConstructor,
  type TransformOptions,
} from 'node:internal/streams/transform';
import PassThrough, {
  type PassThrough as PassThroughInstance,
  type PassThroughConstructor,
} from 'node:internal/streams/passthrough';
import duplexPair from 'node:internal/streams/duplexpair';
import { addAbortSignal } from 'node:internal/streams/add-abort-signal';

/** The `node:stream` module export: the `Stream` constructor with all stream APIs attached. */
export interface StreamModule extends StreamConstructor {
  isDestroyed: typeof isDestroyed;
  isDisturbed: typeof isDisturbed;
  isErrored: typeof isErrored;
  isReadable: typeof isReadable;
  isWritable: typeof isWritable;
  Readable: ReadableConstructor;
  Writable: WritableConstructor;
  Duplex: DuplexConstructor;
  Transform: TransformConstructor;
  PassThrough: PassThroughConstructor;
  duplexPair: typeof duplexPair;
  pipeline: typeof pipeline;
  addAbortSignal: typeof addAbortSignal;
  finished: typeof eos;
  destroy: typeof destroyer;
  compose: typeof compose;
  setDefaultHighWaterMark: typeof setDefaultHighWaterMark;
  getDefaultHighWaterMark: typeof getDefaultHighWaterMark;
  readonly promises: typeof promises;
  Stream: StreamModule;
  _isArrayBufferView: typeof isArrayBufferView;
  _isUint8Array: typeof isUint8Array;
  _uint8ArrayToBuffer(chunk: ArrayBufferView): BufferType;
}

const Stream: StreamModule = LegacyStream as StreamModule;

Stream.isDestroyed = isDestroyed;
Stream.isDisturbed = isDisturbed;
Stream.isErrored = isErrored;
Stream.isReadable = isReadable;
Stream.isWritable = isWritable;

Stream.Readable = Readable;
const streamKeys = ObjectKeys(streamReturningOperators) as (keyof typeof streamReturningOperators)[];
for (let i = 0; i < streamKeys.length; i++) {
  const key = streamKeys[i];
  const op = streamReturningOperators[key];
  const fn = function(this: ReadableInstance, ...args: unknown[]): ReadableInstance {
    if (new.target) {
      throw new ERR_ILLEGAL_CONSTRUCTOR();
    }
    return Stream.Readable.from(ReflectApply(op, this, args));
  };
  ObjectDefineProperty(fn, 'name', { __proto__: null, value: op.name });
  ObjectDefineProperty(fn, 'length', { __proto__: null, value: op.length });
  ObjectDefineProperty(Stream.Readable.prototype, key, {
    __proto__: null,
    value: fn,
    enumerable: false,
    configurable: true,
    writable: true,
  });
}
const promiseKeys = ObjectKeys(promiseReturningOperators) as (keyof typeof promiseReturningOperators)[];
for (let i = 0; i < promiseKeys.length; i++) {
  const key = promiseKeys[i];
  const op = promiseReturningOperators[key];
  const fn = function(this: ReadableInstance, ...args: unknown[]): unknown {
    if (new.target) {
      throw new ERR_ILLEGAL_CONSTRUCTOR();
    }
    return ReflectApply(op, this, args);
  };
  ObjectDefineProperty(fn, 'name', { __proto__: null, value: op.name });
  ObjectDefineProperty(fn, 'length', { __proto__: null, value: op.length });
  ObjectDefineProperty(Stream.Readable.prototype, key, {
    __proto__: null,
    value: fn,
    enumerable: false,
    configurable: true,
    writable: true,
  });
}

Stream.Writable = Writable;
Stream.Duplex = Duplex;
Stream.Transform = Transform;
Stream.PassThrough = PassThrough;
Stream.duplexPair = duplexPair;
Stream.pipeline = pipeline;
Stream.addAbortSignal = addAbortSignal;
Stream.finished = eos;
Stream.destroy = destroyer;
Stream.compose = compose;
Stream.setDefaultHighWaterMark = setDefaultHighWaterMark;
Stream.getDefaultHighWaterMark = getDefaultHighWaterMark;

ObjectDefineProperty(Stream, 'promises', {
  __proto__: null,
  configurable: true,
  enumerable: true,
  get() {
    return promises;
  },
});

ObjectDefineProperty(pipeline, customPromisify, {
  __proto__: null,
  enumerable: true,
  get() {
    return promises.pipeline;
  },
});

ObjectDefineProperty(eos, customPromisify, {
  __proto__: null,
  enumerable: true,
  get() {
    return promises.finished;
  },
});

// Backwards-compat with node 0.4.x
Stream.Stream = Stream;

Stream._isArrayBufferView = isArrayBufferView;
Stream._isUint8Array = isUint8Array;
Stream._uint8ArrayToBuffer = function _uint8ArrayToBuffer(chunk: ArrayBufferView): BufferType {
  return new FastBuffer(chunk.buffer,
                        chunk.byteOffset,
                        chunk.byteLength);
};

const _isArrayBufferView = Stream._isArrayBufferView;
const _isUint8Array = Stream._isUint8Array;
const _uint8ArrayToBuffer = Stream._uint8ArrayToBuffer;

export default Stream;
export { Stream as 'module.exports' };
export {
  Stream,
  isDestroyed,
  isDisturbed,
  isErrored,
  isReadable,
  isWritable,
  Readable,
  Writable,
  Duplex,
  Transform,
  PassThrough,
  duplexPair,
  pipeline,
  addAbortSignal,
  eos as finished,
  destroyer as destroy,
  compose,
  setDefaultHighWaterMark,
  getDefaultHighWaterMark,
  promises,
  _isArrayBufferView,
  _isUint8Array,
  _uint8ArrayToBuffer,
};
export type {
  StreamInstance,
  ReadableInstance,
  WritableInstance,
  DuplexInstance,
  TransformInstance,
  PassThroughInstance,
  ReadableOptions,
  WritableOptions,
  DuplexOptions,
  TransformOptions,
  PipeDestination,
  PipeOptions,
  EosOptions,
  EosCallback,
  PipelineOptions,
  PipelineCallback,
  NodeStream,
  WebStreamLike,
};
