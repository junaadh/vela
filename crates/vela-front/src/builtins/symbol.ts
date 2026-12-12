// `Symbol`, its registry and the well-known symbols.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// The registry `Symbol.for` keeps: a property of this function object.
function symbolRegistry() {}
symbolRegistry.byKey = __vela_native("createObject", null);

class Symbol {
  constructor(description) {
    if (this !== undefined) {
      throw new TypeError("Symbol is not a constructor");
    }
    if (description === undefined || typeof description === "string") {
      return __vela_native("newSymbol", description);
    }
    return __vela_native("newSymbol", String(description));
  }
  static for(key) {
    const name = String(key);
    const table = symbolRegistry.byKey;
    if (!(name in table)) {
      table[name] = Symbol(name);
    }
    return table[name];
  }
  static keyFor(symbol) {
    if (typeof symbol !== "symbol") {
      throw new TypeError(String(symbol) + " is not a symbol");
    }
    const description = __vela_native("symbolDescription", symbol);
    const table = symbolRegistry.byKey;
    return description !== undefined && table[description] === symbol ? description : undefined;
  }
  get description() {
    return __vela_native("symbolDescription", this);
  }
  toString() {
    const description = __vela_native("symbolDescription", this);
    return "Symbol(" + (description === undefined ? "" : description) + ")";
  }
  valueOf() {
    return this;
  }
}
__vela_native("classCall", Symbol, 1);
__vela_native("setIntrinsic", 11, Symbol.prototype);
// The well-known symbols the library uses.
__vela_native("defineProperty", Symbol, "iterator", Symbol("Symbol.iterator"), 0);
__vela_native("defineProperty", Symbol, "toStringTag", Symbol("Symbol.toStringTag"), 0);
