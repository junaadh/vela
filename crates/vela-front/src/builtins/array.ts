// `Array` and `Array.prototype`, with the sorting and hole helpers they use.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// What the iteration methods call: `(value, index, array)`.
type ArrayCallback<T, R> = (value: T, index: number, array: T[]) => R;
// What `sort` orders by: negative, zero or positive.
type Comparator<T> = (a: T, b: T) => number;

// What `sort` compares by default: strings, with `undefined` last.
function defaultCompare(a: unknown, b: unknown): number {
  if (a === undefined) {
    return b === undefined ? 0 : 1;
  }
  if (b === undefined) {
    return -1;
  }
  const x = stringOf(a);
  const y = stringOf(b);
  if (x < y) {
    return -1;
  }
  return x > y ? 1 : 0;
}

// Sorts `items`, an array no program sees, in place: by what `compare` gives, or with
// `byText` by their text when no conversion runs code; `kind` is `sort::Kind`. The VM does it (`Vm::sort_items`):
// this only runs for a `compare` that is a class or a proxy.
const sortItems = <T>(items: T[], compare: Comparator<T>, byText: boolean, kind: number): void => {
  sortItems(items, (a: T, b: T): number => compare(a, b), byText, kind);
};
const ARRAY_SORT = 0;
const COPY_SORT = 1;
const TYPED_SORT = 2;
// Arrays currently being joined, to break cycles without calling patchable methods.
const joiningArrays: unknown[] = [];

function checkComparator(compare: unknown): void {
  if (compare !== undefined && typeof compare !== "function") {
    throw new TypeError("The comparison function must be either a function or undefined: " + shownReceiver(compare));
  }
}

// `sort` of `target`, its comparison function checked.
function sortArray<T>(target: T[], compare: Comparator<T> | undefined, kind: number): T[] {
  const len = target.length;
  if (len < 2) {
    return target;
  }
  // A copy is sorted, so what `compare` does to the array is overwritten. `undefined`s are
  // not compared: they go after the rest, and holes go last and stay holes.
  const holey: boolean = __vela_native("holey", target);
  const present = copyRange(target, 0, len);
  let count = 0;
  let absent = 0;
  for (let i = 0; i < len; i++) {
    const item = present[i];
    if (item !== undefined) {
      present[count] = item;
      count++;
    } else if (holey && !(i in present)) {
      absent++;
    }
  }
  present.length = count;
  sortItems(present, compare === undefined ? defaultCompare : compare, compare === undefined, kind);
  for (let i = 0; i < count; i++) {
    target[i] = present[i];
  }
  for (let i = count; i < len - absent; i++) {
    target[i] = undefined as T;
  }
  for (let i = len - absent; i < len; i++) {
    delete target[i];
  }
  return target;
}

// ArraySpeciesCreate, when it makes anything but a plain array: what
// `source.constructor[Symbol.species]` constructs from `length` (a subclass of
// `Array`, say). `undefined` is a plain array, which the caller makes itself.
function arraySpecies<U>(source: unknown, length: number): U[] | undefined {
  if (__vela_native("plainSpecies", source)) {
    return undefined;
  }
  let C: unknown = (source as { constructor?: unknown }).constructor;
  if (isObject(C)) {
    C = (C as Properties)[Symbol.species];
    if (C === null) {
      return undefined;
    }
  }
  if (C === undefined || C === Array) {
    return undefined;
  }
  if (!isConstructor(C)) {
    throw new TypeError("object.constructor[Symbol.species] is not a constructor");
  }
  return new (C as new (length: number) => U[])(length);
}

// `array.length = value` for an object `value`, which the VM leaves to the library.
const setArrayLength = function (this: unknown[], value: unknown): void {
  this.length = arrayLength(value);
};

// Moves item `from` of `source` to `to`, or the lack of one.
function moveItem(source: unknown[], from: number, to: number): void {
  if (from in source) {
    source[to] = source[from];
  } else {
    delete source[to];
  }
}

// The length once `added` items join `len`.
function grownLength(len: number, added: number): number {
  if (len + added > 9007199254740991) {
    throw new TypeError("Invalid array length");
  }
  return len + added;
}

// What a method returns: `out`, or its elements defined on `made`, what
// `arraySpecies` gave. Some methods set `made`'s length too (`sized`).
function speciesResult<U>(made: U[] | undefined, out: U[], sized: boolean): U[] {
  if (made === undefined) {
    return out;
  }
  for (let i = 0; i < out.length; i++) {
    if (i in out) {
      __vela_native("defineProperty", made, i, out[i], 7);
    }
  }
  if (sized) {
    made.length = out.length;
  }
  return made;
}

