// Ported from Node.js v26.12.1, lib/internal/util/throttle.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types and ES module imports and exports.
// `module.exports` is the function, as Node's is.
// Node's `internalBinding('timers').getLibuvNow()` is the event loop's millisecond clock.

import {
  AbortError,
  codes,
} from 'node:internal/errors';
import {
  validateAbortSignal,
  validateBoolean,
  validateFunction,
  validateInteger,
  validateObject,
  validateOneOf,
} from 'node:internal/validators';
import { addAbortListener } from 'node:internal/events/abort_listener';
import { kEmptyObject } from 'node:internal/util';
import { TIMEOUT_MAX } from 'node:internal/timers';
import timers from 'node:timers';
import type { AbortSignal } from 'node:internal/abort_controller';

const {
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ObjectDefineProperties,
  PromisePrototypeThen,
  PromiseReject,
  PromiseResolve,
  PromiseWithResolvers,
  ReflectApply,
} = primordials;

const {
  ERR_THROTTLED,
} = codes;

const { markPromiseAsHandled } = internalBinding('util');
// Read once, when this file loads: mock timers replace the properties before that.
const { clearTimeout, setTimeout } = timers;
const timersBinding = internalBinding('timers');

interface ThrottleOptions {
  concurrency?: number;
  maxPending?: number;
  overflow?: 'queue' | 'drop';
  signal?: AbortSignal;
  strict?: boolean;
}

interface PendingCall {
  promise: Promise<unknown>;
  resolve: (value: unknown) => void;
  reject: (reason: unknown) => void;
  args: unknown[];
}

interface Throttled {
  (...callArgs: unknown[]): Promise<unknown>;
  cancel(reason?: unknown): void;
  hasImmediateCapacity(): boolean;
  ref(): Throttled;
  unref(): Throttled;
  readonly pending: Promise<unknown> | null;
  readonly pendingCount: number;
  readonly activeCount: number;
}

function getLibuvNow(): number {
  return timersBinding.getLibuvNow();
}

/**
 * Creates a function that invokes `fn` at most `limit` times per `interval`.
 */
