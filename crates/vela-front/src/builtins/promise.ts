// `Promise`, `queueMicrotask` and `process.nextTick`, with Node's job queues.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.
//
// The specification's steps as written (ECMA-262 27.2), including the extra ticks a
// thenable takes, so that the order of callbacks is Node's. Promises' states and the
// microtask queue live in the VM (vela-vm src/heap/promise.rs), whose natives do every
// step that runs no JavaScript; this file keeps the API and the steps that do (handlers,
// getters, subclasses' capabilities). `runJobs`, which the program's entry calls after
// the main module, drains the queues as Node does (`processTicksAndRejections`).

// What settles the promise `then` made: `resolve` and `reject` functions, or for a
// `Promise` this file made itself, nothing (`resolve` undefined): its state directly.
interface PromiseCapability {
  promise: unknown;
  resolve: unknown;
  reject: unknown;
}

// The `process.nextTick` queue: a callback and its arguments. `tickHead` counts what ran.
const jobQueues = {
  ticks: [] as unknown[],
  tickHead: 0,
};

// What `nextJob` hands over: a job's function and values.
const jobSlots: unknown[] = [undefined, undefined, undefined, undefined];

// V8's microtask checkpoint: every job, including those the jobs queue. `nextJob` runs
// what needs no JavaScript and stops at what does, which runs here; a handler's outcome
// goes back with the next `nextJob`, which settles what the handler's reaction settles.
function runMicrotasks(): void {
  const slots = jobSlots;
  let threw = false;
  let result: unknown = undefined;
  for (;;) {
    const kind = __vela_native("nextJob", slots, threw, result);
    threw = false;
    result = undefined;
    // The previous reaction settled its promise inside `nextJob`. Report that
    // before the next callback, which may observe the settled hook.
    if (promiseAsyncHooks.resolve !== undefined) flushPromiseResolves();
    if (kind === 1) {
      const handler = slots[0] as Callable;
      try {
        result = handler(slots[1]);
      } catch (error) {
        result = error;
        threw = true;
      }
      if (promiseAsyncHooks.resolve !== undefined) flushPromiseResolves();
    } else if (kind === 0) {
      slots[0] = slots[1] = slots[2] = undefined;
      return;
    } else if (kind === 8) {
      const onFinally = slots[0] as Callable;
      try {
        result = onFinally();
      } catch (error) {
        result = error;
        threw = true;
      }
      if (promiseAsyncHooks.resolve !== undefined) flushPromiseResolves();
    } else if (kind === 2) {
      const task = slots[0] as Callable;
      task();
    } else if (kind === 3) {
      if (promiseHooksOn()) {
        resolveThenableJobHooked(slots[0] as object, slots[1], slots[2]);
      } else {
        resolveThenableJob(slots[0], slots[1], slots[2]);
      }
    } else if (kind === 6 || kind === 7) {
      // An `await` made under promise hooks has a promise of its own for its reaction.
      const reaction = slots[3] as object | undefined;
      if (reaction === undefined) {
        __vela_resume(slots[0], slots[1], slots[2] as number);
      } else {
        slots[3] = undefined;
        resumeInReaction(reaction, slots[0], slots[1], slots[2] as number);
      }
    } else if (kind === 4) {
      resolvePromise(slots[0], slots[1]);
    } else if (kind === 9) {
      try {
        result = finallyRest(Promise, slots[0], slots[1], slots[2] as boolean);
      } catch (error) {
        result = error;
        threw = true;
      }
      if (promiseAsyncHooks.resolve !== undefined) flushPromiseResolves();
    } else {
      const task = slots[0] as Callable;
      task(slots[1]);
    }
  }
}

