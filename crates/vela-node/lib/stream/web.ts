// WHATWG Streams Standard implementation for Vela (`node:stream/web`).

import { customInspectSymbol, makeEnumerable } from 'node:internal/util';
import { inspect, type InspectOptionsStylized } from 'node:internal/util/inspect';
import { Buffer } from 'node:buffer';
import { AbortController, type AbortSignal } from 'node:internal/abort_controller';
import { TextDecoder, TextEncoder } from 'node:internal/encoding';
import { codes } from 'node:internal/errors';
import { isSharedArrayBuffer } from 'node:internal/util/types';
import { kState } from 'node:internal/webstreams/util';
import {
  createBrotliCompress,
  createBrotliDecompress,
  createDeflate,
  createDeflateRaw,
  createGunzip,
  createGzip,
  createInflate,
  createInflateRaw,
} from 'node:zlib';

const {
  ArrayBuffer,
  ArrayPrototypePush,
  ArrayPrototypeShift,
  ArrayPrototypeUnshift,
  AsyncIteratorPrototype,
  Error,
  MathMax,
  Number,
  NumberIsNaN,
  ObjectDefineProperty,
  ObjectSetPrototypeOf,
  Promise,
  PromiseReject,
  PromiseResolve,
  ReflectGet,
  SymbolAsyncIterator,
  SymbolFor,
  SymbolIterator,
  SymbolToStringTag,
  TypeError,
  Uint8Array,
} = primordials;

const {
  ERR_ILLEGAL_CONSTRUCTOR,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_STATE,
  ERR_MISSING_ARGS,
} = codes;

const kCancel: unique symbol = Symbol('kCancel');
const kPull: unique symbol = Symbol('kPull');
const kRelease: unique symbol = Symbol('kRelease');
const kAbort: unique symbol = Symbol('kAbort');
const kError: unique symbol = Symbol('kError');
const kDisturbed: unique symbol = SymbolFor('nodejs.stream.disturbed') as typeof kDisturbed;
const kErrored: unique symbol = SymbolFor('nodejs.stream.errored') as typeof kErrored;
const kReadable: unique symbol = SymbolFor('nodejs.stream.readable') as typeof kReadable;
const kWritable: unique symbol = SymbolFor('nodejs.stream.writable') as typeof kWritable;
const kControllerError: unique symbol = SymbolFor('nodejs.webstream.controllerErrorFunction') as typeof kControllerError;
const kClosedPromise: unique symbol = SymbolFor('nodejs.webstream.isClosedPromise') as typeof kClosedPromise;

// What the streams pass to the constructors a program may not call.
const kConstruct: unique symbol = Symbol('kConstruct') as typeof kConstruct;

function inspectStream(self: object, tag: string, depth: number, options: InspectOptionsStylized, data: object): string | object {
  if (typeof depth === 'number' && depth < 0) return self;
  const opts = {
    ...options,
    depth: options.depth == null ? null : options.depth - 1,
  };
  return `${tag} ${inspect(data, opts)}`;
}

let readableRead: (stream: ReadableStream<unknown>) => Promise<ReadResult<unknown>>;
let readableEnqueue: (stream: ReadableStream<unknown>, chunk: unknown) => void;
let readableClose: (stream: ReadableStream<unknown>) => void;
let readableError: (stream: ReadableStream<unknown>, error?: unknown) => void;
let readableCancel: (stream: ReadableStream<unknown>, reason?: unknown) => Promise<undefined>;
let readableDesiredSize: (stream: ReadableStream<unknown>) => number | null;
let readableAttach: (
  stream: ReadableStream<unknown>,
  reader: ReadableStreamDefaultReader<unknown> | ReadableStreamBYOBReader,
  closed: Deferred<undefined>,
) => void;
let readableRelease: (
  stream: ReadableStream<unknown>,
  reader: ReadableStreamDefaultReader<unknown> | ReadableStreamBYOBReader,
) => void;
let readableUnshift: (stream: ReadableStream<unknown>, chunk: unknown) => void;
let readableIsByte: (stream: ReadableStream<unknown>) => boolean;
let readablePull: (stream: ReadableStream<unknown>) => void;
let writableWrite: (stream: WritableStream<unknown>, chunk: unknown) => Promise<undefined>;
let writableClose: (stream: WritableStream<unknown>) => Promise<undefined>;
let writableAbort: (stream: WritableStream<unknown>, reason?: unknown) => Promise<undefined>;
let writableError: (stream: WritableStream<unknown>, error?: unknown) => void;
let writableDesiredSize: (stream: WritableStream<unknown>) => number | null;
let writableAttach: (stream: WritableStream<unknown>, writer: WritableStreamDefaultWriter<unknown>, closed: Deferred<undefined>) => void;
let writableRelease: (stream: WritableStream<unknown>, writer: WritableStreamDefaultWriter<unknown>) => void;

// ---------------------------------------------------------------------------
// Queuing Strategies
// ---------------------------------------------------------------------------

export interface QueuingStrategy<T = unknown> {
  highWaterMark?: number;
  size?: (chunk: T) => number;
}

export class ByteLengthQueuingStrategy {
  #highWaterMark: number;

  constructor(init: { highWaterMark: number }) {
    if (init === undefined || init === null || typeof init !== 'object') {
      throw new ERR_INVALID_ARG_TYPE('init', 'Object', init);
    }
    if (!('highWaterMark' in init)) {
      throw new ERR_MISSING_ARGS('init.highWaterMark');
    }
    this.#highWaterMark = Number(init.highWaterMark);
  }

  get highWaterMark(): number {
    return this.#highWaterMark;
  }

  get size(): (chunk: ArrayBufferView) => number {
    return (chunk: ArrayBufferView): number => chunk.byteLength;
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'ByteLengthQueuingStrategy', depth, options, {
      highWaterMark: this.highWaterMark,
    }) as string | this;
  }
}

export class CountQueuingStrategy {
  #highWaterMark: number;

  constructor(init: { highWaterMark: number }) {
    if (init === undefined || init === null || typeof init !== 'object') {
      throw new ERR_INVALID_ARG_TYPE('init', 'Object', init);
    }
    if (!('highWaterMark' in init)) {
      throw new ERR_MISSING_ARGS('init.highWaterMark');
    }
    this.#highWaterMark = Number(init.highWaterMark);
  }

  get highWaterMark(): number {
    return this.#highWaterMark;
  }

  get size(): () => number {
    return (): number => 1;
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'CountQueuingStrategy', depth, options, {
      highWaterMark: this.highWaterMark,
    }) as string | this;
  }
}

function extractHighWaterMark(strategy: { highWaterMark?: number } | undefined, defaultHwm: number): number {
  if (strategy === undefined || strategy.highWaterMark === undefined) {
    return defaultHwm;
  }
  const hwm = Number(strategy.highWaterMark);
  if (NumberIsNaN(hwm) || hwm < 0) {
    throw new RangeError('Invalid highWaterMark');
  }
  return hwm;
}

// ---------------------------------------------------------------------------
// ReadableStream
// ---------------------------------------------------------------------------

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T | PromiseLike<T>) => void;
  reject: (reason?: unknown) => void;
}

