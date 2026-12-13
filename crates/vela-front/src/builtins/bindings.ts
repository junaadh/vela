// `internalBinding(name)`: what Node's library asks of the engine underneath it, for the
// bindings whose work is the engine's here (the types of values, error stacks). Node's
// C++ and V8 give them there; here the prelude does, from what it knows of its own
// objects. Bindings for the host's work (files, processes) are host functions in Rust
// that the built-ins import instead (`vela:node/*`). Only the prelude and the host's
// built-in sources see the name, as only Node's library sees Node's.
// Part of the prelude, after primordials.ts.

const internalBinding = (function makeInternalBinding(): (name: string) => object {
  const AsyncFunction = Reflect.getPrototypeOf(async function () {});
  const AsyncGeneratorFunction = Reflect.getPrototypeOf(async function* () {});
  const GeneratorFunction = Reflect.getPrototypeOf(function* () {});
  // V8 tells a function's kind from the function itself; Vela, so far, from the
  // prototype each kind is made with (`Object.setPrototypeOf` on one can fool it).
  const kindOf = (value: unknown): unknown => (typeof value === "function" ? Reflect.getPrototypeOf(value) : undefined);
  const bindings: Record<string, object> = {
    types: {
      isAsyncFunction: (value: unknown): boolean => {
        const kind = kindOf(value);
        return kind === AsyncFunction || kind === AsyncGeneratorFunction;
      },
      isGeneratorFunction: (value: unknown): boolean => {
        const kind = kindOf(value);
        return kind === GeneratorFunction || kind === AsyncGeneratorFunction;
      },
      isRegExp: (value: unknown): boolean => isRegExpObject(value),
      isDate: (value: unknown): boolean => isDateObject(value),
      isPromise: (value: unknown): boolean => __vela_native("isPromise", value),
      isNumberObject: (value: unknown): boolean => typeof primitiveOf(value) === "number",
      isStringObject: (value: unknown): boolean => typeof primitiveOf(value) === "string",
      isBooleanObject: (value: unknown): boolean => typeof primitiveOf(value) === "boolean",
      isBigIntObject: (value: unknown): boolean => typeof primitiveOf(value) === "bigint",
      isSymbolObject: (value: unknown): boolean => typeof primitiveOf(value) === "symbol",
      isBoxedPrimitive: (value: unknown): boolean => primitiveOf(value) !== undefined,
    },
    errors: {
      setPrepareStackTraceCallback,
    },
  };
  for (const name of Reflect.ownKeys(bindings)) {
    Object.freeze(bindings[name as string]);
  }
  return function internalBinding(name: string): object {
    const binding = bindings[name];
    if (binding === undefined || !Object.prototype.hasOwnProperty.call(bindings, name)) {
      throw new Error("No such binding: " + name);
    }
    return binding;
  };
})();
