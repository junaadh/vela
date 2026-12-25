// Ported from Node.js v26.12.1, lib/internal/streams/iter/broadcast.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

// New Streams API - Broadcast
//
// Push-model multi-consumer streaming. A single writer can push data to
// multiple consumers. Each consumer has an independent cursor into a
// shared buffer.

const {
  ArrayIsArray,
  ArrayPrototypePush,
  ArrayPrototypeShift,
  FunctionPrototypeCall,
  ObjectSetPrototypeOf,
  PromisePrototypeThen,
  PromiseReject,
  PromiseResolve,
  PromiseWithResolvers,
  SafePromisePrototypeFinally,
  SafePromiseRace,
  SafeSet,
  Symbol,
} = primordials;
// A unique symbol keeps its type only in a binding that declares it.
const SymbolAsyncDispose: typeof globalThis.Symbol.asyncDispose = primordials.SymbolAsyncDispose;
const SymbolAsyncIterator: typeof globalThis.Symbol.asyncIterator = primordials.SymbolAsyncIterator;
const SymbolDispose: typeof globalThis.Symbol.dispose = primordials.SymbolDispose;

import { lazyDOMException } from 'node:internal/util';
import {
  AbortController,
  abortSignal,
  type AbortSignal,
} from 'node:internal/abort_controller';

const { markPromiseAsHandled } = internalBinding('util');

import { codes } from 'node:internal/errors';
const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_RETURN_VALUE,
  ERR_INVALID_STATE,
} = codes;

import {
  broadcastProtocol,
  drainableProtocol,
  type AsyncBatches,
  type Batch,
  type BackpressurePolicy,
  type Deferred,
  type SourceResult,
  type SyncBatches,
  type Writer,
  type WriterChunk,
} from 'node:internal/streams/iter/types';

import { from, isAsyncIterable, isSyncIterable } from 'node:internal/streams/iter/from';

import { pullWithConsumerCleanup } from 'node:internal/streams/iter/pull';

import {
  kMultiConsumerDefaultBudget,
  kResolvedPromise,
  convertChunks,
  createBatchEntry,
  getProtocolMethod,
  getWriterSignal,
  getMinCursor,
  onSignalAbort,
  parsePullArgs,
  toWriterUint8Array,
  validateBatchEntry,
  yieldAbortable,
  validateBudget,
  type BatchEntry,
} from 'node:internal/streams/iter/utils';
import {
  converters,
  type BroadcastOptions,
  type WriteOptions,
} from 'node:internal/streams/iter/webidl';

import { RingBuffer } from 'node:internal/streams/iter/ringbuffer';

const kCancelWriter: unique symbol = Symbol('kCancelWriter') as typeof kCancelWriter;
const kWrite: unique symbol = Symbol('kWrite') as typeof kWrite;
const kEnd: unique symbol = Symbol('kEnd') as typeof kEnd;
const kAbort: unique symbol = Symbol('kAbort') as typeof kAbort;
const kCanWrite: unique symbol = Symbol('kCanWrite') as typeof kCanWrite;
const kOnBufferDrained: unique symbol = Symbol('kOnBufferDrained') as typeof kOnBufferDrained;
const kOnEndDrained: unique symbol = Symbol('kOnEndDrained') as typeof kOnEndDrained;
const kOnCancel: unique symbol = Symbol('kOnCancel') as typeof kOnCancel;
const kPendingWriteRemoved: unique symbol = Symbol('kPendingWriteRemoved') as typeof kPendingWriteRemoved;
const kNoBroadcastError: unique symbol = Symbol('kNoBroadcastError') as typeof kNoBroadcastError;
const kSetFactorySignal: unique symbol = Symbol('kSetFactorySignal') as typeof kSetFactorySignal;

function raceEndWithSignal(promise: Promise<number>, signal: AbortSignal | undefined): Promise<number> {
  if (!signal) return promise;

  const { promise: aborted, reject } = PromiseWithResolvers<never>();
  const onAbort = () => reject(signal.reason);
  signal.addEventListener('abort', onAbort, { __proto__: null, once: true });
  if (signal.aborted) onAbort();

  return SafePromisePrototypeFinally(
    SafePromiseRace([promise, aborted]),
    () => signal.removeEventListener('abort', onAbort),
  );
}

