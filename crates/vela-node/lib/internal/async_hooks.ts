// Ported from Node.js v26.12.1, lib/async_hooks.js, lib/internal/async_hooks.js and
// lib/internal/async_context_frame.js (MIT: see crates/vela-node/LICENSE). The state of the
// hooks and all of node:async_hooks, which re-exports what is public.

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
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ObjectDefineProperties,
  ReflectApply,
  SafeFinalizationRegistry,
  SafeMap,
  ArrayPrototypeIndexOf,
  ArrayPrototypeSplice,
  NumberIsSafeInteger,
  ObjectFreeze,
  ObjectPrototypeHasOwnProperty,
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

// On the hook itself, as Node has them: each is called with the hook as `this`.
const initSymbol: unique symbol = Symbol('init') as typeof initSymbol;
const beforeSymbol: unique symbol = Symbol('before') as typeof beforeSymbol;
const afterSymbol: unique symbol = Symbol('after') as typeof afterSymbol;
const destroySymbol: unique symbol = Symbol('destroy') as typeof destroySymbol;
const promiseResolveSymbol: unique symbol = Symbol('promiseResolve') as typeof promiseResolveSymbol;

let nextAsyncId = 2;
const asyncIdStack: number[] = [1];
const triggerIdStack: number[] = [0];
// Node's `execution_async_resources`: the resource of each entry of the stacks.
const topLevelResource = {};
const resourceStack: object[] = [topLevelResource];
// Where the top entry is; what is above it is left from before.
let depth = 0;
// A callback can enable or disable hooks. Keep each dispatch on its original snapshot.
let activeHooks: AsyncHook[] = [];
// The timers, immediates and ticks not destroyed yet: their hooks know them by id.
const resourceById: Map<number, object> = new SafeMap();

function executionAsyncId(): number {
  return asyncIdStack[depth];
}

function triggerAsyncId(): number {
  return triggerIdStack[depth];
}

function executionAsyncResource(): object {
  return resourceStack[depth];
}

function pushAsyncContext(asyncId: number, triggerId: number, resource: object): void {
  depth++;
  asyncIdStack[depth] = asyncId;
  triggerIdStack[depth] = triggerId;
  resourceStack[depth] = resource;
}

function popAsyncContext(): void {
  // An uncaught exception emptied the stacks meanwhile.
  if (depth === 0) return;
  resourceStack[depth] = topLevelResource;
  depth--;
}

function emitInit(asyncId: number, type: string, triggerId: number, resource: object): void {
  const hooks = activeHooks;
  for (let i = 0; i < hooks.length; i++) {
    const hook = hooks[i];
    if (hook[initSymbol] !== undefined) {
      hook[initSymbol](asyncId, type, triggerId, resource);
    }
  }
}

function emitBefore(asyncId: number): void {
  const hooks = activeHooks;
  for (let i = 0; i < hooks.length; i++) {
    const hook = hooks[i];
    if (hook[beforeSymbol] !== undefined) {
      hook[beforeSymbol](asyncId);
    }
  }
}

function emitAfter(asyncId: number): void {
  const hooks = activeHooks;
  for (let i = 0; i < hooks.length; i++) {
    const hook = hooks[i];
    if (hook[afterSymbol] !== undefined) {
      hook[afterSymbol](asyncId);
    }
  }
}

function destroyHooksExist(): boolean {
  for (let i = 0; i < activeHooks.length; i++) {
    if (activeHooks[i][destroySymbol] !== undefined) return true;
  }
  return false;
}

// Node's `AsyncWrap::EmitDestroy` (src/async_wrap.cc): the hooks hear of it in the next
// check phase, or in a microtask once very many wait.
let destroyed: number[] = [];

function runDestroyHooks(): void {
  while (destroyed.length > 0) {
    const ids = destroyed;
    destroyed = [];
    for (let at = 0; at < ids.length; at++) {
      const hooks = activeHooks;
      for (let i = 0; i < hooks.length; i++) {
        hooks[i][destroySymbol]?.(ids[at]);
      }
    }
  }
}

function emitDestroy(asyncId: number): void {
  if (!destroyHooksExist()) return;
  if (destroyed.length === 0) internalBinding('vela_loop').setNativeImmediate(runDestroyHooks);
  if (destroyed.length === 16384) queueMicrotask(runDestroyHooks);
  ArrayPrototypePush(destroyed, asyncId);
}

/** A resource whose collection destroys it, unless its owner did. */
interface Destroyable {
  asyncId: number;
  destroyed: boolean;
}

