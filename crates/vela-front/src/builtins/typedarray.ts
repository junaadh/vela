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

// The byte length of ArrayBuffer `value`, for `method`'s receiver check.
function bufferLengthOf(value: unknown, method: string): number {
  const len: number = __vela_native("bufferLength", value);
  if (len < 0) {
    throw new TypeError("Method " + method + " called on incompatible receiver " + describeReceiver(value));
  }
  return len;
}

class ArrayBuffer {
  constructor(byteLength?: unknown) {
    if (this === undefined) {
      throw new TypeError("Constructor ArrayBuffer requires 'new'");
    }
    __vela_native("bufferNew", this, toIndex(byteLength, "Invalid array buffer length"));
  }
  static get [Symbol.species](): unknown {
    return this;
  }
  static isView(value: unknown): boolean {
    return __vela_native("viewKind", value) >= 0;
  }
  get byteLength(): number {
    return bufferLengthOf(this, "ArrayBuffer.prototype.byteLength");
  }
  slice(start: unknown, end: unknown): ArrayBuffer {
    const len = bufferLengthOf(this, "ArrayBuffer.prototype.slice");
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
    __vela_native("bufferCopy", this, first, out, 0, count);
    return out;
  }
  get maxByteLength(): number {
    return bufferLengthOf(this, "ArrayBuffer.prototype.maxByteLength");
  }
  get resizable(): boolean {
    bufferLengthOf(this, "ArrayBuffer.prototype.resizable");
    return false;
  }
  get detached(): boolean {
    bufferLengthOf(this, "ArrayBuffer.prototype.detached");
    return false;
  }
}
__vela_native("defineProperty", ArrayBuffer.prototype, Symbol.toStringTag, "ArrayBuffer", 4);
__vela_native("classCall", ArrayBuffer, 1);

// `value` converted for an element of `kind`: ToBigInt for the BigInt kinds, else ToNumber.
function elementOf(kind: number, value: unknown): number {
  return kind >= BIGINT_KIND ? (toBigInt(value) as unknown as number) : toNumber(value);
}

// The length of typed array `value`, which must be one.
function typedLength(value: unknown): number {
  const kind: number = __vela_native("viewKind", value);
  if (kind < 0 || kind === DATA_VIEW_KIND) {
    throw new TypeError("this is not a typed array.");
  }
  return __vela_native("viewLength", value);
}

// A getter's receiver check: the kind of typed array `value`.
function typedKindFor(value: unknown, getter: string): number {
  const kind: number = __vela_native("viewKind", value);
  if (kind < 0 || kind === DATA_VIEW_KIND) {
    throw new TypeError(
      "Method get TypedArray.prototype." + getter + " called on incompatible receiver " + describeReceiver(value),
    );
  }
  return kind;
}

// SpeciesConstructor of a typed array: `like`'s `constructor[Symbol.species]` (a
// subclass, say), else its own kind's constructor (`undefined` then).
function typedSpeciesOf(like: unknown): (new (...args: unknown[]) => TypedArray) | undefined {
  const fallback = typedClasses[__vela_native("viewKind", like)];
  const C = (like as Properties).constructor;
  if (C === fallback || C === undefined) {
    return undefined;
  }
  return speciesOf(C, undefined) as (new (...args: unknown[]) => TypedArray) | undefined;
}

// TypedArraySpeciesCreate: a new typed array of `count` zeros, made by `like`'s
// `constructor[Symbol.species]` (a subclass, say), else of `like`'s kind.
function typedCreate(like: unknown, count: number): TypedArray {
  const S = typedSpeciesOf(like);
  if (S === undefined) {
    return new typedClasses[__vela_native("viewKind", like)](count);
  }
  const made = new S(count);
  if (typedLength(made) < count) {
    throw new TypeError("Derived TypedArray constructor created an array which was too small");
  }
  return made;
}

