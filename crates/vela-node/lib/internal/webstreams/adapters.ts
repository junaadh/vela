// Ported from Node.js v26.12.1, lib/internal/webstreams/adapters.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.
// `newWritableStreamFromStreamBase` and `newReadableStreamFromStreamBase` are left out: Vela has no
// StreamBase handles.

const {
  PromisePrototypeThen,
  PromiseResolve,
  PromiseWithResolvers,
  SafePromiseAllReturnVoid,
  SafePromisePrototypeFinally,
  SafeSet,
  StringPrototypeStartsWith,
  Symbol,
  TypeError,
  TypedArrayPrototypeGetBuffer,
  TypedArrayPrototypeGetByteLength,
  TypedArrayPrototypeGetByteOffset,
  Uint8Array,
} = primordials;

import { TextEncoder } from 'node:internal/encoding';
import {
  ReadableStream,
  isReadableStream,
  readableStreamDefaultReaderRead,
  kChunk,
  kClose,
  kError,
  type ReadableStreamDefaultReader,
  type ReadableStreamDefaultController,
  type ReadableByteStreamController,
  type UnderlyingSource,
  type ReadRequest,
} from 'node:internal/webstreams/readablestream';
import {
  WritableStream,
  isWritableStream,
  writableStreamDefaultWriterWriteWithRequest,
  type WritableStreamDefaultWriter,
  type WritableStreamDefaultController,
  type QueuingStrategy,
  type WriteRequest,
} from 'node:internal/webstreams/writablestream';
import { CountQueuingStrategy, ByteLengthQueuingStrategy } from 'node:internal/webstreams/queuingstrategies';
import Writable from 'node:internal/streams/writable';
import Readable from 'node:internal/streams/readable';
import Duplex from 'node:internal/streams/duplex';
import { destroyer as destroy } from 'node:internal/streams/destroy';
import { isDestroyed, isReadable, isWritable, isWritableEnded, type NodeStream as DestroyableStream } from 'node:internal/streams/utils';
import { Buffer } from 'node:buffer';
import type { AbortSignal } from 'node:internal/abort_controller';
import { kResolvedPromise, type PromiseRecord } from 'node:internal/webstreams/util';
import { isAnyArrayBuffer } from 'node:internal/util/types';
import { AbortError, codes } from 'node:internal/errors';
import { getDeprecationWarningEmitter, kEmptyObject, normalizeEncoding, setOwnProperty } from 'node:internal/util';
import { validateBoolean, validateObject, validateOneOf } from 'node:internal/validators';
import { eos, kEosNodeSynchronousCallback, type EosOptions } from 'node:internal/streams/end-of-stream';

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_STREAM_PREMATURE_CLOSE,
} = codes;

interface AdapterOptions {
  highWaterMark?: number;
  encoding?: string;
  objectMode?: boolean;
  signal?: AbortSignal;
  allowHalfOpen?: boolean;
  decodeStrings?: boolean;
}

interface WritableFromNodeOptions {
  [kValidateChunk]?: (chunk: unknown) => void;
  [kDestroyOnSyncError]?: boolean;
}

interface ReadableFromNodeOptions {
  type?: 'bytes';
  strategy?: QueuingStrategy;
}

interface PairFromDuplexOptions extends WritableFromNodeOptions {
  readableType?: 'bytes';
  /** A deprecated alias for `readableType`. */
  type?: 'bytes';
}

/** The one write request every chunk of a destination is counted on. */
interface WriteTracker extends WriteRequest {
  callback: Callback | undefined;
  error: unknown;
  hasError: boolean;
  dispatching: boolean;
  resolve(): void;
  reject(error: unknown): void;
  settle(): void;
}

type Callback = (error?: Error | null) => void;
type Chunks = { chunk: unknown }[];
type NodeReadable = InstanceType<typeof Readable>;
type NodeWritable = InstanceType<typeof Writable> | InstanceType<typeof Duplex>;
type NodeDuplex = InstanceType<typeof Duplex>;
type StreamController = ReadableStreamDefaultController & { byobRequest?: ReadableByteStreamController['byobRequest'] };

const encoder = new TextEncoder();

const kValidateChunk: unique symbol = Symbol('kValidateChunk') as typeof kValidateChunk;
const kDestroyOnSyncError: unique symbol = Symbol('kDestroyOnSyncError') as typeof kDestroyOnSyncError;

