// Ported from Node.js v26.12.1, lib/internal/util/debounce.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types and ES module imports and exports.
// `module.exports` is the function, as Node's is.

import { AbortError } from 'node:internal/errors';
import {
  validateAbortSignal,
  validateBoolean,
  validateFunction,
  validateInteger,
  validateObject,
} from 'node:internal/validators';
import { addAbortListener } from 'node:internal/events/abort_listener';
import { kEmptyObject } from 'node:internal/util';
import { TIMEOUT_MAX } from 'node:internal/timers';
import timers from 'node:timers';
import type { AbortSignal } from 'node:internal/abort_controller';

const {
  ArrayPrototypePush,
  ObjectDefineProperties,
  PromiseReject,
  PromiseWithResolvers,
  ReflectApply,
} = primordials;

const { markPromiseAsHandled } = internalBinding('util');
// Read once, when this file loads: mock timers replace the properties before that.
const { clearTimeout, setTimeout } = timers;

interface DebounceOptions {
  signal?: AbortSignal;
  leading?: boolean;
  rejectOnCancel?: boolean;
}

interface PendingCall {
  promise: Promise<unknown>;
  resolve: (value: unknown) => void;
  reject: (reason: unknown) => void;
}

interface Debounced {
  (...callArgs: unknown[]): Promise<unknown>;
  cancel(reason?: unknown): void;
  flush(): void;
  ref(): Debounced;
  unref(): Debounced;
  readonly pending: Promise<unknown> | null;
  readonly pendingCount: number;
}

/**
 * Creates a function that delays calling `fn` until `wait` milliseconds have
 * elapsed since its most recent invocation.
 */
function debounce(
  fn: (...args: unknown[]) => unknown,
  wait: number,
  options: DebounceOptions = kEmptyObject as DebounceOptions,
): Debounced {
  validateFunction(fn, 'fn');
  validateInteger(wait, 'wait', 0, TIMEOUT_MAX);
  validateObject(options, 'options');

  const {
    leading = false,
    rejectOnCancel = false,
    signal,
  } = options;

  validateBoolean(leading, 'options.leading');
  validateBoolean(rejectOnCancel, 'options.rejectOnCancel');
  validateAbortSignal(signal, 'options.signal');

  if (signal?.aborted) {
    throw new AbortError(undefined, { cause: signal.reason });
  }

  let args: unknown[] | undefined;
  let abortError: AbortError | undefined;
  let pendingCalls: PendingCall[] = [];
  let refed = true;
  let timeout: VelaTimeout | undefined;

  function rejectPending(error: unknown): void {
    const calls = pendingCalls;
    pendingCalls = [];
    for (let i = 0; i < calls.length; i++) {
      calls[i].reject(error);
    }
  }

  function cancelWithError(error: unknown): void {
    if (timeout === undefined) return;
    clearTimeout(timeout);
    timeout = undefined;
    args = undefined;
    rejectPending(error);
  }

  function cancel(reason?: unknown): void {
    if (timeout === undefined) return;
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

  function ref(): Debounced {
    refed = true;
    timeout?.ref();
    return debounced;
  }

  function unref(): Debounced {
    refed = false;
    timeout?.unref();
    return debounced;
  }

  function invoke(callArgs: unknown[], calls: PendingCall[]): void {
    if (signal?.aborted) {
      abort();
      for (let i = 0; i < calls.length; i++) {
        calls[i].reject(abortError);
      }
      return;
    }

    let result: unknown;
    try {
      result = ReflectApply(fn, debounced, callArgs);
    } catch (error) {
      for (let i = 0; i < calls.length; i++) {
        calls[i].reject(error);
      }
      return;
    }

    for (let i = 0; i < calls.length; i++) {
      calls[i].resolve(result);
    }
  }

  function invokePending(): void {
    const callArgs = args;
    args = undefined;
    const calls = pendingCalls;
    pendingCalls = [];
    if (calls.length !== 0) invoke(callArgs!, calls);
  }

  function onTimeout(): void {
    timeout = undefined;
    invokePending();
  }

  function flush(): void {
    if (pendingCalls.length === 0) return;

    clearTimeout(timeout);
    timeout = undefined;
    invokePending();
  }

  function debouncedFn(...callArgs: unknown[]): Promise<unknown> {
    if (signal?.aborted) abort();
    if (abortError !== undefined) return PromiseReject(abortError);

    const invokeNow = leading && timeout === undefined;
    if (timeout !== undefined) {
      if (pendingCalls.length !== 0) {
        markPromiseAsHandled(pendingCalls[pendingCalls.length - 1].promise);
        if (rejectOnCancel) {
          rejectPending(new AbortError('The debounced call was superseded'));
        }
      }
      timeout.refresh();
    } else {
      timeout = setTimeout(onTimeout, wait);
      if (!refed) timeout.unref();
    }

    if (signal?.aborted) {
      abort();
      return PromiseReject(abortError);
    }

    const call = PromiseWithResolvers<unknown>();
    if (invokeNow) {
      invoke(callArgs, [call]);
    } else {
      ArrayPrototypePush(pendingCalls, call);
      args = callArgs;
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

  const debounced = debouncedFn as Debounced;

  ObjectDefineProperties(debounced, {
    cancel: createFn(cancel),
    flush: createFn(flush),
    ref: createFn(ref),
    unref: createFn(unref),
    pending: {
      __proto__: null,
      enumerable: false,
      get() {
        return pendingCalls.length === 0 ? null : pendingCalls[pendingCalls.length - 1].promise;
      },
    },
    pendingCount: {
      __proto__: null,
      enumerable: false,
      get() { return pendingCalls.length; },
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

  return debounced;
}

export default debounce;
export { debounce as 'module.exports' };
