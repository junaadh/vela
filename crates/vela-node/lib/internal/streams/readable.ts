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

// Ported from Node.js v26.12.1, lib/internal/streams/readable.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  ArrayPrototypeIndexOf,
  AsyncIteratorPrototype,
  FunctionPrototypeBind,
  FunctionPrototypeCall,
  NumberIsInteger,
  NumberIsNaN,
  NumberParseInt,
  ObjectDefineProperties,
  ObjectKeys,
  ObjectSetPrototypeOf,
  Promise,
  PromisePrototypeThen,
  PromiseReject,
  PromiseResolve,
  ReflectApply,
  ReflectGet,
  ReflectSet,
  SafeSet,
  Symbol,
  SymbolFor,
  TypedArrayPrototypeSet,
  Boolean,
} = primordials;
// A unique symbol keeps its type only in a binding that declares it.
const SymbolAsyncDispose: typeof globalThis.Symbol.asyncDispose = primordials.SymbolAsyncDispose;
const SymbolAsyncIterator: typeof globalThis.Symbol.asyncIterator = primordials.SymbolAsyncIterator;

import EE, { type EventEmitterOptions, type Listener } from 'node:events';
import {
  Stream,
  prependListener,
  type PipeDestination,
  type PipeOptions,
  type Stream as LegacyStream,
  type StreamConstructor,
} from 'node:internal/streams/legacy';
import { Buffer, type BufferType } from 'node:buffer';
import { FastBuffer } from 'node:internal/buffer';
import { isArrayBufferView } from 'node:internal/util/types';

import {
  addAbortSignal,
  addAbortSignalNoValidate,
} from 'node:internal/streams/add-abort-signal';
import { eos } from 'node:internal/streams/end-of-stream';
import { getOptionValue } from 'node:internal/options';
import { loadFor } from 'node:internal/util';
import { debuglog } from 'node:internal/util/debuglog';
import destroyImpl, {
  errorOrDestroy,
  type DestroyableReadableState,
  type DestroyableStream,
} from 'node:internal/streams/destroy';
import {
  getHighWaterMark,
  getDefaultHighWaterMark,
  type HighWaterMarkOptions,
} from 'node:internal/streams/state';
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
  type NodeStream,
  type WebStreamLike,
} from 'node:internal/streams/utils';

import {
  AbortError,
  aggregateTwoErrors,
  codes,
} from 'node:internal/errors';
const {
  ERR_INVALID_ARG_TYPE,
  ERR_METHOD_NOT_IMPLEMENTED,
  ERR_OUT_OF_RANGE,
  ERR_STREAM_ITER_MISSING_FLAG,
  ERR_STREAM_PUSH_AFTER_EOF,
  ERR_STREAM_UNSHIFT_AFTER_END_EVENT,
  ERR_UNKNOWN_ENCODING,
} = codes;
import {
  validateAbortSignal,
  validateObject,
} from 'node:internal/validators';

import { StringDecoder } from 'node:string_decoder';
import from from 'node:internal/streams/from';
import FixedQueue from 'node:internal/fixed_queue';
import type { AbortSignal } from 'node:internal/abort_controller';
import type {
  MapOperatorOptions,
  OperatorCallbackOptions,
  SignalOperatorOptions,
} from 'node:internal/streams/operators';
import type { Duplex } from 'node:internal/streams/duplex';

type StringDecoderInstance = InstanceType<typeof StringDecoder>;

interface StreamWithBufferHelpers extends StreamConstructor {
  _isArrayBufferView?(value: unknown): value is ArrayBufferView;
  _uint8ArrayToBuffer?(chunk: ArrayBufferView): BufferType;
}

const streamWithHelpers = Stream as StreamWithBufferHelpers;

function defaultUint8ArrayToBuffer(chunk: ArrayBufferView): BufferType {
  return new FastBuffer(chunk.buffer, chunk.byteOffset, chunk.byteLength);
}

let debug: (...args: unknown[]) => void = debuglog('stream', (fn) => {
  debug = fn;
});

const nop = (): void => {};

const kErroredValue: unique symbol = Symbol('kErroredValue') as typeof kErroredValue;
const kDefaultEncodingValue: unique symbol = Symbol('kDefaultEncodingValue') as typeof kDefaultEncodingValue;
const kDecoderValue: unique symbol = Symbol('kDecoderValue') as typeof kDecoderValue;
const kEncodingValue: unique symbol = Symbol('kEncodingValue') as typeof kEncodingValue;

const kEnded = 1 << 9;
const kEndEmitted = 1 << 10;
const kReading = 1 << 11;
const kSync = 1 << 12;
const kNeedReadable = 1 << 13;
const kEmittedReadable = 1 << 14;
const kReadableListening = 1 << 15;
const kResumeScheduled = 1 << 16;
const kMultiAwaitDrain = 1 << 17;
const kReadingMore = 1 << 18;
const kDataEmitted = 1 << 19;
const kDefaultUTF8Encoding = 1 << 20;
const kDecoder = 1 << 21;
const kEncoding = 1 << 22;
const kHasFlowing = 1 << 23;
const kFlowing = 1 << 24;
const kHasPaused = 1 << 25;
const kPaused = 1 << 26;
const kDataListening = 1 << 27;
const kEndScheduled = 1 << 28;
const kEofReadablePending = 1 << 29;
// Set only while flowSync() is inside _read(). push() then keeps the
// chunk on state.fastChunk instead of the buffer array.
const kFastPush = 1 << 30;

/** Subset of options read by `new ReadableState(options, stream, isDuplex)`. */
export interface ReadableStateOptions extends HighWaterMarkOptions {
  encoding?: string | null;
  defaultEncoding?: string | null;
  objectMode?: boolean;
  readableObjectMode?: boolean;
  emitClose?: boolean;
  autoDestroy?: boolean;
}

/** Options accepted by `new Readable(options)`. */
export interface ReadableOptions extends EventEmitterOptions, ReadableStateOptions {
  __proto__?: null;
  signal?: AbortSignal;
  read?(this: Readable, size: number): void;
  destroy?(this: Readable, error: Error | null, callback: (error?: Error | null) => void): void;
  construct?(this: Readable, callback: (error?: Error | null) => void): void;
}

/** Options accepted by `readable.iterator(options)`. */
export interface ReadableIteratorOptions {
  destroyOnReturn?: boolean;
}

/** Options accepted by `readable.compose(stream, options)`. */
export interface ReadableComposeOptions {
  signal?: AbortSignal;
}

/** An async iterator over a Readable stream, carrying a reference to its stream. */
export interface ReadableAsyncIterator extends AsyncIterableIterator<unknown> {
  stream?: NodeStream;
}

/** Internal state of a `Readable` stream (`stream._readableState`). */
export interface ReadableState extends DestroyableReadableState {
  [kState]: number;
  [kErroredValue]?: unknown;
  [kDefaultEncodingValue]?: string;
  [kDecoderValue]?: StringDecoderInstance;
  [kEncodingValue]?: string;
  highWaterMark: number;
  buffer: unknown[];
  bufferIndex: number;
  length: number;
  fastChunk: BufferType | null;
  pipeOnData: ((chunk: unknown) => void) | null;
  pipePause: (() => void) | null;
  pipes: PipeDestination[];
  awaitDrainWriters: PipeDestination | Set<PipeDestination> | null;
  readable?: boolean;
  objectMode: boolean;
  ended: boolean;
  endEmitted: boolean;
  reading: boolean;
  constructed: boolean;
  sync: boolean;
  needReadable: boolean;
  emittedReadable: boolean;
  readableListening: boolean;
  resumeScheduled: boolean;
  errorEmitted: boolean;
  emitClose: boolean;
  autoDestroy: boolean;
  destroyed: boolean;
  closed: boolean;
  closeEmitted: boolean;
  multiAwaitDrain: boolean;
  readingMore: boolean;
  dataEmitted: boolean;
  errored: unknown;
  defaultEncoding: string;
  decoder: StringDecoderInstance | null;
  encoding: string | null;
  flowing: boolean | null;
  readonly pipesCount: number;
  paused: boolean;
  [kOnConstructed](stream: Readable): void;
}

export interface ReadableStateConstructor {
  new (options?: ReadableStateOptions | null, stream?: Readable, isDuplex?: boolean): ReadableState;
  (this: ReadableState, options?: ReadableStateOptions | null, stream?: Readable, isDuplex?: boolean): void;
  readonly prototype: ReadableState;
}

/** A Node.js `Readable` stream. */
export interface Readable extends LegacyStream, DestroyableStream {
  _readableState: ReadableState;
  readable: boolean;
  readonly readableDidRead: boolean;
  readonly readableAborted: boolean;
  readonly readableHighWaterMark: number;
  readonly readableBuffer: unknown[] | undefined;
  readableFlowing: boolean | null;
  readonly readableLength: number;
  readonly readableObjectMode: boolean;
  readonly readableEncoding: string | null;
  readonly errored: unknown;
  readonly closed: boolean;
  destroyed: boolean;
  readonly readableEnded: boolean;
  _read(size?: number): void;
  _destroy(err: unknown, cb: (err?: unknown) => void): void;
  _undestroy(): void;
  destroy(err?: unknown, cb?: (err?: unknown) => void): this;
  push(chunk: unknown, encoding?: string | null): boolean;
  unshift(chunk: unknown, encoding?: string | null): boolean;
  isPaused(): boolean;
  setEncoding(enc: string): this;
  read(n?: number): unknown;
  pipe<T extends PipeDestination>(dest: T, pipeOpts?: PipeOptions): T;
  unpipe(dest?: PipeDestination): this;
  on(ev: string | symbol, fn: Listener): this;
  addListener(ev: string | symbol, fn: Listener): this;
  removeListener(ev: string | symbol, fn: Listener): this;
  off(ev: string | symbol, fn: Listener): this;
  removeAllListeners(ev?: string | symbol): this;
  resume(): this;
  pause(): this;
  wrap(stream: NodeStream): this;
  iterator(options?: ReadableIteratorOptions): ReadableAsyncIterator;
  compose(stream: unknown, options?: ReadableComposeOptions): Duplex;
  [SymbolAsyncIterator](): ReadableAsyncIterator;
  [SymbolAsyncDispose](): Promise<void>;
  [EE.captureRejectionSymbol](err: unknown): void;
  // Stream operators attached by node:stream.
  map?(fn: (value: unknown, options: OperatorCallbackOptions) => unknown, options?: MapOperatorOptions): Readable;
  filter?(fn: (value: unknown, options: OperatorCallbackOptions) => unknown, options?: MapOperatorOptions): Readable;
  flatMap?(
    fn: (value: unknown, options: OperatorCallbackOptions) => Iterable<unknown> | AsyncIterable<unknown> | Promise<Iterable<unknown> | AsyncIterable<unknown>>,
    options?: MapOperatorOptions,
  ): Readable;
  drop?(number: number, options?: SignalOperatorOptions): Readable;
  take?(number: number, options?: SignalOperatorOptions): Readable;
  every?(fn: (value: unknown, options: OperatorCallbackOptions) => unknown, options?: MapOperatorOptions): Promise<boolean>;
  forEach?(fn: (value: unknown, options: OperatorCallbackOptions) => unknown, options?: MapOperatorOptions): Promise<void>;
  reduce?(
    reducer: (previous: unknown, data: unknown, options: OperatorCallbackOptions) => unknown,
    initialValue?: unknown,
    options?: SignalOperatorOptions,
  ): Promise<unknown>;
  toArray?(options?: SignalOperatorOptions): Promise<unknown[]>;
  some?(fn: (value: unknown, options: OperatorCallbackOptions) => unknown, options?: MapOperatorOptions): Promise<boolean>;
  find?(fn: (value: unknown, options: OperatorCallbackOptions) => unknown, options?: MapOperatorOptions): Promise<unknown>;
}

