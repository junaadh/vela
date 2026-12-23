// WHATWG Streams Standard implementation for Vela (`node:stream/web`).

import { makeEnumerable } from 'node:internal/util';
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
  Error,
  MathMax,
  Number,
  NumberIsNaN,
  ObjectDefineProperty,
  Promise,
  PromiseReject,
  PromiseResolve,
  ReflectGet,
  SymbolAsyncIterator,
  SymbolIterator,
  SymbolToStringTag,
  TypeError,
  Uint8Array,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_STATE,
  ERR_MISSING_ARGS,
} = codes;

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
  #view: ArrayBufferView | null;
  #respondFn: (bytesWritten: number) => void;

  constructor(view: ArrayBufferView, respondFn: (bytesWritten: number) => void) {
    this.#view = view;
    this.#respondFn = respondFn;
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
    this.#respondFn(n);
  }

  respondWithNewView(view: ArrayBufferView): void {
    if (this.#view === null) {
      throw new TypeError('BYOB request has already been responded to');
    }
    if (!ArrayBuffer.isView(view)) {
      throw new TypeError('view must be an ArrayBufferView');
    }
    this.#view = null;
    this.#respondFn(view.byteLength);
  }
}

export class ReadableStreamDefaultController<R = unknown> {
  #stream: ReadableStream<R>;

  constructor(stream: ReadableStream<R>) {
    this.#stream = stream;
  }

  get desiredSize(): number | null {
    return this.#stream._desiredSize();
  }

  enqueue(chunk: R): void {
    this.#stream._enqueue(chunk);
  }

  close(): void {
    this.#stream._close();
  }

  error(e?: unknown): void {
    this.#stream._error(e);
  }
}

export class ReadableByteStreamController {
  #stream: ReadableStream<Uint8Array>;
  #byobRequest: ReadableStreamBYOBRequest | null = null;

  constructor(stream: ReadableStream<Uint8Array>) {
    this.#stream = stream;
  }

  get desiredSize(): number | null {
    return this.#stream._desiredSize();
  }

  get byobRequest(): ReadableStreamBYOBRequest | null {
    return this.#byobRequest;
  }

  _setByobRequest(req: ReadableStreamBYOBRequest | null): void {
    this.#byobRequest = req;
  }