let collected: FinalizationRegistry<Destroyable> | undefined;

function registerDestroyHook(target: object, resource: Destroyable): void {
  collected ??= new SafeFinalizationRegistry<Destroyable>((held) => {
    if (!held.destroyed) emitDestroy(held.asyncId);
  });
  collected.register(target, resource);
}

function emitPromiseResolve(asyncId: number): void {
  const hooks = activeHooks;
  for (let i = 0; i < hooks.length; i++) {
    const hook = hooks[i];
    if (hook[promiseResolveSymbol] !== undefined) {
      hook[promiseResolveSymbol](asyncId);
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
  emitInit(id, 'PROMISE', triggerId, promise);
  if (destroyHooksExist()) registerDestroyHook(promise, { asyncId: id, destroyed: false });
}

function onPromiseResolve(promise: object): void {
  const id = promiseIds.get(promise);
  if (id !== undefined) emitPromiseResolve(id);
}

function onResourceInit(resource: object, type: string): number {
  const id = nextAsyncId++;
  const triggerId = getDefaultTriggerAsyncId();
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
  pushAsyncContext(id, triggerId, promise);
  emitBefore(id);
}

function onPromiseAfter(promise: object): void {
  const id = promiseIds.get(promise);
  if (id === undefined) return;
  emitAfter(id);
  popAsyncContext();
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
        const trigger = getDefaultTriggerAsyncId();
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
          pushAsyncContext(asyncId, triggerAsyncId, resourceById.get(asyncId) ?? topLevelResource);
          emitBefore(asyncId);
        }
        // As Node's InternalCallbackScope: an error that escapes the callback reaches the
        // uncaught-exception handlers while the callback's context and ids are still current
        // (the REPL finds its owner through them); `uncaughtHandled` ends them afterwards.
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
          if (!escaped) {
            setAsyncContext(prevCtx);
            if (hasHooks) {
              emitAfter(asyncId);
              popAsyncContext();
            }
          }
        }
      },
    );
  } else {
    loop.setAsyncContextHooks(undefined, undefined);
  }
}

/** What an addon's callbacks run in: Node's `AsyncResource` and `AsyncContext` (src/node_api.cc). */
interface NativeResource {
  readonly asyncId: number;
  readonly triggerId: number;
  readonly resource: object;
  /** The storages' values where it was made. */
  readonly context: unknown;
}

// Node's `InternalCallbackScope`s (src/api/callback.cc) that are open.
// Of each its id, and the storages' values to go back to.
const nativeScopeIds: number[] = [];
const nativeScopeContexts: unknown[] = [];
let nativeScopeCount = 0;

function newNativeResource(resource: object, type: string): NativeResource {
  const made = { asyncId: nextAsyncId++, triggerId: getDefaultTriggerAsyncId(), resource, context: getAsyncContext() };
  emitInit(made.asyncId, type, made.triggerId, resource);
  return made;
}

function destroyNativeResource(made: NativeResource): void {
  emitDestroy(made.asyncId);
}

/**
 * A scope of `made`, without the storages' values: Node's `CallbackScope` loses them. For
 * `napi_make_callback` on `receiver` they are those of `made`, which may be none at all.
 */
function enterNativeScope(made: NativeResource | undefined, receiver: object | undefined): void {
  // `pushAsyncContext`, written out: this runs for every callback of the event loop.
  const at = ++depth;
  let asyncId = 0;
  if (made === undefined) {
    asyncIdStack[at] = 0;
    triggerIdStack[at] = 0;
    resourceStack[at] = receiver ?? topLevelResource;
  } else {
    asyncId = made.asyncId;
    asyncIdStack[at] = asyncId;
    triggerIdStack[at] = made.triggerId;
    resourceStack[at] = made.resource;
  }
  nativeScopeIds[nativeScopeCount] = asyncId;
  // Without a storage there are no values.
  if (alsActive) {
    nativeScopeContexts[nativeScopeCount] =
      setAsyncContext(made === undefined || receiver === undefined ? undefined : made.context);
  }
  nativeScopeCount++;
  if (asyncId !== 0 && activeHooks.length > 0) emitBefore(asyncId);
}

function leaveNativeScope(failed: boolean): void {
  if (nativeScopeCount === 0) return;
  const asyncId = nativeScopeIds[--nativeScopeCount];
  if (!failed && asyncId !== 0 && activeHooks.length > 0) emitAfter(asyncId);
  if (depth !== 0) resourceStack[depth--] = topLevelResource;
  if (alsActive) {
    setAsyncContext(nativeScopeContexts[nativeScopeCount]);
    nativeScopeContexts[nativeScopeCount] = undefined;
  }
}