// The `process.nextTick` queue, then the microtasks, until both stay empty; then the
// rejections nothing handled, which end the program as Node's default (`throw`) does.
// It is a frame of the callbacks it runs: `at process.processTicksAndRejections`.
function processTicksAndRejections(this: object): void {
  do {
    const ticks = jobQueues.ticks;
    while (jobQueues.tickHead < ticks.length) {
      const at = jobQueues.tickHead;
      const callback = ticks[at] as Callable;
      const args = ticks[at + 1] as unknown[];
      const ctx = ticks[at + 2];
      const asyncId = ticks[at + 3] as number;
      const triggerAsyncId = ticks[at + 4] as number;
      ticks[at] = ticks[at + 1] = ticks[at + 2] = ticks[at + 3] = ticks[at + 4] = undefined;
      jobQueues.tickHead = at + 5;
      if (asyncId === 0 && timerAsyncHooks.run === undefined) {
        if (args.length === 0) {
          callback();
        } else if (args.length === 1) {
          callback(args[0]);
        } else {
          callback(...args);
        }
        continue;
      }
      const run = (): void => {
        if (args.length === 0) {
          callback();
        } else {
          callback(...args);
        }
      };
      try {
        if (timerAsyncHooks.run !== undefined) {
          timerAsyncHooks.run(ctx, asyncId, triggerAsyncId, run);
        } else {
          run();
        }
      } finally {
        if (asyncId !== 0 && timerResourceInit.destroy !== undefined) {
          timerResourceInit.destroy(asyncId);
        }
      }
    }
    ticks.length = 0;
    jobQueues.tickHead = 0;
    runMicrotasks();
  } while (jobQueues.ticks.length > 0 || unhandledRejections());
}

// Its receiver: V8 names the class of Node's `process` in the frame.
const tickReceiver: object = new (class process {})();

// What Node does when a callback of the event loop, or the main module, has returned:
// the microtasks run first, on their own, unless a tick is waiting. After an ES module
// they always do: Node evaluates one inside a microtask.
const runJobs = (esModule: boolean): void => {
  mainModule.ran = true;
  if (esModule || jobQueues.ticks.length === 0) {
    runMicrotasks();
  }
  if (jobQueues.ticks.length > 0 || unhandledRejections()) {
    __vela_call(processTicksAndRejections, tickReceiver);
  }
  flushPromiseResolves();
};

// How a rejection nothing handled is reported first: Node's bootstrap sets it
// (`internalBinding('vela_loop').setRejectionHook`) to emit `process`'s
// 'unhandledRejection', true when a listener took it. `handled` runs after the
// checkpoint so a listener that adds a catch can emit `rejectionHandled`.
const rejectionHook: {
  emit: ((reason: unknown, promise: unknown) => boolean) | undefined;
  handled: (() => void) | undefined;
} = { emit: undefined, handled: undefined };

// Node's promise hooks, set from `async_hooks` through `vela_loop.setPromiseHooks`.
const promiseAsyncHooks: {
  init: ((promise: object, parent?: object) => void) | undefined;
  resolve: ((promise: object) => void) | undefined;
  before: ((promise: object) => void) | undefined;
  after: ((promise: object) => void) | undefined;
} = { init: undefined, resolve: undefined, before: undefined, after: undefined };

function promiseHooksOn(): boolean {
  return promiseAsyncHooks.init !== undefined
    || promiseAsyncHooks.resolve !== undefined
    || promiseAsyncHooks.before !== undefined
    || promiseAsyncHooks.after !== undefined;
}

const asyncEnterStack: object[] = [];

function notePromiseInit(promise: object, parent?: object): void {
  const hook = promiseAsyncHooks.init;
  if (hook !== undefined) {
    hook(promise, parent);
    // `resolve` is told of those `init` saw, also when the VM settles them.
    __vela_native("promiseTrack", promise);
  }
}

function notePromiseResolve(promise: unknown): void {
  const hook = promiseAsyncHooks.resolve;
  if (hook === undefined || !__vela_native("promiseTell", promise)) return;
  hook(promise as object);
}

