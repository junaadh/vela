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

// Sentinel returned by direct advance/pull helpers when an iterator is done.
const ITERATION_END = {};

// Whether `value` is an `ArrayIterator` itself: a string's has no kind.
function isArrayIterator(value: unknown): value is object {
  return hasSlot(value, iteratedSlot) && hasSlot(value, kindSlot);
}

// Advances an `ArrayIterator` without allocating a result object.
function arrayAdvance(iterator: unknown): unknown {
  const items = (iterator as Properties)[iteratedSlot] as ArrayLike<unknown> | undefined;
  if (items === undefined) {
    return ITERATION_END;
  }
  const index = (iterator as Properties)[nextIndexSlot] as number;
  if (index >= items.length) {
    (iterator as Properties)[iteratedSlot] = undefined;
    return ITERATION_END;
  }
  (iterator as Properties)[nextIndexSlot] = index + 1;
  const kind = (iterator as Properties)[kindSlot] as number;
  return kind === 0 ? items[index] : kind === 1 ? index : [index, items[index]];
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
    if (!isArrayIterator(this)) {
      throw new TypeError("Method Array Iterator.prototype.next called on incompatible receiver " + describeReceiver(this));
    }
    const value = arrayAdvance(this);
    if (value === ITERATION_END) {
      return { value: undefined, done: true };
    }
    return { value: value as T | number | [number, T], done: false };
  }
}

const arrayIteratorNext: unknown = ArrayIterator.prototype.next;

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
    if (!hasSlot(this, iteratedSlot) || hasSlot(this as unknown, kindSlot)) {
      throw new TypeError("Method String Iterator.prototype.next called on incompatible receiver " + describeReceiver(this));
    }
    const text = this[iteratedSlot];
    if (text === undefined) {
      return { value: undefined, done: true };
    }
    const index = this[nextIndexSlot];
    if (index >= text.length) {
      this[iteratedSlot] = undefined;
      return { value: undefined, done: true };
    }
    const first = __vela_native("charCodeAt", text, index);
    let size = 1;
    if (first >= 0xd800 && first <= 0xdbff && index + 1 < text.length) {
      const second = __vela_native("charCodeAt", text, index + 1);
      if (second >= 0xdc00 && second <= 0xdfff) {
        size = 2;
      }
    }
    this[nextIndexSlot] = index + size;
    return { value: text.slice(index, index + size), done: false };
  }
}

// What a `Symbol.iterator` method gave must be an object. Whether its `next` is callable shows
// when it is called.
const iteratorMade: (iterator: unknown) => asserts iterator is Iterator<unknown> = (iterator) => {
  if (__vela_native("isPrimitive", iterator)) {
    throw new TypeError("Result of the Symbol.iterator method is not an object");
  }
};

// GetIterator: what `for...of`, spread and array patterns call on what is not an array.
// `known` is the method, for a caller that has read it.
const getIterator = (value: unknown, lastSpread?: boolean, known?: unknown): Iterator<unknown> => {
  const method = known !== undefined ? known : value === undefined || value === null ? undefined : (value as Properties)[Symbol.iterator];
  if (typeof method !== "function") {
    if (lastSpread) {
      if (value === undefined || value === null) {
        const kind = value === null ? "null" : "undefined";
        const written = __vela_native("iterated", value);
        throw new TypeError((written !== undefined ? written : kind) + " is not iterable (cannot read property " + kind + ")");
      }
      throw new TypeError("Spread syntax requires ...iterable[Symbol.iterator] to be a function");
    }
    const written = __vela_native("iterated", value);
    if (written !== undefined) throw new TypeError(written + " is not iterable");
    const shown = value === null ? "object null" : typeof value === "undefined" ? "undefined" : typeof value === "object" || typeof value === "function" || typeof value === "symbol" ? typeof value : typeof value + " " + shownText(value);
    throw new TypeError(shown + " is not iterable (cannot read property Symbol(Symbol.iterator))");
  }
  const iterator: unknown = __vela_call(method, value);
  iteratorMade(iterator);
  return iterator;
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
    throw new TypeError("Iterator result " + shownText(closed) + " is not an object");
  }
};

// An array pattern with defaults over an iterator (see `expand_stepwise` in
// vela-front/src/desugar.rs): the iterator and whether it is done, stepped once per
// element as the element binds.
interface PatternRecord {
  iterator: Properties;
  next: unknown;
  done: boolean;
}

const patternIterator = (value: unknown): PatternRecord => {
  const iterator = getIterator(value) as unknown as Properties;
  return { iterator, next: iterator.next, done: false };
};

