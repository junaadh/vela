// `ArrayBuffer`, the typed arrays and `DataView`. The bytes live in the VM (vela-vm
// src/heap/buffers.rs), which also reads and writes elements (`a[i]`): here are the
// constructors, their checks and the methods.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// What `super` passes so that only the typed array classes construct a `TypedArray`.
const typedToken: unique symbol = __vela_native("newPrivateSymbol", "TypedArray");
// Per element kind (the VM's code is the position): the constructor's name and size.
const typedNames = ["Int8Array", "Uint8Array", "Uint8ClampedArray", "Int16Array", "Uint16Array", "Int32Array", "Uint32Array", "Float16Array", "Float32Array", "Float64Array", "BigInt64Array", "BigUint64Array"];
const typedSizes = [1, 1, 1, 2, 2, 4, 4, 2, 4, 8, 8, 8];
// The first BigInt kind: kinds from here hold BigInts.
const BIGINT_KIND = 10;
// The constructors, by kind, filled in below.
const typedClasses: (new (count: number) => TypedArray)[] = [];
// The view kind of a `DataView`.
const DATA_VIEW_KIND = 255;
// What `bufferMoves` gives for a buffer that no program detaches.
const MOVES_NOWHERE = 2;
// The largest buffer, in bytes, as the VM allows.
const MAX_BUFFER_BYTES = 2147483648;

// What the methods read and write: numbered elements.
interface Elements {
  [index: number]: number;
}

// ToIndex: a non-negative integer, or a `RangeError` with `message`.
function toIndex(value: unknown, message: string): number {
  if (value === undefined) {
    return 0;
  }
  const n = toInteger(value);
  if (n < 0 || n > 9007199254740991) {
    throw new RangeError(message);
  }
  return n;
}

// `maxByteLength` of a resizable ArrayBuffer or growable SharedArrayBuffer.
// A buffer that is not in this map has a fixed length.
const bufferMaxBytes = new WeakMap<object, number>();
__vela_native("setIntrinsic", 117, bufferMaxBytes);

// The `maxByteLength` option of an ArrayBuffer or SharedArrayBuffer constructor.
function maxByteLengthOption(options: unknown, byteLength: number): number | undefined {
  if (options === undefined || options === null || typeof options !== "object") {
    return undefined;
  }
  const max = (options as { maxByteLength?: unknown }).maxByteLength;
  if (max === undefined) {
    return undefined;
  }
  const n = toIndex(max, "Invalid array buffer max length");
  if (n < byteLength) {
    throw new RangeError("ArrayBuffer length exceeds maxByteLength");
  }
  return n;
}

// The byte length of ArrayBuffer `value`, for `method`'s receiver check.
function bufferLengthOf(value: unknown, method: string): number {
  const len: number = __vela_native("bufferLength", value);
  if (len < 0 || __vela_native("bufferShared", value)) {
    throw new TypeError("Method " + method + " called on incompatible receiver " + describeReceiver(value));
  }
  return len;
}

function sharedLengthOf(value: unknown, method: string): number {
  if (!__vela_native("bufferShared", value)) {
    throw new TypeError("Method " + method + " called on incompatible receiver " + describeReceiver(value));
  }
  return __vela_native("bufferLength", value);
}

class ArrayBuffer {
  constructor(byteLength?: unknown, options: unknown = undefined) {
    if (this === undefined) {
      throw new TypeError("Constructor ArrayBuffer requires 'new'");
    }
    const len = toIndex(byteLength, "Invalid array buffer length");
    __vela_native("bufferNew", this, len);
    const max = maxByteLengthOption(options, len);
    if (max !== undefined) {
      __vela_call(weakMapSet, bufferMaxBytes, this, max);
    }
  }
  static get [Symbol.species](): unknown {
    return this;
  }
  static isView(value: unknown): boolean {
    return __vela_native("viewKind", value) >= 0;
  }
  get byteLength(): number {
    return bufferLengthOf(this, "get ArrayBuffer.prototype.byteLength");
  }
  slice(start: unknown, end: unknown): ArrayBuffer {
    const len = bufferLengthOf(this, "ArrayBuffer.prototype.slice");
    if (__vela_native("bufferDetached", this) === 1) {
      throw new TypeError("Cannot perform ArrayBuffer.prototype.slice on a detached ArrayBuffer");
    }
    const first = relative(start, len, 0);
    const last = relative(end, len, len);
    const count = last > first ? last - first : 0;
    const C = speciesOf((this as Properties).constructor, ArrayBuffer) as new (length: number) => ArrayBuffer;
    const out = new C(count);
    const made = bufferLengthOf(out, "ArrayBuffer.prototype.slice");
    if (out === this) {
      throw new TypeError("ArrayBuffer subclass returned this from species constructor");
    }
    if (made < count) {
      throw new TypeError("Derived ArrayBuffer constructor created a buffer which was too small");
    }
    // A conversion or the species constructor may have detached or shrunk this one.
    if (__vela_native("bufferDetached", this) === 1) {
      throw new TypeError("Cannot perform ArrayBuffer.prototype.slice on a detached ArrayBuffer");
    }
    const left = bufferLengthOf(this, "ArrayBuffer.prototype.slice") - first;
    if (left > 0) {
      __vela_native("bufferCopy", this, first, out, 0, left < count ? left : count);
    }
    return out;
  }
  get maxByteLength(): number {
    const len = bufferLengthOf(this, "get ArrayBuffer.prototype.maxByteLength");
    // A detached buffer stays resizable, with nothing left to grow to.
    return __vela_native("bufferDetached", this) === 1 ? 0 : (__vela_call(weakMapGet, bufferMaxBytes, this) ?? len);
  }
  get resizable(): boolean {
    bufferLengthOf(this, "get ArrayBuffer.prototype.resizable");
    return __vela_call(weakMapHas, bufferMaxBytes, this);
  }
  resize(newLength: unknown): void {
    bufferLengthOf(this, "ArrayBuffer.prototype.resize");
    const max = __vela_call(weakMapGet, bufferMaxBytes, this);
    if (max === undefined) {
      throw new TypeError("Method ArrayBuffer.prototype.resize called on incompatible receiver " + describeReceiver(this));
    }
    const len = toIndex(newLength, "ArrayBuffer.prototype.resize: Invalid length parameter");
    if (__vela_native("bufferDetached", this) === 1) {
      throw new TypeError("Cannot perform ArrayBuffer.prototype.resize on a detached ArrayBuffer");
    }
    if (len > max) {
      throw new RangeError("ArrayBuffer.prototype.resize: Invalid length parameter");
    }
    __vela_native("bufferResize", this, len);
  }
  get detached(): boolean {
    bufferLengthOf(this, "get ArrayBuffer.prototype.detached");
    return __vela_native("bufferDetached", this) === 1;
  }
  transfer(newLength: unknown = undefined): ArrayBuffer {
    return transferBuffer(this, newLength, true, "transfer");
  }
  transferToFixedLength(newLength: unknown = undefined): ArrayBuffer {
    return transferBuffer(this, newLength, false, "transferToFixedLength");
  }
}

// ArrayBufferCopyAndDetach: brand, ToIndex, detached, then max for `transfer`.
function transferBuffer(buffer: ArrayBuffer, newLength: unknown, keepMax: boolean, method: string): ArrayBuffer {
  const old = bufferLengthOf(buffer, "ArrayBuffer.prototype." + method);
  let len = old;
  if (newLength !== undefined) {
    const n = toInteger(newLength);
    if (n < 0) {
      throw new RangeError("Invalid array buffer length");
    }
    if (n > 9007199254740991) {
      throw new RangeError("ArrayBuffer.prototype." + method + ": Invalid length parameter");
    }
    len = n;
  }
  if (__vela_native("bufferDetached", buffer) === 1) {
    throw new TypeError("Cannot perform ArrayBuffer.prototype." + method + " on a detached ArrayBuffer");
  }
  if (__vela_native("bufferMoves", buffer) === MOVES_NOWHERE) {
    throw new TypeError("ArrayBuffer is not detachable and could not be cloned.");
  }
  const max = __vela_call(weakMapGet, bufferMaxBytes, buffer);
  if (keepMax && max !== undefined && len > max) {
    throw new RangeError("Invalid array buffer length");
  }
  // At an unchanged length the bytes move, so the new buffer starts with none of its own.
  const out = new ArrayBuffer(len === __vela_native("bufferLength", buffer) ? 0 : len);
  __vela_native("bufferTransfer", buffer, out, len);
  if (keepMax && max !== undefined) {
    __vela_call(weakMapSet, bufferMaxBytes, out, max);
  }
  return out;
}
__vela_native("defineProperty", ArrayBuffer.prototype, Symbol.toStringTag, "ArrayBuffer", 4);
__vela_native("defineProperty", ArrayBuffer.prototype.transfer, "length", 0, 4);
__vela_native("defineProperty", ArrayBuffer.prototype.transferToFixedLength, "length", 0, 4);
__vela_native("classCall", ArrayBuffer, 1);

