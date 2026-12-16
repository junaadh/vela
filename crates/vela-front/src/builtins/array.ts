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

// A stable merge sort of `items` by `compare`, in place.
function mergeSort<T>(items: T[], compare: Comparator<T>): T[] {
  const len = items.length;
  let from = items.slice();
  let to = items.slice();
  for (let width = 1; width < len; width = width * 2) {
    for (let start = 0; start < len; start = start + 2 * width) {
      const middle = start + width < len ? start + width : len;
      const end = start + 2 * width < len ? start + 2 * width : len;
      let i = start;
      let j = middle;
      let k = start;
      while (i < middle && j < end) {
        if (compare(from[j], from[i]) < 0) {
          to[k] = from[j];
          j++;
        } else {
          to[k] = from[i];
          i++;
        }
        k++;
      }
      while (i < middle) {
        to[k] = from[i];
        i++;
        k++;
      }
      while (j < end) {
        to[k] = from[j];
        j++;
        k++;
      }
    }
    const swap = from;
    from = to;
    to = swap;
  }
  for (let i = 0; i < len; i++) {
    items[i] = from[i];
  }
  return items;
}

// `array.flat(depth)` into `out`. Holes are skipped at every level.
// ArraySpeciesCreate: what a method makes from an instance of a subclass of `Array` is
// an instance of that class (its `constructor[Symbol.species]`), `out` copied in.
function species<U>(source: unknown, out: U[]): U[] {
  if (!__vela_native("customProto", source)) {
    return out;
  }
  let make: unknown = (source as { constructor?: unknown }).constructor;
  if (make !== null && (typeof make === "object" || typeof make === "function")) {
    make = (make as { [Symbol.species]?: unknown })[Symbol.species];
    if (make === null) {
      make = undefined;
    }
  }
  if (make === undefined || make === Array) {
    return out;
  }
  const made = new (make as new (length: number) => U[])(0);
  for (let i = 0; i < out.length; i++) {
    if (i in out) {
      made[i] = out[i];
    }
  }
  made.length = out.length;
  return made;
}

function flatten(items: ArrayLike<unknown>, depth: number, out: unknown[]): unknown[] {
  const holey: boolean = __vela_native("holey", items);
  for (let i = 0; i < items.length; i++) {
    if (holey && !(i in items)) {
      continue;
    }
    const item = items[i];
    if (depth > 0 && __vela_native("isArray", item)) {
      flatten(item as unknown[], depth - 1, out);
    } else {
      out.push(item);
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
      out.push(source[i]);
    }
    return;
  }
  for (let i = 0; i < source.length; i++) {
    if (i in source) {
      out.push(source[i]);
    } else {
      out.length = out.length + 1;
    }
  }
}

// `to[at] = from[index]` when `present`, else a hole at `at`. `to` defaults to `from`.
function moveElement<T>(from: T[], index: number, at: number, present: boolean, to?: T[]): void {
  const target = to === undefined ? from : to;
  if (present) {
    target[at] = from[index];
  } else {
    delete target[at];
  }
}

