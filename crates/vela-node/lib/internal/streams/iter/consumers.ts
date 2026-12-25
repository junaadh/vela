// Ported from Node.js v26.12.1, lib/internal/streams/iter/consumers.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

// New Streams API - Consumers & Utilities
//
// bytes(), text(), arrayBuffer() - collect entire stream
// dump() - consume entire stream, retaining nothing
// tap(), tapSync() - observe without modifying
// merge() - temporal combining of sources
// ondrain() - backpressure drain utility

const {
  ArrayBufferIsView,
  ArrayBufferPrototypeGetByteLength,
  ArrayBufferPrototypeSlice,
  ArrayPrototypeMap,
  ArrayPrototypePush,
  ArrayPrototypeShift,
  ArrayPrototypeSlice,
  FunctionPrototypeCall,
  Promise,
  PromisePrototypeThen,
  SafePromiseAllReturnVoid,
  SafeSet,
  Symbol,
  TypedArrayPrototypeGetBuffer,
  TypedArrayPrototypeGetByteLength,
  TypedArrayPrototypeGetByteOffset,
  TypedArrayPrototypeSet,
  Uint8Array,
} = primordials;
// A unique symbol keeps its type only in a binding that declares it.
const SymbolAsyncIterator: typeof globalThis.Symbol.asyncIterator = primordials.SymbolAsyncIterator;

import { codes } from 'node:internal/errors';
const {
  ERR_INVALID_ARG_VALUE,
  ERR_OUT_OF_RANGE,
} = codes;
import type { AbortSignal } from 'node:internal/abort_controller';
import { TextDecoder } from 'node:internal/encoding';
import { validateFunction } from 'node:internal/validators';

const {
  markPromiseAsHandled,
} = internalBinding('util');

import {
  from,
  fromSync,
  isAsyncIterable,
  isSyncIterable,
} from 'node:internal/streams/iter/from';

import {
  concatBytes,
  getProtocolMethod,
  recordChunk,
  validateRecordedChunks,
  yieldAbortable,
  type ChunkCheck,
} from 'node:internal/streams/iter/utils';

import {
  drainableProtocol,
  toAsyncStreamable,
  toStreamable,
  type AsyncBatches,
  type Batch,
  type TransformOptions,
} from 'node:internal/streams/iter/types';
import {
  converters,
  type ConsumeOptions,
  type ConsumeSyncOptions,
  type MergeOptions,
  type TextConsumeOptions,
  type TextConsumeSyncOptions,
} from 'node:internal/streams/iter/webidl';

import { isAnyArrayBuffer, isSharedArrayBuffer } from 'node:internal/util/types';

// =============================================================================
// Type Guards
// =============================================================================

function isMergeOptions(value: unknown): value is MergeOptions {
  return (
    value !== null &&
    typeof value === 'object' &&
    !ArrayBufferIsView(value) &&
    typeof (value as Record<symbol, unknown>)[toStreamable] !== 'function' &&
    typeof (value as Record<symbol, unknown>)[toAsyncStreamable] !== 'function' &&
    !isAsyncIterable(value) &&
    !isSyncIterable(value) &&
    !isAnyArrayBuffer(value)
  );
}

// =============================================================================
// Shared chunk collection helpers
// =============================================================================

/**
 * Collect chunks from a sync source into an array.
 * @param {Iterable<Uint8Array[]>} source
 * @param {number} [limit]
 * @returns {Uint8Array[]}
 */
function collectSync(source: unknown, limit: number | undefined): Batch {
  // Normalize source via fromSync() - accepts strings, ArrayBuffers, protocols, etc.
  const normalized = fromSync(source);
  const chunks: Batch = [];
  const checks: ChunkCheck[] = [];
  let totalBytes = 0;

  for (const batch of normalized) {
    for (let i = 0; i < batch.length; i++) {
      totalBytes += recordChunk(chunks, checks, batch[i]);
      if (limit !== undefined && totalBytes > limit) {
        throw new ERR_OUT_OF_RANGE('totalBytes', `<= ${limit}`, totalBytes);
      }
    }
  }

  return validateRecordedChunks(chunks, checks);
}

/**
 * Collect chunks from an async or sync source into an array.
 * @param {AsyncIterable<Uint8Array[]>|Iterable<Uint8Array[]>} source
 * @param {AbortSignal} [signal]
 * @param {number} [limit]
 * @returns {Promise<Uint8Array[]>}
 */