function throttle(
  fn: (...args: unknown[]) => unknown,
  limit: number,
  interval: number,
  options: ThrottleOptions = kEmptyObject as ThrottleOptions,
): Throttled {
  validateFunction(fn, 'fn');
  validateInteger(limit, 'limit', 1);
  validateInteger(interval, 'interval', 0, TIMEOUT_MAX);
  validateObject(options, 'options');

  const {
    concurrency = Infinity,
    maxPending = Infinity,
    overflow = 'queue',
    signal,
    strict = false,
  } = options;

  if (concurrency !== Infinity) {
    validateInteger(concurrency, 'options.concurrency', 1);
  }
  if (maxPending !== Infinity) {
    validateInteger(maxPending, 'options.maxPending', 0);
  }
  validateOneOf(overflow, 'options.overflow', ['queue', 'drop']);
  validateAbortSignal(signal, 'options.signal');
  validateBoolean(strict, 'options.strict');

  if (signal?.aborted) {
    throw new AbortError(undefined, { cause: signal.reason });
  }

  let abortError: AbortError | undefined;
  let activeCount = 0;
  let pendingCalls: Array<PendingCall | undefined> = [];
  let pendingIndex = 0;
  let refed = true;
  let strictIndex = 0;
  let strictTicks: number[] = [];
  let timeout: VelaTimeout | undefined;
  let windowCount = 0;
  let windowStart: number | undefined;

  function pendingCount(): number {
    return pendingCalls.length - pendingIndex;
  }

  function dequeue(): PendingCall {
    const call = pendingCalls[pendingIndex]!;
    pendingCalls[pendingIndex++] = undefined;

    if (pendingIndex === pendingCalls.length) {
      pendingCalls = [];
      pendingIndex = 0;
    } else if (pendingIndex > 1024 && pendingIndex * 2 >= pendingCalls.length) {
      pendingCalls = ArrayPrototypeSlice(pendingCalls, pendingIndex);
      pendingIndex = 0;
    }

    return call;
  }

  function rejectPending(error: unknown): void {
    const calls = pendingCalls;
    const start = pendingIndex;
    pendingCalls = [];
    pendingIndex = 0;
    for (let i = start; i < calls.length; i++) {
      calls[i]!.reject(error);
    }
  }

  function resetLimiter(): void {
    strictIndex = 0;
    strictTicks = [];
    windowCount = 0;
    windowStart = undefined;
  }

  function cancelWithError(error: unknown): void {
    if (timeout !== undefined) {
      clearTimeout(timeout);
      timeout = undefined;
    }
    resetLimiter();
    rejectPending(error);
  }

  function cancel(reason?: unknown): void {
    const error = reason === undefined ?
      new AbortError() :
      new AbortError(undefined, { cause: reason });
    cancelWithError(error);
  }

  function abort(): void {
    if (abortError === undefined) {
      abortError = signal!.reason === undefined ?
        new AbortError() :
        new AbortError(undefined, { cause: signal!.reason });
    }
    cancelWithError(abortError);
  }

  function ref(): Throttled {
    refed = true;
    timeout?.ref();
    return throttled;
  }

  function unref(): Throttled {
    refed = false;
    timeout?.unref();
    return throttled;
  }

  function hasImmediateCapacity(): boolean {
    if (signal?.aborted ||
        pendingCount() !== 0 ||
        activeCount >= concurrency) {
      return false;
    }

    const now = getLibuvNow();
    if (strict) {
      let index = strictIndex;
      while (index < strictTicks.length &&
             now - strictTicks[index] >= interval) {
        index++;
      }
      return strictTicks.length - index < limit;
    }

    return windowStart === undefined ||
      now - windowStart >= interval ||
      windowCount < limit;
  }

  function pruneStrictTicks(now: number): void {
    while (strictIndex < strictTicks.length &&
           now - strictTicks[strictIndex] >= interval) {
      strictIndex++;
    }

    if (strictIndex === strictTicks.length) {
      strictIndex = 0;
      strictTicks = [];
    } else if (strictIndex > 1024 && strictIndex * 2 >= strictTicks.length) {
      strictTicks = ArrayPrototypeSlice(strictTicks, strictIndex);
      strictIndex = 0;
    }
  }

  function hasCapacity(now: number): boolean {
    if (strict) {
      pruneStrictTicks(now);
      return strictTicks.length - strictIndex < limit;
    }

    if (windowStart === undefined || now - windowStart >= interval) {
      windowCount = 0;
      windowStart = now;
    }
    return windowCount < limit;
  }

  function reserve(now: number): void {
    if (strict) {
      ArrayPrototypePush(strictTicks, now);
    } else {
      windowCount++;
    }
  }

  function onSettled(): void {
    activeCount--;
    drain();
  }

  function invoke(call: PendingCall): void {
    activeCount++;
    let resultPromise: Promise<unknown>;
    try {
      resultPromise = PromiseResolve(ReflectApply(fn, throttled, call.args));
    } catch (error) {
      resultPromise = PromiseReject(error);
    }
    call.resolve(resultPromise);
    PromisePrototypeThen(resultPromise, onSettled, onSettled);
  }

  function drop(): Promise<unknown> {
    const promise = PromiseReject(new ERR_THROTTLED());
    markPromiseAsHandled(promise);
    return promise;
  }

  function schedule(): void {
    if (timeout !== undefined ||
        pendingCount() === 0 ||
        activeCount >= concurrency) {
      return;
    }

    const now = getLibuvNow();
    if (hasCapacity(now)) {
      drain();
      return;
    }

    const delay = strict ?
      strictTicks[strictIndex] + interval - now :
      windowStart! + interval - now;
    timeout = setTimeout(onTimeout, delay);
    if (!refed) timeout.unref();
  }

  function drain(): void {
    if (signal?.aborted) {
      abort();
      return;
    }

    while (pendingCount() !== 0 && activeCount < concurrency) {
      const now = getLibuvNow();
      if (!hasCapacity(now)) break;
      const call = dequeue();
      reserve(now);
      invoke(call);
    }

    schedule();
  }

  function onTimeout(): void {
    timeout = undefined;
    drain();
  }

  function throttledFn(...callArgs: unknown[]): Promise<unknown> {
    if (signal?.aborted) abort();
    if (abortError !== undefined) return PromiseReject(abortError);

    const now = getLibuvNow();
    const canInvoke = pendingCount() === 0 &&
      activeCount < concurrency &&
      hasCapacity(now);
    if (!canInvoke &&
        (overflow === 'drop' || pendingCount() >= maxPending)) {
      return drop();
    }

    const resolvers = PromiseWithResolvers<unknown>();
    const call: PendingCall = {
      promise: resolvers.promise,
      resolve: resolvers.resolve,
      reject: resolvers.reject,
      args: callArgs,
    };

    if (canInvoke) {
      reserve(now);
      invoke(call);
    } else {
      ArrayPrototypePush(pendingCalls, call);
      schedule();
    }

    return call.promise;
  }

  function createFn(value: unknown) {
    return {
      __proto__: null,
      configurable: true,
      enumerable: true,
      writable: true,
      value,
    };
  }

  const throttled = throttledFn as Throttled;

  ObjectDefineProperties(throttled, {
    cancel: createFn(cancel),
    hasImmediateCapacity: createFn(hasImmediateCapacity),
    ref: createFn(ref),
    unref: createFn(unref),
    pending: {
      __proto__: null,
      enumerable: false,
      get() {
        return pendingCount() === 0 ? null :
          pendingCalls[pendingCalls.length - 1]!.promise;
      },
    },
    pendingCount: {
      __proto__: null,
      enumerable: false,
      get: pendingCount,
    },
    activeCount: {
      __proto__: null,
      enumerable: false,
      get() {
        return activeCount;
      },
    },
    length: {
      __proto__: null,
      configurable: true,
      value: fn.length,
    },
    name: {
      __proto__: null,
      configurable: true,
      value: fn.name,
    },
  });

  if (signal !== undefined) {
    addAbortListener(signal, abort);
  }

  return throttled;
}

export default throttle;
export { throttle as 'module.exports' };
