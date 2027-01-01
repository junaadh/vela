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

// A bit simpler than readable streams.
// Implement an async ._write(chunk, encoding, cb), and it'll handle all
// the drain event emission and buffering.

// Ported from Node.js v26.12.1, lib/internal/streams/writable.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  ArrayPrototypeSlice,
  Error,
  FunctionPrototypeSymbolHasInstance,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectSetPrototypeOf,
  Promise,
  ReflectApply,
  StringPrototypeToLowerCase,
  Symbol,
  Boolean,
} = primordials;
// A unique symbol keeps its type only in a binding that declares it.
const SymbolAsyncDispose: typeof globalThis.Symbol.asyncDispose = primordials.SymbolAsyncDispose;
const SymbolHasInstance: typeof globalThis.Symbol.hasInstance = primordials.SymbolHasInstance;

import EE, { type EventEmitterOptions } from 'node:events';
import {
  Stream,
  type PipeDestination,
  type StreamConstructor,
} from 'node:internal/streams/legacy';
import { Buffer, type BufferType } from 'node:buffer';
import { FastBuffer } from 'node:internal/buffer';
import { isArrayBufferView } from 'node:internal/util/types';
import destroyImpl, {
  errorOrDestroy,
  type DestroyableStream,
  type DestroyableWritableState,
} from 'node:internal/streams/destroy';
import { eos } from 'node:internal/streams/end-of-stream';
import {
  addAbortSignal,
} from 'node:internal/streams/add-abort-signal';
import {
  getHighWaterMark,
  getDefaultHighWaterMark,
  type HighWaterMarkOptions,
} from 'node:internal/streams/state';
import {
  AbortError,
  codes,
} from 'node:internal/errors';
const {
  ERR_INVALID_ARG_TYPE,
  ERR_METHOD_NOT_IMPLEMENTED,
  ERR_MULTIPLE_CALLBACK,
  ERR_STREAM_ALREADY_FINISHED,
  ERR_STREAM_CANNOT_PIPE,
  ERR_STREAM_DESTROYED,
  ERR_STREAM_NULL_VALUES,
  ERR_STREAM_WRITE_AFTER_END,
  ERR_UNKNOWN_ENCODING,
} = codes;
import {
  kState,
  // bitfields
  kObjectMode,
  kErrorEmitted,
  kAutoDestroy,
  kEmitClose,
  kDestroyed,
  kClosed,
  kCloseEmitted,
  kErrored,
  kConstructed,
  kOnConstructed,
  type WebStreamLike,
} from 'node:internal/streams/utils';
import { assignFunctionName, loadFor } from 'node:internal/util';
import type { AbortSignal } from 'node:internal/abort_controller';

interface StreamWithBufferHelpers extends StreamConstructor {
  _isArrayBufferView?(value: unknown): value is ArrayBufferView;
  _uint8ArrayToBuffer?(chunk: ArrayBufferView): BufferType;
}

const streamWithHelpers = Stream as StreamWithBufferHelpers;

function defaultUint8ArrayToBuffer(chunk: ArrayBufferView): BufferType {
  return new FastBuffer(chunk.buffer, chunk.byteOffset, chunk.byteLength);
}

function nop(): void {}

const kOnFinishedValue: unique symbol = Symbol('kOnFinishedValue') as typeof kOnFinishedValue;
const kErroredValue: unique symbol = Symbol('kErroredValue') as typeof kErroredValue;
const kDefaultEncodingValue: unique symbol = Symbol('kDefaultEncodingValue') as typeof kDefaultEncodingValue;
const kWriteCbValue: unique symbol = Symbol('kWriteCbValue') as typeof kWriteCbValue;
const kAfterWriteTickInfoValue: unique symbol = Symbol('kAfterWriteTickInfoValue') as typeof kAfterWriteTickInfoValue;
const kBufferedValue: unique symbol = Symbol('kBufferedValue') as typeof kBufferedValue;

const kSync = 1 << 9;
const kFinalCalled = 1 << 10;
const kNeedDrain = 1 << 11;
const kEnding = 1 << 12;
const kFinished = 1 << 13;
const kDecodeStrings = 1 << 14;
const kWriting = 1 << 15;
const kBufferProcessing = 1 << 16;
const kPrefinished = 1 << 17;
const kAllBuffers = 1 << 18;
const kAllNoop = 1 << 19;
const kOnFinished = 1 << 20;
const kHasWritable = 1 << 21;
const kWritable = 1 << 22;
const kCorked = 1 << 23;
const kDefaultUTF8Encoding = 1 << 24;
const kWriteCb = 1 << 25;
const kExpectWriteCb = 1 << 26;
const kAfterWriteTickInfo = 1 << 27;
const kAfterWritePending = 1 << 28;
const kBuffered = 1 << 29;
const kEnded = 1 << 30;

/** Callback supplied to `write()`, `end()`, `_write()`, `_writev()`, or `_final()`. */
export type WriteCallback = (err?: Error | null) => void;

/** A chunk entry passed to `_writev()`. */
export interface WritevChunk {
  chunk: unknown;
  encoding: string;
  callback?: WriteCallback;
}

/** A buffered write entry in `WritableState.buffered`. */
export interface BufferedWriteRequest extends WritevChunk {
  callback: WriteCallback;
}

/** The array of chunks passed to `_writev()`. */
export interface WritevChunks extends Array<WritevChunk> {
  allBuffers?: boolean;
}

interface AfterWriteTickInfo {
  count: number;
  cb: WriteCallback;
  stream: WritableBase;
  state: WritableState;
}

/** Subset of options read by `new WritableState(options, stream, isDuplex)`. */
export interface WritableStateOptions extends HighWaterMarkOptions {
  decodeStrings?: boolean;
  defaultEncoding?: string | null;
  objectMode?: boolean;
  writableObjectMode?: boolean;
  emitClose?: boolean;
  autoDestroy?: boolean;
}

/** Options accepted by `new Writable(options)`. */
export interface WritableOptions extends EventEmitterOptions, WritableStateOptions {
  __proto__?: null;
  signal?: AbortSignal;
  write?(this: Writable, chunk: unknown, encoding: string, callback: WriteCallback): void;
  writev?(this: Writable, chunks: WritevChunks, callback: WriteCallback): void;
  destroy?(this: Writable, error: Error | null, callback: (error?: Error | null) => void): void;
  final?(this: Writable, callback: WriteCallback): void;
  construct?(this: Writable, callback: (error?: Error | null) => void): void;
}

