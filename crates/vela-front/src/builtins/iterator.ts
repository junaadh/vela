// The iterator protocol: array and string iterators, and what `for...of`, spread
// and array patterns call on a value that is not an array.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// Iterators. Their state lives under symbols the program never sees, not enumerable.
const iteratedSlot = __vela_native("newPrivateSymbol", "iterated");
const nextIndexSlot = __vela_native("newPrivateSymbol", "nextIndex");
const kindSlot = __vela_native("newPrivateSymbol", "kind");

function hide(target, key, value) {
  __vela_native("defineProperty", target, key, value, 1);
}

class IteratorBase {
  [Symbol.iterator]() {
    return this;
  }
}

// `[].values()`, `keys()`, `entries()`: kind 0, 1 and 2.
class ArrayIterator extends IteratorBase {
  constructor(items, kind) {
    super();
    hide(this, iteratedSlot, items);
    hide(this, nextIndexSlot, 0);
    hide(this, kindSlot, kind);
  }
  next() {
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
    const value = kind === 0 ? items[index] : kind === 1 ? index : [index, items[index]];
    return { value, done: false };
  }
}

// A string's code points.
class StringIterator extends IteratorBase {
  constructor(text) {
    super();
    hide(this, iteratedSlot, text);
    hide(this, nextIndexSlot, 0);
  }
  next() {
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

function describeIterable(value) {
  if (typeof value === "function") {
    return "a function";
  }
  if (typeof value === "object" && value !== null) {
    return "an object";
  }
  return String(value);
}

// GetIterator: what `for...of`, spread and array patterns call on what is not an array.
const getIterator = (value) => {
  const method = value === undefined || value === null ? undefined : value[Symbol.iterator];
  if (typeof method !== "function") {
    throw new TypeError(describeIterable(value) + " is not iterable");
  }
  const iterator = __vela_call(method, value);
  if (typeof iterator !== "function" && (typeof iterator !== "object" || iterator === null)) {
    throw new TypeError("Result of the Symbol.iterator method is not an object");
  }
  return iterator;
};

// Everything `value`'s iterator gives, in an array: spread and array patterns.
const iterableOf = (value) => {
  const iterator = getIterator(value);
  const out = [];
  for (;;) {
    const step = iterator.next();
    if (typeof step !== "function" && (typeof step !== "object" || step === null)) {
      throw new TypeError("Iterator result " + String(step) + " is not an object");
    }
    if (step.done) {
      return out;
    }
    out.push(step.value);
  }
};

__vela_native("defineProperty", ArrayIterator.prototype, Symbol.toStringTag, "Array Iterator", 4);
__vela_native("defineProperty", StringIterator.prototype, Symbol.toStringTag, "String Iterator", 4);