async function collectAsync(
  source: unknown,
  signal: AbortSignal | undefined,
  limit: number | undefined,
): Promise<Batch> {
  signal?.throwIfAborted();

  // Normalize source via from() - accepts strings, ArrayBuffers, protocols, etc.
  const normalized = from(source);
  const chunks: Batch = [];
  const checks: ChunkCheck[] = [];

  // Fast path: no signal and no limit
  if (!signal && limit === undefined) {
    for await (const batch of normalized) {
      for (let i = 0; i < batch.length; i++) {
        recordChunk(chunks, checks, batch[i]);
      }
    }
    return validateRecordedChunks(chunks, checks);
  }

  // Slow path: with signal or limit checks
  let totalBytes = 0;
  const iterable = signal ? yieldAbortable(normalized, signal) : normalized;

  for await (const batch of iterable) {
    signal?.throwIfAborted();
    for (let i = 0; i < batch.length; i++) {
      totalBytes += recordChunk(chunks, checks, batch[i]);
      if (limit !== undefined && totalBytes > limit) {
        throw new ERR_OUT_OF_RANGE('totalBytes', `<= ${limit}`, totalBytes);
      }
    }
  }

  return validateRecordedChunks(chunks, checks);
}

/**
 * Convert a Uint8Array to its backing ArrayBuffer, slicing if necessary.
 * @param {Uint8Array} data
 * @returns {ArrayBuffer}
 */
function toArrayBuffer(data: Uint8Array): ArrayBufferLike {
  const byteOffset = TypedArrayPrototypeGetByteOffset(data);
  const byteLength = TypedArrayPrototypeGetByteLength(data);
  const buffer = TypedArrayPrototypeGetBuffer(data);
  if (isSharedArrayBuffer(buffer)) {
    const copy = new Uint8Array(byteLength);
    TypedArrayPrototypeSet(copy, data);
    return TypedArrayPrototypeGetBuffer(copy);
  }
  if (byteOffset === 0 &&
      byteLength === ArrayBufferPrototypeGetByteLength(buffer)) {
    return buffer;
  }
  return ArrayBufferPrototypeSlice(buffer, byteOffset,
                                   byteOffset + byteLength);
}

// =============================================================================
// Sync Consumers
// =============================================================================

const kNullPrototype = { __proto__: null };

/**
 * Collect all bytes from a sync source.
 * @param {Iterable<Uint8Array[]>} source
 * @param {{ limit?: number }} [options]
 * @returns {Uint8Array}
 */
function bytesSync(source: unknown, options: ConsumeSyncOptions = kNullPrototype): Uint8Array {
  options = converters.ConsumeSyncOptions(options, {
    __proto__: null,
    context: 'options',
  });
  return concatBytes(collectSync(source, options.limit));
}

/**
 * Collect and decode text from a sync source.
 * @param {Iterable<Uint8Array[]>} source
 * @param {{ encoding?: string, limit?: number }} [options]
 * @returns {string}
 */
function textSync(source: unknown, options: TextConsumeSyncOptions = kNullPrototype): string {
  options = converters.TextConsumeSyncOptions(options, {
    __proto__: null,
    context: 'options',
  });
  try {
    new TextDecoder(options.encoding);
  } catch {
    throw new ERR_INVALID_ARG_VALUE.RangeError(
      'options.encoding', options.encoding);
  }
  const data = concatBytes(collectSync(source, options.limit));
  const decoder = new TextDecoder(options.encoding, {
    __proto__: null,
    fatal: true,
  });
  return decoder.decode(data);
}

/**
 * Collect bytes as ArrayBuffer from a sync source.
 * @param {Iterable<Uint8Array[]>} source
 * @param {{ limit?: number }} [options]
 * @returns {ArrayBuffer}
 */
function arrayBufferSync(source: unknown, options: ConsumeSyncOptions = kNullPrototype): ArrayBufferLike {
  options = converters.ConsumeSyncOptions(options, {
    __proto__: null,
    context: 'options',
  });
  return toArrayBuffer(concatBytes(collectSync(source, options.limit)));
}

/**
 * Collect all chunks as an array from a sync source.
 * @param {Iterable<Uint8Array[]>} source
 * @param {{ limit?: number }} [options]
 * @returns {Uint8Array[]}
 */