// The end of `createOnGlobalUncaughtException` (lib/internal/process/execution.js): the
// `after` hooks of all that ran. An addon's scopes then close, and tell it once more.
internalBinding('vela_loop').setUncaughtHandledHook(function uncaughtHandled(): void {
  while (depth > 0) {
    const asyncId = executionAsyncId();
    if (asyncId !== 0) emitAfter(asyncId);
    popAsyncContext();
  }
  while (nativeScopeCount > 0) {
    const asyncId = nativeScopeIds[--nativeScopeCount];
    nativeScopeContexts[nativeScopeCount] = undefined;
    if (asyncId !== 0) emitAfter(asyncId);
  }
});

class AsyncHook {
  [initSymbol]: HookCallbacks['init'];
  [beforeSymbol]: HookCallbacks['before'];
  [afterSymbol]: HookCallbacks['after'];
  [destroySymbol]: HookCallbacks['destroy'];
  [promiseResolveSymbol]: HookCallbacks['promiseResolve'];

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
    this[initSymbol] = init;
    this[beforeSymbol] = before;
    this[afterSymbol] = after;
    this[destroySymbol] = destroy;
    this[promiseResolveSymbol] = promiseResolve;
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
  #destroyable: Destroyable | undefined = undefined;
  #asyncContext: unknown;

  constructor(type: string, opts: number | AsyncResourceOptions = {}) {
    validateString(type, 'type');
    if (type.length === 0) {
      throw new ERR_ASYNC_TYPE(type);
    }

    let triggerId: number;
    let requireManualDestroy: boolean | undefined = false;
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
      requireManualDestroy = opts.requireManualDestroy;
      if (requireManualDestroy !== undefined) {
        validateBoolean(requireManualDestroy, 'options.requireManualDestroy');
      }
    }

    // Node rejects a non-integer id and anything below -1. -1 itself is allowed.
    if (!NumberIsSafeInteger(triggerId) || triggerId < -1) {
      throw new ERR_INVALID_ASYNC_ID('triggerAsyncId', triggerId);
    }

    const id = nextAsyncId++;
    this.#asyncId = id;
    this.#triggerAsyncId = triggerId;
    this.#asyncContext = getAsyncContext();
    emitInit(id, type, triggerId, this);
    if (!requireManualDestroy && destroyHooksExist()) {
      this.#destroyable = { asyncId: id, destroyed: false };
      registerDestroyHook(this, this.#destroyable);
    }
  }

