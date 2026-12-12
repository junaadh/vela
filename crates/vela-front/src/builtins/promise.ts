// `Promise`, `queueMicrotask` and `process.nextTick`, with Node's job queues.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.
//
// The specification's steps as written (ECMA-262 27.2), including the extra ticks a
// thenable takes, so that the order of callbacks is Node's. The queues are arrays here;
// `runJobs`, which the program's entry calls after the main module, drains them as
// Node's `processTicksAndRejections` does.

// Where a promise keeps its state: a slot no program can see or reach.
const promiseSlot: unique symbol = __vela_native("newPrivateSymbol", "Promise");

// A promise's state: `state` 0 pending, 1 fulfilled, 2 rejected.
interface PromiseRecord {
  state: number;
  result: unknown;
  // While pending: what `then` added, in order.
  reactions: PromiseReaction[] | undefined;
  // Whether anything ever handled it (PromiseIsHandled).
  handled: boolean;
}

// What settles the promise `then` made: `resolve` and `reject` functions, or for a
// `Promise` this file made itself, nothing (`resolve` undefined): its record directly.
interface PromiseCapability {
  promise: unknown;
  resolve: unknown;
  reject: unknown;
}

// A reaction settles `promise` directly when this file made it (`capability`
// undefined), else through `capability`'s functions.
interface PromiseReaction {
  promise: unknown;
  capability: PromiseCapability | undefined;
  onFulfilled: unknown;
  onRejected: unknown;
}

// The queues. Microtasks: four entries each, `run(a, b, c)`. Ticks: a callback and its
// arguments. `head`s count what ran.
const jobQueues = {
  microtasks: [] as unknown[],
  microtaskHead: 0,
  ticks: [] as unknown[],
  tickHead: 0,
  // Promises rejected while nothing handled them, checked once the queues are empty.
  rejected: [] as object[],
};

const enqueueJob = (run: unknown, a: unknown, b: unknown, c: unknown): void => {
  jobQueues.microtasks.push(run, a, b, c);
};

// V8's microtask checkpoint: every job, including those the jobs queue.
function runMicrotasks(): void {
  const queue = jobQueues.microtasks;
  while (jobQueues.microtaskHead < queue.length) {
    const at = jobQueues.microtaskHead;
    const run = queue[at] as (a: unknown, b: unknown, c: unknown) => void;
    const a = queue[at + 1];
    const b = queue[at + 2];
    const c = queue[at + 3];
    queue[at] = queue[at + 1] = queue[at + 2] = queue[at + 3] = undefined;
    jobQueues.microtaskHead = at + 4;
    run(a, b, c);
  }
  queue.length = 0;
  jobQueues.microtaskHead = 0;
}

// The `process.nextTick` queue, then the microtasks, until both stay empty; then the
// rejections nothing handled, which end the program as Node's default (`throw`) does.
// After an ES module its microtasks run first: Node evaluates one inside a microtask.
const runJobs = (esModule: boolean): void => {
  if (esModule) {
    runMicrotasks();
  }
  do {
    const ticks = jobQueues.ticks;
    while (jobQueues.tickHead < ticks.length) {
      const at = jobQueues.tickHead;
      const callback = ticks[at] as Callable;
      const args = ticks[at + 1] as unknown[];
      ticks[at] = ticks[at + 1] = undefined;
      jobQueues.tickHead = at + 2;
      if (args.length === 0) {
        callback();
      } else {
        callback(...args);
      }
    }
    ticks.length = 0;
    jobQueues.tickHead = 0;
    runMicrotasks();
  } while (jobQueues.ticks.length > 0 || unhandledRejections());
};

