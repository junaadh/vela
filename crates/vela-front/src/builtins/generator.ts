// Generators: what generator functions and their objects inherit, and `next`, `return`
// and `throw` over the VM's suspended frames (see docs/async.md).
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// What a generator body yields: an iterator result it made, or (from `yield*`) the one
// the inner iterator gave. Its `return` gives `{ value, done: true }` too.
type GeneratorStep = IteratorResult<unknown>;

// %GeneratorPrototype%: every generator function's `prototype` inherits from it.
const GeneratorPrototype: object = __vela_native("createObject", IteratorBase.prototype);
// %GeneratorFunction.prototype%: what generator functions inherit from.
const GeneratorFunctionPrototype: object = __vela_native("createObject", Function.prototype);

// A generator function's generator, inheriting from its `prototype` (or, when that is not
// an object, %GeneratorPrototype%). Its frame suspends right after. A constant, as the
// compiler's helpers are: generator functions anywhere call it.
const newGenerator = (proto: unknown): object => {
  const isObject = proto !== null && (typeof proto === "object" || typeof proto === "function");
  return __vela_native("createObject", isObject ? (proto as object) : GeneratorPrototype);
};

// Resumes `generator` with `value`: mode 0 `next`, 1 `throw`, 2 `return`
// (GeneratorResume and GeneratorResumeAbrupt). The VM's `resume` runs a suspended
// generator itself and calls this for everything else.
const resumeGenerator = (generator: unknown, value: unknown, mode: number): GeneratorStep => {
  const method = mode === 0 ? "next" : mode === 1 ? "throw" : "return";
  let state: number | undefined = __vela_native("taskState", generator);
  if (state === undefined) {
    throw new TypeError(
      "Method [Generator].prototype." + method + " called on incompatible receiver " + describeReceiver(generator),
    );
  }
  if (state === 2) {
    throw new TypeError("Generator is already running");
  }
  if (state === 0 && mode !== 0) {
    // Ended before it started: its body never runs.
    __vela_native("taskEnd", generator);
    state = 3;
  }
  if (state === 3) {
    if (mode === 1) {
      throw value;
    }
    return { value: mode === 2 ? value : undefined, done: true };
  }
  return __vela_resume(generator, value, mode) as GeneratorStep;
};

// The methods, from an object literal for their names (`return` and `throw` are words).
const generatorMethods = {
  next(value: unknown): GeneratorStep {
    return __vela_resume(this, value, 0) as GeneratorStep;
  },
  return(value: unknown): GeneratorStep {
    return __vela_resume(this, value, 2) as GeneratorStep;
  },
  throw(exception: unknown): GeneratorStep {
    return __vela_resume(this, exception, 1) as GeneratorStep;
  },
};

// `GeneratorFunction`, which makes generator functions from source text: Vela compiles
// ahead of time and has no `eval`, so it refuses, as Node does with code generation
// from strings disallowed.
const GeneratorFunction = function GeneratorFunction(_source: unknown): never {
  throw new EvalError("Code generation from strings disallowed for this context");
};

__vela_native("defineProperty", GeneratorFunction, "prototype", GeneratorFunctionPrototype, 0);
__vela_native("defineProperty", GeneratorFunctionPrototype, "prototype", GeneratorPrototype, 4);
__vela_native("defineProperty", GeneratorFunctionPrototype, "constructor", GeneratorFunction, 4);
__vela_native("defineProperty", GeneratorFunctionPrototype, Symbol.toStringTag, "GeneratorFunction", 4);
__vela_native("defineProperty", GeneratorPrototype, "constructor", GeneratorFunctionPrototype, 4);
__vela_native("defineProperty", GeneratorPrototype, "next", generatorMethods.next, 5);
__vela_native("defineProperty", GeneratorPrototype, "return", generatorMethods.return, 5);
__vela_native("defineProperty", GeneratorPrototype, "throw", generatorMethods.throw, 5);
__vela_native("defineProperty", GeneratorPrototype, Symbol.toStringTag, "Generator", 4);
__vela_native("setIntrinsic", 14, GeneratorPrototype);
__vela_native("setIntrinsic", 15, GeneratorFunctionPrototype);
__vela_native("setIntrinsic", 16, resumeGenerator);

// `yield*`'s iterator: as `getIterator`, but failing as V8 does there
// (`number 5 is not iterable (cannot read property Symbol(Symbol.iterator))`).
const yieldIterator = (value: unknown): Iterator<unknown> => {
  const method = value === undefined || value === null ? undefined : (value as Properties)[Symbol.iterator];
  if (typeof method !== "function") {
    const kind = typeof value;
    const shown =
      value === undefined
        ? "undefined"
        : value === null
          ? "object null"
          : kind === "number" || kind === "boolean"
            ? kind + " " + shownText(value)
            : kind;
    throw new TypeError(shown + " is not iterable (cannot read property Symbol(Symbol.iterator))");
  }
  return getIterator(value);
};

// One step of `yield* ` over `iterator` (with its `next` method), for what the outer
// generator was resumed with: the inner iterator's result, which must be an object.
const delegateYield = (iterator: object, next: unknown, received: unknown, mode: number): object => {
  let result: unknown;
  if (mode === 0) {
    result = __vela_call(next, iterator, received);
  } else if (mode === 1) {
    const method = (iterator as Properties).throw;
    if (method === undefined || method === null) {
      // The protocol is broken: close the inner iterator, then fail.
      closeIterator(iterator);
      throw new TypeError("The iterator does not provide a 'throw' method.");
    }
    result = __vela_call(method, iterator, received);
  } else {
    const method = (iterator as Properties).return;
    if (method === undefined || method === null) {
      return { value: received, done: true };
    }
    result = __vela_call(method, iterator, received);
  }
  if (result === null || (typeof result !== "object" && typeof result !== "function")) {
    throw new TypeError("Iterator result " + shownText(result) + " is not an object");
  }
  return result;
};