// The negative (error) zlib codes and Z_NEED_DICT, named here so that loading the adapters does not
// load zlib (Node reads them from its binding).
const ZLIB_FAILURES = new SafeSet([
  'Z_NEED_DICT',
  'Z_ERRNO',
  'Z_STREAM_ERROR',
  'Z_DATA_ERROR',
  'Z_MEM_ERROR',
  'Z_BUF_ERROR',
  'Z_VERSION_ERROR',
]);

function handleKnownInternalErrors(cause: unknown) {
  const causeCode = (cause as { code?: string } | null | undefined)?.code;
  switch (true) {
    case causeCode === 'ERR_STREAM_PREMATURE_CLOSE': {
      return new AbortError(undefined, { cause });
    }
    case ZLIB_FAILURES.has(causeCode!):
    // Brotli decoder error codes are formatted as 'ERR_' +
    // BrotliDecoderErrorString(), where the latter returns strings like
    // '_ERROR_FORMAT_...', '_ERROR_ALLOC_...', '_ERROR_UNREACHABLE', etc.
    // The resulting JS error codes all start with 'ERR__ERROR_'.
    // Falls through
    case causeCode != null &&
      StringPrototypeStartsWith(causeCode!, 'ERR__ERROR_'): {
      // eslint-disable-next-line no-restricted-syntax
      const error = new TypeError(undefined, { cause });
      setOwnProperty(error, 'code', causeCode);
      return error;
    }
    default:
      return cause;
  }
}

const noop = () => {};

// A single shared write request tracks every chunk written to the
// destination WritableStream, replacing the per-write promise pair that
// writer.ready + writer.write() would allocate. Only one write/writev
// batch is in flight at a time, so one callback slot is enough.
// `promise` is non-undefined so writable-stream queue entries are
// discriminated from kNilRequest by `promise === undefined`;
// `failed`/`failure` latch a write that could not proceed.
function createWriteTracker(getDestination: () => DestroyableStream): WriteTracker {
  return {
    promise: null,
    pending: 0,
    failed: false,
    failure: undefined,
    callback: undefined,
    error: undefined,
    hasError: false,
    dispatching: false,
    resolve() {
      this.pending--;
      if (!this.dispatching && this.pending === 0 &&
          this.callback !== undefined) {
        this.settle();
      }
    },
    reject(error: unknown) {
      this.pending--;
      if (!this.hasError) {
        this.hasError = true;
        this.error = error;
      }
      if (!this.dispatching && this.pending === 0 &&
          this.callback !== undefined) {
        this.settle();
      }
    },
    settle() {
      const callback = this.callback;
      this.callback = undefined;
      let error: unknown;
      if (this.hasError) {
        error = this.error;
        this.hasError = false;
        this.error = undefined;
      } else if (this.failed) {
        error = this.failure;
      }
      this.failed = false;
      this.failure = undefined;
      if (error !== undefined) {
        // Deliver failures in a microtask: this can run while the
        // writable-stream machinery is mid-transition (e.g. inside
        // writableStreamFinishErroring), and the callback typically
        // destroys the stream, which re-enters the machinery.
        PromisePrototypeThen(kResolvedPromise, () => {
          try {
            callback!(error as Error | null | undefined);
          } catch (err) {
            process.nextTick(() => destroy(getDestination(), err));
          }
        });
        return;
      }
      try {
        callback!(error as Error | null | undefined);
      } catch (err) {
        // In a next tick because this can run within a promise context,
        // and any error thrown must not become an unhandled rejection.
        process.nextTick(() => destroy(getDestination(), err));
      }
    },
  };
}

function dispatchWrite(writer: WritableStreamDefaultWriter, chunk: unknown, tracker: WriteTracker) {
  tracker.dispatching = true;
  writableStreamDefaultWriterWriteWithRequest(writer, chunk, tracker);
  tracker.dispatching = false;
  if (tracker.pending === 0)
    tracker.settle();
}

function dispatchWritev(writer: WritableStreamDefaultWriter, chunks: Chunks, tracker: WriteTracker) {
  tracker.dispatching = true;
  for (let i = 0; i < chunks.length; i++)
    writableStreamDefaultWriterWriteWithRequest(writer, chunks[i].chunk, tracker);
  tracker.dispatching = false;
  if (tracker.pending === 0)
    tracker.settle();
}