// SharedArrayBuffer uses the same byte storage as ArrayBuffer, so views and `Buffer` can
// read the bytes through `bufferLength`; `bufferShared` tells them apart.
class SharedArrayBuffer {
  constructor(byteLength?: unknown, options: unknown = undefined) {
    if (this === undefined) {
      throw new TypeError("Constructor SharedArrayBuffer requires 'new'");
    }
    const len = toIndex(byteLength, "Invalid array buffer length");
    __vela_native("bufferNew", this, len, true);
    const max = maxByteLengthOption(options, len);
    if (max !== undefined) {
      __vela_call(weakMapSet, bufferMaxBytes, this, max);
    }
  }
  static get [Symbol.species](): unknown {
    return this;
  }
  get byteLength(): number {
    return sharedLengthOf(this, "get SharedArrayBuffer.prototype.byteLength");
  }
  get maxByteLength(): number {
    const len = sharedLengthOf(this, "get SharedArrayBuffer.prototype.maxByteLength");
    return __vela_call(weakMapGet, bufferMaxBytes, this) ?? len;
  }
  get growable(): boolean {
    sharedLengthOf(this, "get SharedArrayBuffer.prototype.growable");
    return __vela_call(weakMapHas, bufferMaxBytes, this);
  }
  grow(newLength: unknown): void {
    const old = sharedLengthOf(this, "SharedArrayBuffer.prototype.grow");
    const max = __vela_call(weakMapGet, bufferMaxBytes, this);
    if (max === undefined) {
      throw new TypeError("Method SharedArrayBuffer.prototype.grow called on incompatible receiver " + describeReceiver(this));
    }
    const len = toIndex(newLength, "SharedArrayBuffer.prototype.grow: Invalid length parameter");
    if (len > max || len < old) {
      throw new RangeError("SharedArrayBuffer.prototype.grow: Invalid length parameter");
    }
    __vela_native("bufferResize", this, len);
  }
  slice(start: unknown, end: unknown): SharedArrayBuffer {
    const len = sharedLengthOf(this, "SharedArrayBuffer.prototype.slice");
    const first = relative(start, len, 0);
    const last = relative(end, len, len);
    const count = last > first ? last - first : 0;
    const C = speciesOf((this as Properties).constructor, SharedArrayBuffer) as new (length: number) => SharedArrayBuffer;
    const out = new C(count);
    const made = sharedLengthOf(out, "SharedArrayBuffer.prototype.slice");
    if (out === this) {
      throw new TypeError("SharedArrayBuffer subclass returned this from species constructor");
    }
    if (made < count) {
      throw new TypeError("Derived SharedArrayBuffer constructor created a buffer which was too small");
    }
    __vela_native("bufferCopy", this, first, out, 0, count);
    return out;
  }
}
__vela_native("defineProperty", SharedArrayBuffer.prototype, Symbol.toStringTag, "SharedArrayBuffer", 4);
__vela_native("classCall", SharedArrayBuffer, 1);

// `value` converted for an element of `kind`: ToBigInt for the BigInt kinds, else ToNumber.
function elementOf(kind: number, value: unknown): number {
  return kind >= BIGINT_KIND ? (toBigInt(value) as unknown as number) : toNumber(value);
}

// The length of typed array `value`, which must be one. `name` is the method in the
// out-of-bounds error (`findLastIndex` reports `findIndexLast`; `subarray` is Construct).
function typedLength(value: unknown, name = ""): number {
  const kind: number = __vela_native("viewKind", value);
  if (kind < 0 || kind === DATA_VIEW_KIND) {
    throw new TypeError("this is not a typed array.");
  }
  // A detached buffer leaves its views out of bounds too.
  if (__vela_native("viewOutOfBounds", value)) {
    const method = name === "" ? "a TypedArray method" : "%TypedArray%.prototype." + name;
    const tail = name === "keys" || name === "reduce" ? "detached ArrayBuffer" : "detached or out-of-bounds ArrayBuffer";
    throw new TypeError("Cannot perform " + method + " on a " + tail);
  }
  return __vela_native("viewLength", value);
}

// A getter's receiver check: the kind of typed array `value`.
function typedKindFor(value: unknown, getter: string): number {
  const kind: number = __vela_native("viewKind", value);
  if (kind < 0 || kind === DATA_VIEW_KIND) {
    throw new TypeError(
      "Method get " + (getter === "buffer" ? "%TypedArray%" : "TypedArray") + ".prototype." + getter + " called on incompatible receiver " + describeReceiver(value),
    );
  }
  return kind;
}

// Whether a typed array of the library's own classes asks for its species. As V8, which does once
// a class of a kind has one of its own, or its prototype another `constructor`: a change of
// `%TypedArray%`'s alone it does not see.
function looksForSpecies(): boolean {
  if (__vela_native("getterOf", TypedArray, Symbol.species) === typedSpecies) return false;
  for (let kind = 0; kind < typedClasses.length; kind++) {
    const made = typedClasses[kind] as unknown as { prototype: object };
    if (ownFlags(made, Symbol.species) >= 0) return true;
    const constructor = ownDescriptor(made.prototype, "constructor");
    if (constructor === undefined || constructor.value !== made) return true;
  }
  return false;
}

// SpeciesConstructor of a typed array: `like`'s `constructor[Symbol.species]` (a
// subclass, say), else its own kind's constructor (`undefined` then).
function typedSpeciesOf(like: unknown): (new (...args: unknown[]) => TypedArray) | undefined {
  const fallback = typedClasses[__vela_native("viewKind", like)];
  const C = (like as Properties).constructor;
  if (C === undefined) {
    return undefined;
  }
  if (C === fallback && ownFlags(C, Symbol.species) < 0 && ownFlags(like, "constructor") < 0 && !looksForSpecies()) {
    return undefined;
  }
  // The class's own `Symbol.species` may have been changed.
  const S = speciesOf(C, undefined);
  return S === fallback ? undefined : (S as (new (...args: unknown[]) => TypedArray) | undefined);
}

// TypedArraySpeciesCreate: a new typed array of `count` zeros, made by `like`'s
// `constructor[Symbol.species]` (a subclass, say), else of `like`'s kind.
function typedCreate(like: unknown, count: number): TypedArray {
  const S = typedSpeciesOf(like);
  if (S === undefined) {
    return typedCreateSame(like, count);
  }
  const made = new S(count);
  if (typedLength(made) < count) {
    throw new TypeError("Derived TypedArray constructor created an array which was too small");
  }
  return made;
}

// TypedArrayCreateSameType: a new typed array of `count` zeros and `like`'s kind, whatever its class.
function typedCreateSame(like: unknown, count: number): TypedArray {
  return new typedClasses[__vela_native("viewKind", like)](count);
}

// Makes `target` a typed array of `kind` over a new buffer of `count` elements.
function typedAllocate(target: object, kind: number, count: number): void {
  const bytes = count * typedSizes[kind];
  if (bytes > MAX_BUFFER_BYTES) {
    throw new RangeError("Invalid typed array length: " + shownText(count));
  }
  __vela_native("viewNew", target, kind, new ArrayBuffer(bytes), 0, count);
}

// Whether `value` is an index as it is: no message about it is needed then.
function isIndex(value: unknown): value is number {
  return typeof value === "number" && value >>> 0 === value;
}

