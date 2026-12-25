// Ported from Node.js v26.12.1, lib/internal/streams/iter/types.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  Symbol,
  SymbolFor,
} = primordials;

/**
 * Symbol for sync value-to-streamable conversion protocol.
 * Objects implementing this can be written to streams or yielded
 * from generators. Works in both sync and async contexts.
 *
 * Third-party: [Symbol.for('Stream.toStreamable')]() { ... }
 */
const toStreamable: unique symbol = SymbolFor('Stream.toStreamable') as typeof toStreamable;

/**
 * Symbol for async value-to-streamable conversion protocol.
 * Objects implementing this can be written to async streams.
 * Works in async contexts only.
 *
 * Third-party: [Symbol.for('Stream.toAsyncStreamable')]() { ... }
 */
const toAsyncStreamable: unique symbol = SymbolFor('Stream.toAsyncStreamable') as typeof toAsyncStreamable;

/**
 * Symbol for Broadcastable protocol - object can provide a Broadcast.
 */
const broadcastProtocol: unique symbol = SymbolFor('Stream.broadcastProtocol') as typeof broadcastProtocol;

/**
 * Symbol for Shareable protocol - object can provide a Share.
 */
const shareProtocol: unique symbol = SymbolFor('Stream.shareProtocol') as typeof shareProtocol;

/**
 * Symbol for SyncShareable protocol - object can provide a SyncShare.
 */
const shareSyncProtocol: unique symbol = SymbolFor('Stream.shareSyncProtocol') as typeof shareSyncProtocol;

/**
 * Symbol for Drainable protocol - object can signal when backpressure
 * clears. Used to bridge event-driven sources that need drain notification.
 */
const drainableProtocol: unique symbol = SymbolFor('Stream.drainableProtocol') as typeof drainableProtocol;

/**
 * Internal sentinel for validated stateful transforms. A transform object
 * with [kValidatedTransform] = true signals that:
 *   1. It handles source exhaustion (done) internally - no withFlushAsync
 *      wrapper needed.
 *   2. It always yields valid Uint8Array[] batches - no isUint8ArrayBatch
 *      validation needed on each yield.
 * This is NOT a public protocol symbol - it uses Symbol() not Symbol.for().
 */
const kValidatedTransform: unique symbol = Symbol('kValidatedTransform') as typeof kValidatedTransform;

/**
 * Internal sentinel for validated sources. An async iterable with
 * [kValidatedSource] = true signals that it already yields valid
 * Uint8Array[] batches - no normalizeAsyncSource wrapper needed.
 * from() will return such sources directly, skipping all normalization.
 * This is NOT a public protocol symbol - it uses Symbol() not Symbol.for().
 */
const kValidatedSource: unique symbol = Symbol('kValidatedSource') as typeof kValidatedSource;

// Vela: the types the iterable streams share.
import type { AbortSignal } from 'node:internal/abort_controller';

/** A batch of byte chunks, what every normalized stream yields. */
export type Batch = Uint8Array[];

/** An async iterable, as the modules make and read them. */
export interface AsyncSource<T> {
  __proto__?: null;
  [Symbol.asyncIterator](): AsyncIterator<T, unknown, unknown>;
}

/** A sync iterable, as the modules make and read them. */
export interface SyncSource<T> {
  __proto__?: null;
  [Symbol.iterator](): Iterator<T, unknown, unknown>;
}

/** The iterators the modules write by hand: a generator's methods without the rest of one. */
export interface SourceIterator<T> {
  __proto__?: null;
  next(value?: unknown): Promise<IteratorResult<T, unknown>>;
  return(value?: unknown): Promise<IteratorResult<T, unknown>>;
  throw(error?: unknown): Promise<IteratorResult<T, unknown>>;
  [Symbol.asyncIterator](): SourceIterator<T>;
}

/** An iterator's result as the modules make it. */
export type SourceResult<T> =
  { __proto__?: null; done: false; value: T } |
  { __proto__?: null; done: true; value: undefined };

export type AsyncBatches = AsyncSource<Batch>;
export type SyncBatches = SyncSource<Batch>;

/** What a writer takes as a chunk. */
export type WriterChunk = string | Uint8Array;

export type BackpressurePolicy = 'strict' | 'unbounded' | 'drop-oldest' | 'drop-newest';

/** Options given to a transform. */
export interface TransformOptions {
  __proto__?: null;
  signal?: AbortSignal;
}

/** A stateless transform: called for each batch, and with null at the end. */
export type TransformFunction = (chunks: Batch | null, options?: TransformOptions) => unknown;

/** A stateful transform's method: given the source, returns what it yields. */
export type StatefulTransform<S, R> = (this: unknown, source: S, options?: TransformOptions) => R;

/** A stateful transform, read once from the user's object. */
export interface TransformRecord {
  __proto__?: null;
  transform: StatefulTransform<unknown, unknown>;
  receiver: unknown;
  [kValidatedTransform]?: unknown;
}

export type Transform = TransformFunction | TransformRecord;

export type WriteOptions = {
  __proto__?: null;
  signal?: AbortSignal;
};

/** The writer end of a stream. */
export interface Writer {
  readonly canWrite: boolean | null;
  write(chunk: WriterChunk, options?: WriteOptions): Promise<void>;
  writev(chunks: readonly WriterChunk[], options?: WriteOptions): Promise<void>;
  writeSync(chunk: WriterChunk): boolean;
  writevSync(chunks: readonly WriterChunk[]): boolean;
  end(options?: WriteOptions): Promise<number>;
  endSync(): number;
  fail(reason?: unknown): void;
  [Symbol.asyncDispose](): Promise<unknown>;
  [Symbol.dispose](): void;
}

/** A pending promise's functions, queued until it settles. */
export interface Deferred<T> {
  __proto__?: null;
  resolve(value: T | PromiseLike<T>): void;
  reject(reason?: unknown): void;
}

export {
  broadcastProtocol,
  drainableProtocol,
  kValidatedSource,
  kValidatedTransform,
  shareProtocol,
  shareSyncProtocol,
  toAsyncStreamable,
  toStreamable,
};
