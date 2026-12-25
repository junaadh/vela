// Async generators, `for await` and `Symbol.asyncIterator` (ECMA-262 27.1.4-6, 27.6).
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.
//
// The VM runs an async generator's body on a stack of its own, as it runs a generator's
// (docs/async.md); this file keeps the generator's state and its queue of requests, the
// specification's steps as written, so that the order of callbacks is Node's.

// An async generator's [[AsyncGeneratorState]].
const AG_START = 0;
const AG_YIELD = 1;
const AG_EXECUTING = 2;
const AG_AWAITING_RETURN = 3;
const AG_DONE = 4;

// A call of `next` (mode 0), `throw` (1) or `return` (2), waiting its turn.
interface AsyncGeneratorRequest {
  mode: number;
  value: unknown;
  promise: object;
}

// What the VM keeps for each async generator (in its task; see `newAsyncGenerator`).
interface AsyncGeneratorRecord {
  state: number;
  queue: AsyncGeneratorRequest[];
  // Set by `yield` just before the body suspends: its resumer serves the next request.
  yielded: boolean;
  // `yield*`'s step: the mode it was resumed in, what the awaited result means
  // (0 a method's result, 1 a value to return, 2 `return()`'s result before failing for
  // a missing `throw`), and the value the compiled code reads next.
  delegateMode: number;
  action: number;
  value: unknown;
}

// %AsyncIteratorPrototype%: `[Symbol.asyncIterator]() { return this; }`.
const AsyncIteratorPrototype: object = __vela_native("createObject", Object.prototype);
const asyncIteratorMethods = {
  [Symbol.asyncIterator](): unknown {
    return this;
  },
  // Calls `return`, whose result it waits for and drops.
  [Symbol.asyncDispose](): unknown {
    const capability = newPromiseCapability(Promise, false);
    try {
      const close = (this as Properties).return;
      if (close === undefined || close === null) {
        resolveCapability(capability, undefined);
      } else {
        const result = __vela_call(close as Callable, this, undefined);
        invokeThen(promiseResolve(Promise, result), () => resolveCapability(capability, undefined), (reason: unknown) => rejectCapability(capability, reason));
      }
    } catch (error) {
      rejectCapability(capability, error);
    }
    return capability.promise;
  },
};
__vela_native("defineProperty", AsyncIteratorPrototype, Symbol.asyncDispose, asyncIteratorMethods[Symbol.asyncDispose], 5);
__vela_native("defineProperty", AsyncIteratorPrototype, Symbol.asyncIterator, asyncIteratorMethods[Symbol.asyncIterator], 5);

// %AsyncGeneratorPrototype% and %AsyncGeneratorFunction.prototype%.
const AsyncGeneratorPrototype: object = __vela_native("createObject", AsyncIteratorPrototype);
const AsyncGeneratorFunctionPrototype: object = __vela_native("createObject", Function.prototype);

function asyncGeneratorRecordOf(generator: unknown): AsyncGeneratorRecord {
  return __vela_native("asyncGeneratorRecord", generator) as AsyncGeneratorRecord;
}

// An async generator function's generator, inheriting from its `prototype` (or, when that
// is not an object, %AsyncGeneratorPrototype%). Its frame suspends right after.
const newAsyncGenerator = (proto: unknown): object => {
  const record: AsyncGeneratorRecord = {
    state: AG_START,
    queue: [],
    yielded: false,
    delegateMode: 0,
    action: 0,
    value: undefined,
  };
  return __vela_native("newAsyncGenerator", isObject(proto) ? proto : AsyncGeneratorPrototype, record);
};