// A copy with holes read as `undefined`, as the `to*` methods and `with` make.
function dense<T>(items: ArrayLike<T>): T[] {
  const out: T[] = [];
  for (let i = 0; i < items.length; i++) {
    out.push(items[i]);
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
    return items;
  }
  static from<U>(source: Iterable<U> | ArrayLike<U>): U[];
  static from<U, R>(source: Iterable<U> | ArrayLike<U>, mapper: (value: U, index: number) => R, thisArg?: unknown): R[];
  static from(source: unknown, mapper?: unknown, thisArg?: unknown): unknown[] {
    if (mapper !== undefined) {
      callback(mapper);
    }
    if (source === undefined || source === null) {
      throw new TypeError("Array.from needs an array-like or iterable");
    }
    let out: unknown[] = [];
    if (__vela_native("isArray", source)) {
      out = dense(source as unknown[]);
    } else if (typeof source === "string" || typeof (source as Properties)[Symbol.iterator] === "function") {
      out = iterableOf(source);
    } else {
      const like = source as ArrayLike<unknown>;
      const len = toInteger(like.length);
      for (let i = 0; i < len; i++) {
        out.push(like[i]);
      }
    }
    if (mapper !== undefined) {
      for (let i = 0; i < out.length; i++) {
        out[i] = __vela_call(mapper, thisArg, out[i], i);
      }
    }
    return out;
  }
  values(): IterableIterator<T> {
    return new ArrayIterator(this, 0) as IterableIterator<T>;
  }
  keys(): IterableIterator<number> {
    return new ArrayIterator(this, 1) as IterableIterator<number>;
  }
  entries(): IterableIterator<[number, T]> {
    return new ArrayIterator(this, 2) as IterableIterator<[number, T]>;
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
    const native = __vela_native("isArray", this) && isConcatSpreadable(this);
    const out: T[] = native ? this.slice() : [];
    for (const part of native ? items : [this, ...items]) {
      if (!isConcatSpreadable(part)) {
        out.push(part as T);
      } else if (__vela_native("isArray", part)) {
        appendAll(out, part as T[], true);
      } else {
        // An array-like that asks to be spread: its elements, absent ones left as holes.
        const source = part as ArrayLike<T>;
        const start = out.length;
        const length = toLength(source.length);
        for (let i = 0; i < length; i++) {
          if (i in source) {
            out[start + i] = source[i];
          }
        }
        out.length = start + length;
      }
    }
    return species(this, out);
  }
  copyWithin(target: number, start: number, end?: number): this {
    const len = this.length;
    const to = relative(target, len, 0);
    const from = relative(start, len, 0);
    const last = relative(end, len, len);
    const items = this.slice(from, last);
    const holey: boolean = __vela_native("holey", items);
    for (let i = 0; i < items.length && to + i < len; i++) {
      moveElement(items, i, to + i, !holey || i in items, this as T[]);
    }
    return this;
  }
  every(predicate: ArrayCallback<T, unknown>, thisArg?: unknown): boolean {
    callback(predicate);
    const holey: boolean = __vela_native("holey", this);
    for (let i = 0; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      if (!__vela_call(predicate, thisArg, this[i], i, this)) {
        return false;
      }
    }
    return true;
  }
  fill(value: T, start?: number, end?: number): this {
    const len = this.length;
    const last = relative(end, len, len);
    for (let i = relative(start, len, 0); i < last; i++) {
      this[i] = value;
    }
    return this;
  }
  filter(predicate: ArrayCallback<T, unknown>, thisArg?: unknown): T[] {
    callback(predicate);
    const out: T[] = [];
    const holey: boolean = __vela_native("holey", this);
    for (let i = 0; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      const item = this[i];
      if (__vela_call(predicate, thisArg, item, i, this)) {
        out.push(item);
      }
    }
    return species(this, out);
  }
  find(predicate: ArrayCallback<T, unknown>, thisArg?: unknown): T | undefined {
    callback(predicate);
    for (let i = 0; i < this.length; i++) {
      if (__vela_call(predicate, thisArg, this[i], i, this)) {
        return this[i];
      }
    }
    return undefined;
  }
  findIndex(predicate: ArrayCallback<T, unknown>, thisArg?: unknown): number {
    callback(predicate);
    for (let i = 0; i < this.length; i++) {
      if (__vela_call(predicate, thisArg, this[i], i, this)) {
        return i;
      }
    }
    return -1;
  }
  findLast(predicate: ArrayCallback<T, unknown>, thisArg?: unknown): T | undefined {
    callback(predicate);
    for (let i = this.length - 1; i >= 0; i--) {
      if (__vela_call(predicate, thisArg, this[i], i, this)) {
        return this[i];
      }
    }
    return undefined;
  }
  findLastIndex(predicate: ArrayCallback<T, unknown>, thisArg?: unknown): number {
    callback(predicate);
    for (let i = this.length - 1; i >= 0; i--) {
      if (__vela_call(predicate, thisArg, this[i], i, this)) {
        return i;
      }
    }
    return -1;
  }
  flat(depth?: number): unknown[] {
    return species(this, flatten(this, depth === undefined ? 1 : toInteger(depth), []));
  }
  flatMap<U>(mapper: ArrayCallback<T, U | readonly U[]>, thisArg?: unknown): U[] {
    callback(mapper);
    const out: unknown[] = [];
    const holey: boolean = __vela_native("holey", this);
    for (let i = 0; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      const mapped = __vela_call(mapper, thisArg, this[i], i, this);
      if (__vela_native("isArray", mapped)) {
        flatten(mapped, 0, out);
      } else {
        out.push(mapped);
      }
    }
    return species(this, out as U[]);
  }
  forEach(visit: ArrayCallback<T, void>, thisArg?: unknown): void {
    callback(visit);
    const holey: boolean = __vela_native("holey", this);
    for (let i = 0; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      __vela_call(visit, thisArg, this[i], i, this);
    }
  }
  // The VM joins arrays itself; it calls this one when an element is an object.
  // The VM runs these on arrays itself; here they are values (`super.push`,
  // `Array.prototype.slice.call(arguments)`) and work on array-likes too.
  push(...items: T[]): number {
    if (__vela_native("isArray", this)) {
      return __vela_native("arrayBuiltin", this, "push", items);
    }
    const target = this as unknown as { length: number; [index: number]: unknown };
    let len = toLength(target.length);
    for (const item of items) {
      target[len] = item;
      len++;
    }
    target.length = len;
    return len;
  }
  pop(): T | undefined {
    if (__vela_native("isArray", this)) {
      return __vela_native("arrayBuiltin", this, "pop", []);
    }
    const target = this as unknown as { length: number; [index: number]: unknown };
    const len = toLength(target.length);
    if (len === 0) {
      target.length = 0;
      return undefined;
    }
    const value = target[len - 1] as T;
    delete target[len - 1];
    target.length = len - 1;
    return value;
  }
  slice(start?: number, end?: number): T[] {
    if (__vela_native("isArray", this)) {
      return species(this, __vela_native("arrayBuiltin", this, "slice", [position(start), position(end)]) as T[]);
    }
    const source = this as unknown as ArrayLike<T>;
    const len = toLength(source.length);
    const from = relative(start, len, 0);
    const to = relative(end, len, len);
    const out: T[] = [];
    for (let i = from; i < to; i++) {
      if (i in source) {
        out[i - from] = source[i];
      }
    }
    out.length = to > from ? to - from : 0;
    return out;
  }
  indexOf(needle: T, fromIndex?: number): number {
    if (__vela_native("isArray", this)) {
      return fromIndex === undefined
        ? __vela_native("arrayBuiltin", this, "indexOf", [needle])
        : __vela_native("arrayBuiltin", this, "indexOf", [needle, position(fromIndex)]);
    }
    const source = this as unknown as ArrayLike<T>;
    const len = toLength(source.length);
    for (let i = relative(fromIndex, len, 0); i < len; i++) {
      if (i in source && source[i] === needle) {
        return i;
      }
    }
    return -1;
  }
  includes(needle: T, fromIndex?: number): boolean {
    if (__vela_native("isArray", this)) {
      return fromIndex === undefined
        ? __vela_native("arrayBuiltin", this, "includes", [needle])
        : __vela_native("arrayBuiltin", this, "includes", [needle, position(fromIndex)]);
    }
    const source = this as unknown as ArrayLike<T>;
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
    const glue = separator === undefined ? "," : "" + separator;
    let out = "";
    for (let i = 0; i < this.length; i++) {
      if (i > 0) {
        out += glue;
      }
      const item = this[i];
      if (item !== undefined && item !== null) {
        out += stringOf(item);
      }
    }
    return out;
  }
  lastIndexOf(searchElement: T, fromIndex?: number): number {
    let i = fromIndex === undefined ? this.length - 1 : toInteger(fromIndex);
    if (i < 0) {
      i += this.length;
    }
    if (i >= this.length) {
      i = this.length - 1;
    }
    for (; i >= 0; i--) {
      if (this[i] === searchElement && i in this) {
        return i;
      }
    }
    return -1;
  }
  map<U>(mapper: ArrayCallback<T, U>, thisArg?: unknown): U[] {
    callback(mapper);
    const out: U[] = [];
    if (__vela_native("holey", this)) {
      // Holes stay holes in the result.
      out.length = this.length;
      for (let i = 0; i < this.length; i++) {
        if (i in this) {
          out[i] = __vela_call(mapper, thisArg, this[i], i, this) as U;
        }
      }
      return species(this, out);
    }
    for (let i = 0; i < this.length; i++) {
      out.push(__vela_call(mapper, thisArg, this[i], i, this) as U);
    }
    return species(this, out);
  }
  reduce(reducer: (previous: T, current: T, index: number, array: T[]) => T): T;
  reduce<U>(reducer: (previous: U, current: T, index: number, array: T[]) => U, initialValue: U): U;
  reduce<U>(reducer: (previous: U, current: T, index: number, array: T[]) => U, ...initial: U[]): U {
    callback(reducer);
    const holey: boolean = __vela_native("holey", this);
    let i = 0;
    let acc: U;
    if (initial.length > 0) {
      acc = initial[0];
    } else {
      while (holey && i < this.length && !(i in this)) {
        i++;
      }
      if (i >= this.length) {
        throw new TypeError("Reduce of empty array with no initial value");
      }
      acc = this[i] as unknown as U;
      i++;
    }
    for (; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      acc = reducer(acc, this[i], i, this as T[]);
    }
    return acc;
  }
  reduceRight(reducer: (previous: T, current: T, index: number, array: T[]) => T): T;
  reduceRight<U>(reducer: (previous: U, current: T, index: number, array: T[]) => U, initialValue: U): U;
  reduceRight<U>(reducer: (previous: U, current: T, index: number, array: T[]) => U, ...initial: U[]): U {
    callback(reducer);
    const holey: boolean = __vela_native("holey", this);
    let i = this.length - 1;
    let acc: U;
    if (initial.length > 0) {
      acc = initial[0];
    } else {
      while (holey && i >= 0 && !(i in this)) {
        i--;
      }
      if (i < 0) {
        throw new TypeError("Reduce of empty array with no initial value");
      }
      acc = this[i] as unknown as U;
      i--;
    }
    for (; i >= 0; i--) {
      if (holey && !(i in this)) {
        continue;
      }
      acc = reducer(acc, this[i], i, this as T[]);
    }
    return acc;
  }
  reverse(): T[] {
    const items = this as T[];
    if (__vela_native("holey", items)) {
      for (let i = 0, j = items.length - 1; i < j; i++, j--) {
        const lower = i in items;
        const upper = j in items;
        const swap = items[i];
        moveElement(items, j, i, upper);
        if (lower) {
          items[j] = swap;
        } else {
          delete items[j];
        }
      }
      return items;
    }
    for (let i = 0, j = items.length - 1; i < j; i++, j--) {
      const swap = items[i];
      items[i] = items[j];
      items[j] = swap;
    }
    return items;
  }
  shift(): T | undefined {
    const items = this as T[];
    if (items.length === 0) {
      return undefined;
    }
    const first = items[0];
    if (__vela_native("spliceElements", items, 0, 1, undefined)) {
      return first;
    }
    const holey: boolean = __vela_native("holey", items);
    for (let i = 1; i < items.length; i++) {
      moveElement(items, i, i - 1, !holey || i in items);
    }
    items.length = items.length - 1;
    return first;
  }
  some(predicate: ArrayCallback<T, unknown>, thisArg?: unknown): boolean {
    callback(predicate);
    const holey: boolean = __vela_native("holey", this);
    for (let i = 0; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      if (__vela_call(predicate, thisArg, this[i], i, this)) {
        return true;
      }
    }
    return false;
  }
  sort(compare?: Comparator<T>): this {
    if (compare !== undefined && typeof compare !== "function") {
      throw new TypeError("The comparison function must be either a function or undefined");
    }
    const order: Comparator<T> = compare === undefined ? defaultCompare : compare;
    if (!__vela_native("holey", this)) {
      mergeSort(this as T[], order);
      return this;
    }
    // Holes go last, after `undefined`s, and stay holes.
    const present: T[] = [];
    for (let i = 0; i < this.length; i++) {
      if (i in this) {
        present.push(this[i]);
      }
    }
    mergeSort(present, order);
    for (let i = 0; i < this.length; i++) {
      if (i < present.length) {
        this[i] = present[i];
      } else {
        delete this[i];
      }
    }
    return this;
  }
  splice(start: number, deleteCount?: number, ...items: T[]): T[] {
    const len = this.length;
    const from = relative(start, len, 0);
    let count = deleteCount === undefined ? len - from : toInteger(deleteCount);
    if (count < 0) {
      count = 0;
    }
    if (count > len - from) {
      count = len - from;
    }
    const removed = species(this, this.slice(from, from + count));
    if (__vela_native("spliceElements", this, from, count, items)) {
      return removed;
    }
    const tail = this.slice(from + count);
    this.length = from;
    for (const item of items) {
      this.push(item);
    }
    appendAll(this as T[], tail, true);
    return removed;
  }
  toReversed(): T[] {
    return dense(this).reverse();
  }
  toSorted(compare?: Comparator<T>): T[] {
    return dense(this).sort(compare);
  }
  toSpliced(start: number, deleteCount?: number, ...items: T[]): T[] {
    const copy = dense(this);
    copy.splice(start, deleteCount === undefined ? copy.length : deleteCount, ...items);
    return copy;
  }
  toString(): string {
    return this.join(",");
  }
  unshift(...items: T[]): number {
    if (__vela_native("spliceElements", this, 0, 0, items)) {
      return this.length;
    }
    const rest = this.slice();
    this.length = 0;
    for (const item of items) {
      this.push(item);
    }
    appendAll(this as T[], rest, true);
    return this.length;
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
__vela_native("defineProperty", Array.prototype, Symbol.iterator, Array.prototype.values, 5);

// The `arguments` object: indexed and `length` like the parameter list, not an array.
// The tag is what `Object.prototype.toString` reports (`[object Arguments]`).
const argumentsObject = (values: unknown[]): object => {
  const object: Record<string, unknown> = {};
  const length = values.length;
  for (let i = 0; i < length; i++) {
    object["" + i] = values[i];
  }
  __vela_native("defineProperty", object, "length", length, 5);
  __vela_native("defineProperty", object, Symbol.toStringTag, "Arguments", 4);
  __vela_native("defineProperty", object, Symbol.iterator, Array.prototype.values, 5);
  return object;
};

// The names `with` would not bind from an array (ES2015 on), on a null-prototype object.
const arrayUnscopables = __vela_native("createObject", null) as Properties;
for (const name of ["at", "copyWithin", "entries", "fill", "find", "findIndex", "findLast", "findLastIndex", "flat", "flatMap", "includes", "keys", "toReversed", "toSorted", "toSpliced", "values"]) {
  arrayUnscopables[name] = true;
}
__vela_native("defineProperty", Array.prototype, Symbol.unscopables, arrayUnscopables, 4);
