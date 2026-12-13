// Ported from Node.js v26.12.1, lib/internal/streams/duplexify.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and lazy loading of `node:internal/blob` (not yet ported).

const {
  FunctionPrototypeCall,
  PromiseWithResolvers,
} = primordials;

import {
  isReadable,
  isWritable,
  isIterable,
  isNodeStream,
  isReadableNodeStream,
  isWritableNodeStream,
  isDuplexNodeStream,
  isReadableStream,
  isWritableStream,
  type NodeStream,
  type WebStreamLike,
} from 'node:internal/streams/utils';
import { eos } from 'node:internal/streams/end-of-stream';
import {
  AbortError,
  codes,
} from 'node:internal/errors';
const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_RETURN_VALUE,
} = codes;
import { destroyer } from 'node:internal/streams/destroy';
import Duplex, {
  type Duplex as DuplexInstance,
  type DuplexOptions,
  type ReadableWritablePair,
} from 'node:internal/streams/duplex';
import Readable from 'node:internal/streams/readable';
import Writable, { type WriteCallback } from 'node:internal/streams/writable';
import from from 'node:internal/streams/from';
import { AbortController, type AbortSignal } from 'node:internal/abort_controller';

interface BlobLike {
  arrayBuffer(): Promise<ArrayBuffer>;
}

interface InternalBlobModule {
  isBlob(object: unknown): object is BlobLike;
}

let isBlobFn: InternalBlobModule['isBlob'] | null | undefined;
function isBlob(object: unknown): object is BlobLike {
  if (object === null || typeof object !== 'object') {
    return false;
  }
  if (isBlobFn === undefined) {
    try {
      isBlobFn = (require('node:internal/blob') as InternalBlobModule).isBlob;
    } catch {
      isBlobFn = null;
    }
  }
  return isBlobFn !== null && isBlobFn(object);
}

interface ReadableWritablePairCandidate {
  readable?: unknown;
  writable?: unknown;
}