function newWritableStreamFromStreamWritable(
  streamWritable: NodeWritable,
  options: WritableFromNodeOptions = kEmptyObject,
): WritableStream {
  // Not using the internal/streams/utils isWritableNodeStream utility
  // here because it will return false if streamWritable is a Duplex
  // whose writable option is false. For a Duplex that is not writable,
  // we want it to pass this check but return a closed WritableStream.
  // We check if the given stream is a stream.Writable or http.OutgoingMessage
  const checkIfWritableOrOutgoingMessage =
    streamWritable &&
    typeof streamWritable?.write === 'function' &&
    typeof streamWritable?.on === 'function';
  if (!checkIfWritableOrOutgoingMessage) {
    throw new ERR_INVALID_ARG_TYPE(
      'streamWritable',
      'stream.Writable',
      streamWritable,
    );
  }

  if (isDestroyed(streamWritable) || !isWritable(streamWritable)) {
    const writable = new WritableStream();
    writable.close();
    return writable;
  }

  const highWaterMark = streamWritable.writableHighWaterMark;
  const strategy =
    streamWritable.writableObjectMode ?
      new CountQueuingStrategy({ highWaterMark }) :
      {
        highWaterMark,
        size(chunk: { byteLength?: number; length?: number } | null | undefined) {
          return chunk?.byteLength ?? chunk?.length ?? 1;
        },
      };

  let controller: WritableStreamDefaultController | undefined;
  let backpressurePromise: PromiseRecord<void> | undefined;
  let closed: PromiseRecord<void> | undefined;

  function onDrain() {
    backpressurePromise?.resolve!();
  }

  const cleanup = eos(streamWritable, (error: unknown) => {
    error = handleKnownInternalErrors(error);

    cleanup();
    // This is a protection against non-standard, legacy streams
    // that happen to emit an error event again after finished is called.
    streamWritable.on('error', () => {});
    if (error != null) {
      backpressurePromise?.reject!(error);
      // If closed is not undefined, the error is happening
      // after the WritableStream close has already started.
      // We need to reject it here.
      if (closed !== undefined) {
        closed.reject!(error);
        closed = undefined;
      }
      controller?.error(error);
      controller = undefined;
      return;
    }

    if (closed !== undefined) {
      closed.resolve!();
      closed = undefined;
      return;
    }
    controller?.error(new AbortError());
    controller = undefined;
  });

  streamWritable.on('drain', onDrain);

  return new WritableStream({
    start(c: WritableStreamDefaultController) { controller = c; },

    write(chunk: unknown) {
      try {
        options[kValidateChunk]?.(chunk);
        if (!streamWritable.writableObjectMode && isAnyArrayBuffer(chunk)) {
          chunk = new Uint8Array(chunk);
        }
        if (streamWritable.writableNeedDrain || !streamWritable.write(chunk)) {
          backpressurePromise = PromiseWithResolvers<void>();
          if (!streamWritable.writableNeedDrain) {
            backpressurePromise.resolve!();
          }
          return SafePromisePrototypeFinally(
            backpressurePromise.promise, () => {
              backpressurePromise = undefined;
            });
        }
      } catch (error) {
        // When the kDestroyOnSyncError flag is set (e.g. for
        // CompressionStream), a sync throw must also destroy the
        // stream so the readable side is errored too. Without this
        // the readable side hangs forever. This replicates the
        // TransformStream semantics: error both sides on any throw
        // in the transform path.
        if (options[kDestroyOnSyncError]) {
          destroy(streamWritable, error);
        }
        throw error;
      }
    },

    abort(reason: unknown) {
      destroy(streamWritable, reason);
    },

    close() {
      if (closed === undefined && !isWritableEnded(streamWritable)) {
        closed = PromiseWithResolvers<void>();
        streamWritable.end();
        return closed!.promise!;
      }

      controller = undefined;
      return PromiseResolve();
    },
  }, strategy);
}

