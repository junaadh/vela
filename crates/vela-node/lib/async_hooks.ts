// Ported from Node.js v26.12.1, lib/async_hooks.js and lib/internal/async_context_frame.js
// (MIT: see crates/vela-node/LICENSE). Minimal in-process async_hooks implementation
// supporting AsyncResource, AsyncLocalStorage, createHook, executionAsyncId, and triggerAsyncId.

import { codes } from 'node:internal/errors';
import { createHook as createPromiseHook } from 'node:internal/promise_hooks';
import { getAsyncContext, setAsyncContext } from 'vela:node/process';
import {
  validateBoolean,
  validateFunction,
  validateNumber,
  validateObject,
  validateString,
} from 'node:internal/validators';

const {
  ArrayPrototypePop,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ObjectDefineProperties,
  ReflectApply,
  SafeMap,
  ArrayPrototypeIndexOf,
  ArrayPrototypeSplice,
  NumberIsSafeInteger,
  SafeWeakMap,
  SymbolDispose,
} = primordials;

const { ERR_ASYNC_CALLBACK, ERR_ASYNC_TYPE, ERR_INVALID_ASYNC_ID } = codes;

interface HookCallbacks {
  init?: (asyncId: number, type: string, triggerAsyncId: number, resource: object) => void;
  before?: (asyncId: number) => void;
  after?: (asyncId: number) => void;
  destroy?: (asyncId: number) => void;
  promiseResolve?: (asyncId: number) => void;
}

let nextAsyncId = 2;
const asyncIdStack: number[] = [1];
const triggerIdStack: number[] = [0];
// A callback can enable or disable hooks. Keep each dispatch on its original snapshot.
let activeHooks: AsyncHook[] = [];
const resourceById: Map<number, object> = new SafeMap();

function executionAsyncId(): number {
  return asyncIdStack[asyncIdStack.length - 1];
}

function triggerAsyncId(): number {
  return triggerIdStack[triggerIdStack.length - 1];
}

function executionAsyncResource(): object {
  const id = executionAsyncId();
  return resourceById.get(id) ?? globalThis;
}

function emitInit(asyncId: number, type: string, triggerId: number, resource: object): void {
  const hooks = activeHooks;
  for (let i = 0; i < hooks.length; i++) {
    const hook = hooks[i];
    if (hook._callbacks.init !== undefined) {
      hook._callbacks.init(asyncId, type, triggerId, resource);
    }
  }
}

function emitBefore(asyncId: number): void {
  const hooks = activeHooks;
  for (let i = 0; i < hooks.length; i++) {
    const hook = hooks[i];
    if (hook._callbacks.before !== undefined) {
      hook._callbacks.before(asyncId);
    }
  }
}

function emitAfter(asyncId: number): void {
  const hooks = activeHooks;
  for (let i = 0; i < hooks.length; i++) {
    const hook = hooks[i];
    if (hook._callbacks.after !== undefined) {
      hook._callbacks.after(asyncId);
    }
  }
}

function emitDestroy(asyncId: number): void {
  const hooks = activeHooks;
  for (let i = 0; i < hooks.length; i++) {
    const hook = hooks[i];
    if (hook._callbacks.destroy !== undefined) {
      hook._callbacks.destroy(asyncId);
    }
  }
}

function emitPromiseResolve(asyncId: number): void {
  const hooks = activeHooks;
  for (let i = 0; i < hooks.length; i++) {
    const hook = hooks[i];
    if (hook._callbacks.promiseResolve !== undefined) {
      hook._callbacks.promiseResolve(asyncId);
    }
  }
}

const promiseIds: WeakMap<object, number> = new SafeWeakMap();
const promiseTriggers: WeakMap<object, number> = new SafeWeakMap();

function onPromiseInit(promise: object, parent?: object): void {
  if (promiseIds.has(promise)) return;
  const id = nextAsyncId++;
  let triggerId = executionAsyncId();
  if (parent !== undefined) {
    const parentId = promiseIds.get(parent);
    if (parentId !== undefined) triggerId = parentId;
  }
  promiseIds.set(promise, id);
  promiseTriggers.set(promise, triggerId);
  resourceById.set(id, promise);
  emitInit(id, 'PROMISE', triggerId, promise);
}