// The typed array constructors' work, past what `Heap::construct_typed` does: from a length, a buffer, a typed array, an
// iterable or an array-like.
function typedInit(target: object, kind: number, source: unknown, byteOffset: unknown, count: unknown): void {
  if (source === null || (typeof source !== "object" && typeof source !== "function")) {
    typedAllocate(target, kind, isIndex(source) ? source : toIndex(source, "Invalid typed array length: " + shownText(source)));
    return;
  }
  const size = typedSizes[kind];
  const total: number = __vela_native("bufferLength", source);
  if (total >= 0) {
    if (__vela_native("bufferDetached", source) === 1) {
      throw new TypeError("Cannot perform Construct on a detached ArrayBuffer");
    }
    const offset = isIndex(byteOffset) ? byteOffset : toIndex(byteOffset, "Start offset " + shownText(byteOffset) + " is outside the bounds of the buffer");
    if (offset % size !== 0) {
      throw new RangeError("start offset of " + typedNames[kind] + " should be a multiple of " + size);
    }
    let elements = 0;
    // Without a length, a view of a resizable buffer follows the buffer's.
    const track = count === undefined && __vela_call(weakMapHas, bufferMaxBytes, source);
    if (count === undefined) {
      if (!track && total % size !== 0) {
        throw new RangeError("byte length of " + typedNames[kind] + " should be a multiple of " + size);
      }
      if (offset > total) {
        throw new RangeError("Start offset " + offset + " is outside the bounds of the buffer");
      }
      elements = __vela_native("floor", (total - offset) / size);
    } else {
      elements = isIndex(count) ? count : toIndex(count, "Invalid typed array length: " + shownText(count));
      if (offset + elements * size > total) {
        throw new RangeError("Invalid typed array length: " + elements);
      }
    }
    __vela_native("viewNew", target, kind, source, offset, elements, track);
    __vela_native("viewShow", target);
    return;
  }
  const sourceKind: number = __vela_native("viewKind", source);
  if (sourceKind >= 0 && sourceKind !== DATA_VIEW_KIND) {
    const len: number = __vela_native("viewLength", source);
    typedAllocate(target, kind, len);
    __vela_native("typedCopy", source, 0, target, 0, len);
    return;
  }
  const iterator = (source as Properties)[Symbol.iterator];
  let items = source as ArrayLike<unknown>;
  if (iterator !== undefined && iterator !== null) {
    items = iterableOf(source, undefined, false, iterator);
  }
  const len = items === source ? toLength(items.length) : items.length;
  typedAllocate(target, kind, len);
  const out = target as Elements;
  for (let i = 0; i < len; i++) {
    out[i] = items[i] as number;
  }
}

// ToLength: an integer in [0, 2^53 - 1].
function toLength(value: unknown): number {
  const n = toInteger(value);
  if (n <= 0) {
    return 0;
  }
  return n > 9007199254740991 ? 9007199254740991 : n;
}

// What ToObject would give, for reading `length` and elements: `null` and
// `undefined` throw.
function toObjectLike(value: unknown): ArrayLike<unknown> {
  if (value === null || value === undefined) {
    throw new TypeError("Cannot convert undefined or null to object");
  }
  return value as ArrayLike<unknown>;
}

// SameValueZero, as `includes` compares.
function sameValueZero(a: unknown, b: unknown): boolean {
  return a === b || (a !== a && b !== b);
}

// Sorts `target` (of `len` elements) by `compare`, or numerically.
function typedSortBy(target: TypedArray, len: number, compare: unknown): void {
  if (compare === undefined) {
    __vela_native("typedSort", target);
    return;
  }
  const values: number[] = [];
  const elements = target as unknown as Elements;
  for (let i = 0; i < len; i++) {
    values.push(elements[i]);
  }
  sortItems(values, compare as Comparator<number>, false, TYPED_SORT);
  for (let i = 0; i < len; i++) {
    elements[i] = values[i];
  }
}

// The loops of the methods that call back, after their checks, over the elements `0..len`.
// The VM runs them (`Each`): these bodies are for what it does not, a callback that is no
// plain function.
type Visitor = (this: unknown, value: number, index: number, array: unknown) => unknown;
type Reducer = (acc: unknown, value: number, index: number, array: unknown) => unknown;

const typedMapLoop = function (this: Elements, mapper: Visitor, thisArg: unknown, len: number, out: Elements): void {
  for (let i = 0; i < len; i++) {
    out[i] = __vela_call(mapper, thisArg, this[i], i, this) as number;
  }
};
const typedVisitLoop = function (this: Elements, visit: Visitor, thisArg: unknown, len: number): void {
  for (let i = 0; i < len; i++) {
    __vela_call(visit, thisArg, this[i], i, this);
  }
};
const typedFilterLoop = function (this: Elements, predicate: Visitor, thisArg: unknown, len: number): number[] {
  const kept: number[] = [];
  for (let i = 0; i < len; i++) {
    const value = this[i];
    if (__vela_call(predicate, thisArg, value, i, this)) {
      createDataProperty(kept, kept.length, value);
    }
  }
  return kept;
};
const typedSomeLoop = function (this: Elements, predicate: Visitor, thisArg: unknown, len: number): boolean {
  for (let i = 0; i < len; i++) {
    if (__vela_call(predicate, thisArg, this[i], i, this)) {
      return true;
    }
  }
  return false;
};
const typedEveryLoop = function (this: Elements, predicate: Visitor, thisArg: unknown, len: number): boolean {
  for (let i = 0; i < len; i++) {
    if (!__vela_call(predicate, thisArg, this[i], i, this)) {
      return false;
    }
  }
  return true;
};
const typedFindLoop = function (this: Elements, predicate: Visitor, thisArg: unknown, len: number): number | undefined {
  for (let i = 0; i < len; i++) {
    const value = this[i];
    if (__vela_call(predicate, thisArg, value, i, this)) {
      return value;
    }
  }
  return undefined;
};
const typedFindIndexLoop = function (this: Elements, predicate: Visitor, thisArg: unknown, len: number): number {
  for (let i = 0; i < len; i++) {
    if (__vela_call(predicate, thisArg, this[i], i, this)) {
      return i;
    }
  }
  return -1;
};
const typedReduceLoop = function (this: Elements, reducer: Reducer, acc: unknown, len: number, taken: number): unknown {
  for (let i = taken; i < len; i++) {
    acc = __vela_call(reducer, undefined, acc, this[i], i, this);
  }
  return acc;
};
const typedReduceRightLoop = function (this: Elements, reducer: Reducer, acc: unknown, len: number, taken: number): unknown {
  for (let i = len - 1 - taken; i >= 0; i--) {
    acc = __vela_call(reducer, undefined, acc, this[i], i, this);
  }
  return acc;
};
const typedFindLastLoop = function (this: Elements, predicate: Visitor, thisArg: unknown, len: number): number | undefined {
  for (let i = len - 1; i >= 0; i--) {
    const value = this[i];
    if (__vela_call(predicate, thisArg, value, i, this)) {
      return value;
    }
  }
  return undefined;
};
const typedFindLastIndexLoop = function (this: Elements, predicate: Visitor, thisArg: unknown, len: number): number {
  for (let i = len - 1; i >= 0; i--) {
    if (__vela_call(predicate, thisArg, this[i], i, this)) {
      return i;
    }
  }
  return -1;
};