// Tells the `resolve` hook of the promises that settled since, in the order they did.
function flushPromiseResolves(): void {
  if (promiseAsyncHooks.resolve === undefined) return;
  for (;;) {
    const promise = __vela_native("takeSettled");
    if (promise === undefined) return;
    if (__vela_native("promiseTracked", promise)) notePromiseResolve(promise);
  }
}

// `before` and `after` around a job, as V8 has them around a reaction's job and a
// thenable's, with the job's promise. Those entered and not left are on `asyncEnterStack`,
// for a script stopped where no `finally` runs.
function enterAsyncPromise(promise: object): void {
  const before = promiseAsyncHooks.before;
  if (before !== undefined) before(promise);
  asyncEnterStack.push(promise);
}

function leaveAsyncPromise(promise: object): void {
  if (asyncEnterStack.length === 0 || asyncEnterStack[asyncEnterStack.length - 1] !== promise) return;
  asyncEnterStack.pop();
  const after = promiseAsyncHooks.after;
  if (after !== undefined) after(promise);
}

// PerformPromiseThen on `source` for `derived`. Under `before` or `after` the handlers
// settle what the reaction settles themselves, inside the two, so that `resolve` hears of
// it there.
function thenInto(source: unknown, onFulfilled: unknown, onRejected: unknown, capability: PromiseCapability): void {
  const derived = capability.resolve === undefined ? capability.promise : undefined;
  const promise = capability.promise;
  if ((promiseAsyncHooks.before === undefined && promiseAsyncHooks.after === undefined) || !isObject(promise)) {
    __vela_native("performThen", source, onFulfilled, onRejected, derived, capability.resolve, capability.reject);
    return;
  }
  // `true` for `resolve`: the VM keeps `derived` for stack traces and settles nothing.
  __vela_native(
    "performThen",
    source,
    settlingHandler(promise, onFulfilled, false, capability),
    settlingHandler(promise, onRejected, true, capability),
    derived,
    true,
    undefined,
  );
}

function settlingHandler(promise: object, handler: unknown, rejected: boolean, capability: PromiseCapability): unknown {
  return function promiseHookHandler(value: unknown): void {
    enterAsyncPromise(promise);
    try {
      let result = value;
      let failed = rejected;
      if (typeof handler === "function") {
        try {
          result = (handler as Callable)(value);
          failed = false;
        } catch (error) {
          result = error;
          failed = true;
        }
      }
      // A subclass's own function may throw: uncaught, as from the job.
      try {
        if (failed) rejectCapability(capability, result);
        else resolveCapability(capability, result);
      } catch (error) {
        __vela_native("enqueueCallback", (): never => {
          throw error;
        });
      }
    } finally {
      leaveAsyncPromise(promise);
    }
  };
}

// The reaction of an `await` made under promise hooks: it resumes the function, inside
// the `before` and `after` of its own promise.
function resumeInReaction(reaction: object, owner: unknown, value: unknown, mode: number): void {
  enterAsyncPromise(reaction);
  try {
    __vela_resume(owner, value, mode);
    resolvePromise(reaction, undefined);
  } finally {
    leaveAsyncPromise(reaction);
  }
}

function resolveThenableJobHooked(promise: object, thenable: unknown, then: unknown): void {
  enterAsyncPromise(promise);
  try {
    resolveThenableJob(promise, thenable, then);
  } finally {
    leaveAsyncPromise(promise);
  }
}

function resolutionSettlesNow(resolution: unknown): boolean {
  if (!isObject(resolution)) return true;
  try {
    return typeof (resolution as Properties).then !== "function";
  } catch {
    return true;
  }
}