// =============================================================================
// Broadcast Implementation
// =============================================================================

type WriterState = 'open' | 'closing' | 'closed' | 'errored';

interface BufferOptions {
  __proto__?: null;
  budget: number;
  backpressure: BackpressurePolicy;
  signal: AbortSignal | undefined;
}

/** A consumer's place in the buffer, and the reads it waits for. */
interface Consumer {
  cursor: number;
  resolve: ((result: SourceResult<Batch>) => void) | null;
  reject: ((reason?: unknown) => void) | null;
  pending: Deferred<SourceResult<Batch>>[];
  detached: boolean;
  error: unknown;
}

/** A write that waits for the buffer to have room. */
interface PendingWrite extends Deferred<void> {
  batch: BatchEntry | null;
}

/** What broadcast() gives. */
interface BroadcastPair {
  __proto__?: null;
  writer: BroadcastWriter;
  broadcast: BroadcastImpl;
}

class BroadcastImpl {
  #buffer = new RingBuffer<BatchEntry>();
  #bufferStart = 0;
  #consumers = new SafeSet<Consumer>();
  #waiters: Set<Consumer> = new SafeSet<Consumer>();  // Consumers with pending resolve
  #ended = false;
  #error: unknown;
  #errored = false;
  #cancelled = false;
  #options: BufferOptions;
  #writer: BroadcastWriter | null = null;
  #cachedMinCursor = 0;
  #cachedMinCursorConsumers = 0;
  #abortHandler: (() => void) | undefined;
  /** Cumulative byte size of buffered entries */
  #bufferedBytes = 0;

  declare [kOnBufferDrained]: (() => void) | null;
  declare [kOnEndDrained]: (() => void) | null;
  declare [kOnCancel]: ((reason: unknown) => void) | null;

  constructor(options: BufferOptions) {
    this.#options = options;
    this[kOnBufferDrained] = null;
    this[kOnEndDrained] = null;
    this[kOnCancel] = null;
  }

  setWriter(writer: BroadcastWriter): void {
    this.#writer = writer;
  }

