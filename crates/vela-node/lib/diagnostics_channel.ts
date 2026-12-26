// Ported from Node.js v26.12.1, lib/diagnostics_channel.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and the `diagnostics_channel` binding as host functions
// (`vela:node/diagnostics_channel`).

const {
  ArrayPrototypeAt,
  ArrayPrototypeIndexOf,
  ArrayPrototypePush,
  ArrayPrototypePushApply,
  ArrayPrototypeSlice,
  ArrayPrototypeSplice,
  ObjectDefineProperty,
  ObjectGetPrototypeOf,
  ObjectSetPrototypeOf,
  PromisePrototype,
  PromisePrototypeThen,
  ReflectApply,
  SafeFinalizationRegistry,
  SafeMap,
  SymbolHasInstance,
} = primordials;
// Typed as the well-known symbol itself, which a destructured binding is not (TypeScript
// widens it to `symbol`), so that it keys `Disposable`.
const SymbolDispose: typeof Symbol.dispose = primordials.SymbolDispose;

import {
  aggregateTwoErrors,
  codes,
} from 'node:internal/errors';
import {
  validateFunction,
} from 'node:internal/validators';

const { ERR_INVALID_ARG_TYPE } = codes;

const { triggerUncaughtException } = internalBinding('errors');

// The subscriber buffer is replaced when native channel storage grows, so it
// must always be accessed through the binding instead of cached.
// Vela: the binding's `subscribers` is a host function that gives the current buffer.
import * as dc_binding from 'vela:node/diagnostics_channel';

import { WeakReference, kEmptyObject } from 'node:internal/util';
import { isPromise } from 'node:internal/util/types';
import { setRequireTracer } from 'node:internal/modules/cjs/loader';

/** A channel's name. */
type ChannelName = string | symbol;

/** A subscriber: called with each message published, and the channel's name. */
type ChannelListener = (message: unknown, name: ChannelName) => void;

/** What `bindStore` binds: an `AsyncLocalStorage`, or anything with its `withScope`. */
interface ChannelStore {
  withScope(data: unknown): Disposable;
}

/** Makes the value a bound store gets from the message published. */
type StoreTransform = (message: unknown) => unknown;

/** The message the trace methods publish: what the caller gives, plus the outcome. */
interface TraceContext {
  __proto__?: null;
  result?: unknown;
  error?: unknown;
  [key: string]: unknown;
}

/** The channels of a `BoundedChannel`, given instead of a name. */
interface BoundedChannelChannels {
  start: Channel;
  end: Channel;
}

/** The channels of a `TracingChannel`, given instead of a name. */
interface TracingChannelChannels extends BoundedChannelChannels {
  asyncStart: Channel;
  asyncEnd: Channel;
  error: Channel;
}

/** What `BoundedChannel`'s `subscribe` and `unsubscribe` take. */
interface BoundedChannelHandlers {
  start?: ChannelListener;
  end?: ChannelListener;
}

/** What `TracingChannel`'s `subscribe` and `unsubscribe` take. */
interface TracingChannelHandlers extends BoundedChannelHandlers {
  asyncStart?: ChannelListener;
  asyncEnd?: ChannelListener;
  error?: ChannelListener;
}

/** A channel's own state, in either of its prototypes (`Channel`, `ActiveChannel`). */
interface ChannelState {
  _subscribers: ChannelListener[] | undefined;
  _stores: Map<ChannelStore, StoreTransform | undefined> | undefined;
  name: ChannelName;
  _index: number | undefined;
}

// Can't delete when weakref count reaches 0 as it could increment again.
// Only GC can be used as a valid time to clean up the channels map.
// Vela: Node's class extends SafeMap and overrides get/set/has with the values rather
// than their WeakReferences; it is private to this module, so here it keeps the map in
// a field instead, which its types can say.
class WeakRefMap<K, V extends object> {
  #map = new SafeMap<K, WeakReference<V>>();
  #finalizers = new SafeFinalizationRegistry<K>((key) => {
    // Check that the key doesn't have any value before deleting, as the WeakRef for the key
    // may have been replaced since finalization callbacks aren't synchronous with GC.
    if (!this.has(key)) this.delete(key);
  });

  set(key: K, value: V): this {
    this.#finalizers.register(value, key);
    this.#map.set(key, new WeakReference(value));
    return this;
  }

  get(key: K): V | undefined {
    return this.#map.get(key)?.get();
  }

  has(key: K): boolean {
    return !!this.get(key);
  }

  delete(key: K): boolean {
    return this.#map.delete(key);
  }

  incRef(key: K): number | undefined {
    return this.#map.get(key)?.incRef();
  }

  decRef(key: K): number | undefined {
    return this.#map.get(key)?.decRef();
  }
}