/** Internal state of a `Writable` stream (`stream._writableState`). */
export interface WritableState extends DestroyableWritableState {
  [kState]: number;
  [kOnFinishedValue]?: WriteCallback[] | null;
  [kErroredValue]?: unknown;
  [kDefaultEncodingValue]?: string;
  [kWriteCbValue]?: WriteCallback | null;
  [kAfterWriteTickInfoValue]?: AfterWriteTickInfo | null;
  [kBufferedValue]: (BufferedWriteRequest | null)[] | null;
  highWaterMark: number;
  length: number;
  corked: number;
  onwrite: (er?: unknown) => void;
  writelen: number;
  bufferedIndex: number;
  pendingcb: number;
  objectMode: boolean;
  finalCalled: boolean;
  needDrain: boolean;
  ending: boolean;
  ended: boolean;
  finished: boolean;
  destroyed: boolean;
  decodeStrings: boolean;
  writing: boolean;
  sync: boolean;
  bufferProcessing: boolean;
  constructed: boolean;
  prefinished: boolean;
  errorEmitted: boolean;
  emitClose: boolean;
  autoDestroy: boolean;
  closed: boolean;
  closeEmitted: boolean;
  allBuffers: boolean;
  allNoop: boolean;
  errored: unknown;
  writable: boolean | undefined;
  defaultEncoding: string;
  writecb: WriteCallback | null;
  afterWriteTickInfo: AfterWriteTickInfo | null;
  buffered: (BufferedWriteRequest | null)[];
  readonly bufferedRequestCount: number;
  getBuffer(): (BufferedWriteRequest | null)[];
  [kOnConstructed](stream: WritableBase): void;
}

export interface WritableStateConstructor {
  new (options?: WritableStateOptions | null, stream?: WritableBase, isDuplex?: boolean): WritableState;
  (this: WritableState, options?: WritableStateOptions | null, stream?: WritableBase, isDuplex?: boolean): void;
  readonly prototype: WritableState;
}

/** Common base satisfied by both `Writable` and `Duplex`. */
export interface WritableBase extends DestroyableStream {
  _writableState: WritableState;
  _isStdio?: boolean;
  readonly closed: boolean;
  destroyed: boolean;
  writable: boolean;
  readonly writableFinished: boolean;
  readonly writableObjectMode: boolean;
  readonly writableBuffer: (BufferedWriteRequest | null)[];
  readonly writableEnded: boolean;
  readonly writableNeedDrain: boolean;
  readonly writableHighWaterMark: number;
  readonly writableCorked: number;
  readonly writableLength: number;
  readonly errored: unknown;
  readonly writableAborted: boolean;
  write(chunk: unknown, cb?: WriteCallback): boolean;
  write(chunk: unknown, encoding?: string | WriteCallback | null, cb?: WriteCallback): boolean;
  cork(): void;
  uncork(): void;
  setDefaultEncoding(encoding: string): this;
  _write(chunk: unknown, encoding: string, cb: WriteCallback): void;
  _writev: ((chunks: WritevChunks, cb: WriteCallback) => void) | null;
  _final?(cb: WriteCallback): void;
  end(cb?: WriteCallback): this;
  end(chunk: unknown, cb?: WriteCallback): this;
  end(chunk?: unknown, encoding?: string | WriteCallback | null, cb?: WriteCallback): this;
  destroy(err?: unknown, cb?: (err?: unknown) => void): this;
  _undestroy(): void;
  _destroy(err: unknown, cb: (err?: unknown) => void): void;
  [EE.captureRejectionSymbol](err: unknown): void;
  [SymbolAsyncDispose](): Promise<void>;
}

/** A Node.js `Writable` stream. */
export interface Writable extends WritableBase {
  pipe(): void;
}

export interface WritableConstructor extends Omit<StreamConstructor, 'prototype'> {
  new (options?: WritableOptions): Writable;
  (this: Writable | unknown, options?: WritableOptions): Writable | void;
  readonly prototype: Writable;
  WritableState: WritableStateConstructor;
  writeKnownBuffer: typeof writeKnownBuffer;
  fromWeb(writableStream: WebStreamLike, options?: Record<string, unknown>): Writable;
  toWeb(streamWritable: Writable): WebStreamLike;
}

interface WebStreamsAdaptersModule {
  newStreamWritableFromWritableStream(writableStream: WebStreamLike, options?: Record<string, unknown>): Writable;
  newWritableStreamFromStreamWritable(streamWritable: Writable): WebStreamLike;
}

// TODO(benjamingr) it is likely slower to do it this way than with free functions
function makeBitMapDescriptor(bit: number): PropertyDescriptor {
  return {
    enumerable: false,
    get(this: WritableState): boolean { return (this[kState] & bit) !== 0; },
    set(this: WritableState, value: unknown): void {
      if (value) this[kState] |= bit;
      else this[kState] &= ~bit;
    },
  };
}