function onPromiseResolve(promise: object): void {
  const id = promiseIds.get(promise);
  if (id !== undefined) emitPromiseResolve(id);
}

function onResourceInit(resource: object, type: string): number {
  const id = nextAsyncId++;
  const triggerId = executionAsyncId();
  resourceById.set(id, resource);
  emitInit(id, type, triggerId, resource);
  return id;
}

function onResourceDestroy(asyncId: number): void {
  resourceById.delete(asyncId);
  emitDestroy(asyncId);
}

let alsActive = false;

/** A domain, as `domain.ts` puts it on `process.domain`. */
interface DomainLike {
  enter(): void;
  exit(): void;
  _errorHandler(err: unknown): boolean;
}

function activeProcessDomain(): DomainLike | null {
  const domain: unknown = Reflect.get(process, 'domain');
  if (domain === null || domain === undefined || typeof domain !== 'object') return null;
  if (!('enter' in domain) || !('exit' in domain) || !('_errorHandler' in domain)) return null;
  return domain as DomainLike;
}

function onPromiseBefore(promise: object): void {
  const id = promiseIds.get(promise);
  if (id === undefined) return;
  const triggerId = promiseTriggers.get(promise) ?? id;
  ArrayPrototypePush(asyncIdStack, id);
  ArrayPrototypePush(triggerIdStack, triggerId);
  emitBefore(id);
}

function onPromiseAfter(promise: object): void {
  const id = promiseIds.get(promise);
  if (id === undefined) return;
  emitAfter(id);
  ArrayPrototypePop(asyncIdStack);
  ArrayPrototypePop(triggerIdStack);
}

let stopPromiseHook: (() => void) | undefined;

function syncTimerAsyncHooks(): void {
  const loop = internalBinding('vela_loop');
  if (activeHooks.length > 0) {
    if (stopPromiseHook === undefined) {
      stopPromiseHook = createPromiseHook({
        init: onPromiseInit,
        before: onPromiseBefore,
        after: onPromiseAfter,
        settled: onPromiseResolve,
      });
    }
    loop.setResourceInitHook(onResourceInit);
    loop.setResourceDestroyHook(onResourceDestroy);
  } else {
    if (stopPromiseHook !== undefined) {
      stopPromiseHook();
      stopPromiseHook = undefined;
    }
    loop.setResourceInitHook(undefined);
    loop.setResourceDestroyHook(undefined);
  }
  if (activeHooks.length > 0 || alsActive) {
    loop.setAsyncContextHooks(
      () => {
        const trigger = executionAsyncId();
        const ctx = getAsyncContext();
        const domain = activeProcessDomain();
        return [trigger, ctx, domain];
      },
      // Named, as Node's `processImmediate` and `listOnTimeout` are (see vm.ts).
      function runInAsyncContext(captured: unknown, asyncId: number, triggerAsyncId: number, fn: () => void): void {
        const snapshot = Array.isArray(captured) ? captured as [number, unknown, DomainLike | null] : undefined;
        const ctx = snapshot?.[1];
        const domain = snapshot?.[2] ?? null;
        const prevCtx = setAsyncContext(ctx);
        const hasHooks = activeHooks.length > 0 && asyncId !== 0;
        if (domain !== null) domain.enter();
        if (hasHooks) {
          ArrayPrototypePush(asyncIdStack, asyncId);
          ArrayPrototypePush(triggerIdStack, triggerAsyncId);
          emitBefore(asyncId);
        }
        // As Node's InternalCallbackScope: an error that escapes the callback reaches the
        // uncaught-exception handlers while the callback's context is still current (the
        // REPL finds its owner through it). Those handlers reset the context afterwards.
        let escaped = false;
        try {
          fn();
          if (domain !== null) domain.exit();
        } catch (err) {
          if (domain === null || !domain._errorHandler(err)) {
            escaped = true;
            throw err;
          }
        } finally {
          if (!escaped) setAsyncContext(prevCtx);
          if (hasHooks) {
            emitAfter(asyncId);
            ArrayPrototypePop(asyncIdStack);
            ArrayPrototypePop(triggerIdStack);
          }
        }
      },
    );
  } else {
    loop.setAsyncContextHooks(undefined, undefined);
  }
}

