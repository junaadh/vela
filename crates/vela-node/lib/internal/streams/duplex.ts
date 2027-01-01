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

// a duplex stream is just a stream that is both readable and writable.
// Since JS doesn't have multiple prototype inheritance, this class
// prototypically inherits from Readable, and then parasitically from
// Writable.

// Ported from Node.js v26.12.1, lib/internal/streams/duplex.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  ObjectDefineProperties,
  ObjectGetOwnPropertyDescriptor,
  ObjectKeys,
  ObjectSetPrototypeOf,
  ReflectGet,
  ReflectSet,
} = primordials;

import { Stream } from 'node:internal/streams/legacy';
import Readable, {
  type Readable as ReadableInstance,
  type ReadableConstructor,
  type ReadableOptions,
} from 'node:internal/streams/readable';
import Writable, {
  writableDestroy,
  type BufferedWriteRequest,
  type WriteCallback,
  type WritevChunks,
  type WritableOptions,
  type WritableState,
} from 'node:internal/streams/writable';
import {
  addAbortSignal,
} from 'node:internal/streams/add-abort-signal';
import destroyImpl from 'node:internal/streams/destroy';
import { kOnConstructed, type WebStreamLike } from 'node:internal/streams/utils';
import { loadFor } from 'node:internal/util';

/** A Web Streams `{ readable, writable }` pair. */
export interface ReadableWritablePair {
  readable: WebStreamLike;
  writable: WebStreamLike;
}

/** Options accepted by `new Duplex(options)`. */
export interface DuplexOptions extends Omit<ReadableOptions, 'destroy' | 'construct'>, Omit<WritableOptions, 'destroy' | 'construct'> {
  allowHalfOpen?: boolean;
  readable?: boolean;
  writable?: boolean;
  destroy?(this: Duplex, error: Error | null, callback: (error?: Error | null) => void): void;
  construct?(this: Duplex, callback: (error?: Error | null) => void): void;
}

/** A Node.js `Duplex` stream: both `Readable` and `Writable`. */
export interface Duplex extends ReadableInstance {
  _writableState: WritableState;
  _isStdio?: boolean;
  allowHalfOpen: boolean;
  writable: boolean;
  readonly writableFinished: boolean;
  readonly writableObjectMode: boolean;
  readonly writableBuffer: (BufferedWriteRequest | null)[];
  readonly writableEnded: boolean;
  readonly writableNeedDrain: boolean;
  readonly writableHighWaterMark: number;
  readonly writableCorked: number;
  readonly writableLength: number;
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
}

export interface DuplexConstructor extends Omit<ReadableConstructor, 'prototype' | 'from' | 'fromWeb' | 'toWeb'> {
  new (options?: DuplexOptions): Duplex;
  (this: Duplex | unknown, options?: DuplexOptions): Duplex | void;
  readonly prototype: Duplex;
  fromWeb(pair: ReadableWritablePair, options?: Record<string, unknown>): Duplex;
  toWeb(duplex: Duplex, options?: Record<string, unknown>): ReadableWritablePair;
  from(body: unknown): Duplex;
}

interface WebStreamsAdaptersModule {
  newStreamDuplexFromReadableWritablePair(pair: ReadableWritablePair, options?: Record<string, unknown>): Duplex;
  newReadableWritablePairFromDuplex(duplex: Duplex, options?: Record<string, unknown>): ReadableWritablePair;
}

interface DuplexifyModule {
  default: (body: unknown, name?: string) => Duplex;
}