/** Source accepted by `Readable.wrap(src, options)`. */
export interface WrapSource extends NodeStream {
  objectMode?: boolean;
}

export interface ReadableConstructor extends Omit<StreamConstructor, 'prototype'> {
  new (options?: ReadableOptions): Readable;
  (this: Readable | unknown, options?: ReadableOptions): Readable | void;
  readonly prototype: Readable;
  ReadableState: ReadableStateConstructor;
  _fromList: typeof fromList;
  from(iterable: unknown, opts?: ReadableOptions): Readable;
  fromWeb(readableStream: WebStreamLike, options?: Record<string, unknown>): Readable;
  toWeb(streamReadable: Readable, options?: Record<string, unknown>): WebStreamLike;
  wrap(src: WrapSource, options?: ReadableOptions): Readable;
}

interface WritableModule {
  writeKnownBuffer(stream: PipeDestination, chunk: BufferType): boolean | undefined;
}

interface ComposeModule {
  default: (...streams: unknown[]) => Duplex;
}

interface WebStreamsAdaptersModule {
  newStreamReadableFromReadableStream(readableStream: WebStreamLike, options?: Record<string, unknown>): Readable;
  newReadableStreamFromStreamReadable(streamReadable: Readable, options?: Record<string, unknown>): WebStreamLike;
}

type IterClassicModule = typeof import('node:internal/streams/iter/classic');
type IterTypesModule = typeof import('node:internal/streams/iter/types');
const loadIterClassic = loadFor(['--experimental-stream-iter'], () => require('node:internal/streams/iter/classic') as IterClassicModule);

// TODO(benjamingr) it is likely slower to do it this way than with free functions
function makeBitMapDescriptor(bit: number): PropertyDescriptor {
  return {
    enumerable: false,
    get(this: ReadableState): boolean { return (this[kState] & bit) !== 0; },
    set(this: ReadableState, value: unknown): void {
      if (value) this[kState] |= bit;
      else this[kState] &= ~bit;
    },
  };
}

const ReadableState: ReadableStateConstructor = function(
  this: ReadableState,
  options?: ReadableStateOptions | null,
  _stream?: Readable,
  isDuplex?: boolean,
): void {
  // Bit map field to store ReadableState more efficiently with 1 bit per field
  // instead of a V8 slot per field.
  this[kState] = kEmitClose | kAutoDestroy | kConstructed | kSync;

  // Object stream flag. Used to make read(n) ignore n and to
  // make all the buffer merging and length checks go away.
  if (options?.objectMode)
    this[kState] |= kObjectMode;

  if (isDuplex && options?.readableObjectMode)
    this[kState] |= kObjectMode;

  // The point at which it stops calling _read() to fill the buffer
  // Note: 0 is a valid value, means "don't call _read preemptively ever"
  this.highWaterMark = options ?
    getHighWaterMark(this, options, 'readableHighWaterMark', Boolean(isDuplex)) :
    getDefaultHighWaterMark(false);

  this.buffer = [];
  this.bufferIndex = 0;
  this.length = 0;
  // Chunk prefetched by flowSync(), kept off the buffer array.
  this.fastChunk = null;
  // The sole pipe() 'data' listener, when there is exactly one destination.
  // flowSync() writes buffers straight to that destination.
  this.pipeOnData = null;
  this.pipePause = null;
  this.pipes = [];

  // Should close be emitted on destroy. Defaults to true.
  if (options && options.emitClose === false) this[kState] &= ~kEmitClose;

  // Should .destroy() be called after 'end' (and potentially 'finish').
  if (options && options.autoDestroy === false) this[kState] &= ~kAutoDestroy;

  // Crypto is kind of old and crusty.  Historically, its default string
  // encoding is 'binary' so we have to make this configurable.
  // Everything else in the universe uses 'utf8', though.
  const defaultEncoding = options?.defaultEncoding;
  if (defaultEncoding == null || defaultEncoding === 'utf8' || defaultEncoding === 'utf-8') {
    this[kState] |= kDefaultUTF8Encoding;
  } else if (Buffer.isEncoding(defaultEncoding)) {
    this.defaultEncoding = defaultEncoding;
  } else {
    throw new ERR_UNKNOWN_ENCODING(defaultEncoding);
  }

  // Ref the piped dest which we need a drain event on it
  // type: null | Writable | Set<Writable>.
  this.awaitDrainWriters = null;

  if (options?.encoding) {
    this.decoder = new StringDecoder(options.encoding);
    this.encoding = options.encoding;
  }
} as ReadableStateConstructor;

ObjectDefineProperties(ReadableState.prototype, {
  objectMode: makeBitMapDescriptor(kObjectMode),
  ended: makeBitMapDescriptor(kEnded),
  endEmitted: makeBitMapDescriptor(kEndEmitted),
  reading: makeBitMapDescriptor(kReading),
  // Stream is still being constructed and cannot be
  // destroyed until construction finished or failed.
  // Async construction is opt in, therefore we start as
  // constructed.
  constructed: makeBitMapDescriptor(kConstructed),
  // A flag to be able to tell if the event 'readable'/'data' is emitted
  // immediately, or on a later tick.  We set this to true at first, because
  // any actions that shouldn't happen until "later" should generally also
  // not happen before the first read call.
  sync: makeBitMapDescriptor(kSync),
  // Whenever we return null, then we set a flag to say
  // that we're awaiting a 'readable' event emission.
  needReadable: makeBitMapDescriptor(kNeedReadable),
  emittedReadable: makeBitMapDescriptor(kEmittedReadable),
  readableListening: makeBitMapDescriptor(kReadableListening),
  resumeScheduled: makeBitMapDescriptor(kResumeScheduled),
  // True if the error was already emitted and should not be thrown again.
  errorEmitted: makeBitMapDescriptor(kErrorEmitted),
  emitClose: makeBitMapDescriptor(kEmitClose),
  autoDestroy: makeBitMapDescriptor(kAutoDestroy),
  // Has it been destroyed.
  destroyed: makeBitMapDescriptor(kDestroyed),
  // Indicates whether the stream has finished destroying.
  closed: makeBitMapDescriptor(kClosed),
  // True if close has been emitted or would have been emitted
  // depending on emitClose.
  closeEmitted: makeBitMapDescriptor(kCloseEmitted),
  multiAwaitDrain: makeBitMapDescriptor(kMultiAwaitDrain),
  // If true, a maybeReadMore has been scheduled.
  readingMore: makeBitMapDescriptor(kReadingMore),
  dataEmitted: makeBitMapDescriptor(kDataEmitted),

  // Indicates whether the stream has errored. When true no further
  // _read calls, 'data' or 'readable' events should occur. This is needed
  // since when autoDestroy is disabled we need a way to tell whether the
  // stream has failed.
  errored: {
    __proto__: null,
    enumerable: false,
    get(this: ReadableState): unknown {
      return (this[kState] & kErrored) !== 0 ? this[kErroredValue] : null;
    },
    set(this: ReadableState, value: unknown): void {
      if (value) {
        this[kErroredValue] = value;
        this[kState] |= kErrored;
      } else {
        this[kState] &= ~kErrored;
      }
    },
  },

  defaultEncoding: {
    __proto__: null,
    enumerable: false,
    get(this: ReadableState): string {
      return (this[kState] & kDefaultUTF8Encoding) !== 0 ? 'utf8' : this[kDefaultEncodingValue]!;
    },
    set(this: ReadableState, value: string): void {
      if (value === 'utf8' || value === 'utf-8') {
        this[kState] |= kDefaultUTF8Encoding;
      } else {
        this[kState] &= ~kDefaultUTF8Encoding;
        this[kDefaultEncodingValue] = value;
      }
    },
  },

  decoder: {
    __proto__: null,
    enumerable: false,
    get(this: ReadableState): StringDecoderInstance | null {
      return (this[kState] & kDecoder) !== 0 ? this[kDecoderValue]! : null;
    },
    set(this: ReadableState, value: StringDecoderInstance | null): void {
      if (value) {
        this[kDecoderValue] = value;
        this[kState] |= kDecoder;
      } else {
        this[kState] &= ~kDecoder;
      }
    },
  },

  encoding: {
    __proto__: null,
    enumerable: false,
    get(this: ReadableState): string | null {
      return (this[kState] & kEncoding) !== 0 ? this[kEncodingValue]! : null;
    },
    set(this: ReadableState, value: string | null): void {
      if (value) {
        this[kEncodingValue] = value;
        this[kState] |= kEncoding;
      } else {
        this[kState] &= ~kEncoding;
      }
    },
  },

  flowing: {
    __proto__: null,
    enumerable: false,
    get(this: ReadableState): boolean | null {
      return (this[kState] & kHasFlowing) !== 0 ? (this[kState] & kFlowing) !== 0 : null;
    },
    set(this: ReadableState, value: boolean | null | undefined): void {
      if (value == null) {
        this[kState] &= ~(kHasFlowing | kFlowing);
      } else if (value) {
        this[kState] |= (kHasFlowing | kFlowing);
      } else {
        this[kState] |= kHasFlowing;
        this[kState] &= ~kFlowing;
      }
    },
  },
});

