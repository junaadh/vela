// What the builtins can call that is not JavaScript: the VM's intrinsics. Only the
// prelude may call these; `tsc -p` this folder checks the builtins against them.

// The VM's native functions (vela-vm src/native.rs), one overload each: a name not
// listed here does not type-check.
// Math: primitives are converted to numbers; an object must have been.
declare function __vela_native(name: "abs", x: unknown): number;
declare function __vela_native(name: "acos", x: unknown): number;
declare function __vela_native(name: "acosh", x: unknown): number;
declare function __vela_native(name: "asin", x: unknown): number;
declare function __vela_native(name: "asinh", x: unknown): number;
declare function __vela_native(name: "atan", x: unknown): number;
declare function __vela_native(name: "atanh", x: unknown): number;
declare function __vela_native(name: "cbrt", x: unknown): number;
declare function __vela_native(name: "ceil", x: unknown): number;
declare function __vela_native(name: "clz32", x: unknown): number;
declare function __vela_native(name: "cos", x: unknown): number;
declare function __vela_native(name: "cosh", x: unknown): number;
declare function __vela_native(name: "exp", x: unknown): number;
declare function __vela_native(name: "expm1", x: unknown): number;
declare function __vela_native(name: "f16round", x: unknown): number;
declare function __vela_native(name: "floor", x: unknown): number;
declare function __vela_native(name: "fround", x: unknown): number;
declare function __vela_native(name: "log", x: unknown): number;
declare function __vela_native(name: "log10", x: unknown): number;
declare function __vela_native(name: "log1p", x: unknown): number;
declare function __vela_native(name: "log2", x: unknown): number;
declare function __vela_native(name: "round", x: unknown): number;
declare function __vela_native(name: "sign", x: unknown): number;
declare function __vela_native(name: "sin", x: unknown): number;
declare function __vela_native(name: "sinh", x: unknown): number;
declare function __vela_native(name: "sqrt", x: unknown): number;
declare function __vela_native(name: "tan", x: unknown): number;
declare function __vela_native(name: "tanh", x: unknown): number;
declare function __vela_native(name: "trunc", x: unknown): number;
declare function __vela_native(name: "atan2", a: unknown, b: unknown): number;
declare function __vela_native(name: "imul", a: unknown, b: unknown): number;
declare function __vela_native(name: "pow", a: unknown, b: unknown): number;
declare function __vela_native(name: "max", numbers: number[]): number;
declare function __vela_native(name: "min", numbers: number[]): number;
declare function __vela_native(name: "hypot", numbers: number[]): number;
declare function __vela_native(name: "random"): number;

// Conversions and strings.
declare function __vela_native(name: "toNumber", value: unknown): number;
declare function __vela_native(name: "toString", value: unknown): string;
declare function __vela_native(name: "parseInt", text: unknown, radix: unknown): number;
declare function __vela_native(name: "parseFloat", text: unknown): number;
declare function __vela_native(name: "numberToString", value: unknown, radix: unknown): string;
declare function __vela_native(name: "toFixed", value: unknown, digits: unknown): string;
declare function __vela_native(name: "toExponential" | "toPrecision", value: number, digits: number | undefined): string;
declare function __vela_native(name: "wrapString", target: object, text: string): void;
declare function __vela_native(name: "charCodeAt", text: unknown, index: unknown): number;
declare function __vela_native(name: "fromCharCode", code: unknown): string;
declare function __vela_native(name: "split", text: unknown, separator: unknown, limit: unknown): string[];
declare function __vela_native(name: "toLowerCase", text: unknown): string;
declare function __vela_native(name: "toUpperCase", text: unknown): string;
declare function __vela_native(name: "trim", text: unknown): string;
declare function __vela_native(name: "trimEnd", text: unknown): string;
/** The first surrogate at or after `from` that is no half of a pair, or -1. */
declare function __vela_native(name: "loneSurrogate", text: unknown, from: number): number;
declare function __vela_native(name: "trimStart", text: unknown): string;
declare function __vela_native(name: "collate", a: string, b: string, options: number): number;
declare function __vela_native(name: "normalize", text: unknown, form: number): string;