function markActive(channel: Channel): void {
  // eslint-disable-next-line no-use-before-define
  ObjectSetPrototypeOf(channel, ActiveChannel.prototype);
  channel._subscribers = [];
  channel._stores = new SafeMap();

  // Notify native modules that this channel just got its first subscriber.
  if (channel._index !== undefined)
    dc_binding.notifyChannelActive(channel._index);
}

function maybeMarkInactive(channel: ActiveChannel): void {
  // When there are no more active subscribers or bound, restore to fast prototype.
  if (!channel._subscribers.length && !channel._stores.size) {
    // Notify native modules that this channel just lost its last subscriber.
    if (channel._index !== undefined)
      dc_binding.notifyChannelInactive(channel._index);

    // eslint-disable-next-line no-use-before-define
    ObjectSetPrototypeOf(channel, Channel.prototype);
    const inactive: ChannelState = channel;
    inactive._subscribers = undefined;
    inactive._stores = undefined;
  }
}

function disposeStoreScopes(stack: Disposable[], error?: unknown, hasError = false): void {
  for (let i = stack.length - 1; i >= 0; i--) {
    try {
      stack[i][SymbolDispose]();
    } catch (err) {
      error = hasError ? aggregateTwoErrors(err, error) : err;
      hasError = true;
    }
  }

  if (hasError) throw error;
}

class RunStoresScope {
  #stack: Disposable[] | undefined;

  constructor(activeChannel: Channel, data: unknown) {
    // TODO: use native DisposableStack once supported in core
    const stack: Disposable[] = [];

    // Enter stores using withScope
    if (activeChannel._stores) {
      for (const entry of activeChannel._stores.entries()) {
        const store = entry[0];
        const transform = entry[1];

        let newContext = data;
        if (transform) {
          try {
            newContext = transform(data);
          } catch (err) {
            process.nextTick(() => {
              triggerUncaughtException(err, false);
            });
            continue;
          }
        }

        try {
          ArrayPrototypePush(stack, store.withScope(newContext));
        } catch (err) {
          disposeStoreScopes(stack, err, true);
        }
      }
    }

    // Publish data
    activeChannel.publish(data);

    // Transfer ownership of the stack
    // TODO: Restore stack.move() when DisposableStack is restored in core to avoid broken behavior.
    this.#stack = stack;
  }

  [SymbolDispose](): void {
    if (this.#stack !== undefined) {
      const stack = this.#stack;
      this.#stack = undefined;

      disposeStoreScopes(stack);
    }
  }
}

// TODO(qard): should there be a C++ channel interface?
// The prototype a channel has while it has subscribers or stores (see markActive).
class ActiveChannel {
  declare _subscribers: ChannelListener[];
  declare _stores: Map<ChannelStore, StoreTransform | undefined>;
  declare name: ChannelName;
  declare _index: number | undefined;

  subscribe(subscription: ChannelListener): void {
    validateFunction(subscription, 'subscription');
    this._subscribers = ArrayPrototypeSlice(this._subscribers);
    ArrayPrototypePush(this._subscribers, subscription);
    channels.incRef(this.name);
    if (this._index !== undefined) dc_binding.subscribers()[this._index]++;
  }

  unsubscribe(subscription: ChannelListener): boolean {
    const index = ArrayPrototypeIndexOf(this._subscribers, subscription);
    if (index === -1) return false;

    const before = ArrayPrototypeSlice(this._subscribers, 0, index);
    const after = ArrayPrototypeSlice(this._subscribers, index + 1);
    this._subscribers = before;
    ArrayPrototypePushApply(this._subscribers, after);

    channels.decRef(this.name);
    if (this._index !== undefined) dc_binding.subscribers()[this._index]--;
    maybeMarkInactive(this);

    return true;
  }

  bindStore(store: ChannelStore, transform?: StoreTransform): void {
    const replacing = this._stores.has(store);
    if (!replacing) {
      channels.incRef(this.name);
      if (this._index !== undefined) dc_binding.subscribers()[this._index]++;
    }
    this._stores.set(store, transform);
  }