ReadableState.prototype[kOnConstructed] = function onConstructed(this: ReadableState, stream: Readable): void {
  if ((this[kState] & kNeedReadable) !== 0) {
    maybeReadMore(stream, this);
  }
};

const Readable: ReadableConstructor = function(
  this: Readable,
  options?: ReadableOptions,
): Readable | void {
  if (!(this instanceof Readable))
    return new Readable(options);

  this._events ??= {
    close: undefined,
    error: undefined,
    data: undefined,
    end: undefined,
    readable: undefined,
    // Skip uncommon events...
    // pause: undefined,
    // resume: undefined,
    // pipe: undefined,
    // unpipe: undefined,
    // [destroyImpl.kConstruct]: undefined,
    // [destroyImpl.kDestroy]: undefined,
  };

  this._readableState = new ReadableState(options, this, false);

  if (options) {
    if (typeof options.read === 'function')
      this._read = options.read;

    if (typeof options.destroy === 'function')
      this._destroy = options.destroy;

    if (typeof options.construct === 'function')
      this._construct = options.construct;

    if (options.signal)
      addAbortSignal(options.signal, this);
  }

  Stream.call(this, options);

  if (this._construct != null) {
    destroyImpl.construct(this, () => {
      this._readableState[kOnConstructed](this);
    });
  }
} as ReadableConstructor;

Readable.ReadableState = ReadableState;

ObjectSetPrototypeOf(Readable.prototype, Stream.prototype);
ObjectSetPrototypeOf(Readable, Stream);

Readable.prototype.destroy = destroyImpl.destroy;
Readable.prototype._undestroy = destroyImpl.undestroy;
Readable.prototype._destroy = function(this: Readable, err: unknown, cb: (err?: unknown) => void): void {
  cb(err);
};

Readable.prototype[EE.captureRejectionSymbol] = function(this: Readable, err: unknown): void {
  this.destroy(err);
};

Readable.prototype[SymbolAsyncDispose] = async function(this: Readable): Promise<void> {
  let error: Error | null | undefined;
  if (!this.destroyed) {
    error = this.readableEnded ? null : new AbortError();
    this.destroy(error);
  }
  await new Promise<null>((resolve, reject) =>
    eos(this, (err) => (err && err !== error ? reject(err) : resolve(null))),
  );
};

// Manually shove something into the read() buffer.
// This returns true if the highWaterMark has not been hit yet,
// similar to how Writable.write() returns true if you should
// write() some more.
Readable.prototype.push = function(this: Readable, chunk: unknown, encoding?: string | null): boolean {
  const state = this._readableState;

  // flowSync() is inside _read() and wants a single buffer parked on
  // fastChunk. A second push, a string, or EOF drops back to the buffer.
  if ((state[kState] & kFastPush) !== 0 && encoding == null &&
      state.fastChunk == null && chunk instanceof Buffer && chunk.length > 0) {
    state.fastChunk = chunk;
    state.length = chunk.length;
    state[kState] &= ~kReading;
    return chunk.length < state.highWaterMark;
  }
  if ((state[kState] & kFastPush) !== 0) {
    state[kState] &= ~kFastPush;
    if (state.fastChunk != null) {
      const first = state.fastChunk;
      state.fastChunk = null;
      state.length = 0;
      readableAddChunkPushByteMode(this, state, first);
    }
  }

  debug('push', chunk);

  return (state[kState] & kObjectMode) === 0 ?
    readableAddChunkPushByteMode(this, state, chunk, encoding) :
    readableAddChunkPushObjectMode(this, state, chunk, encoding);
};

// Unshift should *always* be something directly out of read().
Readable.prototype.unshift = function(this: Readable, chunk: unknown, encoding?: string | null): boolean {
  debug('unshift', chunk);
  const state = this._readableState;
  return (state[kState] & kObjectMode) === 0 ?
    readableAddChunkUnshiftByteMode(this, state, chunk, encoding) :
    readableAddChunkUnshiftObjectMode(this, state, chunk);
};

function readableAddChunkUnshiftByteMode(
  stream: Readable,
  state: ReadableState,
  chunk: unknown,
  encoding?: string | null,
): boolean {
  if (chunk === null) {
    state[kState] &= ~kReading;
    onEofChunk(stream, state);

    return false;
  }

  let normalized: BufferType | string | undefined;
  const checkABV = streamWithHelpers._isArrayBufferView ?? isArrayBufferView;
  const toBuf = streamWithHelpers._uint8ArrayToBuffer ?? defaultUint8ArrayToBuffer;
  if (typeof chunk === 'string') {
    encoding ||= state.defaultEncoding;
    if (state.encoding !== encoding) {
      if (state.encoding) {
        // When unshifting, if state.encoding is set, we have to save
        // the string in the BufferList with the state encoding.
        normalized = Buffer.from(chunk, encoding).toString(state.encoding);
      } else {
        normalized = Buffer.from(chunk, encoding);
      }
    } else {
      normalized = chunk;
    }
  } else if (chunk instanceof Buffer) {
    normalized = chunk;
  } else if (checkABV(chunk)) {
    normalized = toBuf(chunk);
  } else if (chunk !== undefined) {
    errorOrDestroy(stream, new ERR_INVALID_ARG_TYPE(
      'chunk', ['string', 'Buffer', 'TypedArray', 'DataView'], chunk));
    return false;
  }

  if (!(normalized && normalized.length > 0)) {
    return canPushMore(state);
  }

  return readableAddChunkUnshiftValue(stream, state, normalized);
}

function readableAddChunkUnshiftObjectMode(
  stream: Readable,
  state: ReadableState,
  chunk: unknown,
): boolean {
  if (chunk === null) {
    state[kState] &= ~kReading;
    onEofChunk(stream, state);

    return false;
  }

  return readableAddChunkUnshiftValue(stream, state, chunk);
}

function readableAddChunkUnshiftValue(
  stream: Readable,
  state: ReadableState,
  chunk: unknown,
): boolean {
  if ((state[kState] & kEndEmitted) !== 0)
    errorOrDestroy(stream, new ERR_STREAM_UNSHIFT_AFTER_END_EVENT());
  else if ((state[kState] & (kDestroyed | kErrored)) !== 0)
    return false;
  else
    addChunk(stream, state, chunk, true);

  return canPushMore(state);
}

function readableAddChunkPushByteMode(
  stream: Readable,
  state: ReadableState,
  chunk: unknown,
  encoding?: string | null,
): boolean {
  if (chunk === null) {
    state[kState] &= ~kReading;
    onEofChunk(stream, state);
    return false;
  }

  let normalized: BufferType | string | undefined;
  const checkABV = streamWithHelpers._isArrayBufferView ?? isArrayBufferView;
  const toBuf = streamWithHelpers._uint8ArrayToBuffer ?? defaultUint8ArrayToBuffer;
  if (typeof chunk === 'string') {
    encoding ||= state.defaultEncoding;
    if (state.encoding !== encoding) {
      normalized = Buffer.from(chunk, encoding);
      encoding = '';
    } else {
      normalized = chunk;
    }
  } else if (chunk instanceof Buffer) {
    normalized = chunk;
    encoding = '';
  } else if (checkABV(chunk)) {
    normalized = toBuf(chunk);
    encoding = '';
  } else if (chunk !== undefined) {
    errorOrDestroy(stream, new ERR_INVALID_ARG_TYPE(
      'chunk', ['string', 'Buffer', 'TypedArray', 'DataView'], chunk));
    return false;
  }

  if (!normalized || normalized.length <= 0) {
    state[kState] &= ~kReading;
    maybeReadMore(stream, state);

    return canPushMore(state);
  }

  if ((state[kState] & kEnded) !== 0) {
    errorOrDestroy(stream, new ERR_STREAM_PUSH_AFTER_EOF());
    return false;
  }

  if ((state[kState] & (kDestroyed | kErrored)) !== 0) {
    return false;
  }

  state[kState] &= ~kReading;
  if ((state[kState] & kDecoder) !== 0 && !encoding) {
    normalized = state[kDecoderValue]!.write(normalized);
    if (normalized.length === 0) {
      maybeReadMore(stream, state);
      return canPushMore(state);
    }
  }

  addChunk(stream, state, normalized, false);
  return canPushMore(state);
}

function readableAddChunkPushObjectMode(
  stream: Readable,
  state: ReadableState,
  chunk: unknown,
  encoding?: string | null,
): boolean {
  if (chunk === null) {
    state[kState] &= ~kReading;
    onEofChunk(stream, state);
    return false;
  }

  if ((state[kState] & kEnded) !== 0) {
    errorOrDestroy(stream, new ERR_STREAM_PUSH_AFTER_EOF());
    return false;
  }

  if ((state[kState] & (kDestroyed | kErrored)) !== 0) {
    return false;
  }

  state[kState] &= ~kReading;

  if ((state[kState] & kDecoder) !== 0 && !encoding) {
    chunk = state[kDecoderValue]!.write(chunk as string | ArrayBufferView);
  }

  addChunk(stream, state, chunk, false);
  return canPushMore(state);
}

function canPushMore(state: ReadableState): boolean {
  // We can push more data if we are below the highWaterMark.
  // Also, if we have no data yet, we can stand some more bytes.
  // This is to work around cases where hwm=0, such as the repl.
  return (state[kState] & kEnded) === 0 &&
    (state.length < state.highWaterMark || state.length === 0);
}