// Runs `generator` from where it suspended (modes 3 and 4 after an `await`, 5 to 7 for
// a request), then again each time it stops at a `yield` with requests waiting
// (AsyncGeneratorYield: "execution continues without suspending").
const asyncGeneratorRun = (generator: object, value: unknown, mode: number): void => {
  const record = asyncGeneratorRecordOf(generator);
  __vela_resume(generator, value, mode);
  while (record.yielded) {
    record.yielded = false;
    const queue = record.queue;
    if (queue.length === 0) {
      record.state = AG_YIELD;
      return;
    }
    const next = queue[0];
    __vela_resume(generator, next.value, next.mode + 5);
  }
};

// AsyncGeneratorCompleteStep: settles the request at the head of the queue.
function asyncGeneratorCompleteStep(record: AsyncGeneratorRecord, thrown: boolean, value: unknown, done: boolean): void {
  const request = __vela_call(arrayShift, record.queue) as AsyncGeneratorRequest;
  if (thrown) {
    rejectPromise(request.promise, value);
  } else {
    resolvePromise(request.promise, { value, done });
  }
}

// AsyncGeneratorDrainQueue, once the generator is done.
function asyncGeneratorDrain(record: AsyncGeneratorRecord): void {
  const queue = record.queue;
  while (queue.length > 0) {
    const request = queue[0];
    if (request.mode === 2) {
      record.state = AG_AWAITING_RETURN;
      asyncGeneratorAwaitReturn(record);
      return;
    }
    if (request.mode === 1) {
      asyncGeneratorCompleteStep(record, true, request.value, true);
    } else {
      asyncGeneratorCompleteStep(record, false, undefined, true);
    }
  }
}

// AsyncGeneratorAwaitReturn: a `return(value)` on a generator that is done (or never
// started) waits for `value`.
function asyncGeneratorAwaitReturn(record: AsyncGeneratorRecord): void {
  const request = record.queue[0];
  let promise: unknown;
  try {
    promise = promiseResolve(Promise, request.value);
  } catch (error) {
    record.state = AG_DONE;
    asyncGeneratorCompleteStep(record, true, error, true);
    asyncGeneratorDrain(record);
    return;
  }
  __vela_native(
    "performThen",
    promise,
    (value: unknown): void => {
      record.state = AG_DONE;
      asyncGeneratorCompleteStep(record, false, value, true);
      asyncGeneratorDrain(record);
    },
    (reason: unknown): void => {
      record.state = AG_DONE;
      asyncGeneratorCompleteStep(record, true, reason, true);
      asyncGeneratorDrain(record);
    },
    undefined,
    undefined,
    undefined,
  );
}

// `next`, `throw` and `return` (AsyncGeneratorValidate, AsyncGeneratorEnqueue and
// AsyncGeneratorResume): a promise for the request's outcome.
function asyncGeneratorRequest(generator: unknown, mode: number, value: unknown, method: string): object {
  const promise = newPromise();
  const record = __vela_native("asyncGeneratorRecord", generator) as AsyncGeneratorRecord | undefined;
  if (record === undefined) {
    rejectPromise(
      promise,
      new TypeError("Method [AsyncGenerator].prototype." + method + " called on incompatible receiver " + describeReceiver(generator)),
    );
    return promise;
  }
  let state = record.state;
  if (mode === 0 && state === AG_DONE) {
    resolvePromise(promise, { value: undefined, done: true });
    return promise;
  }
  if (mode === 1) {
    if (state === AG_START) {
      __vela_native("taskEnd", generator);
      record.state = state = AG_DONE;
    }
    if (state === AG_DONE) {
      rejectPromise(promise, value);
      return promise;
    }
  }
  record.queue.push({ mode, value, promise });
  if (mode === 2 && (state === AG_START || state === AG_DONE)) {
    if (state === AG_START) {
      __vela_native("taskEnd", generator);
    }
    record.state = AG_AWAITING_RETURN;
    asyncGeneratorAwaitReturn(record);
  } else if (state === AG_START || state === AG_YIELD) {
    record.state = AG_EXECUTING;
    asyncGeneratorRun(generator as object, value, mode + 5);
  }
  return promise;
}

