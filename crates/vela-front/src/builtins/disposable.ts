// `DisposableStack` and `AsyncDisposableStack` (explicit resource management, Node 24 on).
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// One resource: what to call, and on what.
interface DisposableResource {
  value: unknown;
  method: unknown;
}

// The error a disposal ends with: the first one thrown, each later one wrapping it as
// `suppressed` in a SuppressedError, as DisposeResources does.
function disposalError(previous: { error: unknown; thrown: boolean }, error: unknown): void {
  previous.error = previous.thrown ? new SuppressedError(error, previous.error, "An error was suppressed during disposal.") : error;
  previous.thrown = true;
}

function disposeMethod(value: unknown, key: symbol, what: string): unknown {
  if ((typeof value !== "object" && typeof value !== "function") || value === null) {
    throw new TypeError(shownValue(value) + " is not an object");
  }
  const method = (value as Properties)[key];
  if (method !== undefined && typeof method !== "function") {
    throw new TypeError(what + " is not a function");
  }
  return method;
}

class DisposableStack {
  #disposed = false;
  #stack: DisposableResource[] = [];
  get disposed(): boolean {
    return this.#disposed;
  }
  dispose(): undefined {
    if (this.#disposed) {
      return undefined;
    }
    this.#disposed = true;
    const stack = this.#stack;
    this.#stack = [];
    const outcome = { error: undefined as unknown, thrown: false };
    for (let i = stack.length - 1; i >= 0; i--) {
      try {
        __vela_call(stack[i].method, stack[i].value);
      } catch (error) {
        disposalError(outcome, error);
      }
    }
    if (outcome.thrown) {
      throw outcome.error;
    }
    return undefined;
  }
  use<T>(value: T): T {
    this.#check("use");
    if (value === null || value === undefined) {
      return value;
    }
    const method = disposeMethod(value, Symbol.dispose, "Symbol(Symbol.dispose)");
    if (method === undefined) {
      throw new TypeError("Symbol(Symbol.dispose) is not a function");
    }
    this.#stack.push({ value, method });
    return value;
  }
  adopt<T>(value: T, onDispose: (value: T) => void): T {
    this.#check("adopt");
    if (typeof onDispose !== "function") {
      throw new TypeError(shownValue(onDispose) + " is not a function");
    }
    this.#stack.push({ value: undefined, method: () => onDispose(value) });
    return value;
  }
  defer(onDispose: () => void): undefined {
    this.#check("defer");
    if (typeof onDispose !== "function") {
      throw new TypeError(shownValue(onDispose) + " is not a function");
    }
    this.#stack.push({ value: undefined, method: onDispose });
    return undefined;
  }
  move(): DisposableStack {
    this.#check("move");
    const moved = new DisposableStack();
    moved.#stack = this.#stack;
    this.#stack = [];
    this.#disposed = true;
    return moved;
  }
  #check(method: string): void {
    if (this.#disposed) {
      throw new ReferenceError("Cannot call DisposableStack.prototype." + method + " on an already-disposed DisposableStack");
    }
  }
}
__vela_native("defineProperty", DisposableStack.prototype, Symbol.dispose, DisposableStack.prototype.dispose, 5);
__vela_native("defineProperty", DisposableStack.prototype, Symbol.toStringTag, "DisposableStack", 4);

class AsyncDisposableStack {
  #disposed = false;
  #stack: DisposableResource[] = [];
  get disposed(): boolean {
    return this.#disposed;
  }
  async disposeAsync(): Promise<undefined> {
    if (this.#disposed) {
      return undefined;
    }
    this.#disposed = true;
    const stack = this.#stack;
    this.#stack = [];
    const outcome = { error: undefined as unknown, thrown: false };
    for (let i = stack.length - 1; i >= 0; i--) {
      try {
        await __vela_call(stack[i].method, stack[i].value);
      } catch (error) {
        disposalError(outcome, error);
      }
    }
    if (outcome.thrown) {
      throw outcome.error;
    }
    return undefined;
  }
  use<T>(value: T): T {
    this.#check("use");
    if (value === null || value === undefined) {
      this.#stack.push({ value: undefined, method: () => undefined });
      return value;
    }
    let method = disposeMethod(value, Symbol.asyncDispose, "Symbol(Symbol.asyncDispose)");
    if (method === undefined) {
      const sync = disposeMethod(value, Symbol.dispose, "Symbol(Symbol.dispose)");
      if (sync === undefined) {
        throw new TypeError("Symbol(Symbol.asyncDispose) is not a function");
      }
      // A synchronous one: its result not awaited, its throw a rejection.
      method = function (this: unknown): unknown {
        try {
          __vela_call(sync, this);
          return promiseResolve(Promise, undefined);
        } catch (error) {
          const promise = newPromise();
          rejectPromise(promise, error);
          return promise;
        }
      };
    }
    this.#stack.push({ value, method });
    return value;
  }
  adopt<T>(value: T, onDisposeAsync: (value: T) => unknown): T {
    this.#check("adopt");
    if (typeof onDisposeAsync !== "function") {
      throw new TypeError(shownValue(onDisposeAsync) + " is not a function");
    }
    this.#stack.push({ value: undefined, method: () => onDisposeAsync(value) });
    return value;
  }
  defer(onDisposeAsync: () => unknown): undefined {
    this.#check("defer");
    if (typeof onDisposeAsync !== "function") {
      throw new TypeError(shownValue(onDisposeAsync) + " is not a function");
    }
    this.#stack.push({ value: undefined, method: onDisposeAsync });
    return undefined;
  }
  move(): AsyncDisposableStack {
    this.#check("move");
    const moved = new AsyncDisposableStack();
    moved.#stack = this.#stack;
    this.#stack = [];
    this.#disposed = true;
    return moved;
  }
  #check(method: string): void {
    if (this.#disposed) {
      throw new ReferenceError("Cannot call AsyncDisposableStack.prototype." + method + " on an already-disposed AsyncDisposableStack");
    }
  }
}
__vela_native("defineProperty", AsyncDisposableStack.prototype, Symbol.asyncDispose, AsyncDisposableStack.prototype.disposeAsync, 5);
__vela_native("defineProperty", AsyncDisposableStack.prototype, Symbol.toStringTag, "AsyncDisposableStack", 4);