function addChunk(stream: Readable, state: ReadableState, chunk: unknown, addToFront: boolean): void {
  if ((state[kState] & (kFlowing | kSync | kDataListening)) === (kFlowing | kDataListening) && state.length === 0) {
    // Use the guard to avoid creating `Set()` repeatedly
    // when we have multiple pipes.
    if ((state[kState] & kMultiAwaitDrain) !== 0) {
      (state.awaitDrainWriters as Set<PipeDestination>).clear();
    } else {
      state.awaitDrainWriters = null;
    }

    state[kState] |= kDataEmitted;
    stream.emit('data', chunk);
  } else {
    // Update the buffer info.
    state.length += (state[kState] & kObjectMode) !== 0 ? 1 : (chunk as BufferType | string).length;
    if (addToFront) {
      if (state.bufferIndex > 0) {
        state.buffer[--state.bufferIndex] = chunk;
      } else {
        state.buffer.unshift(chunk); // Slow path
      }
    } else {
      state.buffer.push(chunk);
    }

    if ((state[kState] & kNeedReadable) !== 0)
      emitReadable(stream);
  }
  maybeReadMore(stream, state);
}

Readable.prototype.isPaused = function(this: Readable): boolean {
  const state = this._readableState;
  return (state[kState] & kPaused) !== 0 || (state[kState] & (kHasFlowing | kFlowing)) === kHasFlowing;
};

// Backwards compatibility.
Readable.prototype.setEncoding = function(this: Readable, enc: string): Readable {
  const state = this._readableState;
  if (state.fastChunk != null)
    materializeFastChunk(state);

  const decoder = new StringDecoder(enc);
  state.decoder = decoder;
  // If setEncoding(null), decoder.encoding equals utf8.
  state.encoding = state.decoder.encoding;

  // Iterate over current buffer to convert already stored Buffers:
  let content = '';
  for (const data of state.buffer.slice(state.bufferIndex)) {
    content += decoder.write(data as string | ArrayBufferView);
  }
  if ((state[kState] & kEnded) !== 0)
    content += decoder.end();
  state.buffer.length = 0;
  state.bufferIndex = 0;

  if (content !== '')
    state.buffer.push(content);
  state.length = content.length;
  return this;
};

// Don't raise the hwm > 1GB.
const MAX_HWM = 0x40000000;
function computeNewHighWaterMark(n: number): number {
  if (n > MAX_HWM) {
    throw new ERR_OUT_OF_RANGE('size', '<= 1GiB', n);
  } else {
    // Get the next highest power of 2 to prevent increasing hwm excessively in
    // tiny amounts.
    n--;
    n |= n >>> 1;
    n |= n >>> 2;
    n |= n >>> 4;
    n |= n >>> 8;
    n |= n >>> 16;
    n++;
  }
  return n;
}

// This function is designed to be inlinable, so please take care when making
// changes to the function body.
function howMuchToRead(n: number, state: ReadableState): number {
  if (n <= 0 || (state.length === 0 && (state[kState] & kEnded) !== 0))
    return 0;
  if ((state[kState] & kObjectMode) !== 0)
    return 1;
  if (NumberIsNaN(n)) {
    // Fast path for buffers.
    if ((state[kState] & kDecoder) === 0 && state.length)
      return (state.buffer[state.bufferIndex] as BufferType | string).length;

    // Only flow one buffer at a time.
    if ((state[kState] & kFlowing) !== 0 && state.length)
      return (state.buffer[state.bufferIndex] as BufferType | string).length;

    return state.length;
  }
  if (n <= state.length)
    return n;
  return (state[kState] & kEnded) !== 0 ? state.length : 0;
}

// You can override either this method, or the async _read(n) below.
Readable.prototype.read = function(this: Readable, n?: number): unknown {
  // A nested read() during flowSync()'s 'data' event must see the
  // prefetched chunk. Null for every read that is not inside that loop.
  if (this._readableState.fastChunk != null)
    materializeFastChunk(this._readableState);

  debug('read', n);
  // Same as parseInt(undefined, 10), however V8 7.3 performance regressed
  // in this scenario, so we are doing it manually.
  let requested: number;
  if (n === undefined) {
    requested = NaN;
  } else if (!NumberIsInteger(n)) {
    requested = NumberParseInt(`${n}`, 10);
  } else {
    requested = n;
  }
  const state = this._readableState;
  const nOrig = requested;

  // If we're asking for more than the current hwm, then raise the hwm.
  if (requested > state.highWaterMark)
    state.highWaterMark = computeNewHighWaterMark(requested);

  if (requested !== 0)
    state[kState] &= ~(kEmittedReadable | kEofReadablePending);

  // If we're doing read(0) to trigger a readable event, but we
  // already have a bunch of data in the buffer, then just trigger
  // the 'readable' event and move on. `state.length` cannot change
  // within this block, so it is loaded once instead of three times.
  const stateLength = state.length;
  if (requested === 0 &&
      (state[kState] & kNeedReadable) !== 0 &&
      ((state.highWaterMark !== 0 ?
        stateLength >= state.highWaterMark :
        stateLength > 0) ||
       (state[kState] & kEnded) !== 0)) {
    debug('read: emitReadable');
    if (stateLength === 0 && (state[kState] & kEnded) !== 0)
      endReadable(this);
    else
      emitReadable(this);
    return null;
  }

  requested = howMuchToRead(requested, state);

  // If we've ended, and we're now clear, then finish it up.
  if (requested === 0 && (state[kState] & kEnded) !== 0) {
    if (state.length === 0)
      endReadable(this);
    return null;
  }

  // All the actual chunk generation logic needs to be
  // *below* the call to _read.  The reason is that in certain
  // synthetic stream cases, such as passthrough streams, _read
  // may be a completely synchronous operation which may change
  // the state of the read buffer, providing enough data when
  // before there was *not* enough.
  //
  // So, the steps are:
  // 1. Figure out what the state of things will be after we do
  // a read from the buffer.
  //
  // 2. If that resulting state will trigger a _read, then call _read.
  // Note that this may be asynchronous, or synchronous.  Yes, it is
  // deeply ugly to write APIs this way, but that still doesn't mean
  // that the Readable class should behave improperly, as streams are
  // designed to be sync/async agnostic.
  // Take note if the _read call is sync or async (ie, if the read call
  // has returned yet), so that we know whether or not it's safe to emit
  // 'readable' etc.
  //
  // 3. Actually pull the requested chunks out of the buffer and return.

  // if we need a readable event, then we need to do some reading.
  let doRead = (state[kState] & kNeedReadable) !== 0;
  debug('need readable', doRead);

  // If we currently have less than the highWaterMark, then also read some.
  if (state.length === 0 || state.length - requested < state.highWaterMark) {
    doRead = true;
    debug('length less than watermark', doRead);
  }

  // However, if we've ended, then there's no point, if we're already
  // reading, then it's unnecessary, if we're constructing we have to wait,
  // and if we're destroyed or errored, then it's not allowed,
  if ((state[kState] & (kReading | kEnded | kDestroyed | kErrored | kConstructed)) !== kConstructed) {
    doRead = false;
    debug('reading, ended or constructing', doRead);
  } else if (doRead) {
    debug('do read');
    state[kState] |= kReading | kSync;
    // If the length is currently zero, then we *need* a readable event.
    if (state.length === 0)
      state[kState] |= kNeedReadable;

    // Call internal read method
    try {
      this._read(state.highWaterMark);
    } catch (err) {
      errorOrDestroy(this, err);
    }
    state[kState] &= ~kSync;

    // If _read pushed data synchronously, then `reading` will be false,
    // and we need to re-evaluate how much data we can return to the user.
    if ((state[kState] & kReading) === 0)
      requested = howMuchToRead(nOrig, state);
  }

  let ret: unknown;
  if (requested > 0)
    ret = fromList(requested, state);
  else
    ret = null;

  if (ret === null) {
    state[kState] |= state.length <= state.highWaterMark ? kNeedReadable : 0;
    requested = 0;
  } else {
    state.length -= requested;
    if ((state[kState] & kMultiAwaitDrain) !== 0) {
      (state.awaitDrainWriters as Set<PipeDestination>).clear();
    } else {
      state.awaitDrainWriters = null;
    }
  }

  if (state.length === 0) {
    // If we have nothing in the buffer, then we want to know
    // as soon as we *do* get something into the buffer.
    if ((state[kState] & kEnded) === 0)
      state[kState] |= kNeedReadable;

    // If we tried to read() past the EOF, then emit end on the next tick.
    if (nOrig !== requested && (state[kState] & kEnded) !== 0)
      endReadable(this);
  }

  if (ret !== null && (state[kState] & (kErrorEmitted | kCloseEmitted)) === 0) {
    state[kState] |= kDataEmitted;
    this.emit('data', ret);
  }

  return ret;
};

function onEofChunk(stream: Readable, state: ReadableState): void {
  debug('onEofChunk');
  if ((state[kState] & kEnded) !== 0) return;
  const decoder = (state[kState] & kDecoder) !== 0 ? state[kDecoderValue] : null;
  if (decoder) {
    const chunk = decoder.end();
    if (chunk?.length) {
      state.buffer.push(chunk);
      state.length += (state[kState] & kObjectMode) !== 0 ? 1 : chunk.length;
    }
  }
  state[kState] |= kEnded;

  if ((state[kState] & kSync) !== 0) {
    // If we are sync, wait until next tick to emit the data.
    // Otherwise we risk emitting data in the flow()
    // the readable code triggers during a read() call.
    if ((state[kState] & (kFlowing | kNeedReadable)) !== 0 ||
        stream.listenerCount('readable') > 0) {
      emitReadable(stream);
    } else {
      // Nobody is observing the stream: do not schedule the 'readable'
      // emission at all. A 'readable' listener attached later redeems it
      // (see Readable.prototype.on), and read() and resume() reach the
      // end of the stream on their own.
      state[kState] |= kEofReadablePending;
    }
  } else {
    // Emit 'readable' now to make sure it gets picked up.
    state[kState] &= ~kNeedReadable;
    state[kState] |= kEmittedReadable;
    // We have to emit readable now that we are EOF. Modules
    // in the ecosystem (e.g. dicer) rely on this event being sync.
    emitReadable_(stream);
  }
}

