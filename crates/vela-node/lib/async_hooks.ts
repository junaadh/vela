// Ported from Node.js v26.12.1, lib/async_hooks.js and lib/internal/async_context_frame.js
// (MIT: see crates/vela-node/LICENSE). Minimal in-process async_hooks implementation
// supporting AsyncResource, AsyncLocalStorage, createHook, executionAsyncId, and triggerAsyncId.

import { codes } from 'node:internal/errors';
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

function syncTimerAsyncHooks(): void {
  const loop = internalBinding('vela_loop');
  if (activeHooks.length > 0 || alsActive) {
    loop.setAsyncContextHooks(
      () => {
        const id = executionAsyncId();
        const ctx = getAsyncContext();
        const domain = activeProcessDomain();
        if (id === 1 && ctx === undefined && domain === null) return undefined;
        return [id, ctx, domain];
      },
      (captured: unknown, fn: () => void) => {
        const [id, ctx, domain] = captured as [number, unknown, DomainLike | null];
        const prevCtx = setAsyncContext(ctx);
        const hasHooks = activeHooks.length > 0 && id !== 1;
        if (domain !== null) domain.enter();
        if (hasHooks) {
          ArrayPrototypePush(asyncIdStack, id);
          ArrayPrototypePush(triggerIdStack, id);
          emitBefore(id);
        }
        try {
          fn();
          if (domain !== null) domain.exit();
        } catch (err) {
          if (domain !== null) {
            if (!domain._errorHandler(err)) throw err;
          } else {
            throw err;
          }
        } finally {
          setAsyncContext(prevCtx);
          if (hasHooks) {
            emitAfter(id);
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

interface AsyncResourceOptions {
  triggerAsyncId?: number;
  requireManualDestroy?: boolean;
}

class AsyncResource {
  #asyncId: number;
  #triggerAsyncId: number;
  #destroyed: boolean;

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

    if (triggerId < 0) {
      throw new ERR_INVALID_ASYNC_ID('triggerAsyncId', triggerId);
    }

    const id = nextAsyncId++;
    this.#asyncId = id;
    this.#triggerAsyncId = triggerId;
    this.#destroyed = false;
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
    try {
      return ReflectApply(fn, thisArg as This, args);
    } finally {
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
    const snap = getAsyncContext();
    return function (this: unknown, ...args: Args): Result {
      const prev = setAsyncContext(snap);
      try {
        return ReflectApply(fn, this, args);
      } finally {
        setAsyncContext(prev);
      }
    };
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
    const prev = getAsyncContext();
    const cur = prev as Map<AsyncLocalStorage<unknown>, unknown> | undefined;
    const next = cur
      ? new SafeMap<AsyncLocalStorage<unknown>, unknown>(cur)
      : new SafeMap<AsyncLocalStorage<unknown>, unknown>();
    next.set(this as AsyncLocalStorage<unknown>, store);
    setAsyncContext(next);
    let disposed = false;
    return {
      [Symbol.dispose]: (): void => {
        if (!disposed) {
          disposed = true;
          setAsyncContext(prev);
        }
      },
    };
  }

  run<R, Args extends unknown[]>(store: T, callback: (...args: Args) => R, ...args: Args): R {
    this.#ensurePropagation();
    const prev = getAsyncContext();
    const cur = prev as Map<AsyncLocalStorage<unknown>, unknown> | undefined;
    const next = cur
      ? new SafeMap<AsyncLocalStorage<unknown>, unknown>(cur)
      : new SafeMap<AsyncLocalStorage<unknown>, unknown>();
    next.set(this as AsyncLocalStorage<unknown>, store);
    setAsyncContext(next);
    try {
      return ReflectApply(callback, undefined, ArrayPrototypeSlice(args));
    } finally {
      setAsyncContext(prev);
    }
  }

  exit<R, Args extends unknown[]>(callback: (...args: Args) => R, ...args: Args): R {
    const prev = getAsyncContext();
    const cur = prev as Map<AsyncLocalStorage<unknown>, unknown> | undefined;
    if (cur && cur.has(this as AsyncLocalStorage<unknown>)) {
      const next = new SafeMap<AsyncLocalStorage<unknown>, unknown>(cur);
      next.delete(this as AsyncLocalStorage<unknown>);
      setAsyncContext(next.size > 0 ? next : undefined);
    }
    try {
      return ReflectApply(callback, undefined, ArrayPrototypeSlice(args));
    } finally {
      setAsyncContext(prev);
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
};
export type { AsyncResourceOptions, HookCallbacks };