  [kSetFactorySignal](signal: AbortSignal): void {
    this.#abortHandler = () => this.cancel(signal.reason);
    onSignalAbort(signal, this.#abortHandler);
  }

  get backpressurePolicy(): BackpressurePolicy {
    return this.#options.backpressure;
  }

  get consumerCount(): number {
    return this.#consumers.size;
  }

  push(...args: unknown[]): AsyncBatches {
    const parsed = parsePullArgs(args);
    const { transforms } = parsed;
    const options = converters.PullOptions(parsed.options, {
      __proto__: null,
      context: 'options',
    });
    const { signal } = options;

    // Avoid registering a consumer that the pre-aborted pipeline will never
    // read or detach.
    if (signal?.aborted) {
      return {
        __proto__: null,
        // eslint-disable-next-line require-yield
        async *[SymbolAsyncIterator]() {
          throw signal.reason;
        },
      };
    }

    const rawConsumer = this.#createRawConsumer();

    // When transforms are present, delegate to pull() which creates its
    // own internal AbortController that follows the external signal.
    // When no transforms, return rawConsumer directly (controller elided
    // per PULL-02 optimization -- no transforms means no signal recipient).
    if (transforms.length > 0 || signal) {
      return pullWithConsumerCleanup(rawConsumer, transforms, signal);
    }
    return rawConsumer;
  }

  #createRawConsumer(): AsyncBatches {
    const state: Consumer = ObjectSetPrototypeOf({
      // Start at the oldest buffered entry so late-joining consumers
      // can read data already in the buffer.
      cursor: this.#bufferStart,
      resolve: null,
      reject: null,
      pending: [],
      detached: false,
      error: kNoBroadcastError,
    } as Consumer, null);

    this.#consumers.add(state);
    if (this.#consumers.size === 1) {
      this.#cachedMinCursor = state.cursor;
      this.#cachedMinCursorConsumers = 1;
    } else if (state.cursor === this.#cachedMinCursor) {
      this.#cachedMinCursorConsumers++;
    } else {
      this.#recomputeMinCursor();
    }
    const self = this;

    const kDone = PromiseResolve<SourceResult<Batch>>(
      { __proto__: null, done: true, value: undefined });

    function detach(): void {
      state.detached = true;
      self.#waiters.delete(state);
      if (state.resolve) {
        state.resolve({ __proto__: null, done: true, value: undefined });
      }
      self.#resolvePendingDone(state);
      if (self.#deleteConsumer(state)) {
        self.#tryTrimBuffer();
      }
      self.#notifyEndDrained();
    }

    return {
      __proto__: null,
      [SymbolAsyncIterator]() {
        return {
          __proto__: null,
          next() {
            if (state.detached) {
              if (state.error !== kNoBroadcastError) {
                return PromiseReject(state.error);
              }
              return kDone;
            }

            const bufferIndex = state.cursor - self.#bufferStart;
            if (bufferIndex < self.#buffer.length) {
              const chunk = self.#readEntry(self.#buffer.get(bufferIndex)!);
              if (chunk === null) return PromiseReject(self.#error);
              const cursor = state.cursor;
              state.cursor++;
              if (cursor === self.#cachedMinCursor &&
                  --self.#cachedMinCursorConsumers === 0) {
                self.#tryTrimBuffer();
              }
              return PromiseResolve<SourceResult<Batch>>(
                { __proto__: null, done: false, value: chunk });
            }

            if (self.#errored) {
              state.detached = true;
              state.error = self.#error;
              self.#deleteConsumer(state);
              return PromiseReject(self.#error);
            }

            if (self.#ended || self.#cancelled) {
              detach();
              return kDone;
            }

            if (state.resolve) {
              const { promise, resolve, reject } = PromiseWithResolvers<SourceResult<Batch>>();
              ArrayPrototypePush(state.pending,
                                 { __proto__: null, resolve, reject });
              return promise;
            }

            const { promise, resolve, reject } = PromiseWithResolvers<SourceResult<Batch>>();
            state.resolve = resolve;
            state.reject = reject;
            self.#waiters.add(state);
            return promise;
          },

          return() {
            detach();
            return kDone;
          },

          throw() {
            detach();
            return kDone;
          },
        };
      },
    };
  }

  cancel(reason?: unknown): void {
    if (this.#cancelled) return;
    const hasReason = arguments.length > 0;
    this.#cancelled = true;
    this.#ended = true; // Prevents [kAbort]() from redundantly iterating consumers

    if (hasReason) {
      this.#error = reason;
      this.#errored = true;
    }

    // Reject pending writes on the writer so the pump doesn't hang
    this.#writer?.[kCancelWriter]();

    for (const consumer of this.#consumers) {
      if (consumer.resolve) {
        if (hasReason) {
          consumer.reject?.(reason);
        } else {
          consumer.resolve({ __proto__: null, done: true, value: undefined });
        }
        consumer.resolve = null;
        consumer.reject = null;
      }
      if (hasReason) {
        consumer.error = reason;
        this.#rejectPending(consumer, reason);
      } else {
        this.#resolvePendingDone(consumer);
      }
      consumer.detached = true;
    }
    this.#consumers.clear();
    this.#waiters.clear();
    this.#cachedMinCursorConsumers = 0;
    this.#cleanupFactorySignal();
    const onCancel = this[kOnCancel];
    this[kOnCancel] = null;
    onCancel?.(reason);
  }

  [SymbolDispose](): void {
    this.cancel();
  }

  // Methods accessed by BroadcastWriter via symbol keys

  [kWrite](entry: BatchEntry): boolean {
    if (this.#ended || this.#cancelled) return false;

    const batchSize = entry.byteLength;
    let droppedOldest = false;

    // Skip empty chunks -- zero-byte writes would accumulate infinitely
    // without ever triggering backpressure under a byte-budget model.
    if (batchSize === 0) return true;

    if (this.#bufferedBytes >= this.#options.budget) {
      switch (this.#options.backpressure) {
        case 'strict':
        case 'unbounded':
          return false;
        case 'drop-oldest':
          droppedOldest = true;
          while (this.#bufferedBytes >= this.#options.budget &&
                 this.#buffer.length > 0) {
            const evicted = this.#buffer.shift()!;
            this.#bufferedBytes -= evicted.byteLength;
            this.#bufferStart++;
          }
          for (const consumer of this.#consumers) {
            if (consumer.cursor < this.#bufferStart) {
              this.#deleteConsumerFromMin(consumer);
              consumer.cursor = this.#bufferStart;
            }
          }
          this.#recomputeMinCursor();
          break;
        case 'drop-newest':
          return true;
      }
    }

    this.#buffer.push(entry);
    this.#bufferedBytes += batchSize;
    this.#notifyConsumers();
    if (droppedOldest &&
        this.#bufferedBytes < this.#options.budget) {
      this[kOnBufferDrained]?.();
    }
    return true;
  }

  [kEnd](): void {
    if (this.#ended) return;
    this.#ended = true;

    for (const consumer of this.#consumers) {
      while (consumer.resolve) {
        const bufferIndex = consumer.cursor - this.#bufferStart;
        if (bufferIndex < this.#buffer.length) {
          const chunk = this.#readEntry(this.#buffer.get(bufferIndex)!);
          if (chunk === null) return;
          const cursor = consumer.cursor;
          consumer.cursor++;
          if (cursor === this.#cachedMinCursor &&
              --this.#cachedMinCursorConsumers === 0) {
            this.#tryTrimBuffer();
          }
          consumer.resolve({ __proto__: null, done: false, value: chunk });
        } else {
          consumer.resolve({ __proto__: null, done: true, value: undefined });
          this.#resolvePendingDone(consumer);
          consumer.detached = true;
        }
        consumer.resolve = null;
        consumer.reject = null;
        if (consumer.detached && this.#deleteConsumer(consumer)) {
          this.#tryTrimBuffer();
          break;
        }
      }
    }
    this.#waiters.clear();
    this.#notifyEndDrained();
  }

  [kAbort](reason: unknown): void {
    if (this.#errored) return;
    this.#errored = true;
    this.#error = reason;
    this.#ended = true;

    // Notify all waiting consumers and detach them
    for (const consumer of this.#consumers) {
      if (consumer.reject) {
        consumer.reject(reason);
        consumer.resolve = null;
        consumer.reject = null;
      }
      this.#rejectPending(consumer, reason);
      consumer.error = reason;
      consumer.detached = true;
    }
    this.#consumers.clear();
    this.#waiters.clear();
    this.#cachedMinCursorConsumers = 0;
    this.#cleanupFactorySignal();
  }

  /**
   * Check whether the slots buffer has capacity.
   * Returns null if ended/cancelled, true/false otherwise.
   * @returns {boolean | null}
   */
  [kCanWrite](): boolean | null {
    if (this.#ended || this.#cancelled) return null;
    if (this.#bufferedBytes >= this.#options.budget) {
      return false;
    }
    return true;
  }

  // Private methods

  #notifyEndDrained(): void {
    if (this.#ended && this.#consumers.size === 0) {
      this.#cleanupFactorySignal();
      this[kOnEndDrained]?.();
    }
  }

  #cleanupFactorySignal(): void {
    if (this.#abortHandler !== undefined) {
      this.#options.signal!.removeEventListener('abort', this.#abortHandler);
      this.#abortHandler = undefined;
    }
  }

  #recomputeMinCursor(): void {
    const { minCursor, minCursorConsumers } = getMinCursor(
      this.#consumers, this.#bufferStart + this.#buffer.length);
    this.#cachedMinCursor = minCursor;
    this.#cachedMinCursorConsumers = minCursorConsumers;
  }

  #tryTrimBuffer(): void {
    // Retain buffered data for consumers that attach while none are active.
    if (this.#consumers.size === 0) return;
    if (this.#cachedMinCursorConsumers === 0) {
      this.#recomputeMinCursor();
    }
    const trimCount = this.#cachedMinCursor - this.#bufferStart;
    if (trimCount > 0) {
      for (let i = 0; i < trimCount; i++) {
        const evicted = this.#buffer.get(i)!;
        this.#bufferedBytes -= evicted.byteLength;
      }
      this.#buffer.trimFront(trimCount);
      this.#bufferStart = this.#cachedMinCursor;

      if (this[kOnBufferDrained] &&
          this.#bufferedBytes < this.#options.budget) {
        this[kOnBufferDrained]();
      }
    }
  }

  #readEntry(entry: BatchEntry): Batch | null {
    try {
      return validateBatchEntry(entry);
    } catch (error) {
      this.#writer!.fail(error);
      if (!this.#errored) this[kAbort](error);
      this.#buffer.clear();
      this.#bufferedBytes = 0;
      return null;
    }
  }

  #notifyConsumers(): void {
    const waiters = this.#waiters;
    if (waiters.size === 0) return;
    // Swap out the waiters list so consumers that re-wait during
    // resolve don't get processed twice in this cycle.
    this.#waiters = new SafeSet<Consumer>();
    for (const consumer of waiters) {
      if (consumer.resolve) {
        const bufferIndex = consumer.cursor - this.#bufferStart;
        if (bufferIndex < this.#buffer.length) {
          const chunk = this.#readEntry(this.#buffer.get(bufferIndex)!);
          if (chunk === null) return;
          const cursor = consumer.cursor;
          consumer.cursor++;
          if (cursor === this.#cachedMinCursor &&
              --this.#cachedMinCursorConsumers === 0) {
            this.#tryTrimBuffer();
          }
          const resolve = consumer.resolve;
          consumer.resolve = null;
          consumer.reject = null;
          resolve({ __proto__: null, done: false, value: chunk });
          if (consumer.detached && this.#deleteConsumer(consumer)) {
            this.#tryTrimBuffer();
          } else if (this.#promotePending(consumer)) {
            this.#waiters.add(consumer);
          }
        } else {
          // Still waiting -- put back
          this.#waiters.add(consumer);
        }
      }
    }
  }

  #deleteConsumerFromMin(consumer: Consumer): boolean {
    if (consumer.cursor === this.#cachedMinCursor) {
      this.#cachedMinCursorConsumers--;
      return this.#cachedMinCursorConsumers === 0;
    }
    return false;
  }

  #deleteConsumer(consumer: Consumer): boolean {
    if (this.#consumers.delete(consumer)) {
      return this.#deleteConsumerFromMin(consumer);
    }
    return false;
  }

  #promotePending(consumer: Consumer): boolean {
    const next = ArrayPrototypeShift(consumer.pending);
    if (next === undefined) return false;
    consumer.resolve = next.resolve;
    consumer.reject = next.reject;
    return true;
  }

  #resolvePendingDone(consumer: Consumer): void {
    if (consumer.resolve) {
      consumer.resolve = null;
      consumer.reject = null;
    }
    while (consumer.pending.length > 0) {
      ArrayPrototypeShift(consumer.pending)!.resolve(
        { __proto__: null, done: true, value: undefined });
    }
  }

