// Ported from https://github.com/mafintosh/pump with
// permission from the author, Mathias Buus (@mafintosh).
// Ported from Node.js v26.12.1, lib/internal/streams/pipeline.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  ArrayIsArray,
  FunctionPrototypeCall,
  Promise,
  Boolean,
} = primordials;
// A unique symbol keeps its type only in a binding that declares it.
const SymbolAsyncIterator: typeof globalThis.Symbol.asyncIterator = primordials.SymbolAsyncIterator;
const SymbolDispose: typeof globalThis.Symbol.dispose = primordials.SymbolDispose;

import { eos } from 'node:internal/streams/end-of-stream';
import { once } from 'node:internal/util';
import destroyImpl from 'node:internal/streams/destroy';
import Duplex from 'node:internal/streams/duplex';
import {
  AbortError,
  aggregateTwoErrors,
  codes,
} from 'node:internal/errors';
const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_RETURN_VALUE,
  ERR_MISSING_ARGS,
  ERR_STREAM_DESTROYED,
  ERR_STREAM_PREMATURE_CLOSE,
  ERR_STREAM_UNABLE_TO_PIPE,
} = codes;
import {
  validateFunction,
  validateAbortSignal,
} from 'node:internal/validators';
import {
  isIterable,
  isReadable,
  isReadableNodeStream,
  isNodeStream,
  isTransformStream,
  isWebStream,
  isReadableStream,
  isReadableFinished,
  type NodeStream,
  type WebStreamLike,
} from 'node:internal/streams/utils';
import { AbortController, type AbortSignal } from 'node:internal/abort_controller';

type PassThroughModule = typeof import('node:internal/streams/passthrough');
type ReadableModule = typeof import('node:internal/streams/readable');
type AbortListenerModule = typeof import('node:internal/events/abort_listener');

let PassThrough: PassThroughModule['default'] | undefined;
let Readable: ReadableModule['default'] | undefined;
let addAbortListener: AbortListenerModule['addAbortListener'] | undefined;

/** Options passed to `pipelineImpl` (used by `stream/promises.pipeline`). */
export interface PipelineOptions {
  signal?: AbortSignal;
  end?: boolean;
}

/** Completion callback passed to `pipeline()` and `pipelineImpl()`. */
export type PipelineCallback = (err?: unknown, value?: unknown) => void;

interface WebStreamWriter {
  ready: Promise<void>;
  write(chunk: unknown): Promise<void>;
  close(): Promise<void>;
  abort(reason?: unknown): Promise<void>;
}

interface WebWritableStreamLike extends WebStreamLike {
  getWriter(): WebStreamWriter;
}

interface WebTransformStreamLike extends WebStreamLike {
  readable: AsyncIterable<unknown> & WebStreamLike;
  writable: WebWritableStreamLike;
}

function getErrorCode(err: unknown): unknown {
  return err != null && typeof err === 'object' && 'code' in err ? err.code : undefined;
}

function getErrorName(err: unknown): unknown {
  return err != null && typeof err === 'object' && 'name' in err ? err.name : undefined;
}

function isClosedOrDestroyed(obj: unknown): boolean {
  if (obj == null || (typeof obj !== 'object' && typeof obj !== 'function')) {
    return false;
  }
  return ('closed' in obj && Boolean(obj.closed)) ||
    ('destroyed' in obj && Boolean(obj.destroyed));
}

function getThenProperty(
  value: unknown,
): ((onFulfilled: (v: unknown) => void, onRejected: (e: unknown) => void) => unknown) | undefined {
  if (value != null && (typeof value === 'object' || typeof value === 'function') && 'then' in value) {
    const then = value.then;
    if (typeof then === 'function') {
      return then as (onFulfilled: (v: unknown) => void, onRejected: (e: unknown) => void) => unknown;
    }
  }
  return undefined;
}

function destroyer(
  stream: NodeStream,
  reading: boolean,
  writing: boolean,
): { destroy: (err?: unknown) => void; cleanup: () => void } {
  let finished = false;
  stream.on('close', () => {
    finished = true;
  });

  const cleanup = eos(stream, { readable: reading, writable: writing }, (err) => {
    finished = !err;
  });

  return {
    destroy: (err?: unknown): void => {
      if (finished) return;
      finished = true;
      destroyImpl.destroyer(stream, err || new ERR_STREAM_DESTROYED('pipe'));
    },
    cleanup,
  };
}