  unbindStore(store: ChannelStore): boolean {
    if (!this._stores.has(store)) {
      return false;
    }

    this._stores.delete(store);

    channels.decRef(this.name);
    if (this._index !== undefined) dc_binding.subscribers()[this._index]--;
    maybeMarkInactive(this);

    return true;
  }

  get hasSubscribers(): boolean {
    return true;
  }

  publish(data: unknown): void {
    const subscribers = this._subscribers;
    for (let i = 0; i < (subscribers?.length || 0); i++) {
      try {
        const onMessage = subscribers[i];
        onMessage(data, this.name);
      } catch (err) {
        process.nextTick(() => {
          triggerUncaughtException(err, false);
        });
      }
    }
  }

  withStoreScope(data: unknown): Disposable {
    return new RunStoresScope(this, data);
  }

  runStores<This, Args extends unknown[], Result>(
    data: unknown, fn: (this: This, ...args: Args) => Result, thisArg: This, ...args: Args): Result {
    const scope = this.withStoreScope(data);
    try {
      return ReflectApply(fn, thisArg, args);
    } finally {
      scope[SymbolDispose]();
    }
  }
}

class Channel implements ChannelState {
  declare _subscribers: ChannelListener[] | undefined;
  declare _stores: Map<ChannelStore, StoreTransform | undefined> | undefined;
  declare name: ChannelName;
  declare _index: number | undefined;

  constructor(name: ChannelName) {
    this._subscribers = undefined;
    this._stores = undefined;
    this.name = name;
    this._index = undefined;

    channels.set(name, this);
  }

  static [SymbolHasInstance](instance: unknown): boolean {
    const prototype = ObjectGetPrototypeOf(instance);
    return prototype === Channel.prototype ||
           prototype === ActiveChannel.prototype;
  }

  subscribe(subscription: ChannelListener): void {
    validateFunction(subscription, 'subscription');
    markActive(this);
    this.subscribe(subscription);
  }

  // The methods with no parameters take them when the channel is active (ActiveChannel's).
  unsubscribe(subscription: ChannelListener): boolean;
  unsubscribe(): boolean {
    return false;
  }

  bindStore(store: ChannelStore, transform?: StoreTransform): void {
    markActive(this);
    this.bindStore(store, transform);
  }

  unbindStore(store: ChannelStore): boolean;
  unbindStore(): boolean {
    return false;
  }

  get hasSubscribers(): boolean {
    return false;
  }

  publish(data: unknown): void;
  publish(): void {}

  runStores<This, Args extends unknown[], Result>(
    data: unknown, fn: (this: This, ...args: Args) => Result, thisArg: This, ...args: Args): Result {
    return ReflectApply(fn, thisArg, args);
  }

  withStoreScope(data: unknown): Disposable;
  withStoreScope(): Disposable {
    // Return no-op disposable for inactive channels
    return {
      [SymbolDispose]() {},
    };
  }
}

const channels = new WeakRefMap<ChannelName, Channel>();

function channel(name: ChannelName): Channel {
  const channel = channels.get(name);
  if (channel) return channel;

  if (typeof name !== 'string' && typeof name !== 'symbol') {
    throw new ERR_INVALID_ARG_TYPE('channel', ['string', 'symbol'], name);
  }

  return new Channel(name);
}

function subscribe(name: ChannelName, subscription: ChannelListener): void {
  return channel(name).subscribe(subscription);
}

function unsubscribe(name: ChannelName, subscription: ChannelListener): boolean {
  return channel(name).unsubscribe(subscription);
}

function hasSubscribers(name: ChannelName): boolean {
  const channel = channels.get(name);
  if (!channel) return false;

  return channel.hasSubscribers;
}

const boundedEvents: readonly (keyof BoundedChannelChannels)[] = [
  'start',
  'end',
];

function assertChannel(value: unknown, name: string): asserts value is Channel {
  if (!(value instanceof Channel)) {
    throw new ERR_INVALID_ARG_TYPE(name, ['Channel'], value);
  }
}

function emitNonThenableWarning(fn: Function): void {
  process.emitWarning(`tracePromise was called with the function '${fn.name || '<anonymous>'}', ` +
                      'which returned a non-thenable.');
}