function isPairObject(value: unknown): value is ReadableWritablePairCandidate {
  return value != null && (typeof value === 'object' || typeof value === 'function');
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

// This is needed for pre node 17.
class Duplexify extends Duplex {
  constructor(options?: DuplexOptions) {
    super(options);

    // https://github.com/nodejs/node/pull/34385

    if (options?.readable === false) {
      this._readableState.readable = false;
      this._readableState.ended = true;
      this._readableState.endEmitted = true;
    }

    if (options?.writable === false) {
      this._writableState.writable = false;
      this._writableState.ending = true;
      this._writableState.ended = true;
      this._writableState.finished = true;
    }
  }
}

interface DuplexifyPair {
  __proto__?: null;
  readable?: NodeStream | false;
  writable?: NodeStream | false;
}

function duplexify(body: unknown, name?: string): DuplexInstance {
  if (isDuplexNodeStream(body)) {
    return body as DuplexInstance;
  }

  if (isReadableNodeStream(body)) {
    return _duplexify({ __proto__: null, readable: body });
  }

  if (isWritableNodeStream(body)) {
    return _duplexify({ __proto__: null, writable: body });
  }

  if (isNodeStream(body)) {
    return _duplexify({ __proto__: null, writable: false, readable: false });
  }

  if (isReadableStream(body)) {
    return _duplexify({ __proto__: null, readable: Readable.fromWeb(body) });
  }

  if (isWritableStream(body)) {
    return _duplexify({ __proto__: null, writable: Writable.fromWeb(body) });
  }

  if (typeof body === 'function') {
    const { value, write, final, destroy } = fromAsyncGen(
      body as (source: AsyncIterable<unknown>, opts: { signal: AbortSignal }) => unknown,
    );

    // Body might be a constructor function instead of an async generator function.
    if (isDuplexNodeStream(value)) {
      return value as DuplexInstance;
    }

    if (isIterable(value)) {
      return from(Duplexify, value, {
        // TODO (ronag): highWaterMark?
        objectMode: true,
        write,
        final,
        destroy,
      });
    }

    const then = getThenProperty(value);
    if (then !== undefined) {
      let d: Duplexify;
      // Tracks whether writable final() has started.
      let finalized = false;

      const promise = FunctionPrototypeCall(
        then,
        value,
        (val: unknown) => {
          if (val != null) {
            throw new ERR_INVALID_RETURN_VALUE('nully', 'body', val);
          }
          // The async function returned without (fully) consuming the input.
          // Destroy the duplex so that pipeline propagates destruction
          // upstream. See https://github.com/nodejs/node/issues/55077.
          if (!finalized) {
            destroyer(d);
          }
        },
        (err: unknown) => {
          destroyer(d, err);
        },
      );

      return d = new Duplexify({
        // TODO (ronag): highWaterMark?
        objectMode: true,
        readable: false,
        write,
        final(cb) {
          finalized = true;
          final(async () => {
            try {
              await promise;
              process.nextTick(cb, null);
            } catch (err) {
              process.nextTick(cb, err);
            }
          });
        },
        destroy,
      });
    }

    throw new ERR_INVALID_RETURN_VALUE(
      'Iterable, AsyncIterable or AsyncFunction', name ?? 'body', value);
  }

  if (isBlob(body)) {
    return duplexify(body.arrayBuffer());
  }

  if (isIterable(body)) {
    return from(Duplexify, body, {
      // TODO (ronag): highWaterMark?
      objectMode: true,
      writable: false,
    });
  }

  if (
    isPairObject(body) &&
    isReadableStream(body.readable) &&
    isWritableStream(body.writable)
  ) {
    return Duplexify.fromWeb(body as ReadableWritablePair);
  }

  if (
    isPairObject(body) &&
    (typeof body.writable === 'object' || typeof body.readable === 'object')
  ) {
    const readable = body.readable ?
      isReadableNodeStream(body.readable) ? body.readable :
        duplexify(body.readable) :
      undefined;

    const writable = body.writable ?
      isWritableNodeStream(body.writable) ? body.writable :
        duplexify(body.writable) :
      undefined;

    return _duplexify({ __proto__: null, readable, writable });
  }

  const then = getThenProperty(body);
  if (then !== undefined) {
    let d: Duplexify;

    FunctionPrototypeCall(
      then,
      body,
      (val: unknown) => {
        if (val != null) {
          d.push(val);
        }
        d.push(null);
      },
      (err: unknown) => {
        destroyer(d, err);
      },
    );

    return d = new Duplexify({
      objectMode: true,
      writable: false,
      read() {},
    });
  }

  throw new ERR_INVALID_ARG_TYPE(
    name ?? 'body',
    ['Blob', 'ReadableStream', 'WritableStream', 'Stream', 'Iterable',
     'AsyncIterable', 'Function', '{ readable, writable } pair', 'Promise'],
    body);
}

interface AsyncGenStep {
  __proto__?: null;
  chunk?: unknown;
  done: boolean;
  cb: WriteCallback;
}

function fromAsyncGen(
  fn: (source: AsyncIterable<unknown>, opts: { signal: AbortSignal }) => unknown,
): {
  value: unknown;
  write(chunk: unknown, encoding: string, cb: WriteCallback): void;
  final(cb: WriteCallback): void;
  destroy(err: Error | null, cb: (err?: Error | null) => void): void;
} {
  let { promise, resolve } = PromiseWithResolvers<AsyncGenStep>() as {
    promise: Promise<AsyncGenStep> | null;
    resolve: ((value: AsyncGenStep) => void) | null;
  };
  const ac = new AbortController();
  const signal = ac.signal;
  const value = fn(async function*() {
    while (true) {
      const _promise = promise!;
      promise = null;
      const { chunk, done, cb } = await _promise;
      process.nextTick(cb);
      if (done) return;
      if (signal.aborted)
        throw new AbortError(undefined, { cause: signal.reason });
      ({ promise, resolve } = PromiseWithResolvers<AsyncGenStep>());
      yield chunk;
    }
  }(), { signal });

  return {
    value,
    write(chunk: unknown, _encoding: string, cb: WriteCallback): void {
      const _resolve = resolve!;
      resolve = null;
      _resolve({ __proto__: null, chunk, done: false, cb });
    },
    final(cb: WriteCallback): void {
      const _resolve = resolve!;
      resolve = null;
      _resolve({ __proto__: null, done: true, cb });
    },
    destroy(err: Error | null, cb: (err?: Error | null) => void): void {
      ac.abort(err);

      // If the source async iterator is waiting for the next write/final
      // signal, unblock it so the readable side can observe the abort and
      // finish destroying.
      if (resolve !== null) {
        const _resolve = resolve;
        resolve = null;
        _resolve({ __proto__: null, done: true, cb() {} });
      }

      cb(err);
    },
  };
}

function _duplexify(pair: DuplexifyPair): Duplexify {
  const r: NodeStream | false | undefined = pair.readable && typeof pair.readable.read !== 'function' ?
    Readable.wrap(pair.readable) : pair.readable;
  const w: NodeStream | false | undefined = pair.writable;

  let readable = !!isReadable(r);
  let writable = !!isWritable(w);

  let ondrain: WriteCallback | null | undefined;
  let onfinish: WriteCallback | null | undefined;
  let onreadable: (() => void) | null | undefined;
  let onclose: ((err?: unknown) => void) | null | undefined;
  let d: Duplexify;

  function onfinished(err?: unknown): void {
    const cb = onclose;
    onclose = null;

    if (cb) {
      cb(err);
    } else if (err) {
      d.destroy(err);
    }
  }

  // TODO(ronag): Avoid double buffering.
  // Implement Writable/Readable/Duplex traits.
  // See, https://github.com/nodejs/node/pull/33515.
  d = new Duplexify({
    // TODO (ronag): highWaterMark?
    readableObjectMode: !!(r && r.readableObjectMode),
    writableObjectMode: !!(w && w.writableObjectMode),
    readable,
    writable,
  });

  if (writable && w) {
    const writableStream = w;
    eos(writableStream, (err) => {
      writable = false;
      if (err && r) {
        destroyer(r, err);
      }
      onfinished(err);
    });

    d._write = function(chunk: unknown, encoding: string, callback: WriteCallback): void {
      if (writableStream.write!(chunk, encoding)) {
        callback();
      } else {
        ondrain = callback;
      }
    };

    d._final = function(callback: WriteCallback): void {
      writableStream.end!();
      onfinish = callback;
    };

    writableStream.on('drain', function(): void {
      if (ondrain) {
        const cb = ondrain;
        ondrain = null;
        cb();
      }
    });

    writableStream.on('finish', function(): void {
      if (onfinish) {
        const cb = onfinish;
        onfinish = null;
        cb();
      }
    });
  }

  if (readable && r) {
    const readableStream = r;
    eos(readableStream, (err) => {
      readable = false;
      if (err && w) {
        destroyer(w, err);
      }
      onfinished(err);
    });

    readableStream.on('readable', function(): void {
      if (onreadable) {
        const cb = onreadable;
        onreadable = null;
        cb();
      }
    });

    readableStream.on('end', function(): void {
      d.push(null);
    });

    d._read = function(): void {
      while (true) {
        const buf = readableStream.read!();

        if (buf === null) {
          onreadable = d._read;
          return;
        }

        if (!d.push(buf)) {
          return;
        }
      }
    };
  }

  d._destroy = function(err: unknown, callback: (err?: unknown) => void): void {
    if (!err && onclose !== null) {
      err = new AbortError();
    }

    onreadable = null;
    ondrain = null;
    onfinish = null;

    if (onclose === null) {
      callback(err);
    } else {
      onclose = callback;
      destroyer(w || null, err);
      destroyer(r || null, err);
    }
  };

  return d;
}

export default duplexify;
export { duplexify };
