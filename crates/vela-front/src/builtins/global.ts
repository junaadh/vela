// `globalThis` (and Node's `global`): the global object, holding the built-ins as
// non-enumerable properties, as Node's does. Vela binds names to slots when it compiles,
// so the object matters for what is not declared anywhere: a read, `typeof` or
// assignment of such a name looks it up here when it runs (`%global_get`,
// `%global_peek`, `%global_set`), which is how `globalThis.x = 1; x` reads 1.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// Named `globalObject` here (TypeScript reserves `globalThis`); programs see it as
// `globalThis` (see `compile_unit` in vela-front/src/lib.rs).
// V8's has a prototype of its own.
const globalPrototype = __vela_native("createObject", Object.prototype) as object;
__vela_native("defineProperty", globalPrototype, "constructor", Object, 5);
const globalObject = __vela_native("createObject", globalPrototype) as Record<string, unknown>;
const global = globalObject;

function installGlobals(values: Record<string, unknown>, flags: number): void {
  for (const name of enumerableKeys(values)) {
    __vela_native("defineProperty", globalObject, name, values[name], flags);
  }
}

// Node's own globals are enumerable, in this order; the language's are not.
installGlobals(
  { global, clearImmediate, setImmediate, clearInterval, clearTimeout, setInterval, setTimeout, queueMicrotask },
  7,
);
installGlobals({
  AggregateError,
  Array,
  ArrayBuffer,
  Atomics,
  BigInt,
  BigInt64Array,
  BigUint64Array,
  Boolean,
  DataView,
  Date,
  Error,
  EvalError,
  FinalizationRegistry,
  Float16Array,
  Float32Array,
  Float64Array,
  Function,
  Int16Array,
  Int32Array,
  Int8Array,
  Iterator,
  Map,
  Number,
  Object,
  Promise,
  RangeError,
  ReferenceError,
  RegExp,
  Set,
  SharedArrayBuffer,
  String,
  Symbol,
  SyntaxError,
  TypeError,
  Uint16Array,
  Uint32Array,
  Uint8Array,
  Uint8ClampedArray,
  URIError,
  WeakMap,
  WeakRef,
  WeakSet,
  isFinite,
  isNaN,
  decodeURI,
  decodeURIComponent,
  encodeURI,
  encodeURIComponent,
  escape,
  unescape,
  JSON,
  Proxy,
  Reflect,
  SuppressedError,
  DisposableStack,
  AsyncDisposableStack,
  Math,
  parseFloat,
  parseInt,
  // Listed here so programs see the name; made an accessor below.
  process,
}, 5);
// Node's `process` is an accessor, not enumerable, configurable; the getter and setter
// are named `get` and `set`.
let processValue: unknown = process;
const processAccessors = {
  get(): unknown {
    return processValue;
  },
  set(value: unknown): void {
    processValue = value;
  },
};
__vela_native("defineAccessor", globalObject, "process", processAccessors.get, processAccessors.set, 3, 4);
__vela_native("defineProperty", globalObject, "globalThis", globalObject, 5);
__vela_native("defineProperty", globalObject, "undefined", undefined, 0);
__vela_native("defineProperty", globalObject, "NaN", NaN, 0);
__vela_native("defineProperty", globalObject, "Infinity", Infinity, 0);

// Node bootstrap records the realm's initial eval. A local replacement is
// still an ordinary function and must receive only the original argument.
const evalIntrinsic = { value: undefined as unknown };

/**
 * Where code finds the names it does not declare: one for the main realm, and one for each
 * `vm` context, which the functions made in it remember. The VM reads the first three fields
 * itself, by their place (`Heap::free_names`).
 */
