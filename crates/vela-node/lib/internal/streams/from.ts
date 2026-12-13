// Ported from Node.js v26.12.1, lib/internal/streams/from.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  PromisePrototypeThen,
} = primordials;
// A unique symbol keeps its type only in a binding that declares it.
const SymbolAsyncIterator: typeof globalThis.Symbol.asyncIterator = primordials.SymbolAsyncIterator;
const SymbolIterator: typeof globalThis.Symbol.iterator = primordials.SymbolIterator;

import { Buffer } from 'node:buffer';
import {
  aggregateTwoErrors,
  codes,
} from 'node:internal/errors';
const {
  ERR_INVALID_ARG_TYPE,
  ERR_STREAM_NULL_VALUES,
} = codes;

/** The subset of a Readable/Duplex stream instance that `from()` drives. */
export interface FromReadableLike {
  _read(size?: number): void;
  _destroy(err: unknown, cb: (err?: unknown) => void): void;
  push(chunk: unknown, encoding?: string): boolean;
  destroy(err?: unknown): unknown;
}

/** A Readable (or Duplexify) constructor that `from()` instantiates. */
export type FromReadableConstructor<R extends FromReadableLike, O extends object = object> =
  new (opts?: O & {
    objectMode?: boolean;
    highWaterMark?: number;
    read?: (this: FromReadableLike) => void;
  }) => R;

function isThenable(value: unknown): value is PromiseLike<unknown> {
  return value != null &&
    (typeof value === 'object' || typeof value === 'function') &&
    'then' in value &&
    typeof value.then === 'function';
}

function hasAsyncIterator(obj: unknown): obj is AsyncIterable<unknown> {
  return obj != null &&
    (typeof obj === 'object' || typeof obj === 'function') &&
    typeof (obj as { [SymbolAsyncIterator]?: unknown })[SymbolAsyncIterator] === 'function';
}

function hasSyncIterator(obj: unknown): obj is Iterable<unknown> {
  return obj != null &&
    (typeof obj === 'object' || typeof obj === 'function') &&
    typeof (obj as { [SymbolIterator]?: unknown })[SymbolIterator] === 'function';
}

function from<R extends FromReadableLike, O extends object = object>(
  Readable: FromReadableConstructor<R, O>,
  iterable: unknown,
  opts?: O,
): R {
  if (typeof iterable === 'string' || iterable instanceof Buffer) {
    return new Readable({
      objectMode: true,
      ...opts,
      read(this: FromReadableLike) {
        this.push(iterable);
        this.push(null);
      },
    } as O & { objectMode?: boolean; highWaterMark?: number; read?: (this: FromReadableLike) => void });
  }

  let isAsync: boolean;
  let syncIterator: Iterator<unknown> | undefined;
  let asyncIterator: AsyncIterator<unknown> | undefined;
  if (hasAsyncIterator(iterable)) {
    isAsync = true;
    asyncIterator = iterable[SymbolAsyncIterator]();
  } else if (hasSyncIterator(iterable)) {
    isAsync = false;
    syncIterator = iterable[SymbolIterator]();
  } else {
    throw new ERR_INVALID_ARG_TYPE('iterable', ['Iterable'], iterable);
  }

  const iterator: Iterator<unknown> | AsyncIterator<unknown> = (asyncIterator ?? syncIterator)!;

  const readable = new Readable({
    objectMode: true,
    highWaterMark: 1,
    // TODO(ronag): What options should be allowed?
    ...opts,
  } as O & { objectMode?: boolean; highWaterMark?: number });
  const originalDestroy = readable._destroy;

  // Flag to protect against _read
  // being called before last iteration completion.
  let reading = false;
  let isAsyncValues = false;

  readable._read = function(): void {
    if (!reading) {
      reading = true;

      if (isAsync) {
        nextAsync();
      } else if (isAsyncValues) {
        nextSyncWithAsyncValues();
      } else {
        nextSyncWithSyncValues();
      }
    }
  };

  readable._destroy = function(this: R, error: unknown, cb: (err?: unknown) => void): void {
    originalDestroy.call(this, error, (destroyError?: unknown) => {
      const combinedError = destroyError || error;
      PromisePrototypeThen(
        close(combinedError),
        // nextTick is here in case cb throws
        () => process.nextTick(cb, combinedError),
        (closeError: unknown) => process.nextTick(
          cb,
          aggregateTwoErrors(combinedError, closeError),
        ),
      );
    });
  };

  async function close(error: unknown): Promise<void> {
    const hadError = (error !== undefined) && (error !== null);
    const hasThrow = typeof iterator.throw === 'function';
    if (hadError && hasThrow) {
      const { value, done } = await iterator.throw!(error);
      await value;
      if (done) {
        return;
      }
    }
    if (typeof iterator.return === 'function') {
      const { value } = await iterator.return();
      await value;
    }
  }

  // There are a lot of duplication here, it's done on purpose for performance
  // reasons - avoid await when not needed.

  function nextSyncWithSyncValues(): void {
    for (;;) {
      try {
        const { value, done } = syncIterator!.next();

        if (done) {
          readable.push(null);
          return;
        }

        if (isThenable(value)) {
          changeToAsyncValues(value);
          return;
        }

        if (value === null) {
          reading = false;
          throw new ERR_STREAM_NULL_VALUES();
        }

        if (readable.push(value)) {
          continue;
        }

        reading = false;
      } catch (err) {
        readable.destroy(err);
      }
      break;
    }
  }

  async function changeToAsyncValues(value: PromiseLike<unknown>): Promise<void> {
    isAsyncValues = true;

    try {
      const res = await value;

      if (res === null) {
        reading = false;
        throw new ERR_STREAM_NULL_VALUES();
      }

      if (readable.push(res)) {
        nextSyncWithAsyncValues();
        return;
      }

      reading = false;
    } catch (err) {
      readable.destroy(err);
    }
  }

  async function nextSyncWithAsyncValues(): Promise<void> {
    for (;;) {
      try {
        const { value, done } = syncIterator!.next();

        if (done) {
          readable.push(null);
          return;
        }

        const res = isThenable(value) ?
          await value :
          value;

        if (res === null) {
          reading = false;
          throw new ERR_STREAM_NULL_VALUES();
        }

        if (readable.push(res)) {
          continue;
        }

        reading = false;
      } catch (err) {
        readable.destroy(err);
      }
      break;
    }
  }

  async function nextAsync(): Promise<void> {
    for (;;) {
      try {
        const { value, done } = await asyncIterator!.next();

        if (done) {
          readable.push(null);
          return;
        }

        if (value === null) {
          reading = false;
          throw new ERR_STREAM_NULL_VALUES();
        }

        if (readable.push(value)) {
          continue;
        }

        reading = false;
      } catch (err) {
        readable.destroy(err);
      }
      break;
    }
  }
  return readable;
}

export default from;
export { from };