const WritableState: WritableStateConstructor = function(
  this: WritableState,
  options?: WritableStateOptions | null,
  stream?: WritableBase,
  isDuplex?: boolean,
): void {
  // Bit map field to store WritableState more efficiently with 1 bit per field
  // instead of a V8 slot per field.
  this[kState] = kSync | kConstructed | kEmitClose | kAutoDestroy;

  if (options?.objectMode)
    this[kState] |= kObjectMode;

  if (isDuplex && options?.writableObjectMode)
    this[kState] |= kObjectMode;

  // The point at which write() starts returning false
  // Note: 0 is a valid value, means that we always return false if
  // the entire buffer is not flushed immediately on write().
  this.highWaterMark = options ?
    getHighWaterMark(this, options, 'writableHighWaterMark', Boolean(isDuplex)) :
    getDefaultHighWaterMark(false);

  if (!options || options.decodeStrings !== false) this[kState] |= kDecodeStrings;

  // Should close be emitted on destroy. Defaults to true.
  if (options && options.emitClose === false) this[kState] &= ~kEmitClose;

  // Should .destroy() be called after 'end' (and potentially 'finish').
  if (options && options.autoDestroy === false) this[kState] &= ~kAutoDestroy;

  // Crypto is kind of old and crusty.  Historically, its default string
  // encoding is 'binary' so we have to make this configurable.
  // Everything else in the universe uses 'utf8', though.
  const defaultEncoding = options ? options.defaultEncoding : null;
  if (defaultEncoding == null || defaultEncoding === 'utf8' || defaultEncoding === 'utf-8') {
    this[kState] |= kDefaultUTF8Encoding;
  } else if (Buffer.isEncoding(defaultEncoding)) {
    this[kState] &= ~kDefaultUTF8Encoding;
    this[kDefaultEncodingValue] = defaultEncoding;
  } else {
    throw new ERR_UNKNOWN_ENCODING(defaultEncoding);
  }

  // Not an actual buffer we keep track of, but a measurement
  // of how much we're waiting to get pushed to some underlying
  // socket or file.
  this.length = 0;

  // When true all writes will be buffered until .uncork() call.
  this.corked = 0;

  // The callback that's passed to _write(chunk, cb).
  this.onwrite = (er?: unknown) => onwrite(stream!, er);

  // The amount that is being written when _write is called.
  this.writelen = 0;

  resetBuffer(this);

  // Number of pending user-supplied write callbacks
  // this must be 0 before 'finish' can be emitted.
  this.pendingcb = 0;
} as WritableStateConstructor;

ObjectDefineProperties(WritableState.prototype, {
  // Object stream flag to indicate whether or not this stream
  // contains buffers or objects.
  objectMode: makeBitMapDescriptor(kObjectMode),

  // if _final has been called.
  finalCalled: makeBitMapDescriptor(kFinalCalled),

  // drain event flag.
  needDrain: makeBitMapDescriptor(kNeedDrain),

  // At the start of calling end()
  ending: makeBitMapDescriptor(kEnding),

  // When end() has been called, and returned.
  ended: makeBitMapDescriptor(kEnded),

  // When 'finish' is emitted.
  finished: makeBitMapDescriptor(kFinished),

  // Has it been destroyed.
  destroyed: makeBitMapDescriptor(kDestroyed),

  // Should we decode strings into buffers before passing to _write?
  // this is here so that some node-core streams can optimize string
  // handling at a lower level.
  decodeStrings: makeBitMapDescriptor(kDecodeStrings),

  // A flag to see when we're in the middle of a write.
  writing: makeBitMapDescriptor(kWriting),

  // A flag to be able to tell if the onwrite cb is called immediately,
  // or on a later tick.  We set this to true at first, because any
  // actions that shouldn't happen until "later" should generally also
  // not happen before the first write call.
  sync: makeBitMapDescriptor(kSync),

  // A flag to know if we're processing previously buffered items, which
  // may call the _write() callback in the same tick, so that we don't
  // end up in an overlapped onwrite situation.
  bufferProcessing: makeBitMapDescriptor(kBufferProcessing),

  // Stream is still being constructed and cannot be
  // destroyed until construction finished or failed.
  // Async construction is opt in, therefore we start as
  // constructed.
  constructed: makeBitMapDescriptor(kConstructed),

  // Emit prefinish if the only thing we're waiting for is _write cbs
  // This is relevant for synchronous Transform streams.
  prefinished: makeBitMapDescriptor(kPrefinished),

  // True if the error was already emitted and should not be thrown again.
  errorEmitted: makeBitMapDescriptor(kErrorEmitted),

  // Should close be emitted on destroy. Defaults to true.
  emitClose: makeBitMapDescriptor(kEmitClose),

  // Should .destroy() be called after 'finish' (and potentially 'end').
  autoDestroy: makeBitMapDescriptor(kAutoDestroy),

  // Indicates whether the stream has finished destroying.
  closed: makeBitMapDescriptor(kClosed),

  // True if close has been emitted or would have been emitted
  // depending on emitClose.
  closeEmitted: makeBitMapDescriptor(kCloseEmitted),

  allBuffers: makeBitMapDescriptor(kAllBuffers),
  allNoop: makeBitMapDescriptor(kAllNoop),

  // Indicates whether the stream has errored. When true all write() calls
  // should return false. This is needed since when autoDestroy
  // is disabled we need a way to tell whether the stream has failed.
  // This is/should be a cold path.
  errored: {
    __proto__: null,
    enumerable: false,
    get(this: WritableState): unknown {
      return (this[kState] & kErrored) !== 0 ? this[kErroredValue] : null;
    },
    set(this: WritableState, value: unknown): void {
      if (value) {
        this[kErroredValue] = value;
        this[kState] |= kErrored;
      } else {
        this[kState] &= ~kErrored;
      }
    },
  },

  writable: {
    __proto__: null,
    enumerable: false,
    get(this: WritableState): boolean | undefined {
      return (this[kState] & kHasWritable) !== 0 ? (this[kState] & kWritable) !== 0 : undefined;
    },
    set(this: WritableState, value: boolean | null | undefined): void {
      if (value == null) {
        this[kState] &= ~(kHasWritable | kWritable);
      } else if (value) {
        this[kState] |= (kHasWritable | kWritable);
      } else {
        this[kState] |= kHasWritable;
        this[kState] &= ~kWritable;
      }
    },
  },

  defaultEncoding: {
    __proto__: null,
    enumerable: false,
    get(this: WritableState): string {
      return (this[kState] & kDefaultUTF8Encoding) !== 0 ? 'utf8' : this[kDefaultEncodingValue]!;
    },
    set(this: WritableState, value: string): void {
      if (value === 'utf8' || value === 'utf-8') {
        this[kState] |= kDefaultUTF8Encoding;
      } else {
        this[kState] &= ~kDefaultUTF8Encoding;
        this[kDefaultEncodingValue] = value;
      }
    },
  },

  // The callback that the user supplies to write(chunk, encoding, cb).
  writecb: {
    __proto__: null,
    enumerable: false,
    get(this: WritableState): WriteCallback {
      return (this[kState] & kWriteCb) !== 0 ? this[kWriteCbValue]! : nop;
    },
    set(this: WritableState, value: WriteCallback | null): void {
      this[kWriteCbValue] = value;
      if (value) {
        this[kState] |= kWriteCb;
      } else {
        this[kState] &= ~kWriteCb;
      }
    },
  },

  // Storage for data passed to the afterWrite() callback in case of
  // synchronous _write() completion.
  afterWriteTickInfo: {
    __proto__: null,
    enumerable: false,
    get(this: WritableState): AfterWriteTickInfo | null {
      return (this[kState] & kAfterWriteTickInfo) !== 0 ? this[kAfterWriteTickInfoValue]! : null;
    },
    set(this: WritableState, value: AfterWriteTickInfo | null): void {
      this[kAfterWriteTickInfoValue] = value;
      if (value) {
        this[kState] |= kAfterWriteTickInfo;
      } else {
        this[kState] &= ~kAfterWriteTickInfo;
      }
    },
  },

  buffered: {
    __proto__: null,
    enumerable: false,
    get(this: WritableState): (BufferedWriteRequest | null)[] {
      return (this[kState] & kBuffered) !== 0 ? this[kBufferedValue]! : [];
    },
    set(this: WritableState, value: (BufferedWriteRequest | null)[] | null): void {
      this[kBufferedValue] = value;
      if (value) {
        this[kState] |= kBuffered;
      } else {
        this[kState] &= ~kBuffered;
      }
    },
  },
});

