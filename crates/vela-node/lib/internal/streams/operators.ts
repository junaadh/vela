// Ported from Node.js v26.12.1, lib/internal/streams/operators.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  ArrayPrototypePush,
  Boolean,
  MathFloor,
  Number,
  NumberIsNaN,
  Promise,
  PromisePrototypeThen,
  PromiseReject,
  PromiseResolve,
  Symbol,
} = primordials;

import { AbortController, AbortSignal } from 'node:internal/abort_controller';
import {
  AbortError,
  codes,
} from 'node:internal/errors';
const {
  ERR_MISSING_ARGS,
  ERR_OUT_OF_RANGE,
} = codes;
import {
  validateAbortSignal,
  validateInteger,
  validateObject,
  validateFunction,
} from 'node:internal/validators';
import { kWeakHandler, kResistStopPropagation } from 'node:internal/event_target';
import { finished } from 'node:internal/streams/end-of-stream';
import type { NodeStream } from 'node:internal/streams/utils';

const kEmpty: unique symbol = Symbol('kEmpty') as typeof kEmpty;
const kEof: unique symbol = Symbol('kEof') as typeof kEof;

/** Options passed to stream operator callbacks (contains the abort signal). */
export interface OperatorCallbackOptions {
  signal: AbortSignal;
}

/** Options for concurrent stream operators (`map`, `filter`, `flatMap`, `forEach`, `some`, `every`, `find`). */
export interface MapOperatorOptions {
  concurrency?: number;
  highWaterMark?: number;
  signal?: AbortSignal;
}

/** Options for non-concurrent stream operators (`reduce`, `toArray`, `drop`, `take`). */
export interface SignalOperatorOptions {
  signal?: AbortSignal;
}

/** A readable stream as seen by the stream operators (async iterable and a Node stream). */
export type OperatorStream = AsyncIterable<unknown> & NodeStream;

function map(
  this: AsyncIterable<unknown>,
  fn: (value: unknown, options: OperatorCallbackOptions) => unknown,
  options?: MapOperatorOptions,
): AsyncGenerator<unknown, void, unknown> {
  validateFunction(fn, 'fn');
  if (options != null) {
    validateObject(options, 'options');
  }
  if (options?.signal != null) {
    validateAbortSignal(options.signal, 'options.signal');
  }

  let concurrency = 1;
  if (options?.concurrency != null) {
    concurrency = MathFloor(options.concurrency);
  }

  let highWaterMark = concurrency - 1;
  if (options?.highWaterMark != null) {
    highWaterMark = MathFloor(options.highWaterMark);
  }

  validateInteger(concurrency, 'options.concurrency', 1);
  validateInteger(highWaterMark, 'options.highWaterMark', 0);

  highWaterMark += concurrency;

  return async function* map(this: AsyncIterable<unknown>): AsyncGenerator<unknown, void, unknown> {
    const signal = AbortSignal.any(
      [options?.signal].filter((s): s is AbortSignal => Boolean(s)),
    );
    const stream = this;
    const queue: (Promise<unknown> | typeof kEof)[] = [];
    const signalOpt: OperatorCallbackOptions = { signal };

    let next: (() => void) | null = null;
    let resume: (() => void) | null = null;
    let done = false;
    let cnt = 0;

    function onCatch(): void {
      done = true;
      afterItemProcessed();
    }

    function afterItemProcessed(): void {
      cnt -= 1;
      maybeResume();
    }

    function wakeResume(): void {
      if (resume) {
        resume();
        resume = null;
      }
    }

    function maybeResume(): void {
      if (
        resume &&
        !done &&
        cnt < concurrency &&
        queue.length < highWaterMark
      ) {
        wakeResume();
      }
    }

    async function pump(): Promise<void> {
      try {
        for await (let val of stream) {
          if (done) {
            return;
          }

          if (signal.aborted) {
            throw new AbortError();
          }

          let promisedVal: Promise<unknown>;
          try {
            val = fn(val, signalOpt);

            if (val === kEmpty) {
              continue;
            }

            promisedVal = PromiseResolve(val);
          } catch (err) {
            promisedVal = PromiseReject(err);
          }

          cnt += 1;

          PromisePrototypeThen(promisedVal, afterItemProcessed, onCatch);

          queue.push(promisedVal);
          if (next) {
            next();
            next = null;
          }

          if (!done && (queue.length >= highWaterMark || cnt >= concurrency)) {
            await new Promise<void>((resolve) => {
              resume = resolve;
            });
          }
        }
        queue.push(kEof);
      } catch (err) {
        const val = PromiseReject(err);
        PromisePrototypeThen(val, afterItemProcessed, onCatch);
        queue.push(val);
      } finally {
        done = true;
        if (next) {
          next();
          next = null;
        }
      }
    }

    pump();

    try {
      while (true) {
        while (queue.length > 0) {
          const val = await queue[0];

          if (val === kEof) {
            return;
          }

          if (signal.aborted) {
            throw new AbortError();
          }

          if (val !== kEmpty) {
            yield val;
          }

          queue.shift();
          maybeResume();
        }

        await new Promise<void>((resolve) => {
          next = resolve;
        });
      }
    } finally {
      done = true;
      wakeResume();
    }
  }.call(this);
}