const asyncGeneratorMethods = {
  next(value: unknown): object {
    return asyncGeneratorRequest(this, 0, value, "next");
  },
  return(value: unknown): object {
    return asyncGeneratorRequest(this, 2, value, "return");
  },
  throw(exception: unknown): object {
    return asyncGeneratorRequest(this, 1, exception, "throw");
  },
};

// The compiler's helpers for the body. `yield`: the head request gets `{ value, done: false }`,
// then the body suspends.
const asyncGeneratorYield = (generator: object, value: unknown): void => {
  const record = asyncGeneratorRecordOf(generator);
  asyncGeneratorCompleteStep(record, false, value, false);
  record.yielded = true;
};

// The body returned `value` (or fell off its end), or threw `reason`.
const asyncGeneratorComplete = (generator: object, value: unknown): void => {
  const record = asyncGeneratorRecordOf(generator);
  record.state = AG_DONE;
  asyncGeneratorCompleteStep(record, false, value, true);
  asyncGeneratorDrain(record);
};
const asyncGeneratorFail = (generator: object, reason: unknown): void => {
  const record = asyncGeneratorRecordOf(generator);
  record.state = AG_DONE;
  asyncGeneratorCompleteStep(record, true, reason, true);
  asyncGeneratorDrain(record);
};

// `yield*`'s step for what the generator was resumed with: the method's result, which
// the body awaits. Without a `return` method the value to return is awaited instead;
// without a `throw` method the iterator is closed first (AsyncIteratorClose).
const asyncDelegateStep = (generator: object, iterator: object, next: unknown, received: unknown, mode: number): unknown => {
  const record = asyncGeneratorRecordOf(generator);
  record.delegateMode = mode;
  record.action = 0;
  if (mode === 0) {
    return __vela_call(next, iterator, received);
  }
  if (mode === 1) {
    const method = (iterator as Properties).throw;
    if (method !== undefined && method !== null) {
      return __vela_call(method, iterator, received);
    }
    const close = (iterator as Properties).return;
    if (close === undefined || close === null) {
      throw new TypeError("The iterator does not provide a 'throw' method.");
    }
    record.action = 2;
    return __vela_call(close, iterator);
  }
  const method = (iterator as Properties).return;
  if (method === undefined || method === null) {
    record.action = 1;
    return received;
  }
  return __vela_call(method, iterator, received);
};

// What the awaited step means: 0 yield the inner value, 1 done (the value is the
// expression's), 2 return the value (as it is: Node takes no extra tick for it).
const asyncDelegateAfter = (generator: object, result: unknown): number => {
  const record = asyncGeneratorRecordOf(generator);
  if (record.action === 1) {
    record.value = result;
    return 2;
  }
  if (!isObject(result)) {
    throw new TypeError("Iterator result " + shownText(result) + " is not an object");
  }
  if (record.action === 2) {
    throw new TypeError("The iterator does not provide a 'throw' method.");
  }
  const done = !!(result as Properties).done;
  record.value = (result as Properties).value;
  if (!done) {
    return 0;
  }
  return record.delegateMode === 2 ? 2 : 1;
};

const asyncDelegateValue = (generator: object): unknown => {
  const record = asyncGeneratorRecordOf(generator);
  const value = record.value;
  record.value = undefined;
  return value;
};

// %AsyncFromSyncIteratorPrototype%'s objects: a sync iterator seen as an async one, for
// `for await` and `yield*` over what has no `Symbol.asyncIterator`.
const syncIteratorSlot: unique symbol = __vela_native("newPrivateSymbol", "syncIterator");
const syncNextSlot: unique symbol = __vela_native("newPrivateSymbol", "syncNext");
const AsyncFromSyncIteratorPrototype: object = __vela_native("createObject", AsyncIteratorPrototype);

// IteratorClose after a throw: `return()`'s errors and result do not matter.
function closeQuietly(iterator: unknown): void {
  try {
    const close = (iterator as Properties).return;
    if (close !== undefined && close !== null) {
      __vela_call(close, iterator);
    }
  } catch (ignored) {
    // The first error wins.
  }
}

