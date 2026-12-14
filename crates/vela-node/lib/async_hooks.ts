// Ported from Node.js v26.12.1, lib/async_hooks.js and lib/internal/async_context_frame.js
// (MIT: see crates/vela-node/LICENSE). Minimal in-process async_hooks implementation
// supporting AsyncResource, AsyncLocalStorage, createHook, executionAsyncId, and triggerAsyncId.

import { codes } from 'node:internal/errors';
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
  SafeSet,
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
const activeHooks: Set<AsyncHook> = new SafeSet();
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
  for (const hook of activeHooks) {
    if (hook._callbacks.init !== undefined) {
      hook._callbacks.init(asyncId, type, triggerId, resource);
    }
  }
}

function emitBefore(asyncId: number): void {
  for (const hook of activeHooks) {
    if (hook._callbacks.before !== undefined) {
      hook._callbacks.before(asyncId);
    }
  }
}

function emitAfter(asyncId: number): void {
  for (const hook of activeHooks) {
    if (hook._callbacks.after !== undefined) {
      hook._callbacks.after(asyncId);
    }
  }
}

function emitDestroy(asyncId: number): void {
  for (const hook of activeHooks) {
    if (hook._callbacks.destroy !== undefined) {
      hook._callbacks.destroy(asyncId);
    }
  }
}

function syncTimerAsyncHooks(): void {
  const loop = internalBinding('vela_loop');
  if (activeHooks.size > 0) {
    loop.setAsyncContextHooks(
      () => {
        const id = executionAsyncId();
        return id === 1 ? undefined : id;
      },
      (ctx: unknown, fn: () => void) => {
        const id = ctx as number;
        ArrayPrototypePush(asyncIdStack, id);
        ArrayPrototypePush(triggerIdStack, id);
        emitBefore(id);
        try {
          fn();
        } finally {
          emitAfter(id);
          ArrayPrototypePop(asyncIdStack);
          ArrayPrototypePop(triggerIdStack);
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
    activeHooks.add(this);
    syncTimerAsyncHooks();
    return this;
  }

  disable(): this {
    activeHooks.delete(this);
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
  #enabled = false;
  #name: string;

  constructor(options?: { defaultValue?: T; name?: string }) {
    if (options !== undefined) {
      validateObject(options, 'options');
      if (options.defaultValue !== undefined) {
        this.#store = options.defaultValue;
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
    const resource = new AsyncResource('AsyncLocalStorage.snapshot');
    return <R, Args extends unknown[]>(cb: (...args: Args) => R, ...args: Args): R =>
      resource.runInAsyncScope(cb, undefined, ...args);
  }

  disable(): void {
    this.#enabled = false;
    this.#store = undefined;
  }

  getStore(): T | undefined {
    return this.#enabled ? this.#store : undefined;
  }

  enterWith(store: T): void {
    this.#enabled = true;
    this.#store = store;
  }

  run<R, Args extends unknown[]>(store: T, callback: (...args: Args) => R, ...args: Args): R {
    const prevStore = this.#store;
    const prevEnabled = this.#enabled;
    this.#enabled = true;
    this.#store = store;
    try {
      return ReflectApply(callback, undefined, ArrayPrototypeSlice(args));
    } finally {
      this.#store = prevStore;
      this.#enabled = prevEnabled;
    }
  }

  exit<R, Args extends unknown[]>(callback: (...args: Args) => R, ...args: Args): R {
    const prevStore = this.#store;
    const prevEnabled = this.#enabled;
    this.#enabled = false;
    this.#store = undefined;
    try {
      return ReflectApply(callback, undefined, ArrayPrototypeSlice(args));
    } finally {
      this.#store = prevStore;
      this.#enabled = prevEnabled;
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