class AsyncHook {
  _callbacks: HookCallbacks;

  constructor(callbacks: HookCallbacks) {
    validateObject(callbacks, 'callbacks');
    const { init, before, after, destroy, promiseResolve } = callbacks;
    if (init !== undefined && typeof init !== 'function') {
      throw new ERR_ASYNC_CALLBACK('hook.init');
    }
    if (before !== undefined && typeof before !== 'function') {
      throw new ERR_ASYNC_CALLBACK('hook.before');
    }
    if (after !== undefined && typeof after !== 'function') {
      throw new ERR_ASYNC_CALLBACK('hook.after');
    }
    if (destroy !== undefined && typeof destroy !== 'function') {
      throw new ERR_ASYNC_CALLBACK('hook.destroy');
    }
    if (promiseResolve !== undefined && typeof promiseResolve !== 'function') {
      throw new ERR_ASYNC_CALLBACK('hook.promiseResolve');
    }
    this._callbacks = { init, before, after, destroy, promiseResolve };
  }

  enable(): this {
    if (ArrayPrototypeIndexOf(activeHooks, this) !== -1) return this;
    activeHooks = ArrayPrototypeSlice(activeHooks);
    ArrayPrototypePush(activeHooks, this);
    syncTimerAsyncHooks();
    return this;
  }

  disable(): this {
    const index = ArrayPrototypeIndexOf(activeHooks, this);
    if (index === -1) return this;
    activeHooks = ArrayPrototypeSlice(activeHooks);
    ArrayPrototypeSplice(activeHooks, index, 1);
    syncTimerAsyncHooks();
    return this;
  }
}

function createHook(callbacks: HookCallbacks): AsyncHook {
  return new AsyncHook(callbacks);
}

function enabledHooksExist(): boolean {
  return activeHooks.length > 0;
}

function newAsyncId(): number {
  return nextAsyncId++;
}

const asyncIdSymbol: unique symbol = Symbol('async_id_symbol') as typeof asyncIdSymbol;
const triggerAsyncIdSymbol: unique symbol = Symbol('trigger_async_id_symbol') as typeof triggerAsyncIdSymbol;
const asyncLocalStorageContextSymbol: unique symbol = Symbol('kAsyncLocalStorageContext') as typeof asyncLocalStorageContextSymbol;

interface AsyncResourceOptions {
  triggerAsyncId?: number;
  requireManualDestroy?: boolean;
}

class AsyncResource {
  #asyncId: number;
  #triggerAsyncId: number;
  #destroyed: boolean;
  #asyncContext: unknown;

  constructor(type: string, opts: number | AsyncResourceOptions = {}) {
    validateString(type, 'type');
    if (type.length === 0) {
      throw new ERR_ASYNC_TYPE(type);
    }

    let triggerId: number;
    if (typeof opts === 'number') {
      triggerId = opts;
    } else {
      validateObject(opts, 'options');
      if (opts.triggerAsyncId !== undefined) {
        validateNumber(opts.triggerAsyncId, 'options.triggerAsyncId');
        triggerId = opts.triggerAsyncId;
      } else {
        triggerId = executionAsyncId();
      }
      if (opts.requireManualDestroy !== undefined) {
        validateBoolean(opts.requireManualDestroy, 'options.requireManualDestroy');
      }
    }

    // Node rejects a non-integer id and anything below -1. -1 itself is allowed.
    if (!NumberIsSafeInteger(triggerId) || triggerId < -1) {
      throw new ERR_INVALID_ASYNC_ID('triggerAsyncId', triggerId);
    }

    const id = nextAsyncId++;
    this.#asyncId = id;
    this.#triggerAsyncId = triggerId;
    this.#destroyed = false;
    this.#asyncContext = getAsyncContext();
    resourceById.set(id, this);
    emitInit(id, type, triggerId, this);
  }