// The elements of `source`, an array or array-like, from `from` to `to`, as a plain
// array. Holes stay holes.
function copyRange<T>(source: ArrayLike<T>, from: number, to: number): T[] {
  if (__vela_native("arrayDirect", source)) {
    return __vela_native("arrayBuiltin", source, "slice", [from, to]) as T[];
  }
  const out: T[] = [];
  for (let i = from; i < to; i++) {
    if (i in source) {
      createDataProperty(out, i - from, source[i]);
    }
  }
  out.length = to > from ? to - from : 0;
  return out;
}

// `array.flat(depth)` into `out`. Holes are skipped at every level.
function flatten(items: ArrayLike<unknown>, depth: number, out: unknown[]): unknown[] {
  const holey: boolean = __vela_native("holey", items);
  const len = items.length;
  for (let i = 0; i < len; i++) {
    if (holey && !(i in items)) {
      continue;
    }
    const item = items[i];
    if (item === undefined && !(i in items)) {
      continue;
    }
    if (depth > 0 && __vela_native("isArray", item)) {
      flatten(item as unknown[], depth - 1, out);
    } else {
      createDataProperty(out, out.length, item);
    }
  }
  return out;
}

// Appends `source`'s elements to `out`; with `keepHoles`, a hole stays a hole.
// IsConcatSpreadable: `[Symbol.isConcatSpreadable]` says, else whether it is an array.
function isConcatSpreadable(value: unknown): boolean {
  if ((typeof value !== "object" && typeof value !== "function") || value === null) {
    return false;
  }
  const spreadable = (value as Properties)[Symbol.isConcatSpreadable];
  return spreadable !== undefined ? !!spreadable : __vela_native("isArray", value);
}

function appendAll<T>(out: T[], source: ArrayLike<T>, keepHoles: boolean): void {
  if (!keepHoles || !__vela_native("holey", source)) {
    for (let i = 0; i < source.length; i++) {
      createDataProperty(out, out.length, source[i]);
    }
    return;
  }
  for (let i = 0; i < source.length; i++) {
    if (i in source) {
      createDataProperty(out, out.length, source[i]);
    } else {
      out.length = out.length + 1;
    }
  }
}

// A copy with holes read as `undefined`, as the `to*` methods and `with` make.
function dense<T>(items: ArrayLike<T>): T[] {
  const out: T[] = [];
  for (let i = 0; i < items.length; i++) {
    createDataProperty(out, out.length, items[i]);
  }
  return out;
}

