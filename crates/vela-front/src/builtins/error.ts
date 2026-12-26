// `Error` and its subclasses.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// `stack`: an own accessor on each error, as V8 has it, one getter and setter for all.
// The frames are taken when the error is made, the "Name: message" header when `stack` is
// first read, so a `name` or `message` set after the constructor is in it. The VM gives
// the errors it throws the same (`install_stack`).
const stackValue = __vela_native("newPrivateSymbol", "stack");
const stackFrames = __vela_native("newPrivateSymbol", "stack frames");
// `[[ErrorData]]` brand for `Error.isError` and `util.types.isNativeError`. Added only by
// `Error`'s constructor (and VM-raised errors), never by `Error.captureStackTrace`.
const errorData = __vela_native("newPrivateSymbol", "error data");
// V8's `SetPrepareStackTraceCallback`: what writes `stack` when it is first read, given
// the realm's global, the error and its interned frame record ids. Node's bootstrap sets
// it (through `internalBinding('errors')` there; here the built-ins call this directly).
let prepareStackTraceCallback: ((global: object, error: object, trace: number[]) => unknown) | undefined;
function setPrepareStackTraceCallback(callback: (global: object, error: object, trace: number[]) => unknown): void {
  prepareStackTraceCallback = callback;
}
// While the callback runs, what reads any `stack` gets the plain text, as in V8, which else would
// call `Error.prepareStackTrace` from inside itself without end.
let formattingStack = false;
const stackGetter = function (this: unknown): unknown {
  if ((typeof this !== "object" && typeof this !== "function") || this === null || !__vela_native("privateHas", this, stackFrames)) {
    return undefined;
  }
  const frames = __vela_native("privateGet", this, stackFrames);
  if (frames !== undefined) {
    let text: unknown;
    if (prepareStackTraceCallback === undefined || formattingStack) {
      text = describe(this as ErrorLike) + __vela_native("formatFrames", frames as number[]);
      if (formattingStack) return text;
    } else {
      formattingStack = true;
      try {
        text = prepareStackTraceCallback(globalObject, this as object, frames as number[]);
      } finally {
        formattingStack = false;
      }
    }
    __vela_native("privateSet", this, stackFrames, undefined);
    __vela_native("privateSet", this, stackValue, text);
  }
  return __vela_native("privateGet", this, stackValue);
};
// Kept where the getter finds it, on the object it is set on (one inheriting from an
// error too, which gets no own property, as in V8).
const stackSetter = function (this: unknown, value: unknown): void {
  if ((typeof this !== "object" && typeof this !== "function") || this === null) {
    return;
  }
  if (__vela_native("privateHas", this, stackFrames)) {
    __vela_native("privateSet", this, stackFrames, undefined);
    __vela_native("privateSet", this, stackValue, value);
  } else {
    __vela_native("privateAdd", this, stackFrames, undefined);
    __vela_native("privateAdd", this, stackValue, value);
  }
};

__vela_native("defineProperty", stackGetter, "name", "", 4);
__vela_native("defineProperty", stackSetter, "name", "", 4);
__vela_native("setIntrinsic", 28, stackGetter);
__vela_native("setIntrinsic", 29, stackSetter);
__vela_native("setIntrinsic", 30, stackValue);
__vela_native("setIntrinsic", 31, stackFrames);
__vela_native("setIntrinsic", 32, errorData);

class Error {
  declare stack: string;
  declare message: string;
  declare cause: unknown;
  constructor(message?: unknown, options: unknown = undefined) {
    // Own, but not enumerable, and `stack` before `message`, as V8 makes them.
    __vela_native("errorInit", this, new.target === Error ? undefined : new.target);
    if (message !== undefined) {
      __vela_native("defineProperty", this, "message", "" + message, 5);
    }
    // InstallErrorCause: `new Error(message, { cause })`. Default parameter keeps `Error.length` 1.
    if (options !== undefined) {
      installCause(this, options);
    }
  }
  toString(): string {
    if ((typeof this !== "object" && typeof this !== "function") || this === null) {
      throw new TypeError("Method Error.prototype.toString called on incompatible receiver " + describeReceiver(this));
    }
    return describe(this);
  }
  // V8's `Error.captureStackTrace(target)`: a `stack` on `target` as an error made here
  // would have. Frames from `constructorOpt` inward are dropped, as V8 drops them.
  static captureStackTrace(target: unknown, constructorOpt?: unknown): void {
    if ((typeof target !== "object" && typeof target !== "function") || target === null) {
      throw new TypeError("invalid_argument");
    }
    __vela_native("defineAccessor", target, "stack", stackGetter, stackSetter, 3, 4);
    const frames = __vela_native("captureFrames", constructorOpt);
    if (__vela_native("privateHas", target, stackFrames)) {
      __vela_native("privateSet", target, stackValue, undefined);
      __vela_native("privateSet", target, stackFrames, frames);
    } else {
      __vela_native("privateAdd", target, stackValue, undefined);
      __vela_native("privateAdd", target, stackFrames, frames);
    }
  }
  // ES2026 `Error.isError(arg)`: true iff `arg` has the `[[ErrorData]]` brand.
  static isError(arg: unknown): boolean {
    return hasSlot(arg, errorData);
  }
  // Read at capture time, before lazy formatting.
  declare static stackTraceLimit: number;
}
__vela_native("setIntrinsic", 36, "stackTraceLimit");
__vela_native("defineProperty", Error, "stackTraceLimit", 10, 7);
__vela_native("defineProperty", Error.prototype, "name", "Error", 5);
__vela_native("defineProperty", Error.prototype, "message", "", 5);