function resetBuffer(state: WritableState): void {
  state[kBufferedValue] = null;
  state.bufferedIndex = 0;
  state[kState] |= kAllBuffers | kAllNoop;
  state[kState] &= ~kBuffered;
}

WritableState.prototype.getBuffer = function getBuffer(this: WritableState): (BufferedWriteRequest | null)[] {
  return (this[kState] & kBuffered) === 0 ? [] : ArrayPrototypeSlice(this.buffered, this.bufferedIndex);
};

ObjectDefineProperty(WritableState.prototype, 'bufferedRequestCount', {
  __proto__: null,
  get(this: WritableState): number {
    return (this[kState] & kBuffered) === 0 ? 0 : this[kBufferedValue]!.length - this.bufferedIndex;
  },
});

WritableState.prototype[kOnConstructed] = function onConstructed(this: WritableState, stream: WritableBase): void {
  if ((this[kState] & kWriting) === 0) {
    clearBuffer(stream, this);
  }

  if ((this[kState] & kEnding) !== 0) {
    finishMaybe(stream, this);
  }
};

const Writable: WritableConstructor = function(
  this: Writable,
  options?: WritableOptions,
): Writable | void {
  if (!(this instanceof Writable))
    return new Writable(options);

  this._events ??= {
    close: undefined,
    error: undefined,
    prefinish: undefined,
    finish: undefined,
    drain: undefined,
    // Skip uncommon events...
    // [destroyImpl.kConstruct]: undefined,
    // [destroyImpl.kDestroy]: undefined,
  };

  this._writableState = new WritableState(options, this, false);

  if (options) {
    if (typeof options.write === 'function')
      this._write = options.write;

    if (typeof options.writev === 'function')
      this._writev = options.writev;

    if (typeof options.destroy === 'function')
      this._destroy = options.destroy;

    if (typeof options.final === 'function')
      this._final = options.final;

    if (typeof options.construct === 'function')
      this._construct = options.construct;

    if (options.signal)
      addAbortSignal(options.signal, this);
  }

  ReflectApply(Stream, this, [options]);

  if (this._construct != null) {
    destroyImpl.construct(this, () => {
      this._writableState[kOnConstructed](this);
    });
  }
} as WritableConstructor;

Writable.WritableState = WritableState;

ObjectSetPrototypeOf(Writable.prototype, Stream.prototype);
ObjectSetPrototypeOf(Writable, Stream);

ObjectDefineProperty(Writable, SymbolHasInstance, {
  __proto__: null,
  value: assignFunctionName(SymbolHasInstance, function(this: Function, instance: unknown): boolean {
    if (FunctionPrototypeSymbolHasInstance(this, instance)) return true;
    if (this !== Writable) return false;

    return Boolean(
      instance &&
      typeof instance === 'object' &&
      '_writableState' in instance &&
      instance._writableState instanceof WritableState,
    );
  }),
});

// Otherwise people can pipe Writable streams, which is just wrong.
Writable.prototype.pipe = function(this: Writable): void {
  errorOrDestroy(this, new ERR_STREAM_CANNOT_PIPE());
};

function _write(
  stream: WritableBase,
  chunk: unknown,
  encoding?: string | null,
  cb?: WriteCallback | null,
): boolean | Error {
  const state = stream._writableState;

  const callback: WriteCallback = (cb == null || typeof cb !== 'function') ? nop : cb;

  if (chunk === null) {
    throw new ERR_STREAM_NULL_VALUES();
  }

  // In object mode it goes on as it came, which may be `undefined`.
  let enc = encoding as string;
  let normalizedChunk = chunk;
  if ((state[kState] & kObjectMode) === 0) {
    if (!enc) {
      enc = (state[kState] & kDefaultUTF8Encoding) !== 0 ? 'utf8' : state.defaultEncoding;
    } else if (enc !== 'buffer' && !Buffer.isEncoding(enc)) {
      throw new ERR_UNKNOWN_ENCODING(enc);
    }

    const checkABV = streamWithHelpers._isArrayBufferView ?? isArrayBufferView;
    const toBuf = streamWithHelpers._uint8ArrayToBuffer ?? defaultUint8ArrayToBuffer;
    if (typeof normalizedChunk === 'string') {
      if (enc === 'buffer') {
        throw new ERR_UNKNOWN_ENCODING(enc);
      }
      if ((state[kState] & kDecodeStrings) !== 0) {
        normalizedChunk = Buffer.from(normalizedChunk, enc);
        enc = 'buffer';
      }
    } else if (normalizedChunk instanceof Buffer) {
      enc = 'buffer';
    } else if (checkABV(normalizedChunk)) {
      normalizedChunk = toBuf(normalizedChunk);
      enc = 'buffer';
    } else {
      throw new ERR_INVALID_ARG_TYPE(
        'chunk', ['string', 'Buffer', 'TypedArray', 'DataView'], normalizedChunk);
    }
  }

  let err: Error | undefined;
  if ((state[kState] & kEnding) !== 0) {
    err = new ERR_STREAM_WRITE_AFTER_END();
  } else if ((state[kState] & kDestroyed) !== 0) {
    err = new ERR_STREAM_DESTROYED('write');
  }

  if (err) {
    process.nextTick(callback, err);
    errorOrDestroy(stream, err, true);
    return err;
  }

  state.pendingcb++;
  return writeOrBuffer(stream, state, normalizedChunk, enc, callback);
}