// Don't emit readable right away in sync mode, because this can trigger
// another read() call => stack overflow.  This way, it might trigger
// a nextTick recursion warning, but that's not so bad.
function emitReadable(stream: Readable): void {
  const state = stream._readableState;
  debug('emitReadable');
  state[kState] &= ~kNeedReadable;
  if ((state[kState] & kEmittedReadable) === 0) {
    debug('emitReadable', (state[kState] & kFlowing) !== 0);
    state[kState] |= kEmittedReadable;
    process.nextTick(emitReadable_, stream);
  }
}

function emitReadable_(stream: Readable): void {
  const state = stream._readableState;
  debug('emitReadable_');
  if ((state[kState] & (kDestroyed | kErrored)) === 0 && (state.length || (state[kState] & kEnded) !== 0)) {
    stream.emit('readable');
    state[kState] &= ~kEmittedReadable;
  }

  // The stream needs another readable event if:
  // 1. It is not flowing, as the flow mechanism will take
  //    care of it.
  // 2. It is not ended.
  // 3. It is below the highWaterMark, so we can schedule
  //    another readable later.
  state[kState] |=
    (state[kState] & (kFlowing | kEnded)) === 0 &&
    state.length <= state.highWaterMark ? kNeedReadable : 0;
  flow(stream);
}

// At this point, the user has presumably seen the 'readable' event,
// and called read() to consume some data.  that may have triggered
// in turn another _read(n) call, in which case reading = true if
// it's in progress.
// However, if we're not ended, or reading, and the length < hwm,
// then go ahead and try to read some more preemptively.
function maybeReadMore(stream: Readable, state: ReadableState): void {
  if ((state[kState] & (kReadingMore | kReading | kConstructed)) === kConstructed) {
    state[kState] |= kReadingMore;
    process.nextTick(maybeReadMore_, stream, state);
  }
}

function maybeReadMore_(stream: Readable, state: ReadableState): void {
  // Attempt to read more data if we should.
  while ((state[kState] & (kReading | kEnded)) === 0 &&
         (state.length < state.highWaterMark ||
          ((state[kState] & kFlowing) !== 0 && state.length === 0))) {
    const len = state.length;
    debug('maybeReadMore read 0');
    stream.read(0);
    if (len === state.length)
      // Didn't get any data, stop spinning.
      break;
  }
  state[kState] &= ~kReadingMore;
}

// Abstract method.  to be overridden in specific implementation classes.
// call cb(er, data) where data is <= n in length.
// for virtual (non-string, non-buffer) streams, "length" is somewhat
// arbitrary, and perhaps not very meaningful.
Readable.prototype._read = function(this: Readable, _n: number): void {
  throw new ERR_METHOD_NOT_IMPLEMENTED('_read()');
};

Readable.prototype.pipe = function<T extends PipeDestination>(
  this: Readable,
  dest: T,
  pipeOpts?: PipeOptions,
): T {
  const src = this;
  const state = this._readableState;

  if (state.pipes.length === 1) {
    if ((state[kState] & kMultiAwaitDrain) === 0) {
      state[kState] |= kMultiAwaitDrain;
      state.awaitDrainWriters = new SafeSet<PipeDestination>(
        state.awaitDrainWriters ? [state.awaitDrainWriters as PipeDestination] : [],
      );
    }
  }

  state.pipes.push(dest);
  // Only a single pipe destination can skip emit('data') and call write()
  // directly. A second destination, or an extra 'data' listener, must go
  // through emit so every listener still runs.
  if (state.pipes.length === 1) {
    state.pipeOnData = ondata;
    state.pipePause = pause;
  } else {
    state.pipeOnData = null;
    state.pipePause = null;
  }
  debug('pipe count=%d opts=%j', state.pipes.length, pipeOpts);

  const doEnd = (!pipeOpts || pipeOpts.end !== false) &&
              (dest as object) !== (process.stdout as object) &&
              (dest as object) !== (process.stderr as object);

  const endFn = doEnd ? onend : unpipe;
  if ((state[kState] & kEndEmitted) !== 0)
    process.nextTick(endFn);
  else
    src.once('end', endFn);

  dest.on('unpipe', onunpipe);
  function onunpipe(readable: unknown, unpipeInfo?: { hasUnpiped?: boolean }): void {
    debug('onunpipe');
    if (readable === src) {
      if (unpipeInfo && unpipeInfo.hasUnpiped === false) {
        unpipeInfo.hasUnpiped = true;
        cleanup();
      }
    }
  }

  function onend(): void {
    debug('onend');
    dest.end();
  }

  let ondrain: (() => void) | undefined;

  let cleanedUp = false;
  function cleanup(): void {
    debug('cleanup');
    // Cleanup event handlers once the pipe is broken.
    dest.removeListener('close', onclose);
    dest.removeListener('finish', onfinish);
    if (ondrain) {
      dest.removeListener('drain', ondrain);
    }
    dest.removeListener('error', onerror);
    dest.removeListener('unpipe', onunpipe);
    src.removeListener('end', onend);
    src.removeListener('end', unpipe);
    src.removeListener('data', ondata);

    cleanedUp = true;

    // If the reader is waiting for a drain event from this
    // specific writer, then it would cause it to never start
    // flowing again.
    if (ondrain && state.awaitDrainWriters)
      ondrain();
  }

  function pause(): void {
    // If the user unpiped during `dest.write()`, it is possible
    // to get stuck in a permanently paused state if that write
    // also returned false.
    // => Check whether `dest` is still a piping destination.
    if (!cleanedUp) {
      if (state.pipes.length === 1 && state.pipes[0] === dest) {
        debug('false write response, pause', 0);
        state.awaitDrainWriters = dest;
        state[kState] &= ~kMultiAwaitDrain;
      } else if (state.pipes.length > 1 && state.pipes.includes(dest)) {
        const writers = state.awaitDrainWriters as Set<PipeDestination>;
        debug('false write response, pause', writers.size);
        writers.add(dest);
      }
      src.pause();
    }
    if (!ondrain) {
      // When the dest drains, it reduces the awaitDrain counter
      // on the source.  This would be more elegant with a .once()
      // handler in flow(), but adding and removing repeatedly is
      // too slow.
      ondrain = pipeOnDrain(src, dest);
      dest.on('drain', ondrain);
    }
  }

  src.on('data', ondata);
  function ondata(chunk: unknown): void {
    debug('ondata');
    try {
      const ret = dest.write(chunk);
      debug('dest.write', ret);

      if (ret === false) {
        pause();
      }
    } catch (error) {
      dest.destroy(error);
    }
  }

  // If the dest has an error, then stop piping into it.
  // However, don't suppress the throwing behavior for this.
  function onerror(er: unknown): void {
    debug('onerror', er);
    unpipe();
    dest.removeListener('error', onerror);
    if (dest.listenerCount('error') === 0) {
      const s = dest._writableState || dest._readableState;
      if (s && !s.errorEmitted) {
        // User incorrectly emitted 'error' directly on the stream.
        errorOrDestroy(dest, er);
      } else {
        dest.emit('error', er);
      }
    }
  }

  // Make sure our error handler is attached before userland ones.
  prependListener(dest, 'error', onerror);

  // Both close and finish should trigger unpipe, but only once.
  function onclose(): void {
    dest.removeListener('finish', onfinish);
    unpipe();
  }
  dest.once('close', onclose);
  function onfinish(): void {
    debug('onfinish');
    dest.removeListener('close', onclose);
    unpipe();
  }
  dest.once('finish', onfinish);

  function unpipe(): void {
    debug('unpipe');
    src.unpipe(dest);
  }

  // Tell the dest that it's being piped to.
  dest.emit('pipe', src);

  // Start the flow if it hasn't been started already.
  if (dest.writableNeedDrain === true) {
    pause();
  } else if ((state[kState] & kFlowing) === 0) {
    debug('pipe resume');
    src.resume();
  }

  return dest;
};

function pipeOnDrain(src: Readable, dest: PipeDestination): () => void {
  return function pipeOnDrainFunctionResult(): void {
    const state = src._readableState;

    // `ondrain` will call directly,
    // `this` maybe not a reference to dest,
    // so we use the real dest here.
    if (state.awaitDrainWriters === dest) {
      debug('pipeOnDrain', 1);
      state.awaitDrainWriters = null;
    } else if ((state[kState] & kMultiAwaitDrain) !== 0) {
      const writers = state.awaitDrainWriters as Set<PipeDestination>;
      debug('pipeOnDrain', writers.size);
      writers.delete(dest);
    }

    if ((!state.awaitDrainWriters || (state.awaitDrainWriters instanceof SafeSet && state.awaitDrainWriters.size === 0)) &&
      (state[kState] & kDataListening) !== 0) {
      src.resume();
    }
  };
}

Readable.prototype.unpipe = function(this: Readable, dest?: PipeDestination): Readable {
  const state = this._readableState;
  const unpipeInfo = { hasUnpiped: false };

  // If we're not piping anywhere, then do nothing.
  if (state.pipes.length === 0)
    return this;

  if (!dest) {
    // remove all.
    const dests = state.pipes;
    state.pipes = [];
    state.pipeOnData = null;
    state.pipePause = null;
    this.pause();

    for (let i = 0; i < dests.length; i++)
      dests[i].emit('unpipe', this, { hasUnpiped: false });
    return this;
  }

  // Try to find the right one.
  const index = ArrayPrototypeIndexOf(state.pipes, dest);
  if (index === -1)
    return this;

  state.pipes.splice(index, 1);
  state.pipeOnData = null;
  state.pipePause = null;
  if (state.pipes.length === 0)
    this.pause();

  dest.emit('unpipe', this, unpipeInfo);

  return this;
};

// Set up data events if they are asked for
// Ensure readable listeners eventually get something.
Readable.prototype.on = function(this: Readable, ev: string | symbol, fn: Listener): Readable {
  const res = Stream.prototype.on.call(this, ev, fn) as Readable;
  const state = this._readableState;

  if (ev === 'data') {
    state[kState] |= kDataListening;

    // Update readableListening so that resume() may be a no-op
    // a few lines down. This is needed to support once('readable').
    state[kState] |= this.listenerCount('readable') > 0 ? kReadableListening : 0;

    // Try start flowing on next tick if stream isn't explicitly paused.
    if ((state[kState] & (kHasFlowing | kFlowing)) !== kHasFlowing) {
      this.resume();
    }
  } else if (ev === 'readable') {
    if ((state[kState] & (kEndEmitted | kReadableListening)) === 0) {
      state[kState] |= kReadableListening | kNeedReadable | kHasFlowing;
      state[kState] &= ~(kFlowing | kEmittedReadable);
      debug('on readable');
      if (state.length) {
        emitReadable(this);
      } else {
        if ((state[kState] & kEofReadablePending) !== 0) {
          // The end-of-stream 'readable' emission was skipped because
          // nobody was listening when the stream ended (see onEofChunk):
          // emit it now.
          state[kState] &= ~kEofReadablePending;
          emitReadable(this);
        }
        if ((state[kState] & kReading) === 0) {
          process.nextTick(nReadingNextTick, this);
        }
      }
    }
  }

  return res;
};
Readable.prototype.addListener = Readable.prototype.on;

