// `Promise`, `queueMicrotask` and `process.nextTick`, with Node's job queues.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.
//
// The specification's steps as written (ECMA-262 27.2), including the extra ticks a
// thenable takes, so that the order of callbacks is Node's. Promises' states and the
// microtask queue live in the VM (vela-vm src/heap/promise.rs), whose natives do every
// step that runs no JavaScript; this file keeps the API and the steps that do (handlers,
// getters, subclasses' capabilities). `runJobs`, which the program's entry calls after
// the main module, drains the queues as Node's `processTicksAndRejections` does.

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
const jobSlots: unknown[] = [undefined, undefined, undefined];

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
    if (kind === 1) {
      try {
        result = (slots[0] as Callable)(slots[1]);
      } catch (error) {
        result = error;
        threw = true;
      }
    } else if (kind === 0) {
      slots[0] = slots[1] = slots[2] = undefined;
      return;
    } else if (kind === 2) {
      (slots[0] as Callable)();
    } else if (kind === 3) {
      resolveThenableJob(slots[0], slots[1], slots[2]);
    } else if (kind === 6) {
      __vela_resume(slots[0], slots[1], slots[2] as number);
    } else if (kind === 7) {
      asyncGeneratorRun(slots[0] as object, slots[1], slots[2] as number);
    } else if (kind === 4) {
      resolvePromise(slots[0], slots[1]);
    } else {
      (slots[0] as Callable)(slots[1]);
    }
  }
}

// The `process.nextTick` queue. Its name is the frame Node's checkpoint leaves on a
// callback's stack (`at process.processTicksAndRejections`).
const tickCheckpoint = {
  "process.processTicksAndRejections"(): void {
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
  },
};

// The `process.nextTick` queue, then the microtasks, until both stay empty; then the
// rejections nothing handled, which end the program as Node's default (`throw`) does.
// After an ES module its microtasks run first: Node evaluates one inside a microtask.
const runJobs = (esModule: boolean): void => {
  if (esModule) {
    runMicrotasks();
  }
  do {
    tickCheckpoint["process.processTicksAndRejections"]();
    runMicrotasks();
  } while (jobQueues.ticks.length > 0 || unhandledRejections());
};

// How a rejection nothing handled is reported first: Node's bootstrap sets it
// (`internalBinding('vela_loop').setRejectionHook`) to emit `process`'s
// 'unhandledRejection', true when a listener took it.
const rejectionHook: { emit: ((reason: unknown, promise: unknown) => boolean) | undefined } = { emit: undefined };

