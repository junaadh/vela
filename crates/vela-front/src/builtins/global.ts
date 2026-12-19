// `globalThis` (and Node's `global`): the global object, holding the built-ins as
// non-enumerable properties, as Node's does. Vela binds names to slots when it compiles,
// so the object matters for what is not declared anywhere: a read, `typeof` or
// assignment of such a name looks it up here when it runs (`%global_get`,
// `%global_typeof`, `%global_set`), which is how `globalThis.x = 1; x` reads 1.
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
  BigInt,
  BigInt64Array,
  BigUint64Array,
  Boolean,
  DataView,
  Date,
  Error,
  EvalError,
  Float16Array,
  Float32Array,
  Float64Array,
  Function,
  Int16Array,
  Int32Array,
  Int8Array,
  Map,
  Number,
  Object,
  Promise,
  RangeError,
  ReferenceError,
  RegExp,
  Set,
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
  process,
}, 5);
__vela_native("defineProperty", globalObject, "globalThis", globalObject, 5);
__vela_native("defineProperty", globalObject, "undefined", undefined, 0);
__vela_native("defineProperty", globalObject, "NaN", NaN, 0);
__vela_native("defineProperty", globalObject, "Infinity", Infinity, 0);

// Node bootstrap records the realm's initial eval. A local replacement is
// still an ordinary function and must receive only the original argument.
const evalIntrinsic = { value: undefined as unknown };
const directEvalBinding = (fn: (code: string) => unknown, code: string, read: () => unknown): unknown =>
  fn === evalIntrinsic.value ? read() : fn(code);

// A read of a name nothing declares: the global object's property, else a
// ReferenceError.
const globalGet = (name: string): unknown => {
  if (!(name in globalObject)) {
    throw new ReferenceError(name + " is not defined");
  }
  return globalObject[name];
};

// `typeof` such a name: "undefined" when the global object has none.
const globalTypeof = (name: string): string => (name in globalObject ? typeof globalObject[name] : "undefined");

// An assignment to such a name: the global object's property when it has one; else a
// ReferenceError, as in strict code.
const globalSet = (name: string, value: unknown): unknown => {
  if (!(name in globalObject)) {
    throw new ReferenceError(name + " is not defined");
  }
  globalObject[name] = value;
  return value;
};