Writable.prototype.write = function(
  this: Writable,
  chunk: unknown,
  encoding?: string | WriteCallback | null,
  cb?: WriteCallback,
): boolean {
  let enc: string | null | undefined;
  let callback: WriteCallback | undefined = cb;
  if (encoding != null && typeof encoding === 'function') {
    callback = encoding;
    enc = null;
  } else {
    enc = encoding;
  }

  return _write(this, chunk, enc, callback) === true;
};

Writable.prototype.cork = function(this: Writable): void {
  const state = this._writableState;

  state[kState] |= kCorked;
  state.corked++;
};

Writable.prototype.uncork = function(this: Writable): void {
  const state = this._writableState;

  if (state.corked) {
    state.corked--;

    if (!state.corked) {
      state[kState] &= ~kCorked;
    }

    if ((state[kState] & kWriting) === 0)
      clearBuffer(this, state);
  }
};

Writable.prototype.setDefaultEncoding = function setDefaultEncoding(
  this: Writable,
  encoding: string,
): Writable {
  // node::ParseEncoding() requires lower case.
  if (typeof encoding === 'string')
    encoding = StringPrototypeToLowerCase(encoding);
  if (!Buffer.isEncoding(encoding))
    throw new ERR_UNKNOWN_ENCODING(encoding);
  this._writableState.defaultEncoding = encoding;
  return this;
};

// If we're already writing something, then just put this
// in the queue, and wait our turn.  Otherwise, call _write
// If we return false, then we need a drain event, so set that flag.
function writeOrBuffer(
  stream: WritableBase,
  state: WritableState,
  chunk: unknown,
  encoding: string,
  callback: WriteCallback,
): boolean {
  const len = (state[kState] & kObjectMode) !== 0 ? 1 : (chunk as BufferType | string).length;

  state.length += len;

  if ((state[kState] & (kWriting | kErrored | kCorked | kConstructed)) !== kConstructed) {
    if ((state[kState] & kBuffered) === 0) {
      state[kState] |= kBuffered;
      state[kBufferedValue] = [];
    }

    state[kBufferedValue]!.push({ chunk, encoding, callback });
    if ((state[kState] & kAllBuffers) !== 0 && encoding !== 'buffer') {
      state[kState] &= ~kAllBuffers;
    }
    if ((state[kState] & kAllNoop) !== 0 && callback !== nop) {
      state[kState] &= ~kAllNoop;
    }
  } else {
    state.writelen = len;
    if (callback !== nop) {
      state.writecb = callback;
    }
    state[kState] |= kWriting | kSync | kExpectWriteCb;
    stream._write(chunk, encoding, state.onwrite);
    state[kState] &= ~kSync;
  }

  const ret = state.length < state.highWaterMark || state.length === 0;

  if (!ret) {
    state[kState] |= kNeedDrain;
  }

  // Return false if errored or destroyed in order to break
  // any synchronous while(stream.write(data)) loops.
  return ret && (state[kState] & (kDestroyed | kErrored)) === 0;
}

// Steady state of a flowing pipe into a byte-mode Writable: one Buffer,
// nothing queued, and no user write callback. Returns undefined when the
// caller must use write() instead. Otherwise the same boolean as write().
const kWriteFlowBlock = kObjectMode | kDestroyed | kErrored | kSync |
  kEnding | kFinished | kWriting | kCorked | kBuffered | kEnded |
  kNeedDrain | kWriteCb | kExpectWriteCb | kBufferProcessing |
  kFinalCalled | kPrefinished | kOnFinished | kErrorEmitted;

function writeKnownBuffer(
  stream: PipeDestination & { _write?(chunk: unknown, encoding: string, cb: WriteCallback): void },
  chunk: BufferType,
): boolean | undefined {
  const state = stream._writableState;
  if (!(state instanceof WritableState) || state.length !== 0 || !(chunk instanceof Buffer))
    return undefined;

  const bits = state[kState];
  if ((bits & kConstructed) === 0 || (bits & kWriteFlowBlock) !== 0)
    return undefined;

  const len = chunk.length;
  state.pendingcb++;
  state.length = len;
  state.writelen = len;
  state[kState] = bits | kWriting | kSync | kExpectWriteCb;
  stream._write!(chunk, 'buffer', state.onwrite);
  state[kState] &= ~kSync;

  const ret = state.length < state.highWaterMark || state.length === 0;
  if (!ret)
    state[kState] |= kNeedDrain;
  return ret && (state[kState] & (kDestroyed | kErrored)) === 0;
}

ObjectDefineProperty(Writable, 'writeKnownBuffer', {
  __proto__: null,
  value: writeKnownBuffer,
  enumerable: false,
});

function doWrite(
  stream: WritableBase,
  state: WritableState,
  writev: boolean,
  len: number,
  chunk: unknown,
  encoding: string,
  cb: WriteCallback,
): void {
  state.writelen = len;
  if (cb !== nop) {
    state.writecb = cb;
  }
  state[kState] |= kWriting | kSync | kExpectWriteCb;
  if ((state[kState] & kDestroyed) !== 0)
    state.onwrite(new ERR_STREAM_DESTROYED('write'));
  else if (writev)
    stream._writev!(chunk as WritevChunks, state.onwrite);
  else
    stream._write(chunk, encoding, state.onwrite);
  state[kState] &= ~kSync;
}

function onwriteError(stream: WritableBase, state: WritableState, er: unknown, cb: WriteCallback): void {
  --state.pendingcb;

  cb(er as Error);
  // Ensure callbacks are invoked even when autoDestroy is
  // not enabled. Passing `er` here doesn't make sense since
  // it's related to one specific write, not to the buffered
  // writes.
  errorBuffer(state);
  // This can emit error, but error must always follow cb.
  errorOrDestroy(stream, er);
}