class TypedArray {
  constructor(...args: unknown[]) {
    if (args[0] !== typedToken) {
      throw new TypeError("Abstract class TypedArray not directly constructable");
    }
    if (this === undefined) {
      throw new TypeError("Constructor " + typedNames[args[1] as number] + " requires 'new'");
    }
    typedInit(this, args[1] as number, args[2], args[3], args[4]);
  }
  static of(...items: unknown[]): TypedArray {
    const C = this as unknown as new (count: number) => TypedArray;
    if (!__vela_native("isConstructor", C)) {
      throw new TypeError(describeReceiver(C) + " is not a constructor");
    }
    const out = new C(items.length);
    const elements = out as unknown as Elements;
    for (let i = 0; i < items.length; i++) {
      elements[i] = items[i] as number;
    }
    return out;
  }
  static from(source: unknown, mapper: unknown = undefined, thisArg: unknown = undefined): TypedArray {
    if (mapper !== undefined) {
      typedCallback(mapper);
    }
    const C = this as unknown as new (count: number) => TypedArray;
    if (!__vela_native("isConstructor", C)) {
      throw new TypeError(describeReceiver(C) + " is not a constructor");
    }
    const iterator = source === undefined || source === null ? undefined : (source as Properties)[Symbol.iterator];
    const items = (iterator === undefined || iterator === null ? toObjectLike(source) : iterableOf(source, undefined, false, iterator)) as ArrayLike<unknown>;
    const len = toLength(items.length);
    const out = new C(len);
    const elements = out as unknown as Elements;
    for (let i = 0; i < len; i++) {
      elements[i] = (mapper === undefined ? items[i] : __vela_call(mapper, thisArg, items[i], i)) as number;
    }
    return out;
  }
  get buffer(): ArrayBuffer {
    typedKindFor(this, "buffer");
    __vela_native("viewShow", this);
    return __vela_native("viewBuffer", this);
  }
  get byteLength(): number {
    const kind = typedKindFor(this, "byteLength");
    return __vela_native("viewLength", this) * typedSizes[kind];
  }
  get byteOffset(): number {
    typedKindFor(this, "byteOffset");
    return __vela_native("viewOutOfBounds", this) ? 0 : __vela_native("viewOffset", this);
  }
  get length(): number {
    typedKindFor(this, "length");
    return __vela_native("viewLength", this);
  }
  entries(): IterableIterator<[number, number]> {
    typedLength(this, "entries");
    return new ArrayIterator(this as unknown as ArrayLike<number>, 2) as IterableIterator<[number, number]>;
  }
  keys(): IterableIterator<number> {
    typedLength(this, "keys");
    return new ArrayIterator(this as unknown as ArrayLike<number>, 1) as IterableIterator<number>;
  }
  values(): IterableIterator<number> {
    typedLength(this, "values");
    return new ArrayIterator(this as unknown as ArrayLike<number>, 0) as IterableIterator<number>;
  }
  at(index: unknown): number | undefined {
    const len = typedLength(this, "at");
    const n = toInteger(index);
    const k = n < 0 ? len + n : n;
    return k < 0 || k >= len ? undefined : (this as unknown as Elements)[k];
  }
  copyWithin(target: unknown, start: unknown, end: unknown = undefined): this {
    const len = typedLength(this, "copyWithin");
    const to = relative(target, len, 0);
    const from = relative(start, len, 0);
    const last = relative(end, len, len);
    let count = last - from < len - to ? last - from : len - to;
    if (count > 0) {
      // A conversion may have detached or shrunk the buffer.
      const left = typedLength(this, "copyWithin") - (from > to ? from : to);
      if (left < count) count = left;
      if (count > 0) __vela_native("typedCopy", this, from, this, to, count);
    }
    return this;
  }
  every(predicate: unknown, thisArg: unknown = undefined): boolean {
    const len = typedLength(this, "every");
    typedCallback(predicate);
    return __vela_call(typedEveryLoop, this, predicate, thisArg, len) as boolean;
  }
  fill(value: unknown, start: unknown = undefined, end: unknown = undefined): this {
    const len = typedLength(this, "fill");
    const n = elementOf(__vela_native("viewKind", this), value);
    const first = relative(start, len, 0);
    const last = relative(end, len, len);
    // A conversion may have detached or shrunk the buffer.
    const left = typedLength(this, "fill");
    __vela_native("typedFill", this, n, first, last < left ? last : left);
    return this;
  }
  filter(predicate: unknown, thisArg: unknown = undefined): TypedArray {
    const len = typedLength(this, "filter");
    typedCallback(predicate);
    const kept = __vela_call(typedFilterLoop, this, predicate, thisArg, len) as number[];
    const out = typedCreate(this, kept.length);
    for (let i = 0; i < kept.length; i++) {
      (out as unknown as Elements)[i] = kept[i];
    }
    return out;
  }
  find(predicate: unknown, thisArg: unknown = undefined): number | undefined {
    const len = typedLength(this, "find");
    typedCallback(predicate);
    return __vela_call(typedFindLoop, this, predicate, thisArg, len) as number | undefined;
  }
  findIndex(predicate: unknown, thisArg: unknown = undefined): number {
    const len = typedLength(this, "findIndex");
    typedCallback(predicate);
    return __vela_call(typedFindIndexLoop, this, predicate, thisArg, len) as number;
  }
  findLast(predicate: unknown, thisArg: unknown = undefined): number | undefined {
    const len = typedLength(this, "findLast");
    typedCallback(predicate);
    return __vela_call(typedFindLastLoop, this, predicate, thisArg, len) as number | undefined;
  }
  findLastIndex(predicate: unknown, thisArg: unknown = undefined): number {
    const len = typedLength(this, "findIndexLast");
    typedCallback(predicate);
    return __vela_call(typedFindLastIndexLoop, this, predicate, thisArg, len) as number;
  }
  forEach(visit: unknown, thisArg: unknown = undefined): void {
    const len = typedLength(this, "forEach");
    typedCallback(visit);
    __vela_call(typedVisitLoop, this, visit, thisArg, len);
  }
  includes(search: unknown, fromIndex: unknown = undefined): boolean {
    const len = typedLength(this, "includes");
    for (let i = relative(fromIndex, len, 0); i < len; i++) {
      if (sameValueZero((this as unknown as Elements)[i], search)) {
        return true;
      }
    }
    return false;
  }
  indexOf(search: unknown, fromIndex: unknown = undefined): number {
    const len = typedLength(this, "indexOf");
    for (let i = relative(fromIndex, len, 0); i < len; i++) {
      if ((this as unknown as Elements)[i] === search) {
        return i;
      }
    }
    return -1;
  }
  join(separator: unknown): string {
    const len = typedLength(this, "join");
    const sep = separator === undefined ? "," : stringOf(separator);
    let out = "";
    for (let i = 0; i < len; i++) {
      if (i > 0) {
        out += sep;
      }
      out += stringOf((this as unknown as Elements)[i]);
    }
    return out;
  }
  lastIndexOf(search: unknown, ...rest: unknown[]): number {
    const len = typedLength(this, "lastIndexOf");
    let i = len - 1;
    if (rest.length > 0) {
      const n = toInteger(rest[0]);
      i = n < 0 ? len + n : n < len - 1 ? n : len - 1;
    }
    for (; i >= 0; i--) {
      if ((this as unknown as Elements)[i] === search) {
        return i;
      }
    }
    return -1;
  }
  map(mapper: unknown, thisArg: unknown = undefined): TypedArray {
    const len = typedLength(this, "map");
    typedCallback(mapper);
    const out = typedCreate(this, len);
    __vela_call(typedMapLoop, this, mapper, thisArg, len, out);
    return out;
  }
  reverse(): this {
    const len = typedLength(this, "reverse");
    const elements = this as unknown as Elements;
    for (let i = 0, j = len - 1; i < j; i++, j--) {
      const swap = elements[i];
      elements[i] = elements[j];
      elements[j] = swap;
    }
    return this;
  }
  reduce(reducer: unknown, ...initial: unknown[]): unknown {
    const len = typedLength(this, "reduce");
    typedCallback(reducer);
    let taken = 0;
    let acc: unknown = initial[0];
    if (initial.length === 0) {
      if (len === 0) {
        throw new TypeError("Reduce of empty array with no initial value");
      }
      acc = (this as unknown as Elements)[0];
      taken = 1;
    }
    return __vela_call(typedReduceLoop, this, reducer, acc, len, taken);
  }
  reduceRight(reducer: unknown, ...initial: unknown[]): unknown {
    const len = typedLength(this, "reduceRight");
    typedCallback(reducer);
    let taken = 0;
    let acc: unknown = initial[0];
    if (initial.length === 0) {
      if (len === 0) {
        throw new TypeError("Reduce of empty array with no initial value");
      }
      acc = (this as unknown as Elements)[len - 1];
      taken = 1;
    }
    return __vela_call(typedReduceRightLoop, this, reducer, acc, len, taken);
  }
  set(source: unknown, offset: unknown = undefined): void {
    typedLength(this, "set");
    const at = toInteger(offset);
    if (at < 0) {
      throw new RangeError("offset is out of bounds");
    }
    // Converting `offset` may have detached or resized the buffer.
    const len = typedLength(this, "set");
    const sourceKind: number = __vela_native("viewKind", source);
    if (sourceKind >= 0 && sourceKind !== DATA_VIEW_KIND) {
      const count = typedLength(source, "set");
      if (count + at > len) {
        throw new RangeError("offset is out of bounds");
      }
      __vela_native("typedCopy", source, 0, this, at, count);
      return;
    }
    const items = toObjectLike(source);
    const count = toLength(items.length);
    if (count + at > len) {
      throw new RangeError("offset is out of bounds");
    }
    for (let i = 0; i < count; i++) {
      (this as unknown as Elements)[at + i] = items[i] as number;
    }
  }
  slice(start: unknown, end: unknown): TypedArray {
    const len = typedLength(this, "slice");
    const first = relative(start, len, 0);
    const last = relative(end, len, len);
    const count = last > first ? last - first : 0;
    const out = typedCreate(this, count);
    if (count > 0) {
      // A conversion or the species constructor may have detached or shrunk the buffer.
      const left = typedLength(this, "slice") - first;
      if (left > 0) {
        __vela_native("typedCopy", this, first, out, 0, left < count ? left : count);
      }
    }
    return out;
  }
  some(predicate: unknown, thisArg: unknown = undefined): boolean {
    const len = typedLength(this, "some");
    typedCallback(predicate);
    return __vela_call(typedSomeLoop, this, predicate, thisArg, len) as boolean;
  }
  sort(compare: unknown): this {
    checkComparator(compare);
    typedSortBy(this, typedLength(this, "sort"), compare);
    return this;
  }
  subarray(start: unknown, end: unknown): TypedArray {
    const kind: number = __vela_native("viewKind", this);
    // One out of bounds has no length; the constructor refuses a detached buffer.
    const len = __vela_native("viewOutOfBounds", this) ? 0 : typedLength(this, "subarray");
    const first = relative(start, len, 0);
    const last = relative(end, len, len);
    // Of one that follows its buffer's length, the rest does too.
    const count = __vela_native("viewTracks", this) && end === undefined ? undefined : last > first ? last - first : 0;
    const offset: number = __vela_native("viewOffset", this);
    const buffer = __vela_native("viewBuffer", this);
    const begin = offset + first * typedSizes[kind];
    // TypedArraySpeciesCreate with the buffer, offset and length: Buffer's subarray is a
    // Buffer, a subclass's is the subclass.
    const S = typedSpeciesOf(this);
    if (S === undefined) {
      const C = typedClasses[kind] as unknown as new (b: unknown, o: number, n: number | undefined) => TypedArray;
      return new C(buffer, begin, count);
    }
    const made = new S(buffer, begin, count);
    const madeKind: number = __vela_native("viewKind", made);
    if (madeKind < 0 || madeKind === DATA_VIEW_KIND) {
      throw new TypeError("this is not a typed array.");
    }
    if ((madeKind >= BIGINT_KIND) !== (kind >= BIGINT_KIND)) {
      throw new TypeError("Content type of the species-created typed array does not match");
    }
    return made;
  }
  toReversed(): TypedArray {
    const len = typedLength(this, "toReversed");
    const out = typedCreateSame(this, len);
    for (let i = 0; i < len; i++) {
      (out as unknown as Elements)[i] = (this as unknown as Elements)[len - 1 - i];
    }
    return out;
  }
  toSorted(compare: unknown): TypedArray {
    checkComparator(compare);
    const len = typedLength(this, "toSorted");
    const out = typedCreateSame(this, len);
    __vela_native("typedCopy", this, 0, out, 0, len);
    typedSortBy(out, len, compare);
    return out;
  }
  with(index: unknown, value: unknown): TypedArray {
    const len = typedLength(this, "with");
    const n = toInteger(index);
    const k = n < 0 ? len + n : n;
    const number = elementOf(__vela_native("viewKind", this), value);
    // The conversions may have shrunk the buffer: what is no longer there is `undefined`.
    const left: number = __vela_native("viewOutOfBounds", this) ? 0 : __vela_native("viewLength", this);
    if (k < 0 || k >= left) {
      throw new RangeError("Invalid typed array index");
    }
    const out = typedCreateSame(this, len);
    __vela_native("typedCopy", this, 0, out, 0, left < len ? left : len);
    for (let i = left; i < len; i++) {
      if (i !== k) (out as unknown as Elements)[i] = elementOf(__vela_native("viewKind", this), undefined);
    }
    (out as unknown as Elements)[k] = number;
    return out;
  }
  toLocaleString(...args: unknown[]): string {
    return localeText(this as unknown as ArrayLike<unknown>, typedLength(this, "toLocaleString"), args[0], args[1]);
  }
}
__vela_native("defineProperty", TypedArray.prototype, "toString", Array.prototype.toString, 5);
// `get [Symbol.species]`: the constructor itself, unless a subclass says otherwise.
const typedSpecies = { species(this: unknown): unknown {
  return this;
} }.species;
__vela_native("defineProperty", typedSpecies, "name", "get [Symbol.species]", 4);
__vela_native("defineAccessor", TypedArray, Symbol.species, typedSpecies, undefined, 1, 4);
__vela_native("defineProperty", TypedArray.prototype, Symbol.iterator, TypedArray.prototype.values, 5);
// `get [Symbol.toStringTag]`: the constructor's name, or undefined off a typed array.
const typedTag = { tag(this: unknown): string | undefined {
  const kind: number = __vela_native("viewKind", this);
  return kind < 0 || kind === DATA_VIEW_KIND ? undefined : typedNames[kind];
} }.tag;
__vela_native("defineProperty", typedTag, "name", "get [Symbol.toStringTag]", 4);
__vela_native("defineAccessor", TypedArray.prototype, Symbol.toStringTag, typedTag, undefined, 1, 4);