function newStreamWritableFromWritableStream(
  writableStream: WritableStream,
  options: AdapterOptions = kEmptyObject,
): InstanceType<typeof Writable> {
  if (!isWritableStream(writableStream)) {
    throw new ERR_INVALID_ARG_TYPE(
      'writableStream',
      'WritableStream',
      writableStream);
  }

  validateObject(options, 'options');
  const {
    highWaterMark,
    decodeStrings = true,
    objectMode = false,
    signal,
  } = options;

  validateBoolean(objectMode, 'options.objectMode');
  validateBoolean(decodeStrings, 'options.decodeStrings');

  const writer = writableStream.getWriter();
  let closed = false;
  const writeTracker = createWriteTracker(() => writable);

  const writable: InstanceType<typeof Writable> = new Writable({
    highWaterMark,
    objectMode,
    decodeStrings,
    signal,

    writev(chunks: Chunks, callback: Callback) {
      writeTracker.callback = callback;
      dispatchWritev(writer, chunks, writeTracker);
    },

    write(chunk: unknown, encoding: string, callback: Callback) {
      if (typeof chunk === 'string' && decodeStrings && !objectMode) {
        const enc = normalizeEncoding(encoding);

        if (enc === 'utf8') {
          chunk = encoder.encode(chunk);
        } else {
          const buffer = Buffer.from(chunk, encoding);
          chunk = new Uint8Array(
            TypedArrayPrototypeGetBuffer(buffer),
            TypedArrayPrototypeGetByteOffset(buffer),
            TypedArrayPrototypeGetByteLength(buffer),
          );
        }
      }

      writeTracker.callback = callback;
      dispatchWrite(writer, chunk, writeTracker);
    },

    destroy(error: Error | null, callback: Callback) {
      function done() {
        try {
          callback(error as Error | null | undefined);
        } catch (error) {
          // In a next tick because this is happening within
          // a promise context, and if there are any errors
          // thrown we don't want those to cause an unhandled
          // rejection. Let's just escape the promise and
          // handle it separately.
          process.nextTick(() => { throw error; });
        }
      }

      if (!closed) {
        if (error != null) {
          PromisePrototypeThen(
            writer.abort(error)!,
            done,
            done);
        } else {
          PromisePrototypeThen(
            writer.close()!,
            done,
            done);
        }
        return;
      }

      done();
    },

    final(callback: Callback) {
      function done(error?: unknown) {
        try {
          callback(error as Error | null | undefined);
        } catch (error) {
          // In a next tick because this is happening within
          // a promise context, and if there are any errors
          // thrown we don't want those to cause an unhandled
          // rejection. Let's just escape the promise and
          // handle it separately.
          process.nextTick(() => destroy(writable, error));
        }
      }

      if (!closed) {
        PromisePrototypeThen(
          writer.close()!,
          done,
          done);
      }
    },
  });

  PromisePrototypeThen(
    writer.closed,
    () => {
      // If the WritableStream closes before the stream.Writable has been
      // ended, we signal an error on the stream.Writable.
      closed = true;
      if (!isWritableEnded(writable))
        destroy(writable, new ERR_STREAM_PREMATURE_CLOSE());
    },
    (error) => {
      // If the WritableStream errors before the stream.Writable has been
      // destroyed, signal an error on the stream.Writable.
      closed = true;
      destroy(writable, error);
    });

  return writable;
}

const kErrorSentinelAttached: unique symbol = Symbol('kErrorSentinelAttached') as typeof kErrorSentinelAttached;