function arraySync(source: unknown, options: ConsumeSyncOptions = kNullPrototype): Batch {
  options = converters.ConsumeSyncOptions(options, {
    __proto__: null,
    context: 'options',
  });
  return collectSync(source, options.limit);
}

/**
 * Read a sync source to completion, discarding every chunk.
 * @param {Iterable<Uint8Array[]>} source
 * @param {{ limit?: number }} [options]
 * @returns {undefined}
 */
function dumpSync(source: unknown, options: ConsumeSyncOptions = kNullPrototype): void {
  options = converters.ConsumeSyncOptions(options, {
    __proto__: null,
    context: 'options',
  });

  const limit = options.limit;
  const normalized = fromSync(source);
  let totalBytes = 0;

  for (const batch of normalized) {
    // With no limit, just iterate through the stream completely.
    if (limit === undefined) continue;
    // Otherwise, calculate totalBytes and track the limit.
    for (let i = 0; i < batch.length; i++) {
      totalBytes += TypedArrayPrototypeGetByteLength(batch[i]);
      if (totalBytes > limit) {
        throw new ERR_OUT_OF_RANGE('totalBytes', `<= ${limit}`, totalBytes);
      }
    }
  }
}

// =============================================================================
// Async Consumers
// =============================================================================

/**
 * Collect all bytes from an async or sync source.
 * @param {AsyncIterable<Uint8Array[]>|Iterable<Uint8Array[]>} source
 * @param {{ signal?: AbortSignal, limit?: number }} [options]
 * @returns {Promise<Uint8Array>}
 */
async function bytes(source: unknown, options: ConsumeOptions = kNullPrototype): Promise<Uint8Array> {
  options = converters.ConsumeOptions(options, {
    __proto__: null,
    context: 'options',
  });
  const chunks = await collectAsync(source, options.signal, options.limit);
  return concatBytes(chunks);
}

/**
 * Collect and decode text from an async or sync source.
 * @param {AsyncIterable<Uint8Array[]>|Iterable<Uint8Array[]>} source
 * @param {{ encoding?: string, signal?: AbortSignal, limit?: number }} [options]
 * @returns {Promise<string>}
 */
async function text(source: unknown, options: TextConsumeOptions = kNullPrototype): Promise<string> {
  options = converters.TextConsumeOptions(options, {
    __proto__: null,
    context: 'options',
  });
  try {
    new TextDecoder(options.encoding);
  } catch {
    throw new ERR_INVALID_ARG_VALUE.RangeError(
      'options.encoding', options.encoding);
  }
  const chunks = await collectAsync(source, options.signal, options.limit);
  const data = concatBytes(chunks);
  const decoder = new TextDecoder(options.encoding, {
    __proto__: null,
    fatal: true,
  });
  return decoder.decode(data);
}

/**
 * Collect bytes as ArrayBuffer from an async or sync source.
 * @param {AsyncIterable<Uint8Array[]>|Iterable<Uint8Array[]>} source
 * @param {{ signal?: AbortSignal, limit?: number }} [options]
 * @returns {Promise<ArrayBuffer>}
 */
async function arrayBuffer(source: unknown, options: ConsumeOptions = kNullPrototype): Promise<ArrayBufferLike> {
  options = converters.ConsumeOptions(options, {
    __proto__: null,
    context: 'options',
  });
  const chunks = await collectAsync(source, options.signal, options.limit);
  return toArrayBuffer(concatBytes(chunks));
}

/**
 * Collect all chunks as an array from an async or sync source.
 * @param {AsyncIterable<Uint8Array[]>|Iterable<Uint8Array[]>} source
 * @param {{ signal?: AbortSignal, limit?: number }} [options]
 * @returns {Promise<Uint8Array[]>}
 */
async function array(source: unknown, options: ConsumeOptions = kNullPrototype): Promise<Batch> {
  options = converters.ConsumeOptions(options, {
    __proto__: null,
    context: 'options',
  });
  return collectAsync(source, options.signal, options.limit);
}

/**
 * Read an async or sync source to completion, discarding every chunk.
 * @param {AsyncIterable<Uint8Array[]>|Iterable<Uint8Array[]>} source
 * @param {{ signal?: AbortSignal, limit?: number }} [options]
 * @returns {Promise<undefined>}
 */