class TypeError extends Error {}
__vela_native("defineProperty", TypeError.prototype, "name", "TypeError", 5);
__vela_native("defineProperty", TypeError.prototype, "message", "", 5);
__vela_native("defineProperty", TypeError, "length", 1, 4);

class RangeError extends Error {}
__vela_native("defineProperty", RangeError.prototype, "name", "RangeError", 5);
__vela_native("defineProperty", RangeError.prototype, "message", "", 5);
__vela_native("defineProperty", RangeError, "length", 1, 4);

class ReferenceError extends Error {}
__vela_native("defineProperty", ReferenceError.prototype, "name", "ReferenceError", 5);
__vela_native("defineProperty", ReferenceError.prototype, "message", "", 5);
__vela_native("defineProperty", ReferenceError, "length", 1, 4);

class SyntaxError extends Error {}
__vela_native("defineProperty", SyntaxError.prototype, "name", "SyntaxError", 5);
__vela_native("defineProperty", SyntaxError.prototype, "message", "", 5);
__vela_native("defineProperty", SyntaxError, "length", 1, 4);

class EvalError extends Error {}
__vela_native("defineProperty", EvalError.prototype, "name", "EvalError", 5);
__vela_native("defineProperty", EvalError.prototype, "message", "", 5);
__vela_native("defineProperty", EvalError, "length", 1, 4);

class URIError extends Error {}
__vela_native("defineProperty", URIError.prototype, "name", "URIError", 5);
__vela_native("defineProperty", URIError.prototype, "message", "", 5);
__vela_native("defineProperty", URIError, "length", 1, 4);

// Several errors at once, as `Promise.any` rejects with: `errors` an own, non-enumerable
// array of what `errors` iterates, made after `message`.
class AggregateError extends Error {
  declare errors: unknown[];
  constructor(errors: unknown, message?: unknown, ...rest: unknown[]) {
    super(message);
    installCause(this, rest[0]);
    __vela_native("defineProperty", this, "errors", iterableOf(errors), 5);
  }
}
__vela_native("defineProperty", AggregateError.prototype, "name", "AggregateError", 5);
__vela_native("defineProperty", AggregateError.prototype, "message", "", 5);

// One error thrown while another was on its way (`using` disposal): `error` the new one,
// `suppressed` the one before, own and not enumerable after `message`.
class SuppressedError extends Error {
  declare error: unknown;
  declare suppressed: unknown;
  constructor(error: unknown, suppressed: unknown, message?: unknown) {
    super(message);
    __vela_native("defineProperty", this, "error", error, 5);
    __vela_native("defineProperty", this, "suppressed", suppressed, 5);
  }
}
__vela_native("defineProperty", SuppressedError.prototype, "name", "SuppressedError", 5);
__vela_native("defineProperty", SuppressedError.prototype, "message", "", 5);

// `cause` from the options an error is made with: own, not enumerable, when they have one.
function installCause(error: object, options: unknown): void {
  if (((typeof options === "object" && options !== null) || typeof options === "function") && "cause" in (options as object)) {
    __vela_native("defineProperty", error, "cause", (options as { cause?: unknown }).cause, 5);
  }
}

// `Error("x")` is `new Error("x")`.
for (const ErrorClass of [Error, TypeError, RangeError, ReferenceError, SyntaxError, EvalError, URIError, AggregateError, SuppressedError]) {
  __vela_native("classCall", ErrorClass, 2);
}

// `new cls(...args)`, for the classes above when called without `new`.
function construct(cls: new (...args: unknown[]) => object, ...args: unknown[]): object {
  return new cls(...args);
}