// Objects and properties. `flags`: writable 1, enumerable 2, configurable 4, accessor 8.
declare function __vela_native(name: "isArray", value: unknown): value is unknown[];
declare function __vela_native(name: "holey", value: unknown): boolean;
declare function __vela_native(name: "sortPresent", target: unknown, len: number): unknown[] | undefined;
declare function __vela_native(name: "sortHoles", target: unknown): number;
/** The next index after `at`, which `source` lacks, that it may have; `end` when it has none before. */
declare function __vela_native(name: "nextItem", source: unknown, at: number, end: number): number;
declare function __vela_native(name: "sortWrite", target: unknown, present: unknown[], len: number, holes: number): boolean;
// Replaces `count` elements from `start` with `items`; false, with nothing done, unless
// `array` is an array with no holes, accessors or restrictions.
declare function __vela_native(name: "spliceElements", array: unknown, start: number, count: number, items: unknown): boolean;
// Whether ArraySpeciesCreate makes a plain array for `value`, running nothing.
declare function __vela_native(name: "plainSpecies", value: unknown): boolean;
// Whether `value` is an array, and not a proxy for one.
declare function __vela_native(name: "arrayItself", value: unknown): value is unknown[];
declare function __vela_native(name: "arrayIterates", value: unknown): value is unknown[];
declare function __vela_native(name: "arraySpreads", value: unknown): value is unknown[];
// Whether `value` is no object or function: one instruction.
declare function __vela_native(name: "isPrimitive", value: unknown): value is string | number | bigint | boolean | symbol | null | undefined;
// `value[Symbol.iterator]` of an ordinary object with a function of its own there, read without
// running anything; `undefined` when `getIterator` has to see.
declare function __vela_native(name: "iteratorMethod", value: unknown): Function | undefined;
// What became of the iterator chain of the `Set` or `Map` with `store`: 0 when it is the
// library's, else 1 for a `Set` and 2 for a `Map`.
declare function __vela_native(name: "changedIteration", store: unknown[]): number;
// What `value`'s built-in iterator gives, in a fresh array, or `undefined` when only the
// iterator protocol can tell. `count` is how many to take, or omitted for the rest.
declare function __vela_native(name: "plainIterable", value: unknown, count?: number): unknown[] | undefined;
// Defines the next element of `array`, one of the library's own: no setter or read-only index
// of a prototype is asked, as `push` would.
declare function __vela_native(name: "appendElement", array: unknown[], value: unknown): void;
declare function __vela_native(name: "arrayDirect", value: unknown): value is unknown[];
declare function __vela_native(name: "arraySetup", cls: unknown, speciesGetter: unknown, species: symbol): void;
declare function __vela_native(name: "armNewTarget", object: unknown, target: unknown): void;
declare function __vela_native(name: "privateHas", target: unknown, key: symbol): boolean;
declare function __vela_native(name: "privateGet", target: unknown, key: symbol): unknown;
declare function __vela_native(name: "privateSet", target: unknown, key: symbol, value: unknown): unknown;
declare function __vela_native(name: "privateAdd", target: unknown, key: symbol, value: unknown, method?: true): void;
// The function that is running, asked before it calls another.
declare function __vela_native(name: "callee"): Function;
declare function __vela_native(name: "newBound", parts: unknown[]): (...args: unknown[]) => unknown;
declare function __vela_native(name: "boundParts", f: Function): unknown[];
declare function __vela_native(name: "ordinaryHasInstance", target: unknown, value: unknown): boolean;
declare function __vela_native(name: "functionSource", value: unknown): string | null | undefined;
// The VM's own array method `name` on `array` (`push`, `pop`, `slice`, `indexOf`, `includes`).
declare function __vela_native(name: "arrayBuiltin", array: unknown, method: string, args: unknown[]): any;
declare function __vela_native(name: "deleteProperty", target: unknown, key: PropertyKey): boolean;
declare function __vela_native(name: "deletePlain", target: unknown, key: string): boolean;
declare function __vela_native(name: "keys", value: unknown): string[];
/** Own string keys; with `notIndexes`, without the array indexes. */
declare function __vela_native(name: "ownNames", value: unknown, notIndexes?: boolean): string[];
declare function __vela_native(name: "ownSymbols", value: unknown): symbol[];
declare function __vela_native(name: "propertyFlags", target: unknown, key: PropertyKey): number;
declare function __vela_native<T>(name: "defineProperty", target: T, key: PropertyKey, value: unknown, flags: number): T;
declare function __vela_native<T>(name: "defineAccessor", target: T, key: PropertyKey, get: unknown, set: unknown, which: number, flags: number): T;
declare function __vela_native(name: "accessorPair", target: unknown, key: PropertyKey): [unknown, unknown];
declare function __vela_native(name: "ownSnapshot", target: object): unknown[];
declare function __vela_native(name: "makeProxy", target: unknown, handler: unknown): object;
declare function __vela_native(name: "proxyRecord", value: unknown): [object | null, object | null] | undefined;
declare function __vela_native(name: "revokeProxy", proxy: unknown): void;
declare function __vela_native(name: "settleProxy", proxy: object): void;
declare function __vela_native<T>(name: "restrict", value: T, level: number): T;
declare function __vela_native(name: "argumentsObject", made: object, values: unknown[]): object;
declare function __vela_native(name: "restricted", value: unknown, level: number): boolean;
declare function __vela_native(name: "prototypeOf", value: unknown): object | null;
/** For `%Name(…)` calls: whether two objects have the same properties, added in the same order and with
 * the same attributes; a collection at the next safe point; a line that tells what a value is. */