class Array<T> {
  // `Array(n)` is `n` holes; `Array(a, b)` is `[a, b]`.
  constructor(...items: T[]) {
    let out: T[] = items;
    if (items.length === 1 && typeof items[0] === "number") {
      out = [];
      out.length = items[0];
    }
    // `super()` from a subclass: the array is an instance of it (`new.target`'s).
    const proto: unknown = this === undefined ? undefined : Object.getPrototypeOf(this);
    if (proto !== undefined && proto !== Array.prototype) {
      Object.setPrototypeOf(out, proto as object);
    }
    return out;
  }
  static get [Symbol.species](): unknown {
    return this;
  }
  static isArray(value: unknown): value is unknown[] {
    return __vela_native("isArray", value);
  }
  static of<U>(...items: U[]): U[] {
    const C: unknown = this;
    if (C === Array || !isConstructor(C)) {
      return items;
    }
    return speciesResult(new (C as new (length: number) => U[])(items.length), items, true);
  }
  static from<U>(source: Iterable<U> | ArrayLike<U>): U[];
  static from<U, R>(source: Iterable<U> | ArrayLike<U>, mapper: (value: U, index: number) => R, thisArg?: unknown): R[];
  static from(source: unknown, mapper: unknown = undefined, thisArg: unknown = undefined): unknown[] {
    if (mapper !== undefined) {
      callback(mapper);
    }
    if (source === undefined || source === null) {
      throw new TypeError((source === null ? "object null" : "undefined") + " is not iterable (cannot read property Symbol(Symbol.iterator))");
    }
    const C = this as new (length?: number) => unknown[];
    const construct = C !== Array && isConstructor(C);
    const method = (source as Properties)[Symbol.iterator];
    if (method === undefined || method === null) {
      const like = source as ArrayLike<unknown>;
      const len = toLength(like.length);
      const out = construct ? new C(len) : new Array<unknown>(len);
      for (let i = 0; i < len; i++) {
        const value: unknown = mapper === undefined ? like[i] : __vela_call(mapper, thisArg, like[i], i);
        __vela_native("defineProperty", out, i, value, 7);
      }
      out.length = len;
      return out;
    }
    if (typeof method !== "function") throw new TypeError("Iterator is not callable");
    const out: unknown[] = construct ? new C() : [];
    const iterator = __vela_call(method, source) as Iterator<unknown>;
    if (!isObject(iterator)) throw new TypeError("Iterator is not an object");
    const next = iterator.next;
    let i = 0;
    for (;;) {
      const step = __vela_call(next, iterator) as IteratorResult<unknown>;
      if (!isObject(step)) throw new TypeError("Iterator result is not an object");
      if (step.done) break;
      const item = step.value;
      try {
        const value: unknown = mapper === undefined ? item : __vela_call(mapper, thisArg, item, i);
        __vela_native("defineProperty", out, i, value, 7);
      } catch (error) {
        closeIteratorThrowing(iterator);
        throw error;
      }
      i++;
    }
    out.length = i;
    return out;
  }
  // Array.fromAsync: a promise for the array of awaited values. Errors reject it.
  static fromAsync(source: unknown, mapper: unknown = undefined, thisArg: unknown = undefined): Promise<unknown[]> {
    return new Promise((resolve: (value: unknown) => void, reject: (reason: unknown) => void) => {
      const run = async (): Promise<unknown[]> => {
        if (mapper !== undefined && typeof mapper !== "function") {
          throw new TypeError("Array.fromAsync mapper is not a function");
        }
        if (source === undefined || source === null) {
          throw new TypeError("Array.fromAsync needs an iterable or array-like");
        }
        const C = this as unknown;
        const construct = C !== Array && isConstructor(C);
        const out: unknown[] = construct ? new (C as new () => unknown[])() : [];
        const mapValue = async (item: unknown, index: number): Promise<unknown> => {
          const mapped = mapper === undefined ? item : __vela_call(mapper, thisArg, item, index);
          return await mapped;
        };
        const asyncMethod = (source as Properties)[Symbol.asyncIterator];
        if (asyncMethod !== undefined && asyncMethod !== null) {
          if (typeof asyncMethod !== "function") throw new TypeError("Symbol.asyncIterator is not a function");
          const iterator = __vela_call(asyncMethod, source) as { next: () => unknown };
          if (!isObject(iterator)) throw new TypeError("Iterator is not an object");
          let index = 0;
          for (;;) {
            const step = await iterator.next() as { done?: unknown; value?: unknown };
            if (!isObject(step)) throw new TypeError("Iterator result is not an object");
            if (step.done) break;
            const value = await mapValue(step.value, index);
            __vela_native("defineProperty", out, index, value, 7);
            index++;
          }
          out.length = index;
          return out;
        }
        const syncMethod = (source as Properties)[Symbol.iterator];
        if (syncMethod !== undefined && syncMethod !== null) {
          if (typeof syncMethod !== "function") throw new TypeError("Iterator is not callable");
          const iterator = __vela_call(syncMethod, source) as Iterator<unknown>;
          if (!isObject(iterator)) throw new TypeError("Iterator is not an object");
          const next = iterator.next;
          let index = 0;
          for (;;) {
            const step = __vela_call(next, iterator) as IteratorResult<unknown>;
            if (!isObject(step)) throw new TypeError("Iterator result is not an object");
            if (step.done) break;
            try {
              const value = await mapValue(step.value, index);
              __vela_native("defineProperty", out, index, value, 7);
            } catch (error) {
              closeIteratorThrowing(iterator);
              throw error;
            }
            index++;
          }
          out.length = index;
          return out;
        }
        const like = source as ArrayLike<unknown>;
        const len = toLength(like.length);
        for (let i = 0; i < len; i++) {
          const value = await mapValue(await like[i], i);
          __vela_native("defineProperty", out, i, value, 7);
        }
        out.length = len;
        return out;
      };
      run().then(resolve, reject);
    });
  }
  values(): IterableIterator<T> {
    return new ArrayIterator(toObject(this) as T[], 0) as IterableIterator<T>;
  }
  keys(): IterableIterator<number> {
    return new ArrayIterator(toObject(this) as T[], 1) as IterableIterator<number>;
  }
  entries(): IterableIterator<[number, T]> {
    return new ArrayIterator(toObject(this) as T[], 2) as IterableIterator<[number, T]>;
  }
  at(index: number): T | undefined {
    const len = this.length;
    let i = toInteger(index);
    if (i < 0) {
      i += len;
    }
    return i < 0 || i >= len ? undefined : this[i];
  }
  concat(...items: (T | ArrayLike<T>)[]): T[] {
    // `this` first, as one more item: an array as the VM copies it, when it spreads.
    const self = toObject(this) as T[];
    const made = arraySpecies<T>(self, 0);
    const native = __vela_native("arrayDirect", self) && isConcatSpreadable(self);
    const out: T[] = native ? copyRange(self, 0, self.length) : [];
    for (const part of native ? items : [self, ...items]) {
      if (!isConcatSpreadable(part)) {
        createDataProperty(out, out.length, part as T);
      } else if (__vela_native("arrayDirect", part)) {
        appendAll(out, part as T[], true);
      } else {
        // An array-like that asks to be spread: its elements, absent ones left as holes.
        const source = part as ArrayLike<T>;
        const start = out.length;
        const length = toLength(source.length);
        for (let i = 0; i < length; i++) {
          if (i in source) {
            createDataProperty(out, start + i, source[i]);
          }
        }
        out.length = start + length;
      }
    }
    return speciesResult(made, out, true);
  }
  copyWithin(target: number, start: number, end: number | undefined = undefined): this {
    const source = toObject(this) as T[];
    const len = toLength(source.length);
    const to = relative(target, len, 0);
    const from = relative(start, len, 0);
    const last = relative(end, len, len);
    const count = last - from < len - to ? last - from : len - to;
    if (from < to && to < from + count) {
      for (let i = count - 1; i >= 0; i--) {
        moveItem(source, from + i, to + i);
      }
    } else {
      for (let i = 0; i < count; i++) {
        moveItem(source, from + i, to + i);
      }
    }
    return source as this;
  }
  every(predicate: ArrayCallback<T, unknown>, thisArg: unknown = undefined): boolean {
    const source = toObject(this) as T[];
    callback(predicate);
    const holey: boolean = __vela_native("holey", source);
    const len = toLength(source.length);
    for (let i = 0; i < len; i++) {
      if (holey && !(i in source)) {
        continue;
      }
      const item = source[i];
      if (!holey && item === undefined && !(i in source)) {
        continue;
      }
      if (!__vela_call(predicate, thisArg, item, i, source)) {
        return false;
      }
    }
    return true;
  }
  fill(value: T, start: number | undefined = undefined, end: number | undefined = undefined): this {
    const len = this.length;
    const last = relative(end, len, len);
    for (let i = relative(start, len, 0); i < last; i++) {
      this[i] = value;
    }
    return this;
  }
  filter(predicate: ArrayCallback<T, unknown>, thisArg: unknown = undefined): T[] {
    const source = toObject(this) as T[];
    callback(predicate);
    const made = arraySpecies<T>(source, 0);
    const out: T[] = [];
    const holey: boolean = __vela_native("holey", source);
    const len = toLength(source.length);
    for (let i = 0; i < len; i++) {
      if (holey && !(i in source)) {
        continue;
      }
      const item = source[i];
      if (!holey && item === undefined && !(i in source)) {
        continue;
      }
      if (__vela_call(predicate, thisArg, item, i, source)) {
        createDataProperty(out, out.length, item);
      }
    }
    return speciesResult(made, out, false);
  }
  find(predicate: ArrayCallback<T, unknown>, thisArg: unknown = undefined): T | undefined {
    const source = toObject(this) as T[];
    callback(predicate);
    const len = toLength(source.length);
    for (let i = 0; i < len; i++) {
      const item = source[i];
      if (__vela_call(predicate, thisArg, item, i, source)) {
        return item;
      }
    }
    return undefined;
  }
  findIndex(predicate: ArrayCallback<T, unknown>, thisArg: unknown = undefined): number {
    const source = toObject(this) as T[];
    callback(predicate);
    const len = toLength(source.length);
    for (let i = 0; i < len; i++) {
      if (__vela_call(predicate, thisArg, source[i], i, source)) {
        return i;
      }
    }
    return -1;
  }
  findLast(predicate: ArrayCallback<T, unknown>, thisArg: unknown = undefined): T | undefined {
    const source = toObject(this) as T[];
    callback(predicate);
    for (let i = toLength(source.length) - 1; i >= 0; i--) {
      const item = source[i];
      if (__vela_call(predicate, thisArg, item, i, source)) {
        return item;
      }
    }
    return undefined;
  }
  findLastIndex(predicate: ArrayCallback<T, unknown>, thisArg: unknown = undefined): number {
    const source = toObject(this) as T[];
    callback(predicate);
    for (let i = toLength(source.length) - 1; i >= 0; i--) {
      if (__vela_call(predicate, thisArg, source[i], i, source)) {
        return i;
      }
    }
    return -1;
  }
  flat(depth: number | undefined = undefined): unknown[] {
    const source = toObject(this) as ArrayLike<unknown>;
    const levels = depth === undefined ? 1 : toInteger(depth);
    const made = arraySpecies<unknown>(source, 0);
    return speciesResult(made, flatten(source, levels, []), false);
  }
  flatMap<U>(mapper: ArrayCallback<T, U | readonly U[]>, thisArg: unknown = undefined): U[] {
    const source = toObject(this) as T[];
    callback(mapper);
    const made = arraySpecies<U>(source, 0);
    const out: unknown[] = [];
    const holey: boolean = __vela_native("holey", source);
    const len = toLength(source.length);
    for (let i = 0; i < len; i++) {
      if (holey && !(i in source)) {
        continue;
      }
      const item = source[i];
      if (!holey && item === undefined && !(i in source)) {
        continue;
      }
      const mapped = __vela_call(mapper, thisArg, item, i, source);
      if (__vela_native("isArray", mapped)) {
        flatten(mapped, 0, out);
      } else {
        createDataProperty(out, out.length, mapped);
      }
    }
    return speciesResult(made, out as U[], false);
  }
  forEach(visit: ArrayCallback<T, void>, thisArg: unknown = undefined): void {
    const source = toObject(this) as T[];
    callback(visit);
    const holey: boolean = __vela_native("holey", source);
    const len = toLength(source.length);
    for (let i = 0; i < len; i++) {
      if (holey && !(i in source)) {
        continue;
      }
      const item = source[i];
      if (!holey && item === undefined && !(i in source)) {
        continue;
      }
      __vela_call(visit, thisArg, item, i, source);
    }
  }
  // The VM joins arrays itself; it calls this one when an element is an object.
  // The VM runs these on arrays itself; here they are values (`super.push`,
  // `Array.prototype.slice.call(arguments)`) and work on array-likes too.
  push(...items: T[]): number {
    if (__vela_native("arrayDirect", this)) {
      return __vela_native("arrayBuiltin", this, "push", items);
    }
    const source = toObject(this) as T[];
    const len = toLength(source.length);
    const total = len + items.length;
    if (total > 9007199254740991) {
      throw new TypeError("Pushing " + items.length + " elements on an array-like of length " + len + " is disallowed by ECMA-262");
    }
    for (let i = 0; i < items.length; i++) {
      source[len + i] = items[i];
    }
    source.length = total;
    return total;
  }
  pop(): T | undefined {
    if (__vela_native("arrayDirect", this)) {
      return __vela_native("arrayBuiltin", this, "pop", []);
    }
    const source = toObject(this) as T[];
    const len = toLength(source.length);
    if (len === 0) {
      source.length = 0;
      return undefined;
    }
    const value = source[len - 1];
    delete source[len - 1];
    source.length = len - 1;
    return value;
  }
  slice(start?: number, end?: number): T[] {
    const source = toObject(this) as ArrayLike<T>;
    const len = toLength(source.length);
    const from = relative(start, len, 0);
    const to = relative(end, len, len);
    const made = arraySpecies<T>(this, to > from ? to - from : 0);
    return speciesResult(made, copyRange(source, from, to), true);
  }
  indexOf(needle: T, fromIndex: number | undefined = undefined): number {
    if (__vela_native("arrayDirect", this)) {
      return fromIndex === undefined
        ? __vela_native("arrayBuiltin", this, "indexOf", [needle])
        : __vela_native("arrayBuiltin", this, "indexOf", [needle, position(fromIndex)]);
    }
    const source = toObject(this) as ArrayLike<T>;
    const len = toLength(source.length);
    for (let i = relative(fromIndex, len, 0); i < len; i++) {
      if (i in source && source[i] === needle) {
        return i;
      }
    }
    return -1;
  }
  includes(needle: T, fromIndex: number | undefined = undefined): boolean {
    if (__vela_native("arrayDirect", this)) {
      return fromIndex === undefined
        ? __vela_native("arrayBuiltin", this, "includes", [needle])
        : __vela_native("arrayBuiltin", this, "includes", [needle, position(fromIndex)]);
    }
    const source = toObject(this) as ArrayLike<T>;
    const len = toLength(source.length);
    for (let i = relative(fromIndex, len, 0); i < len; i++) {
      const item = source[i];
      if (item === needle || (item !== item && needle !== needle)) {
        return true;
      }
    }
    return false;
  }
  join(separator?: string): string {
    const source = toObject(this) as ArrayLike<T>;
    const len = toLength(source.length);
    const glue = separator === undefined ? "," : stringOf(separator);
    for (let i = 0; i < joiningArrays.length; i++) {
      if (joiningArrays[i] === source) {
        return "";
      }
    }
    __vela_native("appendElement", joiningArrays, source);
    try {
      let out = "";
      for (let i = 0; i < len; i++) {
        if (i > 0) {
          out += glue;
        }
        const item = source[i];
        if (item !== undefined && item !== null) {
          out += stringOf(item);
        }
      }
      return out;
    } finally {
      joiningArrays.pop();
    }
  }
  lastIndexOf(searchElement: T, ...fromIndex: number[]): number {
    const source = toObject(this) as T[];
    const len = toLength(source.length);
    if (len === 0) {
      return -1;
    }
    // Adding 0 makes -0 a 0: the index a match returns.
    let i = fromIndex.length === 0 ? len - 1 : toInteger(fromIndex[0]) + 0;
    if (i < 0) {
      i += len;
    }
    if (i >= len) {
      i = len - 1;
    }
    for (; i >= 0; i--) {
      if (source[i] === searchElement && i in source) {
        return i;
      }
    }
    return -1;
  }
  map<U>(mapper: ArrayCallback<T, U>, thisArg: unknown = undefined): U[] {
    const source = toObject(this) as T[];
    callback(mapper);
    const len = toLength(source.length);
    const made = arraySpecies<U>(source, len);
    const out: U[] = [];
    const holey: boolean = __vela_native("holey", source);
    for (let i = 0; i < len; i++) {
      // A hole stays one in the result.
      if (holey && !(i in source)) {
        out.length = i + 1;
        continue;
      }
      const item = source[i];
      if (!holey && item === undefined && !(i in source)) {
        out.length = i + 1;
        continue;
      }
      createDataProperty(out, out.length, __vela_call(mapper, thisArg, item, i, source) as U);
    }
    return speciesResult(made, out, false);
  }
  reduce(reducer: (previous: T, current: T, index: number, array: T[]) => T): T;
  reduce<U>(reducer: (previous: U, current: T, index: number, array: T[]) => U, initialValue: U): U;
  reduce<U>(reducer: (previous: U, current: T, index: number, array: T[]) => U, ...initial: U[]): U {
    const source = toObject(this) as T[];
    callback(reducer);
    const holey: boolean = __vela_native("holey", source);
    const len = toLength(source.length);
    let i = 0;
    let acc: U;
    if (initial.length > 0) {
      acc = initial[0];
    } else {
      while (i < len && !(i in source)) {
        i++;
      }
      if (i >= len) {
        throw new TypeError("Reduce of empty array with no initial value");
      }
      acc = source[i] as unknown as U;
      i++;
    }
    for (; i < len; i++) {
      if (holey && !(i in source)) {
        continue;
      }
      const item = source[i];
      if (!holey && item === undefined && !(i in source)) {
        continue;
      }
      acc = reducer(acc, item, i, source);
    }
    return acc;
  }
  reduceRight(reducer: (previous: T, current: T, index: number, array: T[]) => T): T;
  reduceRight<U>(reducer: (previous: U, current: T, index: number, array: T[]) => U, initialValue: U): U;
  reduceRight<U>(reducer: (previous: U, current: T, index: number, array: T[]) => U, ...initial: U[]): U {
    const source = toObject(this) as T[];
    callback(reducer);
    const holey: boolean = __vela_native("holey", source);
    let i = toLength(source.length) - 1;
    let acc: U;
    if (initial.length > 0) {
      acc = initial[0];
    } else {
      while (i >= 0 && !(i in source)) {
        i--;
      }
      if (i < 0) {
        throw new TypeError("Reduce of empty array with no initial value");
      }
      acc = source[i] as unknown as U;
      i--;
    }
    for (; i >= 0; i--) {
      if (holey && !(i in source)) {
        continue;
      }
      const item = source[i];
      if (!holey && item === undefined && !(i in source)) {
        continue;
      }
      acc = reducer(acc, item, i, source);
    }
    return acc;
  }
  reverse(): T[] {
    const source = toObject(this) as T[];
    const len = toLength(source.length);
    if (__vela_native("arrayDirect", source) && !__vela_native("holey", source)) {
      for (let i = 0, j = len - 1; i < j; i++, j--) {
        const swap = source[i];
        source[i] = source[j];
        source[j] = swap;
      }
      return source;
    }
    for (let i = 0, j = len - 1; i < j; i++, j--) {
      const lower = i in source;
      const low = lower ? source[i] : undefined;
      const upper = j in source;
      const high = upper ? source[j] : undefined;
      if (upper) {
        source[i] = high as T;
      } else if (lower) {
        delete source[i];
      }
      if (lower) {
        source[j] = low as T;
      } else if (upper) {
        delete source[j];
      }
    }
    return source;
  }
  shift(): T | undefined {
    const source = toObject(this) as T[];
    const len = toLength(source.length);
    if (len === 0) {
      source.length = 0;
      return undefined;
    }
    const first = source[0];
    if (__vela_native("spliceElements", source, 0, 1, undefined)) {
      return first;
    }
    for (let i = 1; i < len; i++) {
      moveItem(source, i, i - 1);
    }
    delete source[len - 1];
    source.length = len - 1;
    return first;
  }
  some(predicate: ArrayCallback<T, unknown>, thisArg: unknown = undefined): boolean {
    const source = toObject(this) as T[];
    callback(predicate);
    const holey: boolean = __vela_native("holey", source);
    const len = toLength(source.length);
    for (let i = 0; i < len; i++) {
      if (holey && !(i in source)) {
        continue;
      }
      const item = source[i];
      if (!holey && item === undefined && !(i in source)) {
        continue;
      }
      if (__vela_call(predicate, thisArg, item, i, source)) {
        return true;
      }
    }
    return false;
  }
  sort(compare?: Comparator<T>): this {
    checkComparator(compare);
    sortArray(this, compare, ARRAY_SORT);
    return this;
  }
  splice(...args: unknown[]): T[] {
    const source = toObject(this) as T[];
    const len = toLength(source.length);
    const from = relative(args[0], len, 0);
    let count = 0;
    if (args.length === 1) {
      count = len - from;
    } else if (args.length > 1) {
      count = toInteger(args[1]);
      count = count < 0 ? 0 : count > len - from ? len - from : count;
    }
    const items = copyRange(args, 2, args.length) as T[];
    const added = items.length;
    const total = grownLength(len - count, added);
    const made = arraySpecies<T>(source, count);
    const removed = speciesResult(made, copyRange(source, from, from + count), true);
    if (__vela_native("spliceElements", source, from, count, items)) {
      return removed;
    }
    if (added < count) {
      for (let i = from; i < len - count; i++) {
        moveItem(source, i + count, i + added);
      }
      for (let i = len; i > total; i--) {
        delete source[i - 1];
      }
    } else if (added > count) {
      for (let i = len - count; i > from; i--) {
        moveItem(source, i + count - 1, i + added - 1);
      }
    }
    for (let i = 0; i < added; i++) {
      source[from + i] = items[i];
    }
    source.length = total;
    return removed;
  }
  toReversed(): T[] {
    return dense(this).reverse();
  }
  toSorted(compare?: Comparator<T>): T[] {
    checkComparator(compare);
    return sortArray(dense(this), compare, COPY_SORT);
  }
  toSpliced(...args: unknown[]): T[] {
    const copy = dense(this);
    __vela_call(Array.prototype.splice, copy, ...args);
    return copy;
  }
  toString(): string {
    const source = toObject(this) as Properties;
    const join = source.join;
    return (typeof join === "function" ? __vela_call(join, source) : __vela_call(objectToString, source)) as string;
  }
  unshift(...items: T[]): number {
    const source = toObject(this) as T[];
    const len = toLength(source.length);
    const total = grownLength(len, items.length);
    if (__vela_native("spliceElements", source, 0, 0, items)) {
      return total;
    }
    if (items.length > 0) {
      for (let i = len; i > 0; i--) {
        moveItem(source, i - 1, i + items.length - 1);
      }
      for (let i = 0; i < items.length; i++) {
        source[i] = items[i];
      }
    }
    source.length = total;
    return total;
  }
  with(index: number, value: T): T[] {
    const len = this.length;
    let i = toInteger(index);
    if (i < 0) {
      i += len;
    }
    if (i < 0 || i >= len) {
      throw new RangeError("Invalid index : " + index);
    }
    const copy = dense(this);
    copy[i] = value;
    return copy;
  }
}

