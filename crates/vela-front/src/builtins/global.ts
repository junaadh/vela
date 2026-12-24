// `globalThis` (and Node's `global`): the global object, holding the built-ins as
// non-enumerable properties, as Node's does. Vela binds names to slots when it compiles,
// so the object matters for what is not declared anywhere: a read, `typeof` or
// assignment of such a name looks it up here when it runs (`%global_get`,
// `%global_peek`, `%global_set`), which is how `globalThis.x = 1; x` reads 1.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// Named `globalObject` here (TypeScript reserves `globalThis`); programs see it as
// `globalThis` (see `compile_unit` in vela-front/src/lib.rs).
const globalObject = __vela_native("createObject", Object.prototype) as Record<string, unknown>;
const global = globalObject;

function installGlobals(values: Record<string, unknown>, flags: number): void {
  for (const name of Object.keys(values)) {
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

// `vm.createContext({ codeGeneration })` stores the flags here. `eval`, the
// `Function` constructor, and `WebAssembly.Module` consult the active context.
const contextCodeGeneration = new WeakMap<object, { strings: boolean; wasm: boolean }>();

const setContextCodeGeneration = (ctx: object, strings: boolean, wasm: boolean): void => {
  contextCodeGeneration.set(ctx, { strings: strings, wasm: wasm });
};

const currentCodeGeneration = (): { strings: boolean; wasm: boolean } | undefined => {
  const ctx = currentVmContext();
  if (ctx === undefined) return undefined;
  return contextCodeGeneration.get(ctx);
};

const checkStringsCodeGen = (): void => {
  const flags = currentCodeGeneration();
  if (flags !== undefined && flags.strings === false) {
    throw new EvalError("Code generation from strings disallowed for this context");
  }
};

const wasmCodeGenAllowed = (): boolean => {
  const flags = currentCodeGeneration();
  return flags === undefined || flags.wasm !== false;
};

/**
 * A direct `eval(...)` the compiler could not see through. It does not see the caller's
 * scope: Vela runs it as module code, strict, as before indirect `eval` became a sloppy
 * global script. Anything but the real `eval` is an ordinary call.
 */
const directEvalCall = (fn: (...args: unknown[]) => unknown, ...args: unknown[]): unknown => {
  const code = args[0];
  if (fn !== evalIntrinsic.value || typeof code !== "string" || code.trim() === "require") return fn(...args);
  checkStringsCodeGen();
  return (globalObject.__velaEvalCode as (code: string) => unknown)(code);
};

const directEvalBinding = (fn: (code: string) => unknown, code: string, read: () => unknown): unknown => {
  if (fn === evalIntrinsic.value) {
    checkStringsCodeGen();
    return read();
  }
  return fn(code);
};

// `vm` runs a script against a sandbox. While one is active, a free name is
// looked up on that sandbox, then on the built-ins a fresh Node context has.
// Node-only globals such as `process` stay hidden unless the sandbox defines them.
const vmContexts: Record<string, unknown>[] = [];
const vmBuiltins = new Set<string>();
for (const name of [
  "AggregateError", "Array", "ArrayBuffer", "Atomics", "BigInt", "BigInt64Array",
  "BigUint64Array", "Boolean", "DataView", "Date", "Error", "EvalError",
  "FinalizationRegistry", "Float16Array", "Float32Array", "Float64Array", "Function",
  "Infinity", "Int16Array", "Int32Array", "Int8Array", "Intl", "Iterator", "JSON",
  "Map", "Math", "NaN", "Number", "Object", "Promise", "Proxy", "RangeError",
  "ReferenceError", "Reflect", "RegExp", "Set", "SharedArrayBuffer", "String",
  "Symbol", "SyntaxError", "TypeError", "URIError", "Uint16Array", "Uint32Array",
  "Uint8Array", "Uint8ClampedArray", "WeakMap", "WeakRef", "WeakSet", "WebAssembly",
  "console", "decodeURI", "decodeURIComponent", "encodeURI", "encodeURIComponent",
  "escape", "eval", "globalThis", "isFinite", "isNaN", "parseFloat", "parseInt",
  "undefined", "unescape",
  "__velaPublishScript",
  "__velaDeclareScript",
  "__velaScriptVar",
  "__velaScriptFn",
  "__velaSyncScript",
  "__velaCheckStringsCodeGen",
  "__velaWasmCodeGenAllowed",
]) {
  vmBuiltins.add(name);
}

// Classic scripts share one lexical environment per context. `let`, `const` and
// `class` live here. They are not properties of the context object.
type ScriptLexical = { value: unknown; ready: boolean; mutable: boolean };
const scriptLexicals = new WeakMap<object, Map<string, ScriptLexical>>();
const mainScriptLexicals = new Map<string, ScriptLexical>();

const currentScriptLexicals = (): Map<string, ScriptLexical> => {
  const ctx = currentVmContext();
  // `runInThisContext` uses the real global object. Reads after it returns are
  // outside any vm context, and they have to see the same lexical bindings.
  if (ctx === undefined || ctx === globalObject) return mainScriptLexicals;
  let map = scriptLexicals.get(ctx);
  if (map === undefined) {
    map = new Map();
    scriptLexicals.set(ctx, map);
  }
  return map;
};

const readScriptLexical = (name: string): ScriptLexical | undefined => currentScriptLexicals().get(name);

// The `var` and function names classic scripts declared in each context. A later
// script's `let`, `const` or `class` of the same name is a redeclaration; a property
// the context had for another reason is not.
const scriptVarNames = new WeakMap<object, Set<string>>();
const mainScriptVarNames = new Set<string>();

const declareScriptVar = (ctx: object, name: string): void => {
  if (ctx === globalObject) {
    mainScriptVarNames.add(name);
    return;
  }
  let names = scriptVarNames.get(ctx);
  if (names === undefined) {
    names = new Set();
    scriptVarNames.set(ctx, names);
  }
  names.add(name);
};

/** The names a contextified sandbox cannot redeclare: V8's own global, behind it, has them. */
const isFixedGlobal = (ctx: object, name: string): boolean =>
  contextified.has(ctx) && (name === "undefined" || name === "NaN" || name === "Infinity");

/**
 * What a classic script, or `inEval` sloppy eval code, does before it runs
 * (GlobalDeclarationInstantiation): a name declared already, or fixed on the global, is
 * an error, and the script's `let`, `const` and `class` exist from here on, although
 * nothing can read them until it ends.
 */
const declareScript = (lexicals: string[], functions: string[], vars: string[], inEval: boolean): void => {
  const ctx = currentVmContext() ?? globalObject;
  const map = currentScriptLexicals();
  const declared = (name: string): string => "Identifier '" + name + "' has already been declared";
  // V8 records var names only on an ordinary global: a contextified sandbox's sit behind
  // its interceptor and never conflict.
  const varNames = ctx === globalObject ? mainScriptVarNames : contextified.has(ctx) ? undefined : scriptVarNames.get(ctx);
  for (let i = 0; i < lexicals.length; i++) {
    const name = lexicals[i];
    const flags: number = __vela_native("propertyFlags", ctx, name);
    if (map.has(name) || varNames?.has(name) === true || isFixedGlobal(ctx, name) || (flags >= 0 && (flags & 4) === 0)) {
      throw new SyntaxError(declared(name));
    }
  }
  for (let i = 0; i < lexicals.length; i++) {
    map.set(lexicals[i], { value: undefined, ready: false, mutable: false });
    // From now on a name nothing declares may be one of these (`Heap::free_names`).
    if (map === mainScriptLexicals) __vela_native("setIntrinsic", 48, true);
  }
  for (let i = 0; i < functions.length; i++) {
    const name = functions[i];
    if (map.has(name)) throw new SyntaxError(declared(name));
    const flags: number = __vela_native("propertyFlags", ctx, name);
    if (isFixedGlobal(ctx, name) || (flags >= 0 && (flags & 4) === 0 && (flags & 3) !== 3)) {
      throw inEval ? new TypeError(declared(name)) : new SyntaxError(declared(name));
    }
  }
  for (let i = 0; i < vars.length; i++) {
    if (map.has(vars[i])) throw new SyntaxError(declared(vars[i]));
  }
};
__vela_native("defineProperty", globalObject, "__velaDeclareScript", declareScript, 0);

// Property flags: writable, enumerable, and with `deletable` configurable. A contextified
// sandbox's are always configurable: V8 keeps the fixed binding on its own global, behind
// the interceptor, and copies only the value onto the sandbox.
const globalBindingFlags = (ctx: object, deletable: boolean): number =>
  deletable || contextified.has(ctx) ? 7 : 3;

/**
 * A classic script's `var`: the context keeps an existing property, otherwise
 * `undefined`, which only eval code's may delete (CreateGlobalVarBinding).
 */
const scriptVar = (name: string, deletable: boolean): unknown => {
  const ctx = currentVmContext() ?? globalObject;
  if (!deletable) declareScriptVar(ctx, name);
  if (!(name in ctx)) {
    __vela_native("defineProperty", ctx, name, undefined, globalBindingFlags(ctx, deletable));
  }
  return ctx[name];
};

/**
 * A classic script's function declaration becomes a property before the body runs: a
 * new one when there is none or it may be redefined, else the value is written
 * (CreateGlobalFunctionBinding).
 */
const scriptFn = (name: string, value: unknown, deletable: boolean): unknown => {
  const ctx = currentVmContext() ?? globalObject;
  if (!deletable) declareScriptVar(ctx, name);
  const flags: number = __vela_native("propertyFlags", ctx, name);
  if (flags < 0 || (flags & 4) !== 0) {
    __vela_native("defineProperty", ctx, name, value, globalBindingFlags(ctx, deletable));
  } else {
    ctx[name] = value;
  }
  return value;
};

/** A write to a classic script's `var` or function is also a write to the context. */
const syncScript = (name: string, value: unknown): unknown => {
  const ctx = currentVmContext() ?? globalObject;
  if (scriptStrict) ctx[name] = value;
  else sloppyAssign(ctx, name, value);
  return value;
};

__vela_native("defineProperty", globalObject, "__velaScriptVar", scriptVar, 0);
__vela_native("defineProperty", globalObject, "__velaScriptFn", scriptFn, 0);
__vela_native("defineProperty", globalObject, "__velaSyncScript", syncScript, 0);

/** Copies a finished classic script's bindings into the context and its lexical environment. */
const publishScript = (
  vars: Record<string, unknown>,
  lexicals: Record<string, unknown>,
  mutable: Record<string, boolean>,
): void => {
  const ctx = currentVmContext() ?? globalObject;
  for (const name of Object.keys(vars)) {
    // A failed write was silent, or threw, where the script made it.
    sloppyAssign(ctx, name, vars[name]);
  }
  const map = currentScriptLexicals();
  for (const name of Object.keys(lexicals)) {
    map.set(name, { value: lexicals[name], ready: true, mutable: mutable[name] === true });
  }
};

__vela_native("defineProperty", globalObject, "__velaPublishScript", publishScript, 0);

const currentVmContext = (): Record<string, unknown> | undefined => {
  const realm = __vela_native("currentRealm");
  if (realm === undefined || realm === null || typeof realm !== "object") return undefined;
  return realm as Record<string, unknown>;
};

const vmEnter = (ctx: Record<string, unknown>): void => {
  vmContexts.push(ctx);
  __vela_native("setRealm", ctx);
};

const vmLeave = (): void => {
  vmContexts.pop();
  const ctx = vmContexts.length === 0 ? undefined : vmContexts[vmContexts.length - 1];
  __vela_native("setRealm", ctx);
};

// A required module runs against the real global, not the REPL or `vm` sandbox that
// happened to call `require`. The caller puts the sandbox back afterwards.
const vmSuspend = (): unknown => {
  const saved = __vela_native("currentRealm");
  vmContexts.splice(0, vmContexts.length);
  __vela_native("setRealm", undefined);
  return saved;
};
const vmResume = (saved: unknown): void => {
  __vela_native("setRealm", saved);
};

// Contextified sandboxes expose a global proxy. `createContext` still returns the
// sandbox; `this` and `globalThis` inside the context are the proxy.
const contextified = new WeakSet<object>();
const contextProxies = new WeakMap<object, object>();

const contextify = (ctx: object): void => {
  contextified.add(ctx);
};

const contextGlobal = (ctx: Record<string, unknown>): unknown => {
  if (!contextified.has(ctx)) return ctx;
  const cached = contextProxies.get(ctx);
  if (cached !== undefined) return cached;
  const proxy = new Proxy(ctx, {
    get(target: Record<string, unknown>, key: PropertyKey, receiver: unknown): unknown {
      const value = Reflect.get(target, key, receiver);
      // A property that stores the sandbox is observed as the global proxy.
      return value === target ? proxy : value;
    },
    set(target: Record<string, unknown>, key: PropertyKey, value: unknown): boolean {
      if (Reflect.set(target, key, value)) return true;
      // Node's contextified global reports a rejected write this way. The trap
      // cannot see sloppy mode, so a sloppy write to the proxy throws too.
      throw new TypeError("Cannot redefine property: " + shownText(key));
    },
    defineProperty(target: Record<string, unknown>, key: PropertyKey, descriptor: PropertyDescriptor): boolean {
      Object.defineProperty(target, key, descriptor);
      return true;
    },
  });
  contextProxies.set(ctx, proxy);
  return proxy;
};

__vela_native("defineProperty", globalObject, "__velaContextify", contextify, 0);

// Sloppy `this`: `undefined` or `null` becomes the realm global, another primitive an object.
const sloppyThis = (value: unknown): unknown => {
  if (value !== undefined && value !== null) return toObject(value);
  // Most programs have the one realm.
  if (__vela_native("currentRealm") === undefined) return globalObject;
  const ctx = currentVmContext();
  return ctx === undefined ? globalObject : contextGlobal(ctx);
};

__vela_native("defineProperty", globalObject, "__velaVmEnter", vmEnter, 0);
__vela_native("defineProperty", globalObject, "__velaVmLeave", vmLeave, 0);
__vela_native("defineProperty", globalObject, "__velaVmSuspend", vmSuspend, 0);
__vela_native("defineProperty", globalObject, "__velaVmResume", vmResume, 0);
__vela_native("defineProperty", globalObject, "__velaCurrentRealm", currentVmContext, 0);
__vela_native("defineProperty", globalObject, "__velaSetContextCodeGeneration", setContextCodeGeneration, 0);
__vela_native("defineProperty", globalObject, "__velaCheckStringsCodeGen", checkStringsCodeGen, 0);
__vela_native("defineProperty", globalObject, "__velaWasmCodeGenAllowed", wasmCodeGenAllowed, 0);

// A vm script whose directive prologue has `"use strict"`. Node then rejects an
// assignment to a name the context does not already have.
let scriptStrict = false;
const setScriptStrict = (on: boolean): void => {
  scriptStrict = on;
};
__vela_native("defineProperty", globalObject, "__velaSetScriptStrict", setScriptStrict, 0);

// A read of a name nothing declares: the global object's property, else a
// ReferenceError.
const globalGet = (name: string): unknown => {
  const ctx = currentVmContext();
  if (ctx !== undefined) {
    if (name === "globalThis") {
      return name in ctx ? ctx[name] : contextGlobal(ctx);
    }
    const lexical = readScriptLexical(name);
    if (lexical !== undefined) {
      if (!lexical.ready) throw new ReferenceError(name + " is not defined");
      return lexical.value;
    }
    if (name in ctx) {
      const value = ctx[name];
      return value === ctx ? contextGlobal(ctx) : value;
    }
    if (vmBuiltins.has(name) && name in globalObject) {
      return globalObject[name];
    }
    throw new ReferenceError(name + " is not defined");
  }
  const lexical = readScriptLexical(name);
  if (lexical !== undefined) {
    if (!lexical.ready) throw new ReferenceError(name + " is not defined");
    return lexical.value;
  }
  if (!(name in globalObject)) {
    throw new ReferenceError(name + " is not defined");
  }
  return globalObject[name];
};

// Such a name for `typeof`: `undefined` when the global object has none.
const globalPeek = (name: string): unknown => {
  const ctx = currentVmContext();
  if (ctx !== undefined && name === "globalThis") {
    return ctx;
  }
  const lexical = readScriptLexical(name);
  if (lexical !== undefined) {
    if (!lexical.ready) throw new ReferenceError(name + " is not defined");
    return lexical.value;
  }
  if (ctx !== undefined && !vmBuiltins.has(name)) {
    return ctx[name];
  }
  return ctx !== undefined && name in ctx ? ctx[name] : globalObject[name];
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

// An assignment to such a name: the global object's property when it has one; else a
// ReferenceError, as in strict code. A vm script may create a sandbox property.
const globalSet = (name: string, value: unknown): unknown => {
  const ctx = currentVmContext();
  if (ctx !== undefined) {
    if (name === "globalThis" || name === "__velaVmEnter" || name === "__velaVmLeave") {
      throw new ReferenceError(name + " is not defined");
    }
    const lexical = readScriptLexical(name);
    if (lexical !== undefined) {
      if (!lexical.ready) throw new ReferenceError("Cannot access '" + name + "' before initialization");
      if (!lexical.mutable) throw new TypeError("Assignment to constant variable.");
      lexical.value = value;
      return value;
    }
    // Node runs vm scripts sloppily, so an undeclared assignment creates the binding.
    // A `"use strict"` script throws instead, which is how the REPL's strict mode works.
    if (scriptStrict && !(name in ctx)) {
      throw new ReferenceError(name + " is not defined");
    }
    // A sloppy script ignores a failed write, such as assigning to a getter-only
    // or read-only global. A setter that throws still throws.
    if (!scriptStrict) {
      sloppyAssign(ctx, name, value);
      return value;
    }
    ctx[name] = value;
    return value;
  }
  const lexical = readScriptLexical(name);
  if (lexical !== undefined) {
    if (!lexical.ready) throw new ReferenceError("Cannot access '" + name + "' before initialization");
    if (!lexical.mutable) throw new TypeError("Assignment to constant variable.");
    lexical.value = value;
    return value;
  }
  if (!(name in globalObject)) {
    throw new ReferenceError(name + " is not defined");
  }
  globalObject[name] = value;
  return value;
};

// Sloppy assignment to a free name: a missing global is created, and a failed
// write is silent. A vm script still goes through `globalSet`, which knows
// whether that script is strict.
const sloppyGlobalSet = (name: string, value: unknown): unknown => {
  if (currentVmContext() !== undefined) return globalSet(name, value);
  const lexical = readScriptLexical(name);
  if (lexical !== undefined) {
    if (!lexical.ready) throw new ReferenceError("Cannot access '" + name + "' before initialization");
    if (!lexical.mutable) throw new TypeError("Assignment to constant variable.");
    lexical.value = value;
    return value;
  }
  if (!(name in globalObject)) {
    globalObject[name] = value;
    return value;
  }
  sloppyAssign(globalObject, name, value);
  return value;
};

// Sloppy `delete name`: a classic script or CommonJS module. A lexical binding
// stays, and the result is whether the global or sandbox property was removed.
const deleteName = (name: string): boolean => {
  const ctx = currentVmContext();
  if (ctx !== undefined) {
    const lexical = readScriptLexical(name);
    if (lexical !== undefined) {
      return false;
    }
    if (name in ctx) {
      return __vela_native("deleteProperty", ctx, name);
    }
    if (vmBuiltins.has(name)) {
      return false;
    }
    return true;
  }
  const lexical = mainScriptLexicals.get(name);
  if (lexical !== undefined) {
    return false;
  }
  if (name in globalObject) {
    return __vela_native("deleteProperty", globalObject, name);
  }
  return true;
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
