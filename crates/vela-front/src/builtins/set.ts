// `Set` and `WeakSet`, on the same stores as `Map` (see map.ts), one element per entry.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

const setStore: unique symbol = __vela_native("newPrivateSymbol", "Set");

// What the set methods accept as `other`: anything with `size`, `has` and `keys`.
interface SetLike<T> {
  readonly size: number;
  has(value: T): boolean;
  keys(): Iterator<T>;
}

// GetSetRecord's result.
interface SetRecord<T> {
  other: SetLike<T>;
  size: number;
  has: (value: T) => boolean;
  keys: () => Iterator<T>;
}

// What the set methods (`union`, ...) read from their argument: GetSetRecord.
function setRecord<T>(other: SetLike<T>, method: string): SetRecord<T> {
  if (other === null || (typeof other !== "object" && typeof other !== "function")) {
    throw new TypeError("Set.prototype." + method + " argument must be an object");
  }
  const size = toNumber(other.size);
  if (size !== size) {
    throw new TypeError("The .size property is NaN");
  }
  if (integerPart(size) < 0) {
    throw new RangeError("'" + integerPart(size) + "' is an invalid size");
  }
  const has = other.has;
  if (typeof has !== "function") {
    throw new TypeError('string "has" is not a function');
  }
  const keys = other.keys;
  if (typeof keys !== "function") {
    throw new TypeError('string "keys" is not a function');
  }
  return { other, size, has, keys };
}

// Calls `visit(key)` for each key `record.keys()` gives, until `visit` returns `false`
// (then the iterator is closed, through its `return`).
function eachOtherKey<T>(record: SetRecord<T>, visit: (key: T) => boolean | void): void {
  const made = __vela_call(record.keys, record.other);
  if (made === null || (typeof made !== "object" && typeof made !== "function")) {
    throw new TypeError("Result of the keys method is not an object");
  }
  const iterator = made as Iterator<T> & { return?: unknown };
  const next = iterator.next as unknown;
  if (typeof next !== "function") {
    throw new TypeError('string "next" is not a function');
  }
  for (;;) {
    const result = __vela_call(next, iterator);
    if (result === null || (typeof result !== "object" && typeof result !== "function")) {
      throw new TypeError("Iterator result " + shownText(result) + " is not an object");
    }
    const step = result as IteratorResult<T>;
    if (step.done) {
      return;
    }
    if (visit(step.value as T) === false) {
      const close = iterator.return;
      if (typeof close === "function") {
        __vela_call(close, iterator);
      }
      return;
    }
  }
}

class Set<T> {
  declare [setStore]: Store;
  constructor(values: Iterable<T> | null | undefined = undefined) {
    hide(this, setStore, __vela_native("collectionNew", 1));
    addEntries(this, values, "add", false);
  }
  static get [Symbol.species](): unknown {
    return this;
  }
  add(value: T): this {
    __vela_native("collectionSet", storeOf(this, setStore, "Set", "add"), value, value);
    return this;
  }
  has(value: T): boolean {
    return __vela_native("collectionHas", storeOf(this, setStore, "Set", "has"), value);
  }
  delete(value: T): boolean {
    return __vela_native("collectionDelete", storeOf(this, setStore, "Set", "delete"), value);
  }
  clear(): void {
    __vela_native("collectionClear", storeOf(this, setStore, "Set", "clear"));
  }
  get size(): number {
    return __vela_native("collectionSize", storeOf(this, setStore, "Set", "size"));
  }
  forEach(visit: (value: T, key: T, set: Set<T>) => void, thisArg: unknown = undefined): void {
    const store = storeOf(this, setStore, "Set", "forEach");
    callback(visit);
    eachEntry(store, (at) => __vela_call(visit, thisArg, store[at], store[at], this));
  }
  // `keys` is this same function (below).
  declare keys: () => IterableIterator<T>;
  values(): IterableIterator<T> {
    return new SetIterator<T>(storeOf(this, setStore, "Set", "values"), 1);
  }
  entries(): IterableIterator<[T, T]> {
    return new SetIterator<[T, T]>(storeOf(this, setStore, "Set", "entries"), 2);
  }
  union<U>(other: SetLike<U>): Set<T | U> {
    const store = storeOf(this, setStore, "Set", "union");
    const record = setRecord(other, "union");
    const out = copySet<T | U>(store);
    eachOtherKey(record, (key) => {
      __vela_call(setAdd, out, key);
    });
    return out;
  }
  intersection<U>(other: SetLike<U>): Set<T & U> {
    const store = storeOf(this, setStore, "Set", "intersection");
    const record = setRecord(other, "intersection");
    const out = new Set<T & U>();
    if (__vela_native("collectionSize", store) <= record.size) {
      eachEntry(store, (at) => {
        const value = store[at] as T & U;
        if (__vela_call(record.has, record.other, value)) {
          __vela_call(setAdd, out, value);
        }
      });
    } else {
      eachOtherKey(record, (key) => {
        if (__vela_native("collectionHas", store, key)) {
          __vela_call(setAdd, out, key as T & U);
        }
      });
    }
    return out;
  }
  difference<U>(other: SetLike<U>): Set<T> {
    const store = storeOf(this, setStore, "Set", "difference");
    const record = setRecord(other, "difference");
    const out = copySet<T>(store);
    if (__vela_native("collectionSize", store) <= record.size) {
      eachEntry(store, (at) => {
        const value = store[at] as T;
        if (__vela_call(record.has, record.other, value)) {
          __vela_call(setDelete, out, value);
        }
      });
    } else {
      eachOtherKey(record, (key) => {
        __vela_call(setDelete, out, key as unknown as T);
      });
    }
    return out;
  }
  symmetricDifference<U>(other: SetLike<U>): Set<T | U> {
    const store = storeOf(this, setStore, "Set", "symmetricDifference");
    const record = setRecord(other, "symmetricDifference");
    const out = copySet<T | U>(store);
    eachOtherKey(record, (key) => {
      if (__vela_native("collectionHas", store, key)) {
        __vela_call(setDelete, out, key);
      } else {
        __vela_call(setAdd, out, key);
      }
    });
    return out;
  }
  isSubsetOf(other: SetLike<unknown>): boolean {
    const store = storeOf(this, setStore, "Set", "isSubsetOf");
    const record = setRecord(other, "isSubsetOf");
    if (__vela_native("collectionSize", store) > record.size) {
      return false;
    }
    let result = true;
    eachEntry(store, (at) => {
      if (result && !__vela_call(record.has, record.other, store[at])) {
        result = false;
      }
    });
    return result;
  }
  isSupersetOf(other: SetLike<unknown>): boolean {
    const store = storeOf(this, setStore, "Set", "isSupersetOf");
    const record = setRecord(other, "isSupersetOf");
    if (__vela_native("collectionSize", store) < record.size) {
      return false;
    }
    let result = true;
    eachOtherKey(record, (key) => {
      if (!__vela_native("collectionHas", store, key)) {
        result = false;
        return false;
      }
      return true;
    });
    return result;
  }
  isDisjointFrom(other: SetLike<unknown>): boolean {
    const store = storeOf(this, setStore, "Set", "isDisjointFrom");
    const record = setRecord(other, "isDisjointFrom");
    let result = true;
    if (__vela_native("collectionSize", store) <= record.size) {
      eachEntry(store, (at) => {
        if (result && __vela_call(record.has, record.other, store[at])) {
          result = false;
        }
      });
    } else {
      eachOtherKey(record, (key) => {
        if (__vela_native("collectionHas", store, key)) {
          result = false;
          return false;
        }
        return true;
      });
    }
    return result;
  }
}
// `keys` and `[Symbol.iterator]` are the same function as `values`.
__vela_native("defineProperty", Set.prototype, "keys", Set.prototype.values, 5);
__vela_native("defineProperty", Set.prototype, Symbol.iterator, Set.prototype.values, 5);
__vela_native("defineProperty", Set.prototype, Symbol.toStringTag, "Set", 4);