  #rejectPending(consumer: Consumer, reason: unknown): void {
    while (consumer.pending.length > 0) {
      ArrayPrototypeShift(consumer.pending)!.reject(reason);
    }
  }
}

// =============================================================================
// BroadcastWriter
// =============================================================================

let getBroadcastPendingWrites: (obj: BroadcastWriter) => RingBuffer<PendingWrite>;

class BroadcastWriter implements Writer {
  #broadcast: BroadcastImpl;
  #totalBytes = 0;
  #state: WriterState = 'open';
  #error: unknown;
  #pendingEnd: PromiseWithResolvers<number> | undefined;
  #pendingWrites = new RingBuffer<PendingWrite>();
  #pendingDrains: Deferred<boolean>[] = [];

  static {
    // Used in wireBroadcastWriteSignal ensure the signal listener can be
    // constructed without closing over the chunk data, which may be large.
    getBroadcastPendingWrites = (obj) => obj.#pendingWrites;
  }

  constructor(broadcastImpl: BroadcastImpl) {
    this.#broadcast = broadcastImpl;

    this.#broadcast[kOnBufferDrained] = () => {
      this.#resolvePendingWrites();
      if (this.#state === 'open') {
        this.#resolvePendingDrains(true);
      }
    };
    this.#broadcast[kOnEndDrained] = () => this.#endDrained();
  }

  // The drainable protocol works with Stream.ondrain to provide a notification
  // when the writer can accept more data after being backpressured.
  [drainableProtocol](): Promise<boolean> | null {
    const canWrite = this.canWrite;
    if (canWrite === null) return null;
    if (canWrite) return PromiseResolve(true);
    const { promise, resolve, reject } = PromiseWithResolvers<boolean>();
    ArrayPrototypePush(this.#pendingDrains, { __proto__: null, resolve, reject });
    return promise;
  }

  get canWrite(): boolean | null {
    return this.#state === 'open' ? this.#broadcast[kCanWrite]() : null;
  }

  #canUseWriteFastPath(signal: AbortSignal | undefined): boolean | null {
    return !signal && this.#state === 'open' &&
        this.#broadcast[kCanWrite]();
  }

  write(chunk: WriterChunk, options?: WriteOptions): Promise<void> {
    const converted = toWriterUint8Array(chunk);
    const signal = getWriterSignal(options);
    // Fast path: no signal, writer open, buffer has space
    if (this.#canUseWriteFastPath(signal)) {
      const batch = createBatchEntry([converted]);
      this.#broadcast[kWrite](batch);
      this.#totalBytes += batch.byteLength;
      return kResolvedPromise;
    }
    return this.#writeBatchSlow(createBatchEntry([converted]), signal);
  }

  writev(chunks: readonly WriterChunk[], options?: WriteOptions): Promise<void> {
    const converted = convertChunks(chunks);
    const signal = getWriterSignal(options);
    const batch = createBatchEntry(converted);
    // Fast path: no signal, writer open, buffer has space
    if (this.#canUseWriteFastPath(signal)) {
      if (this.#state === 'open' && this.#broadcast[kWrite](batch)) {
        this.#totalBytes += batch.byteLength;
        return kResolvedPromise;
      }
      return this.#writeBatchSlow(batch, signal);
    }
    return this.#writeBatchSlow(batch, signal);
  }

  async #writeBatchSlow(batch: BatchEntry, signal: AbortSignal | undefined): Promise<void> {
    if (this.#state === 'errored') {
      throw this.#error;
    }
    if (this.#state !== 'open') {
      throw new ERR_INVALID_STATE.TypeError('Writer is closed');
    }

    signal?.throwIfAborted();

    if (this.#broadcast[kWrite](batch)) {
      this.#totalBytes += batch.byteLength;
      return;
    }

    const policy = this.#broadcast.backpressurePolicy;

    if (policy === 'strict') {
      if (this.#pendingWrites.length >= 1) {
        throw new ERR_INVALID_STATE.RangeError(
          'Backpressure violation: too many pending writes. ' +
          'Await each write() call to respect backpressure.');
      }
      return this.#createPendingWrite(batch, signal);
    }

    // 'unbounded' policy
    return this.#createPendingWrite(batch, signal);
  }

  writeSync(chunk: WriterChunk): boolean {
    const converted = toWriterUint8Array(chunk);
    if (this.#state !== 'open') return false;
    const batch = createBatchEntry([converted]);
    if (this.#broadcast[kWrite](batch)) {
      this.#totalBytes += batch.byteLength;
      return true;
    }
    return false;
  }

  writevSync(chunks: readonly WriterChunk[]): boolean {
    const converted = convertChunks(chunks);
    if (this.#state !== 'open') return false;
    const batch = createBatchEntry(converted);
    if (this.#broadcast[kWrite](batch)) {
      this.#totalBytes += batch.byteLength;
      return true;
    }
    return false;
  }

  end(options?: WriteOptions): Promise<number> {
    const signal = getWriterSignal(options);
    if (this.#state === 'errored') return PromiseReject(this.#error);
    if (this.#state === 'closed') return PromiseResolve(this.#totalBytes);
    if (signal?.aborted) return PromiseReject(signal.reason);

    const endPromise = this.#getEndPromise();
    if (this.#state === 'open') {
      this.#state = 'closing';
      this.#resolvePendingDrains(false);
      this.#finishEndIfReady();
    }

    return raceEndWithSignal(endPromise, signal);
  }

  endSync(): number {
    if (this.#state === 'closed') return this.#totalBytes;
    if (this.#state === 'errored' || this.#state === 'closing') return -1;

    this.#state = 'closing';
    this.#resolvePendingDrains(false);
    this.#finishEndIfReady();
    return (this.#state as WriterState) === 'closed' ? this.#totalBytes : -1;
  }

  fail(reason?: unknown): void {
    if (this.#state === 'errored' || this.#state === 'closed') return;
    this.#state = 'errored';
    this.#error = reason;
    this.#rejectPendingWrites(reason);
    this.#rejectPendingDrains(reason);
    this.#pendingEnd?.reject(reason);
    this.#broadcast[kAbort](reason);
  }

  [SymbolAsyncDispose](): Promise<unknown> {
    if (this.#state === 'closing') return this.#getEndPromise();
    this.fail();
    return PromiseResolve();
  }

  [SymbolDispose](): void {
    this.fail();
  }

  [kCancelWriter](): void {
    if (this.#state === 'closed' || this.#state === 'errored') return;
    this.#state = 'closed';
    this.#rejectPendingWrites(
      lazyDOMException('Broadcast cancelled', 'AbortError'));
    this.#resolvePendingDrains(false);
    this.#pendingEnd?.resolve(this.#totalBytes);
  }

  #getEndPromise(): Promise<number> {
    this.#pendingEnd ??= PromiseWithResolvers<number>();
    return this.#pendingEnd.promise;
  }

  #finishEndIfReady(): void {
    if (this.#state === 'closing' && this.#pendingWrites.length === 0) {
      this.#broadcast[kEnd]();
    }
  }

  #endDrained(): void {
    if (this.#state !== 'closing') return;
    this.#state = 'closed';
    this.#pendingEnd?.resolve(this.#totalBytes);
  }

  [kPendingWriteRemoved](): void {
    this.#finishEndIfReady();
  }

  /**
   * Create a pending write promise, optionally racing against a signal.
   * If the signal fires, the entry is removed from pendingWrites and the
   * promise rejects. Signal listeners are cleaned up on normal resolution.
   * @returns {Promise<void>}
   */
  #createPendingWrite(batch: BatchEntry, signal: AbortSignal | undefined): Promise<void> {
    const { promise, resolve, reject } = PromiseWithResolvers<void>();
    const entry: PendingWrite = { __proto__: null, batch, resolve, reject };
    this.#pendingWrites.push(entry);
    if (signal) {
      wireBroadcastWriteSignal(entry, signal, resolve, reject, this);
    }
    return promise;
  }

  #resolvePendingWrites(): void {
    while (this.#pendingWrites.length > 0 && this.#broadcast[kCanWrite]()) {
      const pending = this.#pendingWrites.shift()!;
      try {
        validateBatchEntry(pending.batch!);
        if (this.#broadcast[kWrite](pending.batch!)) {
          this.#totalBytes += pending.batch!.byteLength;
          pending.resolve();
        } else {
          this.#pendingWrites.unshift(pending);
          break;
        }
      } catch (error) {
        pending.reject(error);
      }
    }
    this.#finishEndIfReady();
  }

  #rejectPendingWrites(error: unknown): void {
    while (this.#pendingWrites.length > 0) {
      this.#pendingWrites.shift()!.reject(error);
    }
  }

  #resolvePendingDrains(canWrite: boolean): void {
    const drains = this.#pendingDrains;
    this.#pendingDrains = [];
    for (let i = 0; i < drains.length; i++) {
      drains[i].resolve(canWrite);
    }
  }

  #rejectPendingDrains(error: unknown): void {
    const drains = this.#pendingDrains;
    this.#pendingDrains = [];
    for (let i = 0; i < drains.length; i++) {
      drains[i].reject(error);
    }
  }
}

function wireBroadcastWriteSignal(
  entry: PendingWrite,
  signal: AbortSignal,
  resolve: () => void,
  reject: (reason?: unknown) => void,
  self: BroadcastWriter,
): void {
  const onAbort = () => {
    const pendingWrites = getBroadcastPendingWrites(self);
    const idx = pendingWrites.indexOf(entry);
    if (idx !== -1) pendingWrites.removeAt(idx);
    entry.batch = null;
    reject(signal.reason);
    if (idx !== -1) self[kPendingWriteRemoved]();
  };
  entry.resolve = function() {
    signal.removeEventListener('abort', onAbort);
    entry.batch = null;
    resolve();
  };
  entry.reject = function(reason: unknown) {
    signal.removeEventListener('abort', onAbort);
    entry.batch = null;
    reject(reason);
  };
  signal.addEventListener('abort', onAbort, { __proto__: null, once: true });
}

// =============================================================================
// Public API
// =============================================================================

/**
 * Create a broadcast channel for push-model multi-consumer streaming.
 * @param {{ budget?: number, backpressure?: string, signal?: AbortSignal }} [options]
 * @returns {{ writer: Writer, broadcast: Broadcast }}
 */
function broadcast(options: BroadcastOptions = { __proto__: null }): BroadcastPair {
  options = converters.BroadcastOptions(options, {
    __proto__: null,
    context: 'options',
  });
  const {
    budget = kMultiConsumerDefaultBudget,
    backpressure = 'strict',
    signal,
  } = options;
  validateBudget(budget);

  const opts = {
    __proto__: null,
    budget,
    backpressure,
    signal,
  };

  const broadcastImpl = new BroadcastImpl(opts);
  const writer = new BroadcastWriter(broadcastImpl);
  broadcastImpl.setWriter(writer);

  if (signal) {
    broadcastImpl[kSetFactorySignal](signal);
  }

  return { __proto__: null, writer, broadcast: broadcastImpl };
}

const Broadcast = {
  __proto__: null,
  from(input: unknown, options?: BroadcastOptions): unknown {
    const protocol = getProtocolMethod(input, broadcastProtocol);
    if (protocol !== undefined) {
      const bc = FunctionPrototypeCall(protocol, input, options);
      if (bc === null || typeof bc !== 'object') {
        throw new ERR_INVALID_RETURN_VALUE(
          'an object', '[Symbol.for(\'Stream.broadcastProtocol\')]', bc);
      }
      return bc;
    }

    // Vela: from() gives an async source; the type keeps Node's sync branch below.
    const source = from(input) as AsyncBatches | SyncBatches;

    if (!isAsyncIterable(source) && !isSyncIterable(source)) {
      throw new ERR_INVALID_ARG_TYPE(
        'input', ['Broadcastable', 'AsyncIterable', 'Iterable'], input);
    }

    options = converters.BroadcastOptions(options, {
      __proto__: null,
      context: 'options',
    });
    const result = broadcast(options);
    const { signal } = options;
    const controller = new AbortController();
    if (signal?.aborted) {
      abortSignal(controller.signal, signal.reason);
    }
    const onCancel = (reason: unknown): void => {
      if (!controller.signal.aborted) {
        abortSignal(controller.signal, reason);
      }
    };
    result.broadcast[kOnCancel] = onCancel;

    const pump = async () => {
      const w = result.writer;
      try {
        if (isAsyncIterable(source)) {
          for await (const chunks of yieldAbortable(source, controller.signal)) {
            controller.signal.throwIfAborted();
            if (ArrayIsArray(chunks)) {
              if (!w.writevSync(chunks)) {
                await w.writev(chunks, signal ? { signal } : undefined);
              }
            } else if (!w.writeSync(chunks)) {
              await w.write(chunks, signal ? { signal } : undefined);
            }
          }
        } else if (isSyncIterable(source)) {
          for (const chunks of source) {
            controller.signal.throwIfAborted();
            if (ArrayIsArray(chunks)) {
              if (!w.writevSync(chunks)) {
                await w.writev(chunks, signal ? { signal } : undefined);
              }
            } else if (!w.writeSync(chunks)) {
              await w.write(chunks, signal ? { signal } : undefined);
            }
          }
        }
        if (w.endSync() < 0) {
          await w.end(signal ? { signal } : undefined);
        }
      } catch (error) {
        if (!controller.signal.aborted) {
          w.fail(error);
        }
      } finally {
        if (result.broadcast[kOnCancel] === onCancel) {
          result.broadcast[kOnCancel] = null;
        }
      }
    };

    const pumpPromise = PromisePrototypeThen(
      pump(), undefined, undefined);
    markPromiseAsHandled(pumpPromise);

    return result;
  },
};

export {
  Broadcast,
  broadcast,
};