// The base64 and hex methods of `Uint8Array`.
const base64Digits = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const lowerHex = "0123456789abcdef";

function uint8Receiver(value: unknown, method: string): Uint8Array & Elements {
  if (__vela_native("viewKind", value) !== 1) {
    throw new TypeError("Method Uint8Array.prototype." + method + " called on incompatible receiver " + describeReceiver(value));
  }
  return value as Uint8Array & Elements;
}

function uint8Attached(value: Uint8Array, method: string): void {
  if (__vela_native("viewOutOfBounds", value)) {
    throw new TypeError("Cannot perform Uint8Array.prototype." + method + " on a detached or out-of-bounds ArrayBuffer");
  }
}

function base64Input(value: unknown): string {
  if (typeof value !== "string") {
    throw new TypeError("The input to decode must be a string");
  }
  return value;
}

function base64Options(options: unknown): Properties {
  if (options === undefined) {
    return {} as Properties;
  }
  if (options === null || (typeof options !== "object" && typeof options !== "function")) {
    throw new TypeError("The options argument must be an object");
  }
  return options as Properties;
}

// Whether the alphabet asked for is the URL one.
function base64Url(options: Properties): boolean {
  const alphabet = (options as { alphabet?: unknown }).alphabet;
  if (alphabet === undefined || alphabet === "base64") {
    return false;
  }
  if (alphabet === "base64url") {
    return true;
  }
  throw new TypeError('expected alphabet to be either "base64" or "base64url"');
}

function base64LastChunk(options: Properties): string {
  const handling = (options as { lastChunkHandling?: unknown }).lastChunkHandling;
  if (handling === undefined) {
    return "loose";
  }
  if (handling === "loose" || handling === "strict" || handling === "stop-before-partial") {
    return handling;
  }
  throw new TypeError('expected lastChunkHandling to be either "loose", "strict", or "stop-before-partial"');
}

// What was decoded: how much of the string, the bytes, and whether it stopped at a
// mistake (the bytes before it are still written).
interface Decoded {
  read: number;
  bytes: number[];
  ok: boolean;
}

function skipBase64Space(text: string, index: number): number {
  while (index < text.length) {
    const c = text[index];
    if (c !== " " && c !== "\t" && c !== "\n" && c !== "\f" && c !== "\r") {
      break;
    }
    index++;
  }
  return index;
}

// The bytes of a last chunk of 2 or 3 digits, if they fit; false for bits left over
// under "strict".
function base64Partial(bytes: number[], bits: number, digits: number, strict: boolean, maxLength: number): boolean {
  if (bytes.length + digits - 1 > maxLength) {
    return !strict || (bits & (digits === 2 ? 15 : 3)) === 0;
  }
  const spare = digits === 2 ? 4 : 2;
  if (strict && (bits & ((1 << spare) - 1)) !== 0) {
    return false;
  }
  const value = bits >> spare;
  if (digits === 3) {
    bytes[bytes.length] = value >> 8;
  }
  bytes[bytes.length] = value & 0xff;
  return true;
}

