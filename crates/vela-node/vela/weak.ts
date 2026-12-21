// Vela's own module, not a port: what Node's code gets as `primordials.SafeWeakRef` and
// `primordials.SafeFinalizationRegistry`. Vela has no WeakRef or FinalizationRegistry yet
// (the primordials are undefined), so until it does these stand in: a reference that
// holds its value strongly, and a registry whose callback never runs, which is what a
// FinalizationRegistry does when nothing it watches is ever collected. Code written
// against WeakRef behaves the same, except that nothing it holds weakly is ever freed.

const {
  SafeFinalizationRegistry: PrimordialFinalizationRegistry,
  SafeWeakRef: PrimordialWeakRef,
} = primordials;

/** What Node's code uses of a WeakRef. */
export interface WeakReference<T extends WeakKey> {
  deref(): T | undefined;
}

/** What Node's code uses of a FinalizationRegistry. */
export interface FinalizationRegistration<T> {
  register(target: WeakKey, heldValue: T, unregisterToken?: WeakKey): void;
  unregister(unregisterToken: WeakKey): boolean;
}

class StrongRef<T extends WeakKey> implements WeakReference<T> {
  #target: T;

  constructor(target: T) {
    this.#target = target;
  }

  deref(): T {
    return this.#target;
  }
}

class NeverFinalizationRegistry<T> implements FinalizationRegistration<T> {
  // The callback is never called: nothing is collected.
  constructor(_cleanupCallback: (heldValue: T) => void) {}

  register(_target: WeakKey, _heldValue: T, _unregisterToken?: WeakKey): void {}

  unregister(_unregisterToken: WeakKey): boolean {
    return false;
  }
}

const SafeWeakRef: new <T extends WeakKey>(target: T) => WeakReference<T> =
  PrimordialWeakRef ?? StrongRef;
const SafeFinalizationRegistry: new <T>(cleanupCallback: (heldValue: T) => void) => FinalizationRegistration<T> =
  PrimordialFinalizationRegistry ?? NeverFinalizationRegistry;

export {
  SafeFinalizationRegistry,
  SafeWeakRef,
};