  runInAsyncScope<This, Result, Args extends unknown[]>(
    fn: (this: This, ...args: Args) => Result,
    thisArg?: This,
    ...args: Args
  ): Result {
    const id = this.#asyncId;
    const triggerId = this.#triggerAsyncId;
    ArrayPrototypePush(asyncIdStack, id);
    ArrayPrototypePush(triggerIdStack, triggerId);
    emitBefore(id);
    const prevContext = setAsyncContext(this.#asyncContext);
    try {
      return ReflectApply(fn, thisArg as This, args);
    } finally {
      setAsyncContext(prevContext);
      emitAfter(id);
      ArrayPrototypePop(asyncIdStack);
      ArrayPrototypePop(triggerIdStack);
    }
  }

  bind<Args extends unknown[], Result>(
    fn: (...args: Args) => Result,
    thisArg?: unknown,
  ): ((...args: Args) => Result) & { asyncResource: AsyncResource } {
    validateFunction(fn, 'fn');
    const resource = this;
    const bound = function(this: unknown, ...args: Args): Result {
      const target = thisArg !== undefined ? thisArg : this;
      return resource.runInAsyncScope(fn, target, ...args);
    };
    ObjectDefineProperties(bound, {
      length: { __proto__: null, configurable: true, enumerable: false, value: fn.length, writable: false },
      asyncResource: { __proto__: null, configurable: true, enumerable: true, value: resource, writable: true },
    });
    return bound as ((...args: Args) => Result) & { asyncResource: AsyncResource };
  }

  static bind<Args extends unknown[], Result>(
    fn: (...args: Args) => Result,
    type?: string,
    thisArg?: unknown,
  ): ((...args: Args) => Result) & { asyncResource: AsyncResource } {
    const resource = new AsyncResource(type || fn.name || 'bound-anonymous-fn');
    return resource.bind(fn, thisArg);
  }

  emitDestroy(): this {
    if (!this.#destroyed) {
      this.#destroyed = true;
      const id = this.#asyncId;
      resourceById.delete(id);
      emitDestroy(id);
    }
    return this;
  }

  asyncId(): number {
    return this.#asyncId;
  }

  triggerAsyncId(): number {
    return this.#triggerAsyncId;
  }
}

class AsyncLocalStorage<T = unknown> {
  #store: T | undefined = undefined;
  #defaultValue: T | undefined = undefined;
  #enabled = false;
  #name: string;

  constructor(options?: { defaultValue?: T; name?: string }) {
    if (options !== undefined) {
      validateObject(options, 'options');
      if (options.defaultValue !== undefined) {
        this.#defaultValue = options.defaultValue;
      }
      if (options.name !== undefined) {
        validateString(options.name, 'options.name');
        this.#name = options.name;
      } else {
        this.#name = '';
      }
    } else {
      this.#name = '';
    }
  }

  get name(): string {
    return this.#name;
  }

  static bind<Args extends unknown[], Result>(fn: (...args: Args) => Result): (...args: Args) => Result {
    return AsyncResource.bind(fn);
  }

  static snapshot(): <R, Args extends unknown[]>(fn: (...args: Args) => R, ...args: Args) => R {
    const snap = getAsyncContext();
    return <R, Args extends unknown[]>(cb: (...args: Args) => R, ...args: Args): R => {
      const prev = setAsyncContext(snap);
      try {
        return ReflectApply(cb, undefined, ArrayPrototypeSlice(args));
      } finally {
        setAsyncContext(prev);
      }
    };
  }

  #ensurePropagation(): void {
    if (!alsActive) {
      alsActive = true;
      syncTimerAsyncHooks();
    }
  }

  disable(): void {
    const cur = getAsyncContext() as Map<AsyncLocalStorage<unknown>, unknown> | undefined;
    if (cur && cur.has(this as AsyncLocalStorage<unknown>)) {
      const next = new SafeMap<AsyncLocalStorage<unknown>, unknown>(cur);
      next.delete(this as AsyncLocalStorage<unknown>);
      setAsyncContext(next.size > 0 ? next : undefined);
    }
    this.#enabled = false;
    this.#store = undefined;
  }