// The next value, or undefined once the iterator is done.
const patternStep = (record: PatternRecord): unknown => {
  if (record.done) {
    return undefined;
  }
  // An iterator that fails is done: nothing closes it.
  record.done = true;
  const result = __vela_call(record.next, record.iterator) as Properties;
  if (result === null || (typeof result !== "object" && typeof result !== "function")) {
    throw new TypeError("Iterator result " + shownText(result) + " is not an object");
  }
  if (result.done) {
    return undefined;
  }
  const value = result.value;
  record.done = false;
  return value;
};

// A rest element: everything left.
const patternRest = (record: PatternRecord): unknown[] => {
  const out: unknown[] = [];
  while (!record.done) {
    const value = patternStep(record);
    if (!record.done) {
      out.push(value);
    }
  }
  return out;
};

// After the last element, or a `return` out of the pattern: the iterator closes unless it is
// done. An array has no record.
const patternClose = (record: PatternRecord | null): void => {
  if (record !== null && !record.done) {
    record.done = true;
    closeIterator(record.iterator);
  }
};

// IteratorClose after a throw: `return()` if there is one, and whatever it does (throws,
// returns a non-object) ignored, so the first throw is the one that goes on.
const closeIteratorThrowing = (iterator: unknown): void => {
  try {
    const close = (iterator as Properties).return;
    if (close !== undefined && close !== null) {
      __vela_call(close, iterator);
    }
  } catch (ignored) {
    // The loop's own throw wins.
  }
};

// After a throw in the pattern.
const patternFail = (record: PatternRecord | null): void => {
  if (record !== null && !record.done) {
    record.done = true;
    closeIteratorThrowing(record.iterator);
  }
};

// `visit(item, index)` for each item of `iterable` as it is read. What `visit` throws closes
// the iterator. A `for...of` in the prelude itself reads arrays only.
function eachOf(iterable: unknown, visit: (item: unknown, index: number) => void): void {
  if (__vela_native("arrayIterates", iterable)) {
    for (let i = 0; i < iterable.length; i++) visit(iterable[i], i);
    return;
  }
  const iterator = getIterator(iterable);
  const next: unknown = iterator.next;
  for (let i = 0; ; i++) {
    const step = __vela_call(next, iterator) as IteratorResult<unknown>;
    if (__vela_native("isPrimitive", step)) {
      throw new TypeError("Iterator result " + shownText(step) + " is not an object");
    }
    if (step.done) return;
    const item = step.value;
    try {
      visit(item, i);
    } catch (error) {
      closeIteratorThrowing(iterator);
      throw error;
    }
  }
}

// What `value`'s iterator gives, in an array: everything for spread and an array pattern
// with a rest element, else the first `count` (an array pattern's length), the iterator
// then closed through its `return` if it is not done.
const iterableOf = (value: unknown, count?: number, lastSpread?: boolean, known?: unknown): unknown[] => {
  const plain = __vela_native("plainIterable", value, count);
  if (plain !== undefined) {
    return plain as unknown[];
  }
  // An ordinary object's own function is called from here; `getIterator` does the rest.
  const method = known === undefined ? __vela_native("iteratorMethod", value) : undefined;
  const out: unknown[] = [];
  // A generator nothing about which was changed is its own iterator. What it yields goes
  // to `out` without a stop, but for `yield*`, whose results it hands on.
  if (count === undefined && method === undefined && __vela_native("drainInto", value, out)) {
    for (;;) {
      const step = __vela_resume(value, undefined, 0) as IteratorResult<unknown>;
      if (step.done) return out;
      __vela_native("appendElement", out, step.value);
      __vela_native("drainInto", value, out);
    }
  }
  const iterator: unknown = method !== undefined ? __vela_call(method, value) : getIterator(value, lastSpread, known);
  if (method !== undefined) iteratorMade(iterator);
  const next: unknown = (iterator as Iterator<unknown>).next;
  if (typeof next !== "function" && count !== 0) throw new TypeError(shownText(next) + " is not a function");
  if (count === undefined && drainHelper(iterator, next, out)) {
    return out;
  }
  for (;;) {
    if (count !== undefined && out.length >= count) {
      closeIterator(iterator);
      return out;
    }
    const step = __vela_call(next, iterator) as IteratorResult<unknown>;
    if (__vela_native("isPrimitive", step)) {
      throw new TypeError("Iterator result " + shownText(step) + " is not an object");
    }
    if (step.done) {
      // A pattern reads `count` elements: past the end it finds `undefined`, not what a program
      // gave `Array.prototype` there.
      while (count !== undefined && out.length < count) __vela_native("appendElement", out, undefined);
      return out;
    }
    __vela_native("appendElement", out, step.value);
  }
};

__vela_native("defineProperty", ArrayIterator.prototype, Symbol.toStringTag, "Array Iterator", 4);
__vela_native("defineProperty", StringIterator.prototype, Symbol.toStringTag, "String Iterator", 4);