function newReadableStreamFromStreamReadable(
  streamReadable: NodeReadable,
  options: ReadableFromNodeOptions = kEmptyObject,
): ReadableStream {
  // Not using the internal/streams/utils isReadableNodeStream utility
  // here because it will return false if streamReadable is a Duplex
  // whose readable option is false. For a Duplex that is not readable,
  // we want it to pass this check but return a closed ReadableStream.
  if (typeof streamReadable?._readableState !== 'object') {
    throw new ERR_INVALID_ARG_TYPE(
      'streamReadable',
      'stream.Readable',
      streamReadable);
  }
  validateObject(options, 'options');
  if (options.type !== undefined) {
    validateOneOf(options.type, 'options.type', ['bytes', undefined]);
  }

  const isBYOB = options.type === 'bytes';
  let controller: StreamController;
  let wasCanceled = false;
  let strategy: QueuingStrategy | undefined;

  /** @type {UnderlyingSource} */
  const underlyingSource: UnderlyingSource & { __proto__: null } = {
    __proto__: null,
    type: isBYOB ? 'bytes' : undefined,
    start(c: unknown) { controller = c as StreamController; },
    cancel(reason: unknown) {
      wasCanceled = true;
      destroy(streamReadable, reason);
    },
  };

  const readable = isReadable(streamReadable);
  const objectMode = streamReadable.readableObjectMode;
  if (readable) {
    underlyingSource.pull = function pull() {
      streamReadable.resume();
    };

    const highWaterMark = streamReadable.readableHighWaterMark;
    strategy = isBYOB ? { highWaterMark } :
      options.strategy ?? new (objectMode ? CountQueuingStrategy : ByteLengthQueuingStrategy)({ highWaterMark });
  }
  const readableStream = new ReadableStream(underlyingSource, strategy);

  // When adapting a Duplex as a ReadableStream, readable completion should not
  // wait for a half-open writable side to finish as well.
  let cleanup = noop;
  cleanup = eos(streamReadable, {
    __proto__: null,
    writable: false,
    [kEosNodeSynchronousCallback]: true,
  } as EosOptions & { __proto__: null }, (error: unknown) => {
    error = handleKnownInternalErrors(error);

    // If eos calls the callback synchronously, cleanup is still a no-op here.
    cleanup();

    if (!(kErrorSentinelAttached in streamReadable)) {
      // This is a protection against non-standard, legacy streams
      // that happen to emit an error event again after finished is called.
      streamReadable.on('error', noop);
      (streamReadable as NodeReadable & { [kErrorSentinelAttached]?: boolean })[kErrorSentinelAttached] = true;
    }
    if (wasCanceled) {
      return;
    }
    wasCanceled = true;
    if (error)
      return controller.error(error);
    controller.close();
    if (isBYOB)
      controller.byobRequest?.respond(0);
  });

  if (wasCanceled) {
    // `eos` called the callback synchronously
    cleanup();
  } else if (readable) {
    streamReadable.pause();

    streamReadable.on('data', function onData(chunk: unknown) {
      if (wasCanceled) return;
      // Copy the Buffer to detach it from the pool.
      if (Buffer.isBuffer(chunk) && !objectMode)
        chunk = new Uint8Array(chunk);
      controller.enqueue(chunk);
      if (controller.desiredSize! <= 0)
        streamReadable.pause();
    });
  }

  return readableStream;
}

function newStreamReadableFromReadableStream(
  readableStream: ReadableStream,
  options: AdapterOptions = kEmptyObject,
): InstanceType<typeof Readable> {
  if (!isReadableStream(readableStream)) {
    throw new ERR_INVALID_ARG_TYPE(
      'readableStream',
      'ReadableStream',
      readableStream);
  }

  validateObject(options, 'options');
  const {
    highWaterMark,
    encoding,
    objectMode = false,
    signal,
  } = options;

  if (encoding !== undefined && !Buffer.isEncoding(encoding))
    throw new ERR_INVALID_ARG_VALUE('options.encoding', encoding);
  validateBoolean(objectMode, 'options.objectMode');

  const reader = readableStream.getReader() as ReadableStreamDefaultReader;
  let closed = false;
  let readRequest: ReadRequest | undefined;
  let pendingChunk: unknown;

  function forwardChunk() {
    const chunk = pendingChunk;
    pendingChunk = undefined;
    readable.push(chunk);
  }

  const readable: InstanceType<typeof Readable> = new Readable({
    objectMode,
    highWaterMark,
    encoding,
    signal,

    read() {
      // At most one read is in flight (Readable does not call read()
      // again before push()), so a single reused read request replaces
      // the promise, read-result object, and reaction closures that
      // reader.read() would allocate per chunk. The chunk is forwarded
      // in a microtask to keep the old reaction position: a sync push
      // could deliver a chunk that an error or destroy should beat.
      readRequest ??= {
        [kChunk](chunk: unknown) {
          pendingChunk = chunk;
          PromisePrototypeThen(kResolvedPromise, forwardChunk);
        },
        [kClose]() {
          readable.push(null);
        },
        [kError](error: unknown) {
          destroy(readable, error);
        },
      };
      readableStreamDefaultReaderRead(reader, readRequest);
    },

    destroy(error: Error | null, callback: Callback) {
      function done() {
        try {
          callback(error as Error | null | undefined);
        } catch (error) {
          // In a next tick because this is happening within
          // a promise context, and if there are any errors
          // thrown we don't want those to cause an unhandled
          // rejection. Let's just escape the promise and
          // handle it separately.
          process.nextTick(() => { throw error; });
        }
      }

      if (!closed) {
        PromisePrototypeThen(
          reader.cancel(error),
          done,
          done);
        return;
      }
      done();
    },
  });

  PromisePrototypeThen(
    reader.closed,
    () => {
      closed = true;
    },
    (error) => {
      closed = true;
      destroy(readable, error);
    });

  return readable;
}