// AsyncFromSyncIteratorContinuation.
function asyncFromSyncContinuation(result: object, promise: object, iterator: object, closeOnRejection: boolean): object {
  let done: boolean;
  let value: unknown;
  try {
    done = !!(result as Properties).done;
    value = (result as Properties).value;
  } catch (error) {
    rejectPromise(promise, error);
    return promise;
  }
  let wrapper: unknown;
  try {
    wrapper = promiseResolve(Promise, value);
  } catch (error) {
    if (!done && closeOnRejection) {
      closeQuietly(iterator);
    }
    rejectPromise(promise, error);
    return promise;
  }
  const onRejected =
    done || !closeOnRejection
      ? undefined
      : (error: unknown): never => {
          closeQuietly(iterator);
          throw error;
        };
  __vela_native("performThen", wrapper, (inner: unknown): object => ({ value: inner, done }), onRejected, promise, undefined, undefined);
  return promise;
}

function syncResult(result: unknown): object {
  if (!isObject(result)) {
    throw new TypeError("Iterator result " + shownText(result) + " is not an object");
  }
  return result;
}

const asyncFromSyncMethods = {
  next(...args: unknown[]): object {
    const promise = newPromise();
    const iterator = (this as Properties)[syncIteratorSlot] as object;
    let result: object;
    try {
      const next = (this as Properties)[syncNextSlot];
      result = syncResult(args.length > 0 ? __vela_call(next, iterator, args[0]) : __vela_call(next, iterator));
    } catch (error) {
      rejectPromise(promise, error);
      return promise;
    }
    return asyncFromSyncContinuation(result, promise, iterator, true);
  },
  return(...args: unknown[]): object {
    const promise = newPromise();
    const iterator = (this as Properties)[syncIteratorSlot] as object;
    let result: object;
    try {
      const method = (iterator as Properties).return;
      if (method === undefined || method === null) {
        resolvePromise(promise, { value: args[0], done: true });
        return promise;
      }
      result = syncResult(args.length > 0 ? __vela_call(method, iterator, args[0]) : __vela_call(method, iterator));
    } catch (error) {
      rejectPromise(promise, error);
      return promise;
    }
    return asyncFromSyncContinuation(result, promise, iterator, false);
  },
  throw(...args: unknown[]): object {
    const promise = newPromise();
    const iterator = (this as Properties)[syncIteratorSlot] as object;
    let result: object;
    try {
      const method = (iterator as Properties).throw;
      if (method === undefined || method === null) {
        // Closed, so it can clean up, then the protocol violation.
        closeIterator(iterator);
        throw new TypeError("The iterator does not provide a 'throw' method.");
      }
      result = syncResult(__vela_call(method, iterator, args[0]));
    } catch (error) {
      rejectPromise(promise, error);
      return promise;
    }
    return asyncFromSyncContinuation(result, promise, iterator, true);
  },
};
__vela_native("defineProperty", AsyncFromSyncIteratorPrototype, "next", asyncFromSyncMethods.next, 5);
__vela_native("defineProperty", AsyncFromSyncIteratorPrototype, "return", asyncFromSyncMethods.return, 5);
__vela_native("defineProperty", AsyncFromSyncIteratorPrototype, "throw", asyncFromSyncMethods.throw, 5);
// No program sees the object; stack traces name it.
__vela_native("defineProperty", AsyncFromSyncIteratorPrototype, Symbol.toStringTag, "Async-from-Sync Iterator", 4);