// Makes `target` a typed array of `kind` over a new buffer of `count` elements.
function typedAllocate(target: object, kind: number, count: number): void {
  const bytes = count * typedSizes[kind];
  if (bytes > MAX_BUFFER_BYTES) {
    throw new RangeError("Invalid typed array length: " + shownText(count));
  }
  __vela_native("viewNew", target, kind, new ArrayBuffer(bytes), 0, count);
}

// The typed array constructors' work: from a length, a buffer, a typed array, an
// iterable or an array-like.
function typedInit(target: object, kind: number, source: unknown, byteOffset: unknown, count: unknown): void {
  if (source === null || (typeof source !== "object" && typeof source !== "function")) {
    typedAllocate(target, kind, toIndex(source, "Invalid typed array length: " + shownText(source)));
    return;
  }
  const size = typedSizes[kind];
  const total: number = __vela_native("bufferLength", source);
  if (total >= 0) {
    const offset = toIndex(byteOffset, "Start offset " + shownText(byteOffset) + " is outside the bounds of the buffer");
    if (offset % size !== 0) {
      throw new RangeError("start offset of " + typedNames[kind] + " should be a multiple of " + size);
    }
    let elements = 0;
    if (count === undefined) {
      if (total % size !== 0) {
        throw new RangeError("byte length of " + typedNames[kind] + " should be a multiple of " + size);
      }
      if (offset > total) {
        throw new RangeError("Start offset " + offset + " is outside the bounds of the buffer");
      }
      elements = (total - offset) / size;
    } else {
      elements = toIndex(count, "Invalid typed array length: " + shownText(count));
      if (offset + elements * size > total) {
        throw new RangeError("Invalid typed array length: " + elements);
      }
    }
    __vela_native("viewNew", target, kind, source, offset, elements);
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
  if (iterator !== undefined && iterator !== null && !__vela_native("isArray", source)) {
    items = iterableOf(source);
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

// The `comparefn` of `sort` and `toSorted`: undefined or a function.
function typedComparator(compare: unknown): void {
  if (compare !== undefined && typeof compare !== "function") {
    throw new TypeError("The comparison function must be either a function or undefined: " + shownText(compare));
  }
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
  mergeSort(values, (a: number, b: number) => {
    const order = toNumber(__vela_call(compare, undefined, a, b));
    return order !== order ? 0 : order;
  });
  for (let i = 0; i < len; i++) {
    elements[i] = values[i];
  }
}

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
      callback(mapper);
    }
    const C = this as unknown as new (count: number) => TypedArray;
    if (!__vela_native("isConstructor", C)) {
      throw new TypeError(describeReceiver(C) + " is not a constructor");
    }
    const iterator = source === undefined || source === null ? undefined : (source as Properties)[Symbol.iterator];
    const items = (iterator === undefined || iterator === null ? toObjectLike(source) : iterableOf(source)) as ArrayLike<unknown>;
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
    return __vela_native("viewBuffer", this);
  }
  get byteLength(): number {
    const kind = typedKindFor(this, "byteLength");
    return __vela_native("viewLength", this) * typedSizes[kind];
  }
  get byteOffset(): number {
    typedKindFor(this, "byteOffset");
    return __vela_native("viewOffset", this);
  }
  get length(): number {
    typedKindFor(this, "length");
    return __vela_native("viewLength", this);
  }
  entries(): IterableIterator<[number, number]> {
    typedLength(this);
    return new ArrayIterator(this as unknown as ArrayLike<number>, 2) as IterableIterator<[number, number]>;
  }
  keys(): IterableIterator<number> {
    typedLength(this);
    return new ArrayIterator(this as unknown as ArrayLike<number>, 1) as IterableIterator<number>;
  }
  values(): IterableIterator<number> {
    typedLength(this);
    return new ArrayIterator(this as unknown as ArrayLike<number>, 0) as IterableIterator<number>;
  }
  at(index: unknown): number | undefined {
    const len = typedLength(this);
    const n = toInteger(index);
    const k = n < 0 ? len + n : n;
    return k < 0 || k >= len ? undefined : (this as unknown as Elements)[k];
  }
  copyWithin(target: unknown, start: unknown, end: unknown = undefined): this {
    const len = typedLength(this);
    const to = relative(target, len, 0);
    const from = relative(start, len, 0);
    const last = relative(end, len, len);
    const count = last - from < len - to ? last - from : len - to;
    if (count > 0) {
      __vela_native("typedCopy", this, from, this, to, count);
    }
    return this;
  }
  every(predicate: unknown, thisArg: unknown = undefined): boolean {
    const len = typedLength(this);
    callback(predicate);
    for (let i = 0; i < len; i++) {
      if (!__vela_call(predicate, thisArg, (this as unknown as Elements)[i], i, this)) {
        return false;
      }
    }
    return true;
  }
  fill(value: unknown, start: unknown = undefined, end: unknown = undefined): this {
    const len = typedLength(this);
    const n = elementOf(__vela_native("viewKind", this), value);
    const first = relative(start, len, 0);
    const last = relative(end, len, len);
    __vela_native("typedFill", this, n, first, last);
    return this;
  }
  filter(predicate: unknown, thisArg: unknown = undefined): TypedArray {
    const len = typedLength(this);
    callback(predicate);
    const kept: number[] = [];
    for (let i = 0; i < len; i++) {
      const value = (this as unknown as Elements)[i];
      if (__vela_call(predicate, thisArg, value, i, this)) {
        kept.push(value);
      }
    }
    const out = typedCreate(this, kept.length);
    for (let i = 0; i < kept.length; i++) {
      (out as unknown as Elements)[i] = kept[i];
    }
    return out;
  }
  find(predicate: unknown, thisArg: unknown = undefined): number | undefined {
    const len = typedLength(this);
    callback(predicate);
    for (let i = 0; i < len; i++) {
      const value = (this as unknown as Elements)[i];
      if (__vela_call(predicate, thisArg, value, i, this)) {
        return value;
      }
    }
    return undefined;
  }
  findIndex(predicate: unknown, thisArg: unknown = undefined): number {
    const len = typedLength(this);
    callback(predicate);
    for (let i = 0; i < len; i++) {
      if (__vela_call(predicate, thisArg, (this as unknown as Elements)[i], i, this)) {
        return i;
      }
    }
    return -1;
  }
  findLast(predicate: unknown, thisArg: unknown = undefined): number | undefined {
    const len = typedLength(this);
    callback(predicate);
    for (let i = len - 1; i >= 0; i--) {
      const value = (this as unknown as Elements)[i];
      if (__vela_call(predicate, thisArg, value, i, this)) {
        return value;
      }
    }
    return undefined;
  }
  findLastIndex(predicate: unknown, thisArg: unknown = undefined): number {
    const len = typedLength(this);
    callback(predicate);
    for (let i = len - 1; i >= 0; i--) {
      if (__vela_call(predicate, thisArg, (this as unknown as Elements)[i], i, this)) {
        return i;
      }
    }
    return -1;
  }
  forEach(visit: unknown, thisArg: unknown = undefined): void {
    const len = typedLength(this);
    callback(visit);
    for (let i = 0; i < len; i++) {
      __vela_call(visit, thisArg, (this as unknown as Elements)[i], i, this);
    }
  }
  includes(search: unknown, fromIndex: unknown = undefined): boolean {
    const len = typedLength(this);
    for (let i = relative(fromIndex, len, 0); i < len; i++) {
      if (sameValueZero((this as unknown as Elements)[i], search)) {
        return true;
      }
    }
    return false;
  }
  indexOf(search: unknown, fromIndex: unknown = undefined): number {
    const len = typedLength(this);
    for (let i = relative(fromIndex, len, 0); i < len; i++) {
      if ((this as unknown as Elements)[i] === search) {
        return i;
      }
    }
    return -1;
  }
  join(separator: unknown): string {
    const len = typedLength(this);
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
    const len = typedLength(this);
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
    const len = typedLength(this);
    callback(mapper);
    const out = typedCreate(this, len);
    for (let i = 0; i < len; i++) {
      (out as unknown as Elements)[i] = __vela_call(mapper, thisArg, (this as unknown as Elements)[i], i, this) as number;
    }
    return out;
  }
  reverse(): this {
    const len = typedLength(this);
    const elements = this as unknown as Elements;
    for (let i = 0, j = len - 1; i < j; i++, j--) {
      const swap = elements[i];
      elements[i] = elements[j];
      elements[j] = swap;
    }
    return this;
  }
  reduce(reducer: unknown, ...initial: unknown[]): unknown {
    const len = typedLength(this);
    callback(reducer);
    let i = 0;
    let acc: unknown = initial[0];
    if (initial.length === 0) {
      if (len === 0) {
        throw new TypeError("Reduce of empty array with no initial value");
      }
      acc = (this as unknown as Elements)[0];
      i = 1;
    }
    for (; i < len; i++) {
      acc = __vela_call(reducer, undefined, acc, (this as unknown as Elements)[i], i, this);
    }
    return acc;
  }
  reduceRight(reducer: unknown, ...initial: unknown[]): unknown {
    const len = typedLength(this);
    callback(reducer);
    let i = len - 1;
    let acc: unknown = initial[0];
    if (initial.length === 0) {
      if (len === 0) {
        throw new TypeError("Reduce of empty array with no initial value");
      }
      acc = (this as unknown as Elements)[i];
      i--;
    }
    for (; i >= 0; i--) {
      acc = __vela_call(reducer, undefined, acc, (this as unknown as Elements)[i], i, this);
    }
    return acc;
  }
  set(source: unknown, offset: unknown = undefined): void {
    const len = typedLength(this);
    const at = toInteger(offset);
    if (at < 0) {
      throw new RangeError("offset is out of bounds");
    }
    const sourceKind: number = __vela_native("viewKind", source);
    if (sourceKind >= 0 && sourceKind !== DATA_VIEW_KIND) {
      const count: number = __vela_native("viewLength", source);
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
    const len = typedLength(this);
    const first = relative(start, len, 0);
    const last = relative(end, len, len);
    const count = last > first ? last - first : 0;
    const out = typedCreate(this, count);
    if (count > 0) {
      __vela_native("typedCopy", this, first, out, 0, count);
    }
    return out;
  }
  some(predicate: unknown, thisArg: unknown = undefined): boolean {
    const len = typedLength(this);
    callback(predicate);
    for (let i = 0; i < len; i++) {
      if (__vela_call(predicate, thisArg, (this as unknown as Elements)[i], i, this)) {
        return true;
      }
    }
    return false;
  }
  sort(compare: unknown): this {
    typedComparator(compare);
    typedSortBy(this, typedLength(this), compare);
    return this;
  }
  subarray(start: unknown, end: unknown): TypedArray {
    const len = typedLength(this);
    const kind: number = __vela_native("viewKind", this);
    const first = relative(start, len, 0);
    const last = relative(end, len, len);
    const count = last > first ? last - first : 0;
    const offset: number = __vela_native("viewOffset", this);
    const buffer = __vela_native("viewBuffer", this);
    const begin = offset + first * typedSizes[kind];
    // TypedArraySpeciesCreate with the buffer, offset and length: Buffer's subarray is a
    // Buffer, a subclass's is the subclass.
    const S = typedSpeciesOf(this);
    if (S === undefined) {
      const C = typedClasses[kind] as unknown as new (b: unknown, o: number, n: number) => TypedArray;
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
    const len = typedLength(this);
    const out = typedCreate(this, len);
    for (let i = 0; i < len; i++) {
      (out as unknown as Elements)[i] = (this as unknown as Elements)[len - 1 - i];
    }
    return out;
  }
  toSorted(compare: unknown): TypedArray {
    typedComparator(compare);
    const len = typedLength(this);
    const out = typedCreate(this, len);
    __vela_native("typedCopy", this, 0, out, 0, len);
    typedSortBy(out, len, compare);
    return out;
  }
  with(index: unknown, value: unknown): TypedArray {
    const len = typedLength(this);
    const n = toInteger(index);
    const k = n < 0 ? len + n : n;
    const number = elementOf(__vela_native("viewKind", this), value);
    if (k < 0 || k >= len) {
      throw new RangeError("Invalid typed array index");
    }
    const out = typedCreate(this, len);
    __vela_native("typedCopy", this, 0, out, 0, len);
    (out as unknown as Elements)[k] = number;
    return out;
  }
  toLocaleString(): string {
    return this.join(",");
  }
}
__vela_native("defineProperty", TypedArray.prototype, "toString", Array.prototype.toString, 5);
// `get [Symbol.species]`: the constructor itself, unless a subclass says otherwise.
const typedSpecies = function (this: unknown): unknown {
  return this;
};
__vela_native("defineProperty", typedSpecies, "name", "get [Symbol.species]", 4);
__vela_native("defineAccessor", TypedArray, Symbol.species, typedSpecies, undefined, 1, 4);
__vela_native("defineProperty", TypedArray.prototype, Symbol.iterator, TypedArray.prototype.values, 5);
// `get [Symbol.toStringTag]`: the constructor's name, or undefined off a typed array.
const typedTag = function (this: unknown): string | undefined {
  const kind: number = __vela_native("viewKind", this);
  return kind < 0 || kind === DATA_VIEW_KIND ? undefined : typedNames[kind];
};
__vela_native("defineProperty", typedTag, "name", "get [Symbol.toStringTag]", 4);
__vela_native("defineAccessor", TypedArray.prototype, Symbol.toStringTag, typedTag, undefined, 1, 4);

class Int8Array extends TypedArray {
  constructor(source?: unknown, byteOffset?: unknown, count?: unknown) {
    super(typedToken, 0, source, byteOffset, count);
  }
}
class Uint8Array extends TypedArray {
  constructor(source?: unknown, byteOffset?: unknown, count?: unknown) {
    super(typedToken, 1, source, byteOffset, count);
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
// What objects the host makes inherit from: `ArrayBuffer.prototype`, then by kind.
// (A loop: array methods are not callable until intrinsics.ts registers them.)
const typedProtos: object[] = [ArrayBuffer.prototype];
for (let kind = 0; kind < typedClasses.length; kind++) {
  typedProtos[kind + 1] = (typedClasses[kind] as unknown as { prototype: object }).prototype;
}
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
  return __vela_native("dataGet", view, kind, at, !!littleEndian);
}

function dataViewSet(view: unknown, kind: number, byteOffset: unknown, value: unknown, littleEndian: unknown, method: string): void {
  const at = dataViewIndex(view, byteOffset, method);
  const n = elementOf(kind, value);
  __vela_native("dataSet", view, kind, at, n, !!littleEndian);
}

// A `DataView` getter's receiver check.
function dataViewFor(view: unknown, getter: string): void {
  if (__vela_native("viewKind", view) !== DATA_VIEW_KIND) {
    throw new TypeError("Method get DataView.prototype." + getter + " called on incompatible receiver " + describeReceiver(view));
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
    const offset = toIndex(byteOffset, "Start offset " + shownText(byteOffset) + " is outside the bounds of the buffer");
    if (offset > total) {
      throw new RangeError("Start offset " + offset + " is outside the bounds of the buffer");
    }
    const count = byteLength === undefined ? total - offset : toIndex(byteLength, "Invalid DataView length " + shownText(byteLength));
    if (offset + count > total) {
      throw new RangeError("Invalid DataView length " + count);
    }
    __vela_native("viewNew", this, DATA_VIEW_KIND, buffer, offset, count);
  }
  get buffer(): ArrayBuffer {
    dataViewFor(this, "buffer");
    return __vela_native("viewBuffer", this);
  }
  get byteLength(): number {
    dataViewFor(this, "byteLength");
    return __vela_native("viewLength", this);
  }
  get byteOffset(): number {
    dataViewFor(this, "byteOffset");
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