// Node's `processPromiseRejections` in `throw` mode: each rejection still not handled
// goes to 'unhandledRejection'; the first no listener took is thrown as an uncaught
// exception, an error (anything with an own `stack`) as it is, anything else wrapped
// as Node wraps it.
function unhandledRejections(): boolean {
  let reason: unknown;
  for (;;) {
    if (!__vela_native("nextUnhandled", jobSlots)) {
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

const queueMicrotask = function queueMicrotask(callback: unknown): void {
  validateCallback(callback);
  __vela_native("enqueueCallback", callback);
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

function isObject(value: unknown): value is object {
  return value !== null && (typeof value === "object" || typeof value === "function");
}

// A pending `Promise`, made as `new Promise` would make it, without an executor.
function newPromise(): object {
  return __vela_native("newPromise");
}

function rejectPromise(promise: unknown, reason: unknown): void {
  __vela_native("promiseReject", promise, reason);
}

// The resolve function's steps once it may act: a thenable is followed in a job of its
// own. The VM takes them when they run nothing.
function resolvePromise(promise: unknown, resolution: unknown): void {
  if (__vela_native("promiseResolveFast", promise, resolution)) {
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
    return;
  }
  __vela_native("enqueueThenable", promise, resolution, then);
}

// Async functions (the compiler's helpers, constants as all of them are). An async
// function's promise, made before its parameters: it also owns the function's task once
// the first `await` suspends it.
const asyncStart = (): object => __vela_native("newPromise");

// `await value` in the function whose promise is `owner`, before it suspends: Await's
// PromiseResolve(%Promise%, value), and a reaction that resumes the function. The VM
// does both when they run no JavaScript.
const asyncAwait = (owner: object, value: unknown): void => {
  if (!__vela_native("awaitValue", owner, value)) {
    __vela_native("awaitPromise", owner, promiseResolve(Promise, value));
  }
};

// The body returned `value`, or threw `reason`.
const asyncResolve = (promise: object, value: unknown): void => {
  resolvePromise(promise, value);
};
const asyncReject = (promise: object, reason: unknown): void => {
  rejectPromise(promise, reason);
};

// %AsyncFunction.prototype%, what async functions inherit from, and `AsyncFunction`,
// which uses the same host evaluator as `Function` when available.
const AsyncFunctionPrototype: object = __vela_native("createObject", Function.prototype);
const AsyncFunction = function AsyncFunction(_source: unknown): unknown {
  const evalFn = globalObject.__velaEvalCode;
  if (typeof evalFn !== "function") {
    throw new EvalError("Code generation from strings disallowed for this context");
  }
  const parts = Array.from(arguments, stringOf);
  const body = parts.pop() ?? "";
  return (evalFn as (code: string) => unknown)(
    "(async function anonymous(" + parts.join(",") + "\n) {\n" + body + "\n})"
  );
};
__vela_native("defineProperty", AsyncFunction, "prototype", AsyncFunctionPrototype, 0);
__vela_native("defineProperty", AsyncFunctionPrototype, "constructor", AsyncFunction, 4);
__vela_native("defineProperty", AsyncFunctionPrototype, Symbol.toStringTag, "AsyncFunction", 4);
__vela_native("setIntrinsic", 17, AsyncFunctionPrototype);

// CreateResolvingFunctions: a resolve and a reject that act once between them. In an
// array literal, so that they stay anonymous.
function resolvingFunctions(promise: unknown): [Callable, Callable] {
  let done = false;
  return [
    (resolution: unknown): void => {
      if (done) {
        return;
      }
      done = true;
      resolvePromise(promise, resolution);
    },
    (reason: unknown): void => {
      if (done) {
        return;
      }
      done = true;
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
  constructor(executor: unknown) {
    // Called without `new` (see `classCall` below), `this` is undefined.
    if (this === undefined) {
      throw new TypeError("Promise constructor cannot be invoked without 'new'");
    }
    if (typeof executor !== "function") {
      throw new TypeError("Promise resolver " + describeReceiver(executor) + " is not a function");
    }
    __vela_native("promiseInit", this);
    const functions = resolvingFunctions(this);
    const reject = functions[1];
    try {
      (executor as Callable)(functions[0], reject);
    } catch (error) {
      reject(error);
    }
  }
  then(onFulfilled?: unknown, onRejected?: unknown): unknown {
    const derived = __vela_native("promiseThen", this, onFulfilled, onRejected);
    if (derived !== undefined) {
      return derived;
    }
    if (!__vela_native("isPromise", this)) {
      throw new TypeError("Method Promise.prototype.then called on incompatible receiver " + describeReceiver(this));
    }
    const C = promiseSpecies(this as object);
    if (C === Promise) {
      const promise = newPromise();
      __vela_native("performThen", this, onFulfilled, onRejected, promise, undefined, undefined);
      return promise;
    }
    const capability = newPromiseCapability(C, false);
    __vela_native("performThen", this, onFulfilled, onRejected, undefined, capability.resolve, capability.reject);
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
    if (this === Promise) {
      const promise = __vela_native("promiseResolveWith", value);
      if (promise !== undefined) {
        return promise;
      }
    }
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
        values.push(undefined);
        count.remaining++;
        const shared = { done: false };
        const settled = (entry: object): void => {
          values[index] = entry;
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
        errors.push(undefined);
        count.remaining++;
        const settle = once({ done: false }, (reason: unknown): void => {
          errors[index] = reason;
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
__vela_native("promiseSetup", Promise, Promise.prototype.then, promiseSpeciesGetter, Symbol.species);
