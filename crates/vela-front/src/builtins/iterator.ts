// The iterator protocol: array and string iterators, and what `for...of`, spread
// and array patterns call on a value that is not an array.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// Iterators. Their state lives under symbols the program never sees, not enumerable.
const iteratedSlot: unique symbol = __vela_native("newPrivateSymbol", "iterated");
const nextIndexSlot: unique symbol = __vela_native("newPrivateSymbol", "nextIndex");
const kindSlot: unique symbol = __vela_native("newPrivateSymbol", "kind");

// What `next()` returns.
interface IteratorResult<T> {
  value: T | undefined;
  done: boolean;
}

// Anything with a `next()`, as the protocol calls it.
interface Iterator<T> {
  next(): IteratorResult<T>;
}

// What `for...of` and spread accept.
interface Iterable<T> {
  [Symbol.iterator](): Iterator<T>;
}

// An iterator that is iterable too, as the built-in ones are (they return themselves).
interface IterableIterator<T> extends Iterator<T> {
  [Symbol.iterator](): IterableIterator<T>;
}

// Defines `key` on `target`, writable but not enumerable: internal state.
function hide(target: object, key: PropertyKey, value: unknown): void {
  __vela_native("defineProperty", target, key, value, 1);
}

class IteratorBase<T> {
  [Symbol.iterator](): this {
    return this;
  }
}

// `[].values()`, `keys()`, `entries()`: kind 0, 1 and 2.
class ArrayIterator<T> extends IteratorBase<T | number | [number, T]> {
  declare [iteratedSlot]: ArrayLike<T> | undefined;
  declare [nextIndexSlot]: number;
  declare [kindSlot]: number;
  constructor(items: ArrayLike<T>, kind: number) {
    super();
    hide(this, iteratedSlot, items);
    hide(this, nextIndexSlot, 0);
    hide(this, kindSlot, kind);
  }
  next(): IteratorResult<T | number | [number, T]> {
    const items = this[iteratedSlot];
    if (items === undefined) {
      return { value: undefined, done: true };
    }
    const index = this[nextIndexSlot];
    if (index >= items.length) {
      this[iteratedSlot] = undefined;
      return { value: undefined, done: true };
    }
    this[nextIndexSlot] = index + 1;
    const kind = this[kindSlot];
    const value = kind === 0 ? items[index] : kind === 1 ? index : ([index, items[index]] as [number, T]);
    return { value, done: false };
  }
}

// A string's code points.
class StringIterator extends IteratorBase<string> {
  declare [iteratedSlot]: string | undefined;
  declare [nextIndexSlot]: number;
  constructor(text: string) {
    super();
    hide(this, iteratedSlot, text);
    hide(this, nextIndexSlot, 0);
  }
  next(): IteratorResult<string> {
    const text = this[iteratedSlot];
    if (text === undefined) {
      return { value: undefined, done: true };
    }
    const index = this[nextIndexSlot];
    if (index >= text.length) {
      this[iteratedSlot] = undefined;
      return { value: undefined, done: true };
    }
    const first = text.charCodeAt(index);
    let size = 1;
    if (first >= 0xd800 && first <= 0xdbff && index + 1 < text.length) {
      const second = text.charCodeAt(index + 1);
      if (second >= 0xdc00 && second <= 0xdfff) {
        size = 2;
      }
    }
    this[nextIndexSlot] = index + size;
    return { value: text.slice(index, index + size), done: false };
  }
}

function describeIterable(value: unknown): string {
  if (typeof value === "function") {
    return "a function";
  }
  if (typeof value === "object" && value !== null) {
    return "an object";
  }
  return stringOf(value);
}

// GetIterator: what `for...of`, spread and array patterns call on what is not an array.
const getIterator = (value: unknown): Iterator<unknown> => {
  const method = value === undefined || value === null ? undefined : (value as Properties)[Symbol.iterator];
  if (typeof method !== "function") {
    throw new TypeError(describeIterable(value) + " is not iterable");
  }
  const iterator = __vela_call(method, value);
  if (typeof iterator !== "function" && (typeof iterator !== "object" || iterator === null)) {
    throw new TypeError("Result of the Symbol.iterator method is not an object");
  }
  // An object: whether its `next` is callable shows when it is called.
  return iterator as Iterator<unknown>;
};

// IteratorClose after a normal completion: calls `return`, if there is one, which must
// give an object. `break` and `return` out of `for...of`, and array patterns, end so.
const closeIterator = (iterator: unknown): void => {
  const close = (iterator as Properties).return;
  if (close === undefined || close === null) {
    return;
  }
  const closed = __vela_call(close, iterator);
  if (closed === null || (typeof closed !== "object" && typeof closed !== "function")) {
    throw new TypeError("Iterator result " + stringOf(closed) + " is not an object");
  }
};

// What `value`'s iterator gives, in an array: everything for spread and an array pattern
// with a rest element, else the first `count` (an array pattern's length), the iterator
// then closed through its `return` if it is not done.
const iterableOf = (value: unknown, count?: number): unknown[] => {
  const iterator = getIterator(value);
  const out: unknown[] = [];
  for (;;) {
    if (count !== undefined && out.length >= count) {
      closeIterator(iterator);
      return out;
    }
    const step = iterator.next();
    if (typeof step !== "function" && (typeof step !== "object" || step === null)) {
      throw new TypeError("Iterator result " + stringOf(step) + " is not an object");
    }
    if (step.done) {
      return out;
    }
    out.push(step.value);
  }
};

__vela_native("defineProperty", ArrayIterator.prototype, Symbol.toStringTag, "Array Iterator", 4);
__vela_native("defineProperty", StringIterator.prototype, Symbol.toStringTag, "String Iterator", 4);
