// `Symbol`, its registry and the well-known symbols.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// The registry `Symbol.for` keeps, by key: a property of this function object.
function symbolRegistry() {}
symbolRegistry.byKey = __vela_native("createObject", null) as Record<string, symbol>;

// `Symbol(description)`, which the builtins call rather than the class.
function newSymbol(description?: unknown): symbol {
  return __vela_native("newSymbol", description === undefined ? undefined : stringOf(description));
}

class Symbol {
  // Defined below, once the class exists.
  declare static readonly iterator: unique symbol;
  declare static readonly asyncIterator: unique symbol;
  declare static readonly toStringTag: unique symbol;
  declare static readonly species: unique symbol;
  declare static readonly toPrimitive: unique symbol;
  declare static readonly match: unique symbol;
  declare static readonly matchAll: unique symbol;
  declare static readonly replace: unique symbol;
  declare static readonly search: unique symbol;
  declare static readonly split: unique symbol;
  constructor(description?: unknown) {
    if (this !== undefined) {
      throw new TypeError("Symbol is not a constructor");
    }
    return newSymbol(description);
  }
  static for(key: unknown): symbol {
    const name = stringOf(key);
    const table = symbolRegistry.byKey;
    if (!(name in table)) {
      table[name] = newSymbol(name);
    }
    return table[name];
  }
  static keyFor(symbol: unknown): string | undefined {
    if (typeof symbol !== "symbol") {
      throw new TypeError(stringOf(symbol) + " is not a symbol");
    }
    const description: string | undefined = __vela_native("symbolDescription", symbol);
    const table = symbolRegistry.byKey;
    return description !== undefined && table[description] === symbol ? description : undefined;
  }
  get description(): string | undefined {
    return __vela_native("symbolDescription", thisSymbolValue(this, "description"));
  }
  toString(): string {
    const description: string | undefined = __vela_native("symbolDescription", thisSymbolValue(this, "toString"));
    return "Symbol(" + (description === undefined ? "" : description) + ")";
  }
  valueOf(): symbol {
    return thisSymbolValue(this, "valueOf");
  }
}

// thisSymbolValue: a symbol, or the one a wrapper (`Object(symbol)`) holds.
function thisSymbolValue(value: unknown, method: string): symbol {
  if (typeof value === "symbol") {
    return value;
  }
  const boxed = primitiveOf(value);
  if (typeof boxed !== "symbol") {
    throw new TypeError("Symbol.prototype." + method + " requires that 'this' be a Symbol");
  }
  return boxed;
}
__vela_native("classCall", Symbol, 1);
__vela_native("setIntrinsic", 11, Symbol.prototype);
// The well-known symbols the library uses.
__vela_native("defineProperty", Symbol, "iterator", newSymbol("Symbol.iterator"), 0);
__vela_native("defineProperty", Symbol, "asyncIterator", newSymbol("Symbol.asyncIterator"), 0);
__vela_native("defineProperty", Symbol, "toStringTag", newSymbol("Symbol.toStringTag"), 0);
__vela_native("defineProperty", Symbol, "species", newSymbol("Symbol.species"), 0);
__vela_native("defineProperty", Symbol, "toPrimitive", newSymbol("Symbol.toPrimitive"), 0);
__vela_native("defineProperty", Symbol, "match", newSymbol("Symbol.match"), 0);
__vela_native("defineProperty", Symbol, "matchAll", newSymbol("Symbol.matchAll"), 0);
__vela_native("defineProperty", Symbol, "replace", newSymbol("Symbol.replace"), 0);
__vela_native("defineProperty", Symbol, "search", newSymbol("Symbol.search"), 0);
__vela_native("defineProperty", Symbol, "split", newSymbol("Symbol.split"), 0);
// The VM tags module namespace objects with it.
__vela_native("setIntrinsic", 13, Symbol.toStringTag);

// Symbol.prototype[Symbol.toPrimitive](hint): the symbol, whatever the hint. A wrapper
// (`Object(symbol)`) converts to the symbol it holds through it.
const symbolToPrimitive = function (this: unknown, hint: unknown): symbol {
  if (typeof this === "symbol") {
    return this;
  }
  const boxed = primitiveOf(this);
  if (typeof boxed !== "symbol") {
    throw new TypeError("Symbol.prototype [ @@toPrimitive ] requires that 'this' be a Symbol");
  }
  return boxed;
};
__vela_native("defineProperty", symbolToPrimitive, "name", "[Symbol.toPrimitive]", 4);
__vela_native("defineProperty", Symbol.prototype, Symbol.toPrimitive, symbolToPrimitive, 4);
__vela_native("defineProperty", Symbol.prototype, Symbol.toStringTag, "Symbol", 4);