async function some(
  this: AsyncIterable<unknown>,
  fn: (value: unknown, options: OperatorCallbackOptions) => unknown,
  options: MapOperatorOptions | undefined = undefined,
): Promise<boolean> {
  // eslint-disable-next-line @typescript-eslint/no-unused-vars
  for await (const unused of filter.call(this, fn, options)) {
    return true;
  }
  return false;
}

async function every(
  this: AsyncIterable<unknown>,
  fn: (value: unknown, options: OperatorCallbackOptions) => unknown,
  options: MapOperatorOptions | undefined = undefined,
): Promise<boolean> {
  validateFunction(fn, 'fn');
  // https://en.wikipedia.org/wiki/De_Morgan%27s_laws
  return !(await some.call(this, async (value, opts) => {
    return !(await fn(value, opts));
  }, options));
}

async function find(
  this: AsyncIterable<unknown>,
  fn: (value: unknown, options: OperatorCallbackOptions) => unknown,
  options?: MapOperatorOptions,
): Promise<unknown> {
  for await (const result of filter.call(this, fn, options)) {
    return result;
  }
  return undefined;
}

async function forEach(
  this: AsyncIterable<unknown>,
  fn: (value: unknown, options: OperatorCallbackOptions) => unknown,
  options?: MapOperatorOptions,
): Promise<void> {
  validateFunction(fn, 'fn');
  async function forEachFn(value: unknown, options: OperatorCallbackOptions): Promise<typeof kEmpty> {
    await fn(value, options);
    return kEmpty;
  }
  // eslint-disable-next-line @typescript-eslint/no-unused-vars
  for await (const unused of map.call(this, forEachFn, options));
}

function filter(
  this: AsyncIterable<unknown>,
  fn: (value: unknown, options: OperatorCallbackOptions) => unknown,
  options?: MapOperatorOptions,
): AsyncGenerator<unknown, void, unknown> {
  validateFunction(fn, 'fn');
  async function filterFn(value: unknown, options: OperatorCallbackOptions): Promise<unknown> {
    if (await fn(value, options)) {
      return value;
    }
    return kEmpty;
  }
  return map.call(this, filterFn, options);
}

// Specific to provide better error to reduce since the argument is only
// missing if the stream has no items in it - but the code is still appropriate
class ReduceAwareErrMissingArgs extends ERR_MISSING_ARGS {
  constructor() {
    super('reduce');
    this.message = 'Reduce of an empty stream requires an initial value';
  }
}

async function reduce(
  this: OperatorStream,
  reducer: (previous: unknown, data: unknown, options: OperatorCallbackOptions) => unknown,
  initialValue?: unknown,
  options?: SignalOperatorOptions,
): Promise<unknown> {
  validateFunction(reducer, 'reducer');
  if (options != null) {
    validateObject(options, 'options');
  }
  if (options?.signal != null) {
    validateAbortSignal(options.signal, 'options.signal');
  }

  let hasInitialValue = arguments.length > 1;
  if (options?.signal?.aborted) {
    const err = new AbortError(undefined, { cause: options.signal.reason });
    this.once('error', () => {}); // The error is already propagated
    await finished(this.destroy?.(err));
    throw err;
  }
  const ac = new AbortController();
  const signal = ac.signal;
  if (options?.signal) {
    const opts = { once: true, [kWeakHandler]: this, [kResistStopPropagation]: true };
    options.signal.addEventListener('abort', () => ac.abort(), opts);
  }
  let gotAnyItemFromStream = false;
  try {
    for await (const value of this) {
      gotAnyItemFromStream = true;
      if (options?.signal?.aborted) {
        throw new AbortError();
      }
      if (!hasInitialValue) {
        initialValue = value;
        hasInitialValue = true;
      } else {
        initialValue = await reducer(initialValue, value, { signal });
      }
    }
    if (!gotAnyItemFromStream && !hasInitialValue) {
      throw new ReduceAwareErrMissingArgs();
    }
  } finally {
    ac.abort();
  }
  return initialValue;
}

