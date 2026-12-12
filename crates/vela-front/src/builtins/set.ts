// `Set` and `WeakSet`, on the same stores as `Map` (see map.ts), one element per entry.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

const setStore = __vela_native("newPrivateSymbol", "Set");

// What the set methods (`union`, ...) read from their argument: GetSetRecord.
function setRecord(other) {
  if (other === null || (typeof other !== "object" && typeof other !== "function")) {
    throw new TypeError("The other argument must be an object");
  }
  const size = toNumber(other.size);
  if (size !== size) {
    throw new TypeError("The 'size' property must be a number");
  }
  const has = other.has;
  if (typeof has !== "function") {
    throw new TypeError("The 'has' property must be a function");
  }
  const keys = other.keys;
  if (typeof keys !== "function") {
    throw new TypeError("The 'keys' property must be a function");
  }
  return { other, size, has, keys };
}

// Calls `visit(key)` for each key `record.keys()` gives, until `visit` returns `false`
// (then the iterator is closed, through its `return`).
function eachOtherKey(record, visit) {
  const iterator = __vela_call(record.keys, record.other);
  if (iterator === null || (typeof iterator !== "object" && typeof iterator !== "function")) {
    throw new TypeError("The 'keys' method must return an object");
  }
  const next = iterator.next;
  for (;;) {
    const step = __vela_call(next, iterator);
    if (step === null || (typeof step !== "object" && typeof step !== "function")) {
      throw new TypeError("Iterator result " + String(step) + " is not an object");
    }
    if (step.done) {
      return;
    }
    if (visit(step.value) === false) {
      const close = iterator.return;
      if (typeof close === "function") {
        __vela_call(close, iterator);
      }
      return;
    }
  }
}

class Set {
  constructor(values) {
    hide(this, setStore, __vela_native("collectionNew", 1));
    addEntries(this, values, "add", false);
  }
  add(value) {
    __vela_native("collectionSet", storeOf(this, setStore, "Set", "add"), value, value);
    return this;
  }
  has(value) {
    return __vela_native("collectionHas", storeOf(this, setStore, "Set", "has"), value);
  }
  delete(value) {
    return __vela_native("collectionDelete", storeOf(this, setStore, "Set", "delete"), value);
  }
  clear() {
    __vela_native("collectionClear", storeOf(this, setStore, "Set", "clear"));
  }
  get size() {
    return __vela_native("collectionSize", storeOf(this, setStore, "Set", "size"));
  }
  forEach(visit, thisArg) {
    const store = storeOf(this, setStore, "Set", "forEach");
    callback(visit);
    eachEntry(store, (at) => __vela_call(visit, thisArg, store[at], store[at], this));
  }
  values() {
    return new SetIterator(storeOf(this, setStore, "Set", "values"), 1);
  }
  entries() {
    return new SetIterator(storeOf(this, setStore, "Set", "entries"), 2);
  }
  union(other) {
    const store = storeOf(this, setStore, "Set", "union");
    const record = setRecord(other);
    const out = copySet(store);
    eachOtherKey(record, (key) => {
      out.add(key);
    });
    return out;
  }
  intersection(other) {
    const store = storeOf(this, setStore, "Set", "intersection");
    const record = setRecord(other);
    const out = new Set();
    if (__vela_native("collectionSize", store) <= record.size) {
      eachEntry(store, (at) => {
        const value = store[at];
        if (__vela_call(record.has, record.other, value)) {
          out.add(value);
        }
      });
    } else {
      eachOtherKey(record, (key) => {
        if (__vela_native("collectionHas", store, key)) {
          out.add(key);
        }
      });
    }
    return out;
  }
  difference(other) {
    const store = storeOf(this, setStore, "Set", "difference");
    const record = setRecord(other);
    const out = copySet(store);
    if (__vela_native("collectionSize", store) <= record.size) {
      eachEntry(store, (at) => {
        const value = store[at];
        if (__vela_call(record.has, record.other, value)) {
          out.delete(value);
        }
      });
    } else {
      eachOtherKey(record, (key) => {
        out.delete(key);
      });
    }
    return out;
  }
  symmetricDifference(other) {
    const store = storeOf(this, setStore, "Set", "symmetricDifference");
    const record = setRecord(other);
    const out = copySet(store);
    eachOtherKey(record, (key) => {
      if (__vela_native("collectionHas", store, key)) {
        out.delete(key);
      } else {
        out.add(key);
      }
    });
    return out;
  }
  isSubsetOf(other) {
    const store = storeOf(this, setStore, "Set", "isSubsetOf");
    const record = setRecord(other);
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
  isSupersetOf(other) {
    const store = storeOf(this, setStore, "Set", "isSupersetOf");
    const record = setRecord(other);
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
  isDisjointFrom(other) {
    const store = storeOf(this, setStore, "Set", "isDisjointFrom");
    const record = setRecord(other);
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
function copySet(store) {
  const out = new Set();
  eachEntry(store, (at) => {
    out.add(store[at]);
  });
  return out;
}

class SetIterator extends CollectionIterator {
  constructor(store, kind) {
    super(store, kind, 1);
  }
}
__vela_native("defineProperty", SetIterator.prototype, Symbol.toStringTag, "Set Iterator", 4);

const weakSetStore = __vela_native("newPrivateSymbol", "WeakSet");

// `WeakSet`: held strongly, as `WeakMap` is.
class WeakSet {
  constructor(values) {
    hide(this, weakSetStore, __vela_native("collectionNew", 1));
    addEntries(this, values, "add", false);
  }
  add(value) {
    const store = storeOf(this, weakSetStore, "WeakSet", "add");
    if (!canBeHeldWeakly(value)) {
      throw new TypeError("Invalid value used in weak set");
    }
    __vela_native("collectionSet", store, value, value);
    return this;
  }
  has(value) {
    return __vela_native("collectionHas", storeOf(this, weakSetStore, "WeakSet", "has"), value);
  }
  delete(value) {
    return __vela_native("collectionDelete", storeOf(this, weakSetStore, "WeakSet", "delete"), value);
  }
}
__vela_native("defineProperty", WeakSet.prototype, Symbol.toStringTag, "WeakSet", 4);
