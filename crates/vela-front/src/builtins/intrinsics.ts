// Last: the calls without `new` and the classes the VM itself needs (`__vela_intrinsics`).
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// `Object(x)`, `String(x)`, `Number(x)`, `Boolean(x)` and `Array(n)` run their constructors.
for (const Callable of [Object, Boolean, Number, String, Array]) {
  __vela_native("classCall", Callable, 1);
}

__vela_intrinsics(
  Error,
  TypeError,
  RangeError,
  ReferenceError,
  Array.prototype,
  String.prototype,
  Number.prototype,
  objectOperator,
  construct,
  Function.prototype,
);
__vela_native("setIntrinsic", 33, SyntaxError);
__vela_native("setIntrinsic", 40, mapStore);
__vela_native("setIntrinsic", 41, setStore);
__vela_native("setIntrinsic", 45, new Date(0));
__vela_native("setIntrinsic", 46, stringOf);
__vela_native("setIntrinsic", 47, globalObject);
__vela_native("setIntrinsic", 49, Symbol.isConcatSpreadable);
__vela_native("setIntrinsic", 50, noArguments);
__vela_native("setIntrinsic", 52, mappedNoArguments);
__vela_native("setIntrinsic", 53, { value: undefined, done: false });
__vela_native("setIntrinsic", 61, { status: "fulfilled", value: undefined });
__vela_native("setIntrinsic", 62, { status: "rejected", reason: undefined });
__vela_native("setIntrinsic", 63, Array.prototype.values);
__vela_native("setIntrinsic", 64, ArrayIterator.prototype);
__vela_native("setIntrinsic", 65, ArrayIterator.prototype.next);
__vela_native("setIntrinsic", 66, Symbol.iterator);
__vela_native("setIntrinsic", 67, Set.prototype);
__vela_native("setIntrinsic", 68, Set.prototype.values);
__vela_native("setIntrinsic", 69, SetIterator.prototype);
__vela_native("setIntrinsic", 70, SetIterator.prototype.next);
__vela_native("setIntrinsic", 54, storeSlot);
__vela_native("setIntrinsic", 55, nextIndexSlot);
__vela_native("setIntrinsic", 56, kindSlot);
__vela_native("setIntrinsic", 71, new Map());
__vela_native("setIntrinsic", 72, new Set());
__vela_native("setIntrinsic", 73, new WeakMap());
__vela_native("setIntrinsic", 74, new WeakSet());
__vela_native("setIntrinsic", 75, weakMapStore);
__vela_native("setIntrinsic", 76, weakSetStore);
__vela_native("setIntrinsic", 77, Set.prototype.add);
__vela_native("setIntrinsic", 78, Map.prototype.set);
__vela_native("setIntrinsic", 79, Map.prototype);
__vela_native("setIntrinsic", 80, Map.prototype.entries);
__vela_native("setIntrinsic", 81, MapIterator.prototype);
__vela_native("setIntrinsic", 82, MapIterator.prototype.next);
__vela_native("setIntrinsic", 83, String.prototype[Symbol.iterator]);
__vela_native("setIntrinsic", 84, StringIterator.prototype);
__vela_native("setIntrinsic", 85, StringIterator.prototype.next);
__vela_native("setIntrinsic", 86, IteratorBase.prototype);
__vela_native("setIntrinsic", 87, IteratorBase.prototype[Symbol.iterator]);
__vela_native("setIntrinsic", 88, Array);
__vela_native("setIntrinsic", 89, [].values());
__vela_native("setIntrinsic", 90, new Map().values());
__vela_native("setIntrinsic", 91, new Set().values());
__vela_native("setIntrinsic", 92, iteratedSlot);
__vela_native("setIntrinsic", 96, Object.prototype.valueOf);
__vela_native("setIntrinsic", 97, Symbol.toPrimitive);
__vela_native("setIntrinsic", 98, Object.prototype.toString);
__vela_native("setIntrinsic", 99, toPrimitiveRest);
__vela_native("setIntrinsic", 100, dateGuard);
__vela_native("setIntrinsic", 101, dateValue);
__vela_native("setIntrinsic", 103, ""[Symbol.iterator]());
__vela_native("setIntrinsic", 104, flatten);
__vela_native("setIntrinsic", 107, setArrayLength);
__vela_native("setIntrinsic", 108, primitiveSlot);
__vela_native("setIntrinsic", 109, regexpMatcher);
__vela_native("setIntrinsic", 122, { value: undefined, writable: true, enumerable: true, configurable: true });
__vela_native("setIntrinsic", 143, { promise: undefined, resolve: undefined, reject: undefined });
__vela_native("setIntrinsic", 123, { get: undefined, set: undefined, enumerable: true, configurable: true });
__vela_native("setIntrinsic", 124, new WeakRef({}));
__vela_native("setIntrinsic", 125, weakRefTarget);
const sampleHelperState = __vela_native("privateGet", iteratorTake.call([].values(), 0), helperSlot) as HelperState;
__vela_native("setIntrinsic", 126, helperSlot);
__vela_native("setIntrinsic", 127, helperNext);
__vela_native("setIntrinsic", 128, helperReturn);
__vela_native("setIntrinsic", 129, closeNormal);
__vela_native("setIntrinsic", 130, closeAbrupt);
__vela_native("setIntrinsic", 131, sampleHelperState);
__vela_native("setIntrinsic", 132, sampleHelperState.record);
__vela_native("setIntrinsic", 133, Error.prototype.toString);
__vela_native("setIntrinsic", 135, typedSpecies);
__vela_native("setIntrinsic", 136, isRawJSONSlot);
__vela_native("setIntrinsic", 137, jsonCircleError);
__vela_native("setIntrinsic", 138, Object.keys);

