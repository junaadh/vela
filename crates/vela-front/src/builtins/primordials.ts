// `primordials`: the built-ins as they are before any program runs, copied so that the
// built-in modules (`node:*`) and the prelude itself call them, not what a program may
// have put in their place (`Array.prototype.push = ...`). Only the prelude and the
// host's built-in sources see the name.
//
// From Node.js (lib/internal/per_context/primordials.js, v26.12.1), MIT:
// Copyright Node.js contributors. All rights reserved. See crates/vela-node/LICENSE.
// Changes for Vela: run once inside a function (its names would otherwise meet the
// prelude's own `Map`, `Set`, ...); `globalThis` is the prelude's `globalObject`; the
// globals Vela does not have yet are left out (`Proxy`, `Atomics`, `WeakRef`,
// `FinalizationRegistry`, `Iterator`, `escape`, `unescape`, and so the safe classes
// made from them); `eval` is not there at all.
// Part of the prelude, last: after intrinsics.ts, when every built-in is in place and
// literals have their prototypes.

// Node's code is JavaScript: what it copies (functions, classes, accessors) has no one
// type here, so they are `any`; the uses in the built-in modules are typed.
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type AnyFunction = any;
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Primordials = Record<string | symbol, any>;

const primordials: Primordials = (function makePrimordials(): Primordials {
  const primordials: Primordials = {};
  const globals = globalObject as Record<string, unknown>;

  const {
    defineProperty: ReflectDefineProperty,
    getOwnPropertyDescriptor: ReflectGetOwnPropertyDescriptor,
    ownKeys: ReflectOwnKeys,
  } = Reflect;

  // `uncurryThis` is equivalent to `func => Function.prototype.call.bind(func)`.
  // It is using `bind.bind(call)` to avoid using `Function.prototype.bind`
  // and `Function.prototype.call` after it may have been mutated by users.
  const { apply, bind, call } = Function.prototype;
  const uncurryThis = bind.bind(call) as (fn: AnyFunction) => AnyFunction;
  primordials.uncurryThis = uncurryThis;

  // `applyBind` is equivalent to `func => Function.prototype.apply.bind(func)`.
  // It is using `bind.bind(apply)` to avoid using `Function.prototype.bind`
  // and `Function.prototype.apply` after it may have been mutated by users.
  const applyBind = bind.bind(apply) as (fn: AnyFunction, self?: unknown) => AnyFunction;
  primordials.applyBind = applyBind;

  // Methods that accept a variable number of arguments, and thus it's useful to
  // also create `${prefix}${key}Apply`, which uses `Function.prototype.apply`,
  // instead of `Function.prototype.call`, and thus doesn't require iterator
  // destructuring.
  const varargsMethods = [
    // 'ArrayPrototypeConcat' is omitted, because it performs the spread
    // on its own for arrays and array-likes with a truthy
    // @@isConcatSpreadable symbol property.
    "ArrayOf",
    "ArrayPrototypePush",
    "ArrayPrototypeUnshift",
    // 'FunctionPrototypeCall' is omitted, since there's 'ReflectApply'
    // and 'FunctionPrototypeApply'.
    "MathHypot",
    "MathMax",
    "MathMin",
    "StringFromCharCode",
    "StringFromCodePoint",
    "StringPrototypeConcat",
    "TypedArrayOf",
  ];

  function getNewKey(key: string | symbol): string {
    return typeof key === "symbol"
      ? `Symbol${(key.description as string)[7].toUpperCase()}${(key.description as string).slice(8)}`
      : `${key[0].toUpperCase()}${key.slice(1)}`;
  }

  function copyAccessor(dest: Primordials, prefix: string, key: string, { enumerable, get, set }: PropertyDescriptor): void {
    ReflectDefineProperty(dest, `${prefix}Get${key}`, {
      __proto__: null,
      value: uncurryThis(get as AnyFunction),
      enumerable,
    } as PropertyDescriptor);
    if (set !== undefined) {
      ReflectDefineProperty(dest, `${prefix}Set${key}`, {
        __proto__: null,
        value: uncurryThis(set),
        enumerable,
      } as PropertyDescriptor);
    }
  }

  function copyPropsRenamed(src: object, dest: Primordials, prefix: string): void {
    for (const key of ReflectOwnKeys(src)) {
      const newKey = getNewKey(key);
      const desc = ReflectGetOwnPropertyDescriptor(src, key) as PropertyDescriptor;
      if ("get" in desc) {
        copyAccessor(dest, prefix, newKey, desc);
      } else {
        const name = `${prefix}${newKey}`;
        ReflectDefineProperty(dest, name, { __proto__: null, ...desc } as PropertyDescriptor);
        if (varargsMethods.includes(name)) {
          ReflectDefineProperty(dest, `${name}Apply`, {
            __proto__: null,
            // `src` is bound as the `this` so that the static `this` points
            // to the object it was defined on,
            // e.g.: `ArrayOfApply` gets a `this` of `Array`:
            value: applyBind(desc.value, src),
          } as PropertyDescriptor);
        }
      }
    }
  }

  function copyPropsRenamedBound(src: object, dest: Primordials, prefix: string): void {
    for (const key of ReflectOwnKeys(src)) {
      const newKey = getNewKey(key);
      const desc = ReflectGetOwnPropertyDescriptor(src, key) as PropertyDescriptor;
      if ("get" in desc) {
        copyAccessor(dest, prefix, newKey, desc);
      } else {
        const { value } = desc;
        if (typeof value === "function") {
          desc.value = value.bind(src);
        }

        const name = `${prefix}${newKey}`;
        ReflectDefineProperty(dest, name, { __proto__: null, ...desc } as PropertyDescriptor);
        if (varargsMethods.includes(name)) {
          ReflectDefineProperty(dest, `${name}Apply`, {
            __proto__: null,
            value: applyBind(value, src),
          } as PropertyDescriptor);
        }
      }
    }
  }

  function copyPrototype(src: object, dest: Primordials, prefix: string): void {
    for (const key of ReflectOwnKeys(src)) {
      const newKey = getNewKey(key);
      const desc = ReflectGetOwnPropertyDescriptor(src, key) as PropertyDescriptor;
      if ("get" in desc) {
        copyAccessor(dest, prefix, newKey, desc);
      } else {
        const { value } = desc;
        if (typeof value === "function") {
          desc.value = uncurryThis(value);
        }

        const name = `${prefix}${newKey}`;
        ReflectDefineProperty(dest, name, { __proto__: null, ...desc } as PropertyDescriptor);
        if (varargsMethods.includes(name)) {
          ReflectDefineProperty(dest, `${name}Apply`, {
            __proto__: null,
            value: applyBind(value),
          } as PropertyDescriptor);
        }
      }
    }
  }

  // Vela: the names below that Vela does not have yet are skipped.
  const present = (name: string): boolean => globals[name] !== undefined;

  // Create copies of configurable value properties of the global object
  ["Proxy", "globalThis"].forEach((name) => {
    primordials[name] = name === "globalThis" ? globalObject : globals[name];
  });

  // Create copies of URI handling functions
  ["decodeURI", "decodeURIComponent", "encodeURI", "encodeURIComponent"].filter(present).forEach((name) => {
    primordials[name] = globals[name];
  });

  // Create copies of the namespace objects
  ["Atomics", "JSON", "Math", "Proxy", "Reflect"].filter(present).forEach((name) => {
    copyPropsRenamed(globals[name] as object, primordials, name);
  });

  // Create copies of intrinsic objects
  [
    "AggregateError",
    "Array",
    "ArrayBuffer",
    "BigInt",
    "BigInt64Array",
    "BigUint64Array",
    "Boolean",
    "DataView",
    "Date",
    "Error",
    "EvalError",
    "FinalizationRegistry",
    "Float16Array",
    "Float32Array",
    "Float64Array",
    "Function",
    "Int16Array",
    "Int32Array",
    "Int8Array",
    "Iterator",
    "Map",
    "Number",
    "Object",
    "RangeError",
    "ReferenceError",
    "RegExp",
    "Set",
    "String",
    "Symbol",
    "SyntaxError",
    "TypeError",
    "URIError",
    "Uint16Array",
    "Uint32Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "WeakMap",
    "WeakRef",
    "WeakSet",
  ].filter(present).forEach((name) => {
    const original = globals[name] as AnyFunction;
    primordials[name] = original;
    copyPropsRenamed(original, primordials, name);
    copyPrototype(original.prototype, primordials, `${name}Prototype`);
  });

  // Create copies of intrinsic objects whose static methods require the
  // constructor to be passed as the receiver.
  [
    // Refs: https://tc39.es/ecma-262/#sec-promise.all
    "Promise",
  ].forEach((name) => {
    const original = globals[name] as AnyFunction;
    primordials[name] = original;
    copyPropsRenamedBound(original, primordials, name);
    copyPrototype(original.prototype, primordials, `${name}Prototype`);
  });

  // Create copies of abstract intrinsic objects that are not directly exposed
  // on the global object, and whose static methods require a valid subclass
  // constructor to be passed as the receiver.
  [
    // Refs: https://tc39.es/ecma262/#sec-%typedarray%-intrinsic-object
    { name: "TypedArray", original: Reflect.getPrototypeOf(Uint8Array) as AnyFunction },
  ].forEach(({ name, original }) => {
    primordials[name] = original;
    copyPrototype(original, primordials, name);
    copyPrototype(original.prototype, primordials, `${name}Prototype`);
  });

  // Create copies of abstract intrinsic prototypes that are not directly exposed
  // on the global object and which do not have corresponding constructors.
  // Vela: each made by a function, and left out when what it needs is not there.
  [
    {
      name: "ArrayIteratorPrototype",
      original: () => Reflect.getPrototypeOf((Array.prototype as AnyFunction)[Symbol.iterator]()),
    },
    {
      name: "AsyncFunctionPrototype",
      original: () => Reflect.getPrototypeOf(async function () {}),
    },
    {
      name: "AsyncGeneratorFunctionPrototype",
      original: () => Reflect.getPrototypeOf(async function* () {}),
    },
    {
      name: "AsyncIteratorPrototype",
      original: () => Reflect.getPrototypeOf((Reflect.getPrototypeOf(async function* () {}) as AnyFunction).prototype),
    },
    {
      name: "GeneratorFunctionPrototype",
      original: () => Reflect.getPrototypeOf(function* () {}),
    },
    {
      name: "IteratorHelperPrototype",
      original: () => primordials.IteratorPrototypeDrop && Reflect.getPrototypeOf(primordials.IteratorPrototypeDrop({ __proto__: null }, null)),
    },
    {
      name: "MapIteratorPrototype",
      original: () => Reflect.getPrototypeOf(new primordials.Map()[Symbol.iterator]()),
    },
    {
      name: "RegExpStringIteratorPrototype",
      original: () => Reflect.getPrototypeOf(primordials.RegExp.prototype[Symbol.matchAll]()),
    },
    {
      name: "SetIteratorPrototype",
      original: () => Reflect.getPrototypeOf(new primordials.Set()[Symbol.iterator]()),
    },
    {
      name: "StringIteratorPrototype",
      original: () => Reflect.getPrototypeOf((String.prototype as AnyFunction)[Symbol.iterator]()),
    },
    {
      name: "WrapForValidIteratorPrototype",
      original: () => primordials.IteratorFrom && Reflect.getPrototypeOf(primordials.IteratorFrom({ __proto__: null })),
    },
  ].forEach(({ name, original: make }) => {
    const original = make() as object | null | undefined;
    if (original === undefined || original === null) {
      return;
    }
    primordials[name] = original;
    copyPrototype(original, primordials, name);
  });

  const {
    Array: ArrayConstructor,
    ArrayPrototypeForEach,
    ArrayPrototypeMap,
    ArrayPrototypePushApply,
    ArrayPrototypeSlice,
    FunctionPrototypeCall,
    Map,
    ObjectDefineProperties,
    ObjectDefineProperty,
    ObjectFreeze,
    ObjectSetPrototypeOf,
    Promise,
    PromisePrototypeThen,
    PromiseResolve,
    ReflectApply,
    ReflectConstruct,
    ReflectGet,
    ReflectSet,
    RegExp,
    RegExpPrototype,
    RegExpPrototypeExec,
    RegExpPrototypeGetDotAll,
    RegExpPrototypeGetFlags,
    RegExpPrototypeGetGlobal,
    RegExpPrototypeGetHasIndices,
    RegExpPrototypeGetIgnoreCase,
    RegExpPrototypeGetMultiline,
    RegExpPrototypeGetSource,
    RegExpPrototypeGetSticky,
    RegExpPrototypeGetUnicode,
    Set,
    SymbolIterator,
    SymbolMatch,
    SymbolMatchAll,
    SymbolReplace,
    SymbolSearch,
    SymbolSpecies,
    SymbolSplit,
    WeakMap,
    WeakSet,
  } = primordials;

  /**
   * Creates a class that can be safely iterated over.
   *
   * Because these functions are used by `makeSafe`, which is exposed on the
   * `primordials` object, it's important to use const references to the
   * primordials that they use.
   */
  const createSafeIterator = (factory: AnyFunction, next: AnyFunction) => {
    class SafeIterator {
      _iterator: unknown;
      constructor(iterable: unknown) {
        this._iterator = factory(iterable);
      }
      next() {
        return next(this._iterator);
      }
      [SymbolIterator]() {
        return this;
      }
    }
    ObjectSetPrototypeOf(SafeIterator.prototype, null);
    ObjectFreeze(SafeIterator.prototype);
    ObjectFreeze(SafeIterator);
    return SafeIterator;
  };

  primordials.SafeArrayIterator = createSafeIterator(
    primordials.ArrayPrototypeSymbolIterator,
    primordials.ArrayIteratorPrototypeNext,
  );
  primordials.SafeStringIterator = createSafeIterator(
    primordials.StringPrototypeSymbolIterator,
    primordials.StringIteratorPrototypeNext,
  );

  const copyProps = (src: object, dest: object) => {
    ArrayPrototypeForEach(ReflectOwnKeys(src), (key: string | symbol) => {
      if (!ReflectGetOwnPropertyDescriptor(dest, key)) {
        ReflectDefineProperty(
          dest,
          key,
          { __proto__: null, ...ReflectGetOwnPropertyDescriptor(src, key) } as PropertyDescriptor);
      }
    });
  };

  const makeSafe = (unsafe: AnyFunction, safe: AnyFunction, next?: AnyFunction): AnyFunction => {
    if (next) {
      const dummy = new (unsafe as unknown as new () => object)();
      ArrayPrototypeForEach(ReflectOwnKeys(unsafe.prototype), (key: string | symbol) => {
        if (!ReflectGetOwnPropertyDescriptor(safe.prototype, key)) {
          const desc = ReflectGetOwnPropertyDescriptor(unsafe.prototype, key) as PropertyDescriptor;
          if (
            typeof desc.value === "function" &&
            desc.value.length === 0 &&
            FunctionPrototypeCall(desc.value, dummy)?.next === next
          ) {
            const createIterator = uncurryThis(desc.value);
            const SafeIterator = createSafeIterator(createIterator, next);
            desc.value = function (this: unknown) {
              return new SafeIterator(this);
            };
          }
          ReflectDefineProperty(safe.prototype, key, { __proto__: null, ...desc } as PropertyDescriptor);
        }
      });
    } else {
      copyProps(unsafe.prototype, safe.prototype);
    }
    copyProps(unsafe, safe);

    ObjectSetPrototypeOf(safe.prototype, null);
    ObjectFreeze(safe.prototype);
    ObjectFreeze(safe);
    return safe;
  };
  primordials.makeSafe = makeSafe;

  // Subclass the constructors because we need to use their prototype
  // methods later.
  primordials.SafeMap = makeSafe(
    Map,
    class SafeMap extends Map {},
    primordials.MapIteratorPrototypeNext,
  );
  primordials.SafeWeakMap = makeSafe(
    WeakMap,
    class SafeWeakMap extends WeakMap {},
  );

  primordials.SafeSet = makeSafe(
    Set,
    class SafeSet extends Set {},
    primordials.SetIteratorPrototypeNext,
  );
  primordials.SafeWeakSet = makeSafe(
    WeakSet,
    class SafeWeakSet extends WeakSet {},
  );

  const SafePromise = makeSafe(
    Promise,
    class SafePromise extends Promise {},
  );

  /**
   * Attaches a callback that is invoked when the Promise is settled (fulfilled or
   * rejected). The resolved value cannot be modified from the callback.
   * Prefer using async functions when possible.
   */
  primordials.SafePromisePrototypeFinally = (thisPromise: unknown, onFinally: AnyFunction | undefined | null) =>
    // Wrapping on a new Promise is necessary to not expose the SafePromise
    // prototype to user-land.
    new Promise((a: AnyFunction, b: AnyFunction) =>
      new SafePromise((a: AnyFunction, b: AnyFunction) => PromisePrototypeThen(thisPromise, a, b))
        .finally(onFinally)
        .then(a, b),
    );

  const arrayToSafePromiseIterable = (promises: unknown[], mapFn?: AnyFunction | null) =>
    new primordials.SafeArrayIterator(
      ArrayPrototypeMap(
        promises,
        (promise: unknown, i: number) =>
          new SafePromise((a: AnyFunction, b: AnyFunction) => PromisePrototypeThen(mapFn == null ? promise : mapFn(promise, i), a, b)),
      ),
    );

  primordials.SafePromiseAll = (promises: unknown[], mapFn?: AnyFunction | null) =>
    // Wrapping on a new Promise is necessary to not expose the SafePromise
    // prototype to user-land.
    new Promise((a: AnyFunction, b: AnyFunction) =>
      SafePromise.all(arrayToSafePromiseIterable(promises, mapFn)).then(a, b),
    );

  /**
   * Should only be used for internal functions, this would produce similar
   * results as `Promise.all` but without prototype pollution, and the return
   * value is not a genuine Array but an array-like object.
   */
  primordials.SafePromiseAllReturnArrayLike = (promises: ArrayLike<unknown>, mapFn?: AnyFunction | null) =>
    new Promise((resolve: AnyFunction, reject: AnyFunction) => {
      const { length } = promises;

      const returnVal = ArrayConstructor(length);
      ObjectSetPrototypeOf(returnVal, null);
      if (length === 0) resolve(returnVal);

      let pendingPromises = length;
      for (let i = 0; i < length; i++) {
        const promise = mapFn != null ? mapFn(promises[i], i) : promises[i];
        PromisePrototypeThen(PromiseResolve(promise), (result: unknown) => {
          returnVal[i] = result;
          if (--pendingPromises === 0) resolve(returnVal);
        }, reject);
      }
    });

  /**
   * Should only be used when we only care about waiting for all the promises to
   * resolve, not what value they resolve to.
   */
  primordials.SafePromiseAllReturnVoid = (promises: ArrayLike<unknown>, mapFn?: AnyFunction | null) =>
    new Promise((resolve: AnyFunction, reject: AnyFunction) => {
      let pendingPromises = promises.length;
      if (pendingPromises === 0) resolve();
      const onFulfilled = () => {
        if (--pendingPromises === 0) {
          resolve();
        }
      };
      for (let i = 0; i < promises.length; i++) {
        const promise = mapFn != null ? mapFn(promises[i], i) : promises[i];
        PromisePrototypeThen(PromiseResolve(promise), onFulfilled, reject);
      }
    });

  primordials.SafePromiseAllSettled = (promises: unknown[], mapFn?: AnyFunction | null) =>
    // Wrapping on a new Promise is necessary to not expose the SafePromise
    // prototype to user-land.
    new Promise((a: AnyFunction, b: AnyFunction) =>
      SafePromise.allSettled(arrayToSafePromiseIterable(promises, mapFn)).then(a, b),
    );

  /**
   * Should only be used when we only care about waiting for all the promises to
   * settle, not what value they resolve or reject to.
   */
  primordials.SafePromiseAllSettledReturnVoid = (promises: ArrayLike<unknown>, mapFn?: AnyFunction | null) =>
    new Promise((resolve: AnyFunction) => {
      let pendingPromises = promises.length;
      if (pendingPromises === 0) resolve();
      const onSettle = () => {
        if (--pendingPromises === 0) resolve();
      };
      for (let i = 0; i < promises.length; i++) {
        const promise = mapFn != null ? mapFn(promises[i], i) : promises[i];
        PromisePrototypeThen(PromiseResolve(promise), onSettle, onSettle);
      }
    });

  primordials.SafePromiseAny = (promises: unknown[], mapFn?: AnyFunction | null) =>
    // Wrapping on a new Promise is necessary to not expose the SafePromise
    // prototype to user-land.
    new Promise((a: AnyFunction, b: AnyFunction) =>
      SafePromise.any(arrayToSafePromiseIterable(promises, mapFn)).then(a, b),
    );

  primordials.SafePromiseRace = (promises: unknown[], mapFn?: AnyFunction | null) =>
    // Wrapping on a new Promise is necessary to not expose the SafePromise
    // prototype to user-land.
    new Promise((a: AnyFunction, b: AnyFunction) =>
      SafePromise.race(arrayToSafePromiseIterable(promises, mapFn)).then(a, b),
    );

  const {
    exec: OriginalRegExpPrototypeExec,
    [SymbolMatch]: OriginalRegExpPrototypeSymbolMatch,
    [SymbolMatchAll]: OriginalRegExpPrototypeSymbolMatchAll,
    [SymbolReplace]: OriginalRegExpPrototypeSymbolReplace,
    [SymbolSearch]: OriginalRegExpPrototypeSymbolSearch,
    [SymbolSplit]: OriginalRegExpPrototypeSymbolSplit,
  } = RegExpPrototype;

  class RegExpLikeForStringSplitting {
    #regex: object;
    constructor(...args: unknown[]) {
      this.#regex = ReflectConstruct(RegExp, args);
    }

    get lastIndex() {
      return ReflectGet(this.#regex, "lastIndex");
    }
    set lastIndex(value) {
      ReflectSet(this.#regex, "lastIndex", value);
    }

    exec(...args: unknown[]) {
      return ReflectApply(OriginalRegExpPrototypeExec, this.#regex, args);
    }
  }
  ObjectSetPrototypeOf(RegExpLikeForStringSplitting.prototype, null);

  primordials.hardenRegExp = function hardenRegExp(pattern: RegExp): RegExp {
    ObjectDefineProperties(pattern, {
      [SymbolMatch]: {
        __proto__: null,
        configurable: true,
        value: OriginalRegExpPrototypeSymbolMatch,
      },
      [SymbolMatchAll]: {
        __proto__: null,
        configurable: true,
        value: OriginalRegExpPrototypeSymbolMatchAll,
      },
      [SymbolReplace]: {
        __proto__: null,
        configurable: true,
        value: OriginalRegExpPrototypeSymbolReplace,
      },
      [SymbolSearch]: {
        __proto__: null,
        configurable: true,
        value: OriginalRegExpPrototypeSymbolSearch,
      },
      [SymbolSplit]: {
        __proto__: null,
        configurable: true,
        value: OriginalRegExpPrototypeSymbolSplit,
      },
      constructor: {
        __proto__: null,
        configurable: true,
        value: {
          [SymbolSpecies]: RegExpLikeForStringSplitting,
        },
      },
      dotAll: {
        __proto__: null,
        configurable: true,
        value: RegExpPrototypeGetDotAll(pattern),
      },
      exec: {
        __proto__: null,
        configurable: true,
        value: OriginalRegExpPrototypeExec,
      },
      global: {
        __proto__: null,
        configurable: true,
        value: RegExpPrototypeGetGlobal(pattern),
      },
      hasIndices: {
        __proto__: null,
        configurable: true,
        value: RegExpPrototypeGetHasIndices(pattern),
      },
      ignoreCase: {
        __proto__: null,
        configurable: true,
        value: RegExpPrototypeGetIgnoreCase(pattern),
      },
      multiline: {
        __proto__: null,
        configurable: true,
        value: RegExpPrototypeGetMultiline(pattern),
      },
      source: {
        __proto__: null,
        configurable: true,
        value: RegExpPrototypeGetSource(pattern),
      },
      sticky: {
        __proto__: null,
        configurable: true,
        value: RegExpPrototypeGetSticky(pattern),
      },
      unicode: {
        __proto__: null,
        configurable: true,
        value: RegExpPrototypeGetUnicode(pattern),
      },
    });
    ObjectDefineProperty(pattern, "flags", {
      __proto__: null,
      configurable: true,
      value: RegExpPrototypeGetFlags(pattern),
    });
    return pattern;
  };

  primordials.SafeStringPrototypeSearch = (str: string, regexp: RegExp): number => {
    regexp.lastIndex = 0;
    const match = RegExpPrototypeExec(regexp, str);
    return match ? match.index : -1;
  };

  /**
   * Variadic functions with lots of arguments will cause stack overflow errors.
   * Use this function when `items` can be arbitrarily large, this function splits
   * it into chunks of size 2**16 making stack overflow less likely.
   */
  primordials.SafeArrayPrototypePushApply = (arr: unknown[], items: unknown[]): number => {
    let end = 0x10000;
    if (end < items.length) {
      let start = 0;
      do {
        ArrayPrototypePushApply(arr, ArrayPrototypeSlice(items, start, start = end));
        end += 0x10000;
      } while (end < items.length);
      items = ArrayPrototypeSlice(items, start);
    }
    return ArrayPrototypePushApply(arr, items);
  };

  ObjectSetPrototypeOf(primordials, null);
  ObjectFreeze(primordials);
  return primordials;
})();