Readable.prototype.removeListener = function(this: Readable, ev: string | symbol, fn: Listener): Readable {
  const state = this._readableState;

  const res = Stream.prototype.removeListener.call(this, ev, fn) as Readable;

  if (ev === 'readable') {
    // We need to check if there is someone still listening to
    // readable and reset the state. However this needs to happen
    // after readable has been emitted but before I/O (nextTick) to
    // support once('readable', fn) cycles. This means that calling
    // resume within the same tick will have no
    // effect.
    process.nextTick(updateReadableListening, this);
  } else if (ev === 'data' && this.listenerCount('data') === 0) {
    state[kState] &= ~kDataListening;
  }

  return res;
};
Readable.prototype.off = Readable.prototype.removeListener;

Readable.prototype.removeAllListeners = function(this: Readable, ev?: string | symbol): Readable {
  const res = ReflectApply(Stream.prototype.removeAllListeners, this, arguments) as Readable;

  if (ev === 'readable' || ev === undefined) {
    // We need to check if there is someone still listening to
    // readable and reset the state. However this needs to happen
    // after readable has been emitted but before I/O (nextTick) to
    // support once('readable', fn) cycles. This means that calling
    // resume within the same tick will have no
    // effect.
    process.nextTick(updateReadableListening, this);
  }

  return res;
};

function updateReadableListening(self: Readable): void {
  const state = self._readableState;

  if (self.listenerCount('readable') > 0) {
    state[kState] |= kReadableListening;
  } else {
    state[kState] &= ~kReadableListening;
  }

  if ((state[kState] & (kHasPaused | kPaused | kResumeScheduled)) === (kHasPaused | kResumeScheduled)) {
    // Flowing needs to be set to true now, otherwise
    // the upcoming resume will not flow.
    state[kState] |= kHasFlowing | kFlowing;

    // Crude way to check if we should resume.
  } else if ((state[kState] & kDataListening) !== 0) {
    self.resume();
  } else if ((state[kState] & kReadableListening) === 0) {
    state[kState] &= ~(kHasFlowing | kFlowing);
  }
}

function nReadingNextTick(self: Readable): void {
  debug('readable nexttick read 0');
  self.read(0);
}

// pause() and resume() are remnants of the legacy readable stream API
// If the user uses them, then switch into old mode.
Readable.prototype.resume = function(this: Readable): Readable {
  const state = this._readableState;
  if ((state[kState] & kDestroyed) !== 0) {
    return this;
  }
  if ((state[kState] & kFlowing) === 0) {
    debug('resume');
    // We flow only if there is no one listening
    // for readable, but we still have to call
    // resume().
    state[kState] |= kHasFlowing;
    if ((state[kState] & kReadableListening) === 0) {
      state[kState] |= kFlowing;
    } else {
      state[kState] &= ~kFlowing;
    }
    resume(this, state);
  }
  state[kState] |= kHasPaused;
  state[kState] &= ~kPaused;
  return this;
};

function resume(stream: Readable, state: ReadableState): void {
  if ((state[kState] & kResumeScheduled) === 0) {
    state[kState] |= kResumeScheduled;
    process.nextTick(resume_, stream, state);
  }
}

function resume_(stream: Readable, state: ReadableState): void {
  debug('resume', (state[kState] & kReading) !== 0);
  if ((state[kState] & kReading) === 0) {
    stream.read(0);
  }

  state[kState] &= ~kResumeScheduled;
  stream.emit('resume');
  flow(stream);
  if ((state[kState] & (kFlowing | kReading)) === kFlowing)
    stream.read(0);
}

Readable.prototype.pause = function(this: Readable): Readable {
  const state = this._readableState;
  if ((state[kState] & kDestroyed) !== 0) {
    return this;
  }
  debug('call pause');
  if ((state[kState] & (kHasFlowing | kFlowing)) !== kHasFlowing) {
    debug('pause');
    state[kState] |= kHasFlowing;
    state[kState] &= ~kFlowing;
    this.emit('pause');
  }
  state[kState] |= kHasPaused | kPaused;
  return this;
};

function flow(stream: Readable): void {
  const state = stream._readableState;
  debug('flow');
  // Byte-mode pipe sits in read() to pull one already-buffered chunk and
  // refill. That read is most of the per-chunk cost. flowSync() keeps the
  // same prefetch order without the buffer array or the general read path.
  if (flowSync(stream, state))
    return;
  while ((state[kState] & kFlowing) !== 0 && stream.read() !== null);
}

const kFastFlowNeed = kConstructed | kFlowing | kDataListening;
const kFastFlowBlock = kObjectMode | kDecoder | kEnded | kDestroyed |
  kErrored | kPaused | kReading | kSync;

let writeKnownBuffer: WritableModule['writeKnownBuffer'] | undefined;

// Pipe's only listener is ondata(), which calls dest.write(). Skip emit
// and the general write() checks for a single Buffer in that steady state.
function deliverFlowChunk(stream: Readable, state: ReadableState, chunk: BufferType): void {
  const pipeOnData = state.pipeOnData;
  const events = stream._events;
  if (pipeOnData !== null && events !== undefined && events.data === pipeOnData) {
    writeKnownBuffer ??= (require('node:internal/streams/writable') as WritableModule).writeKnownBuffer;
    const dest = state.pipes[0];
    let ret: boolean | undefined;
    try {
      ret = writeKnownBuffer(dest, chunk);
    } catch (error) {
      dest.destroy(error);
      return;
    }
    if (ret === undefined)
      stream.emit('data', chunk);
    else if (ret === false && state.pipePause !== null)
      state.pipePause();
    return;
  }
  stream.emit('data', chunk);
}

// Returns true when this call owned the flowing loop, including any
// fallback to read() after the fast path stops.
function flowSync(stream: Readable, state: ReadableState): boolean {
  const bits = state[kState];
  if ((bits & kFastFlowNeed) !== kFastFlowNeed ||
      (bits & kFastFlowBlock) !== 0 ||
      !(state.highWaterMark > 0) ||
      state.fastChunk != null) {
    return false;
  }

  if (state.length !== 0) {
    const buf = state.buffer;
    const idx = state.bufferIndex;
    const chunk = buf[idx];
    // Only the one-chunk prefetch left by read(0) / the previous read.
    if (buf.length !== idx + 1 || !(chunk instanceof Buffer) || chunk.length !== state.length)
      return false;
    buf.length = 0;
    state.bufferIndex = 0;
    state.fastChunk = chunk;
  }

  while ((state[kState] & kFlowing) !== 0) {
    const current = state.fastChunk;
    if (current == null)
      break;
    if ((state[kState] & kFastFlowBlock) !== 0)
      break;

    // _read() of the next chunk runs before 'data', matching read().
    state.fastChunk = null;
    state.length = 0;
    state[kState] |= kReading | kSync | kFastPush;
    try {
      stream._read(state.highWaterMark);
    } catch (err) {
      state[kState] &= ~(kSync | kFastPush);
      errorOrDestroy(stream, err);
      break;
    }
    state[kState] &= ~(kSync | kFastPush);

    if ((state[kState] & (kErrorEmitted | kCloseEmitted)) === 0) {
      state[kState] |= kDataEmitted;
      deliverFlowChunk(stream, state, current);
    }

    // Nested read() moved fastChunk into the buffer and may have refilled.
    if (state.fastChunk == null && state.length !== 0)
      break;
  }

  if (state.fastChunk != null)
    materializeFastChunk(state);

  while ((state[kState] & kFlowing) !== 0 && stream.read() !== null);
  return true;
}

// Put fastChunk at the head of the buffer. state.length already counts it.
function materializeFastChunk(state: ReadableState): void {
  const chunk = state.fastChunk;
  if (chunk == null)
    return;
  state.fastChunk = null;
  if (state.bufferIndex > 0) {
    state.buffer[--state.bufferIndex] = chunk;
  } else {
    state.buffer.unshift(chunk);
  }
}

// Wrap an old-style stream as the async data source.
// This is *not* part of the readable stream interface.
// It is an ugly unfortunate mess of history.
Readable.prototype.wrap = function(this: Readable, stream: NodeStream): Readable {
  let paused = false;

  // TODO (ronag): Should this.destroy(err) emit
  // 'error' on the wrapped stream? Would require
  // a static factory method, e.g. Readable.wrap(stream).

  stream.on('data', (chunk: unknown) => {
    if (!this.push(chunk) && stream.pause) {
      paused = true;
      stream.pause();
    }
  });

  stream.on('end', () => {
    this.push(null);
  });

  stream.on('error', (err: unknown) => {
    errorOrDestroy(this, err);
  });

  stream.on('close', () => {
    this.destroy();
  });

  stream.on('destroy', () => {
    this.destroy();
  });

  this._read = () => {
    if (paused && stream.resume) {
      paused = false;
      stream.resume();
    }
  };

  // Proxy all the other methods. Important when wrapping filters and duplexes.
  const streamKeys = ObjectKeys(stream);
  for (let j = 0; j < streamKeys.length; j++) {
    const i = streamKeys[j];
    const prop = ReflectGet(stream, i);
    if (ReflectGet(this, i) === undefined && typeof prop === 'function') {
      ReflectSet(this, i, FunctionPrototypeBind(prop, stream));
    }
  }

  return this;
};

Readable.prototype[SymbolAsyncIterator] = function(this: Readable): ReadableAsyncIterator {
  return streamToAsyncIterator(this);
};