function channelFromMap(nameOrChannels: string | Partial<TracingChannelChannels>,
                        name: keyof TracingChannelChannels, className: string): Channel {
  if (typeof nameOrChannels === 'string') {
    return channel(`tracing:${nameOrChannels}:${name}`);
  }

  if (typeof nameOrChannels === 'object' && nameOrChannels !== null) {
    const channel = nameOrChannels[name];
    assertChannel(channel, `nameOrChannels.${name}`);
    return channel;
  }

  throw new ERR_INVALID_ARG_TYPE('nameOrChannels',
                                 ['string', 'object', className],
                                 nameOrChannels);
}

class BoundedChannelScope {
  #context: object | undefined;
  #end: Channel | undefined;
  #scope: RunStoresScope | undefined;

  constructor(boundedChannel: BoundedChannel, context: object) {
    // Only proceed if there are subscribers
    if (!boundedChannel.hasSubscribers) {
      return;
    }

    const { start, end } = boundedChannel;
    this.#context = context;
    this.#end = end;

    // Use RunStoresScope for the start channel
    this.#scope = new RunStoresScope(start, context);
  }

  [SymbolDispose](): void {
    if (!this.#scope) {
      return;
    }

    // Publish end event
    this.#end!.publish(this.#context);

    // Dispose the start scope to restore stores
    this.#scope[SymbolDispose]();
    this.#scope = undefined;
  }
}

class BoundedChannel {
  declare readonly start: Channel;
  declare readonly end: Channel;

  constructor(nameOrChannels: string | Partial<BoundedChannelChannels>) {
    for (let i = 0; i < boundedEvents.length; ++i) {
      const eventName = boundedEvents[i];
      ObjectDefineProperty(this, eventName, {
        __proto__: null,
        value: channelFromMap(nameOrChannels, eventName, 'BoundedChannel'),
      });
    }
  }

  get hasSubscribers(): boolean {
    return this.start?.hasSubscribers ||
      this.end?.hasSubscribers;
  }

  subscribe(handlers: BoundedChannelHandlers): void {
    for (let i = 0; i < boundedEvents.length; ++i) {
      const name = boundedEvents[i];
      if (!handlers[name]) continue;

      this[name]?.subscribe(handlers[name]);
    }
  }

  unsubscribe(handlers: BoundedChannelHandlers): boolean {
    let done = true;

    for (let i = 0; i < boundedEvents.length; ++i) {
      const name = boundedEvents[i];
      if (!handlers[name]) continue;

      if (!this[name]?.unsubscribe(handlers[name])) {
        done = false;
      }
    }

    return done;
  }

  withScope(context: object = kEmptyObject): Disposable {
    return new BoundedChannelScope(this, context);
  }

  run<This, Args extends unknown[], Result>(
    context: object | null | undefined, fn: (this: This, ...args: Args) => Result,
    thisArg: This, ...args: Args): Result {
    context ??= {};
    const scope = this.withScope(context);
    try {
      return ReflectApply(fn, thisArg, args);
    } finally {
      scope[SymbolDispose]();
    }
  }
}

function boundedChannel(nameOrChannels: string | BoundedChannelChannels): BoundedChannel {
  return new BoundedChannel(nameOrChannels);
}

class TracingChannel {
  #callWindow!: BoundedChannel;
  #continuationWindow!: BoundedChannel;
  declare readonly error: Channel;