// Node's `processPromiseRejections` in `throw` mode: the first rejection still not
// handled is thrown as an uncaught exception; an error (anything with an own `stack`)
// as it is, anything else wrapped as Node wraps it.
function unhandledRejections(): boolean {
  const rejected = jobQueues.rejected;
  for (let i = 0; i < rejected.length; i++) {
    const record = promiseRecord(rejected[i]) as PromiseRecord;
    if (!record.handled) {
      rejected.length = 0;
      const reason = record.result;
      if (reason !== null && typeof reason === "object" && Object.prototype.hasOwnProperty.call(reason, "stack")) {
        throw reason;
      }
      const error = new Error(
        "This error originated either by throwing inside of an async function without a catch block, " +
          "or by rejecting a promise which was not handled with .catch(). The promise rejected with the reason \"" +
          inspectReason(reason) +
          "\".",
      ) as Error & { code: string };
      __vela_native("defineProperty", error, "name", "UnhandledPromiseRejection", 5);
      error.stack = describe(error) + __vela_stack();
      error.code = "ERR_UNHANDLED_REJECTION";
      throw error;
    }
  }
  rejected.length = 0;
  return false;
}

// How Node's `util.inspect` shows a rejection reason, for the primitives; other values
// as their class.
function inspectReason(value: unknown): string {
  if (typeof value === "string") {
    return "'" + value + "'";
  }
  if (typeof value === "function") {
    const name = (value as { name?: unknown }).name;
    return typeof name === "string" && name !== "" ? "[Function: " + name + "]" : "[Function (anonymous)]";
  }
  if (value !== null && typeof value === "object") {
    return describeReceiver(value);
  }
  return stringOf(value);
}

// How Node shows a wrong argument: "type number (1)", "an instance of Object".
function receivedValue(value: unknown): string {
  if (value === null) {
    return "null";
  }
  if (value === undefined) {
    return "undefined";
  }
  if (typeof value === "function") {
    return "function " + (value as { name?: unknown }).name;
  }
  if (typeof value === "object") {
    const ctor = (value as Properties).constructor as { name?: unknown } | undefined;
    return ctor !== undefined && ctor !== null && typeof ctor.name === "string"
      ? "an instance of " + ctor.name
      : "[Object: null prototype]";
  }
  if (typeof value === "string") {
    const text = value.length > 28 ? value.slice(0, 25) + "..." : value;
    return "type string ('" + text + "')";
  }
  if (typeof value === "number" && value === 0 && 1 / value < 0) {
    return "type number (-0)";
  }
  return "type " + typeof value + " (" + stringOf(value) + ")";
}

// Node's argument check for a callback: ERR_INVALID_ARG_TYPE.
function validateCallback(value: unknown): asserts value is Callable {
  if (typeof value !== "function") {
    const error = new TypeError(
      'The "callback" argument must be of type function. Received ' + receivedValue(value),
    ) as TypeError & { code: string };
    error.code = "ERR_INVALID_ARG_TYPE";
    throw error;
  }
}

const runMicrotask = (callback: unknown): void => {
  (callback as Callable)();
};

const queueMicrotask = function queueMicrotask(callback: unknown): void {
  validateCallback(callback);
  enqueueJob(runMicrotask, callback, undefined, undefined);
};

// Node's `process`, so far only what the job queues need.
const process = {
  nextTick(callback: unknown, ...args: unknown[]): void {
    validateCallback(callback);
    jobQueues.ticks.push(callback, args);
  },
  // Node's environment variables: none yet.
  env: {} as Record<string, string | undefined>,
};
__vela_native("defineProperty", process, Symbol.toStringTag, "process", 4);

// The record of `value` if it is a promise (IsPromise).
function promiseRecord(value: unknown): PromiseRecord | undefined {
  if (value === null || (typeof value !== "object" && typeof value !== "function")) {
    return undefined;
  }
  return (value as Properties)[promiseSlot] as PromiseRecord | undefined;
}

function isObject(value: unknown): value is object {
  return value !== null && (typeof value === "object" || typeof value === "function");
}

// A new pending promise's state, on `promise`.
function initPromise(promise: object): PromiseRecord {
  const record: PromiseRecord = { state: 0, result: undefined, reactions: undefined, handled: false };
  __vela_native("defineProperty", promise, promiseSlot, record, 1);
  return record;
}

// A pending `Promise`, made as `new Promise` would make it, without an executor.
function newPromise(): object {
  const promise = __vela_native("createObject", Promise.prototype);
  const record: PromiseRecord = { state: 0, result: undefined, reactions: undefined, handled: false };
  __vela_native("defineProperty", promise, promiseSlot, record, 1);
  return promise;
}