// GetIterator(value, async): its `Symbol.asyncIterator` method's iterator, else its sync
// iterator wrapped (CreateAsyncFromSyncIterator).
const asyncIteratorOf = (value: unknown): object => {
  const absent = value === undefined || value === null;
  const method = absent ? undefined : (value as Properties)[Symbol.asyncIterator];
  if (method === undefined || method === null) {
    const sync = absent ? undefined : (value as Properties)[Symbol.iterator];
    if (sync === undefined || sync === null) {
      throw new TypeError(describeAsyncIterable(value) + " is not async iterable");
    }
    const iterator = __vela_call(sync, value);
    if (!isObject(iterator)) {
      throw new TypeError("Result of the Symbol.iterator method is not an object");
    }
    const wrapper = __vela_native("createObject", AsyncFromSyncIteratorPrototype);
    hide(wrapper, syncIteratorSlot, iterator);
    hide(wrapper, syncNextSlot, (iterator as Properties).next);
    return wrapper;
  }
  const iterator = __vela_call(method, value);
  if (!isObject(iterator)) {
    throw new TypeError("Result of the Symbol.asyncIterator method is not an object");
  }
  return iterator;
};

function describeAsyncIterable(value: unknown): string {
  if (typeof value === "function") {
    return "a function";
  }
  if (typeof value === "object" && value !== null) {
    return "an object";
  }
  return shownText(value);
}

// `for await`'s step: the awaited `next()` result must be an object; whether it is done.
const forAwaitDone = (result: unknown): boolean => {
  if (!isObject(result)) {
    throw new TypeError("Iterator result " + shownText(result) + " is not an object");
  }
  return !!(result as Properties).done;
};

// AsyncIteratorClose: `asyncCloseNone` when there is no `return` method, else its result,
// which the loop awaits. After a throw, errors are ignored too (`asyncCloseThrowing`).
const asyncCloseNone: object = __vela_native("createObject", null);
const asyncCloseStart = (iterator: unknown): unknown => {
  const close = (iterator as Properties).return;
  if (close === undefined || close === null) {
    return asyncCloseNone;
  }
  return __vela_call(close, iterator);
};
const asyncCloseCheck = (result: unknown): void => {
  if (!isObject(result)) {
    throw new TypeError("Iterator result " + shownText(result) + " is not an object");
  }
};
const asyncCloseThrowing = (iterator: unknown): unknown => {
  try {
    return asyncCloseStart(iterator);
  } catch (ignored) {
    return asyncCloseNone;
  }
};

// `AsyncGeneratorFunction`, which makes such functions from source text.
const AsyncGeneratorFunction = function AsyncGeneratorFunction(...args: unknown[]): unknown {
  return functionOfSource("async function*", args, AsyncGeneratorFunction, new.target);
};
__vela_native("setPrototype", AsyncGeneratorFunction, Function);
__vela_native("defineProperty", AsyncGeneratorFunction, "length", 1, 4);

__vela_native("defineProperty", AsyncGeneratorFunction, "prototype", AsyncGeneratorFunctionPrototype, 0);
__vela_native("defineProperty", AsyncGeneratorFunctionPrototype, "prototype", AsyncGeneratorPrototype, 4);
__vela_native("defineProperty", AsyncGeneratorFunctionPrototype, "constructor", AsyncGeneratorFunction, 4);
__vela_native("defineProperty", AsyncGeneratorFunctionPrototype, Symbol.toStringTag, "AsyncGeneratorFunction", 4);
__vela_native("defineProperty", AsyncGeneratorPrototype, "constructor", AsyncGeneratorFunctionPrototype, 4);
__vela_native("defineProperty", AsyncGeneratorPrototype, "next", asyncGeneratorMethods.next, 5);
__vela_native("defineProperty", AsyncGeneratorPrototype, "return", asyncGeneratorMethods.return, 5);
__vela_native("defineProperty", AsyncGeneratorPrototype, "throw", asyncGeneratorMethods.throw, 5);
__vela_native("defineProperty", AsyncGeneratorPrototype, Symbol.toStringTag, "AsyncGenerator", 4);
__vela_native("setIntrinsic", 21, AsyncGeneratorPrototype);
__vela_native("setIntrinsic", 22, AsyncGeneratorFunctionPrototype);