function popCallback(streams: unknown[]): PipelineCallback {
  // Streams should never be an empty array. It should always contain at least
  // a single stream. Therefore optimize for the average case instead of
  // checking for length === 0 as well.
  const last = streams[streams.length - 1];
  validateFunction(last, 'streams[stream.length - 1]');
  return streams.pop() as PipelineCallback;
}

function makeAsyncIterable(val: unknown): Iterable<unknown> | AsyncIterable<unknown> {
  if (isIterable(val)) {
    return val;
  } else if (isReadableNodeStream(val)) {
    // Legacy streams are not Iterable.
    return fromReadable(val);
  }
  throw new ERR_INVALID_ARG_TYPE(
    'val', ['Readable', 'Iterable', 'AsyncIterable'], val);
}

async function* fromReadable(val: NodeStream): AsyncGenerator<unknown, void, unknown> {
  Readable ??= (require('node:internal/streams/readable') as ReadableModule).default;
  yield* Readable.prototype[SymbolAsyncIterator].call(val as InstanceType<ReadableModule['default']>);
}

async function pumpToNode(
  iterable: Iterable<unknown> | AsyncIterable<unknown>,
  writable: NodeStream,
  finish: (err?: unknown) => void,
  { end }: { end: boolean },
): Promise<void> {
  let error: unknown;
  let onresolve: (() => void) | null = null;

  const resume = (err?: unknown): void => {
    if (err) {
      error = err;
    }

    if (onresolve) {
      const callback = onresolve;
      onresolve = null;
      callback();
    }
  };

  const wait = (): Promise<void> => new Promise<void>((resolve, reject) => {
    if (error) {
      reject(error);
    } else {
      onresolve = (): void => {
        if (error) {
          reject(error);
        } else {
          resolve();
        }
      };
    }
  });

  writable.on('drain', resume);
  const cleanup = eos(writable, { readable: false }, resume);

  try {
    if (writable.writableNeedDrain) {
      await wait();
    }

    for await (const chunk of iterable) {
      if (!writable.write!(chunk)) {
        await wait();
      }
    }

    if (end) {
      writable.end!();
      await wait();
    }

    finish();
  } catch (err) {
    finish(error !== err ? aggregateTwoErrors(error, err) : err);
  } finally {
    cleanup();
    writable.off('drain', resume);
  }
}

async function pumpToWeb(
  readable: Iterable<unknown> | AsyncIterable<unknown>,
  writable: WebStreamLike,
  finish: (err?: unknown) => void,
  { end }: { end: boolean },
): Promise<void> {
  const target: WebWritableStreamLike = isTransformStream(writable) ?
    (writable as WebTransformStreamLike).writable :
    writable as WebWritableStreamLike;
  // https://streams.spec.whatwg.org/#example-manual-write-with-backpressure
  const writer = target.getWriter();
  try {
    for await (const chunk of readable) {
      await writer.ready;
      writer.write(chunk).catch(() => {});
    }

    await writer.ready;

    if (end) {
      await writer.close();
    }

    finish();
  } catch (err) {
    try {
      await writer.abort(err);
      finish(err);
    } catch (err) {
      finish(err);
    }
  }
}

function pipeline(...streams: unknown[]): unknown {
  return pipelineImpl(streams, once(popCallback(streams)));
}