class Scope {
  /** The global object; for a contextified context, the object it was made from. */
  global: Record<string, unknown>;
  /** The `let`, `const` and `class` bindings of its scripts, a `const` not writable. */
  lexicals: Record<string, unknown> | undefined;
  /** Those without a value yet: `true` while their script runs, `false` once it has failed. */
  pending: Record<string, boolean> | undefined;
  /** What its scripts declared with `var` and `function`. */
  vars: Set<string> | undefined;
  /** The values of those a contextified context deleted, which V8's own global object keeps. */
  kept: Record<string, unknown> | undefined;
  /** `globalThis` is a stand-in for `global` (see `contextGlobal`), and V8's own global object is behind it. */
  contextified: boolean;
  outer: object | undefined;
  /** `createContext`'s `codeGeneration`. */
  strings: boolean;
  wasm: boolean;
  /** `microtaskMode: 'afterEvaluate'`: a script's microtasks run before it returns. */
  ownQueue: boolean;
  /** How many `pending` has. */
  waiting: number;
  /** Its `gc`, when its object is not V8's own global object, which has it (`--expose-gc`). */
  gc: unknown;
  constructor(global: Record<string, unknown>, contextified: boolean, strings: boolean, wasm: boolean, ownQueue: boolean) {
    this.global = global;
    this.lexicals = undefined;
    this.pending = undefined;
    this.vars = undefined;
    this.kept = undefined;
    this.contextified = contextified;
    this.outer = undefined;
    this.strings = strings;
    this.wasm = wasm;
    this.ownQueue = ownQueue;
    this.waiting = 0;
    this.gc = undefined;
  }
}

const mainScope = new Scope(globalObject, false, true, true, false);

const currentScope = (): Scope => (__vela_native("currentRealm") as Scope | undefined) ?? mainScope;

const checkStringsCodeGen = (): void => {
  if (!currentScope().strings) {
    throw new EvalError("Code generation from strings disallowed for this context");
  }
};

/**
 * What the caller of a direct `eval` gives its code, by number: read (`way` 0) or written (1).
 * For `super`, `value` is the key; for a private name the object, which `way` 2 asks for it.
 */
type EvalAccess = (entry: number, way: number, value?: unknown, other?: unknown) => unknown;

/** For the code about to run, which takes them first: what it is given, and the objects its names are looked up in, each followed by whether it is a `with`'s. */
const pendingEval = { access: undefined as EvalAccess | undefined, objects: [] as unknown[] };

/**
 * A direct `eval(...)`. `scope` says what is visible there and `access` gives it (the
 * compiler's `eval.rs`). Anything but the real `eval` is an ordinary call.
 */
const directEvalCall = (fn: (...args: unknown[]) => unknown, scope: string, access: EvalAccess | undefined, ...args: unknown[]): unknown => {
  const code = args[0];
  if (fn !== evalIntrinsic.value || typeof code !== "string") return fn(...args);
  // The global `eval` has a `require` for code that sees none.
  if (__vela_native("trim", code) === "require" && !scope.includes("require,")) return fn(code);
  checkStringsCodeGen();
  const objects = access !== undefined && scope.includes(",O,") ? access(0, 0) as unknown[] : [];
  let kinds = "";
  for (let i = 1; i < objects.length; i += 2) kinds += objects[i] ? "w" : "v";
  pendingEval.access = access;
  pendingEval.objects = objects;
  try {
    return (globalObject.__velaEvalDirect as (code: string, scope: string, objects: string) => unknown)(code, scope, kinds);
  } finally {
    pendingEval.access = undefined;
    pendingEval.objects = [];
  }
};

/** What gives eval code the names it reads. */
const evalGiven = (): EvalAccess => pendingEval.access as EvalAccess;

const evalObject = (at: number): unknown => pendingEval.objects[at * 2];

const scopeObjects = (...objects: unknown[]): unknown[] => objects;

/** Where a function keeps the `var`s of the `eval`s in it. */
const evalVars = (): object => ({ __proto__: null });

const evalDeclare = (vars: Record<string, unknown>, names: string[]): void => {
  for (const name of names) {
    if (!(name in vars)) vars[name] = undefined;
  }
};

const evalVar = (vars: Record<string, unknown>, name: string, value: unknown): void => {
  vars[name] = value;
};

