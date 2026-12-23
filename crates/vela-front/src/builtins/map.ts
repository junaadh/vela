// `Map` and `WeakMap`: entries in a store the VM indexes (vela-vm src/heap/collections.rs).
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// Where a `Map` keeps its store: a slot no program can see or reach.
const mapStore: unique symbol = __vela_native("newPrivateSymbol", "Map");

// A collection's store (see vela-vm src/heap/collections.rs): an array of entries, read
// here only at the positions `collectionNext` gives.
type Store = unknown[];

// How a receiver reads in an "incompatible receiver" message: `#<Object>`, `5`.
function describeReceiver(value: unknown): string {
  if (value === null || (typeof value !== "object" && typeof value !== "function")) {
    return shownText(value);
  }
  if (typeof value === "function") {
    return shownText(value);
  }
  const toText = (value as Properties).toString as unknown;
  if (value instanceof Error || toText === Error.prototype.toString) {
    return describe(value as ErrorLike);
  }
  if (toText !== Object.prototype.toString) {
    return Object.prototype.toString.call(value) as string;
  }
  // V8's: the constructor's name, else what `Object.prototype.toString` gives.
  const ctor = (value as Properties).constructor as { name?: unknown } | undefined;
  // `Iterator.prototype.constructor` is an accessor, which V8 does not look through.
  if (typeof ctor === "function" && ctor !== Iterator && typeof ctor.name === "string" && ctor.name !== "") {
    return "#<" + ctor.name + ">";
  }
  return Object.prototype.toString.call(value) as string;
}

// The store behind `receiver`, which must be a collection of `kind`.
function storeOf(receiver: unknown, slot: symbol, kind: string, method: string): Store {
  const store =
    // Its own: one that inherits from a collection is none, nor is a proxy for one.
    receiver !== null && (typeof receiver === "object" || typeof receiver === "function") &&
    __vela_native("proxyRecord", receiver) === undefined && __vela_native("propertyFlags", receiver, slot) >= 0
      ? ((receiver as Properties)[slot] as Store | undefined)
      : undefined;
  if (store === undefined) {
    throw new TypeError(
      "Method " + kind + ".prototype." + method + " called on incompatible receiver " + describeReceiver(receiver),
    );
  }
  return store;
}

// The entries of `iterable` added through `target.set` (or `add`), as the constructors do.
function addEntries(target: object, iterable: unknown, adderName: string, pairs: boolean): void {
  if (iterable === undefined || iterable === null) {
    return;
  }
  const adder = (target as Properties)[adderName];
  if (typeof adder !== "function") {
    throw new TypeError("'" + shownText(adder) + "' returned for property '" + adderName + "' of object '" + describeReceiver(target) + "' is not a function");
  }
  eachOf(iterable, (item) => {
    if (!pairs) {
      __vela_call(adder, target, item);
      return;
    }
    if (item === null || (typeof item !== "object" && typeof item !== "function")) {
      throw new TypeError("Iterator value " + shownText(item) + " is not an entry object");
    }
    const entry = item as Properties;
    __vela_call(adder, target, entry[0], entry[1]);
  });
}

// Iterates a store's live entries, calling `visit(position)`; positions stay put meanwhile.
function eachEntry(store: Store, visit: (at: number) => void): void {
  __vela_native("collectionPin", store, 1);
  try {
    let at: number = __vela_native("collectionNext", store, 0);
    while (at >= 0) {
      visit(at);
      at = __vela_native("collectionNext", store, at + 1);
    }
  } finally {
    __vela_native("collectionPin", store, -1);
  }
}

