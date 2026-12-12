// `Boolean`.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

class Boolean {
  constructor(value?: unknown) {
    return !!value;
  }
}