/** The object eval code has the names it is given as properties of: `names`, given as `entries`. */
const evalScope = (names: string[], entries: number[]): object => {
  const access = pendingEval.access as EvalAccess;
  const scope = { __proto__: null };
  for (let i = 0; i < names.length; i++) {
    const name = names[i];
    const entry = entries[i];
    let get = () => access(entry, 0);
    if (name === "super()") {
      const construct = (...args: unknown[]) => access(entry, 0, args);
      get = () => construct;
    } else if (name === "super") {
      const parent = new Proxy({}, {
        get: (_: object, key: PropertyKey) => access(entry, 0, key),
        set: (_: object, key: PropertyKey, value: unknown) => {
          access(entry, 1, key, value);
          return true;
        },
      });
      get = () => parent;
    } else if (beginsWith(name, "#")) {
      const member = (object: unknown) => ({
        get value(): unknown {
          return access(entry, 0, object);
        },
        set value(value: unknown) {
          access(entry, 1, object, value);
        },
        get has(): unknown {
          return access(entry, 2, object);
        },
        call: (...args: unknown[]): unknown => __vela_call(access(entry, 0, object), object, ...args),
      });
      get = () => member;
    }
    __vela_native("defineAccessor", scope, name, get, (value: unknown) => access(entry, 1, value), 3, 3);
  }
  return scope;
};

const directEvalBinding = (fn: (code: string) => unknown, code: string, read: () => unknown): unknown => {
  if (fn === evalIntrinsic.value) {
    checkStringsCodeGen();
    return read();
  }
  return fn(code);
};

// The built-ins of V8's global object, in its order. A contextified context has them besides
// the properties of its object: that global is behind it. Node-only globals such as `process`
// are not there.
const vmBuiltinNames = [
  "Object", "Function", "Array", "Number", "parseFloat", "parseInt", "Infinity",
  "NaN", "undefined", "Boolean", "String", "Symbol", "Date", "Promise", "RegExp",
  "Error", "AggregateError", "EvalError", "RangeError", "ReferenceError",
  "SyntaxError", "TypeError", "URIError", "globalThis", "JSON", "Math", "Intl",
  "ArrayBuffer", "Atomics", "Uint8Array", "Int8Array", "Uint16Array", "Int16Array",
  "Uint32Array", "Int32Array", "BigUint64Array", "BigInt64Array",
  "Uint8ClampedArray", "Float32Array", "Float64Array", "Float16Array", "DataView",
  "Map", "BigInt", "Set", "Iterator", "WeakMap", "WeakSet", "Proxy", "Reflect",
  "FinalizationRegistry", "WeakRef", "decodeURI", "decodeURIComponent", "encodeURI",
  "encodeURIComponent", "escape", "unescape", "eval", "isFinite", "isNaN", "console",
  "Temporal", "SuppressedError", "DisposableStack", "AsyncDisposableStack",
  "SharedArrayBuffer", "WebAssembly",
];
const vmBuiltins = new Set<string>();
for (let at = 0; at < vmBuiltinNames.length; at++) __vela_call(setAdd, vmBuiltins, vmBuiltinNames[at]);

const contextScopes = new WeakMap<object, Scope>();

/** Gives the global object of a context that is not contextified the built-ins. */
const defineBuiltins = (global: Record<string, unknown>): void => {
  for (let i = 0; i < vmBuiltinNames.length; i++) {
    const name = vmBuiltinNames[i];
    const value = name === "globalThis" ? global : globalObject[name];
    const fixed = name === "undefined" || name === "NaN" || name === "Infinity";
    if (value !== undefined || fixed) __vela_native("defineProperty", global, name, value, fixed ? 0 : 5);
  }
};

/** Node's `makeContext`: `object`, or a new one, is the global object of a context from here on. */
const makeContext = (
  object: Record<string, unknown> | undefined, strings: boolean, wasm: boolean, ownQueue: boolean,
): Record<string, unknown> => {
  const global = object ?? {};
  if (object === undefined) defineBuiltins(global);
  __vela_call(weakMapSet, contextScopes, global, new Scope(global, object !== undefined, strings, wasm, ownQueue));
  return global;
};

/** Gives the context made with `object` its `gc`. */
const setContextGC = (object: object, gc: unknown): void => {
  const scope = contextScope(object) as Scope;
  if (scope.contextified) scope.gc = gc;
  else __vela_native("defineProperty", scope.global, "gc", gc, 3);
};

