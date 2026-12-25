// `module.syncBuiltinESMExports` (Node.js v26.12.1's lib/internal/bootstrap/realm.js, MIT: see
// crates/vela-node/LICENSE). An import of a built-in is bound to the library's own function. In a
// program that mentions `syncBuiltinESMExports` the compiler puts a module between them
// (`synced_builtins` in vela-front), whose exports are variables: it asks for their values here.

const { ArrayPrototypePush, ObjectPrototypeHasOwnProperty, ReflectGet } = primordials;

const updates: (() => void)[] = [];

/** Sets exports now, and whenever the program asks. */
export function keepSynced(update: () => void): void {
  update();
  ArrayPrototypePush(updates, update);
}

/** Node's `getOwn`. */
export function getOwn(target: object, property: string): unknown {
  return ObjectPrototypeHasOwnProperty(target, property) ? ReflectGet(target, property, target) : undefined;
}

export function syncBuiltinESMExports(): void {
  for (let i = 0; i < updates.length; i++) { updates[i](); }
}
