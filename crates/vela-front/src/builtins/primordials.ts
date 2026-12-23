// `primordials`: the built-ins as they are before any program runs, copied so that the
// built-in modules (`node:*`) call them, not what a program may have put in their place
// (`Array.prototype.push = ...`). Only the prelude and the host's built-in sources see
// them.
//
// From Node.js (lib/internal/per_context/primordials.js, v26.12.1), MIT:
// Copyright Node.js contributors. All rights reserved. See crates/vela-node/LICENSE.
// Changes for Vela:
// - Lazy, as JavaScriptCore makes its built-ins: Node copies every built-in when it
//   starts (about 1,500 bound functions). Vela records the originals then (each
//   source's own properties, read by one `ownSnapshot` native call; no binding) and makes a copy the first time a
//   built-in module asks for it by name (`lazyPrimordial`). Vela's compiler turns a
//   built-in module's `const { ArrayPrototypeMap } = primordials` into such a request;
//   any other use of `primordials` gets them all (`allPrimordials`). A name means what
//   Node's eager copy makes it mean: where two copies give it, the later one.
// - `globalThis` is the prelude's `globalObject`; the globals Vela does not have yet are
//   left out (`Proxy`, `Atomics`,
//   `escape`, `unescape`, and so the safe classes made from them); `eval` is not there.
// Part of the prelude, last: after intrinsics.ts, when every built-in is in place and
// literals have their prototypes.

// Node's code is JavaScript: what it copies (functions, classes, accessors) has no one
// type here, so they are `any`; the uses in the built-in modules are typed.
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type AnyFunction = any;
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Primordials = Record<string | symbol, any>;