// Node's `processPromiseRejections` in `throw` mode: each rejection still not handled
// goes to 'unhandledRejection'; the first no listener took is thrown as an uncaught
// exception, an error (anything with an own `stack`) as it is, anything else wrapped
// as Node wraps it.
function unhandledRejections(): boolean {
  let reason: unknown;
  for (;;) {
    if (!__vela_native("nextUnhandled", jobSlots)) {
      const handled = rejectionHook.handled;
      if (handled !== undefined) handled();
      return false;
    }
    reason = jobSlots[0];
    const promise = jobSlots[1];
    jobSlots[0] = jobSlots[1] = undefined;
    const emit = rejectionHook.emit;
    if (emit === undefined || !emit(reason, promise)) {
      break;
    }
    // A listener may have queued work: the job queues run before the next one.
    return true;
  }
  if (reason !== null && typeof reason === "object" && ownFlags(reason, "stack") >= 0) {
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
  return shownText(value);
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
  return "type " + typeof value + " (" + shownText(value) + ")";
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

const queueMicrotask = function queueMicrotask(callback: unknown): void {
  validateCallback(callback);
  __vela_native("enqueueCallback", callback);
};

// Node's `process`, so far only what the job queues need.
const process = {
  nextTick(callback: unknown, ...args: unknown[]): void {
    validateCallback(callback);
    const capture = timerAsyncHooks.capture;
    const captured = capture !== undefined ? capture() : undefined;
    const tick = {};
    const asyncId = timerResourceInit.hook !== undefined ? timerResourceInit.hook(tick, "TickObject") : 0;
    jobQueues.ticks.push(callback, args, captured, asyncId, capturedTrigger(captured));
  },
  // Node's environment variables: none yet.
  env: {} as Record<string, string | undefined>,
};
__vela_native("defineProperty", process, Symbol.toStringTag, "process", 4);

function isObject(value: unknown): value is object {
  return typeof value === "object" ? value !== null : typeof value === "function";
}

// A pending `Promise`, made as `new Promise` would make it, without an executor.
function newPromise(parent?: object): object {
  const promise = __vela_native("newPromise");
  if (promiseAsyncHooks.init !== undefined) notePromiseInit(promise, parent);
  return promise;
}

function rejectPromise(promise: unknown, reason: unknown): void {
  __vela_native("promiseReject", promise, reason);
  notePromiseResolve(promise);
  flushPromiseResolves();
}

// The resolve function's steps once it may act: a thenable is followed in a job of its
// own. The VM takes them when they run nothing.
function resolvePromise(promise: unknown, resolution: unknown): void {
  if (__vela_native("promiseResolveFast", promise, resolution)) {
    if (promiseAsyncHooks.resolve !== undefined) {
      if (resolutionSettlesNow(resolution)) notePromiseResolve(promise);
      flushPromiseResolves();
    }
    return;
  }
  if (resolution === promise) {
    rejectPromise(promise, new TypeError("Chaining cycle detected for promise " + describeReceiver(promise)));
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
    __vela_native("promiseFulfill", promise, resolution);
    notePromiseResolve(promise);
    flushPromiseResolves();
    return;
  }
  __vela_native("enqueueThenable", promise, resolution, then);
}

// Async functions (the compiler's helpers, constants as all of them are). An async
// function's promise, made before its parameters: it also owns the function's task once
// the first `await` suspends it. The VM does what these four do itself (`async.step`)
// while no promise hook is on and nothing runs JavaScript.
const asyncStart = (): object => newPromise();

// PromiseResolve(%Promise%, value), a promise it makes having `parent` to the hooks.
function awaitedPromise(value: unknown, parent: object | undefined): object {
  if (__vela_native("isPromise", value) && (value as Properties).constructor === Promise) return value as object;
  const promise = newPromise(parent);
  resolvePromise(promise, value);
  return promise;
}

// `await value` in the function whose promise is `owner`, before it suspends: Await's
// PromiseResolve(%Promise%, value), and a reaction that resumes the function. Under
// promise hooks the reaction has a promise, triggered by the awaited one, as V8 gives it.
const asyncAwait = (owner: object, value: unknown): void => {
  if (!promiseHooksOn()) {
    __vela_native("awaitPromise", owner, promiseResolve(Promise, value), undefined);
    return;
  }
  // A promise made for the value has the function's as its parent, an async generator's
  // that of the request it runs: V8's Await.
  const outer = __vela_native("isPromise", owner)
    ? owner
    : (__vela_native("asyncGeneratorRecord", owner) as AsyncGeneratorRecord).first?.promise;
  const awaited = awaitedPromise(value, outer);
  __vela_native("awaitPromise", owner, awaited, newPromise(awaited));
};

// The body returned `value`, or threw `reason`.
const asyncResolve = (promise: object, value: unknown): void => {
  resolvePromise(promise, value);
  flushPromiseResolves();
};
const asyncReject = (promise: object, reason: unknown): void => {
  rejectPromise(promise, reason);
  flushPromiseResolves();
};

__vela_native("setIntrinsic", 57, asyncStart);
__vela_native("setIntrinsic", 58, asyncAwait);
__vela_native("setIntrinsic", 59, asyncResolve);
__vela_native("setIntrinsic", 60, asyncReject);

// %AsyncFunction.prototype%, what async functions inherit from, and `AsyncFunction`,
// which uses the same host evaluator as `Function` when available.
const AsyncFunctionPrototype: object = __vela_native("createObject", Function.prototype);
const AsyncFunction = function AsyncFunction(...args: unknown[]): unknown {
  return functionOfSource("async function", args, AsyncFunction, new.target);
};
__vela_native("setPrototype", AsyncFunction, Function);
__vela_native("defineProperty", AsyncFunction, "length", 1, 4);
__vela_native("defineProperty", AsyncFunction, "prototype", AsyncFunctionPrototype, 0);
__vela_native("defineProperty", AsyncFunctionPrototype, "constructor", AsyncFunction, 4);
__vela_native("defineProperty", AsyncFunctionPrototype, Symbol.toStringTag, "AsyncFunction", 4);
__vela_native("setIntrinsic", 17, AsyncFunctionPrototype);

// CreateResolvingFunctions: a resolve and a reject that act once between them. In an
// array literal, so that they stay anonymous.
function resolvingFunctions(promise: unknown): [Callable, Callable] {
  return [
    (resolution: unknown): void => {
      if (promise === undefined) {
        return;
      }
      const target = promise;
      promise = undefined;
      if (!__vela_native("promiseSettle", target, resolution, false)) {
        resolvePromise(target, resolution);
      }
    },
    (reason: unknown): void => {
      if (promise === undefined) {
        return;
      }
      const target = promise;
      promise = undefined;
      if (!__vela_native("promiseSettle", target, reason, true)) {
        rejectPromise(target, reason);
      }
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

function resolveCapability(capability: PromiseCapability, value: unknown): void {
  const resolve = capability.resolve as Callable | undefined;
  if (resolve === undefined) {
    resolvePromise(capability.promise, value);
  } else {
    resolve(value);
  }
}

function rejectCapability(capability: PromiseCapability, reason: unknown): void {
  const reject = capability.reject as Callable | undefined;
  if (reject === undefined) {
    rejectPromise(capability.promise, reason);
  } else {
    reject(reason);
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
  return speciesOf(C, Promise);
}

// Invoke(value, "then", ...).
function invokeThen(value: unknown, onFulfilled: unknown, onRejected: unknown): unknown {
  const then = (value as Properties).then;
  callback(then);
  return __vela_call(then, value, onFulfilled, onRejected);
}

// PromiseResolve(C, value).
function promiseResolve(C: unknown, value: unknown): unknown {
  if (__vela_native("isPromise", value) && (value as Properties).constructor === C) {
    return value;
  }
  if (C === Promise) {
    const promise = newPromise();
    resolvePromise(promise, value);
    return promise;
  }
  const capability = newPromiseCapability(C, false);
  resolveCapability(capability, value);
  return capability.promise;
}

// What `finally`'s handlers do once `onFinally()` has returned `result`: wait for
// `result` through `C` and pass the original outcome on.
function finallyRest(C: unknown, result: unknown, value: unknown, rejected: boolean): unknown {
  const promise = promiseResolve(C, result);
  const thunk = rejected
    ? (): unknown => {
        throw value;
      }
    : (): unknown => value;
  return invokeThen(promise, thunk, undefined);
}

// `finally`'s two handlers, which wait for `onFinally`'s result and then pass the
// outcome on.
function thenFinally(C: unknown, onFinally: Callable): (value: unknown) => unknown {
  return (value: unknown): unknown => finallyRest(C, onFinally(), value, false);
}
function catchFinally(C: unknown, onFinally: Callable): (reason: unknown) => unknown {
  return (reason: unknown): unknown => finallyRest(C, onFinally(), reason, true);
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
        throw new TypeError("Iterator result " + shownText(result) + " is not an object");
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
const promiseSpeciesGetter = { species(this: unknown): unknown {
  return this;
} }.species;
__vela_native("defineProperty", promiseSpeciesGetter, "name", "get [Symbol.species]", 4);

// The VM does `then`, `catch`, `resolve`, `all`, `allSettled` and `race` itself when they run
// no JavaScript and no promise hook is on (`Heap::promise_call`).
class Promise<T> {
  constructor(executor: unknown) {
    // Called without `new` (see `classCall` below), `this` is undefined.
    if (this === undefined) {
      throw new TypeError("Promise constructor cannot be invoked without 'new'");
    }
    if (typeof executor !== "function") {
      throw new TypeError("Promise resolver " + describeReceiver(executor) + " is not a function");
    }
    __vela_native("promiseInit", this);
    if (promiseAsyncHooks.init !== undefined) notePromiseInit(this);
    const functions = resolvingFunctions(this);
    const reject = functions[1];
    try {
      (executor as Callable)(functions[0], reject);
    } catch (error) {
      reject(error);
    }
  }
  then(onFulfilled?: unknown, onRejected?: unknown): unknown {
    if (!__vela_native("isPromise", this)) {
      throw new TypeError("Method Promise.prototype.then called on incompatible receiver " + describeReceiver(this));
    }
    const C = promiseSpecies(this as object);
    if (C === Promise) {
      const promise = newPromise(this as object);
      thenInto(this, onFulfilled, onRejected, { promise, resolve: undefined, reject: undefined });
      return promise;
    }
    const capability = newPromiseCapability(C, false);
    thenInto(this, onFulfilled, onRejected, capability);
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
    if (!isObject(this)) {
      throw new TypeError("Promise.withResolvers called on non-object");
    }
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
        createDataProperty(values, index, undefined);
        count.remaining++;
        const settle = once({ done: false }, (value: unknown): void => {
          createDataProperty(values, index, value);
          if (--count.remaining === 0) {
            resolveCapability(capability, values);
          }
        });
        __vela_native("traceCombination", settle, capability.promise, 0, index);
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
        createDataProperty(values, index, undefined);
        count.remaining++;
        const shared = { done: false };
        const settled = (entry: object): void => {
          createDataProperty(values, index, entry);
          if (--count.remaining === 0) {
            resolveCapability(capability, values);
          }
        };
        const fulfilled = once(shared, (value: unknown): void => settled({ status: "fulfilled", value }));
        __vela_native("traceCombination", fulfilled, capability.promise, 1, index);
        invokeThen(
          next,
          fulfilled,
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
        createDataProperty(errors, index, undefined);
        count.remaining++;
        const settle = once({ done: false }, (reason: unknown): void => {
          createDataProperty(errors, index, reason);
          if (--count.remaining === 0) {
            fail();
          }
        });
        __vela_native("traceCombination", settle, capability.promise, 2, index);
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
__vela_native("promiseSetup", Promise, Promise.prototype.then, promiseSpeciesGetter);