function fulfillPromise(promise: unknown, value: unknown): void {
  const record = promiseRecord(promise) as PromiseRecord;
  const reactions = record.reactions;
  record.state = 1;
  record.result = value;
  record.reactions = undefined;
  if (reactions !== undefined) {
    for (let i = 0; i < reactions.length; i++) {
      enqueueJob(fulfillReactionJob, reactions[i], value, undefined);
    }
  }
}

function rejectPromise(promise: unknown, reason: unknown): void {
  const record = promiseRecord(promise) as PromiseRecord;
  const reactions = record.reactions;
  record.state = 2;
  record.result = reason;
  record.reactions = undefined;
  if (!record.handled) {
    jobQueues.rejected.push(promise as object);
  }
  if (reactions !== undefined) {
    for (let i = 0; i < reactions.length; i++) {
      enqueueJob(rejectReactionJob, reactions[i], reason, undefined);
    }
  }
}

// The resolve function's steps once it may act: a thenable is followed in a job of its own.
function resolvePromise(promise: unknown, resolution: unknown): void {
  if (resolution === promise) {
    rejectPromise(promise, new TypeError("Chaining cycle detected for promise " + describeReceiver(promise)));
    return;
  }
  if (!isObject(resolution)) {
    fulfillPromise(promise, resolution);
    return;
  }
  let then: unknown;
  try {
    then = (resolution as Properties).then;
  } catch (error) {
    rejectPromise(promise, error);
    return;
  }
  if (typeof then !== "function") {
    fulfillPromise(promise, resolution);
    return;
  }
  enqueueJob(resolveThenableJob, promise, resolution, then);
}

// CreateResolvingFunctions: a resolve and a reject that act once between them.
function resolvingFunctions(promise: unknown): [Callable, Callable] {
  const state = { done: false };
  return [
    (resolution: unknown): void => {
      if (state.done) {
        return;
      }
      state.done = true;
      resolvePromise(promise, resolution);
    },
    (reason: unknown): void => {
      if (state.done) {
        return;
      }
      state.done = true;
      rejectPromise(promise, reason);
    },
  ];
}

// NewPromiseResolveThenableJob.
const resolveThenableJob = (promise: unknown, thenable: unknown, then: unknown): void => {
  const [resolve, reject] = resolvingFunctions(promise);
  try {
    __vela_call(then, thenable, resolve, reject);
  } catch (error) {
    reject(error);
  }
};

// NewPromiseReactionJob, for each outcome.
const fulfillReactionJob = (reaction: PromiseReaction, value: unknown): void => {
  reactionJob(reaction, reaction.onFulfilled, value, false);
};
const rejectReactionJob = (reaction: PromiseReaction, reason: unknown): void => {
  reactionJob(reaction, reaction.onRejected, reason, true);
};

function reactionJob(reaction: PromiseReaction, handler: unknown, argument: unknown, rejected: boolean): void {
  let result = argument;
  let threw = rejected;
  if (handler !== undefined) {
    try {
      result = (handler as Callable)(argument);
      threw = false;
    } catch (error) {
      result = error;
      threw = true;
    }
  }
  const capability = reaction.capability;
  if (capability !== undefined) {
    if (threw) {
      rejectCapability(capability, result);
    } else {
      resolveCapability(capability, result);
    }
  } else if (threw) {
    rejectPromise(reaction.promise, result);
  } else {
    resolvePromise(reaction.promise, result);
  }
}

function resolveCapability(capability: PromiseCapability, value: unknown): void {
  if (capability.resolve === undefined) {
    resolvePromise(capability.promise, value);
  } else {
    (capability.resolve as Callable)(value);
  }
}

function rejectCapability(capability: PromiseCapability, reason: unknown): void {
  if (capability.reject === undefined) {
    rejectPromise(capability.promise, reason);
  } else {
    (capability.reject as Callable)(reason);
  }
}