// Arrays iterate their values, as `values()` does: the same function.
// The intrinsic array prototype starts empty and owns a writable length.
__vela_native("defineProperty", Array.prototype, "length", 0, 1);
// The lengths the specification gives methods that take any number of arguments.
for (const [name, length] of [["concat", 1], ["push", 1], ["unshift", 1], ["splice", 2], ["toSpliced", 2]] as const) {
  __vela_native("defineProperty", Array.prototype[name], "length", length, 4);
}
// What the VM compares to know that `slice` and the like make plain arrays.
__vela_native("arraySetup", Array, __vela_native("getterOf", Array, Symbol.species), Symbol.species);
__vela_native("setIntrinsic", 93, Array.prototype.join);
__vela_native("setIntrinsic", 94, Array.prototype.toString);
const arrayValues = Array.prototype.values;
__vela_native("defineProperty", Array.prototype, Symbol.iterator, arrayValues, 5);

// The `arguments` object: indexed and `length` like the parameter list, not an array.
// The tag is what `Object.prototype.toString` reports (`[object Arguments]`).
// The VM copies the one for no arguments: an unmapped one's `callee` throws, a mapped
// one's is the function.
const noArguments = {};
__vela_native("defineProperty", noArguments, "length", 0, 5);
__vela_native("defineAccessor", noArguments, "callee", throwTypeError, throwTypeError, 3, 0);
__vela_native("defineProperty", noArguments, Symbol.toStringTag, "Arguments", 4);
__vela_native("defineProperty", noArguments, Symbol.iterator, arrayValues, 5);
const mappedNoArguments = {};
__vela_native("defineProperty", mappedNoArguments, "length", 0, 5);
__vela_native("defineProperty", mappedNoArguments, "callee", undefined, 5);
__vela_native("defineProperty", mappedNoArguments, Symbol.toStringTag, "Arguments", 4);
__vela_native("defineProperty", mappedNoArguments, Symbol.iterator, arrayValues, 5);
const argumentsObject = (values: unknown[]): object => __vela_native("argumentsObject", noArguments, values);
// A sloppy function with plain parameters: `callee` is the function.
// A plain write to parameter `i` of a function whose `arguments` is only read: the
// argument it was passed, if any, follows (`Aliasing::Forward` in desugar.rs).
const syncParameter = (result: unknown, args: Properties, i: number, value: unknown): unknown => {
  if (i < (args.length as number)) {
    args[i] = value;
  }
  return result;
};