  constructor(nameOrChannels: string | TracingChannelChannels) {
    // Create a BoundedChannel for start/end (call window)
    if (typeof nameOrChannels === 'string') {
      this.#callWindow = new BoundedChannel(nameOrChannels);
      this.#continuationWindow = new BoundedChannel({
        start: channel(`tracing:${nameOrChannels}:asyncStart`),
        end: channel(`tracing:${nameOrChannels}:asyncEnd`),
      });
    } else if (typeof nameOrChannels === 'object') {
      this.#callWindow = new BoundedChannel({
        start: nameOrChannels.start,
        end: nameOrChannels.end,
      });
      this.#continuationWindow = new BoundedChannel({
        start: nameOrChannels.asyncStart,
        end: nameOrChannels.asyncEnd,
      });
    }

    // Create individual channel for error
    ObjectDefineProperty(this, 'error', {
      __proto__: null,
      value: channelFromMap(nameOrChannels, 'error', 'TracingChannel'),
    });
  }

  get start(): Channel {
    return this.#callWindow.start;
  }

  get end(): Channel {
    return this.#callWindow.end;
  }

  get asyncStart(): Channel {
    return this.#continuationWindow.start;
  }

  get asyncEnd(): Channel {
    return this.#continuationWindow.end;
  }

  get hasSubscribers(): boolean {
    return this.#callWindow.hasSubscribers ||
      this.#continuationWindow.hasSubscribers ||
      this.error?.hasSubscribers;
  }

  subscribe(handlers: TracingChannelHandlers): void {
    // Subscribe to call window (start/end)
    if (handlers.start || handlers.end) {
      this.#callWindow.subscribe({
        start: handlers.start,
        end: handlers.end,
      });
    }

    // Subscribe to continuation window (asyncStart/asyncEnd)
    if (handlers.asyncStart || handlers.asyncEnd) {
      this.#continuationWindow.subscribe({
        start: handlers.asyncStart,
        end: handlers.asyncEnd,
      });
    }

    // Subscribe to error channel
    if (handlers.error) {
      this.error.subscribe(handlers.error);
    }
  }

  unsubscribe(handlers: TracingChannelHandlers): boolean {
    let done = true;

    // Unsubscribe from call window
    if (handlers.start || handlers.end) {
      if (!this.#callWindow.unsubscribe({
        start: handlers.start,
        end: handlers.end,
      })) {
        done = false;
      }
    }

    // Unsubscribe from continuation window
    if (handlers.asyncStart || handlers.asyncEnd) {
      if (!this.#continuationWindow.unsubscribe({
        start: handlers.asyncStart,
        end: handlers.asyncEnd,
      })) {
        done = false;
      }
    }

    // Unsubscribe from error channel
    if (handlers.error) {
      if (!this.error.unsubscribe(handlers.error)) {
        done = false;
      }
    }

    return done;
  }

  traceSync<This, Args extends unknown[], Result>(
    fn: (this: This, ...args: Args) => Result, context: TraceContext | undefined = undefined,
    thisArg?: This, ...args: Args): Result {
    if (!this.hasSubscribers) {
      return ReflectApply(fn, thisArg, args);
    }

    if (context === undefined) {
      context = { __proto__: null };
    }

    const { error } = this;
    const scope = this.#callWindow.withScope(context);

    try {
      const result = ReflectApply(fn, thisArg, args);
      context.result = result;
      return result;
    } catch (err) {
      context.error = err;
      error.publish(context);
      throw err;
    } finally {
      scope[SymbolDispose]();
    }
  }

  tracePromise<This, Args extends unknown[], Result>(
    fn: (this: This, ...args: Args) => Promise<Result>, context: TraceContext | undefined = undefined,
    thisArg?: This, ...args: Args): Promise<Result> {
    if (!this.hasSubscribers) {
      const result = ReflectApply(fn, thisArg, args);
      if (typeof result?.then !== 'function') {
        emitNonThenableWarning(fn);
      }
      return result;
    }

    if (context === undefined) {
      context = { __proto__: null };
    }
    const traceContext: TraceContext = context;

    const { error } = this;
    const continuationWindow = this.#continuationWindow;

    function onReject(err: unknown): void {
      traceContext.error = err;
      error.publish(traceContext);
      // Use continuation window for asyncStart/asyncEnd
      const scope = continuationWindow.withScope(traceContext);
      // TODO: Is there a way to have asyncEnd _after_ the continuation?
      scope[SymbolDispose]();
    }

    function onRejectWithRethrow(err: unknown): never {
      onReject(err);
      throw err;
    }

    function onResolve(result: Result): Result {
      traceContext.result = result;
      // Use continuation window for asyncStart/asyncEnd
      const scope = continuationWindow.withScope(traceContext);
      // TODO: Is there a way to have asyncEnd _after_ the continuation?
      scope[SymbolDispose]();
      return result;
    }

    const scope = this.#callWindow.withScope(context);

    try {
      const result = ReflectApply(fn, thisArg, args);
      // If the return value is not a thenable, return it directly with a warning.
      // Do not publish to asyncStart/asyncEnd.
      if (typeof result?.then !== 'function') {
        emitNonThenableWarning(fn);
        context.result = result;
        return result;
      }
      // isPromise() matches sub-classes, but we need to match only direct
      // instances of the native Promise type to safely use PromisePrototypeThen.
      // (Vela: `promise` is `result` as the checker knows it before `isPromise` narrows it.)
      const promise = result;
      if (isPromise(result) && ObjectGetPrototypeOf(result) === PromisePrototype) {
        return PromisePrototypeThen(promise, onResolve, onRejectWithRethrow);
      }
      // For non-native thenables, subscribe to the result but return the
      // original thenable so the consumer can continue handling it directly.
      // Non-native thenables don't have unhandledRejection tracking, so
      // swallowing the rejection here doesn't change existing behaviour.
      result.then(onResolve, onReject);
      return result;
    } catch (err) {
      context.error = err;
      error.publish(context);
      throw err;
    } finally {
      scope[SymbolDispose]();
    }
  }

  traceCallback<This, Args extends unknown[], Result>(
    fn: (this: This, ...args: Args) => Result, position = -1, context: TraceContext | undefined = undefined,
    thisArg?: This, ...args: Args): Result {
    if (!this.hasSubscribers) {
      return ReflectApply(fn, thisArg, args);
    }

    const traceContext: TraceContext = context === undefined ? ObjectSetPrototypeOf({}, null) : context;

    const { error } = this;
    const continuationWindow = this.#continuationWindow;

    function wrappedCallback(this: unknown, err: unknown, res: unknown): unknown {
      if (err) {
        traceContext.error = err;
        error.publish(traceContext);
      } else {
        traceContext.result = res;
      }

      // Use continuation window for asyncStart/asyncEnd around callback
      const scope = continuationWindow.withScope(traceContext);
      try {
        return ReflectApply(callback, this, arguments);
      } finally {
        scope[SymbolDispose]();
      }
    }

    // The arguments as one list, the callback among them.
    const callArgs: unknown[] = args;
    const callback = ArrayPrototypeAt(callArgs, position);
    validateFunction(callback, 'callback');
    ArrayPrototypeSplice(callArgs, position, 1, wrappedCallback);

    const scope = this.#callWindow.withScope(traceContext);

    try {
      return ReflectApply(fn, thisArg, args);
    } catch (err) {
      traceContext.error = err;
      error.publish(traceContext);
      throw err;
    } finally {
      scope[SymbolDispose]();
    }
  }
}