class Map<K, V> {
  declare [mapStore]: Store;
  constructor(entries?: Iterable<readonly [K, V]> | null) {
    hide(this, mapStore, __vela_native("collectionNew", 2));
    addEntries(this, entries, "set", true);
  }
  static get [Symbol.species](): unknown {
    return this;
  }
  static groupBy<T, G>(items: Iterable<T>, keyOf: (item: T, index: number) => G): Map<G, T[]> {
    groupArguments(items, keyOf, "Map");
    const groups = new Map<G, T[]>();
    eachOf(items, (value, i) => {
      const item = value as T;
      const key = keyOf(item, i);
      const group = groups.get(key);
      if (group === undefined) {
        groups.set(key, [item]);
      } else {
        group.push(item);
      }
    });
    return groups;
  }
  get(key: K): V | undefined {
    return __vela_native("collectionGet", storeOf(this, mapStore, "Map", "get"), key) as V | undefined;
  }
  set(key: K, value: V): this {
    __vela_native("collectionSet", storeOf(this, mapStore, "Map", "set"), key, value);
    return this;
  }
  has(key: K): boolean {
    return __vela_native("collectionHas", storeOf(this, mapStore, "Map", "has"), key);
  }
  delete(key: K): boolean {
    return __vela_native("collectionDelete", storeOf(this, mapStore, "Map", "delete"), key);
  }
  clear(): void {
    __vela_native("collectionClear", storeOf(this, mapStore, "Map", "clear"));
  }
  entries(): IterableIterator<[K, V]> {
    return new MapIterator<[K, V]>(storeOf(this, mapStore, "Map", "entries"), 2);
  }
  forEach(visit: (value: V, key: K, map: Map<K, V>) => void, thisArg?: unknown): void {
    const store = storeOf(this, mapStore, "Map", "forEach");
    callback(visit);
    eachEntry(store, (at) => __vela_call(visit, thisArg, store[at * 2 + 1], store[at * 2], this));
  }
  keys(): IterableIterator<K> {
    return new MapIterator<K>(storeOf(this, mapStore, "Map", "keys"), 0);
  }
  get size(): number {
    return __vela_native("collectionSize", storeOf(this, mapStore, "Map", "size"));
  }
  values(): IterableIterator<V> {
    return new MapIterator<V>(storeOf(this, mapStore, "Map", "values"), 1);
  }
  getOrInsert(key: K, value: V): V {
    const store = storeOf(this, mapStore, "Map", "getOrInsert");
    const canonical = canonicalKey(key);
    if (__vela_native("collectionHas", store, canonical)) {
      return __vela_native("collectionGet", store, canonical) as V;
    }
    __vela_native("collectionSet", store, canonical, value);
    return value;
  }
  getOrInsertComputed(key: K, callbackfn: (key: K) => V): V {
    const store = storeOf(this, mapStore, "Map", "getOrInsertComputed");
    if (typeof callbackfn !== "function") {
      throw new TypeError("Map.prototype.getOrInsertComputed is not a function");
    }
    const canonical = canonicalKey(key);
    if (__vela_native("collectionHas", store, canonical)) {
      return __vela_native("collectionGet", store, canonical) as V;
    }
    const value = __vela_call(callbackfn, undefined, canonical) as V;
    __vela_native("collectionSet", store, canonical, value);
    return value;
  }
}
__vela_native("defineProperty", Map.prototype, Symbol.toStringTag, "Map", 4);
__vela_native("defineProperty", Map.prototype, Symbol.iterator, Map.prototype.entries, 5);

// What a `Map`'s and a `Set`'s iterators, and no others, keep their store under.
const storeSlot: unique symbol = __vela_native("newPrivateSymbol", "store");

// A `Map`'s or `Set`'s iterator: a position in the store, kept from moving (pinned)
// until the iterator is done. `stride` is the store's elements per entry; `kind` 0 gives
// keys, 1 values, 2 `[key, value]` entries.
class CollectionIterator<T> extends IteratorBase<T> {
  declare [storeSlot]: Store | undefined;
  declare [nextIndexSlot]: number;
  declare [kindSlot]: number;
  constructor(store: Store, kind: number, stride: number) {
    super();
    hide(this, storeSlot, store);
    hide(this, nextIndexSlot, 0);
    hide(this, kindSlot, kind * 2 + stride - 1);
    __vela_native("collectionPin", store, 1);
  }
}

// `next` of a `Map`'s iterators (`stride` 2) and of a `Set`'s (1). What is one of them,
// the VM does itself (`Heap::collection_step`).
function stepCollection<T>(iterator: CollectionIterator<T>, stride: number, tag: string): IteratorResult<T> {
  if (
    iterator === null ||
    typeof iterator !== "object" ||
    __vela_native("proxyRecord", iterator) !== undefined ||
    __vela_native("propertyFlags", iterator, storeSlot) < 0 ||
    (iterator[kindSlot] % 2) + 1 !== stride
  ) {
    throw new TypeError("Method " + tag + ".prototype.next called on incompatible receiver " + describeReceiver(iterator));
  }
  const store = iterator[storeSlot];
  if (store === undefined) {
    return { value: undefined, done: true };
  }
  const at: number = __vela_native("collectionNext", store, iterator[nextIndexSlot]);
  if (at < 0) {
    iterator[storeSlot] = undefined;
    __vela_native("collectionPin", store, -1);
    return { value: undefined, done: true };
  }
  iterator[nextIndexSlot] = at + 1;
  const kind = (iterator[kindSlot] - stride + 1) / 2;
  const key = store[at * stride];
  const value = store[at * stride + stride - 1];
  const result = kind === 0 ? key : kind === 1 ? value : [key, value];
  return { value: result as T, done: false };
}