async function toArray(
  this: AsyncIterable<unknown>,
  options?: SignalOperatorOptions,
): Promise<unknown[]> {
  if (options != null) {
    validateObject(options, 'options');
  }
  if (options?.signal != null) {
    validateAbortSignal(options.signal, 'options.signal');
  }

  const result: unknown[] = [];
  for await (const val of this) {
    if (options?.signal?.aborted) {
      throw new AbortError(undefined, { cause: options.signal.reason });
    }
    ArrayPrototypePush(result, val);
  }
  return result;
}

function flatMap(
  this: AsyncIterable<unknown>,
  fn: (
    value: unknown,
    options: OperatorCallbackOptions,
  ) => Iterable<unknown> | AsyncIterable<unknown> | Promise<Iterable<unknown> | AsyncIterable<unknown>>,
  options?: MapOperatorOptions,
): AsyncGenerator<unknown, void, unknown> {
  const values = map.call(this, fn, options);
  return async function* flatMap(): AsyncGenerator<unknown, void, unknown> {
    for await (const val of values) {
      yield* val as Iterable<unknown> | AsyncIterable<unknown>;
    }
  }.call(this);
}

function toIntegerOrInfinity(number: unknown): number {
  // We coerce here to align with the spec
  // https://github.com/tc39/proposal-iterator-helpers/issues/169
  const num = Number(number);
  if (NumberIsNaN(num)) {
    return 0;
  }
  if (num < 0) {
    throw new ERR_OUT_OF_RANGE('number', '>= 0', num);
  }
  return num;
}

function drop(
  this: AsyncIterable<unknown>,
  number: number,
  options: SignalOperatorOptions | undefined = undefined,
): AsyncGenerator<unknown, void, unknown> {
  if (options != null) {
    validateObject(options, 'options');
  }
  if (options?.signal != null) {
    validateAbortSignal(options.signal, 'options.signal');
  }

  let remaining = toIntegerOrInfinity(number);
  return async function* drop(this: AsyncIterable<unknown>): AsyncGenerator<unknown, void, unknown> {
    if (options?.signal?.aborted) {
      throw new AbortError();
    }
    for await (const val of this) {
      if (options?.signal?.aborted) {
        throw new AbortError();
      }
      if (remaining-- <= 0) {
        yield val;
      }
    }
  }.call(this);
}

function take(
  this: AsyncIterable<unknown>,
  number: number,
  options: SignalOperatorOptions | undefined = undefined,
): AsyncGenerator<unknown, void, unknown> {
  if (options != null) {
    validateObject(options, 'options');
  }
  if (options?.signal != null) {
    validateAbortSignal(options.signal, 'options.signal');
  }

  let remaining = toIntegerOrInfinity(number);
  return async function* take(this: AsyncIterable<unknown>): AsyncGenerator<unknown, void, unknown> {
    if (options?.signal?.aborted) {
      throw new AbortError();
    }
    for await (const val of this) {
      if (options?.signal?.aborted) {
        throw new AbortError();
      }
      if (remaining-- > 0) {
        yield val;
      }

      // Don't get another item from iterator in case we reached the end
      if (remaining <= 0) {
        return;
      }
    }
  }.call(this);
}

const streamReturningOperators = {
  drop,
  filter,
  flatMap,
  map,
  take,
};

const promiseReturningOperators = {
  every,
  forEach,
  reduce,
  toArray,
  some,
  find,
};

export default {
  streamReturningOperators,
  promiseReturningOperators,
};
export {
  streamReturningOperators,
  promiseReturningOperators,
};
