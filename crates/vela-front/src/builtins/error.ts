// `Error` and its subclasses.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

class Error {
  declare stack: string;
  declare message: string;
  constructor(message?: unknown) {
    // Own, but not enumerable, and `stack` before `message`, as V8 makes them.
    __vela_native("defineProperty", this, "stack", "", 5);
    if (message !== undefined) {
      __vela_native("defineProperty", this, "message", "" + message, 5);
    }
    // Where the error was made: the frames below the constructors.
    this.stack = describe(this) + __vela_stack();
  }
  toString(): string {
    return describe(this);
  }
}
__vela_native("defineProperty", Error.prototype, "name", "Error", 5);
__vela_native("defineProperty", Error.prototype, "message", "", 5);

class TypeError extends Error {}
__vela_native("defineProperty", TypeError.prototype, "name", "TypeError", 5);

class RangeError extends Error {}
__vela_native("defineProperty", RangeError.prototype, "name", "RangeError", 5);

class ReferenceError extends Error {}
__vela_native("defineProperty", ReferenceError.prototype, "name", "ReferenceError", 5);

class SyntaxError extends Error {}
__vela_native("defineProperty", SyntaxError.prototype, "name", "SyntaxError", 5);

class EvalError extends Error {}
__vela_native("defineProperty", EvalError.prototype, "name", "EvalError", 5);

class URIError extends Error {}
__vela_native("defineProperty", URIError.prototype, "name", "URIError", 5);

// Several errors at once, as `Promise.any` rejects with: `errors` an own, non-enumerable
// array of what `errors` iterates, made after `message`.
class AggregateError extends Error {
  declare errors: unknown[];
  constructor(errors: unknown, message?: unknown) {
    super(message);
    __vela_native("defineProperty", this, "errors", iterableOf(errors), 5);
  }
}
__vela_native("defineProperty", AggregateError.prototype, "name", "AggregateError", 5);

// `Error("x")` is `new Error("x")`.
for (const ErrorClass of [Error, TypeError, RangeError, ReferenceError, SyntaxError, EvalError, URIError, AggregateError]) {
  __vela_native("classCall", ErrorClass, 2);
}

// `new cls(...args)`, for the classes above when called without `new`.
function construct(cls: new (...args: unknown[]) => object, ...args: unknown[]): object {
  return new cls(...args);
}