function createDeferred<T>(): Deferred<T> {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

export interface UnderlyingSource<R = unknown> {
  start?: (controller: ReadableStreamDefaultController<R> | ReadableByteStreamController) => unknown;
  pull?: (controller: ReadableStreamDefaultController<R> | ReadableByteStreamController) => unknown;
  cancel?: (reason?: unknown) => unknown;
  type?: 'bytes';
  autoAllocateChunkSize?: number;
}

export interface ReadResult<R> {
  value: R | undefined;
  done: boolean;
}

interface QueueEntry<R> {
  value: R;
  size: number;
}

export class ReadableStreamBYOBRequest {
  #view: ArrayBufferView | null = null;
  #respondFn: ((bytesWritten: number) => void) | null = null;

  constructor(token: unknown = undefined) {
    if (token !== kConstruct) throw new ERR_ILLEGAL_CONSTRUCTOR();
  }

  get view(): ArrayBufferView | null {
    return this.#view;
  }

  respond(bytesWritten: number): void {
    if (this.#view === null) {
      throw new TypeError('BYOB request has already been responded to');
    }
    const n = Number(bytesWritten);
    if (NumberIsNaN(n) || n < 0 || n > this.#view.byteLength) {
      throw new RangeError('Invalid bytesWritten');
    }
    this.#view = null;
    const respond = this.#respondFn;
    this.#respondFn = null;
    if (respond !== null) respond(n);
  }

  respondWithNewView(view: ArrayBufferView): void {
    if (this.#view === null) {
      throw new TypeError('BYOB request has already been responded to');
    }
    if (!ArrayBuffer.isView(view)) {
      throw new TypeError('view must be an ArrayBufferView');
    }
    this.#view = null;
    const respond = this.#respondFn;
    this.#respondFn = null;
    if (respond !== null) respond(view.byteLength);
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'ReadableStreamBYOBRequest', depth, options, {
      view: this.#view,
    }) as string | this;
  }
}

let bindDefaultController: (
  controller: ReadableStreamDefaultController<unknown>,
  stream: ReadableStream<unknown>,
) => void;

export class ReadableStreamDefaultController<R = unknown> {
  #stream: ReadableStream<R> | null = null;

  constructor(token: unknown = undefined) {
    if (token !== kConstruct) throw new ERR_ILLEGAL_CONSTRUCTOR();
  }

