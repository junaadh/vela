// `WeakRef` and `FinalizationRegistry`. The collector has no weak support, so a
// `WeakRef` holds its target strongly, and cleanup never runs: a registry keeps only
// the unregister tokens, the one thing a program can ask it about.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

const weakRefTarget: unique symbol = __vela_native("newPrivateSymbol", "WeakRef");
const registryCells: unique symbol = __vela_native("newPrivateSymbol", "FinalizationRegistry");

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
  declare [weakRefTarget]: T;
  constructor(target: T) {
    if (this === undefined) {
      throw new TypeError("Constructor WeakRef requires 'new'");
    }
    if (!canBeHeldWeakly(target)) {
      throw new TypeError("WeakRef: invalid target");
    }
    hide(this, weakRefTarget, target);
  }
  deref(): T | undefined {
    return (weakReceiver(this, weakRefTarget, "WeakRef.prototype.deref") as WeakRef<T>)[weakRefTarget];
  }
}
__vela_native("defineProperty", WeakRef.prototype, Symbol.toStringTag, "WeakRef", 4);
__vela_native("classCall", WeakRef, 1);

class FinalizationRegistry<T> {
  declare [registryCells]: unknown[];
  constructor(cleanup: (held: T) => void) {
    if (this === undefined) {
      throw new TypeError("Constructor FinalizationRegistry requires 'new'");
    }
    if (typeof cleanup !== "function") {
      throw new TypeError("FinalizationRegistry: cleanup must be callable");
    }
    hide(this, registryCells, []);
  }
  register(target: unknown, holdings: T, token: unknown = undefined): void {
    const cells = (weakReceiver(this, registryCells, "FinalizationRegistry.prototype.register") as FinalizationRegistry<T>)[registryCells];
    if (!canBeHeldWeakly(target)) {
      throw new TypeError("FinalizationRegistry.prototype.register: invalid target");
    }
    if (target === holdings) {
      throw new TypeError("FinalizationRegistry.prototype.register: target and holdings must not be same");
    }
    if (token !== undefined && !canBeHeldWeakly(token)) {
      throw new TypeError(unregisterText(token));
    }
    if (token !== undefined) cells[cells.length] = token;
  }
  unregister(token: unknown): boolean {
    const cells = (weakReceiver(this, registryCells, "FinalizationRegistry.prototype.unregister") as FinalizationRegistry<T>)[registryCells];
    if (!canBeHeldWeakly(token)) {
      throw new TypeError(unregisterText(token));
    }
    let found = false;
    let at = 0;
    for (let i = 0; i < cells.length; i++) {
      if (cells[i] === token) {
        found = true;
      } else {
        cells[at] = cells[i];
        at += 1;
      }
    }
    cells.length = at;
    return found;
  }
}
__vela_native("defineProperty", FinalizationRegistry.prototype, Symbol.toStringTag, "FinalizationRegistry", 4);
__vela_native("classCall", FinalizationRegistry, 1);