// NewPromiseCapability(C). For `Promise` itself no executor runs (nothing could tell),
// unless the caller needs real functions (`withResolvers`, the combinators).
function newPromiseCapability(C: unknown, functions: boolean): PromiseCapability {
  if (C === Promise) {
    const promise = newPromise();
    if (!functions) {
      return { promise, resolve: undefined, reject: undefined };
    }
    const [resolve, reject] = resolvingFunctions(promise);
    return { promise, resolve, reject };
  }
  if (!isConstructor(C)) {
    throw new TypeError(describeReceiver(C) + " is not a constructor");
  }
  const capability: PromiseCapability = { promise: undefined, resolve: undefined, reject: undefined };
  const promise = new (C as new (executor: unknown) => unknown)((resolve: unknown, reject: unknown): void => {
    if (capability.resolve !== undefined || capability.reject !== undefined) {
      throw new TypeError("Promise executor has already been invoked with non-undefined arguments");
    }
    capability.resolve = resolve;
    capability.reject = reject;
  });
  if (typeof capability.resolve !== "function" || typeof capability.reject !== "function") {
    throw new TypeError("Promise resolve or reject function is not callable");
  }
  capability.promise = promise;
  return capability;
}

function isConstructor(value: unknown): boolean {
  return typeof value === "function" && __vela_native("isConstructor", value);
}

// SpeciesConstructor(promise, Promise).
function promiseSpecies(promise: object): unknown {
  const C = (promise as Properties).constructor;
  if (C === Promise && __vela_native("getterOf", Promise, Symbol.species) === promiseSpeciesGetter) {
    return Promise;
  }
  if (C === undefined) {
    return Promise;
  }
  if (!isObject(C)) {
    throw new TypeError("The .constructor property is not an object");
  }
  const S = (C as Properties)[Symbol.species];
  if (S === undefined || S === null) {
    return Promise;
  }
  if (isConstructor(S)) {
    return S;
  }
  throw new TypeError("object.constructor[Symbol.species] is not a constructor");
}

// PerformPromiseThen.
function performThen(
  record: PromiseRecord,
  onFulfilled: unknown,
  onRejected: unknown,
  derived: unknown,
  capability: PromiseCapability | undefined,
): void {
  const reaction: PromiseReaction = {
    promise: derived,
    capability,
    onFulfilled: typeof onFulfilled === "function" ? onFulfilled : undefined,
    onRejected: typeof onRejected === "function" ? onRejected : undefined,
  };
  if (record.state === 0) {
    if (record.reactions === undefined) {
      record.reactions = [reaction];
    } else {
      record.reactions.push(reaction);
    }
  } else if (record.state === 1) {
    enqueueJob(fulfillReactionJob, reaction, record.result, undefined);
  } else {
    enqueueJob(rejectReactionJob, reaction, record.result, undefined);
  }
  record.handled = true;
}

// Invoke(value, "then", ...).
function invokeThen(value: unknown, onFulfilled: unknown, onRejected: unknown): unknown {
  const then = (value as Properties).then;
  callback(then);
  return __vela_call(then, value, onFulfilled, onRejected);
}

// PromiseResolve(C, value).
function promiseResolve(C: unknown, value: unknown): unknown {
  if (promiseRecord(value) !== undefined && (value as Properties).constructor === C) {
    return value;
  }
  const capability = newPromiseCapability(C, false);
  resolveCapability(capability, value);
  return capability.promise;
}

// `finally`'s two handlers, which wait for `onFinally`'s result and then pass the
// outcome on.
function thenFinally(C: unknown, onFinally: Callable): (value: unknown) => unknown {
  return (value: unknown): unknown => {
    const promise = promiseResolve(C, onFinally());
    return invokeThen(promise, (): unknown => value, undefined);
  };
}
function catchFinally(C: unknown, onFinally: Callable): (reason: unknown) => unknown {
  return (reason: unknown): unknown => {
    const promise = promiseResolve(C, onFinally());
    return invokeThen(
      promise,
      (): unknown => {
        throw reason;
      },
      undefined,
    );
  };
}

// What the combinators share: C's `resolve`, the iterator, and a rejection of the result
// for what goes wrong before or while iterating, closing the iterator when the step
// that failed was not its own.
interface Combination {
  C: unknown;
  capability: PromiseCapability;
  resolve: unknown;
  iterator: Iterator<unknown> | undefined;
}