  enqueue(chunk: ArrayBufferView): void {
    if (!ArrayBuffer.isView(chunk)) {
      throw new TypeError('chunk must be an ArrayBufferView');
    }
    if (isSharedArrayBuffer(chunk.buffer)) {
      throw new ERR_INVALID_ARG_VALUE('chunk', chunk, 'must not be backed by a SharedArrayBuffer');
    }
    const bytes = new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength);
    this.#stream._enqueue(bytes);
  }

  close(): void {
    this.#stream._close();
  }

  error(e?: unknown): void {
    this.#stream._error(e);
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
    stream._attachReader(this, this.#closed);
  }

  get closed(): Promise<undefined> {
    return this.#closed.promise;
  }

  read(): Promise<ReadResult<R>> {
    if (this.#stream === null) {
      return PromiseReject(new TypeError('Reader has been released'));
    }
    return this.#stream._read();
  }

  cancel(reason?: unknown): Promise<undefined> {
    if (this.#stream === null) {
      return PromiseReject(new TypeError('Reader has been released'));
    }
    return this.#stream._cancel(reason);
  }

  releaseLock(): void {
    if (this.#stream === null) return;
    const stream = this.#stream;
    this.#stream = null;
    stream._releaseReader(this);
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
    if (!stream._isByteStream()) {
      throw new TypeError('Cannot use BYOB reader with non-byte ReadableStream');
    }
    this.#stream = stream;
    this.#closed = createDeferred<undefined>();
    stream._attachReader(this, this.#closed);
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
    return this.#stream._read().then((res) => {
      if (res.done || res.value === undefined) {
        const empty = new Uint8Array(view.buffer, view.byteOffset, 0);
        return { value: empty as unknown as T, done: true };
      }
      const src = res.value;
      const dst = new Uint8Array(view.buffer, view.byteOffset, view.byteLength);
      const copyLen = src.byteLength < dst.byteLength ? src.byteLength : dst.byteLength;
      dst.set(src.subarray(0, copyLen), 0);
      if (copyLen < src.byteLength) {
        this.#stream?._unshift(src.subarray(copyLen));
      }
      const out = new Uint8Array(view.buffer, view.byteOffset, copyLen);
      return { value: out as unknown as T, done: false };
    });
  }

  cancel(reason?: unknown): Promise<undefined> {
    if (this.#stream === null) {
      return PromiseReject(new TypeError('Reader has been released'));
    }
    return this.#stream._cancel(reason);
  }

  releaseLock(): void {
    if (this.#stream === null) return;
    const stream = this.#stream;
    this.#stream = null;
    stream._releaseReader(this);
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
      this.#controller = new ReadableByteStreamController(this as unknown as ReadableStream<Uint8Array>);
    } else if (source.type !== undefined) {
      throw new RangeError(`Invalid stream type: ${String(source.type)}`);
    } else {
      this.#highWaterMark = extractHighWaterMark(strategy, 1);
      this.#sizeFn = strategy?.size;
      this.#controller = new ReadableStreamDefaultController<R>(this);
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
            this._error(err);
          },
        );
      } catch (err) {
        this._error(err);
      }
    } else {
      this.#started = true;
      this.#callPullIfNeeded();
    }
  }

  get locked(): boolean {
    return this.#reader !== null;
  }

  _isByteStream(): boolean {
    return this.#isBytes;
  }

  _desiredSize(): number | null {
    if (this.#state === 'errored') return null;
    if (this.#state === 'closed') return 0;
    return this.#highWaterMark - this.#queueTotalSize;
  }

  _attachReader(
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

  _releaseReader(reader: ReadableStreamDefaultReader<R> | ReadableStreamBYOBReader): void {
    if (this.#reader !== reader) return;
    while (this.#readRequests.length > 0) {
      const req = ArrayPrototypeShift(this.#readRequests)!;
      req.reject(new TypeError('Reader lock released'));
    }
    this.#reader = null;
    this.#readerClosed = null;
  }

  _unshift(chunk: R): void {
    const size = this.#computeSize(chunk);
    this.#queue.unshift({ value: chunk, size });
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

  _enqueue(chunk: R): void {
    if (this.#state !== 'readable' || this.#closeRequested) {
      throw new ERR_INVALID_STATE('Controller is already closed or errored');
    }
    if (this.#readRequests.length > 0) {
      const req = ArrayPrototypeShift(this.#readRequests)!;
      req.resolve({ value: chunk, done: false });
    } else {
      let size: number;
      try {
        size = this.#computeSize(chunk);
      } catch (err) {
        this._error(err);
        throw err;
      }
      ArrayPrototypePush(this.#queue, { value: chunk, size });
      this.#queueTotalSize += size;
    }
    this.#callPullIfNeeded();
  }

  _close(): void {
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
      req.resolve({ value: undefined, done: true });
    }
    this.#readerClosed?.resolve(undefined);
  }

  _error(e?: unknown): void {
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
    const desired = this._desiredSize();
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
          this._error(err);
        },
      );
    } catch (err) {
      this.#pulling = false;
      this._error(err);
    }
  }

  _read(): Promise<ReadResult<R>> {
    this.#disturbed = true;
    if (this.#queue.length > 0) {
      const entry = ArrayPrototypeShift(this.#queue)!;
      this.#queueTotalSize = MathMax(0, this.#queueTotalSize - entry.size);
      if (this.#closeRequested && this.#queue.length === 0) {
        this.#finishClose();
      } else {
        this.#callPullIfNeeded();
      }
      return PromiseResolve({ value: entry.value, done: false });
    }
    if (this.#state === 'closed') {
      return PromiseResolve({ value: undefined, done: true });
    }
    if (this.#state === 'errored') {
      return PromiseReject(this.#storedError);
    }
    const req = createDeferred<ReadResult<R>>();
    ArrayPrototypePush(this.#readRequests, req);
    this.#callPullIfNeeded();
    return req.promise;
  }

  _cancel(reason?: unknown): Promise<undefined> {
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

  cancel(reason?: unknown): Promise<undefined> {
    if (this.locked) {
      return PromiseReject(new TypeError('Cannot cancel a locked ReadableStream'));
    }
    return this._cancel(reason);
  }

  getReader(): ReadableStreamDefaultReader<R>;
  getReader(options: { mode: 'byob' }): ReadableStreamBYOBReader;
  getReader(options?: { mode?: 'byob' }): ReadableStreamDefaultReader<R> | ReadableStreamBYOBReader;
  getReader(options?: { mode?: 'byob' }): ReadableStreamDefaultReader<R> | ReadableStreamBYOBReader {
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
    options?: PipeOptions,
  ): ReadableStream<T> {
    if (transform === null || typeof transform !== 'object') {
      throw new ERR_INVALID_ARG_TYPE('transform', 'Object', transform);
    }
    const { writable, readable } = transform;
    this.pipeTo(writable, options).catch(() => {});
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

  async *values(options: { preventCancel?: boolean } = {}): AsyncGenerator<R, void, unknown> {
    const reader = this.getReader();
    try {
      while (true) {
        const { value, done } = await reader.read();
        if (done) return;
        yield value as R;
      }
    } finally {
      if (!options.preventCancel) {
        await reader.cancel().catch(() => {});
      }
      reader.releaseLock();
    }
  }

  [SymbolAsyncIterator](options?: { preventCancel?: boolean }): AsyncGenerator<R, void, unknown> {
    return this.values(options);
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

  // Track disturbed state for Node adapters
  get _disturbed(): boolean {
    return this.#disturbed;
  }
}

ObjectDefineProperty(ReadableStream.prototype, SymbolToStringTag, {
  __proto__: null,
  value: 'ReadableStream',
  writable: false,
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

export class WritableStreamDefaultController {
  #stream: WritableStream<unknown>;
  #abortController: AbortController;

  constructor(stream: WritableStream<unknown>) {
    this.#stream = stream;
    this.#abortController = new AbortController();
  }

  get signal(): AbortSignal {
    return this.#abortController.signal;
  }

  _abortSignal(reason?: unknown): void {
    if (!this.#abortController.signal.aborted) {
      this.#abortController.abort(reason);
    }
  }

  error(e?: unknown): void {
    this.#stream._error(e);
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
    stream._attachWriter(this, this.#closed);
  }

  get closed(): Promise<undefined> {
    return this.#closed.promise;
  }

  get ready(): Promise<undefined> {
    return this.#ready.promise;
  }

  get desiredSize(): number | null {
    if (this.#stream === null) {
      throw new TypeError('Writer has been released');
    }
    return this.#stream._desiredSize();
  }

  write(chunk: W): Promise<undefined> {
    if (this.#stream === null) {
      return PromiseReject(new TypeError('Writer has been released'));
    }
    return this.#stream._write(chunk);
  }

  close(): Promise<undefined> {
    if (this.#stream === null) {
      return PromiseReject(new TypeError('Writer has been released'));
    }
    return this.#stream._close();
  }

  abort(reason?: unknown): Promise<undefined> {
    if (this.#stream === null) {
      return PromiseReject(new TypeError('Writer has been released'));
    }
    return this.#stream._abort(reason);
  }

  releaseLock(): void {
    if (this.#stream === null) return;
    const stream = this.#stream;
    this.#stream = null;
    stream._releaseWriter(this);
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
    this.#controller = new WritableStreamDefaultController(this as unknown as WritableStream<unknown>);
    this[kState] = { controller: this.#controller };
    if (typeof this.#sink.start === 'function') {
      try {
        this.#startPromise = PromiseResolve(this.#sink.start(this.#controller));
      } catch (err) {
        this.#startPromise = PromiseReject(err);
      }
      this.#startPromise.catch((err) => {
        this._error(err);
      });
    } else {
      this.#startPromise = PromiseResolve(undefined);
    }
  }

  get locked(): boolean {
    return this.#writer !== null;
  }

  _desiredSize(): number | null {
    if (this.#state === 'errored') return null;
    if (this.#state === 'closed') return 0;
    return this.#highWaterMark;
  }

  _attachWriter(writer: WritableStreamDefaultWriter<W>, closed: Deferred<undefined>): void {
    this.#writer = writer;
    this.#writerClosed = closed;
    if (this.#state === 'closed') {
      closed.resolve(undefined);
    } else if (this.#state === 'errored') {
      closed.reject(this.#storedError);
      closed.promise.catch(() => {});
    }
  }

  _releaseWriter(writer: WritableStreamDefaultWriter<W>): void {
    if (this.#writer !== writer) return;
    this.#writer = null;
    this.#writerClosed = null;
  }

  _error(e?: unknown): void {
    if (this.#state !== 'writable') return;
    this.#state = 'errored';
    this.#storedError = e;
    this.#controller._abortSignal(e);
    if (this.#writerClosed) {
      this.#writerClosed.reject(e);
      this.#writerClosed.promise.catch(() => {});
    }
  }

  _write(chunk: W): Promise<undefined> {
    if (this.#state === 'errored') {
      return PromiseReject(this.#storedError);
    }
    if (this.#state === 'closed') {
      return PromiseReject(new TypeError('WritableStream is closed'));
    }
    const p = this.#writeChain.then(() => this.#startPromise).then(() => {
      if (this.#state === 'errored') throw this.#storedError;
      if (typeof this.#sink.write === 'function') {
        return this.#sink.write(chunk, this.#controller);
      }
      return undefined;
    }).then(
      () => undefined,
      (err) => {
        this._error(err);
        throw err;
      },
    );
    this.#writeChain = p.catch(() => {});
    return p;
  }

  _close(): Promise<undefined> {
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
        this._error(err);
        throw err;
      },
    );
    this.#writeChain = p.catch(() => {});
    return p;
  }

  _abort(reason?: unknown): Promise<undefined> {
    if (this.#state === 'closed') {
      return PromiseResolve(undefined);
    }
    if (this.#state === 'errored') {
      return PromiseReject(this.#storedError);
    }
    this.#state = 'errored';
    this.#storedError = reason;
    this.#controller._abortSignal(reason);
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

  abort(reason?: unknown): Promise<undefined> {
    if (this.locked) {
      return PromiseReject(new TypeError('Cannot abort a locked WritableStream'));
    }
    return this._abort(reason);
  }

  close(): Promise<undefined> {
    if (this.locked) {
      return PromiseReject(new TypeError('Cannot close a locked WritableStream'));
    }
    return this._close();
  }

  getWriter(): WritableStreamDefaultWriter<W> {
    return new WritableStreamDefaultWriter<W>(this);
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

export class TransformStreamDefaultController<O = unknown> {
  #readableController: ReadableStreamDefaultController<O>;
  #onError: (e?: unknown) => void;

  constructor(readableController: ReadableStreamDefaultController<O>, onError: (e?: unknown) => void) {
    this.#readableController = readableController;
    this.#onError = onError;
  }

  get desiredSize(): number | null {
    return this.#readableController.desiredSize;
  }

  enqueue(chunk: O): void {
    this.#readableController.enqueue(chunk);
  }

  error(reason?: unknown): void {
    this.#onError(reason);
  }

  terminate(): void {
    this.#readableController.close();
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
          transformController = new TransformStreamDefaultController<O>(readableController, (err) => {
            readableController.error(err);
            writableController.error(err);
          });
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
}

export function readableStreamCancel<R>(stream: ReadableStream<R>, reason?: unknown): Promise<undefined> {
  return stream._cancel(reason);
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