const emitDEP0201 = getDeprecationWarningEmitter(
  'DEP0201',
  "Passing 'options.type' to Duplex.toWeb() is deprecated. " +
      "To specify the ReadableStream type, use 'options.readableType'.",
  newReadableWritablePairFromDuplex);


function newReadableWritablePairFromDuplex(
  duplex: NodeDuplex,
  options: PairFromDuplexOptions = kEmptyObject,
): { readable: ReadableStream; writable: WritableStream } {
  // Not using the internal/streams/utils isWritableNodeStream and
  // isReadableNodeStream utilities here because they will return false
  // if the duplex was created with writable or readable options set to
  // false. Instead, we'll check the readable and writable state after
  // and return closed WritableStream or closed ReadableStream as
  // necessary.
  if (typeof duplex?._writableState !== 'object' ||
      typeof duplex?._readableState !== 'object') {
    throw new ERR_INVALID_ARG_TYPE('duplex', 'stream.Duplex', duplex);
  }

  validateObject(options, 'options');

  const readableOptions: ReadableFromNodeOptions & { __proto__: null } = {
    __proto__: null,
    type: options.readableType,
  };

  if (options.readableType == null && options.type != null) {
    // 'options.type' is a deprecated alias for 'options.readableType'
    emitDEP0201();
    readableOptions.type = options.type;
  }

  if (isDestroyed(duplex)) {
    const writable = new WritableStream();
    const readable = new ReadableStream({ type: readableOptions.type });
    writable.close();
    readable.cancel();
    return { readable, writable };
  }

  const writableOptions: WritableFromNodeOptions & { __proto__: null } = {
    __proto__: null,
    [kValidateChunk]: options[kValidateChunk],
    [kDestroyOnSyncError]: options[kDestroyOnSyncError],
  };

  const writable =
    isWritable(duplex) ?
      newWritableStreamFromStreamWritable(duplex, writableOptions) :
      new WritableStream();

  if (!isWritable(duplex))
    writable.close();

  const readable =
    isReadable(duplex) ?
      newReadableStreamFromStreamReadable(duplex, readableOptions) :
      new ReadableStream({ type: readableOptions.type });

  if (!isReadable(duplex))
    readable.cancel();

  return { writable, readable };
}