const { lazyPrimordial, allPrimordials } = (function makePrimordials(): {
  lazyPrimordial: (name: string) => AnyFunction;
  allPrimordials: () => Primordials;
} {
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

  // `applyBind` is equivalent to `func => Function.prototype.apply.bind(func)`.
  // It is using `bind.bind(apply)` to avoid using `Function.prototype.bind`
  // and `Function.prototype.apply` after it may have been mutated by users.
  const applyBind = bind.bind(apply) as (fn: AnyFunction, self?: unknown) => AnyFunction;

  // Vela: what the lazy copies are made with, taken before any program runs, and called
  // with `__vela_call` (one call, where an uncurried function is two).
  const slice = String.prototype.slice;
  const ObjectFreeze = Object.freeze;
  const symbolDescription = (Reflect.getOwnPropertyDescriptor(Symbol.prototype, "description") as PropertyDescriptor)
    .get as AnyFunction;
  // Vela: a copy as `uncurryThis` makes it, in one function: `bind.bind(call)(fn)` is a
  // bound `call`, two calls deep, and slow to make. Named and sized as that one is.
  function uncurry(fn: AnyFunction): AnyFunction {
    const uncurried = (self: unknown, ...args: unknown[]): unknown => __vela_call(fn, self, ...args);
    __vela_native("defineProperty", uncurried, "length", 1, 4);
    __vela_native("defineProperty", uncurried, "name", "bound call", 4);
    return uncurried;
  }
  function bindTo(fn: AnyFunction, self: unknown): AnyFunction {
    return __vela_call(bind, fn, self);
  }
  // A record keyed by name, with no prototype a program could add names to.
  const record = <T>(): Record<string, T> => __vela_native("createObject", null) as Record<string, T>;

  // Methods that accept a variable number of arguments, and thus it's useful to
  // also create `${prefix}${key}Apply`, which uses `Function.prototype.apply`,
  // instead of `Function.prototype.call`, and thus doesn't require iterator
  // destructuring.
  const varargsMethods = record<boolean>();
  for (const name of [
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
  ]) {
    varargsMethods[name] = true;
  }

  function getNewKey(key: string | symbol): string {
    if (typeof key === "symbol") {
      const description = __vela_call(symbolDescription, key) as string;
      return "Symbol" + __vela_native("toUpperCase", description[7]) + __vela_call(slice, description, 8);
    }
    return __vela_native("toUpperCase", key[0]) + __vela_call(slice, key, 1);
  }

  // How Node copies a source: `copyPropsRenamed` (its values as they are),
  // `copyPropsRenamedBound` (functions bound to the source) or `copyPrototype`
  // (functions uncurried).
  const RENAMED = 0;
  const BOUND = 1;
  const PROTOTYPE = 2;

  // What a copy is of: a property's value, its getter or setter, or its `apply` form.
  const VALUE = 0;
  const GETTER = 1;
  const SETTER = 2;
  const APPLY = 3;
  // The accessor bit of a property's flags (see `propertyFlags`).
  const ACCESSOR = 8;

  // A source Node copies under `prefix`: its own properties, as they were before any
  // program ran, and the names of their copies once one was asked for (each a property
  // index times 4 plus what the copy is of).
  interface Group {
    prefix: string;
    mode: number;
    source: object;
    // The source's own properties when the group was made: (key, flags, value) triples
    // from `ownSnapshot`, an accessor's value its [getter, setter] pair.
    snapshot: unknown[];
    order: number;
    names: Record<string, number> | undefined;
  }

  const groups: Group[] = [];
  const byPrefix = record<Group[]>();
  // What Node sets by name (`primordials[name] = ...`), each with its place in Node's order.
  const direct = record<unknown>();
  const directOrder = record<number>();
  let order = 0;

  function setDirect(name: string, value: unknown): void {
    direct[name] = value;
    directOrder[name] = order++;
  }

  function addGroup(source: object, prefix: string, mode: number): void {
    const snapshot = __vela_native("ownSnapshot", source);
    const group: Group = { prefix, mode, source, snapshot, order: order++, names: undefined };
    groups[groups.length] = group;
    const list = byPrefix[prefix];
    if (list === undefined) {
      byPrefix[prefix] = [group];
    } else {
      list[list.length] = group;
    }
  }

  // The names a group's copies have, as Node's copy functions name them: a later
  // property's copy replaces an earlier one's of the same name.
  function namesOf(group: Group): Record<string, number> {
    if (group.names !== undefined) {
      return group.names;
    }
    const names = record<number>();
    const { prefix, snapshot } = group;
    for (let i = 0; i * 3 < snapshot.length; i++) {
      const newKey = getNewKey(snapshot[i * 3] as string | symbol);
      if (((snapshot[i * 3 + 1] as number) & ACCESSOR) !== 0) {
        names[prefix + "Get" + newKey] = i * 4 + GETTER;
        if ((snapshot[i * 3 + 2] as unknown[])[1] !== undefined) {
          names[prefix + "Set" + newKey] = i * 4 + SETTER;
        }
      } else {
        const name = prefix + newKey;
        names[name] = i * 4 + VALUE;
        if (varargsMethods[name] === true) {
          names[name + "Apply"] = i * 4 + APPLY;
        }
      }
    }
    group.names = names;
    return names;
  }

  // The copy `code` (from `namesOf`) names.
  function make(group: Group, code: number): unknown {
    const at = ((code - (code % 4)) / 4) * 3 + 2;
    const what = code % 4;
    if (what === GETTER) {
      return uncurry((group.snapshot[at] as AnyFunction[])[0]);
    }
    if (what === SETTER) {
      return uncurry((group.snapshot[at] as AnyFunction[])[1]);
    }
    const value = group.snapshot[at];
    if (what === APPLY) {
      // `source` is bound as the `this` so that the static `this` points
      // to the object it was defined on,
      // e.g.: `ArrayOfApply` gets a `this` of `Array`:
      return group.mode === PROTOTYPE ? applyBind(value) : applyBind(value, group.source);
    }
    if (typeof value !== "function" || group.mode === RENAMED) {
      return value;
    }
    return group.mode === BOUND ? bindTo(value, group.source) : uncurry(value);
  }

  // Vela: the names below that Vela does not have yet are skipped.
  const present = (name: string): boolean => globals[name] !== undefined;

  setDirect("uncurryThis", uncurryThis);
  setDirect("applyBind", applyBind);

  // Create copies of configurable value properties of the global object
  setDirect("Proxy", globals.Proxy);
  setDirect("globalThis", globalObject);

  // Create copies of URI handling functions
  for (const name of ["decodeURI", "decodeURIComponent", "encodeURI", "encodeURIComponent"]) {
    if (present(name)) {
      setDirect(name, globals[name]);
    }
  }

  // Create copies of the namespace objects
  for (const name of ["Atomics", "JSON", "Math", "Proxy", "Reflect"]) {
    if (present(name)) {
      addGroup(globals[name] as object, name, RENAMED);
    }
  }

  // Create copies of intrinsic objects
  for (const name of [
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
    "SharedArrayBuffer",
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
  ]) {
    if (present(name)) {
      const original = globals[name] as AnyFunction;
      setDirect(name, original);
      addGroup(original, name, RENAMED);
      addGroup(original.prototype, name + "Prototype", PROTOTYPE);
    }
  }

  // Create copies of intrinsic objects whose static methods require the
  // constructor to be passed as the receiver.
  // Refs: https://tc39.es/ecma-262/#sec-promise.all
  setDirect("Promise", Promise);
  addGroup(Promise, "Promise", BOUND);
  addGroup(Promise.prototype, "PromisePrototype", PROTOTYPE);

  // Create copies of abstract intrinsic objects that are not directly exposed
  // on the global object, and whose static methods require a valid subclass
  // constructor to be passed as the receiver.
  // Refs: https://tc39.es/ecma262/#sec-%typedarray%-intrinsic-object
  const TypedArray = Reflect.getPrototypeOf(Uint8Array) as AnyFunction;
  setDirect("TypedArray", TypedArray);
  addGroup(TypedArray, "TypedArray", PROTOTYPE);
  addGroup(TypedArray.prototype, "TypedArrayPrototype", PROTOTYPE);

  // Create copies of abstract intrinsic prototypes that are not directly exposed
  // on the global object and which do not have corresponding constructors.
  // Vela: each made by a function, and left out when what it needs is not there
  // (`IteratorHelperPrototype` and `WrapForValidIteratorPrototype` need `Iterator`).
  const abstractPrototypes: [string, () => unknown][] = [
    ["ArrayIteratorPrototype", () => Reflect.getPrototypeOf((Array.prototype as AnyFunction)[Symbol.iterator]())],
    ["AsyncFunctionPrototype", () => Reflect.getPrototypeOf(async function () {})],
    ["AsyncGeneratorFunctionPrototype", () => Reflect.getPrototypeOf(async function* () {})],
    [
      "AsyncIteratorPrototype",
      () => Reflect.getPrototypeOf((Reflect.getPrototypeOf(async function* () {}) as AnyFunction).prototype),
    ],
    ["GeneratorFunctionPrototype", () => Reflect.getPrototypeOf(function* () {})],
    // Vela: %IteratorPrototype%, which Node copies as `Iterator.prototype`; without the
    // `Iterator` global, from an array iterator's prototype chain.
    [
      "IteratorPrototype",
      () =>
        present("Iterator")
          ? (globals.Iterator as AnyFunction).prototype
          : Reflect.getPrototypeOf(Reflect.getPrototypeOf((Array.prototype as AnyFunction)[Symbol.iterator]()) as object),
    ],
    [
      "IteratorHelperPrototype",
      () =>
        present("Iterator")
          ? Reflect.getPrototypeOf((globals.Iterator as AnyFunction).prototype.drop.call({ next: () => ({ done: true }) }, 0))
          : undefined,
    ],
    ["MapIteratorPrototype", () => Reflect.getPrototypeOf((new Map() as AnyFunction)[Symbol.iterator]())],
    ["RegExpStringIteratorPrototype", () => Reflect.getPrototypeOf((RegExp.prototype as AnyFunction)[Symbol.matchAll]())],
    ["SetIteratorPrototype", () => Reflect.getPrototypeOf((new Set() as AnyFunction)[Symbol.iterator]())],
    ["StringIteratorPrototype", () => Reflect.getPrototypeOf((String.prototype as AnyFunction)[Symbol.iterator]())],
    [
      "WrapForValidIteratorPrototype",
      () => (present("Iterator") ? Reflect.getPrototypeOf((globals.Iterator as AnyFunction).from({ next() {} })) : undefined),
    ],
  ];
  for (const [name, makePrototype] of abstractPrototypes) {
    const original = makePrototype() as object | null | undefined;
    if (original !== undefined && original !== null) {
      setDirect(name, original);
      addGroup(original, name, PROTOTYPE);
    }
  }

  // The copies made so far, by name.
  const made = record<unknown>();
  const madeAny = record<boolean>();
  // The safe classes and helpers Node makes from the copies, made together the first
  // time one is asked for.
  let tail: Primordials | undefined;
  const tailOrder = order++;
  const TAIL_NAMES = [
    "SafeArrayIterator",
    "SafeStringIterator",
    "makeSafe",
    "SafeMap",
    "SafeWeakMap",
    "SafeSet",
    "SafeWeakSet",
    "SafeFinalizationRegistry",
    "SafeWeakRef",
    "SafePromisePrototypeFinally",
    "SafePromiseAll",
    "SafePromiseAllReturnArrayLike",
    "SafePromiseAllReturnVoid",
    "SafePromiseAllSettled",
    "SafePromiseAllSettledReturnVoid",
    "SafePromiseAny",
    "SafePromiseRace",
    "hardenRegExp",
    "SafeStringPrototypeSearch",
    "SafeArrayPrototypePushApply",
  ];
  const tailNames = record<boolean>();
  for (const name of TAIL_NAMES) {
    tailNames[name] = true;
  }

  // The copy Node's `primordials` has under `name`; `undefined` for a name it has not.
  function lazyPrimordial(name: string): AnyFunction {
    if (madeAny[name] === true) {
      return made[name];
    }
    let value: unknown = undefined;
    let best = -1;
    if (tailNames[name] === true) {
      best = tailOrder;
      value = makeTail()[name];
    }
    if (best < 0 && name in direct) {
      best = directOrder[name];
      value = direct[name];
    }
    // The groups whose prefix `name` starts with: a copy's name is its prefix, then a
    // key whose first character was upper-cased (or has no case).
    let group: Group | undefined;
    let code = -1;
    for (let end = 1; end < name.length; end++) {
      const c: number = __vela_native("charCodeAt", name, end);
      if (c >= 97 && c <= 122) {
        continue;
      }
      const list = byPrefix[__vela_call(slice, name, 0, end) as string];
      if (list === undefined) {
        continue;
      }
      for (let i = 0; i < list.length; i++) {
        const candidate = list[i];
        const found = namesOf(candidate)[name];
        if (found !== undefined && candidate.order > best) {
          best = candidate.order;
          group = candidate;
          code = found;
        }
      }
    }
    if (group !== undefined) {
      value = make(group, code);
    }
    made[name] = value;
    madeAny[name] = true;
    return value;
  }

  // Every copy, as Node's frozen `primordials` object has them.
  let all: Primordials | undefined;
  function allPrimordials(): Primordials {
    if (all !== undefined) {
      return all;
    }
    const object = record<unknown>() as Primordials;
    for (const name in direct) {
      object[name] = lazyPrimordial(name);
    }
    for (let i = 0; i < groups.length; i++) {
      for (const name in namesOf(groups[i])) {
        object[name] = lazyPrimordial(name);
      }
    }
    for (let i = 0; i < TAIL_NAMES.length; i++) {
      object[TAIL_NAMES[i]] = lazyPrimordial(TAIL_NAMES[i]);
    }
    all = ObjectFreeze(object);
    return all;
  }

  function makeTail(): Primordials {
    if (tail !== undefined) {
      return tail;
    }
    const made: Primordials = record<unknown>() as Primordials;
    tail = made;
  const ArrayConstructor = lazyPrimordial("Array");
  const ArrayPrototypeForEach = lazyPrimordial("ArrayPrototypeForEach");
  const ArrayPrototypeMap = lazyPrimordial("ArrayPrototypeMap");
  const ArrayPrototypePushApply = lazyPrimordial("ArrayPrototypePushApply");
  const ArrayPrototypeSlice = lazyPrimordial("ArrayPrototypeSlice");
  const FunctionPrototypeCall = lazyPrimordial("FunctionPrototypeCall");
  const Map = lazyPrimordial("Map");
  const ObjectDefineProperties = lazyPrimordial("ObjectDefineProperties");
  const ObjectDefineProperty = lazyPrimordial("ObjectDefineProperty");
  const ObjectFreeze = lazyPrimordial("ObjectFreeze");
  const ObjectSetPrototypeOf = lazyPrimordial("ObjectSetPrototypeOf");
  const Promise = lazyPrimordial("Promise");
  const PromisePrototypeThen = lazyPrimordial("PromisePrototypeThen");
  const PromiseResolve = lazyPrimordial("PromiseResolve");
  const ReflectApply = lazyPrimordial("ReflectApply");
  const ReflectConstruct = lazyPrimordial("ReflectConstruct");
  const ReflectGet = lazyPrimordial("ReflectGet");
  const ReflectSet = lazyPrimordial("ReflectSet");
  const RegExp = lazyPrimordial("RegExp");
  const RegExpPrototype = lazyPrimordial("RegExpPrototype");
  const RegExpPrototypeExec = lazyPrimordial("RegExpPrototypeExec");
  const RegExpPrototypeGetDotAll = lazyPrimordial("RegExpPrototypeGetDotAll");
  const RegExpPrototypeGetFlags = lazyPrimordial("RegExpPrototypeGetFlags");
  const RegExpPrototypeGetGlobal = lazyPrimordial("RegExpPrototypeGetGlobal");
  const RegExpPrototypeGetHasIndices = lazyPrimordial("RegExpPrototypeGetHasIndices");
  const RegExpPrototypeGetIgnoreCase = lazyPrimordial("RegExpPrototypeGetIgnoreCase");
  const RegExpPrototypeGetMultiline = lazyPrimordial("RegExpPrototypeGetMultiline");
  const RegExpPrototypeGetSource = lazyPrimordial("RegExpPrototypeGetSource");
  const RegExpPrototypeGetSticky = lazyPrimordial("RegExpPrototypeGetSticky");
  const RegExpPrototypeGetUnicode = lazyPrimordial("RegExpPrototypeGetUnicode");
  const Set = lazyPrimordial("Set");
  const SymbolIterator = lazyPrimordial("SymbolIterator");
  const SymbolMatch = lazyPrimordial("SymbolMatch");
  const SymbolMatchAll = lazyPrimordial("SymbolMatchAll");
  const SymbolReplace = lazyPrimordial("SymbolReplace");
  const SymbolSearch = lazyPrimordial("SymbolSearch");
  const SymbolSpecies = lazyPrimordial("SymbolSpecies");
  const SymbolSplit = lazyPrimordial("SymbolSplit");
  const WeakMap = lazyPrimordial("WeakMap");
  const WeakSet = lazyPrimordial("WeakSet");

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

  made.SafeArrayIterator = createSafeIterator(
    lazyPrimordial("ArrayPrototypeSymbolIterator"),
    lazyPrimordial("ArrayIteratorPrototypeNext"),
  );
  made.SafeStringIterator = createSafeIterator(
    lazyPrimordial("StringPrototypeSymbolIterator"),
    lazyPrimordial("StringIteratorPrototypeNext"),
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
  made.makeSafe = makeSafe;

  // Subclass the constructors because we need to use their prototype
  // methods later.
  made.SafeMap = makeSafe(
    Map,
    class SafeMap extends Map {},
    lazyPrimordial("MapIteratorPrototypeNext"),
  );
  made.SafeWeakMap = makeSafe(
    WeakMap,
    class SafeWeakMap extends WeakMap {},
  );

  made.SafeSet = makeSafe(
    Set,
    class SafeSet extends Set {},
    lazyPrimordial("SetIteratorPrototypeNext"),
  );
  made.SafeWeakSet = makeSafe(
    WeakSet,
    class SafeWeakSet extends WeakSet {},
  );

  made.SafeFinalizationRegistry = makeSafe(
    FinalizationRegistry,
    class SafeFinalizationRegistry<T> extends FinalizationRegistry<T> {
      constructor(cleanupCallback: (held: T) => void) { super(cleanupCallback); }
    },
  );
  made.SafeWeakRef = makeSafe(
    WeakRef,
    class SafeWeakRef<T extends WeakKey> extends WeakRef<T> {
      constructor(target: T) { super(target); }
    },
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
  made.SafePromisePrototypeFinally = (thisPromise: unknown, onFinally: AnyFunction | undefined | null) =>
    // Wrapping on a new Promise is necessary to not expose the SafePromise
    // prototype to user-land.
    new Promise((a: AnyFunction, b: AnyFunction) =>
      new SafePromise((a: AnyFunction, b: AnyFunction) => PromisePrototypeThen(thisPromise, a, b))
        .finally(onFinally)
        .then(a, b),
    );

  const arrayToSafePromiseIterable = (promises: unknown[], mapFn?: AnyFunction | null) =>
    new made.SafeArrayIterator(
      ArrayPrototypeMap(
        promises,
        (promise: unknown, i: number) =>
          new SafePromise((a: AnyFunction, b: AnyFunction) => PromisePrototypeThen(mapFn == null ? promise : mapFn(promise, i), a, b)),
      ),
    );

  made.SafePromiseAll = (promises: unknown[], mapFn?: AnyFunction | null) =>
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
  made.SafePromiseAllReturnArrayLike = (promises: ArrayLike<unknown>, mapFn?: AnyFunction | null) =>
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
  made.SafePromiseAllReturnVoid = (promises: ArrayLike<unknown>, mapFn?: AnyFunction | null) =>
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

  made.SafePromiseAllSettled = (promises: unknown[], mapFn?: AnyFunction | null) =>
    // Wrapping on a new Promise is necessary to not expose the SafePromise
    // prototype to user-land.
    new Promise((a: AnyFunction, b: AnyFunction) =>
      SafePromise.allSettled(arrayToSafePromiseIterable(promises, mapFn)).then(a, b),
    );

  /**
   * Should only be used when we only care about waiting for all the promises to
   * settle, not what value they resolve or reject to.
   */
  made.SafePromiseAllSettledReturnVoid = (promises: ArrayLike<unknown>, mapFn?: AnyFunction | null) =>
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

  made.SafePromiseAny = (promises: unknown[], mapFn?: AnyFunction | null) =>
    // Wrapping on a new Promise is necessary to not expose the SafePromise
    // prototype to user-land.
    new Promise((a: AnyFunction, b: AnyFunction) =>
      SafePromise.any(arrayToSafePromiseIterable(promises, mapFn)).then(a, b),
    );

  made.SafePromiseRace = (promises: unknown[], mapFn?: AnyFunction | null) =>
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

  made.hardenRegExp = function hardenRegExp(pattern: RegExp): RegExp {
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

  made.SafeStringPrototypeSearch = (str: string, regexp: RegExp): number => {
    regexp.lastIndex = 0;
    const match = RegExpPrototypeExec(regexp, str);
    return match ? match.index : -1;
  };

  /**
   * Variadic functions with lots of arguments will cause stack overflow errors.
   * Use this function when `items` can be arbitrarily large, this function splits
   * it into chunks of size 2**16 making stack overflow less likely.
   */
  made.SafeArrayPrototypePushApply = (arr: unknown[], items: unknown[]): number => {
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

    return made;
  }

  return { lazyPrimordial, allPrimordials };
})();