async function dump(source: unknown, options: ConsumeOptions = kNullPrototype): Promise<void> {
  options = converters.ConsumeOptions(options, {
    __proto__: null,
    context: 'options',
  });
  const signal = options.signal;
  const limit = options.limit;

  signal?.throwIfAborted();

  const abortableSource = signal && isAsyncIterable(source) ?
    yieldAbortable(source, signal) : source;
  const normalized = from(abortableSource);
  const iterable = signal ? yieldAbortable(normalized, signal) : normalized;

  let totalBytes = 0;

  for await (const batch of iterable) {
    signal?.throwIfAborted();
    // With no limit, just iterate through the stream completely.
    if (limit === undefined) continue;
    // Otherwise, calculate totalBytes and track the limit.
    for (let i = 0; i < batch.length; i++) {
      totalBytes += TypedArrayPrototypeGetByteLength(batch[i]);
      if (totalBytes > limit) {
        throw new ERR_OUT_OF_RANGE('totalBytes', `<= ${limit}`, totalBytes);
      }
    }
  }
}

// =============================================================================
// Tap Utilities
// =============================================================================

/**
 * Create a pass-through transform that observes chunks without modifying them.
 * @param {Function} callback
 * @returns {Function}
 */
function tap(callback: TapCallback) {
  validateFunction(callback, 'callback');
  return async (chunks: Batch | null, options?: TransformOptions): Promise<Batch | null> => {
    await callback(chunks, options);
    return chunks;
  };
}

/**
 * Create a sync pass-through transform that observes chunks.
 * @param {Function} callback
 * @returns {Function}
 */
function tapSync(callback: TapCallback) {
  validateFunction(callback, 'callback');
  return (chunks: Batch | null): Batch | null => {
    callback(chunks);
    return chunks;
  };
}

// =============================================================================
// Drain Utility
// =============================================================================

/**
 * Wait for a drainable object's backpressure to clear.
 * @param {object} drainable
 * @returns {Promise<boolean>|null}
 */
function ondrain(drainable: unknown): unknown {
  if (
    drainable === null ||
    drainable === undefined ||
    typeof drainable !== 'object'
  ) {
    return null;
  }

  const protocol = getProtocolMethod(drainable, drainableProtocol);
  return protocol === undefined ?
    null : FunctionPrototypeCall(protocol, drainable);
}

// =============================================================================
// Merge Utility
// =============================================================================

const kNoMergeError: unique symbol = Symbol('kNoMergeError') as typeof kNoMergeError;

type TapCallback = (chunks: Batch | null, options?: TransformOptions) => unknown;

type BatchIterator = AsyncIterator<Batch, unknown, unknown>;

/** What a merged source gave that merge() has not yielded yet. */
type MergeItem =
  { __proto__: null; kind: 'value'; iterator: BatchIterator; value: Batch } |
  { __proto__: null; kind: 'error'; reason: unknown };

/**
 * Merge multiple async iterables by yielding values in temporal order.
 * @param {...(AsyncIterable<Uint8Array[]>|object)} args
 * @returns {AsyncIterable<Uint8Array[]>}
 */
