// `WeakRef` and `FinalizationRegistry`, on what the collector holds weakly (vela-vm
// src/heap/weak.rs). The host's loop has `loopTurn` call the callbacks.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

const weakRefTarget: unique symbol = __vela_native("newPrivateSymbol", "WeakRef");
const registryCells: unique symbol = __vela_native("newPrivateSymbol", "FinalizationRegistry");
// By unregister token, weakly: a `Set` store of the places of its cells, some gone since.
const registryTokens: unique symbol = __vela_native("newPrivateSymbol", "FinalizationRegistry tokens");

function weakReceiver(value: unknown, slot: symbol, method: string): object {
  if (!hasSlot(value, slot)) {
    throw new TypeError("Method " + method + " called on incompatible receiver " + describeReceiver(value));
  }
  return value;
}

function unregisterText(token: unknown): string {
  return "Invalid unregisterToken ('" + shownText(token) + "')";
}

class WeakRef<T extends WeakKey> {
  declare [weakRefTarget]: Store;
  constructor(target: T) {
    if (this === undefined) {
      throw new TypeError("Constructor WeakRef requires 'new'");
    }
    if (!canBeHeldWeakly(target)) {
      throw new TypeError("WeakRef: invalid target");
    }
    hide(this, weakRefTarget, __vela_native("weakNew", target));
  }
  deref(): T | undefined {
    const store = (weakReceiver(this, weakRefTarget, "WeakRef.prototype.deref") as WeakRef<T>)[weakRefTarget];
    return __vela_native("weakGet", store) as T | undefined;
  }
}
__vela_native("defineProperty", WeakRef.prototype, Symbol.toStringTag, "WeakRef", 4);
__vela_native("classCall", WeakRef, 1);

class FinalizationRegistry<T> {
  declare [registryCells]: Store;
  declare [registryTokens]: Store;
  constructor(cleanup: (held: T) => void) {
    if (this === undefined) {
      throw new TypeError("Constructor FinalizationRegistry requires 'new'");
    }
    if (typeof cleanup !== "function") {
      throw new TypeError("FinalizationRegistry: cleanup must be callable");
    }
    hide(this, registryCells, __vela_native("registryNew", cleanup));
    hide(this, registryTokens, __vela_native("collectionNew", 2, true));
  }
  register(target: unknown, holdings: T, token: unknown = undefined): void {
    const registry = weakReceiver(this, registryCells, "FinalizationRegistry.prototype.register") as FinalizationRegistry<T>;
    if (!canBeHeldWeakly(target)) {
      throw new TypeError("FinalizationRegistry.prototype.register: invalid target");
    }
    if (target === holdings) {
      throw new TypeError("FinalizationRegistry.prototype.register: target and holdings must not be same");
    }
    if (token !== undefined && !canBeHeldWeakly(token)) {
      throw new TypeError(unregisterText(token));
    }
    const cells = registry[registryCells];
    const at = __vela_native("registryAdd", cells, target, holdings, token);
    if (token === undefined) return;
    // Most tokens have one place, kept as it is; one with more has a collection of them.
    const tokens = registry[registryTokens];
    const known = __vela_native("collectionGet", tokens, token) as Store | number | undefined;
    if (known === undefined || (typeof known === "number" && !__vela_native("registryHas", cells, known, token))) {
      __vela_native("collectionSet", tokens, token, at);
      return;
    }
    let places: Store;
    if (typeof known === "number") {
      places = __vela_native("collectionNew", 1);
      __vela_native("collectionSet", places, known, known);
      __vela_native("collectionSet", tokens, token, places);
    } else {
      places = known;
    }
    const count: number = __vela_native("collectionSize", places);
    if (count >= 16 && (count & (count - 1)) === 0) {
      const old = places;
      eachEntry(old, (entry) => {
        const place = old[entry] as number;
        if (!__vela_native("registryHas", cells, place, token)) __vela_native("collectionDelete", old, place);
      });
    }
    __vela_native("collectionSet", places, at, at);
  }
  unregister(token: unknown): boolean {
    const registry = weakReceiver(this, registryCells, "FinalizationRegistry.prototype.unregister") as FinalizationRegistry<T>;
    if (!canBeHeldWeakly(token)) {
      throw new TypeError(unregisterText(token));
    }
    const tokens = registry[registryTokens];
    const places = __vela_native("collectionGet", tokens, token) as Store | number | undefined;
    if (places === undefined) return false;
    __vela_native("collectionDelete", tokens, token);
    if (typeof places === "number") return __vela_native("registryRemove", registry[registryCells], places, token);
    let found = false;
    eachEntry(places, (entry) => {
      if (__vela_native("registryRemove", registry[registryCells], places[entry] as number, token)) found = true;
    });
    return found;
  }
}
__vela_native("defineProperty", FinalizationRegistry.prototype, Symbol.toStringTag, "FinalizationRegistry", 4);
__vela_native("classCall", FinalizationRegistry, 1);
