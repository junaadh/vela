// Ported from Node.js v26.12.1, lib/timers/promises.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports, and the
// timers: Node makes a Timeout or Immediate and inserts it in its lists; the prelude's
// timers (crates/vela-front/src/builtins/timers.ts) are made by its `setTimeout`,
// `setInterval` and `setImmediate`, then unref'd when `ref` is false, as Node's
// constructor does.

import type { AbortSignal } from 'node:internal/abort_controller';
import {
  AbortError,
  codes,
} from 'node:internal/errors';
import {
  validateAbortSignal,
  validateBoolean,
  validateObject,
  validateNumber,
} from 'node:internal/validators';
import { kEmptyObject } from 'node:internal/util';

const {
  FunctionPrototypeBind,
  Promise,
  PromiseReject,
  PromiseWithResolvers,
  ReflectConstruct,
  SafePromisePrototypeFinally,
} = primordials;
// A unique symbol keeps its type only in a binding that declares it.
const kScheduler: unique symbol = primordials.Symbol('kScheduler') as typeof kScheduler;

const {
  ERR_ILLEGAL_CONSTRUCTOR,
  ERR_INVALID_THIS,
} = codes;

/** The options the promise timers take. */
interface TimerOptions {
  signal?: AbortSignal;
  ref?: boolean;
}

let kResistStopPropagation: typeof import('node:internal/event_target').kResistStopPropagation | undefined;

function cancelListenerHandler(this: VelaTimeout | VelaImmediate,
                               clear: (timer: VelaTimeout & VelaImmediate) => void,
                               reject: (reason: unknown) => void, signal: AbortSignal): void {
  if (!this._destroyed) {
    clear(this as VelaTimeout & VelaImmediate);
    reject(new AbortError(undefined, { cause: signal?.reason }));
  }
}

function setTimeout<T = void>(after?: number, value?: T, options: TimerOptions = kEmptyObject): Promise<T> {
  try {
    if (typeof after !== 'undefined') {
      validateNumber(after, 'delay');
    }

    validateObject(options, 'options');

    if (typeof options?.signal !== 'undefined') {
      validateAbortSignal(options.signal, 'options.signal');
    }

    if (typeof options?.ref !== 'undefined') {
      validateBoolean(options.ref, 'options.ref');
    }
  } catch (err) {
    return PromiseReject(err);
  }

  const { signal, ref = true } = options;

  if (signal?.aborted) {
    return PromiseReject(new AbortError(undefined, { cause: signal.reason }));
  }

  let oncancel: (() => void) | undefined;
  const { promise, resolve, reject } = PromiseWithResolvers<T>();
  const timeout = globalThis.setTimeout(resolve, after, value as T);
  if (!ref) timeout.unref();
  if (signal) {
    const listener: () => void = FunctionPrototypeBind(cancelListenerHandler,
                                                       timeout, clearTimeout, reject, signal);
    oncancel = listener;
    kResistStopPropagation ??= require('node:internal/event_target').kResistStopPropagation;
    signal.addEventListener('abort', listener, { __proto__: null, [kResistStopPropagation]: true });
  }
  if (signal === undefined || oncancel === undefined) return promise;
  const listener = oncancel;
  return SafePromisePrototypeFinally(
    promise,
    () => signal.removeEventListener('abort', listener));
}

function setImmediate<T = void>(value?: T, options: TimerOptions = kEmptyObject): Promise<T> {
  try {
    validateObject(options, 'options');

    if (typeof options?.signal !== 'undefined') {
      validateAbortSignal(options.signal, 'options.signal');
    }

    if (typeof options?.ref !== 'undefined') {
      validateBoolean(options.ref, 'options.ref');
    }
  } catch (err) {
    return PromiseReject(err);
  }

  const { signal, ref = true } = options;

  if (signal?.aborted) {
    return PromiseReject(new AbortError(undefined, { cause: signal.reason }));
  }

  let oncancel: (() => void) | undefined;
  const { promise, resolve, reject } = PromiseWithResolvers<T>();
  const immediate = globalThis.setImmediate(resolve, value as T);
  if (!ref) immediate.unref();
  if (signal) {
    const listener: () => void = FunctionPrototypeBind(cancelListenerHandler,
                                                       immediate, clearImmediate, reject,
                                                       signal);
    oncancel = listener;
    kResistStopPropagation ??= require('node:internal/event_target').kResistStopPropagation;
    signal.addEventListener('abort', listener, { __proto__: null, [kResistStopPropagation]: true });
  }
  if (signal === undefined || oncancel === undefined) return promise;
  const listener = oncancel;
  return SafePromisePrototypeFinally(
    promise,
    () => signal.removeEventListener('abort', listener));
}