// The VM runs it itself (`Direct::MappedArgumentsObject`).
const mappedArgumentsObject = (values: unknown[], callee: unknown): object => {
  const made = __vela_native("argumentsObject", mappedNoArguments, values) as Properties;
  made.callee = callee;
  return made;
};

// Its parameters are its `arguments` (a mapped arguments object): the compiler reads and
// writes parameter `i` as `view[i]` (see `desugar.rs`), which is property `i` of
// `arguments` while that is mapped. `delete`, or redefining it as an accessor or
// read-only, unmaps it: the VM leaves the value it had in the map, which is the
// parameter's from then on (`Heap::unmap_argument`). A parameter past the arguments
// given is never mapped.
const argumentsMap: symbol = __vela_native("newPrivateSymbol", "argumentsMap");
__vela_native("setIntrinsic", 51, argumentsMap);
type ArgumentsView = { args: Properties; map: unknown[] };
// Per parameter count, the prototype whose accessors are the views' elements.
const viewPrototypes: object[] = [];
const viewPrototype = (params: number): object => {
  let proto = viewPrototypes[params];
  if (proto === undefined) {
    proto = __vela_native("createObject", null);
    for (let i = 0; i < params; i++) {
      const get = function (this: ArgumentsView): unknown {
        return __vela_native("propertyFlags", this.map, i) < 0 ? this.args[i] : this.map[i];
      };
      const set = function (this: ArgumentsView, value: unknown): void {
        if (__vela_native("propertyFlags", this.map, i) < 0) {
          this.args[i] = value;
        } else {
          createDataProperty(this.map, i, value);
        }
      };
      __vela_native("defineAccessor", proto, i, get, set, 3, 0);
    }
    createDataProperty(viewPrototypes, params, proto);
  }
  return proto;
};
const argumentsView = (args: Properties, params: number): object => {
  const map: unknown[] = [];
  map.length = params;
  for (let i = args.length as number; i < params; i++) {
    createDataProperty(map, i, undefined);
  }
  __vela_native("defineProperty", args, argumentsMap, map, 0);
  const view = __vela_native("createObject", viewPrototype(params)) as ArgumentsView;
  view.args = args;
  view.map = map;
  return view;
};

// The names `with` would not bind from an array (ES2015 on), on a null-prototype object.
const arrayUnscopables = __vela_native("createObject", null) as Properties;
for (const name of ["at", "copyWithin", "entries", "fill", "find", "findIndex", "findLast", "findLastIndex", "flat", "flatMap", "includes", "keys", "toReversed", "toSorted", "toSpliced", "values"]) {
  arrayUnscopables[name] = true;
}
__vela_native("defineProperty", Array.prototype, Symbol.unscopables, arrayUnscopables, 4);