declare function __vela_native(name: "sameShape", one: unknown, other: unknown): boolean;
declare function __vela_native(name: "collectGarbage"): void;
declare function __vela_native(name: "debugPrint", value: unknown): void;
/** An object as V8's messages show it (`#<Point>`), without running a getter. */
declare function __vela_native(name: "objectText", value: unknown): string;
declare function __vela_native(name: "constructorName", value: unknown): string | undefined;
declare function __vela_native(name: "noteConstructor", object: unknown, callee: unknown): void;
declare function __vela_native<T>(name: "setPrototype", target: T, proto: object | null): T;
declare function __vela_native(name: "createObject", proto: object | null): object;
declare function __vela_native(name: "taskState", generator: unknown): number | undefined;
declare function __vela_native(name: "taskEnd", generator: unknown): void;
declare function __vela_native(name: "newGenerator", callee: unknown): object;
declare function __vela_native(name: "drainInto", value: unknown, out: unknown[]): boolean;
declare function __vela_native(name: "newAsyncGenerator", proto: object, record: object): object;
declare function __vela_native(name: "asyncGeneratorRecord", generator: unknown): object | undefined;
declare function __vela_native(name: "isConstructor", value: unknown): boolean;
declare function __vela_native(name: "getterOf", target: unknown, key: PropertyKey): unknown;