// The functions the VM can do itself, in the order of `ALL` in heap/direct.rs.
const sampleResolving = resolvingFunctions(undefined);
// A copy as Node's `uncurryThis` makes it, in one function: `bind.bind(call)(fn)` is a
// bound `call`, two calls deep, and slow to make. Named and sized as that one is.
// The VM calls `fn` itself (`Direct::Uncurried`).
function uncurry(fn: Callable): Callable {
  const uncurried = (self: unknown, ...args: unknown[]): unknown => __vela_call(fn, self, ...args);
  __vela_native("defineProperty", uncurried, "length", 1, 4);
  __vela_native("defineProperty", uncurried, "name", "bound call", 4);
  return uncurried;
}

const directFunctions: unknown[] = [
  RegExp.prototype.exec,
  RegExp.prototype.test,
  String.prototype.replace,
  Function.prototype.call,
  Array.isArray,
  Object.prototype.hasOwnProperty,
  Object.hasOwn,
  Object.keys,
  Object.assign,
  String.prototype.startsWith,
  String.prototype.endsWith,
  String.prototype.charAt,
  String.prototype.charCodeAt,
  String.prototype.codePointAt,
  String.prototype.toLowerCase,
  String.prototype.toUpperCase,
  Map.prototype.get,
  Map.prototype.has,
  Map.prototype.set,
  Set.prototype.has,
  Set.prototype.add,
  Array.prototype.map,
  Array.prototype.forEach,
  Array.prototype.filter,
  Array.prototype.some,
  Array.prototype.every,
  Array.prototype.find,
  Array.prototype.findIndex,
  Array.prototype.reduce,
  regexpLiteral,
  String.prototype.match,
  String.prototype.replaceAll,
  String.prototype.split,
  Date.now,
  Date.prototype.getTime,
  Date.prototype.valueOf,
  Date.prototype.toISOString,
  RegExp,
  Date,
  Array.prototype.push,
  Array.prototype.pop,
  Array.prototype.slice,
  Array.prototype.indexOf,
  Array.prototype.includes,
  Array.prototype.join,
  String.prototype.slice,
  String.prototype.indexOf,
  String.prototype.includes,
  Object.defineProperty,
  Object.freeze,
  Array.prototype.concat,
  decodeURI,
  decodeURIComponent,
  Function.prototype.apply,
  Reflect.apply,
  // The two functions `bind` makes closures of: one to construct, one not.
  boundConstructor,
  boundArrow,
  Object.getOwnPropertyDescriptor(Map.prototype, "size")?.get,
  Object.getOwnPropertyDescriptor(Set.prototype, "size")?.get,
  argumentsObject,
  sortItems,
  mappedArgumentsObject,
  stringOf,
  templateString,
  templatePart,
  MapIterator.prototype.next,
  SetIterator.prototype.next,
  Promise.prototype.then,
  Promise.prototype.catch,
  Promise.resolve,
  Promise.all,
  Promise.allSettled,
  Promise.race,
  Promise.prototype.finally,
  Promise,
  sampleResolving[0],
  sampleResolving[1],
  WeakMap.prototype.get,
  WeakMap.prototype.has,
  WeakMap.prototype.set,
  WeakMap.prototype.delete,
  WeakSet.prototype.add,
  WeakSet.prototype.has,
  WeakSet.prototype.delete,
  Map,
  Set,
  WeakMap,
  WeakSet,
  Map.prototype.delete,
  Set.prototype.delete,
  Object.fromEntries,
  Math.max,
  Math.min,
  Math.hypot,
  Math.abs,
  Math.acos,
  Math.acosh,
  Math.asin,
  Math.asinh,
  Math.atan,
  Math.atanh,
  Math.atan2,
  Math.ceil,
  Math.cbrt,
  Math.expm1,
  Math.clz32,
  Math.cos,
  Math.cosh,
  Math.exp,
  Math.floor,
  Math.f16round,
  Math.fround,
  Math.imul,
  Math.log,
  Math.log1p,
  Math.log2,
  Math.log10,
  Math.pow,
  Math.round,
  Math.sign,
  Math.sin,
  Math.sinh,
  Math.sqrt,
  Math.tan,
  Math.tanh,
  Math.trunc,
  Array.from,
  Map.prototype.values,
  Map.prototype.keys,
  Map.prototype.entries,
  Set.prototype.values,
  Set.prototype.entries,
  Array.prototype.values,
  Array.prototype.keys,
  Array.prototype.entries,
  Object.entries,
  Object.values,
  Array.prototype.toString,
  String,
  Number,
  Boolean,
  Object,
  parseInt,
  parseFloat,
  Number.prototype.toString,
  Number.prototype.toFixed,
  JSON.stringify,
  String.prototype.padStart,
  String.prototype.padEnd,
  ArrayIterator.prototype.next,
  StringIterator.prototype.next,
  Array.prototype.flat,
  Array.prototype.flatMap,
  Function.prototype.bind,
  BigInt,
  BigInt.asIntN,
  BigInt.asUintN,
  BigInt.prototype.toString,
  Array.prototype.fill,
  Array.prototype.reverse,
  Array.prototype.toReversed,
  Array.prototype.with,
  Array.prototype.toSpliced,
  Array.prototype.splice,
  Object.prototype.toString,
  Array.prototype.reduceRight,
  Array.prototype.findLast,
  Array.prototype.findLastIndex,
  String.prototype.localeCompare,
  String.prototype.search,
  generatorMethods.next,
  Date.prototype.getUTCFullYear,
  Date.prototype.getUTCMonth,
  Date.prototype.getUTCDate,
  Date.prototype.getUTCDay,
  Date.prototype.getUTCHours,
  Date.prototype.getUTCMinutes,
  Date.prototype.getUTCSeconds,
  Date.prototype.getUTCMilliseconds,
  IteratorBase.prototype[Symbol.iterator],
  Object.getOwnPropertyDescriptor(TypedArray.prototype, "length")?.get,
  Object.getOwnPropertyDescriptor(TypedArray.prototype, "byteLength")?.get,
  Object.getOwnPropertyDescriptor(TypedArray.prototype, "byteOffset")?.get,
  Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength")?.get,
  ...typedClasses,
  Date.prototype.getFullYear,
  Date.prototype.getMonth,
  Date.prototype.getDate,
  Date.prototype.getDay,
  Date.prototype.getHours,
  Date.prototype.getMinutes,
  Date.prototype.getSeconds,
  Date.prototype.getMilliseconds,
  Date.prototype.getTimezoneOffset,
  Date.UTC,
  Set.prototype.union,
  Set.prototype.intersection,
  Set.prototype.difference,
  Set.prototype.symmetricDifference,
  Set.prototype.isSubsetOf,
  Set.prototype.isSupersetOf,
  Set.prototype.isDisjointFrom,
  encodeURI,
  encodeURIComponent,
  DataView.prototype.getInt8,
  DataView.prototype.setInt8,
  DataView.prototype.getUint8,
  DataView.prototype.setUint8,
  DataView.prototype.getInt16,
  DataView.prototype.setInt16,
  DataView.prototype.getUint16,
  DataView.prototype.setUint16,
  DataView.prototype.getInt32,
  DataView.prototype.setInt32,
  DataView.prototype.getUint32,
  DataView.prototype.setUint32,
  DataView.prototype.getFloat16,
  DataView.prototype.setFloat16,
  DataView.prototype.getFloat32,
  DataView.prototype.setFloat32,
  DataView.prototype.getFloat64,
  DataView.prototype.setFloat64,
  DataView.prototype.getBigInt64,
  DataView.prototype.setBigInt64,
  DataView.prototype.getBigUint64,
  DataView.prototype.setBigUint64,
  Object.groupBy,
  String.prototype.matchAll,
  RegExpStringIterator.prototype.next,
  uncurry(Function.prototype.call),
  TypedArray.prototype.set,
  Array.prototype.lastIndexOf,
  Object.getOwnPropertyDescriptor,
  String.prototype.lastIndexOf,
  WeakRef,
  WeakRef.prototype.deref,
  Symbol,
  Array.prototype.unshift,
  Array.prototype.shift,
  iteratorToArray,
  iteratorForEach,
  iteratorReduce,
  iteratorSome,
  iteratorEvery,
  iteratorFind,
  Reflect.get,
  Reflect.set,
  Reflect.has,
  Reflect.ownKeys,
  Reflect.getPrototypeOf,
  TypedArray.prototype.fill,
  TypedArray.prototype.slice,
  Object.is,
  Object.getPrototypeOf,
  Object.getOwnPropertySymbols,
  Object.prototype.propertyIsEnumerable,
  functionHasInstance,
  Map.groupBy,
  Object.create,
  Object.getOwnPropertyDescriptor(TypedArray.prototype, "buffer")?.get,
  ArrayBuffer.prototype.transfer,
  Promise.withResolvers,
  String.prototype.repeat,
  getIterator,
  Proxy,
  proxyConstructor,
  proxyMethod,
  TypedArray.prototype.subarray,
  String.prototype.substring,
  Map.prototype.forEach,
  Set.prototype.forEach,
  String.fromCharCode,
  String.fromCodePoint,
  Object.getOwnPropertyDescriptors,
  Date.prototype.setDate,
  Date.prototype.setUTCDate,
  Date.prototype.setMonth,
  Date.prototype.setUTCMonth,
  Date.prototype.setFullYear,
  Date.prototype.setUTCFullYear,
  Date.prototype.setHours,
  Date.prototype.setUTCHours,
  Date.prototype.setMinutes,
  Date.prototype.setUTCMinutes,
  Date.prototype.setSeconds,
  Date.prototype.setUTCSeconds,
  Date.prototype.setMilliseconds,
  Date.prototype.setUTCMilliseconds,
  Number.isInteger,
  Number.isSafeInteger,
  Array,
  iterableOf,
  typedMapLoop,
  typedVisitLoop,
  typedFilterLoop,
  typedSomeLoop,
  typedEveryLoop,
  typedFindLoop,
  typedFindIndexLoop,
  typedReduceLoop,
  typedReduceRightLoop,
  typedFindLastLoop,
  typedFindLastIndexLoop,
];
for (let i = 0; i < directFunctions.length; i++) __vela_native("setDirect", i, directFunctions[i]);