function startCombination(C: unknown, iterable: unknown, name: string): Combination {
  if (!isObject(C)) {
    throw new TypeError("Promise." + name + " called on non-object");
  }
  const capability = newPromiseCapability(C, true);
  const combination: Combination = { C, capability, resolve: undefined, iterator: undefined };
  try {
    const resolve = (C as Properties).resolve;
    callback(resolve);
    combination.resolve = resolve;
    combination.iterator = yieldIterator(iterable) as Iterator<unknown>;
  } catch (error) {
    rejectCapability(capability, error);
    combination.iterator = undefined;
  }
  return combination;
}

// Each element of a combination: `step(value, index)` subscribes it; the loop ends when
// the iterator is done, then `finish` runs. A failure rejects the result.
function eachElement(
  combination: Combination,
  step: (next: unknown, index: number) => void,
  finish: () => void,
): void {
  const iterator = combination.iterator as Iterator<unknown>;
  for (let index = 0; ; index++) {
    let value: unknown;
    try {
      const result = iterator.next();
      if (!isObject(result)) {
        throw new TypeError("Iterator result " + stringOf(result) + " is not an object");
      }
      if (result.done) {
        finish();
        return;
      }
      value = result.value;
    } catch (error) {
      rejectCapability(combination.capability, error);
      return;
    }
    try {
      step(__vela_call(combination.resolve, combination.C, value), index);
    } catch (error) {
      try {
        closeIterator(iterator);
      } catch (ignored) {
        // IteratorClose after a throw keeps the first error.
      }
      rejectCapability(combination.capability, error);
      return;
    }
  }
}

// A function that acts once (with its sibling, if `shared` is theirs).
function once(shared: { done: boolean }, act: (value: unknown) => void): (value: unknown) => void {
  return (value: unknown): void => {
    if (shared.done) {
      return;
    }
    shared.done = true;
    act(value);
  };
}

// `get [Symbol.species]`, which `then` need not call while it is still this one.
const promiseSpeciesGetter = function (this: unknown): unknown {
  return this;
};
__vela_native("defineProperty", promiseSpeciesGetter, "name", "get [Symbol.species]", 4);