/** The context made with `object`, for the host to run code in. */
const contextScope = (object: object): Scope | undefined => __vela_call(weakMapGet, contextScopes, object);

/** The names a contextified context cannot redeclare: V8's own global object has them. */
const isFixedGlobal = (scope: Scope, name: string): boolean =>
  scope.contextified && (name === "undefined" || name === "NaN" || name === "Infinity");

/** What reading a `let`, `const` or `class` without a value yet throws. */
const uninitialized = (scope: Scope, name: string): ReferenceError =>
  new ReferenceError(
    (scope.pending as Record<string, boolean>)[name]
      ? "Cannot access '" + name + "' before initialization"
      : name + " is not defined",
  );

const isPending = (scope: Scope, name: string): boolean => scope.pending !== undefined && name in scope.pending;
const isKept = (scope: Scope, name: string): boolean => scope.kept !== undefined && name in scope.kept;
const isLexical = (scope: Scope, name: string): boolean => scope.lexicals !== undefined && name in scope.lexicals;

/** After a script of `scope` that threw: what it had not reached stays without a value for good. */
const abandonScript = (scope: Scope | undefined): void => {
  const pending = (scope ?? mainScope).pending;
  if (pending === undefined) return;
  for (const name of enumerableKeys(pending)) pending[name] = false;
};

/**
 * What a classic script, or `inEval` sloppy eval code, does before it runs
 * (GlobalDeclarationInstantiation): a name declared already, or fixed on the global, is
 * an error, and the script's `let`, `const` and `class` exist from here on, although
 * nothing can read them until they have a value.
 */
const declareScript = (lexicals: string[], functions: string[], vars: string[], inEval: boolean): void => {
  const scope = currentScope();
  const global = scope.global;
  const declared = (name: string): string => "Identifier '" + name + "' has already been declared";
  const isDeclared = (name: string): boolean => isLexical(scope, name) || isPending(scope, name);
  const firstDeclared = (names: string[]): string | undefined => {
    for (let i = 0; i < names.length; i++) if (isDeclared(names[i])) return names[i];
    return undefined;
  };
  for (let i = 0; i < lexicals.length; i++) {
    const name = lexicals[i];
    const flags: number = __vela_native("propertyFlags", global, name);
    // A contextified context's `var`s are behind V8's interceptor, and never conflict.
    const taken = !scope.contextified && scope.vars !== undefined && __vela_call(setHas, scope.vars, name) as boolean;
    if (isDeclared(name) || taken || isFixedGlobal(scope, name) || (flags >= 0 && (flags & 4) === 0)) {
      throw new SyntaxError(declared(name));
    }
  }
  for (let i = 0; i < functions.length; i++) {
    const name = functions[i];
    if (isDeclared(name)) continue;
    const flags: number = __vela_native("propertyFlags", global, name);
    if (isFixedGlobal(scope, name) || (flags >= 0 && (flags & 4) === 0 && (flags & 3) !== 3)) {
      throw inEval ? new TypeError(declared(name)) : new SyntaxError(declared(name));
    }
  }
  // V8 looks at these once it has made the script's own `let`s, which then never get a value.
  const conflict = firstDeclared(functions) ?? firstDeclared(vars);
  if (lexicals.length === 0) {
    if (conflict !== undefined) throw new SyntaxError(declared(conflict));
    return;
  }
  if (scope.lexicals === undefined) {
    scope.lexicals = __vela_native("createObject", null) as Record<string, unknown>;
    if (scope === mainScope) __vela_native("setIntrinsic", 48, scope);
  }
  if (scope.pending === undefined) scope.pending = __vela_native("createObject", null) as Record<string, boolean>;
  let hides = false;
  for (let i = 0; i < lexicals.length; i++) {
    scope.pending[lexicals[i]] = conflict === undefined;
    scope.waiting++;
    if (__vela_native("propertyFlags", global, lexicals[i]) >= 0) hides = true;
  }
  // Code that found a global property by one of the names looks again.
  if (hides) __vela_native("renewStructure", global);
  if (conflict !== undefined) throw new SyntaxError(declared(conflict));
};