function onwrite(stream: WritableBase, er?: unknown): void {
  const state = stream._writableState;

  if ((state[kState] & kExpectWriteCb) === 0) {
    errorOrDestroy(stream, new ERR_MULTIPLE_CALLBACK());
    return;
  }

  const sync = (state[kState] & kSync) !== 0;
  const cb = (state[kState] & kWriteCb) !== 0 ? state[kWriteCbValue]! : nop;

  state.writecb = null;
  state[kState] &= ~(kWriting | kExpectWriteCb);
  state.length -= state.writelen;
  state.writelen = 0;

  if (er) {
    // Avoid V8 leak, https://github.com/nodejs/node/pull/34103#issuecomment-652002364
    if (typeof er === 'object' && 'stack' in er) {
      void er.stack;
    }

    if ((state[kState] & kErrored) === 0) {
      state[kErroredValue] = er;
      state[kState] |= kErrored;
    }

    // In case of duplex streams we need to notify the readable side of the
    // error.
    if (stream._readableState && !stream._readableState.errored) {
      stream._readableState.errored = er;
    }

    if (sync) {
      process.nextTick(onwriteError, stream, state, er, cb);
    } else {
      onwriteError(stream, state, er, cb);
    }
  } else {
    if ((state[kState] & kBuffered) !== 0) {
      clearBuffer(stream, state);
    }

    if (sync) {
      const needDrain = (state[kState] & kNeedDrain) !== 0 && state.length === 0;
      const needTick = needDrain || (state[kState] & kDestroyed) !== 0 || cb !== nop;

      // It is a common case that the callback passed to .write() is always
      // the same. In that case, we do not schedule a new nextTick(), but
      // rather just increase a counter, to improve performance and avoid
      // memory allocations.
      if (cb === nop) {
        if ((state[kState] & kAfterWritePending) === 0 && needTick) {
          process.nextTick(afterWrite, stream, state, 1, cb);
          state[kState] |= kAfterWritePending;
        } else {
          state.pendingcb--;
          if ((state[kState] & kEnding) !== 0) {
            finishMaybe(stream, state, true);
          }
        }
      } else if ((state[kState] & kAfterWriteTickInfo) !== 0 &&
                 state[kAfterWriteTickInfoValue]!.cb === cb) {
        state[kAfterWriteTickInfoValue]!.count++;
      } else if (needTick) {
        state[kAfterWriteTickInfoValue] = { count: 1, cb, stream, state };
        process.nextTick(afterWriteTick, state[kAfterWriteTickInfoValue]);
        state[kState] |= (kAfterWritePending | kAfterWriteTickInfo);
      } else {
        state.pendingcb--;
        if ((state[kState] & kEnding) !== 0) {
          finishMaybe(stream, state, true);
        }
      }
    } else {
      afterWrite(stream, state, 1, cb);
    }
  }
}

function afterWriteTick({ stream, state, count, cb }: AfterWriteTickInfo): void {
  state[kState] &= ~kAfterWriteTickInfo;
  state[kAfterWriteTickInfoValue] = null;
  afterWrite(stream, state, count, cb);
}

function afterWrite(stream: WritableBase, state: WritableState, count: number, cb: WriteCallback): void {
  state[kState] &= ~kAfterWritePending;

  const needDrain = (state[kState] & (kEnding | kNeedDrain | kDestroyed)) === kNeedDrain && state.length === 0;
  if (needDrain) {
    state[kState] &= ~kNeedDrain;
    stream.emit('drain');
  }

  while (count-- > 0) {
    state.pendingcb--;
    cb(null);
  }

  if ((state[kState] & kDestroyed) !== 0) {
    errorBuffer(state);
  }

  if ((state[kState] & kEnding) !== 0) {
    finishMaybe(stream, state, true);
  }
}

// If there's something in the buffer waiting, then invoke callbacks.
function errorBuffer(state: WritableState): void {
  if ((state[kState] & kWriting) !== 0) {
    return;
  }

  if ((state[kState] & kBuffered) !== 0) {
    const buffered = state[kBufferedValue]!;
    for (let n = state.bufferedIndex; n < buffered.length; ++n) {
      const { chunk, callback } = buffered[n]!;
      const len = (state[kState] & kObjectMode) !== 0 ? 1 : (chunk as BufferType | string).length;
      state.length -= len;
      callback((state.errored ?? new ERR_STREAM_DESTROYED('write')) as Error);
    }
  }

  callFinishedCallbacks(state, (state.errored ?? new ERR_STREAM_DESTROYED('end')) as Error);

  resetBuffer(state);
}

// If there's something in the buffer waiting, then process it.
function clearBuffer(stream: WritableBase, state: WritableState): void {
  if ((state[kState] & (kDestroyed | kBufferProcessing | kCorked | kBuffered | kConstructed)) !==
      (kBuffered | kConstructed)) {
    return;
  }

  const objectMode = (state[kState] & kObjectMode) !== 0;
  const buffered = state[kBufferedValue]!;
  const bufferedIndex = state.bufferedIndex;
  const bufferedLength = buffered.length - bufferedIndex;

  if (!bufferedLength) {
    return;
  }

  let i = bufferedIndex;

  state[kState] |= kBufferProcessing;
  if (bufferedLength > 1 && stream._writev) {
    state.pendingcb -= bufferedLength - 1;

    const callback: WriteCallback = (state[kState] & kAllNoop) !== 0 ? nop : (err?: Error | null) => {
      for (let n = i; n < buffered.length; ++n) {
        buffered[n]!.callback(err);
      }
    };
    // Make a copy of `buffered` if it's going to be used by `callback` above,
    // since `doWrite` will mutate the array.
    const chunks = ((state[kState] & kAllNoop) !== 0 && i === 0 ?
      buffered : ArrayPrototypeSlice(buffered, i)) as WritevChunks;
    chunks.allBuffers = (state[kState] & kAllBuffers) !== 0;

    doWrite(stream, state, true, state.length, chunks, '', callback);

    resetBuffer(state);
  } else {
    do {
      const { chunk, encoding, callback } = buffered[i]!;
      buffered[i++] = null;
      const len = objectMode ? 1 : (chunk as BufferType | string).length;
      doWrite(stream, state, false, len, chunk, encoding, callback);
    } while (i < buffered.length && (state[kState] & kWriting) === 0);

    if (i === buffered.length) {
      resetBuffer(state);
    } else if (i > 256 && i * 2 >= buffered.length) {
      buffered.splice(0, i);
      state.bufferedIndex = 0;
    } else {
      state.bufferedIndex = i;
    }
  }
  state[kState] &= ~kBufferProcessing;
}