// Promises and the microtask queue (vela-vm src/heap/promise.rs).
declare function __vela_native(name: "promiseSetup", cls: unknown, then: unknown, speciesGetter: unknown): void;
declare function __vela_native(name: "promiseInit", promise: unknown): void;
declare function __vela_native(name: "newPromise"): object;
declare function __vela_native(name: "isPromise", value: unknown): boolean;
/** 0 not a function, 1 ordinary, 2 generator, 3 async, 4 async generator. */
declare function __vela_native(name: "functionKind", value: unknown): number;
declare function __vela_native(name: "functionSloppy", value: unknown): boolean;
// V8's Promise::State: 0 pending, 1 fulfilled, 2 rejected; and what a settled one holds.
declare function __vela_native(name: "promiseState", promise: unknown): number;
declare function __vela_native(name: "promiseHandled", promise: unknown): boolean;
declare function __vela_native(name: "promiseResult", promise: unknown): unknown;
declare function __vela_native(name: "promiseMarkHandled", promise: unknown): void;
declare function __vela_native(name: "promiseTrack", promise: unknown): void;
declare function __vela_native(name: "promiseTracked" | "promiseTell", promise: unknown): boolean;
declare function __vela_native(name: "performThen", promise: unknown, onFulfilled: unknown, onRejected: unknown, derived: unknown, resolve: unknown, reject: unknown): void;
declare function __vela_native(name: "promiseFulfill", promise: unknown, value: unknown): void;
declare function __vela_native(name: "promiseReject", promise: unknown, reason: unknown): void;
declare function __vela_native(name: "promiseResolveFast", promise: unknown, resolution: unknown): boolean;
declare function __vela_native(name: "promiseSettle", promise: unknown, value: unknown, rejected: boolean): boolean;
declare function __vela_native(name: "noteHooks", any: boolean, resolve: boolean): void;
declare function __vela_native(name: "takeSettled"): object | undefined;
declare function __vela_native(name: "enqueueThenable", promise: unknown, thenable: unknown, then: unknown): void;
declare function __vela_native(name: "enqueueCallback", callback: unknown): void;
declare function __vela_native(name: "jsonParse", text: string, sources: boolean): unknown[] | string;
declare function __vela_native(name: "jsonQuote", text: string): string;
declare function __vela_native(name: "dateNow"): number;
declare function __vela_native(name: "dateOffset", time: number, local: boolean): number;
declare function __vela_native(name: "zoneInfo", zone: undefined, time: number, renamed: boolean): [string | undefined, number, boolean];
declare function __vela_native(name: "dateFormat", zone: undefined, time: number, pattern: string, standard?: string, daylight?: string): string | undefined;
declare function __vela_native(name: "dateParse", text: string): number;
declare function __vela_native(name: "dateIso", time: number): string;
declare function __vela_native(name: "protoGuard", object: object): unknown[];
declare function __vela_native(name: "regexpLiteral", made: RegExp, source: string, flags: string): RegExp | string;
declare function __vela_native(name: "regexpPlain", regexp: unknown, guard: unknown[], made: unknown): boolean;
declare function __vela_native(name: "regexpCompile", source: string, flags: string): number | string;
declare function __vela_native(name: "regexpExec", matcher: number, subject: string, from: number): unknown[] | null;
declare function __vela_native(name: "regexpLegacy", kind: number): string;
declare function __vela_native(name: "regexpLegacy", kind: number, input: string): void;
declare function __vela_native(name: "regexpLegacySet", subject: string, found: unknown[]): void;
declare function __vela_native(name: "traceCombination", element: unknown, promise: unknown, which: number, index: number): void;
declare function __vela_native(name: "nextJob", slots: unknown[], threw: boolean, result: unknown): number;
declare function __vela_native(name: "nextUnhandled", slots: unknown[]): boolean;
declare function __vela_native(name: "awaitPromise", owner: object, promise: unknown, reaction: object | undefined): void;

// Timers and the event loop (vela-vm src/heap/timers.rs).
declare function __vela_native(name: "timerStart", timeout: object, delay: number, refed: boolean, start: number): number;
declare function __vela_native(name: "timerClear", record: number): void;
declare function __vela_native(name: "timerRef", record: number, refed: boolean): void;
declare function __vela_native(name: "timerDue", now: number): object | undefined;
declare function __vela_native(name: "loopNow", first: boolean): number;

// Classes and the VM's own registrations.
declare function __vela_native(name: "withoutPrototype", cls: object): void;
declare function __vela_native(name: "classCall", cls: object, kind: number): void;
declare function __vela_native(name: "classParent", cls: object, parent: object | undefined): void;
declare function __vela_native(name: "setIntrinsic", index: number, value: unknown): void;
declare function __vela_native(name: "getIntrinsic", index: number): unknown;
declare function __vela_native(name: "setDirect", which: number, callee: unknown): void;
declare function __vela_native(name: "bigintFrom", value: unknown, fromNumber: boolean): bigint | undefined;
declare function __vela_native(name: "bigintToNumber", value: bigint): number;
declare function __vela_native(name: "bigintToString", value: bigint, radix: number): string;
declare function __vela_native(name: "bigintAsN", bits: number, value: bigint, signed: boolean): bigint;

// Symbols. TypeScript gives a fresh `unique symbol` type only to `Symbol()` calls, so
// a private slot (`const slot: unique symbol = ...`) needs `any` here.
declare function __vela_native(name: "newSymbol", description: string | undefined): symbol;
declare function __vela_native(name: "newPrivateSymbol", description: string): any;
declare function __vela_native(name: "symbolDescription", symbol: unknown): string | undefined;