// Node's `wrapModuleLoad` (lib/internal/modules/cjs/loader.js): `require` is traced once there
// is anything to subscribe with.
let onRequire: TracingChannel | undefined;
setRequireTracer((id, parentFilename, load) => {
  onRequire ??= tracingChannel('module.require');
  return onRequire.hasSubscribers ? onRequire.traceSync(load, { __proto__: null, parentFilename, id }) : load();
});

// Node's `ModuleLoader.import` (lib/internal/modules/esm/loader.js), of `import()`.
let onImport: TracingChannel | undefined;
internalBinding('contextify').setImportTracer((specifier, parent, run) => {
  onImport ??= tracingChannel('module.import');
  if (!onImport.hasSubscribers) return run();
  let parentURL = parent;
  if (parent[0] === '/') {
    const { pathToFileURL } = require('node:internal/url') as typeof import('node:internal/url');
    parentURL = pathToFileURL(parent).href;
  }
  return onImport.tracePromise(run, { __proto__: null, parentURL, url: specifier });
});

function tracingChannel(nameOrChannels: string | TracingChannelChannels): TracingChannel {
  return new TracingChannel(nameOrChannels);
}

// Keep in sync with setupDiagnosticsChannel() in pre_execution.js.
dc_binding.linkNativeChannel((name, index) => {
  const linkedChannel = channel(name);
  linkedChannel._index = index;
  dc_binding.subscribers()[index] =
    (linkedChannel._subscribers?.length || 0) +
    (linkedChannel._stores?.size || 0);
  return linkedChannel;
});

// Vela: Node's ES module facade for a built-in, written out: `module.exports` as the
// default and `"module.exports"` export, and each of its properties by name.
const diagnosticsChannel = {
  channel,
  hasSubscribers,
  subscribe,
  tracingChannel,
  unsubscribe,
  boundedChannel,
  Channel,
  BoundedChannel,
};

export default diagnosticsChannel;
export { diagnosticsChannel as 'module.exports' };
export {
  channel,
  hasSubscribers,
  subscribe,
  tracingChannel,
  unsubscribe,
  boundedChannel,
  Channel,
  BoundedChannel,
};
export type {
  BoundedChannelChannels,
  BoundedChannelHandlers,
  ChannelListener,
  ChannelName,
  ChannelStore,
  StoreTransform,
  TraceContext,
  TracingChannel,
  TracingChannelChannels,
  TracingChannelHandlers,
};