  get desiredSize(): number | null {
    if (this.#stream === null) return null;
    return readableDesiredSize(this.#stream as ReadableStream<unknown>);
  }

  close(): void {
    if (this.#stream === null) throw new ERR_INVALID_STATE('Controller is already closed');
    readableClose(this.#stream as ReadableStream<unknown>);
  }

  enqueue(chunk: R = undefined as R): void {
    if (this.#stream === null) throw new ERR_INVALID_STATE('Controller is already closed or errored');
    readableEnqueue(this.#stream as ReadableStream<unknown>, chunk);
  }

  error(e: unknown = undefined): void {
    if (this.#stream === null) return;
    readableError(this.#stream as ReadableStream<unknown>, e);
  }

  [kCancel](reason: unknown): Promise<undefined> {
    if (this.#stream === null) return PromiseResolve(undefined);
    return readableCancel(this.#stream as ReadableStream<unknown>, reason);
  }

  [kPull](_controller: ReadableStreamDefaultController<R>): Promise<undefined> {
    if (this.#stream !== null) readablePull(this.#stream as ReadableStream<unknown>);
    return PromiseResolve(undefined);
  }

  [kRelease](): void {
    this.#stream = null;
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'ReadableStreamDefaultController', depth, options, {
      desiredSize: this.desiredSize,
    }) as string | this;
  }

  static {
    bindDefaultController = (controller: ReadableStreamDefaultController<unknown>, stream: ReadableStream<unknown>): void => {
      controller.#stream = stream as ReadableStream<unknown>;
    };
  }
}

let bindByteController: (controller: ReadableByteStreamController, stream: ReadableStream<Uint8Array>) => void;

export class ReadableByteStreamController {
  #stream: ReadableStream<Uint8Array> | null = null;
  #byobRequest: ReadableStreamBYOBRequest | null = null;

  constructor(token: unknown = undefined) {
    if (token !== kConstruct) throw new ERR_ILLEGAL_CONSTRUCTOR();
  }

  get byobRequest(): ReadableStreamBYOBRequest | null {
    return this.#byobRequest;
  }

  get desiredSize(): number | null {
    if (this.#stream === null) return null;
    return readableDesiredSize(this.#stream as ReadableStream<unknown>);
  }

  close(): void {
    if (this.#stream === null) throw new ERR_INVALID_STATE('Controller is already closed');
    readableClose(this.#stream as ReadableStream<unknown>);
  }

  enqueue(chunk: ArrayBufferView): void {
    if (this.#stream === null) throw new ERR_INVALID_STATE('Controller is already closed or errored');
    if (!ArrayBuffer.isView(chunk)) {
      throw new TypeError('chunk must be an ArrayBufferView');
    }
    if (isSharedArrayBuffer(chunk.buffer)) {
      throw new ERR_INVALID_ARG_VALUE('chunk', chunk, 'must not be backed by a SharedArrayBuffer');
    }
    const bytes = new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength);
    readableEnqueue(this.#stream as ReadableStream<unknown>, bytes);
  }

  error(e: unknown = undefined): void {
    if (this.#stream === null) return;
    readableError(this.#stream as ReadableStream<unknown>, e);
  }

  [kCancel](reason: unknown): Promise<undefined> {
    if (this.#stream === null) return PromiseResolve(undefined);
    return readableCancel(this.#stream as ReadableStream<unknown>, reason);
  }

  [kPull](_controller: ReadableByteStreamController): Promise<undefined> {
    if (this.#stream !== null) readablePull(this.#stream as ReadableStream<unknown>);
    return PromiseResolve(undefined);
  }

  [kRelease](): void {
    this.#stream = null;
    this.#byobRequest = null;
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'ReadableByteStreamController', depth, options, {
      byobRequest: this.#byobRequest,
      desiredSize: this.desiredSize,
    }) as string | this;
  }

  static {
    bindByteController = (controller: ReadableByteStreamController, stream: ReadableStream<Uint8Array>): void => {
      controller.#stream = stream;
    };
  }
}

export class ReadableStreamDefaultReader<R = unknown> {
  #stream: ReadableStream<R> | null;
  #closed: Deferred<undefined>;

  constructor(stream: ReadableStream<R>) {
    if (!(stream instanceof ReadableStream)) {
      throw new ERR_INVALID_ARG_TYPE('stream', 'ReadableStream', stream);
    }
    if (stream.locked) {
      throw new TypeError('ReadableStream is locked');
    }
    this.#stream = stream;
    this.#closed = createDeferred<undefined>();
    readableAttach(stream as ReadableStream<unknown>, this as ReadableStreamDefaultReader<unknown>, this.#closed);
  }

  get closed(): Promise<undefined> {
    return this.#closed.promise;
  }

  read(): Promise<ReadResult<R>> {
    if (this.#stream === null) {
      return PromiseReject(new TypeError('Reader has been released'));
    }
    return readableRead(this.#stream as ReadableStream<unknown>) as Promise<ReadResult<R>>;
  }

  cancel(reason: unknown = undefined): Promise<undefined> {
    if (this.#stream === null) {
      return PromiseReject(new TypeError('Reader has been released'));
    }
    return readableCancel(this.#stream as ReadableStream<unknown>, reason);
  }

  releaseLock(): void {
    if (this.#stream === null) return;
    const stream = this.#stream;
    this.#stream = null;
    readableRelease(stream as ReadableStream<unknown>, this as ReadableStreamDefaultReader<unknown>);
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'ReadableStreamDefaultReader', depth, options, {
      closed: this.#closed.promise,
    }) as string | this;
  }
}

export class ReadableStreamBYOBReader {
  #stream: ReadableStream<Uint8Array> | null;
  #closed: Deferred<undefined>;

  constructor(stream: ReadableStream<Uint8Array>) {
    if (!(stream instanceof ReadableStream)) {
      throw new ERR_INVALID_ARG_TYPE('stream', 'ReadableStream', stream);
    }
    if (stream.locked) {
      throw new TypeError('ReadableStream is locked');
    }
    if (!readableIsByte(stream as ReadableStream<unknown>)) {
      throw new TypeError('Cannot use BYOB reader with non-byte ReadableStream');
    }
    this.#stream = stream;
    this.#closed = createDeferred<undefined>();
    readableAttach(stream as ReadableStream<unknown>, this, this.#closed);
  }

  get closed(): Promise<undefined> {
    return this.#closed.promise;
  }

  read<T extends ArrayBufferView>(view: T): Promise<ReadResult<T>> {
    if (this.#stream === null) {
      return PromiseReject(new TypeError('Reader has been released'));
    }
    if (!ArrayBuffer.isView(view)) {
      return PromiseReject(new TypeError('view must be an ArrayBufferView'));
    }
    if (isSharedArrayBuffer(view.buffer)) {
      return PromiseReject(new ERR_INVALID_ARG_VALUE('view', view, 'must not be backed by a SharedArrayBuffer'));
    }
    if (view.byteLength === 0) {
      return PromiseReject(new TypeError('view must have non-zero byteLength'));
    }
    return readableRead(this.#stream as ReadableStream<unknown>).then((res) => {
      if (res.done || res.value === undefined) {
        const empty = new Uint8Array(view.buffer, view.byteOffset, 0);
        return { done: true, value: empty as unknown as T };
      }
      const src = res.value as Uint8Array;
      const dst = new Uint8Array(view.buffer, view.byteOffset, view.byteLength);
      const copyLen = src.byteLength < dst.byteLength ? src.byteLength : dst.byteLength;
      dst.set(src.subarray(0, copyLen), 0);
      if (copyLen < src.byteLength) {
        if (this.#stream !== null) readableUnshift(this.#stream as ReadableStream<unknown>, src.subarray(copyLen));
      }
      const out = new Uint8Array(view.buffer, view.byteOffset, copyLen);
      return { done: false, value: out as unknown as T };
    });
  }

  cancel(reason: unknown = undefined): Promise<undefined> {
    if (this.#stream === null) {
      return PromiseReject(new TypeError('Reader has been released'));
    }
    return readableCancel(this.#stream as ReadableStream<unknown>, reason);
  }

  releaseLock(): void {
    if (this.#stream === null) return;
    const stream = this.#stream;
    this.#stream = null;
    readableRelease(stream as ReadableStream<unknown>, this);
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'ReadableStreamBYOBReader', depth, options, {
      closed: this.#closed.promise,
    }) as string | this;
  }
}

export class ReadableStream<R = unknown> {
  #state: 'readable' | 'closed' | 'errored' = 'readable';
  #storedError: unknown = undefined;
  #queue: QueueEntry<R>[] = [];
  #queueTotalSize = 0;
  #readRequests: Deferred<ReadResult<R>>[] = [];
  #reader: ReadableStreamDefaultReader<R> | ReadableStreamBYOBReader | null = null;
  #readerClosed: Deferred<undefined> | null = null;
  #closeRequested = false;
  #pulling = false;
  #pullAgain = false;
  #started = false;
  #disturbed = false;
  #isBytes = false;
  #highWaterMark: number;
  #sizeFn: ((chunk: R) => number) | undefined;
  #source: UnderlyingSource<R>;
  #controller: ReadableStreamDefaultController<R> | ReadableByteStreamController;
  [kState]: { controller: ReadableStreamDefaultController<R> | ReadableByteStreamController };

  constructor(underlyingSource: UnderlyingSource<R> = {}, strategy?: QueuingStrategy<R>) {
    if (underlyingSource !== null && typeof underlyingSource !== 'object') {
      throw new ERR_INVALID_ARG_TYPE('underlyingSource', 'Object', underlyingSource);
    }
    const source = underlyingSource ?? {};
    this.#source = source;
    if (source.type === 'bytes') {
      this.#isBytes = true;
      this.#highWaterMark = extractHighWaterMark(strategy, 0);
      this.#sizeFn = undefined;
      const controller = new ReadableByteStreamController(kConstruct);
      bindByteController(controller, this as unknown as ReadableStream<Uint8Array>);
      this.#controller = controller;
    } else if (source.type !== undefined) {
      throw new RangeError(`Invalid stream type: ${String(source.type)}`);
    } else {
      this.#highWaterMark = extractHighWaterMark(strategy, 1);
      this.#sizeFn = strategy?.size;
      const controller = new ReadableStreamDefaultController<R>(kConstruct);
      bindDefaultController(controller as ReadableStreamDefaultController<unknown>, this as ReadableStream<unknown>);
      this.#controller = controller;
    }
    this[kState] = { controller: this.#controller };

    if (typeof source.start === 'function') {
      try {
        const res = source.start(this.#controller);
        PromiseResolve(res).then(
          () => {
            this.#started = true;
            this.#callPullIfNeeded();
          },
          (err) => {
            this.#error(err);
          },
        );
      } catch (err) {
        this.#error(err);
      }
    } else {
      this.#started = true;
      this.#callPullIfNeeded();
    }
  }

  get locked(): boolean {
    return this.#reader !== null;
  }

  #isByteStream(): boolean {
    return this.#isBytes;
  }

  #desiredSize(): number | null {
    if (this.#state === 'errored') return null;
    if (this.#state === 'closed') return 0;
    return this.#highWaterMark - this.#queueTotalSize;
  }

  #attachReader(
    reader: ReadableStreamDefaultReader<R> | ReadableStreamBYOBReader,
    closed: Deferred<undefined>,
  ): void {
    this.#reader = reader;
    this.#readerClosed = closed;
    if (this.#state === 'closed') {
      closed.resolve(undefined);
    } else if (this.#state === 'errored') {
      closed.reject(this.#storedError);
      closed.promise.catch(() => {});
    }
  }

  #releaseReader(reader: ReadableStreamDefaultReader<R> | ReadableStreamBYOBReader): void {
    if (this.#reader !== reader) return;
    while (this.#readRequests.length > 0) {
      const req = ArrayPrototypeShift(this.#readRequests)!;
      req.reject(new TypeError('Reader lock released'));
    }
    this.#reader = null;
    this.#readerClosed = null;
  }

  #unshift(chunk: R): void {
    const size = this.#computeSize(chunk);
    ArrayPrototypeUnshift(this.#queue, { value: chunk, size });
    this.#queueTotalSize += size;
  }

  #computeSize(chunk: R): number {
    if (this.#isBytes && ArrayBuffer.isView(chunk)) {
      return chunk.byteLength;
    }
    if (typeof this.#sizeFn === 'function') {
      const n = Number(this.#sizeFn(chunk));
      if (NumberIsNaN(n) || n < 0 || n === Infinity) {
        throw new RangeError('Invalid chunk size');
      }
      return n;
    }
    return 1;
  }

  #close(): void {
    if (this.#state !== 'readable' || this.#closeRequested) {
      throw new ERR_INVALID_STATE('Controller is already closed');
    }
    this.#closeRequested = true;
    if (this.#queue.length === 0) {
      this.#finishClose();
    }
  }

  #finishClose(): void {
    if (this.#state !== 'readable') return;
    this.#state = 'closed';
    while (this.#readRequests.length > 0) {
      const req = ArrayPrototypeShift(this.#readRequests)!;
      req.resolve({ done: true, value: undefined });
    }
    this.#readerClosed?.resolve(undefined);
  }

  #error(e?: unknown): void {
    if (this.#state !== 'readable') return;
    this.#state = 'errored';
    this.#storedError = e;
    this.#queue = [];
    this.#queueTotalSize = 0;
    while (this.#readRequests.length > 0) {
      const req = ArrayPrototypeShift(this.#readRequests)!;
      req.reject(e);
    }
    if (this.#readerClosed) {
      this.#readerClosed.reject(e);
      this.#readerClosed.promise.catch(() => {});
    }
  }

  #shouldCallPull(): boolean {
    if (this.#state !== 'readable' || this.#closeRequested || !this.#started) {
      return false;
    }
    if (this.#readRequests.length > 0) return true;
    const desired = this.#desiredSize();
    return desired !== null && desired > 0;
  }

  #callPullIfNeeded(): void {
    if (typeof this.#source.pull !== 'function') return;
    if (!this.#shouldCallPull()) return;
    if (this.#pulling) {
      this.#pullAgain = true;
      return;
    }
    this.#pulling = true;
    try {
      const res = this.#source.pull(this.#controller);
      PromiseResolve(res).then(
        () => {
          this.#pulling = false;
          if (this.#pullAgain) {
            this.#pullAgain = false;
            this.#callPullIfNeeded();
          }
        },
        (err) => {
          this.#pulling = false;
          this.#error(err);
        },
      );
    } catch (err) {
      this.#pulling = false;
      this.#error(err);
    }
  }

  #cancel(reason?: unknown): Promise<undefined> {
    this.#disturbed = true;
    if (this.#state === 'closed') {
      return PromiseResolve(undefined);
    }
    if (this.#state === 'errored') {
      return PromiseReject(this.#storedError);
    }
    this.#queue = [];
    this.#queueTotalSize = 0;
    this.#finishClose();
    if (typeof this.#source.cancel === 'function') {
      try {
        return PromiseResolve(this.#source.cancel(reason)).then(() => undefined);
      } catch (err) {
        return PromiseReject(err);
      }
    }
    return PromiseResolve(undefined);
  }

  cancel(reason: unknown = undefined): Promise<undefined> {
    if (this.locked) {
      return PromiseReject(new TypeError('Cannot cancel a locked ReadableStream'));
    }
    return this.#cancel(reason);
  }

  getReader(): ReadableStreamDefaultReader<R>;
  getReader(options: { mode: 'byob' }): ReadableStreamBYOBReader;
  getReader(options?: { mode?: 'byob' }): ReadableStreamDefaultReader<R> | ReadableStreamBYOBReader;
  getReader(options: { mode?: 'byob' } | undefined = undefined): ReadableStreamDefaultReader<R> | ReadableStreamBYOBReader {
    if (options !== undefined && options !== null && typeof options !== 'object') {
      throw new ERR_INVALID_ARG_TYPE('options', 'Object', options);
    }
    if (options?.mode === 'byob') {
      return new ReadableStreamBYOBReader(this as unknown as ReadableStream<Uint8Array>);
    }
    if (options?.mode !== undefined) {
      throw new ERR_INVALID_ARG_VALUE('options.mode', options.mode);
    }
    return new ReadableStreamDefaultReader<R>(this);
  }

  pipeThrough<T>(
    transform: { writable: WritableStream<R>; readable: ReadableStream<T> },
    options: PipeOptions | undefined = undefined,
  ): ReadableStream<T> {
    if (transform === null || typeof transform !== 'object') {
      throw new ERR_INVALID_ARG_TYPE('transform', 'Object', transform);
    }
    const { writable, readable } = transform;
    this.pipeTo(writable, options ?? {}).catch(() => {});
    return readable;
  }

  async pipeTo(destination: WritableStream<R>, options: PipeOptions = {}): Promise<void> {
    if (!(destination instanceof WritableStream)) {
      throw new ERR_INVALID_ARG_TYPE('destination', 'WritableStream', destination);
    }
    if (this.locked) {
      throw new TypeError('ReadableStream is locked');
    }
    if (destination.locked) {
      throw new TypeError('WritableStream is locked');
    }
    const { preventClose = false, preventAbort = false, preventCancel = false, signal } = options;
    const reader = this.getReader();
    const writer = destination.getWriter();

    const abortError = (): unknown => signal?.reason ?? new Error('Aborted');

    try {
      if (signal?.aborted) {
        const reason = abortError();
        if (!preventAbort) await writer.abort(reason).catch(() => {});
        if (!preventCancel) await reader.cancel(reason).catch(() => {});
        throw reason;
      }
      while (true) {
        if (signal?.aborted) {
          const reason = abortError();
          if (!preventAbort) await writer.abort(reason).catch(() => {});
          if (!preventCancel) await reader.cancel(reason).catch(() => {});
          throw reason;
        }
        await writer.ready;
        const { value, done } = await reader.read();
        if (done) {
          if (!preventClose) {
            await writer.close();
          }
          break;
        }
        await writer.write(value as R);
      }
    } catch (err) {
      if (!preventAbort) {
        await writer.abort(err).catch(() => {});
      }
      if (!preventCancel) {
        await reader.cancel(err).catch(() => {});
      }
      throw err;
    } finally {
      reader.releaseLock();
      writer.releaseLock();
    }
  }

  tee(): [ReadableStream<R>, ReadableStream<R>] {
    if (this.locked) {
      throw new TypeError('ReadableStream is locked');
    }
    const reader = this.getReader();
    let reading = false;
    let canceled1 = false;
    let canceled2 = false;
    let reason1: unknown;
    let reason2: unknown;
    let ctrl1!: ReadableStreamDefaultController<R>;
    let ctrl2!: ReadableStreamDefaultController<R>;
    const cancelDeferred = createDeferred<undefined>();

    const pull = (): Promise<void> => {
      if (reading) return PromiseResolve(undefined);
      reading = true;
      return reader.read().then(
        ({ value, done }) => {
          reading = false;
          if (done) {
            if (!canceled1) ctrl1.close();
            if (!canceled2) ctrl2.close();
            return;
          }
          if (!canceled1) ctrl1.enqueue(value as R);
          if (!canceled2) ctrl2.enqueue(value as R);
        },
        (err) => {
          reading = false;
          if (!canceled1) ctrl1.error(err);
          if (!canceled2) ctrl2.error(err);
        },
      );
    };

    const branch1 = new ReadableStream<R>({
      start(c) {
        ctrl1 = c as ReadableStreamDefaultController<R>;
      },
      pull,
      cancel(reason) {
        canceled1 = true;
        reason1 = reason;
        if (canceled2) {
          reader.cancel([reason1, reason2]).then(cancelDeferred.resolve, cancelDeferred.reject);
        }
        return cancelDeferred.promise;
      },
    });
    const branch2 = new ReadableStream<R>({
      start(c) {
        ctrl2 = c as ReadableStreamDefaultController<R>;
      },
      pull,
      cancel(reason) {
        canceled2 = true;
        reason2 = reason;
        if (canceled1) {
          reader.cancel([reason1, reason2]).then(cancelDeferred.resolve, cancelDeferred.reject);
        }
        return cancelDeferred.promise;
      },
    });
    return [branch1, branch2];
  }

  values(options: { preventCancel?: boolean } | undefined = undefined): ReadableStreamAsyncIterator<R> {
    const reader = this.getReader() as ReadableStreamDefaultReader<R>;
    return new ReadableStreamAsyncIterator<R>(reader, options?.preventCancel === true);
  }

  static from<T>(asyncIterable: Iterable<T> | AsyncIterable<T>): ReadableStream<T> {
    const asyncIterMethod = asyncIterable !== null && typeof asyncIterable === 'object'
      ? ReflectGet(asyncIterable, SymbolAsyncIterator)
      : undefined;
    const syncIterMethod = asyncIterable !== null && typeof asyncIterable === 'object'
      ? ReflectGet(asyncIterable, SymbolIterator)
      : undefined;
    let iterator: Iterator<T> | AsyncIterator<T>;
    if (typeof asyncIterMethod === 'function') {
      iterator = (asyncIterMethod as () => AsyncIterator<T>).call(asyncIterable);
    } else if (typeof syncIterMethod === 'function') {
      iterator = (syncIterMethod as () => Iterator<T>).call(asyncIterable);
    } else {
      throw new ERR_INVALID_ARG_TYPE('asyncIterable', 'Iterable or AsyncIterable', asyncIterable);
    }
    return new ReadableStream<T>({
      async pull(controller) {
        const res = await iterator.next();
        if (res.done) {
          controller.close();
        } else {
          (controller as ReadableStreamDefaultController<T>).enqueue(res.value);
        }
      },
      async cancel(reason) {
        if (typeof iterator.return === 'function') {
          await iterator.return(reason);
        }
      },
    });
  }

  get [kDisturbed](): boolean {
    return this.#disturbed;
  }

  get [kErrored](): unknown {
    return this.#state === 'errored' ? this.#storedError : null;
  }

  get [kReadable](): boolean {
    return this.#state === 'readable';
  }

  get [kClosedPromise](): Promise<undefined> | undefined {
    return this.#readerClosed?.promise;
  }

  [kControllerError](error: unknown): void {
    this.#error(error);
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'ReadableStream', depth, options, {
      locked: this.locked,
      state: this.#state,
      supportsBYOB: this.#isBytes,
    }) as string | this;
  }

  static {
    readableRead = (stream) => {
      stream.#disturbed = true;
      if (stream.#queue.length > 0) {
        const entry = ArrayPrototypeShift(stream.#queue)!;
        stream.#queueTotalSize = MathMax(0, stream.#queueTotalSize - entry.size);
        if (stream.#closeRequested && stream.#queue.length === 0) {
          stream.#finishClose();
        } else {
          stream.#callPullIfNeeded();
        }
        return PromiseResolve({ done: false, value: entry.value });
      }
      if (stream.#state === 'closed') {
        return PromiseResolve({ done: true, value: undefined });
      }
      if (stream.#state === 'errored') {
        return PromiseReject(stream.#storedError);
      }
      const req = createDeferred<ReadResult<unknown>>();
      ArrayPrototypePush(stream.#readRequests, req);
      stream.#callPullIfNeeded();
      return req.promise;
    };
    readableEnqueue = (stream, chunk) => {
      if (stream.#state !== 'readable' || stream.#closeRequested) {
        throw new ERR_INVALID_STATE('Controller is already closed or errored');
      }
      if (stream.#readRequests.length > 0) {
        const req = ArrayPrototypeShift(stream.#readRequests)!;
        req.resolve({ done: false, value: chunk });
      } else {
        let size: number;
        try {
          size = stream.#computeSize(chunk);
        } catch (err) {
          stream.#error(err);
          throw err;
        }
        ArrayPrototypePush(stream.#queue, { value: chunk, size });
        stream.#queueTotalSize += size;
      }
      stream.#callPullIfNeeded();
    };
    readableClose = (stream) => { stream.#close(); };
    readableError = (stream, error) => { stream.#error(error); };
    readableCancel = (stream, reason) => stream.#cancel(reason);
    readableDesiredSize = (stream) => stream.#desiredSize();
    readableAttach = (stream, reader, closed) => {
      stream.#attachReader(reader as ReadableStreamDefaultReader<unknown> | ReadableStreamBYOBReader, closed);
    };
    readableRelease = (stream, reader) => {
      stream.#releaseReader(reader as ReadableStreamDefaultReader<unknown> | ReadableStreamBYOBReader);
    };
    readableUnshift = (stream, chunk) => { stream.#unshift(chunk); };
    readableIsByte = (stream) => stream.#isByteStream();
    readablePull = (stream) => { stream.#callPullIfNeeded(); };
  }
}

// `ObjectSetPrototypeOf` and `ObjectDefineProperty` below give these.
export interface ReadableStream<R> {
  [Symbol.asyncIterator](): ReadableStreamAsyncIterator<R>;
}
interface ReadableStreamAsyncIterator<R> {
  [Symbol.asyncIterator](): ReadableStreamAsyncIterator<R>;
}

class ReadableStreamAsyncIterator<R> {
  #reader: ReadableStreamDefaultReader<R>;
  #preventCancel: boolean;
  #done = false;
  // Made once: `next` is on the path of every chunk of a `for await`.
  #onResult: (result: ReadResult<R>) => ReadResult<R>;
  #onError: (error: unknown) => never;

  constructor(reader: ReadableStreamDefaultReader<R>, preventCancel: boolean) {
    this.#reader = reader;
    this.#preventCancel = preventCancel;
    this.#onResult = (result) => {
      if (result.done) this.#finish();
      return result;
    };
    this.#onError = (error) => {
      this.#finish();
      throw error;
    };
  }

  #finish(): void {
    this.#done = true;
    this.#reader.releaseLock();
  }

  next(): Promise<ReadResult<R>> {
    if (this.#done) return PromiseResolve({ done: true, value: undefined });
    return this.#reader.read().then(this.#onResult, this.#onError);
  }

  return(value: unknown = undefined): Promise<ReadResult<unknown>> {
    this.#done = true;
    const reader = this.#reader;
    const finish = (): ReadResult<unknown> => {
      reader.releaseLock();
      return { done: true, value };
    };
    if (this.#preventCancel) return PromiseResolve(finish());
    return reader.cancel(value).then(finish, finish);
  }

  [SymbolAsyncIterator](): ReadableStreamAsyncIterator<R> {
    return this;
  }
}

ObjectSetPrototypeOf(ReadableStreamAsyncIterator.prototype, AsyncIteratorPrototype);

ObjectDefineProperty(ReadableStream.prototype, SymbolToStringTag, {
  __proto__: null,
  value: 'ReadableStream',
  writable: false,
  enumerable: false,
  configurable: true,
});
ObjectDefineProperty(ReadableStream.prototype, SymbolAsyncIterator, {
  __proto__: null,
  value: ReadableStream.prototype.values,
  writable: true,
  enumerable: false,
  configurable: true,
});

export interface PipeOptions {
  preventClose?: boolean;
  preventAbort?: boolean;
  preventCancel?: boolean;
  signal?: AbortSignal;
}

// ---------------------------------------------------------------------------
// WritableStream
// ---------------------------------------------------------------------------

export interface UnderlyingSink<W = unknown> {
  start?: (controller: WritableStreamDefaultController) => unknown;
  write?: (chunk: W, controller: WritableStreamDefaultController) => unknown;
  close?: () => unknown;
  abort?: (reason?: unknown) => unknown;
}

let bindWritableController: (controller: WritableStreamDefaultController, stream: WritableStream<unknown>) => void;
let abortWritableController: (controller: WritableStreamDefaultController, reason?: unknown) => void;

export class WritableStreamDefaultController {
  #stream: WritableStream<unknown> | null = null;
  #abortController: AbortController = new AbortController();

  constructor(token: unknown = undefined) {
    if (token !== kConstruct) throw new ERR_ILLEGAL_CONSTRUCTOR();
  }

  get signal(): AbortSignal {
    return this.#abortController.signal;
  }

  #abortSignal(reason?: unknown): void {
    if (!this.#abortController.signal.aborted) {
      this.#abortController.abort(reason);
    }
  }

  error(e: unknown = undefined): void {
    if (this.#stream === null) return;
    writableError(this.#stream, e);
  }

  [kAbort](reason: unknown): void {
    this.#abortSignal(reason);
  }

  [kError](): void {
    this.error(undefined);
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'WritableStreamDefaultController', depth, options, {
      signal: this.signal,
    }) as string | this;
  }

  static {
    bindWritableController = (controller: WritableStreamDefaultController, stream: WritableStream<unknown>): void => {
      controller.#stream = stream;
    };
    abortWritableController = (controller: WritableStreamDefaultController, reason?: unknown): void => {
      controller.#abortSignal(reason);
    };
  }
}

export class WritableStreamDefaultWriter<W = unknown> {
  #stream: WritableStream<W> | null;
  #closed: Deferred<undefined>;
  #ready: Deferred<undefined>;

  constructor(stream: WritableStream<W>) {
    if (!(stream instanceof WritableStream)) {
      throw new ERR_INVALID_ARG_TYPE('stream', 'WritableStream', stream);
    }
    if (stream.locked) {
      throw new TypeError('WritableStream is locked');
    }
    this.#stream = stream;
    this.#closed = createDeferred<undefined>();
    this.#ready = createDeferred<undefined>();
    this.#ready.resolve(undefined);
    writableAttach(stream as WritableStream<unknown>, this as WritableStreamDefaultWriter<unknown>, this.#closed);
  }

  get closed(): Promise<undefined> {
    return this.#closed.promise;
  }

  get desiredSize(): number | null {
    if (this.#stream === null) {
      throw new TypeError('Writer has been released');
    }
    return writableDesiredSize(this.#stream as WritableStream<unknown>);
  }

  get ready(): Promise<undefined> {
    return this.#ready.promise;
  }

  abort(reason: unknown = undefined): Promise<undefined> {
    if (this.#stream === null) {
      return PromiseReject(new TypeError('Writer has been released'));
    }
    return writableAbort(this.#stream as WritableStream<unknown>, reason);
  }

  close(): Promise<undefined> {
    if (this.#stream === null) {
      return PromiseReject(new TypeError('Writer has been released'));
    }
    return writableClose(this.#stream as WritableStream<unknown>);
  }

  releaseLock(): void {
    if (this.#stream === null) return;
    const stream = this.#stream;
    this.#stream = null;
    writableRelease(stream as WritableStream<unknown>, this as WritableStreamDefaultWriter<unknown>);
  }

  write(chunk: W = undefined as W): Promise<undefined> {
    if (this.#stream === null) {
      return PromiseReject(new TypeError('Writer has been released'));
    }
    return writableWrite(this.#stream as WritableStream<unknown>, chunk);
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'WritableStreamDefaultWriter', depth, options, {
      closed: this.#closed.promise,
      ready: this.#ready.promise,
    }) as string | this;
  }
}

export class WritableStream<W = unknown> {
  #state: 'writable' | 'closed' | 'errored' = 'writable';
  #storedError: unknown = undefined;
  #writer: WritableStreamDefaultWriter<W> | null = null;
  #writerClosed: Deferred<undefined> | null = null;
  #sink: UnderlyingSink<W>;
  #controller: WritableStreamDefaultController;
  [kState]: { controller: WritableStreamDefaultController };
  #highWaterMark: number;
  #startPromise: Promise<unknown>;
  #writeChain: Promise<unknown> = PromiseResolve(undefined);

  constructor(underlyingSink: UnderlyingSink<W> = {}, strategy?: QueuingStrategy<W>) {
    if (underlyingSink !== null && typeof underlyingSink !== 'object') {
      throw new ERR_INVALID_ARG_TYPE('underlyingSink', 'Object', underlyingSink);
    }
    this.#sink = underlyingSink ?? {};
    this.#highWaterMark = extractHighWaterMark(strategy, 1);
    const controller = new WritableStreamDefaultController(kConstruct);
    bindWritableController(controller, this as WritableStream<unknown>);
    this.#controller = controller;
    this[kState] = { controller: this.#controller };
    if (typeof this.#sink.start === 'function') {
      try {
        this.#startPromise = PromiseResolve(this.#sink.start(this.#controller));
      } catch (err) {
        this.#startPromise = PromiseReject(err);
      }
      this.#startPromise.catch((err) => {
        this.#error(err);
      });
    } else {
      this.#startPromise = PromiseResolve(undefined);
    }
  }

  get locked(): boolean {
    return this.#writer !== null;
  }

  #desiredSize(): number | null {
    if (this.#state === 'errored') return null;
    if (this.#state === 'closed') return 0;
    return this.#highWaterMark;
  }

  #attachWriter(writer: WritableStreamDefaultWriter<W>, closed: Deferred<undefined>): void {
    this.#writer = writer;
    this.#writerClosed = closed;
    if (this.#state === 'closed') {
      closed.resolve(undefined);
    } else if (this.#state === 'errored') {
      closed.reject(this.#storedError);
      closed.promise.catch(() => {});
    }
  }

  #releaseWriter(writer: WritableStreamDefaultWriter<W>): void {
    if (this.#writer !== writer) return;
    this.#writer = null;
    this.#writerClosed = null;
  }

  #error(e?: unknown): void {
    if (this.#state !== 'writable') return;
    this.#state = 'errored';
    this.#storedError = e;
    abortWritableController(this.#controller, e);
    if (this.#writerClosed) {
      this.#writerClosed.reject(e);
      this.#writerClosed.promise.catch(() => {});
    }
  }

  #close(): Promise<undefined> {
    if (this.#state === 'errored') {
      return PromiseReject(this.#storedError);
    }
    if (this.#state === 'closed') {
      return PromiseReject(new TypeError('WritableStream is already closed'));
    }
    const p = this.#writeChain.then(() => this.#startPromise).then(() => {
      if (this.#state === 'errored') throw this.#storedError;
      if (typeof this.#sink.close === 'function') {
        return this.#sink.close();
      }
      return undefined;
    }).then(
      () => {
        this.#state = 'closed';
        this.#writerClosed?.resolve(undefined);
        return undefined;
      },
      (err) => {
        this.#error(err);
        throw err;
      },
    );
    this.#writeChain = p.catch(() => {});
    return p;
  }

  #abort(reason?: unknown): Promise<undefined> {
    if (this.#state === 'closed') {
      return PromiseResolve(undefined);
    }
    if (this.#state === 'errored') {
      return PromiseReject(this.#storedError);
    }
    this.#state = 'errored';
    this.#storedError = reason;
    abortWritableController(this.#controller, reason);
    if (this.#writerClosed) {
      this.#writerClosed.reject(reason);
      this.#writerClosed.promise.catch(() => {});
    }
    if (typeof this.#sink.abort === 'function') {
      try {
        return PromiseResolve(this.#sink.abort(reason)).then(() => undefined);
      } catch (err) {
        return PromiseReject(err);
      }
    }
    return PromiseResolve(undefined);
  }

  abort(reason: unknown = undefined): Promise<undefined> {
    if (this.locked) {
      return PromiseReject(new TypeError('Cannot abort a locked WritableStream'));
    }
    return this.#abort(reason);
  }

  close(): Promise<undefined> {
    if (this.locked) {
      return PromiseReject(new TypeError('Cannot close a locked WritableStream'));
    }
    return this.#close();
  }

  getWriter(): WritableStreamDefaultWriter<W> {
    return new WritableStreamDefaultWriter<W>(this);
  }

  get [kErrored](): unknown {
    return this.#state === 'errored' ? this.#storedError : null;
  }

  get [kWritable](): boolean {
    return this.#state === 'writable';
  }

  get [kClosedPromise](): Promise<undefined> | undefined {
    return this.#writerClosed?.promise;
  }

  [kControllerError](error: unknown): void {
    this.#error(error);
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'WritableStream', depth, options, {
      locked: this.locked,
      state: this.#state,
    }) as string | this;
  }

  static {
    writableWrite = (stream, chunk) => {
      if (stream.#state === 'errored') {
        return PromiseReject(stream.#storedError);
      }
      if (stream.#state === 'closed') {
        return PromiseReject(new TypeError('WritableStream is closed'));
      }
      const p = stream.#writeChain.then(() => stream.#startPromise).then(() => {
        if (stream.#state === 'errored') throw stream.#storedError;
        if (typeof stream.#sink.write === 'function') {
          return stream.#sink.write(chunk, stream.#controller);
        }
        return undefined;
      }).then(
        () => undefined,
        (err) => {
          stream.#error(err);
          throw err;
        },
      );
      stream.#writeChain = p.catch(() => {});
      return p;
    };
    writableClose = (stream) => stream.#close();
    writableAbort = (stream, reason) => stream.#abort(reason);
    writableError = (stream, error) => { stream.#error(error); };
    writableDesiredSize = (stream) => stream.#desiredSize();
    writableAttach = (stream, writer, closed) => {
      stream.#attachWriter(writer as WritableStreamDefaultWriter<unknown>, closed);
    };
    writableRelease = (stream, writer) => {
      stream.#releaseWriter(writer as WritableStreamDefaultWriter<unknown>);
    };
  }
}

ObjectDefineProperty(WritableStream.prototype, SymbolToStringTag, {
  __proto__: null,
  value: 'WritableStream',
  writable: false,
  enumerable: false,
  configurable: true,
});

// ---------------------------------------------------------------------------
// TransformStream
// ---------------------------------------------------------------------------

export interface Transformer<I = unknown, O = unknown> {
  start?: (controller: TransformStreamDefaultController<O>) => unknown;
  transform?: (chunk: I, controller: TransformStreamDefaultController<O>) => unknown;
  flush?: (controller: TransformStreamDefaultController<O>) => unknown;
  cancel?: (reason?: unknown) => unknown;
}

let bindTransformController: (
  controller: TransformStreamDefaultController<unknown>,
  readableController: ReadableStreamDefaultController<unknown>,
  onError: (e?: unknown) => void,
) => void;

export class TransformStreamDefaultController<O = unknown> {
  #readableController: ReadableStreamDefaultController<O> | null = null;
  #onError: ((e?: unknown) => void) | null = null;

  constructor(token: unknown = undefined) {
    if (token !== kConstruct) throw new ERR_ILLEGAL_CONSTRUCTOR();
  }

  get desiredSize(): number | null {
    return this.#readableController === null ? null : this.#readableController.desiredSize;
  }

  enqueue(chunk: O = undefined as O): void {
    if (this.#readableController === null) throw new ERR_INVALID_STATE('Controller is already closed or errored');
    this.#readableController.enqueue(chunk);
  }

  error(reason: unknown = undefined): void {
    if (this.#onError !== null) this.#onError(reason);
  }

  terminate(): void {
    if (this.#readableController !== null) this.#readableController.close();
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'TransformStreamDefaultController', depth, options, {
      desiredSize: this.desiredSize,
    }) as string | this;
  }

  static {
    bindTransformController = (
      controller: TransformStreamDefaultController<unknown>,
      readableController: ReadableStreamDefaultController<unknown>,
      onError: (e?: unknown) => void,
    ): void => {
      controller.#readableController = readableController;
      controller.#onError = onError;
    };
  }
}

export class TransformStream<I = unknown, O = unknown> {
  #readable: ReadableStream<O>;
  #writable: WritableStream<I>;

  constructor(
    transformer: Transformer<I, O> = {},
    writableStrategy?: QueuingStrategy<I>,
    readableStrategy?: QueuingStrategy<O>,
  ) {
    if (transformer !== null && typeof transformer !== 'object') {
      throw new ERR_INVALID_ARG_TYPE('transformer', 'Object', transformer);
    }
    const tr = transformer ?? {};
    let readableController!: ReadableStreamDefaultController<O>;
    let writableController!: WritableStreamDefaultController;
    let transformController!: TransformStreamDefaultController<O>;

    this.#readable = new ReadableStream<O>(
      {
        start(c) {
          readableController = c as ReadableStreamDefaultController<O>;
        },
        cancel(reason) {
          if (typeof tr.cancel === 'function') {
            return tr.cancel(reason);
          }
          writableController?.error(reason);
          return undefined;
        },
      },
      readableStrategy,
    );

    this.#writable = new WritableStream<I>(
      {
        start(c) {
          writableController = c;
          const created = new TransformStreamDefaultController<O>(kConstruct);
          bindTransformController(
            created as TransformStreamDefaultController<unknown>,
            readableController as ReadableStreamDefaultController<unknown>,
            (err) => {
              readableController.error(err);
              writableController.error(err);
            },
          );
          transformController = created;
          if (typeof tr.start === 'function') {
            return tr.start(transformController);
          }
          return undefined;
        },
        async write(chunk) {
          if (typeof tr.transform === 'function') {
            await tr.transform(chunk, transformController);
          } else {
            transformController.enqueue(chunk as unknown as O);
          }
        },
        async close() {
          if (typeof tr.flush === 'function') {
            await tr.flush(transformController);
          }
          readableController.close();
        },
        abort(reason) {
          readableController.error(reason);
        },
      },
      writableStrategy,
    );
  }

  get readable(): ReadableStream<O> {
    return this.#readable;
  }

  get writable(): WritableStream<I> {
    return this.#writable;
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'TransformStream', depth, options, {
      readable: this.#readable,
      writable: this.#writable,
    }) as string | this;
  }
}

ObjectDefineProperty(TransformStream.prototype, SymbolToStringTag, {
  __proto__: null,
  value: 'TransformStream',
  writable: false,
  enumerable: false,
  configurable: true,
});

// ---------------------------------------------------------------------------
// TextEncoderStream & TextDecoderStream
// ---------------------------------------------------------------------------

export class TextEncoderStream {
  #encoder: TextEncoder;
  #transform: TransformStream<string, Uint8Array>;

  constructor() {
    this.#encoder = new TextEncoder();
    const enc = this.#encoder;
    this.#transform = new TransformStream<string, Uint8Array>({
      transform(chunk, controller) {
        const encoded = enc.encode(String(chunk));
        if (encoded.byteLength > 0) {
          controller.enqueue(encoded);
        }
      },
    });
  }

  get encoding(): string {
    return this.#encoder.encoding;
  }

  get readable(): ReadableStream<Uint8Array> {
    return this.#transform.readable;
  }

  get writable(): WritableStream<string> {
    return this.#transform.writable;
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'TextEncoderStream', depth, options, {
      encoding: this.encoding,
      readable: this.readable,
      writable: this.writable,
    }) as string | this;
  }
}

export class TextDecoderStream {
  #decoder: TextDecoder;
  #transform: TransformStream<ArrayBufferView | ArrayBuffer, string>;

  constructor(label = 'utf-8', options?: { fatal?: boolean; ignoreBOM?: boolean }) {
    this.#decoder = new TextDecoder(label, options);
    const dec = this.#decoder;
    this.#transform = new TransformStream<ArrayBufferView | ArrayBuffer, string>({
      transform(chunk, controller) {
        const text = dec.decode(chunk, { stream: true });
        if (text.length > 0) {
          controller.enqueue(text);
        }
      },
      flush(controller) {
        const text = dec.decode();
        if (text.length > 0) {
          controller.enqueue(text);
        }
      },
    });
  }

  get encoding(): string {
    return this.#decoder.encoding;
  }

  get fatal(): boolean {
    return this.#decoder.fatal;
  }

  get ignoreBOM(): boolean {
    return this.#decoder.ignoreBOM;
  }

  get readable(): ReadableStream<string> {
    return this.#transform.readable;
  }

  get writable(): WritableStream<ArrayBufferView | ArrayBuffer> {
    return this.#transform.writable;
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'TextDecoderStream', depth, options, {
      encoding: this.encoding,
      fatal: this.fatal,
      ignoreBOM: this.ignoreBOM,
      readable: this.readable,
      writable: this.writable,
    }) as string | this;
  }
}

// ---------------------------------------------------------------------------
// CompressionStream & DecompressionStream
// ---------------------------------------------------------------------------

type CompressionFormat = 'gzip' | 'deflate' | 'deflate-raw' | 'brotli';

function createZlibTransform(format: unknown, compress: boolean): TransformStream<ArrayBufferView | ArrayBuffer, Uint8Array> {
  let streamFactory: () => ReturnType<typeof createGzip>;
  switch (format) {
    case 'gzip':
      streamFactory = compress ? createGzip : createGunzip;
      break;
    case 'deflate':
      streamFactory = compress ? createDeflate : createInflate;
      break;
    case 'deflate-raw':
      streamFactory = compress ? createDeflateRaw : createInflateRaw;
      break;
    case 'brotli':
      streamFactory = compress ? createBrotliCompress : createBrotliDecompress;
      break;
    default:
      throw new ERR_INVALID_ARG_VALUE('format', format);
  }
  const chunks: Buffer[] = [];
  return new TransformStream<ArrayBufferView | ArrayBuffer, Uint8Array>({
    transform(chunk) {
      if (ArrayBuffer.isView(chunk)) {
        ArrayPrototypePush(chunks, Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength));
      } else if (chunk instanceof ArrayBuffer) {
        ArrayPrototypePush(chunks, Buffer.from(chunk));
      } else {
        throw new ERR_INVALID_ARG_TYPE('chunk', ['ArrayBuffer', 'ArrayBufferView'], chunk);
      }
    },
    flush(controller) {
      const input = Buffer.concat(chunks);
      const z = streamFactory();
      return new Promise<void>((resolve, reject) => {
        const out: Buffer[] = [];
        z.on('data', (d: Buffer) => {
          ArrayPrototypePush(out, d);
        });
        z.on('error', reject);
        z.on('end', () => {
          const combined = Buffer.concat(out);
          if (combined.byteLength > 0) {
            controller.enqueue(new Uint8Array(combined.buffer, combined.byteOffset, combined.byteLength));
          }
          resolve();
        });
        z.end(input);
      });
    },
  });
}

export class CompressionStream {
  #transform: TransformStream<ArrayBufferView | ArrayBuffer, Uint8Array>;

  constructor(format: CompressionFormat) {
    this.#transform = createZlibTransform(format, true);
  }

  get readable(): ReadableStream<Uint8Array> {
    return this.#transform.readable;
  }

  get writable(): WritableStream<ArrayBufferView | ArrayBuffer> {
    return this.#transform.writable;
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'CompressionStream', depth, options, {
      readable: this.readable,
      writable: this.writable,
    }) as string | this;
  }
}

export class DecompressionStream {
  #transform: TransformStream<ArrayBufferView | ArrayBuffer, Uint8Array>;

  constructor(format: CompressionFormat) {
    this.#transform = createZlibTransform(format, false);
  }

  get readable(): ReadableStream<Uint8Array> {
    return this.#transform.readable;
  }

  get writable(): WritableStream<ArrayBufferView | ArrayBuffer> {
    return this.#transform.writable;
  }

  [customInspectSymbol](depth: number, options: InspectOptionsStylized): string | this {
    return inspectStream(this, 'DecompressionStream', depth, options, {
      readable: this.readable,
      writable: this.writable,
    }) as string | this;
  }
}

export function readableStreamCancel<R>(stream: ReadableStream<R>, reason: unknown = undefined): Promise<undefined> {
  return readableCancel(stream as ReadableStream<unknown>, reason);
}

for (const [Ctor, tag] of [
  [ReadableStreamDefaultReader, 'ReadableStreamDefaultReader'],
  [ReadableStreamBYOBReader, 'ReadableStreamBYOBReader'],
  [ReadableStreamDefaultController, 'ReadableStreamDefaultController'],
  [ReadableByteStreamController, 'ReadableByteStreamController'],
  [ReadableStreamBYOBRequest, 'ReadableStreamBYOBRequest'],
  [WritableStreamDefaultWriter, 'WritableStreamDefaultWriter'],
  [WritableStreamDefaultController, 'WritableStreamDefaultController'],
  [TransformStreamDefaultController, 'TransformStreamDefaultController'],
  [ByteLengthQueuingStrategy, 'ByteLengthQueuingStrategy'],
  [CountQueuingStrategy, 'CountQueuingStrategy'],
  [CompressionStream, 'CompressionStream'],
  [DecompressionStream, 'DecompressionStream'],
] as const) {
  ObjectDefineProperty(Ctor.prototype, SymbolToStringTag, {
    __proto__: null,
    value: tag,
    writable: false,
    enumerable: false,
    configurable: true,
  });
}

makeEnumerable(ByteLengthQueuingStrategy.prototype, ['highWaterMark', 'size']);
makeEnumerable(CountQueuingStrategy.prototype, ['highWaterMark', 'size']);
makeEnumerable(ReadableStream, ['from']);
makeEnumerable(ReadableStream.prototype, ['cancel', 'getReader', 'locked', 'pipeThrough', 'pipeTo', 'tee', 'values']);
makeEnumerable(ReadableStreamDefaultReader.prototype, ['cancel', 'closed', 'read', 'releaseLock']);
makeEnumerable(ReadableStreamBYOBReader.prototype, ['cancel', 'closed', 'read', 'releaseLock']);
makeEnumerable(ReadableStreamDefaultController.prototype, ['close', 'desiredSize', 'enqueue', 'error']);
makeEnumerable(ReadableByteStreamController.prototype, ['byobRequest', 'close', 'desiredSize', 'enqueue', 'error']);
makeEnumerable(ReadableStreamBYOBRequest.prototype, ['respond', 'respondWithNewView', 'view']);
makeEnumerable(WritableStream.prototype, ['abort', 'close', 'getWriter', 'locked']);
makeEnumerable(WritableStreamDefaultWriter.prototype, ['abort', 'close', 'closed', 'desiredSize', 'ready', 'releaseLock', 'write']);
makeEnumerable(WritableStreamDefaultController.prototype, ['error', 'signal']);
makeEnumerable(TransformStream.prototype, ['readable', 'writable']);
makeEnumerable(TransformStreamDefaultController.prototype, ['desiredSize', 'enqueue', 'error', 'terminate']);
makeEnumerable(TextEncoderStream.prototype, ['encoding', 'readable', 'writable']);
makeEnumerable(TextDecoderStream.prototype, ['encoding', 'fatal', 'ignoreBOM', 'readable', 'writable']);
makeEnumerable(CompressionStream.prototype, ['readable', 'writable']);
makeEnumerable(DecompressionStream.prototype, ['readable', 'writable']);

const webStreams = {
  ReadableStream,
  ReadableStreamDefaultReader,
  ReadableStreamBYOBReader,
  ReadableStreamDefaultController,
  ReadableByteStreamController,
  ReadableStreamBYOBRequest,
  WritableStream,
  WritableStreamDefaultWriter,
  WritableStreamDefaultController,
  TransformStream,
  TransformStreamDefaultController,
  ByteLengthQueuingStrategy,
  CountQueuingStrategy,
  TextEncoderStream,
  TextDecoderStream,
  CompressionStream,
  DecompressionStream,
};

export default webStreams;
export { webStreams as 'module.exports' };