// `Map` and `Set` stores (vela-vm src/heap/collections.rs).
declare function __vela_native(name: "collectionStore", collection: unknown): unknown[] | undefined;
declare function __vela_native(name: "collectionNew", stride: number, weak?: boolean): unknown[];
// `WeakRef` and `FinalizationRegistry` (vela-vm src/heap/weak.rs). A cell is named by its place.
declare function __vela_native(name: "weakNew", target: unknown): unknown[];
declare function __vela_native(name: "weakGet", store: unknown[]): unknown;
declare function __vela_native(name: "registryNew", callback: unknown): unknown[];
declare function __vela_native(name: "registryAdd", store: unknown[], target: unknown, held: unknown, token: unknown): number;
declare function __vela_native(name: "registryHas", store: unknown[], at: number, token: unknown): boolean;
declare function __vela_native(name: "registryRemove", store: unknown[], at: number, token: unknown): boolean;
/** The next callback to call for a target that died, and its held value, in `slots`. */
declare function __vela_native(name: "nextFinalized", slots: unknown[]): boolean;
declare function __vela_native(name: "collectionGet", store: unknown[], key: unknown): unknown;
declare function __vela_native(name: "collectionHas", store: unknown[], key: unknown): boolean;
declare function __vela_native(name: "collectionSet", store: unknown[], key: unknown, value: unknown): unknown[];
declare function __vela_native(name: "collectionDelete", store: unknown[], key: unknown): boolean;
declare function __vela_native(name: "collectionClear", store: unknown[]): void;
declare function __vela_native(name: "collectionSize", store: unknown[]): number;
declare function __vela_native(name: "collectionNext", store: unknown[], from: number): number;
declare function __vela_native(name: "collectionPin", store: unknown[], delta: number): void;

// ArrayBuffer bytes and views (vela-vm src/heap/buffers.rs). A view's kind is its element
// kind (0 Int8 … 9 Float64), or 255 for a DataView; -1 off a view.
// The active `vm` context, or `undefined` in the main realm.
declare function __vela_native(name: "currentRealm"): unknown;
declare function __vela_native(name: "timersRefed"): number;
declare function __vela_native(name: "setRealm", context: unknown): void;
/** Gives `object` a structure of its own, so that code that cached where its properties are looks again. */
declare function __vela_native(name: "renewStructure", object: object): void;
declare function __vela_native(name: "bufferNew", target: object, byteLength: number, shared?: boolean): object;
declare function __vela_native(name: "bufferLength", value: unknown): number;
declare function __vela_native(name: "bufferDetached", value: unknown): number;
declare function __vela_native(name: "bufferPin", buffer: unknown): void;
declare function __vela_native(name: "bufferMoves", value: unknown): number;
declare function __vela_native(name: "bufferShared", value: unknown): boolean;
declare function __vela_native(name: "bufferResize", buffer: unknown, byteLength: number): void;
declare function __vela_native(name: "bufferCopy", source: unknown, from: number, target: unknown, to: number, count: number): void;
declare function __vela_native(name: "bufferTransfer", source: unknown, target: unknown, byteLength: number): void;
declare function __vela_native(name: "viewNew", target: object, kind: number, buffer: unknown, byteOffset: number, length: number, track?: boolean): object;
declare function __vela_native(name: "viewOutOfBounds", value: unknown): boolean;
declare function __vela_native(name: "viewTracks", value: unknown): boolean;
declare function __vela_native(name: "viewKind", value: unknown): number;
declare function __vela_native(name: "atomicsUpdate", array: unknown, how: number, index: unknown, value: unknown, other: unknown): number | bigint | undefined;
declare function __vela_native(name: "atomicsWait", array: unknown, index: number, value: number | bigint, ms: number): number;
declare function __vela_native(name: "atomicsNotify", array: unknown, index: number, count: number): number;
declare function __vela_native(name: "viewBuffer", value: unknown): any;
declare function __vela_native(name: "viewOffset", value: unknown): number;
declare function __vela_native(name: "viewLength", value: unknown): number;
declare function __vela_native(name: "viewShow", value: unknown): void;
declare function __vela_native(name: "viewHasBuffer", value: unknown): boolean;
declare function __vela_native(name: "typedIndex", target: unknown, key: PropertyKey): number | undefined;
declare function __vela_native(name: "typedSet", target: unknown, index: unknown, value: number): void;
declare function __vela_native(name: "typedCopy", source: unknown, from: number, target: unknown, to: number, count: number): void;
declare function __vela_native(name: "typedFill", target: unknown, value: number, start: number, end: number): void;
declare function __vela_native(name: "typedSort", target: unknown): unknown;
declare function __vela_native(name: "dataGet", view: unknown, kind: number, byteOffset: number, littleEndian: boolean): number;
declare function __vela_native(name: "dataSet", view: unknown, kind: number, byteOffset: number, value: number, littleEndian: boolean): void;