function pipelineImpl(
  streams: unknown[],
  callback: PipelineCallback,
  opts?: PipelineOptions,
): unknown {
  if (streams.length === 1 && ArrayIsArray(streams[0])) {
    streams = streams[0];
  }

  if (streams.length < 2) {
    throw new ERR_MISSING_ARGS('streams');
  }

  const ac = new AbortController();
  const signal = ac.signal;
  const outerSignal = opts?.signal;

  // Need to cleanup event listeners if last stream is readable
  // https://github.com/nodejs/node/issues/35452
  const lastStreamCleanup: (() => void)[] = [];

  validateAbortSignal(outerSignal, 'options.signal');

  function abort(): void {
    finishImpl(new AbortError(undefined, { cause: outerSignal?.reason }));
  }

  addAbortListener ??= (require('node:internal/events/abort_listener') as AbortListenerModule).addAbortListener;
  let disposable: Disposable | undefined;
  if (outerSignal) {
    disposable = addAbortListener(outerSignal, abort);
  }

  let error: unknown;
  let value: unknown;
  const destroys: ((err?: unknown) => void)[] = [];

  let finishCount = 0;

  function finish(err?: unknown): void {
    finishImpl(err, --finishCount === 0);
  }

  function finishOnlyHandleError(err?: unknown): void {
    finishImpl(err, false);
  }

  function finishImpl(err?: unknown, final?: boolean): void {
    if (
      err &&
      (!error ||
       getErrorCode(error) === 'ERR_STREAM_PREMATURE_CLOSE' ||
       getErrorName(error) === 'AbortError')
    ) {
      error = err;
    }

    if (!error && !final) {
      return;
    }

    while (destroys.length) {
      destroys.shift()!(error);
    }

    disposable?.[SymbolDispose]();
    ac.abort();

    if (final) {
      if (!error) {
        lastStreamCleanup.forEach((fn) => fn());
      }
      process.nextTick(callback, error, value);
    }
  }

  let ret: unknown;
  for (let i = 0; i < streams.length; i++) {
    const stream = streams[i];
    const reading = i < streams.length - 1;
    const writing = i > 0;
    const next = i + 1 < streams.length ? streams[i + 1] : null;
    const end = reading || opts?.end !== false;
    const isLastStream = i === streams.length - 1;

    if (isNodeStream(stream)) {
      if (next !== null && isClosedOrDestroyed(next)) {
        throw new ERR_STREAM_UNABLE_TO_PIPE();
      }

      if (end) {
        const { destroy, cleanup } = destroyer(stream, reading, writing);
        destroys.push(destroy);

        if (isReadable(stream) && isLastStream) {
          lastStreamCleanup.push(cleanup);
        }
      }

      // Catch stream errors that occur after pipe/pump has completed.
      const onError = (err: unknown): void => {
        if (
          err &&
          getErrorName(err) !== 'AbortError' &&
          getErrorCode(err) !== 'ERR_STREAM_PREMATURE_CLOSE'
        ) {
          finishOnlyHandleError(err);
        }
      };
      stream.on('error', onError);
      if (isReadable(stream) && isLastStream) {
        lastStreamCleanup.push(() => {
          stream.removeListener('error', onError);
        });
      }
    }

    if (i === 0) {
      if (typeof stream === 'function') {
        ret = (stream as (opts: { signal: AbortSignal }) => unknown)({ signal });
        if (!isIterable(ret)) {
          throw new ERR_INVALID_RETURN_VALUE(
            'Iterable, AsyncIterable or Stream', 'source', ret);
        }
      } else if (isIterable(stream) || isReadableNodeStream(stream) || isTransformStream(stream)) {
        ret = stream;
      } else {
        ret = Duplex.from(stream);
      }
    } else if (typeof stream === 'function') {
      if (isTransformStream(ret)) {
        ret = makeAsyncIterable(ret.readable);
      } else {
        ret = makeAsyncIterable(ret);
      }
      ret = (stream as (src: Iterable<unknown> | AsyncIterable<unknown>, opts: { signal: AbortSignal }) => unknown)(
        ret as Iterable<unknown> | AsyncIterable<unknown>,
        { signal },
      );

      if (reading) {
        if (!isIterable(ret, true)) {
          throw new ERR_INVALID_RETURN_VALUE(
            'AsyncIterable', `transform[${i - 1}]`, ret);
        }
      } else {
        PassThrough ??= (require('node:internal/streams/passthrough') as PassThroughModule).default;

        // If the last argument to pipeline is not a stream
        // we must create a proxy stream so that pipeline(...)
        // always returns a stream which can be further
        // composed through `.pipe(stream)`.

        const pt = new PassThrough({
          objectMode: true,
        });

        // Handle Promises/A+ spec, `then` could be a getter that throws on
        // second use.
        const then = getThenProperty(ret);
        if (then !== undefined) {
          finishCount++;
          FunctionPrototypeCall(
            then,
            ret,
            (val: unknown) => {
              value = val;
              if (val != null) {
                pt.write(val);
              }
              if (end) {
                pt.end();
              }
              process.nextTick(finish);
            },
            (err: unknown) => {
              pt.destroy(err);
              process.nextTick(finish, err);
            },
          );
        } else if (isIterable(ret, true)) {
          finishCount++;
          pumpToNode(ret, pt, finish, { end });
        } else if (isReadableStream(ret) || isTransformStream(ret)) {
          const toRead = (ret.readable || ret) as AsyncIterable<unknown>;
          finishCount++;
          pumpToNode(toRead, pt, finish, { end });
        } else {
          throw new ERR_INVALID_RETURN_VALUE(
            'AsyncIterable or Promise', 'destination', ret);
        }

        ret = pt;

        const { destroy, cleanup } = destroyer(pt, false, true);
        destroys.push(destroy);
        if (isLastStream) {
          lastStreamCleanup.push(cleanup);
        }
      }
    } else if (isNodeStream(stream)) {
      if (isReadableNodeStream(ret)) {
        finishCount += 2;
        const cleanup = pipe(ret, stream, finish, finishOnlyHandleError, { end });
        if (isReadable(stream) && isLastStream) {
          lastStreamCleanup.push(cleanup);
        }
      } else if (isTransformStream(ret) || isReadableStream(ret)) {
        const toRead = (ret.readable || ret) as AsyncIterable<unknown>;
        finishCount++;
        pumpToNode(toRead, stream, finish, { end });
      } else if (isIterable(ret)) {
        finishCount++;
        pumpToNode(ret, stream, finish, { end });
      } else {
        throw new ERR_INVALID_ARG_TYPE(
          'val', ['Readable', 'Iterable', 'AsyncIterable', 'ReadableStream', 'TransformStream'], ret);
      }
      ret = stream;
    } else if (isWebStream(stream)) {
      if (isReadableNodeStream(ret)) {
        finishCount++;
        pumpToWeb(makeAsyncIterable(ret), stream, finish, { end });
      } else if (isReadableStream(ret) || isIterable(ret)) {
        finishCount++;
        pumpToWeb(ret as Iterable<unknown> | AsyncIterable<unknown>, stream, finish, { end });
      } else if (isTransformStream(ret)) {
        finishCount++;
        pumpToWeb(ret.readable as AsyncIterable<unknown>, stream, finish, { end });
      } else {
        throw new ERR_INVALID_ARG_TYPE(
          'val', ['Readable', 'Iterable', 'AsyncIterable', 'ReadableStream', 'TransformStream'], ret);
      }
      ret = stream;
    } else {
      ret = Duplex.from(stream);
    }
  }

  if (signal?.aborted || outerSignal?.aborted) {
    process.nextTick(abort);
  }

  return ret;
}