const Duplex: DuplexConstructor = function(
  this: Duplex,
  options?: DuplexOptions,
): Duplex | void {
  if (!(this instanceof Duplex))
    return new Duplex(options);

  this._events ??= {
    close: undefined,
    error: undefined,
    prefinish: undefined,
    finish: undefined,
    drain: undefined,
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

  this._readableState = new Readable.ReadableState(options, this, true);
  this._writableState = new Writable.WritableState(options, this, true);

  if (options) {
    this.allowHalfOpen = options.allowHalfOpen !== false;

    if (options.readable === false) {
      this._readableState.readable = false;
      this._readableState.ended = true;
      this._readableState.endEmitted = true;
    }

    if (options.writable === false) {
      this._writableState.writable = false;
      this._writableState.ending = true;
      this._writableState.ended = true;
      this._writableState.finished = true;
    }

    if (typeof options.read === 'function')
      this._read = options.read;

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
  } else {
    this.allowHalfOpen = true;
  }

  Stream.call(this, options);

  if (this._construct != null) {
    destroyImpl.construct(this, () => {
      this._readableState[kOnConstructed](this);
      this._writableState[kOnConstructed](this);
    });
  }
} as DuplexConstructor;

ObjectSetPrototypeOf(Duplex.prototype, Readable.prototype);
ObjectSetPrototypeOf(Duplex, Readable);

{
  const keys = ObjectKeys(Writable.prototype);
  // Allow the keys array to be GC'ed.
  for (let i = 0; i < keys.length; i++) {
    const method = keys[i];
    if (!ReflectGet(Duplex.prototype, method)) {
      ReflectSet(Duplex.prototype, method, ReflectGet(Writable.prototype, method));
    }
  }
}

// Use the `destroy` method of `Writable`.
Duplex.prototype.destroy = writableDestroy;

ObjectDefineProperties(Duplex.prototype, {
  writable:
    { __proto__: null, ...ObjectGetOwnPropertyDescriptor(Writable.prototype, 'writable') },
  writableHighWaterMark:
    { __proto__: null, ...ObjectGetOwnPropertyDescriptor(Writable.prototype, 'writableHighWaterMark') },
  writableObjectMode:
    { __proto__: null, ...ObjectGetOwnPropertyDescriptor(Writable.prototype, 'writableObjectMode') },
  writableBuffer:
    { __proto__: null, ...ObjectGetOwnPropertyDescriptor(Writable.prototype, 'writableBuffer') },
  writableLength:
    { __proto__: null, ...ObjectGetOwnPropertyDescriptor(Writable.prototype, 'writableLength') },
  writableFinished:
    { __proto__: null, ...ObjectGetOwnPropertyDescriptor(Writable.prototype, 'writableFinished') },
  writableCorked:
    { __proto__: null, ...ObjectGetOwnPropertyDescriptor(Writable.prototype, 'writableCorked') },
  writableEnded:
    { __proto__: null, ...ObjectGetOwnPropertyDescriptor(Writable.prototype, 'writableEnded') },
  writableNeedDrain:
    { __proto__: null, ...ObjectGetOwnPropertyDescriptor(Writable.prototype, 'writableNeedDrain') },

  destroyed: {
    __proto__: null,
    get(this: Duplex): boolean {
      if (this._readableState === undefined ||
        this._writableState === undefined) {
        return false;
      }
      return this._readableState.destroyed && this._writableState.destroyed;
    },
    set(this: Duplex, value: boolean): void {
      // Backward compatibility, the user is explicitly
      // managing destroyed.
      if (this._readableState && this._writableState) {
        this._readableState.destroyed = value;
        this._writableState.destroyed = value;
      }
    },
  },
});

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

Duplex.fromWeb = function(pair: ReadableWritablePair, options?: Record<string, unknown>): Duplex {
  return lazyWebStreams().newStreamDuplexFromReadableWritablePair(
    pair,
    options);
};

Duplex.toWeb = function(duplex: Duplex, options?: Record<string, unknown>): ReadableWritablePair {
  return lazyWebStreams().newReadableWritablePairFromDuplex(duplex, options);
};

let duplexify: DuplexifyModule['default'] | undefined;
const loadDuplexify = loadFor(
  // The test and benchmark runners compose the reporters, which may be functions.
  ['from', 'compose', 'pipeline', 'node:test', 'node:bench'],
  () => (require('node:internal/streams/duplexify') as DuplexifyModule).default);

Duplex.from = function(body: unknown): Duplex {
  duplexify ??= loadDuplexify();
  return duplexify(body, 'body');
};

export default Duplex;
export { Duplex };