  getStore(): T | undefined {
    const cur = getAsyncContext() as Map<AsyncLocalStorage<unknown>, unknown> | undefined;
    if (cur && cur.has(this as AsyncLocalStorage<unknown>)) {
      return cur.get(this as AsyncLocalStorage<unknown>) as T;
    }
    return this.#defaultValue;
  }

  enterWith(store: T): void {
    this.#ensurePropagation();
    const cur = getAsyncContext() as Map<AsyncLocalStorage<unknown>, unknown> | undefined;
    const next = cur
      ? new SafeMap<AsyncLocalStorage<unknown>, unknown>(cur)
      : new SafeMap<AsyncLocalStorage<unknown>, unknown>();
    next.set(this as AsyncLocalStorage<unknown>, store);
    setAsyncContext(next);
  }

  withScope(store: T): Disposable {
    this.#ensurePropagation();
    const previousStore = this.getStore();
    this.enterWith(store);
    let disposed = false;
    const scope = {
      dispose: (): void => {
        if (!disposed) {
          disposed = true;
          this.enterWith(previousStore as T);
        }
      },
      [Symbol.dispose]: (): void => {
        scope.dispose();
      },
    };
    return scope;
  }

  // `run` and `exit` restore only this storage. `enterWith` on another storage
  // inside the callback stays in effect after the callback returns, as in Node.
  #restoreOwn(had: boolean, previous: unknown): void {
    const cur = getAsyncContext() as Map<AsyncLocalStorage<unknown>, unknown> | undefined;
    const next = cur
      ? new SafeMap<AsyncLocalStorage<unknown>, unknown>(cur)
      : new SafeMap<AsyncLocalStorage<unknown>, unknown>();
    if (had) next.set(this as AsyncLocalStorage<unknown>, previous);
    else next.delete(this as AsyncLocalStorage<unknown>);
    setAsyncContext(next.size > 0 ? next : undefined);
  }

  run<R, Args extends unknown[]>(store: T, callback: (...args: Args) => R, ...args: Args): R {
    this.#ensurePropagation();
    const cur = getAsyncContext() as Map<AsyncLocalStorage<unknown>, unknown> | undefined;
    const had = cur !== undefined && cur.has(this as AsyncLocalStorage<unknown>);
    const previous = had ? cur.get(this as AsyncLocalStorage<unknown>) : undefined;
    this.enterWith(store);
    try {
      return ReflectApply(callback, undefined, ArrayPrototypeSlice(args));
    } finally {
      this.#restoreOwn(had, previous);
    }
  }

  exit<R, Args extends unknown[]>(callback: (...args: Args) => R, ...args: Args): R {
    const cur = getAsyncContext() as Map<AsyncLocalStorage<unknown>, unknown> | undefined;
    const had = cur !== undefined && cur.has(this as AsyncLocalStorage<unknown>);
    const previous = had ? cur.get(this as AsyncLocalStorage<unknown>) : undefined;
    if (had && cur) {
      const next = new SafeMap<AsyncLocalStorage<unknown>, unknown>(cur);
      next.delete(this as AsyncLocalStorage<unknown>);
      setAsyncContext(next.size > 0 ? next : undefined);
    }
    try {
      return ReflectApply(callback, undefined, ArrayPrototypeSlice(args));
    } finally {
      this.#restoreOwn(had, previous);
    }
  }
}

const asyncHooks = {
  AsyncLocalStorage,
  AsyncResource,
  createHook,
  executionAsyncId,
  executionAsyncResource,
  triggerAsyncId,
};

export default asyncHooks;
export {
  asyncHooks as 'module.exports',
  AsyncLocalStorage,
  AsyncResource,
  createHook,
  executionAsyncId,
  executionAsyncResource,
  triggerAsyncId,
  enabledHooksExist,
  newAsyncId,
  asyncIdSymbol,
  triggerAsyncIdSymbol,
  asyncLocalStorageContextSymbol,
};
export type { AsyncResourceOptions, HookCallbacks };
