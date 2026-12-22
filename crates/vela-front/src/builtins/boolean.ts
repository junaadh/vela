// `Boolean`.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

class Boolean {
  // `new Boolean(x)` is a wrapper holding that boolean.
  constructor(value?: unknown) {
    const target = new.target;
    if (target === undefined) {
      return !!value;
    }
    hide(this, primitiveSlot, !!value);
  }
  toString(): string {
    return thisBooleanValue(this, "toString") ? "true" : "false";
  }
  valueOf(): boolean {
    return thisBooleanValue(this, "valueOf");
  }
}

__vela_native("setIntrinsic", 23, Boolean.prototype);
// %Boolean.prototype% is itself a Boolean object, holding false.
hide(Boolean.prototype, primitiveSlot, false);

// thisBooleanValue: a boolean, or the one a `Boolean` wrapper holds.
function thisBooleanValue(value: unknown, method: string): boolean {
  if (typeof value === "boolean") {
    return value;
  }
  const boxed = primitiveOf(value);
  if (typeof boxed !== "boolean") {
    throw new TypeError("Boolean.prototype." + method + " requires that 'this' be a Boolean");
  }
  return boxed;
}