/** A script's `let`, `const` or `class` gets its first value. */
const scriptLet = (name: string, value: unknown, mutable: boolean): void => {
  const scope = currentScope();
  delete (scope.pending as Record<string, boolean>)[name];
  scope.waiting--;
  if (scope.waiting === 0) scope.pending = undefined;
  __vela_native("defineProperty", scope.lexicals, name, value, mutable ? 7 : 6);
};

// Property flags: writable, enumerable, and with `deletable` configurable. A contextified
// context's are always configurable: V8 keeps the fixed binding on its own global, behind
// the interceptor, and copies only the value onto the object.
const globalBindingFlags = (scope: Scope, deletable: boolean): number => deletable || scope.contextified ? 7 : 3;

const declareScriptVar = (scope: Scope, name: string): void => {
  if (scope.vars === undefined) scope.vars = new Set();
  __vela_call(setAdd, scope.vars, name);
};

/**
 * A classic script's `var`s: the context keeps a property it has, else gets one that is
 * `undefined`, which only eval code's may be deleted from (CreateGlobalVarBinding). A
 * contextified context also keeps one its object inherits, as V8's interceptor finds it.
 */
const scriptVars = (names: string[], deletable: boolean): void => {
  const scope = currentScope();
  for (let i = 0; i < names.length; i++) {
    const name = names[i];
    if (!deletable) declareScriptVar(scope, name);
    const present = scope.contextified ? name in scope.global : __vela_native("propertyFlags", scope.global, name) >= 0;
    if (!isFixedGlobal(scope, name) && !present && !isKept(scope, name)) {
      __vela_native("defineProperty", scope.global, name, undefined, globalBindingFlags(scope, deletable));
    }
  }
};

/**
 * A classic script's function declaration becomes a property before the body runs: a
 * new one when there is none or it may be redefined, else the value is written
 * (CreateGlobalFunctionBinding).
 */
const scriptFunction = (name: string, value: unknown, deletable: boolean): void => {
  const scope = currentScope();
  if (!deletable) declareScriptVar(scope, name);
  const flags: number = __vela_native("propertyFlags", scope.global, name);
  if (flags < 0 || (flags & 4) !== 0) {
    __vela_native("defineProperty", scope.global, name, value, globalBindingFlags(scope, deletable));
  } else {
    scope.global[name] = value;
  }
};

// A required module runs in the main realm, not in the context that happened to call
// `require`. The caller puts that one back afterwards.
const vmSuspend = (): unknown => {
  const saved = __vela_native("currentRealm");
  __vela_native("setRealm", undefined);
  return saved;
};
const vmResume = (saved: unknown): void => {
  __vela_native("setRealm", saved);
};

// A contextified context's `this` and `globalThis` are a proxy of the object it was made
// from, which `createContext` still returns.
const contextGlobal = (scope: Scope): unknown => {
  if (!scope.contextified) return scope.global;
  if (scope.outer !== undefined) return scope.outer;
  const proxy = new Proxy(scope.global, {
    get(target: Record<string, unknown>, key: PropertyKey, receiver: unknown): unknown {
      if (typeof key === "string" && isKept(scope, key) && !(key in target)) return (scope.kept as Record<string, unknown>)[key];
      if (key === "gc" && scope.gc !== undefined && !(key in target)) return scope.gc;
      const value = reflectRead(target, key, receiver);
      // A property that stores the object is observed as the global proxy.
      return value === target ? proxy : value;
    },
    set(target: Record<string, unknown>, key: PropertyKey, value: unknown): boolean {
      if (reflectWrite(target, key, value)) return true;
      // Node's contextified global reports a rejected write this way. The trap
      // cannot see sloppy mode, so a sloppy write to the proxy throws too.
      throw new TypeError("Cannot redefine property: " + shownText(key));
    },
    has(target: Record<string, unknown>, key: PropertyKey): boolean {
      return key in target || (typeof key === "string" && isKept(scope, key));
    },
    deleteProperty(target: Record<string, unknown>, key: PropertyKey): boolean {
      return typeof key === "string" ? deleteGlobal(scope, key) : deleteKey(target, key);
    },
    defineProperty(target: Record<string, unknown>, key: PropertyKey, descriptor: PropertyDescriptor): boolean {
      defineOrThrow(target, key, readDescriptor(descriptor));
      return true;
    },
  });
  scope.outer = proxy;
  return proxy;
};