class Promise<T> {
  declare [promiseSlot]: PromiseRecord;
  constructor(executor: unknown) {
    // Called without `new` (see `classCall` below), `this` is undefined.
    if (this === undefined) {
      throw new TypeError("Promise constructor cannot be invoked without 'new'");
    }
    if (typeof executor !== "function") {
      throw new TypeError("Promise resolver " + describeReceiver(executor) + " is not a function");
    }
    initPromise(this);
    const [resolve, reject] = resolvingFunctions(this);
    try {
      (executor as Callable)(resolve, reject);
    } catch (error) {
      reject(error);
    }
  }
  then(onFulfilled?: unknown, onRejected?: unknown): unknown {
    const record = promiseRecord(this);
    if (record === undefined) {
      throw new TypeError("Method Promise.prototype.then called on incompatible receiver " + describeReceiver(this));
    }
    const C = promiseSpecies(this);
    if (C === Promise) {
      const derived = newPromise();
      performThen(record, onFulfilled, onRejected, derived, undefined);
      return derived;
    }
    const capability = newPromiseCapability(C, false);
    performThen(record, onFulfilled, onRejected, undefined, capability);
    return capability.promise;
  }
  catch(onRejected?: unknown): unknown {
    return invokeThen(this, undefined, onRejected);
  }
  finally(onFinally?: unknown): unknown {
    if (!isObject(this)) {
      throw new TypeError("Promise.prototype.finally called on non-object");
    }
    const C = promiseSpecies(this);
    if (typeof onFinally !== "function") {
      return invokeThen(this, onFinally, onFinally);
    }
    return invokeThen(this, thenFinally(C, onFinally as Callable), catchFinally(C, onFinally as Callable));
  }
  static resolve(value?: unknown): unknown {
    if (!isObject(this)) {
      throw new TypeError("PromiseResolve called on non-object");
    }
    return promiseResolve(this, value);
  }
  static reject(reason?: unknown): unknown {
    if (!isObject(this)) {
      throw new TypeError("PromiseReject called on non-object");
    }
    const capability = newPromiseCapability(this, false);
    rejectCapability(capability, reason);
    return capability.promise;
  }
  static withResolvers(): { promise: unknown; resolve: unknown; reject: unknown } {
    const capability = newPromiseCapability(this, true);
    return { promise: capability.promise, resolve: capability.resolve, reject: capability.reject };
  }
  static try(fn: unknown, ...args: unknown[]): unknown {
    if (!isObject(this)) {
      throw new TypeError("Promise.try called on non-object");
    }
    const capability = newPromiseCapability(this, false);
    try {
      resolveCapability(capability, (fn as Callable)(...args));
    } catch (error) {
      rejectCapability(capability, error);
    }
    return capability.promise;
  }
  static all(iterable: unknown): unknown {
    const combination = startCombination(this, iterable, "all");
    if (combination.iterator === undefined) {
      return combination.capability.promise;
    }
    const capability = combination.capability;
    const values: unknown[] = [];
    const count = { remaining: 1 };
    eachElement(
      combination,
      (next: unknown, index: number): void => {
        values.push(undefined);
        count.remaining++;
        const settle = once({ done: false }, (value: unknown): void => {
          values[index] = value;
          if (--count.remaining === 0) {
            resolveCapability(capability, values);
          }
        });
        invokeThen(next, settle, capability.reject);
      },
      (): void => {
        if (--count.remaining === 0) {
          resolveCapability(capability, values);
        }
      },
    );
    return capability.promise;
  }
  static allSettled(iterable: unknown): unknown {
    const combination = startCombination(this, iterable, "allSettled");
    if (combination.iterator === undefined) {
      return combination.capability.promise;
    }
    const capability = combination.capability;
    const values: unknown[] = [];
    const count = { remaining: 1 };
    eachElement(
      combination,
      (next: unknown, index: number): void => {
        values.push(undefined);
        count.remaining++;
        const shared = { done: false };
        const settled = (entry: object): void => {
          values[index] = entry;
          if (--count.remaining === 0) {
            resolveCapability(capability, values);
          }
        };
        invokeThen(
          next,
          once(shared, (value: unknown): void => settled({ status: "fulfilled", value })),
          once(shared, (reason: unknown): void => settled({ status: "rejected", reason })),
        );
      },
      (): void => {
        if (--count.remaining === 0) {
          resolveCapability(capability, values);
        }
      },
    );
    return capability.promise;
  }
  static any(iterable: unknown): unknown {
    const combination = startCombination(this, iterable, "any");
    if (combination.iterator === undefined) {
      return combination.capability.promise;
    }
    const capability = combination.capability;
    const errors: unknown[] = [];
    const count = { remaining: 1 };
    const fail = (): void => {
      rejectCapability(capability, new AggregateError(errors, "All promises were rejected"));
    };
    eachElement(
      combination,
      (next: unknown, index: number): void => {
        errors.push(undefined);
        count.remaining++;
        const settle = once({ done: false }, (reason: unknown): void => {
          errors[index] = reason;
          if (--count.remaining === 0) {
            fail();
          }
        });
        invokeThen(next, capability.resolve, settle);
      },
      (): void => {
        if (--count.remaining === 0) {
          fail();
        }
      },
    );
    return capability.promise;
  }
  static race(iterable: unknown): unknown {
    const combination = startCombination(this, iterable, "race");
    if (combination.iterator === undefined) {
      return combination.capability.promise;
    }
    const capability = combination.capability;
    eachElement(
      combination,
      (next: unknown): void => {
        invokeThen(next, capability.resolve, capability.reject);
      },
      (): void => {},
    );
    return capability.promise;
  }
}
__vela_native("defineAccessor", Promise, Symbol.species, promiseSpeciesGetter, undefined, 1, 4);
__vela_native("defineProperty", Promise.prototype, Symbol.toStringTag, "Promise", 4);
__vela_native("classCall", Promise, 1);