Readable.prototype.iterator = function(this: Readable, options?: ReadableIteratorOptions): ReadableAsyncIterator {
  if (options !== undefined) {
    validateObject(options, 'options');
  }
  return streamToAsyncIterator(this, options);
};

function streamToAsyncIterator(stream: NodeStream, options?: ReadableIteratorOptions): ReadableAsyncIterator {
  let readableStream: NodeStream = stream;
  if (typeof readableStream.read !== 'function') {
    readableStream = Readable.wrap(readableStream, { objectMode: true });
  }

  const iter = createAsyncIterator(readableStream, options);
  iter.stream = readableStream;
  return iter;
}

interface QueuedIteratorRequest {
  __proto__?: null;
  type: 'next' | 'return' | 'throw';
  value: unknown;
  resolve: (result: IteratorResult<unknown, unknown>) => void;
  reject: (err: unknown) => void;
}

function getThenProperty(value: unknown): ((onFulfilled: (v: unknown) => unknown, onRejected: (e: unknown) => unknown) => unknown) | undefined {
  if (value != null && (typeof value === 'object' || typeof value === 'function') && 'then' in value) {
    const then = value.then;
    if (typeof then === 'function') {
      return then as (onFulfilled: (v: unknown) => unknown, onRejected: (e: unknown) => unknown) => unknown;
    }
  }
  return undefined;
}

// Async iterator over a Readable. Requests received while another is
// outstanding are queued and processed in order.
function createAsyncIterator(stream: NodeStream, options?: ReadableIteratorOptions): ReadableAsyncIterator {
  let callback: () => void = nop;
  let error: unknown;   // undefined: active, null: ended cleanly, else: Error
  let started = false;
  let completed = false;
  let inFlight = false; // An asynchronous request is outstanding
  let queue: FixedQueue<QueuedIteratorRequest> | null = null; // Requests received while inFlight
  let draining = false;
  let cleanup: (() => void) | undefined;

  // Used both as the 'readable' listener (where `this === stream`) and
  // as a promise executor storing the resolver that wakes up a pending
  // pump().
  function wakeup(this: unknown, resolve?: () => void): void {
    if (this === stream) {
      callback();
      callback = nop;
    } else if (resolve) {
      callback = resolve;
    }
  }

  function start(): void {
    started = true;

    stream.on('readable', wakeup);

    cleanup = eos(stream, { writable: false }, (err) => {
      error = err ? aggregateTwoErrors(error, err) : null;
      callback();
      callback = nop;
    });
  }

  // Complete the iterator and either destroy the stream or detach
  // from it.
  function finalize(): void {
    completed = true;

    if (
      (error || options?.destroyOnReturn !== false) &&
      (error === undefined || stream._readableState?.autoDestroy)
    ) {
      destroyImpl.destroyer(stream, null);
    } else {
      stream.off('readable', wakeup);
      cleanup?.();
    }
  }

  function settleError(err: unknown, reject: (e: unknown) => void): void {
    error = aggregateTwoErrors(error, err);
    finalize();
    reject(error);
  }

  function drain(): void {
    // Requests settled synchronously call back into drain(); the guard
    // keeps a single loop going instead of recursing once per request.
    if (draining) {
      return;
    }
    draining = true;
    try {
      while (!inFlight && queue !== null && !queue.isEmpty()) {
        const req = queue.shift()!;
        if (req.type === 'next') {
          processNext(req.resolve, req.reject);
        } else if (req.type === 'return') {
          processReturn(req.value, req.resolve);
        } else {
          processThrow(req.value, req.reject);
        }
      }
    } finally {
      draining = false;
    }
  }

  // Thenable chunks are unwrapped before delivery; a rejection tears
  // down the iterator and the stream.
  function onChunkFulfilled(value: unknown): IteratorResult<unknown, unknown> {
    inFlight = false;
    if (queue !== null) drain();
    return { done: false, value };
  }

  function onChunkRejected(err: unknown): never {
    inFlight = false;
    error = aggregateTwoErrors(error, err);
    finalize();
    if (queue !== null) drain();
    throw error;
  }

  // Runs with inFlight === true; settles the request and hands over to
  // any requests that queued up behind it.
  function pump(
    resolve: (result: IteratorResult<unknown, unknown>) => void,
    reject: (err: unknown) => void,
  ): void {
    const chunk = stream.destroyed ? null : stream.read!();
    if (chunk !== null) {
      // Read `then` only once so that a getter cannot observe (or throw
      // on) a second access. `undefined` is a valid chunk value, so it must
      // not be dereferenced here.
      const then = getThenProperty(chunk);
      if (then !== undefined) {
        FunctionPrototypeCall(then, chunk, (value: unknown) => {
          inFlight = false;
          resolve({ done: false, value });
          if (queue !== null) drain();
        }, (err: unknown) => {
          inFlight = false;
          settleError(err, reject);
          if (queue !== null) drain();
        });
        return;
      }
      inFlight = false;
      resolve({ done: false, value: chunk });
      if (queue !== null) drain();
    } else if (error) {
      inFlight = false;
      settleError(error, reject);
      if (queue !== null) drain();
    } else if (error === null) {
      inFlight = false;
      finalize();
      resolve({ done: true, value: undefined });
      if (queue !== null) drain();
    } else {
      // No data buffered yet; wait for 'readable' or end-of-stream and
      // retry.
      PromisePrototypeThen(new Promise<void>(wakeup), () => pump(resolve, reject));
    }
  }

  function processNext(
    resolve: (result: IteratorResult<unknown, unknown>) => void,
    reject: (err: unknown) => void,
  ): void {
    if (completed) {
      resolve({ done: true, value: undefined });
      return;
    }
    if (!started) start();
    inFlight = true;
    pump(resolve, reject);
  }

  function processReturn(
    value: unknown,
    resolve: (result: IteratorResult<unknown, unknown>) => void,
  ): void {
    if (!completed) {
      if (started) {
        finalize();
      } else {
        // Never started: complete without touching the stream.
        completed = true;
      }
    }
    resolve({ done: true, value });
  }

  function processThrow(err: unknown, reject: (err: unknown) => void): void {
    if (completed || !started) {
      completed = true;
      reject(err);
      return;
    }
    settleError(err, reject);
  }

  const iter = {
    next(): Promise<IteratorResult<unknown, unknown>> {
      if (!inFlight && !completed) {
        if (!started) start();
        // Fast path: a chunk is already buffered.
        const chunk = stream.destroyed ? null : stream.read!();
        if (chunk !== null) {
          // Read `then` only once so that a getter cannot observe (or
          // throw on) a second access. `undefined` is a valid chunk value,
          // so it must not be dereferenced here.
          const then = getThenProperty(chunk);
          if (then !== undefined) {
            inFlight = true;
            return FunctionPrototypeCall(
              then, chunk, onChunkFulfilled, onChunkRejected,
            ) as Promise<IteratorResult<unknown, unknown>>;
          }
          return PromiseResolve({ done: false, value: chunk });
        }
        if (error) {
          finalize();
          return PromiseReject(error);
        }
        if (error === null) {
          finalize();
          return PromiseResolve({ done: true, value: undefined });
        }
        // No data buffered yet; wait for 'readable' or end-of-stream.
        inFlight = true;
        return new Promise<IteratorResult<unknown, unknown>>((resolve, reject) => {
          PromisePrototypeThen(new Promise<void>(wakeup), () => pump(resolve, reject));
        });
      }
      return new Promise<IteratorResult<unknown, unknown>>((resolve, reject) => {
        if (inFlight) {
          queue ??= new FixedQueue();
          queue.push({ __proto__: null, type: 'next', value: undefined, resolve, reject });
        } else {
          resolve({ done: true, value: undefined });
        }
      });
    },
    return(value?: unknown): Promise<IteratorResult<unknown, unknown>> {
      return new Promise<IteratorResult<unknown, unknown>>((resolve, reject) => {
        if (inFlight) {
          queue ??= new FixedQueue();
          queue.push({ __proto__: null, type: 'return', value, resolve, reject });
        } else {
          processReturn(value, resolve);
        }
      });
    },
    throw(err?: unknown): Promise<IteratorResult<unknown, unknown>> {
      return new Promise<IteratorResult<unknown, unknown>>((resolve, reject) => {
        if (inFlight) {
          queue ??= new FixedQueue();
          queue.push({ __proto__: null, type: 'throw', value: err, resolve, reject });
        } else {
          processThrow(err, reject);
        }
      });
    },
  };
  ObjectSetPrototypeOf(iter, AsyncIteratorPrototype);
  return iter as ReadableAsyncIterator;
}

let composeImpl: ComposeModule['default'] | undefined;

Readable.prototype.compose = function compose(
  this: Readable,
  stream: unknown,
  options?: ReadableComposeOptions,
): Duplex {
  if (options != null) {
    validateObject(options, 'options');
  }
  if (options?.signal != null) {
    validateAbortSignal(options.signal, 'options.signal');
  }

  composeImpl ??= (require('node:internal/streams/compose') as ComposeModule).default;
  const composedStream = composeImpl(this, stream);

  if (options?.signal) {
    // Not validating as we already validated before
    addAbortSignalNoValidate(
      options.signal,
      composedStream,
    );
  }

  return composedStream;
};