function merge(...args: unknown[]): AsyncBatches {
  let sources: unknown[];
  let options: unknown;

  if (args.length > 0 && isMergeOptions(args[args.length - 1])) {
    options = args[args.length - 1];
    sources = ArrayPrototypeSlice(args, 0, -1);
  } else {
    sources = args;
  }

  const converted = converters.MergeOptions(options, {
    __proto__: null,
    context: 'options',
  });

  // Normalize each source via from()
  const normalized = ArrayPrototypeMap(sources, (source) => from(source));

  return {
    __proto__: null,
    async *[SymbolAsyncIterator]() {
      const { signal } = converted;

      signal?.throwIfAborted();

      if (normalized.length === 0) return;

      if (normalized.length === 1) {
        const source = signal !== undefined && isAsyncIterable(sources[0]) ?
          from(yieldAbortable(sources[0], signal)) :
          yieldAbortable(normalized[0], signal);
        for await (const batch of source) {
          yield batch;
        }
        return;
      }

      // Multiple sources - use a ready queue so that batches that settle
      // between consumer pulls are drained synchronously without an extra
      // async tick per batch. Each source has at most one pending .next()
      // at a time. Every batch from every source is preserved.
      const ready: MergeItem[] = [];
      const pendingPulls = new SafeSet<BatchIterator>();
      let activeCount = normalized.length;
      let waitResolve: (() => void) | null = null;
      let onAbort: (() => void) | undefined;
      let stopped = false;

      if (signal) {
        onAbort = () => {
          if (waitResolve) {
            waitResolve();
            waitResolve = null;
          }
        };
        signal.addEventListener('abort', onAbort, {
          __proto__: null,
          once: true,
        });
      }

      // Called when a source's .next() settles. Pushes the result into
      // the ready queue and wakes the consumer if it's waiting.
      const onSettled = (iterator: BatchIterator, result: IteratorResult<Batch, unknown>): void => {
        pendingPulls.delete(iterator);
        if (stopped) return;
        if (result.done) {
          activeCount--;
        } else {
          ArrayPrototypePush(ready, {
            __proto__: null,
            kind: 'value',
            iterator,
            value: result.value,
          });
        }
        if (waitResolve) {
          waitResolve();
          waitResolve = null;
        }
      };

      const onRejected = (iterator: BatchIterator, reason: unknown): void => {
        pendingPulls.delete(iterator);
        if (stopped) return;
        ArrayPrototypePush(ready, {
          __proto__: null,
          kind: 'error',
          reason,
        });
        if (waitResolve) {
          waitResolve();
          waitResolve = null;
        }
      };

      // Start one .next() per source
      const iterators: BatchIterator[] = [];
      for (let i = 0; i < normalized.length; i++) {
        const iterator = normalized[i][SymbolAsyncIterator]();
        ArrayPrototypePush(iterators, iterator);
        pendingPulls.add(iterator);
        PromisePrototypeThen(
          iterator.next(),
          (r: IteratorResult<Batch, unknown>) => onSettled(iterator, r),
          (reason: unknown) => onRejected(iterator, reason),
        );
      }

      let primaryError: unknown = kNoMergeError;
      try {
        while (activeCount > 0 || ready.length > 0) {
          signal?.throwIfAborted();

          // Drain ready queue synchronously
          while (ready.length > 0) {
            const item = ArrayPrototypeShift(ready)!;
            if (item.kind === 'error') {
              throw item.reason;
            }
            yield item.value;
            pendingPulls.add(item.iterator);
            PromisePrototypeThen(
              item.iterator.next(),
              (r: IteratorResult<Batch, unknown>) => onSettled(item.iterator, r),
              (reason: unknown) => onRejected(item.iterator, reason),
            );
          }

          // If sources are still active, wait for the next settlement
          if (activeCount > 0) {
            await new Promise<void>((resolve) => {
              waitResolve = resolve;
              if (signal?.aborted) {
                waitResolve = null;
                resolve();
              }
            });
          }
        }
      } catch (err) {
        primaryError = err;
      } finally {
        stopped = true;
        if (onAbort !== undefined) {
          signal!.removeEventListener('abort', onAbort);
        }
        // Clean up: return all iterators. Cleanup errors are not
        // swallowed - a broken iterator.return() (e.g., failing to
        // release a resource) should be visible to the caller.
        await cleanupIterators(
          iterators,
          primaryError,
          pendingPulls,
        );
      }
    },
  };
}

async function cleanupIterators(
  iterators: BatchIterator[],
  primaryError: unknown,
  pendingPulls: Set<BatchIterator>,
): Promise<void> {
  let cleanupError: unknown = kNoMergeError;
  await SafePromiseAllReturnVoid(iterators, async (iterator) => {
    if (iterator.return) {
      try {
        const result = iterator.return();
        if (pendingPulls.has(iterator)) {
          markPromiseAsHandled(result);
        } else {
          await result;
        }
      } catch (err) {
        // Keep the first cleanup error encountered.
        if (cleanupError === kNoMergeError) cleanupError = err;
      }
    }
  });
  if (cleanupError !== kNoMergeError) {
    if (primaryError !== kNoMergeError) {
      // Both a primary error and a cleanup error occurred.
      // Wrap in SuppressedError so neither is lost:
      // .error = primaryError, .suppressed = cleanupError.
      // eslint-disable-next-line no-restricted-syntax
      throw new SuppressedError(primaryError, cleanupError);
    }
    // No primary error - the cleanup error is the only error.
    throw cleanupError;
  }
  if (primaryError !== kNoMergeError) {
    throw primaryError;
  }
}

export {
  array,
  arrayBuffer,
  arrayBufferSync,
  arraySync,
  bytes,
  bytesSync,
  dump,
  dumpSync,
  merge,
  ondrain,
  tap,
  tapSync,
  text,
  textSync,
};
