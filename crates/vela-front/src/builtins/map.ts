// `Map` and `WeakMap`: entries in a store the VM indexes (vela-vm src/heap/collections.rs).
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// Where a `Map` keeps its store: a slot no program can see or reach.
const mapStore = __vela_native("newPrivateSymbol", "Map");

// How a receiver reads in an "incompatible receiver" message: `#<Object>`, `5`.
function describeReceiver(value) {
  if (value === null || (typeof value !== "object" && typeof value !== "function")) {
    return typeof value === "string" ? value : String(value);
  }
  const ctor = value.constructor;
  const name = typeof ctor === "function" && typeof ctor.name === "string" && ctor.name !== "" ? ctor.name : "Object";
  return "#<" + name + ">";
}

// The store behind `receiver`, which must be a collection of `kind`.
function storeOf(receiver, slot, kind, method) {
  const store =
    receiver !== null && (typeof receiver === "object" || typeof receiver === "function")
      ? receiver[slot]
      : undefined;
  if (store === undefined) {
    throw new TypeError(
      "Method " + kind + ".prototype." + method + " called on incompatible receiver " + describeReceiver(receiver),
    );
  }
  return store;
}

// The entries of `iterable` added through `target.set` (or `add`), as the constructors do.
function addEntries(target, iterable, adderName, pairs) {
  if (iterable === undefined || iterable === null) {
    return;
  }
  const adder = target[adderName];
  if (typeof adder !== "function") {
    throw new TypeError("'" + String(adder) + "' returned for property '" + adderName + "' of object '" + describeReceiver(target) + "' is not a function");
  }
  const items = __vela_native("isArray", iterable) ? iterable : iterableOf(iterable);
  for (let i = 0; i < items.length; i++) {
    const item = items[i];
    if (!pairs) {
      __vela_call(adder, target, item);
      continue;
    }
    if (item === null || (typeof item !== "object" && typeof item !== "function")) {
      throw new TypeError("Iterator value " + String(item) + " is not an entry object");
    }
    __vela_call(adder, target, item[0], item[1]);
  }
}

// Iterates a store's live entries, calling `visit(position)`; positions stay put meanwhile.
function eachEntry(store, visit) {
  __vela_native("collectionPin", store, 1);
  try {
    let at = __vela_native("collectionNext", store, 0);
    while (at >= 0) {
      visit(at);
      at = __vela_native("collectionNext", store, at + 1);
    }
  } finally {
    __vela_native("collectionPin", store, -1);
  }
}

class Map {
  constructor(entries) {
    hide(this, mapStore, __vela_native("collectionNew", 2));
    addEntries(this, entries, "set", true);
  }
  static groupBy(items, keyOf) {
    callback(keyOf);
    const groups = new Map();
    const list = __vela_native("isArray", items) ? items : iterableOf(items);
    for (let i = 0; i < list.length; i++) {
      const item = list[i];
      const key = __vela_call(keyOf, undefined, item, i);
      const group = groups.get(key);
      if (group === undefined) {
        groups.set(key, [item]);
      } else {
        group.push(item);
      }
    }
    return groups;
  }
  get(key) {
    return __vela_native("collectionGet", storeOf(this, mapStore, "Map", "get"), key);
  }
  set(key, value) {
    __vela_native("collectionSet", storeOf(this, mapStore, "Map", "set"), key, value);
    return this;
  }
  has(key) {
    return __vela_native("collectionHas", storeOf(this, mapStore, "Map", "has"), key);
  }
  delete(key) {
    return __vela_native("collectionDelete", storeOf(this, mapStore, "Map", "delete"), key);
  }
  clear() {
    __vela_native("collectionClear", storeOf(this, mapStore, "Map", "clear"));
  }
  get size() {
    return __vela_native("collectionSize", storeOf(this, mapStore, "Map", "size"));
  }
  forEach(visit, thisArg) {
    const store = storeOf(this, mapStore, "Map", "forEach");
    callback(visit);
    eachEntry(store, (at) => __vela_call(visit, thisArg, store[at * 2 + 1], store[at * 2], this));
  }
  keys() {
    return new MapIterator(storeOf(this, mapStore, "Map", "keys"), 0);
  }
  values() {
    return new MapIterator(storeOf(this, mapStore, "Map", "values"), 1);
  }
  entries() {
    return new MapIterator(storeOf(this, mapStore, "Map", "entries"), 2);
  }
}
__vela_native("defineProperty", Map.prototype, Symbol.iterator, Map.prototype.entries, 5);
__vela_native("defineProperty", Map.prototype, Symbol.toStringTag, "Map", 4);

// A `Map`'s or `Set`'s iterator: a position in the store, kept from moving (pinned)
// until the iterator is done. `stride` is the store's elements per entry; `kind` 0 gives
// keys, 1 values, 2 `[key, value]` entries.
class CollectionIterator extends IteratorBase {
  constructor(store, kind, stride) {
    super();
    hide(this, iteratedSlot, store);
    hide(this, nextIndexSlot, 0);
    hide(this, kindSlot, kind * 2 + stride - 1);
    __vela_native("collectionPin", store, 1);
  }
  next() {
    const store = this[iteratedSlot];
    if (store === undefined) {
      return { value: undefined, done: true };
    }
    const at = __vela_native("collectionNext", store, this[nextIndexSlot]);
    if (at < 0) {
      this[iteratedSlot] = undefined;
      __vela_native("collectionPin", store, -1);
      return { value: undefined, done: true };
    }
    this[nextIndexSlot] = at + 1;
    const mode = this[kindSlot];
    const stride = (mode % 2) + 1;
    const kind = (mode - stride + 1) / 2;
    const key = store[at * stride];
    const value = store[at * stride + stride - 1];
    return { value: kind === 0 ? key : kind === 1 ? value : [key, value], done: false };
  }
}

class MapIterator extends CollectionIterator {
  constructor(store, kind) {
    super(store, kind, 2);
  }
}
__vela_native("defineProperty", MapIterator.prototype, Symbol.toStringTag, "Map Iterator", 4);

// Whether `value` can be a weak key: an object, or a symbol `Symbol.for` did not make.
function canBeHeldWeakly(value) {
  if (typeof value === "symbol") {
    return Symbol.keyFor(value) === undefined;
  }
  return value !== null && (typeof value === "object" || typeof value === "function");
}

// `WeakMap`: a `Map` limited to weak keys, with no size or iteration. Vela holds its
// entries strongly: without `WeakRef` or finalizers a program cannot tell.
const weakMapStore = __vela_native("newPrivateSymbol", "WeakMap");

class WeakMap {
  constructor(entries) {
    hide(this, weakMapStore, __vela_native("collectionNew", 2));
    addEntries(this, entries, "set", true);
  }
  get(key) {
    return __vela_native("collectionGet", storeOf(this, weakMapStore, "WeakMap", "get"), key);
  }
  set(key, value) {
    const store = storeOf(this, weakMapStore, "WeakMap", "set");
    if (!canBeHeldWeakly(key)) {
      throw new TypeError("Invalid value used as weak map key");
    }
    __vela_native("collectionSet", store, key, value);
    return this;
  }
  has(key) {
    return __vela_native("collectionHas", storeOf(this, weakMapStore, "WeakMap", "has"), key);
  }
  delete(key) {
    return __vela_native("collectionDelete", storeOf(this, weakMapStore, "WeakMap", "delete"), key);
  }
}
__vela_native("defineProperty", WeakMap.prototype, Symbol.toStringTag, "WeakMap", 4);