function decodeBase64(text: string, url: boolean, lastChunk: string, maxLength: number): Decoded {
  const bytes: number[] = [];
  let read = 0;
  let bits = 0;
  let digits = 0;
  let index = 0;
  if (maxLength === 0) {
    return { read, bytes, ok: true };
  }
  const length = text.length;
  while (true) {
    index = skipBase64Space(text, index);
    if (index === length) {
      if (digits > 0) {
        if (lastChunk === "stop-before-partial") {
          return { read, bytes, ok: true };
        }
        if (lastChunk === "strict" || digits === 1) {
          return { read, bytes, ok: false };
        }
        const before = bytes.length;
        base64Partial(bytes, bits, digits, false, maxLength);
        if (bytes.length === before) {
          return { read, bytes, ok: true };
        }
      }
      return { read: length, bytes, ok: true };
    }
    let c = text[index++];
    if (c === "=") {
      if (digits < 2) {
        return { read, bytes, ok: false };
      }
      index = skipBase64Space(text, index);
      if (digits === 2) {
        if (index === length) {
          return { read, bytes, ok: lastChunk === "stop-before-partial" };
        }
        if (text[index] !== "=") {
          return { read, bytes, ok: false };
        }
        index = skipBase64Space(text, index + 1);
      }
      const before = bytes.length;
      if (index < length || !base64Partial(bytes, bits, digits, lastChunk === "strict", maxLength)) {
        return { read, bytes, ok: false };
      }
      return { read: bytes.length === before ? read : length, bytes, ok: true };
    }
    if (url) {
      if (c === "+" || c === "/") {
        return { read, bytes, ok: false };
      }
      c = c === "-" ? "+" : c === "_" ? "/" : c;
    }
    const digit = base64Digits.indexOf(c);
    if (digit < 0) {
      return { read, bytes, ok: false };
    }
    bits = (bits << 6) | digit;
    if (++digits === 4) {
      // A full target stops at the chunk that does not fit: V8 reads that far.
      const n = bytes.length;
      if (n + 3 > maxLength) {
        return { read, bytes, ok: true };
      }
      bytes[n] = bits >> 16;
      bytes[n + 1] = (bits >> 8) & 0xff;
      bytes[n + 2] = bits & 0xff;
      bits = 0;
      digits = 0;
      read = index;
    }
  }
}

function decodeHex(text: string, maxLength: number): Decoded {
  const bytes: number[] = [];
  let read = 0;
  if (text.length % 2 !== 0) {
    return { read, bytes, ok: false };
  }
  while (read < text.length && bytes.length < maxLength) {
    const high = hexValue(__vela_native("charCodeAt", text, read));
    const low = hexValue(__vela_native("charCodeAt", text, read + 1));
    if (high < 0 || low < 0) {
      return { read, bytes, ok: false };
    }
    bytes[bytes.length] = high * 16 + low;
    read += 2;
  }
  return { read, bytes, ok: true };
}

function decodedArray(decoded: Decoded, what: string): Uint8Array {
  if (!decoded.ok) {
    throw new SyntaxError("Found a character that cannot be part of a valid " + what + " string.");
  }
  const out = new Uint8Array(decoded.bytes.length);
  writeDecoded(out, decoded.bytes);
  return out;
}

function writeDecoded(target: Uint8Array, bytes: number[]): void {
  const out = target as Uint8Array & Elements;
  for (let i = 0; i < bytes.length; i++) {
    out[i] = bytes[i];
  }
}

function setDecoded(target: Uint8Array, decoded: Decoded, what: string): { read: number; written: number } {
  writeDecoded(target, decoded.bytes);
  if (!decoded.ok) {
    throw new SyntaxError("Found a character that cannot be part of a valid " + what + " string.");
  }
  return { read: decoded.read, written: decoded.bytes.length };
}

class Int8Array extends TypedArray {
  constructor(source?: unknown, byteOffset?: unknown, count?: unknown) {
    super(typedToken, 0, source, byteOffset, count);
  }
}
class Uint8Array extends TypedArray {
  constructor(source?: unknown, byteOffset?: unknown, count?: unknown) {
    super(typedToken, 1, source, byteOffset, count);
  }
  static fromBase64(string: string, options: unknown = undefined): Uint8Array {
    const text = base64Input(string);
    const given = base64Options(options);
    const url = base64Url(given);
    return decodedArray(decodeBase64(text, url, base64LastChunk(given), Infinity), "base64");
  }
  static fromHex(string: string): Uint8Array {
    return decodedArray(decodeHex(base64Input(string), Infinity), "hex");
  }
  toBase64(options: unknown = undefined): string {
    const bytes = uint8Receiver(this, "toBase64");
    const given = base64Options(options);
    const url = base64Url(given);
    const padded = !(given as { omitPadding?: unknown }).omitPadding;
    uint8Attached(bytes, "toBase64");
    const length = __vela_native("viewLength", bytes);
    const digits = url ? base64Digits.slice(0, 62) + "-_" : base64Digits;
    let out = "";
    let i = 0;
    for (; i + 2 < length; i += 3) {
      const n = (bytes[i] << 16) | (bytes[i + 1] << 8) | bytes[i + 2];
      out += digits[n >> 18] + digits[(n >> 12) & 63] + digits[(n >> 6) & 63] + digits[n & 63];
    }
    if (i < length) {
      const two = i + 1 < length;
      const n = (bytes[i] << 16) | (two ? bytes[i + 1] << 8 : 0);
      out += digits[n >> 18] + digits[(n >> 12) & 63] + (two ? digits[(n >> 6) & 63] : "");
      if (padded) {
        out += two ? "=" : "==";
      }
    }
    return out;
  }
  setFromBase64(string: string, options: unknown = undefined): { read: number; written: number } {
    const target = uint8Receiver(this, "setFromBase64");
    const text = base64Input(string);
    const given = base64Options(options);
    const url = base64Url(given);
    const lastChunk = base64LastChunk(given);
    uint8Attached(target, "setFromBase64");
    return setDecoded(target, decodeBase64(text, url, lastChunk, __vela_native("viewLength", target)), "base64");
  }
  toHex(): string {
    const bytes = uint8Receiver(this, "toHex");
    uint8Attached(bytes, "toHex");
    const length = __vela_native("viewLength", bytes);
    let out = "";
    for (let i = 0; i < length; i++) {
      out += lowerHex[bytes[i] >> 4] + lowerHex[bytes[i] & 15];
    }
    return out;
  }
  setFromHex(string: string): { read: number; written: number } {
    const target = uint8Receiver(this, "setFromHex");
    const text = base64Input(string);
    uint8Attached(target, "setFromHex");
    return setDecoded(target, decodeHex(text, __vela_native("viewLength", target)), "hex");
  }
}
class Uint8ClampedArray extends TypedArray {
  constructor(source?: unknown, byteOffset?: unknown, count?: unknown) {
    super(typedToken, 2, source, byteOffset, count);
  }
}
class Int16Array extends TypedArray {
  constructor(source?: unknown, byteOffset?: unknown, count?: unknown) {
    super(typedToken, 3, source, byteOffset, count);
  }
}
class Uint16Array extends TypedArray {
  constructor(source?: unknown, byteOffset?: unknown, count?: unknown) {
    super(typedToken, 4, source, byteOffset, count);
  }
}
class Int32Array extends TypedArray {
  constructor(source?: unknown, byteOffset?: unknown, count?: unknown) {
    super(typedToken, 5, source, byteOffset, count);
  }
}
class Uint32Array extends TypedArray {
  constructor(source?: unknown, byteOffset?: unknown, count?: unknown) {
    super(typedToken, 6, source, byteOffset, count);
  }
}
class Float16Array extends TypedArray {
  constructor(source?: unknown, byteOffset?: unknown, count?: unknown) {
    super(typedToken, 7, source, byteOffset, count);
  }
}
class Float32Array extends TypedArray {
  constructor(source?: unknown, byteOffset?: unknown, count?: unknown) {
    super(typedToken, 8, source, byteOffset, count);
  }
}
class Float64Array extends TypedArray {
  constructor(source?: unknown, byteOffset?: unknown, count?: unknown) {
    super(typedToken, 9, source, byteOffset, count);
  }
}
class BigInt64Array extends TypedArray {
  constructor(source?: unknown, byteOffset?: unknown, count?: unknown) {
    super(typedToken, 10, source, byteOffset, count);
  }
}
class BigUint64Array extends TypedArray {
  constructor(source?: unknown, byteOffset?: unknown, count?: unknown) {
    super(typedToken, 11, source, byteOffset, count);
  }
}
typedClasses.push(Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float16Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array);
// What objects the host makes inherit from: by kind, then the other three classes below.
// (A loop: array methods are not callable until intrinsics.ts registers them.)
const typedProtos: object[] = [];
for (let kind = 0; kind < typedClasses.length; kind++) {
  typedProtos[kind] = (typedClasses[kind] as unknown as { prototype: object }).prototype;
}
typedProtos[12] = ArrayBuffer.prototype;
typedProtos[13] = SharedArrayBuffer.prototype;
__vela_native("setIntrinsic", 19, typedProtos);
for (let kind = 0; kind < typedClasses.length; kind++) {
  const C = typedClasses[kind] as unknown as { prototype: object };
  __vela_native("defineProperty", C, "BYTES_PER_ELEMENT", typedSizes[kind], 0);
  __vela_native("defineProperty", C.prototype, "BYTES_PER_ELEMENT", typedSizes[kind], 0);
  __vela_native("classCall", C, 1);
}