Writable.prototype._write = function(
  this: Writable,
  chunk: unknown,
  encoding: string,
  cb: WriteCallback,
): void {
  if (this._writev) {
    this._writev([{ chunk, encoding }], cb);
  } else {
    throw new ERR_METHOD_NOT_IMPLEMENTED('_write()');
  }
};

Writable.prototype._writev = null;

Writable.prototype.end = function(
  this: Writable,
  chunk?: unknown,
  encoding?: string | WriteCallback | null,
  cb?: WriteCallback,
): Writable {
  const state = this._writableState;

  let data: unknown = chunk;
  let enc: string | null | undefined;
  let callback: WriteCallback | undefined = cb;

  if (typeof data === 'function') {
    callback = data as WriteCallback;
    data = null;
    enc = null;
  } else if (typeof encoding === 'function') {
    callback = encoding;
    enc = null;
  } else {
    enc = encoding;
  }

  let err: Error | undefined;

  if (data != null) {
    const ret = _write(this, data, enc);
    if (ret instanceof Error) {
      err = ret;
    }
  }

  // .end() fully uncorks.
  if ((state[kState] & kCorked) !== 0) {
    state.corked = 1;
    this.uncork();
  }

  if (err) {
    // Do nothing...
  } else if ((state[kState] & (kEnding | kErrored)) === 0) {
    // This is forgiving in terms of unnecessary calls to end() and can hide
    // logic errors. However, usually such errors are harmless and causing a
    // hard error can be disproportionately destructive. It is not always
    // trivial for the user to determine whether end() needs to be called
    // or not.

    state[kState] |= kEnding;
    finishMaybe(this, state, true);
    state[kState] |= kEnded;
  } else if ((state[kState] & kFinished) !== 0) {
    err = new ERR_STREAM_ALREADY_FINISHED('end');
  } else if ((state[kState] & kDestroyed) !== 0) {
    err = new ERR_STREAM_DESTROYED('end');
  }

  if (typeof callback === 'function') {
    if (err) {
      process.nextTick(callback, err);
    } else if ((state[kState] & kErrored) !== 0) {
      process.nextTick(callback, state[kErroredValue]);
    } else if ((state[kState] & kFinished) !== 0) {
      process.nextTick(callback, null);
    } else {
      state[kState] |= kOnFinished;
      state[kOnFinishedValue] ??= [];
      state[kOnFinishedValue].push(callback);
    }
  }

  return this;
};

function needFinish(state: WritableState): boolean {
  return (
    // State is ended && constructed but not destroyed, finished, writing, errorEmitted or closedEmitted
    (state[kState] & (
      kEnding |
      kDestroyed |
      kConstructed |
      kFinished |
      kWriting |
      kErrorEmitted |
      kCloseEmitted |
      kErrored |
      kBuffered
    )) === (kEnding | kConstructed) && state.length === 0
  );
}

function onFinish(stream: WritableBase, state: WritableState, err?: unknown): void {
  if ((state[kState] & kPrefinished) !== 0) {
    errorOrDestroy(stream, err ?? new ERR_MULTIPLE_CALLBACK());
    return;
  }
  state.pendingcb--;
  if (err) {
    callFinishedCallbacks(state, err as Error);
    errorOrDestroy(stream, err, (state[kState] & kSync) !== 0);
  } else if (needFinish(state)) {
    state[kState] |= kPrefinished;
    stream.emit('prefinish');
    // Backwards compat. Don't check state.sync here.
    // Some streams assume 'finish' will be emitted
    // asynchronously relative to _final callback.
    state.pendingcb++;
    process.nextTick(finish, stream, state);
  }
}

function prefinish(stream: WritableBase, state: WritableState): void {
  if ((state[kState] & (kPrefinished | kFinalCalled)) !== 0) {
    return;
  }

  if (typeof stream._final === 'function' && (state[kState] & kDestroyed) === 0) {
    state[kState] |= kFinalCalled | kSync;
    state.pendingcb++;

    try {
      stream._final((err) => onFinish(stream, state, err));
    } catch (err) {
      onFinish(stream, state, err);
    }

    state[kState] &= ~kSync;
  } else {
    state[kState] |= kFinalCalled | kPrefinished;
    stream.emit('prefinish');
  }
}

function finishMaybe(stream: WritableBase, state: WritableState, sync?: boolean): void {
  if (needFinish(state)) {
    prefinish(stream, state);
    if (state.pendingcb === 0) {
      if (sync) {
        state.pendingcb++;
        process.nextTick((stream: WritableBase, state: WritableState) => {
          if (needFinish(state)) {
            finish(stream, state);
          } else {
            state.pendingcb--;
          }
        }, stream, state);
      } else if (needFinish(state)) {
        state.pendingcb++;
        finish(stream, state);
      }
    }
  }
}

function finish(stream: WritableBase, state: WritableState): void {
  state.pendingcb--;
  state[kState] |= kFinished;

  callFinishedCallbacks(state, null);

  stream.emit('finish');

  if ((state[kState] & kAutoDestroy) !== 0) {
    // In case of duplex streams we need a way to detect
    // if the readable side is ready for autoDestroy as well.
    const rState = stream._readableState;
    const autoDestroy = !rState || (
      rState.autoDestroy &&
      // We don't expect the readable to ever 'end'
      // if readable is explicitly set to false.
      (rState.endEmitted || rState.readable === false)
    );
    if (autoDestroy) {
      stream.destroy();
    }
  }
}

function callFinishedCallbacks(state: WritableState, err: Error | null): void {
  if ((state[kState] & kOnFinished) === 0) {
    return;
  }

  const onfinishCallbacks = state[kOnFinishedValue]!;
  state[kOnFinishedValue] = null;
  state[kState] &= ~kOnFinished;
  for (let i = 0; i < onfinishCallbacks.length; i++) {
    onfinishCallbacks[i](err);
  }
}