// A new `Set` with the values of `store`, in order.
function copySet<T>(store: Store): Set<T> {
  const out = new Set<T>();
  eachEntry(store, (at) => {
    __vela_call(setAdd, out, store[at] as T);
  });
  return out;
}

const { add: setAdd, has: setHas, delete: setDelete } = Set.prototype;

class SetIterator<T> extends CollectionIterator<T> {
  constructor(store: Store, kind: number) {
    super(store, kind, 1);
  }
  next(): IteratorResult<T> {
    return stepCollection(this, 1, "Set Iterator");
  }
}
installCollectionIterator(SetIterator.prototype, "Set Iterator");

// A `for...of` over a plain `Set` or `Map` that leaves early. If the iterator chain is unchanged, no
// `return` was added: unpin and stop. Otherwise a real iterator, positioned after the
// element the loop last gave, is closed; it keeps its own pin, as the iterator path's
// iterator does, so a `return` that saved `this` can still call `next()`.
const closeWalked = (store: Store, at: number, throwing: boolean): void => {
  const changed = __vela_native("changedIteration", store);
  if (changed === 0) {
    __vela_native("collectionPin", store, -1);
    return;
  }
  const iterator = changed === 1 ? new SetIterator<unknown>(store, 1) : new MapIterator<unknown>(store, 2);
  __vela_native("collectionPin", store, -1);
  iterator[nextIndexSlot] = at;
  if (throwing) {
    closeIteratorThrowing(iterator);
  } else {
    closeIterator(iterator);
  }
};

const weakSetStore: unique symbol = __vela_native("newPrivateSymbol", "WeakSet");

// `WeakSet`: a value lives in it as long as elsewhere.
class WeakSet<T extends WeakKey> {
  declare [weakSetStore]: Store;
  constructor(values: Iterable<T> | null | undefined = undefined) {
    hide(this, weakSetStore, __vela_native("collectionNew", 1, true));
    addEntries(this, values, "add", false);
  }
  add(value: T): this {
    const store = storeOf(this, weakSetStore, "WeakSet", "add");
    if (!canBeHeldWeakly(value)) {
      throw new TypeError("Invalid value used in weak set");
    }
    __vela_native("collectionSet", store, value, value);
    return this;
  }
  has(value: T): boolean {
    return __vela_native("collectionHas", storeOf(this, weakSetStore, "WeakSet", "has"), value);
  }
  delete(value: T): boolean {
    return __vela_native("collectionDelete", storeOf(this, weakSetStore, "WeakSet", "delete"), value);
  }
}
const { add: weakSetAdd, has: weakSetHas } = WeakSet.prototype;
__vela_native("defineProperty", WeakSet.prototype, Symbol.toStringTag, "WeakSet", 4);