// `a[i] = value` with an object value, which only JavaScript can convert: the VM calls
// this with the typed array and `[i, value]`.
const typedArraySetter = function (this: unknown, pair: unknown[]): void {
  __vela_native("typedSet", this, pair[0], elementOf(__vela_native("viewKind", this), pair[1]));
};
__vela_native("setIntrinsic", 18, typedArraySetter);

// A `DataView` method's receiver check and position.
function dataViewIndex(view: unknown, byteOffset: unknown, method: string): number {
  if (__vela_native("viewKind", view) !== DATA_VIEW_KIND) {
    throw new TypeError("Method DataView.prototype." + method + " called on incompatible receiver " + describeReceiver(view));
  }
  return toIndex(byteOffset, "Offset is outside the bounds of the DataView");
}

function dataViewGet(view: unknown, kind: number, byteOffset: unknown, littleEndian: unknown, method: string): any {
  const at = dataViewIndex(view, byteOffset, method);
  dataViewInBounds(view, "DataView.prototype." + method);
  return __vela_native("dataGet", view, kind, at, !!littleEndian);
}

function dataViewSet(view: unknown, kind: number, byteOffset: unknown, value: unknown, littleEndian: unknown, method: string): void {
  const at = dataViewIndex(view, byteOffset, method);
  const n = elementOf(kind, value);
  dataViewInBounds(view, "DataView.prototype." + method);
  __vela_native("dataSet", view, kind, at, n, !!littleEndian);
}

// A `DataView` getter's receiver check.
function dataViewFor(view: unknown, getter: string): void {
  if (__vela_native("viewKind", view) !== DATA_VIEW_KIND) {
    throw new TypeError("Method get DataView.prototype." + getter + " called on incompatible receiver " + describeReceiver(view));
  }
}

// A resize can leave a `DataView` outside its buffer; using it then is a `TypeError`.
function dataViewInBounds(view: unknown, method: string): void {
  if (__vela_native("viewOutOfBounds", view)) {
    throw new TypeError("Cannot perform " + method + " on a detached or out-of-bounds ArrayBuffer");
  }
}

class DataView {
  constructor(buffer: unknown, byteOffset: unknown = undefined, byteLength: unknown = undefined) {
    if (this === undefined) {
      throw new TypeError("Constructor DataView requires 'new'");
    }
    const total: number = __vela_native("bufferLength", buffer);
    if (total < 0) {
      throw new TypeError("First argument to DataView constructor must be an ArrayBuffer");
    }
    if (__vela_native("bufferDetached", buffer) === 1) {
      throw new TypeError("Cannot perform Construct on a detached ArrayBuffer");
    }
    const offset = toIndex(byteOffset, "Start offset " + shownText(byteOffset) + " is outside the bounds of the buffer");
    if (offset > total) {
      throw new RangeError("Start offset " + offset + " is outside the bounds of the buffer");
    }
    const count = byteLength === undefined ? total - offset : toIndex(byteLength, "Invalid DataView length " + shownText(byteLength));
    if (offset + count > total) {
      throw new RangeError("Invalid DataView length " + count);
    }
    const track = byteLength === undefined && __vela_call(weakMapHas, bufferMaxBytes, buffer as object);
    __vela_native("viewNew", this, DATA_VIEW_KIND, buffer, offset, count, track);
    __vela_native("viewShow", this);
  }
  get buffer(): ArrayBuffer {
    dataViewFor(this, "buffer");
    __vela_native("viewShow", this);
    return __vela_native("viewBuffer", this);
  }
  get byteLength(): number {
    dataViewFor(this, "byteLength");
    dataViewInBounds(this, "get DataView.prototype.byteLength");
    return __vela_native("viewLength", this);
  }
  get byteOffset(): number {
    dataViewFor(this, "byteOffset");
    dataViewInBounds(this, "get DataView.prototype.byteOffset");
    return __vela_native("viewOffset", this);
  }
  getInt8(byteOffset: unknown, littleEndian: unknown = false): number {
    return dataViewGet(this, 0, byteOffset, littleEndian, "getInt8");
  }
  setInt8(byteOffset: unknown, value: unknown, littleEndian: unknown = false): void {
    dataViewSet(this, 0, byteOffset, value, littleEndian, "setInt8");
  }
  getUint8(byteOffset: unknown, littleEndian: unknown = false): number {
    return dataViewGet(this, 1, byteOffset, littleEndian, "getUint8");
  }
  setUint8(byteOffset: unknown, value: unknown, littleEndian: unknown = false): void {
    dataViewSet(this, 1, byteOffset, value, littleEndian, "setUint8");
  }
  getInt16(byteOffset: unknown, littleEndian: unknown = false): number {
    return dataViewGet(this, 3, byteOffset, littleEndian, "getInt16");
  }
  setInt16(byteOffset: unknown, value: unknown, littleEndian: unknown = false): void {
    dataViewSet(this, 3, byteOffset, value, littleEndian, "setInt16");
  }
  getUint16(byteOffset: unknown, littleEndian: unknown = false): number {
    return dataViewGet(this, 4, byteOffset, littleEndian, "getUint16");
  }
  setUint16(byteOffset: unknown, value: unknown, littleEndian: unknown = false): void {
    dataViewSet(this, 4, byteOffset, value, littleEndian, "setUint16");
  }
  getInt32(byteOffset: unknown, littleEndian: unknown = false): number {
    return dataViewGet(this, 5, byteOffset, littleEndian, "getInt32");
  }
  setInt32(byteOffset: unknown, value: unknown, littleEndian: unknown = false): void {
    dataViewSet(this, 5, byteOffset, value, littleEndian, "setInt32");
  }
  getUint32(byteOffset: unknown, littleEndian: unknown = false): number {
    return dataViewGet(this, 6, byteOffset, littleEndian, "getUint32");
  }
  setUint32(byteOffset: unknown, value: unknown, littleEndian: unknown = false): void {
    dataViewSet(this, 6, byteOffset, value, littleEndian, "setUint32");
  }
  getFloat16(byteOffset: unknown, littleEndian: unknown = false): number {
    return dataViewGet(this, 7, byteOffset, littleEndian, "getFloat16");
  }
  setFloat16(byteOffset: unknown, value: unknown, littleEndian: unknown = false): void {
    dataViewSet(this, 7, byteOffset, value, littleEndian, "setFloat16");
  }
  getFloat32(byteOffset: unknown, littleEndian: unknown = false): number {
    return dataViewGet(this, 8, byteOffset, littleEndian, "getFloat32");
  }
  setFloat32(byteOffset: unknown, value: unknown, littleEndian: unknown = false): void {
    dataViewSet(this, 8, byteOffset, value, littleEndian, "setFloat32");
  }
  getFloat64(byteOffset: unknown, littleEndian: unknown = false): number {
    return dataViewGet(this, 9, byteOffset, littleEndian, "getFloat64");
  }
  setFloat64(byteOffset: unknown, value: unknown, littleEndian: unknown = false): void {
    dataViewSet(this, 9, byteOffset, value, littleEndian, "setFloat64");
  }
  getBigInt64(byteOffset: unknown, littleEndian: unknown = false): bigint {
    return dataViewGet(this, 10, byteOffset, littleEndian, "getBigInt64");
  }
  setBigInt64(byteOffset: unknown, value: unknown, littleEndian: unknown = false): void {
    dataViewSet(this, 10, byteOffset, value, littleEndian, "setBigInt64");
  }
  getBigUint64(byteOffset: unknown, littleEndian: unknown = false): bigint {
    return dataViewGet(this, 11, byteOffset, littleEndian, "getBigUint64");
  }
  setBigUint64(byteOffset: unknown, value: unknown, littleEndian: unknown = false): void {
    dataViewSet(this, 11, byteOffset, value, littleEndian, "setBigUint64");
  }
}
__vela_native("defineProperty", DataView.prototype, Symbol.toStringTag, "DataView", 4);
__vela_native("classCall", DataView, 1);
typedProtos[14] = DataView.prototype;
// What a `for...of` over a typed array may stand for (`typed_reads_by_index`).
typedProtos[15] = TypedArray.prototype.values;

// Atomics. Other threads are other processes; the VM's natives do each step on memory they
// share. The numbers of what `atomicsUpdate` does:
const ATOMICS_ADD = 0;
const ATOMICS_AND = 1;
const ATOMICS_EXCHANGE = 2;
const ATOMICS_LOAD = 3;
const ATOMICS_OR = 4;
const ATOMICS_STORE = 5;
const ATOMICS_SUB = 6;
const ATOMICS_XOR = 7;
const ATOMICS_COMPARE_EXCHANGE = 8;