// Making it explicit these properties are not enumerable
// because otherwise some prototype manipulation in
// userland will fail.
ObjectDefineProperties(Readable.prototype, {
  readable: {
    __proto__: null,
    get(this: Readable): boolean {
      const r = this._readableState;
      // r.readable === false means that this is part of a Duplex stream
      // where the readable side was disabled upon construction.
      // Compat. The user might manually disable readable side through
      // deprecated setter.
      return !!r && r.readable !== false && !r.destroyed && !r.errorEmitted &&
        !r.endEmitted;
    },
    set(this: Readable, val: unknown): void {
      // Backwards compat.
      if (this._readableState) {
        this._readableState.readable = !!val;
      }
    },
  },

  readableDidRead: {
    __proto__: null,
    enumerable: false,
    get(this: Readable): boolean {
      return this._readableState.dataEmitted;
    },
  },

  readableAborted: {
    __proto__: null,
    enumerable: false,
    get(this: Readable): boolean {
      return !!(
        this._readableState.readable !== false &&
        (this._readableState.destroyed || this._readableState.errored) &&
        !this._readableState.endEmitted
      );
    },
  },

  readableHighWaterMark: {
    __proto__: null,
    enumerable: false,
    get(this: Readable): number {
      return this._readableState.highWaterMark;
    },
  },

  readableBuffer: {
    __proto__: null,
    enumerable: false,
    get(this: Readable): unknown[] | undefined {
      const state = this._readableState;
      if (state == null)
        return undefined;
      if (state.fastChunk == null)
        return state.buffer;
      if (state.bufferIndex === state.buffer.length)
        return [state.fastChunk];
      const out = state.buffer.slice(state.bufferIndex);
      out.push(state.fastChunk);
      return out;
    },
  },

  readableFlowing: {
    __proto__: null,
    enumerable: false,
    get(this: Readable): boolean | null {
      return this._readableState.flowing;
    },
    set(this: Readable, state: boolean | null): void {
      if (this._readableState) {
        this._readableState.flowing = state;
      }
    },
  },

  readableLength: {
    __proto__: null,
    enumerable: false,
    get(this: Readable): number {
      return this._readableState.length;
    },
  },

  readableObjectMode: {
    __proto__: null,
    enumerable: false,
    get(this: Readable): boolean {
      return this._readableState ? this._readableState.objectMode : false;
    },
  },

  readableEncoding: {
    __proto__: null,
    enumerable: false,
    get(this: Readable): string | null {
      return this._readableState ? this._readableState.encoding : null;
    },
  },

  errored: {
    __proto__: null,
    enumerable: false,
    get(this: Readable): unknown {
      return this._readableState ? this._readableState.errored : null;
    },
  },

  closed: {
    __proto__: null,
    get(this: Readable): boolean {
      return this._readableState ? this._readableState.closed : false;
    },
  },

  destroyed: {
    __proto__: null,
    enumerable: false,
    get(this: Readable): boolean {
      return this._readableState ? this._readableState.destroyed : false;
    },
    set(this: Readable, value: boolean): void {
      // We ignore the value if the stream
      // has not been initialized yet.
      if (!this._readableState) {
        return;
      }

      // Backward compatibility, the user is explicitly
      // managing destroyed.
      this._readableState.destroyed = value;
    },
  },

  readableEnded: {
    __proto__: null,
    enumerable: false,
    get(this: Readable): boolean {
      return this._readableState ? this._readableState.endEmitted : false;
    },
  },
});

ObjectDefineProperties(ReadableState.prototype, {
  // Legacy getter for `pipesCount`.
  pipesCount: {
    __proto__: null,
    get(this: ReadableState): number {
      return this.pipes.length;
    },
  },

  // Legacy property for `paused`.
  paused: {
    __proto__: null,
    get(this: ReadableState): boolean {
      return (this[kState] & kPaused) !== 0;
    },
    set(this: ReadableState, value: unknown): void {
      this[kState] |= kHasPaused;
      if (value) {
        this[kState] |= kPaused;
      } else {
        this[kState] &= ~kPaused;
      }
    },
  },
});

// Exposed for testing purposes only.
Readable._fromList = fromList;

// Pluck off n bytes from an array of buffers.
// Length is the combined lengths of all the buffers in the list.
// This function is designed to be inlinable, so please take care when making
// changes to the function body.
function fromList(n: number, state: ReadableState): unknown {
  // `state.length` cannot change while this function runs (only the
  // caller updates it, after this returns) and the chunk lengths feeding
  // the copy loops cannot change across the copy calls, so every
  // repeated property load below is hoisted into a local.
  const stateLength = state.length;

  // nothing buffered.
  if (stateLength === 0)
    return null;

  let idx = state.bufferIndex;
  let ret: unknown;

  const buf = state.buffer;
  const len = buf.length;

  if ((state[kState] & kObjectMode) !== 0) {
    ret = buf[idx];
    buf[idx++] = null;
  } else if (!n || n >= stateLength) {
    // Read it all, truncate the list.
    if ((state[kState] & kDecoder) !== 0) {
      let str = '';
      while (idx < len) {
        str += buf[idx] as string;
        buf[idx++] = null;
      }
      ret = str;
    } else if (len - idx === 0) {
      ret = new FastBuffer();
    } else if (len - idx === 1) {
      ret = buf[idx];
      buf[idx++] = null;
    } else {
      const out = Buffer.allocUnsafe(stateLength);

      let i = 0;
      while (idx < len) {
        const data = buf[idx] as BufferType;
        TypedArrayPrototypeSet(out, data, i);
        i += data.length;
        buf[idx++] = null;
      }
      ret = out;
    }
  } else {
    const first = buf[idx] as BufferType | string;
    const firstLength = first.length;
    if (n < firstLength) {
      // `slice` is the same for buffers and strings.
      ret = first.slice(0, n);
      buf[idx] = first.slice(n);
    } else if (n === firstLength) {
      // First chunk is a perfect match.
      ret = first;
      buf[idx++] = null;
    } else if ((state[kState] & kDecoder) !== 0) {
      let strRet = '';
      while (idx < len) {
        const str = buf[idx] as string;
        const strLength = str.length;
        if (n > strLength) {
          strRet += str;
          n -= strLength;
          buf[idx++] = null;
        } else {
          if (n === strLength) {
            strRet += str;
            buf[idx++] = null;
          } else {
            strRet += str.slice(0, n);
            buf[idx] = str.slice(n);
          }
          break;
        }
      }
      ret = strRet;
    } else {
      const out = Buffer.allocUnsafe(n);

      const retLen = n;
      while (idx < len) {
        const data = buf[idx] as BufferType;
        const dataLength = data.length;
        if (n > dataLength) {
          TypedArrayPrototypeSet(out, data, retLen - n);
          n -= dataLength;
          buf[idx++] = null;
        } else {
          if (n === dataLength) {
            TypedArrayPrototypeSet(out, data, retLen - n);
            buf[idx++] = null;
          } else {
            TypedArrayPrototypeSet(out, new FastBuffer(data.buffer, data.byteOffset, n), retLen - n);
            buf[idx] = new FastBuffer(data.buffer, data.byteOffset + n, dataLength - n);
          }
          break;
        }
      }
      ret = out;
    }
  }

  if (idx === len) {
    state.buffer.length = 0;
    state.bufferIndex = 0;
  } else if (idx > 1024) {
    state.buffer.splice(0, idx);
    state.bufferIndex = 0;
  } else {
    state.bufferIndex = idx;
  }

  return ret;
}

function endReadable(stream: Readable): void {
  const state = stream._readableState;

  debug('endReadable');
  if ((state[kState] & (kEndEmitted | kEndScheduled)) === 0) {
    state[kState] |= kEnded | kEndScheduled;
    process.nextTick(endReadableNT, state, stream);
  }
}

function endReadableNT(state: ReadableState, stream: Readable): void {
  debug('endReadableNT');

  // The scheduled tick is running; allow endReadable() to schedule again.
  // This matters both when the 'end' emission is skipped below (e.g. after
  // an unshift()) and when the stream is later reset for reuse
  // (see undestroy()), which clears kEndEmitted but not this flag.
  state[kState] &= ~kEndScheduled;

  // Check that we didn't get one last unshift.
  if ((state[kState] & (kErrored | kCloseEmitted | kEndEmitted)) === 0 && state.length === 0) {
    state[kState] |= kEndEmitted;
    stream.emit('end');

    if (stream.writable && stream.allowHalfOpen === false) {
      process.nextTick(endWritableNT, stream);
    } else if (state.autoDestroy) {
      // In case of duplex streams we need a way to detect
      // if the writable side is ready for autoDestroy as well.
      const wState = stream._writableState;
      const autoDestroy = !wState || (
        wState.autoDestroy &&
        // We don't expect the writable to ever 'finish'
        // if writable is explicitly set to false.
        (wState.finished || wState.writable === false)
      );

      if (autoDestroy) {
        stream.destroy();
      }
    }
  }
}

function endWritableNT(stream: Readable): void {
  const writable = stream.writable && !stream.writableEnded &&
    !stream.destroyed;
  if (writable) {
    stream.end?.();
  }
}

Readable.from = function(iterable: unknown, opts?: ReadableOptions): Readable {
  return from(Readable, iterable, opts);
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

Readable.fromWeb = function(readableStream: WebStreamLike, options?: Record<string, unknown>): Readable {
  return lazyWebStreams().newStreamReadableFromReadableStream(
    readableStream,
    options);
};

Readable.toWeb = function(streamReadable: Readable, options?: Record<string, unknown>): WebStreamLike {
  return lazyWebStreams().newReadableStreamFromStreamReadable(
    streamReadable,
    options);
};

Readable.wrap = function(src: WrapSource, options?: ReadableOptions): Readable {
  return new Readable({
    objectMode: src.readableObjectMode ?? src.objectMode ?? true,
    ...options,
    destroy(err, callback) {
      destroyImpl.destroyer(src, err);
      callback(err);
    },
  }).wrap(src);
};

// Interop with the stream/iter API via the toAsyncStreamable protocol.
{
  const toAsyncStreamable: symbol = SymbolFor('Stream.toAsyncStreamable');
  let createBatchedAsyncIterator: IterClassicModule['createBatchedAsyncIterator'] | undefined;
  let normalizeBatch: IterClassicModule['normalizeBatch'] | undefined;
  let kValidatedSource: IterTypesModule['kValidatedSource'] | undefined;

  ReflectSet(Readable.prototype, toAsyncStreamable, function(this: Readable) {
    if (createBatchedAsyncIterator === undefined) {
      if (!getOptionValue('--experimental-stream-iter')) {
        throw new ERR_STREAM_ITER_MISSING_FLAG();
      }
      ({
        createBatchedAsyncIterator,
        normalizeBatch,
      } = loadIterClassic());
      ({ kValidatedSource } = require('node:internal/streams/iter/types') as IterTypesModule);
    }
    const state = this._readableState;
    const normalize = (state.objectMode || state.encoding) ?
      normalizeBatch! : null;
    const iter = createBatchedAsyncIterator(this, normalize);
    iter[kValidatedSource!] = true;
    iter.stream = this;
    return iter;
  });
}

export default Readable;
export {
  Readable,
  ReadableState,
};