/** `f` called with `this` = `thisArg`. */
declare function __vela_call<A extends unknown[], R>(f: (...args: A) => R, thisArg: unknown, ...args: A): R;
declare function __vela_call(f: unknown, thisArg: unknown, ...args: unknown[]): unknown;
/** Registers the classes the VM itself needs, in the order it expects. */
declare function __vela_intrinsics(...classes: unknown[]): void;
// The target Node version, major * 10000 + minor * 100 + patch: the compiler writes the
// number in place of this name (see `Compiler::prelude`).
declare const __vela_node_version: number;
/** The main module's URL, `""` when it is no ES module. */
declare const __vela_entry_url: string;
// Runs suspended generator `generator`, sending `value` with `mode` (0 next, 1 throw,
// 2 return): what it yields, or returns.
declare function __vela_resume(generator: unknown, value: unknown, mode: number): unknown;
/** The JavaScript stack at the call. */
declare function __vela_native(name: "iterated", value: unknown): string | undefined;
declare function __vela_native(name: "captureFrames", constructorOpt?: unknown): number[] | undefined;
declare function __vela_native(name: "errorInit", target: object, constructorOpt?: unknown): void;
declare function __vela_native(name: "formatFrames", ids: number[]): string;
declare function __vela_native(name: "frameParts", id: number): unknown[] | undefined;
/** What the host reports of a throw nothing handled: see `uncaughtReport`. */
declare function __vela_native(name: "uncaughtReport", report: unknown[]): void;
declare function __vela_stack(): string;

// What the VM itself answers on arrays and strings, beside the methods the builtins'
// classes define: these merge into those classes' instance types.
interface Array<T> {
  length: number;
  [index: number]: T;
  push(...items: T[]): number;
  pop(): T | undefined;
  join(separator?: string): string;
  indexOf(search: T, fromIndex?: number): number;
  includes(search: T, fromIndex?: number): boolean;
  slice(start?: number, end?: number): T[];
}

interface String {
  readonly length: number;
  readonly [index: number]: string;
  indexOf(search: string, position?: number): number;
  includes(search: string, position?: number): boolean;
  slice(start?: number, end?: number): string;
}

interface Function {
  readonly name: string;
  readonly length: number;
  call(this: Function, thisArg?: unknown, ...args: unknown[]): unknown;
  apply(this: Function, thisArg?: unknown, args?: ArrayLike<unknown> | null): unknown;
  bind(this: Function, thisArg?: unknown, ...bound: unknown[]): (...args: unknown[]) => unknown;
  toString(): string;
}

interface ArrayLike<T> {
  readonly length: number;
  readonly [index: number]: T;
}

type PropertyKey = string | number | symbol;

type Record<K extends keyof any, T> = { [P in K]: T };

// Global types the checker requires that the builtins do not define yet.
interface IArguments {
  readonly length: number;
  [index: number]: unknown;
}
interface RegExp {}
interface PromiseLike<T> {
  then(onfulfilled: (value: T) => unknown, onrejected?: (reason: unknown) => unknown): unknown;
}
// What `strictBindCallApply` types `call`, `apply` and `bind` against.
interface CallableFunction extends Function {}
interface NewableFunction extends Function {}

// What `async function*` returns, as TypeScript names it (primordials.ts makes one).
interface AsyncIterableIterator<T> {
  readonly [Symbol.toStringTag]?: T;
}