// Sloppy `this`: `undefined` or `null` becomes the realm global, another primitive an object.
const sloppyThis = (value: unknown): unknown => {
  if (value !== undefined && value !== null) return toObject(value);
  // Most programs have the one realm.
  if (__vela_native("currentRealm") === undefined) return globalObject;
  return contextGlobal(currentScope());
};

// V8's own functions that `%Name(…)` calls (src/natives.rs has their order). There is no optimizer
// for the first three to tell. `document.all`'s kind of object is there as an ordinary one.
const runtimeFunction = (which: number, first?: unknown, second?: unknown): unknown => {
  if (which === 3) return typeof first === "number" && (first | 0) === first && !Object.is(first, -0);
  if (which === 4) return __vela_native("sameShape", first, second);
  if (which === 5) __vela_native("collectGarbage");
  if (which === 6) __vela_native("debugPrint", first);
  if (which === 7) return {};
};

__vela_native("defineProperty", globalObject, "__velaVmSuspend", vmSuspend, 0);
__vela_native("defineProperty", globalObject, "__velaVmResume", vmResume, 0);

// A read of a name nothing declares: a script's `let`, `const` or `class`, else the global
// object's property, else a ReferenceError.
const globalGet = (name: string): unknown => {
  const scope = currentScope();
  if (isLexical(scope, name)) return (scope.lexicals as Record<string, unknown>)[name];
  if (isPending(scope, name)) throw uninitialized(scope, name);
  if (name in scope.global) {
    const value = scope.global[name];
    return scope.contextified && value === scope.global ? contextGlobal(scope) : value;
  }
  if (isKept(scope, name)) return (scope.kept as Record<string, unknown>)[name];
  if (scope !== mainScope) {
    if (name === "globalThis") return contextGlobal(scope);
    if (name === "gc" && scope.gc !== undefined) return scope.gc;
    if (__vela_call(setHas, vmBuiltins, name) && name in globalObject) return globalObject[name];
  }
  throw new ReferenceError(name + " is not defined");
};

// Such a name for `typeof`: `undefined` when the global object has none.
const globalPeek = (name: string): unknown => {
  const scope = currentScope();
  if (isLexical(scope, name) || isPending(scope, name) || name in scope.global || isKept(scope, name)) return globalGet(name);
  if (scope === mainScope) return undefined;
  if (name === "gc" && scope.gc !== undefined) return scope.gc;
  return name === "globalThis" || __vela_call(setHas, vmBuiltins, name) ? globalGet(name) : undefined;
};

// The same for the built-in modules, which a `vm` context may call: the names are the
// program's own, not the context's or a script's.
const mainGlobalGet = (name: string): unknown => {
  if (!(name in globalObject)) {
    throw new ReferenceError(name + " is not defined");
  }
  return globalObject[name];
};

const mainGlobalTypeof = (name: string): string =>
  name in globalObject ? typeof globalObject[name] : "undefined";

// An assignment to such a name, in strict or sloppy code: a script's `let` or `class`, else
// the global object's property, which only sloppy code makes when there is none.
const assignGlobal = (name: string, value: unknown, strict: boolean): unknown => {
  const scope = currentScope();
  if (isLexical(scope, name)) {
    const lexicals = scope.lexicals as Record<string, unknown>;
    if ((__vela_native("propertyFlags", lexicals, name) & 1) === 0) throw new TypeError("Assignment to constant variable.");
    lexicals[name] = value;
    return value;
  }
  if (isPending(scope, name)) throw new ReferenceError("Cannot access '" + name + "' before initialization");
  const global = scope.global;
  if (isKept(scope, name) && !(name in global)) {
    (scope.kept as Record<string, unknown>)[name] = value;
    return value;
  }
  if (isFixedGlobal(scope, name)) {
    if (strict) throw new TypeError("Cannot assign to read only property '" + name + "' of object '#<Object>'");
    return value;
  }
  // A failed write, as to a property with only a getter, is silent in sloppy code. A
  // setter that throws still throws.
  if (!strict) {
    if (scope === mainScope && !(name in global)) global[name] = value;
    else sloppyAssign(global, name, value);
    return value;
  }
  if (!(name in global) && (scope === mainScope || !__vela_call(setHas, vmBuiltins, name))) {
    throw new ReferenceError(name + " is not defined");
  }
  global[name] = value;
  return value;
};
const globalSet = (name: string, value: unknown): unknown => assignGlobal(name, value, true);
const sloppyGlobalSet = (name: string, value: unknown): unknown => assignGlobal(name, value, false);

