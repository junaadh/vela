// `Array` and `Array.prototype`, with the sorting and hole helpers they use.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// What `sort` compares by default: strings, with `undefined` last.
function defaultCompare(a, b) {
  if (a === undefined) {
    return b === undefined ? 0 : 1;
  }
  if (b === undefined) {
    return -1;
  }
  const x = "" + a;
  const y = "" + b;
  if (x < y) {
    return -1;
  }
  return x > y ? 1 : 0;
}

// A stable merge sort of `items` by `compare`, in place.
function mergeSort(items, compare) {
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

// `array.flat(depth)` into `out`.
// `flat`: holes are skipped at every level.
function flatten(items, depth, out) {
  const holey = __vela_native("holey", items);
  for (let i = 0; i < items.length; i++) {
    if (holey && !(i in items)) {
      continue;
    }
    const item = items[i];
    if (depth > 0 && __vela_native("isArray", item)) {
      flatten(item, depth - 1, out);
    } else {
      out.push(item);
    }
  }
  return out;
}

// Appends `source`'s elements to `out`; with `keepHoles`, a hole stays a hole.
function appendAll(out, source, keepHoles) {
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
function moveElement(from, index, at, present, to) {
  const target = to === undefined ? from : to;
  if (present) {
    target[at] = from[index];
  } else {
    delete target[at];
  }
}

// A copy with holes read as `undefined`, as the `to*` methods and `with` make.
function dense(items) {
  const out = [];
  for (let i = 0; i < items.length; i++) {
    out.push(items[i]);
  }
  return out;
}

class Array {
  constructor(...items) {
    if (items.length === 1 && typeof items[0] === "number") {
      const out = [];
      out.length = items[0];
      return out;
    }
    return items;
  }
  static isArray(value) {
    return __vela_native("isArray", value);
  }
  static of(...items) {
    return items;
  }
  static from(source, mapper, thisArg) {
    if (mapper !== undefined) {
      callback(mapper);
    }
    const out = [];
    if (source === undefined || source === null) {
      throw new TypeError("Array.from needs an array-like or iterable");
    }
    if (__vela_native("isArray", source)) {
      for (const item of source) {
        out.push(item);
      }
    } else if (typeof source === "string" || typeof source[Symbol.iterator] === "function") {
      for (const item of iterableOf(source)) {
        out.push(item);
      }
    } else {
      const len = toInteger(source.length);
      for (let i = 0; i < len; i++) {
        out.push(source[i]);
      }
    }
    if (mapper !== undefined) {
      for (let i = 0; i < out.length; i++) {
        out[i] = __vela_call(mapper, thisArg, out[i], i);
      }
    }
    return out;
  }
  values() {
    return new ArrayIterator(this, 0);
  }
  keys() {
    return new ArrayIterator(this, 1);
  }
  entries() {
    return new ArrayIterator(this, 2);
  }
  at(index) {
    const len = this.length;
    let i = toInteger(index);
    if (i < 0) {
      i += len;
    }
    return i < 0 || i >= len ? undefined : this[i];
  }
  concat(...parts) {
    const out = this.slice();
    for (const part of parts) {
      if (__vela_native("isArray", part)) {
        appendAll(out, part, true);
      } else {
        out.push(part);
      }
    }
    return out;
  }
  copyWithin(target, start, end) {
    const len = this.length;
    const to = relative(target, len, 0);
    const from = relative(start, len, 0);
    const last = relative(end, len, len);
    const items = this.slice(from, last);
    const holey = __vela_native("holey", items);
    for (let i = 0; i < items.length && to + i < len; i++) {
      moveElement(items, i, to + i, !holey || i in items, this);
    }
    return this;
  }
  every(test, thisArg) {
    callback(test);
    const holey = __vela_native("holey", this);
    for (let i = 0; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      if (!__vela_call(test, thisArg, this[i], i, this)) {
        return false;
      }
    }
    return true;
  }
  fill(value, start, end) {
    const len = this.length;
    const last = relative(end, len, len);
    for (let i = relative(start, len, 0); i < last; i++) {
      this[i] = value;
    }
    return this;
  }
  filter(test, thisArg) {
    callback(test);
    const out = [];
    const holey = __vela_native("holey", this);
    for (let i = 0; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      const item = this[i];
      if (__vela_call(test, thisArg, item, i, this)) {
        out.push(item);
      }
    }
    return out;
  }
  find(test, thisArg) {
    callback(test);
    for (let i = 0; i < this.length; i++) {
      if (__vela_call(test, thisArg, this[i], i, this)) {
        return this[i];
      }
    }
    return undefined;
  }
  findIndex(test, thisArg) {
    callback(test);
    for (let i = 0; i < this.length; i++) {
      if (__vela_call(test, thisArg, this[i], i, this)) {
        return i;
      }
    }
    return -1;
  }
  findLast(test, thisArg) {
    callback(test);
    for (let i = this.length - 1; i >= 0; i--) {
      if (__vela_call(test, thisArg, this[i], i, this)) {
        return this[i];
      }
    }
    return undefined;
  }
  findLastIndex(test, thisArg) {
    callback(test);
    for (let i = this.length - 1; i >= 0; i--) {
      if (__vela_call(test, thisArg, this[i], i, this)) {
        return i;
      }
    }
    return -1;
  }
  flat(depth) {
    return flatten(this, depth === undefined ? 1 : toInteger(depth), []);
  }
  flatMap(mapper, thisArg) {
    callback(mapper);
    const out = [];
    const holey = __vela_native("holey", this);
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
    return out;
  }
  forEach(visit, thisArg) {
    callback(visit);
    const holey = __vela_native("holey", this);
    for (let i = 0; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      __vela_call(visit, thisArg, this[i], i, this);
    }
  }
  // The VM joins arrays itself; it calls this one when an element is an object.
  join(separator) {
    const glue = separator === undefined ? "," : "" + separator;
    let out = "";
    for (let i = 0; i < this.length; i++) {
      if (i > 0) {
        out += glue;
      }
      const item = this[i];
      if (item !== undefined && item !== null) {
        out += String(item);
      }
    }
    return out;
  }
  lastIndexOf(search, position) {
    let i = position === undefined ? this.length - 1 : toInteger(position);
    if (i < 0) {
      i += this.length;
    }
    if (i >= this.length) {
      i = this.length - 1;
    }
    for (; i >= 0; i--) {
      if (this[i] === search && i in this) {
        return i;
      }
    }
    return -1;
  }
  map(mapper, thisArg) {
    callback(mapper);
    const out = [];
    if (__vela_native("holey", this)) {
      // Holes stay holes in the result.
      out.length = this.length;
      for (let i = 0; i < this.length; i++) {
        if (i in this) {
          out[i] = __vela_call(mapper, thisArg, this[i], i, this);
        }
      }
      return out;
    }
    for (let i = 0; i < this.length; i++) {
      out.push(__vela_call(mapper, thisArg, this[i], i, this));
    }
    return out;
  }
  reduce(reducer, ...initial) {
    callback(reducer);
    const holey = __vela_native("holey", this);
    let i = 0;
    let acc;
    if (initial.length > 0) {
      acc = initial[0];
    } else {
      while (holey && i < this.length && !(i in this)) {
        i++;
      }
      if (i >= this.length) {
        throw new TypeError("Reduce of empty array with no initial value");
      }
      acc = this[i];
      i++;
    }
    for (; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      acc = reducer(acc, this[i], i, this);
    }
    return acc;
  }
  reduceRight(reducer, ...initial) {
    callback(reducer);
    const holey = __vela_native("holey", this);
    let i = this.length - 1;
    let acc;
    if (initial.length > 0) {
      acc = initial[0];
    } else {
      while (holey && i >= 0 && !(i in this)) {
        i--;
      }
      if (i < 0) {
        throw new TypeError("Reduce of empty array with no initial value");
      }
      acc = this[i];
      i--;
    }
    for (; i >= 0; i--) {
      if (holey && !(i in this)) {
        continue;
      }
      acc = reducer(acc, this[i], i, this);
    }
    return acc;
  }
  reverse() {
    if (__vela_native("holey", this)) {
      for (let i = 0, j = this.length - 1; i < j; i++, j--) {
        const lower = i in this;
        const upper = j in this;
        const swap = this[i];
        moveElement(this, j, i, upper);
        if (lower) {
          this[j] = swap;
        } else {
          delete this[j];
        }
      }
      return this;
    }
    for (let i = 0, j = this.length - 1; i < j; i++, j--) {
      const swap = this[i];
      this[i] = this[j];
      this[j] = swap;
    }
    return this;
  }
  shift() {
    if (this.length === 0) {
      return undefined;
    }
    const first = this[0];
    const holey = __vela_native("holey", this);
    for (let i = 1; i < this.length; i++) {
      moveElement(this, i, i - 1, !holey || i in this);
    }
    this.length = this.length - 1;
    return first;
  }
  some(test, thisArg) {
    callback(test);
    const holey = __vela_native("holey", this);
    for (let i = 0; i < this.length; i++) {
      if (holey && !(i in this)) {
        continue;
      }
      if (__vela_call(test, thisArg, this[i], i, this)) {
        return true;
      }
    }
    return false;
  }
  sort(compare) {
    if (compare !== undefined && typeof compare !== "function") {
      throw new TypeError("The comparison function must be either a function or undefined");
    }
    const order = compare === undefined ? defaultCompare : compare;
    if (!__vela_native("holey", this)) {
      return mergeSort(this, order);
    }
    // Holes go last, after `undefined`s, and stay holes.
    const present = [];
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
  splice(start, deleteCount, ...items) {
    const len = this.length;
    const from = relative(start, len, 0);
    let count = deleteCount === undefined ? len - from : toInteger(deleteCount);
    if (count < 0) {
      count = 0;
    }
    if (count > len - from) {
      count = len - from;
    }
    const removed = this.slice(from, from + count);
    const tail = this.slice(from + count);
    this.length = from;
    for (const item of items) {
      this.push(item);
    }
    appendAll(this, tail, true);
    return removed;
  }
  toReversed() {
    return dense(this).reverse();
  }
  toSorted(compare) {
    return dense(this).sort(compare);
  }
  toSpliced(start, deleteCount, ...items) {
    const copy = dense(this);
    copy.splice(start, deleteCount === undefined ? copy.length : deleteCount, ...items);
    return copy;
  }
  toString() {
    return this.join(",");
  }
  unshift(...items) {
    const rest = this.slice();
    this.length = 0;
    for (const item of items) {
      this.push(item);
    }
    appendAll(this, rest, true);
    return this.length;
  }
  with(index, value) {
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