ObjectDefineProperties(Writable.prototype, {
  closed: {
    __proto__: null,
    get(this: Writable): boolean {
      return this._writableState ? (this._writableState[kState] & kClosed) !== 0 : false;
    },
  },

  destroyed: {
    __proto__: null,
    get(this: Writable): boolean {
      return this._writableState ? (this._writableState[kState] & kDestroyed) !== 0 : false;
    },
    set(this: Writable, value: boolean): void {
      // Backward compatibility, the user is explicitly managing destroyed.
      if (!this._writableState) return;

      if (value) this._writableState[kState] |= kDestroyed;
      else this._writableState[kState] &= ~kDestroyed;
    },
  },

  writable: {
    __proto__: null,
    get(this: Writable): boolean {
      const w = this._writableState;
      // w.writable === false means that this is part of a Duplex stream
      // where the writable side was disabled upon construction.
      // Compat. The user might manually disable writable side through
      // deprecated setter.
      return !!w && w.writable !== false &&
        (w[kState] & (kEnding | kEnded | kDestroyed | kErrored)) === 0;
    },
    set(this: Writable, val: unknown): void {
      // Backwards compatible.
      if (this._writableState) {
        this._writableState.writable = !!val;
      }
    },
  },

  writableFinished: {
    __proto__: null,
    get(this: Writable): boolean {
      const state = this._writableState;
      return state ? (state[kState] & kFinished) !== 0 : false;
    },
  },

  writableObjectMode: {
    __proto__: null,
    get(this: Writable): boolean {
      const state = this._writableState;
      return state ? (state[kState] & kObjectMode) !== 0 : false;
    },
  },

  writableBuffer: {
    __proto__: null,
    get(this: Writable): (BufferedWriteRequest | null)[] {
      const state = this._writableState;
      return state && state.getBuffer();
    },
  },

  writableEnded: {
    __proto__: null,
    get(this: Writable): boolean {
      const state = this._writableState;
      return state ? (state[kState] & kEnding) !== 0 : false;
    },
  },

  writableNeedDrain: {
    __proto__: null,
    get(this: Writable): boolean {
      const state = this._writableState;
      return state ? (state[kState] & (kDestroyed | kEnding | kNeedDrain)) === kNeedDrain : false;
    },
  },

  writableHighWaterMark: {
    __proto__: null,
    get(this: Writable): number | undefined {
      const state = this._writableState;
      return state?.highWaterMark;
    },
  },

  writableCorked: {
    __proto__: null,
    get(this: Writable): number {
      const state = this._writableState;
      return state ? state.corked : 0;
    },
  },

  writableLength: {
    __proto__: null,
    get(this: Writable): number | undefined {
      const state = this._writableState;
      return state?.length;
    },
  },

  errored: {
    __proto__: null,
    enumerable: false,
    get(this: Writable): unknown {
      const state = this._writableState;
      return state ? state.errored : null;
    },
  },

  writableAborted: {
    __proto__: null,
    get(this: Writable): boolean {
      const state = this._writableState;
      return (
        (state[kState] & (kHasWritable | kWritable)) !== kHasWritable &&
        (state[kState] & (kDestroyed | kErrored)) !== 0 &&
        (state[kState] & kFinished) === 0
      );
    },
  },
});

const destroy = destroyImpl.destroy;
function writableDestroy<T extends WritableBase>(
  this: T,
  err?: unknown,
  cb?: (err?: unknown) => void,
): T {
  const state = this._writableState;

  // Invoke pending callbacks.
  if ((state[kState] & (kBuffered | kOnFinished)) !== 0 && (state[kState] & kDestroyed) === 0) {
    process.nextTick(errorBuffer, state);
  }

  destroy.call(this, err, cb);
  return this;
}
Writable.prototype.destroy = writableDestroy;

Writable.prototype._undestroy = destroyImpl.undestroy;
Writable.prototype._destroy = function(this: Writable, err: unknown, cb: (err?: unknown) => void): void {
  cb(err);
};

Writable.prototype[EE.captureRejectionSymbol] = function(this: Writable, err: unknown): void {
  this.destroy(err);
};

let webStreamsAdapters: WebStreamsAdaptersModule | undefined;

// Lazy to avoid circular references
// `Duplex.from`, and `compose` and `pipeline` by it, ask `fromWeb` too.
const loadWebStreams = loadFor(
  ['toWeb', 'fromWeb', 'from', 'compose', 'pipeline'],
  () => require('node:internal/webstreams/adapters') as WebStreamsAdaptersModule,
);
function lazyWebStreams(): WebStreamsAdaptersModule {
  if (webStreamsAdapters === undefined)
    webStreamsAdapters = loadWebStreams();
  return webStreamsAdapters;
}

Writable.fromWeb = function(writableStream: WebStreamLike, options?: Record<string, unknown>): Writable {
  return lazyWebStreams().newStreamWritableFromWritableStream(
    writableStream,
    options);
};

Writable.toWeb = function(streamWritable: Writable): WebStreamLike {
  return lazyWebStreams().newWritableStreamFromStreamWritable(streamWritable);
};

Writable.prototype[SymbolAsyncDispose] = async function(this: Writable): Promise<void> {
  let error: Error | null | undefined;
  if (!this.destroyed) {
    error = this.writableFinished ? null : new AbortError();
    this.destroy(error);
  }
  await new Promise<null>((resolve, reject) =>
    eos(this, (err) => (err && err.name !== 'AbortError' ? reject(err) : resolve(null))),
  );
};

// What decides whether a chunk would go through at once, and how the bits are when a string would.
const kBusyBits = kObjectMode | kErrored | kConstructed | kDestroyed | kEnding | kNeedDrain | kWriting |
  kCorked | kBuffered | kDecodeStrings | kDefaultUTF8Encoding;
const kIdleBits = kConstructed | kDecodeStrings | kDefaultUTF8Encoding;

/** Vela: whether a UTF-8 string given to `stream` now would reach `_write` at once, as bytes. */
function isIdle(stream: WritableBase): boolean {
  const state = stream._writableState;
  return (state[kState] & kBusyBits) === kIdleBits && state.length === 0;
}

export default Writable;
export {
  isIdle,
  Writable,
  WritableState,
  writeKnownBuffer,
  writableDestroy,
};