class MapIterator<T> extends CollectionIterator<T> {
  constructor(store: Store, kind: number) {
    super(store, kind, 2);
  }
  next(): IteratorResult<T> {
    return stepCollection(this, 2, "Map Iterator");
  }
}

// The shared implementation must not add an observable prototype layer.
// Polyfills may reparent these prototypes to %IteratorPrototype%.
function installCollectionIterator(proto: object, tag: string): void {
  __vela_native("setPrototype", proto, IteratorBase.prototype);
  __vela_native("defineProperty", proto, Symbol.toStringTag, tag, 4);
}
installCollectionIterator(MapIterator.prototype, "Map Iterator");

// CanonicalizeKeyedCollectionKey: `-0` is stored and handed on as `+0`.
function canonicalKey<K>(key: K): K {
  return typeof key === "number" && key === 0 ? ((0 as number) as K) : key;
}

// Whether `value` can be a weak key: an object, or a symbol `Symbol.for` did not make.
function canBeHeldWeakly(value: unknown): boolean {
  if (typeof value === "symbol") {
    return Symbol.keyFor(value) === undefined;
  }
  return value !== null && (typeof value === "object" || typeof value === "function");
}

// `WeakMap`: a `Map` limited to weak keys, with no size or iteration. An entry lives as
// long as its key.
const weakMapStore: unique symbol = __vela_native("newPrivateSymbol", "WeakMap");

// What a weak collection accepts as a key.
type WeakKey = object | symbol;

class WeakMap<K extends WeakKey, V> {
  declare [weakMapStore]: Store;
  constructor(entries?: Iterable<readonly [K, V]> | null) {
    hide(this, weakMapStore, __vela_native("collectionNew", 2, true));
    addEntries(this, entries, "set", true);
  }
  delete(key: K): boolean {
    return __vela_native("collectionDelete", storeOf(this, weakMapStore, "WeakMap", "delete"), key);
  }
  get(key: K): V | undefined {
    return __vela_native("collectionGet", storeOf(this, weakMapStore, "WeakMap", "get"), key) as V | undefined;
  }
  set(key: K, value: V): this {
    const store = storeOf(this, weakMapStore, "WeakMap", "set");
    if (!canBeHeldWeakly(key)) {
      throw new TypeError("Invalid value used as weak map key");
    }
    __vela_native("collectionSet", store, key, value);
    return this;
  }
  has(key: K): boolean {
    return __vela_native("collectionHas", storeOf(this, weakMapStore, "WeakMap", "has"), key);
  }
  getOrInsert(key: K, value: V): V {
    const store = storeOf(this, weakMapStore, "WeakMap", "getOrInsert");
    if (!canBeHeldWeakly(key)) {
      throw new TypeError("Invalid value used as weak map key");
    }
    if (__vela_native("collectionHas", store, key)) {
      return __vela_native("collectionGet", store, key) as V;
    }
    __vela_native("collectionSet", store, key, value);
    return value;
  }
  getOrInsertComputed(key: K, callbackfn: (key: K) => V): V {
    const store = storeOf(this, weakMapStore, "WeakMap", "getOrInsertComputed");
    if (typeof callbackfn !== "function") {
      throw new TypeError("WeakMap.prototype.getOrInsertComputed is not a function");
    }
    if (!canBeHeldWeakly(key)) {
      throw new TypeError("Invalid value used as weak map key");
    }
    if (__vela_native("collectionHas", store, key)) {
      return __vela_native("collectionGet", store, key) as V;
    }
    const value = __vela_call(callbackfn, undefined, key) as V;
    __vela_native("collectionSet", store, key, value);
    return value;
  }
}
__vela_native("defineProperty", WeakMap.prototype, Symbol.toStringTag, "WeakMap", 4);