function pipe(
  src: NodeStream,
  dst: NodeStream,
  finish: (err?: unknown) => void,
  finishOnlyHandleError: (err?: unknown) => void,
  { end }: { end: boolean },
): () => void {
  let ended = false;
  dst.on('close', () => {
    if (!ended) {
      // Finish if the destination closes before the source has completed.
      finishOnlyHandleError(new ERR_STREAM_PREMATURE_CLOSE());
    }
  });

  src.pipe!(dst, { end: false }); // If end is true we already will have a listener to end dst.

  if (end) {
    // Compat. Before node v10.12.0 stdio used to throw an error so
    // pipe() did/does not end() stdio destinations.
    // Now they allow it but "secretly" don't close the underlying fd.

    const endFn = (): void => {
      ended = true;
      dst.end!();
    };

    if (isReadableFinished(src)) { // End the destination if the source has already ended.
      process.nextTick(endFn);
    } else {
      src.once('end', endFn);
    }
  } else {
    finish();
  }

  eos(src, { readable: true, writable: false }, (err) => {
    const rState = src._readableState;
    if (
      err &&
      err.code === 'ERR_STREAM_PREMATURE_CLOSE' &&
      (rState?.ended && !rState.errored && !rState.errorEmitted)
    ) {
      // Some readable streams will emit 'close' before 'end'. However, since
      // this is on the readable side 'end' should still be emitted if the
      // stream has been ended and no error emitted. This should be allowed in
      // favor of backwards compatibility. Since the stream is piped to a
      // destination this should not result in any observable difference.
      // We don't need to check if this is a writable premature close since
      // eos will only fail with premature close on the reading side for
      // duplex streams.
      src
        .once('end', finish)
        .once('error', finish);
    } else {
      finish(err);
    }
  });
  return eos(dst, { readable: false, writable: true }, finish);
}

export default { pipelineImpl, pipeline };
export { pipelineImpl, pipeline };