function newStreamDuplexFromReadableWritablePair(
  pair: { readable?: ReadableStream; writable?: WritableStream } = kEmptyObject,
  options: AdapterOptions = kEmptyObject,
): InstanceType<typeof Duplex> {
  validateObject(pair, 'pair');
  const {
    readable: readableStream,
    writable: writableStream,
  } = pair;

  if (!isReadableStream(readableStream)) {
    throw new ERR_INVALID_ARG_TYPE(
      'pair.readable',
      'ReadableStream',
      readableStream);
  }
  if (!isWritableStream(writableStream)) {
    throw new ERR_INVALID_ARG_TYPE(
      'pair.writable',
      'WritableStream',
      writableStream);
  }

  validateObject(options, 'options');
  const {
    allowHalfOpen = false,
    objectMode = false,
    encoding,
    decodeStrings = true,
    highWaterMark,
    signal,
  } = options;

  validateBoolean(objectMode, 'options.objectMode');
  if (encoding !== undefined && !Buffer.isEncoding(encoding))
    throw new ERR_INVALID_ARG_VALUE('options.encoding', encoding);

  const writer = writableStream.getWriter();
  const reader = readableStream.getReader() as ReadableStreamDefaultReader;
  let writableClosed = false;
  let readableClosed = false;
  let readRequest: ReadRequest | undefined;
  let pendingChunk: unknown;
  const writeTracker = createWriteTracker(() => duplex);

  function forwardChunk() {
    const chunk = pendingChunk;
    pendingChunk = undefined;
    duplex.push(chunk);
  }

  const duplex: InstanceType<typeof Duplex> = new Duplex({
    allowHalfOpen,
    highWaterMark,
    objectMode,
    encoding,
    decodeStrings,
    signal,

    writev(chunks: Chunks, callback: Callback) {
      writeTracker.callback = callback;
      dispatchWritev(writer, chunks, writeTracker);
    },

    write(chunk: unknown, encoding: string, callback: Callback) {
      if (typeof chunk === 'string' && decodeStrings && !objectMode) {
        const enc = normalizeEncoding(encoding);

        if (enc === 'utf8') {
          chunk = encoder.encode(chunk);
        } else {
          const buffer = Buffer.from(chunk, encoding);
          chunk = new Uint8Array(
            TypedArrayPrototypeGetBuffer(buffer),
            TypedArrayPrototypeGetByteOffset(buffer),
            TypedArrayPrototypeGetByteLength(buffer),
          );
        }
      }

      writeTracker.callback = callback;
      dispatchWrite(writer, chunk, writeTracker);
    },

    final(callback: Callback) {
      function done(error?: unknown) {
        try {
          callback(error as Error | null | undefined);
        } catch (error) {
          // In a next tick because this is happening within
          // a promise context, and if there are any errors
          // thrown we don't want those to cause an unhandled
          // rejection. Let's just escape the promise and
          // handle it separately.
          process.nextTick(() => destroy(duplex, error));
        }
      }

      if (!writableClosed) {
        PromisePrototypeThen(
          writer.close()!,
          done,
          done);
      }
    },

    read() {
      // Same single-in-flight reused read request as
      // newStreamReadableFromReadableStream().
      readRequest ??= {
        [kChunk](chunk: unknown) {
          pendingChunk = chunk;
          PromisePrototypeThen(kResolvedPromise, forwardChunk);
        },
        [kClose]() {
          duplex.push(null);
        },
        [kError](error: unknown) {
          destroy(duplex, error);
        },
      };
      readableStreamDefaultReaderRead(reader, readRequest);
    },

    destroy(error: Error | null, callback: Callback) {
      function done() {
        try {
          callback(error as Error | null | undefined);
        } catch (error) {
          // In a next tick because this is happening within
          // a promise context, and if there are any errors
          // thrown we don't want those to cause an unhandled
          // rejection. Let's just escape the promise and
          // handle it separately.
          process.nextTick(() => { throw error; });
        }
      }

      async function closeWriter() {
        if (!writableClosed)
          await writer.abort(error);
      }

      async function closeReader() {
        if (!readableClosed)
          await reader.cancel(error);
      }

      if (!writableClosed || !readableClosed) {
        PromisePrototypeThen(
          SafePromiseAllReturnVoid([
            closeWriter(),
            closeReader(),
          ]),
          done,
          done);
        return;
      }

      done();
    },
  });

  PromisePrototypeThen(
    writer.closed,
    () => {
      writableClosed = true;
      if (!isWritableEnded(duplex))
        destroy(duplex, new ERR_STREAM_PREMATURE_CLOSE());
    },
    (error) => {
      writableClosed = true;
      readableClosed = true;
      destroy(duplex, error);
    });

  PromisePrototypeThen(
    reader.closed,
    () => {
      readableClosed = true;
    },
    (error) => {
      writableClosed = true;
      readableClosed = true;
      destroy(duplex, error);
    });

  return duplex;
}

const adapters = {
  newWritableStreamFromStreamWritable,
  newReadableStreamFromStreamReadable,
  newStreamWritableFromWritableStream,
  newStreamReadableFromReadableStream,
  newReadableWritablePairFromDuplex,
  newStreamDuplexFromReadableWritablePair,
  kValidateChunk,
  kDestroyOnSyncError,
};

export {
  newWritableStreamFromStreamWritable,
  newReadableStreamFromStreamReadable,
  newStreamWritableFromWritableStream,
  newStreamReadableFromReadableStream,
  newReadableWritablePairFromDuplex,
  newStreamDuplexFromReadableWritablePair,
  kValidateChunk,
  kDestroyOnSyncError,
};
export default adapters;
export { adapters as 'module.exports' };