/**
 * Deletes a property of the scope's global object, and gives whether it is gone. A
 * contextified context's `var` goes from its object only: V8's own global object, behind
 * it, keeps the last value.
 */
const deleteGlobal = (scope: Scope, name: string): boolean => {
  const global = scope.global;
  if (!scope.contextified || scope.vars === undefined || !__vela_call(setHas, scope.vars, name)) return __vela_native("deleteProperty", global, name);
  if (__vela_native("propertyFlags", global, name) >= 0) {
    const value = global[name];
    if (!__vela_native("deleteProperty", global, name)) return false;
    scope.kept ??= __vela_native("createObject", null) as Record<string, unknown>;
    scope.kept[name] = value;
  }
  return false;
};

// Sloppy `delete name`: a lexical binding stays, and the result is whether the property
// was removed.
const deleteName = (name: string): boolean => {
  const scope = currentScope();
  if (isLexical(scope, name) || isPending(scope, name)) return false;
  if (name in scope.global || isKept(scope, name)) return deleteGlobal(scope, name);
  return scope === mainScope || !__vela_call(setHas, vmBuiltins, name);
};

// Captured here: a vm sandbox may hide `Object` from a free lookup.
const getOwnPropertyDescriptor = Object.getOwnPropertyDescriptor;
const getPrototypeOf = Object.getPrototypeOf;
const objectIsExtensible = Object.isExtensible;

// Whether a sloppy write should be attempted. A missing own property is still
// a write when an inherited setter or writable data property would receive it,
// and when the object can take a new property. A getter-only or read-only
// property is a silent failure. The prelude is strict, so the write itself
// would throw; the caller skips it instead. A setter that throws is not silent.
const sloppyWriteAllowed = (object: object, key: PropertyKey): boolean => {
  let current: object | null = object;
  while (current !== null) {
    const desc = getOwnPropertyDescriptor(current, key);
    if (desc !== undefined) {
      if (desc.set !== undefined) return true;
      if (desc.get !== undefined) return false;
      return desc.writable === true;
    }
    current = getPrototypeOf(current);
  }
  return objectIsExtensible(object);
};

const sloppyAssign = (object: unknown, key: unknown, value: unknown): void => {
  if (object === null || object === undefined || (typeof object !== "object" && typeof object !== "function")) {
    (object as Record<string, unknown>)[key as string] = value;
    return;
  }
  if (!sloppyWriteAllowed(object, key as PropertyKey)) return;
  (object as Record<string, unknown>)[key as string] = value;
};

// `with (value)` (see with.rs): the object its names are looked up on.
const withObject = (value: unknown): object => {
  if (value === null || value === undefined) {
    throw new TypeError("Cannot convert undefined or null to object");
  }
  return toObject(value);
};

// Whether a name is the object's: it has it, and does not hide it from `with`.
const withHas = (object: Record<PropertyKey, unknown>, name: string): boolean => {
  if (!(name in object)) return false;
  const hidden = object[Symbol.unscopables];
  if (hidden === null || (typeof hidden !== "object" && typeof hidden !== "function")) return true;
  return !(hidden as Record<string, unknown>)[name];
};

__vela_native("setIntrinsic", 110, withHas);
__vela_native("setIntrinsic", 111, Symbol.unscopables);

// A name a pattern or a loop's head writes, as a property.
const withTarget = (write: (value: unknown) => void): object => ({
  set value(value: unknown) {
    write(value);
  },
});