type AtomicsValue = number | bigint;

function atomicsShown(value: unknown): string {
  return __vela_native("isArray", value) || __vela_native("viewKind", value) >= 0 && !(value instanceof DataView)
    ? __vela_call(objectToString, value) as string
    : describeReceiver(value);
}

// The element kind of `typedArray`, which has to be one of integers; with `waits`, one that
// a thread can wait on.
function atomicsKind(typedArray: unknown, waits: boolean): number {
  const kind: number = __vela_native("viewKind", typedArray);
  if (waits ? kind !== 5 && kind !== 10 : kind < 0 || kind === 2 || (kind >= 7 && kind <= 9) || kind > 11) {
    throw new TypeError(atomicsShown(typedArray) + (waits ? " is not an int32 or BigInt64 typed array." : " is not an integer typed array."));
  }
  return kind;
}

function atomicsIndex(typedArray: unknown, index: unknown, method: string): number {
  atomicsAttached(typedArray, method);
  const i = toIndex(index, "Invalid atomic access index");
  if (i >= __vela_native("viewLength", typedArray)) {
    throw new RangeError("Invalid atomic access index");
  }
  return i;
}

function atomicsAttached(typedArray: unknown, method: string): void {
  if (__vela_native("viewOutOfBounds", typedArray) || __vela_native("bufferDetached", __vela_native("viewBuffer", typedArray)) === 1) {
    atomicsGone(method);
  }
}

function atomicsGone(method: string): never {
  throw new TypeError("Cannot perform Atomics." + method + " on a detached or out-of-bounds ArrayBuffer");
}

// The index of an operation on one element. Unlike `wait` and `notify` in V8, the length is
// the one from before the index was converted.
function atomicsElement(typedArray: unknown, index: unknown, method: string): number {
  atomicsAttached(typedArray, method);
  const length: number = __vela_native("viewLength", typedArray);
  const i = toIndex(index, "Invalid atomic access index");
  if (i >= length) {
    throw new RangeError("Invalid atomic access index");
  }
  return i;
}

// After the conversions, which may have run code that detached or shrank the buffer.
function atomicsStillThere(typedArray: unknown, i: number, method: string): void {
  atomicsAttached(typedArray, method);
  if (i >= __vela_native("viewLength", typedArray)) {
    atomicsGone(method);
  }
}

function atomicsValue(kind: number, value: unknown): AtomicsValue {
  // Not -0, which `store` returns.
  return kind >= BIGINT_KIND ? toBigInt(value) : toInteger(value) + 0;
}

function atomicsUpdate(method: string, how: number, typedArray: unknown, index: unknown, value: unknown): AtomicsValue {
  const done = __vela_native("atomicsUpdate", typedArray, how, index, value, undefined);
  if (done !== undefined) {
    return done;
  }
  const kind = atomicsKind(typedArray, false);
  const i = atomicsElement(typedArray, index, method);
  const next = atomicsValue(kind, value);
  atomicsStillThere(typedArray, i, method);
  return __vela_native("atomicsUpdate", typedArray, how, i, next, undefined)!;
}

// What `wait` and `waitAsync` do first: the index, the value and the time to wait, or how
// it ended already.
function atomicsWaiting(
  typedArray: unknown, index: unknown, value: unknown, timeout: unknown,
): { index: number; value: AtomicsValue; ms: number } | "not-equal" | "timed-out" {
  const kind = atomicsKind(typedArray, true);
  atomicsAttached(typedArray, "wait");
  if (!__vela_native("bufferShared", __vela_native("viewBuffer", typedArray))) {
    throw new TypeError(atomicsShown(typedArray) + " is not a shared typed array.");
  }
  const i = atomicsIndex(typedArray, index, "wait");
  const want = kind >= BIGINT_KIND ? __vela_native("bigintAsN", 64, toBigInt(value), true) : toNumber(value) | 0;
  const time = timeout === undefined ? Infinity : toNumber(timeout);
  const ms = time !== time ? Infinity : time < 0 ? 0 : time;
  if (__vela_native("atomicsUpdate", typedArray, ATOMICS_LOAD, i, undefined, undefined) !== want) {
    return "not-equal";
  }
  return ms === 0 ? "timed-out" : { index: i, value: want, ms };
}

const Atomics = {
  load(typedArray: unknown, index: unknown): AtomicsValue {
    const done = __vela_native("atomicsUpdate", typedArray, ATOMICS_LOAD, index, undefined, undefined);
    if (done !== undefined) {
      return done;
    }
    atomicsKind(typedArray, false);
    const i = atomicsElement(typedArray, index, "load");
    atomicsStillThere(typedArray, i, "load");
    return __vela_native("atomicsUpdate", typedArray, ATOMICS_LOAD, i, undefined, undefined)!;
  },
  store(typedArray: unknown, index: unknown, value: unknown): AtomicsValue {
    return atomicsUpdate("store", ATOMICS_STORE, typedArray, index, value);
  },
  add(typedArray: unknown, index: unknown, value: unknown): AtomicsValue {
    return atomicsUpdate("add", ATOMICS_ADD, typedArray, index, value);
  },
  sub(typedArray: unknown, index: unknown, value: unknown): AtomicsValue {
    return atomicsUpdate("sub", ATOMICS_SUB, typedArray, index, value);
  },
  and(typedArray: unknown, index: unknown, value: unknown): AtomicsValue {
    return atomicsUpdate("and", ATOMICS_AND, typedArray, index, value);
  },
  or(typedArray: unknown, index: unknown, value: unknown): AtomicsValue {
    return atomicsUpdate("or", ATOMICS_OR, typedArray, index, value);
  },
  xor(typedArray: unknown, index: unknown, value: unknown): AtomicsValue {
    return atomicsUpdate("xor", ATOMICS_XOR, typedArray, index, value);
  },
  exchange(typedArray: unknown, index: unknown, value: unknown): AtomicsValue {
    return atomicsUpdate("exchange", ATOMICS_EXCHANGE, typedArray, index, value);
  },
  compareExchange(typedArray: unknown, index: unknown, expected: unknown, replacement: unknown): AtomicsValue {
    const done = __vela_native("atomicsUpdate", typedArray, ATOMICS_COMPARE_EXCHANGE, index, expected, replacement);
    if (done !== undefined) {
      return done;
    }
    const kind = atomicsKind(typedArray, false);
    // V8 names `store` in these.
    const i = atomicsElement(typedArray, index, "store");
    const want = atomicsValue(kind, expected);
    const next = atomicsValue(kind, replacement);
    atomicsStillThere(typedArray, i, "store");
    return __vela_native("atomicsUpdate", typedArray, ATOMICS_COMPARE_EXCHANGE, i, want, next)!;
  },
  isLockFree(size: unknown): boolean {
    // Not an integer of it first, as the specification has it: V8 says no to 1.5.
    const n = toNumber(size);
    return n === 1 || n === 2 || n === 4 || n === 8;
  },
  wait(typedArray: unknown, index: unknown, value: unknown, timeout: unknown): string {
    const waiting = atomicsWaiting(typedArray, index, value, timeout);
    if (typeof waiting === "string") {
      return waiting;
    }
    const ended = __vela_native("atomicsWait", typedArray, waiting.index, waiting.value, waiting.ms);
    return ended === 0 ? "ok" : ended === 1 ? "not-equal" : "timed-out";
  },
  // Its `value` when it has to wait is for a host with threads, which puts a promise there
  // (vela-node's internal/atomics).
  waitAsync(typedArray: unknown, index: unknown, value: unknown, timeout: unknown): { async: boolean; value: unknown } {
    const waiting = atomicsWaiting(typedArray, index, value, timeout);
    return { async: typeof waiting !== "string", value: waiting };
  },
  notify(typedArray: unknown, index: unknown, count: unknown): number {
    atomicsKind(typedArray, true);
    const i = atomicsIndex(typedArray, index, "notify");
    const most = count === undefined ? Infinity : toInteger(count);
    return __vela_native("atomicsNotify", typedArray, i, most < 0 ? 0 : most);
  },
  pause(...hints: unknown[]): void {
    const hint = hints[0];
    if (hint !== undefined && !isIntegral(hint)) {
      throw new TypeError("Atomics.pause argument must be undefined or an integer");
    }
  },
};
hideOwnFunctions(Atomics);
__vela_native("defineProperty", Atomics, Symbol.toStringTag, "Atomics", 4);