  runInAsyncScope<This, Result, Args extends unknown[]>(
    fn: (this: This, ...args: Args) => Result,
    thisArg?: This,
    ...args: Args
  ): Result {
    const id = this.#asyncId;
    const triggerId = this.#triggerAsyncId;
    pushAsyncContext(id, triggerId, this);
    emitBefore(id);
    const prevContext = setAsyncContext(this.#asyncContext);
    try {
      return ReflectApply(fn, thisArg as This, args);
    } finally {
      setAsyncContext(prevContext);
      emitAfter(id);
      popAsyncContext();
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
    if (this.#destroyable !== undefined) this.#destroyable.destroyed = true;
    emitDestroy(this.#asyncId);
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

// Of Node 26.12.1, by name and number.
const asyncWrapProviders = ObjectFreeze({
  __proto__: null,
  NONE: 0,
  DIRHANDLE: 1,
  DNSCHANNEL: 2,
  ELDHISTOGRAM: 3,
  FILEHANDLE: 4,
  FILEHANDLECLOSEREQ: 5,
  BLOBREADER: 6,
  FSEVENTWRAP: 7,
  FSREQCALLBACK: 8,
  FSREQPROMISE: 9,
  GETADDRINFOREQWRAP: 10,
  GETNAMEINFOREQWRAP: 11,
  HEAPSNAPSHOT: 12,
  HTTP2SESSION: 13,
  HTTP2STREAM: 14,
  HTTP2PING: 15,
  HTTP2SETTINGS: 16,
  HTTPINCOMINGMESSAGE: 17,
  HTTPCLIENTREQUEST: 18,
  LOCKS: 19,
  DTLS_ENDPOINT: 20,
  DTLS_SESSION: 21,
  JSSTREAM: 22,
  MESSAGEPORT: 23,
  PIPECONNECTWRAP: 24,
  PIPESERVERWRAP: 25,
  PIPEWRAP: 26,
  PROCESSWRAP: 27,
  PROMISE: 28,
  QUERYWRAP: 29,
  QUIC_ENDPOINT: 30,
  QUIC_LOGSTREAM: 31,
  QUIC_SESSION: 32,
  QUIC_STREAM: 33,
  QUIC_UDP: 34,
  SHUTDOWNWRAP: 35,
  SIGNALWRAP: 36,
  STATWATCHER: 37,
  STREAMPIPE: 38,
  TCPCONNECTWRAP: 39,
  TCPSERVERWRAP: 40,
  TCPWRAP: 41,
  TTYWRAP: 42,
  UDPSENDWRAP: 43,
  UDPWRAP: 44,
  SIGINTWATCHDOG: 45,
  WORKER: 46,
  WORKERCPUPROFILE: 47,
  WORKERCPUUSAGE: 48,
  WORKERHEAPPROFILE: 49,
  WORKERHEAPSNAPSHOT: 50,
  WORKERHEAPSTATISTICS: 51,
  WRITEWRAP: 52,
  ZLIB: 53,
  CHECKPRIMEREQUEST: 54,
  PBKDF2REQUEST: 55,
  KEYPAIRGENREQUEST: 56,
  KEYGENREQUEST: 57,
  KEYEXPORTREQUEST: 58,
  ARGON2REQUEST: 59,
  CIPHERREQUEST: 60,
  DERIVEBITSREQUEST: 61,
  HASHREQUEST: 62,
  RANDOMBYTESREQUEST: 63,
  RANDOMPRIMEREQUEST: 64,
  SCRYPTREQUEST: 65,
  SIGNREQUEST: 66,
  TLSWRAP: 67,
  VERIFYREQUEST: 68,
});

const ownerSymbol: unique symbol = Symbol('owner_symbol') as typeof ownerSymbol;

const symbols: {
  readonly async_id_symbol: typeof asyncIdSymbol;
  readonly trigger_async_id_symbol: typeof triggerAsyncIdSymbol;
  readonly async_local_storage_context_symbol: typeof asyncLocalStorageContextSymbol;
  readonly owner_symbol: typeof ownerSymbol;
} = {
  async_id_symbol: asyncIdSymbol,
  trigger_async_id_symbol: triggerAsyncIdSymbol,
  async_local_storage_context_symbol: asyncLocalStorageContextSymbol,
  owner_symbol: ownerSymbol,
};

// What the resources made next are triggered by, when it is not what runs (-1).
let defaultTriggerAsyncId = -1;

function getDefaultTriggerAsyncId(): number {
  return defaultTriggerAsyncId < 0 ? asyncIdStack[depth] : defaultTriggerAsyncId;
}

/** The id `object` has as a resource, given to it when it has none. */
function getOrSetAsyncId(object: { [asyncIdSymbol]?: number }): number {
  if (ObjectPrototypeHasOwnProperty(object, asyncIdSymbol)) {
    return object[asyncIdSymbol] as number;
  }

  return object[asyncIdSymbol] = newAsyncId();
}

/** Runs `block` with `triggerAsyncId` as what triggers the resources it makes. */
function defaultTriggerAsyncIdScope<Args extends unknown[], Result>(
  triggerAsyncId: number | undefined,
  block: (...args: Args) => Result,
  ...args: Args
): Result {
  if (triggerAsyncId === undefined) return ReflectApply(block, null, args);
  const oldDefaultTriggerAsyncId = defaultTriggerAsyncId;
  defaultTriggerAsyncId = triggerAsyncId;
  try {
    return ReflectApply(block, null, args);
  } finally {
    defaultTriggerAsyncId = oldDefaultTriggerAsyncId;
  }
}

const asyncHooksInternal = {
  executionAsyncId,
  triggerAsyncId,
  symbols,
  enabledHooksExist,
  newAsyncId,
  getDefaultTriggerAsyncId,
};

export default asyncHooksInternal;
export {
  asyncHooksInternal as 'module.exports',
  AsyncLocalStorage,
  AsyncResource,
  createHook,
  executionAsyncId,
  executionAsyncResource,
  triggerAsyncId,
  asyncWrapProviders,
  symbols,
  asyncIdSymbol,
  enabledHooksExist,
  newAsyncId,
  getDefaultTriggerAsyncId,
  defaultTriggerAsyncIdScope,
  getOrSetAsyncId,
  newNativeResource,
  destroyNativeResource,
  enterNativeScope,
  leaveNativeScope,
};
export type { AsyncResourceOptions, HookCallbacks, NativeResource };