async function* setInterval<T = void>(after?: number, value?: T,
                                      options: TimerOptions = kEmptyObject): AsyncGenerator<T, never, undefined> {
  if (typeof after !== 'undefined') {
    validateNumber(after, 'delay');
  }

  validateObject(options, 'options');

  if (typeof options?.signal !== 'undefined') {
    validateAbortSignal(options.signal, 'options.signal');
  }

  if (typeof options?.ref !== 'undefined') {
    validateBoolean(options.ref, 'options.ref');
  }

  const { signal, ref = true } = options;

  if (signal?.aborted) {
    throw new AbortError(undefined, { cause: signal.reason });
  }

  let onCancel: (() => void) | undefined;
  let interval: VelaTimeout | undefined;
  try {
    let notYielded = 0;
    let callback: ((value?: unknown) => void) | undefined;
    interval = globalThis.setInterval(() => {
      notYielded++;
      if (callback) {
        callback();
        callback = undefined;
      }
    }, after);
    if (!ref) interval.unref();
    if (signal) {
      onCancel = () => {
        clearInterval(interval);
        if (callback) {
          callback(
            PromiseReject(
              new AbortError(undefined, { cause: signal.reason })));
          callback = undefined;
        }
      };
      kResistStopPropagation ??= require('node:internal/event_target').kResistStopPropagation;
      signal.addEventListener('abort', onCancel, { __proto__: null, once: true, [kResistStopPropagation]: true });
    }

    while (!signal?.aborted) {
      if (notYielded === 0) {
        await new Promise((resolve) => callback = resolve);
      }
      for (; notYielded > 0; notYielded--) {
        yield value as T;
      }
    }
    throw new AbortError(undefined, { cause: signal?.reason });
  } finally {
    clearInterval(interval);
    if (onCancel !== undefined) signal?.removeEventListener('abort', onCancel);
  }
}

// TODO(@jasnell): Scheduler is an API currently being discussed by WICG
// for Web Platform standardization: https://github.com/WICG/scheduling-apis
// The scheduler.yield() and scheduler.wait() methods correspond roughly to
// the awaitable setTimeout and setImmediate implementations here. This api
// should be considered to be experimental until the spec for these are
// finalized. Note, also, that Scheduler is expected to be defined as a global,
// but while the API is experimental we shouldn't expose it as such.
class Scheduler {
  declare [kScheduler]?: boolean;

  constructor() {
    throw new ERR_ILLEGAL_CONSTRUCTOR();
  }

  /**
   * @returns {Promise<void>}
   */
  yield(): Promise<void> {
    if (!this[kScheduler])
      throw new ERR_INVALID_THIS('Scheduler');
    return setImmediate();
  }

  /**
   * @param {number} delay
   * @param {{ signal?: AbortSignal }} [options]
   * @returns {Promise<void>}
   */
  wait(delay: number, options?: TimerOptions): Promise<void> {
    if (!this[kScheduler])
      throw new ERR_INVALID_THIS('Scheduler');
    return setTimeout(delay, undefined, options);
  }
}

const scheduler: Scheduler = ReflectConstruct(function(this: Scheduler) {
  this[kScheduler] = true;
}, [], Scheduler);

const timersPromises = {
  setTimeout,
  setImmediate,
  setInterval,
  scheduler,
};

export default timersPromises;
export { timersPromises as 'module.exports' };
export { setTimeout, setImmediate, setInterval, scheduler };
