// `Symbol`, its registry and the well-known symbols.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// The registry `Symbol.for` keeps, by key: a property of this function object.
function symbolRegistry() {}
symbolRegistry.byKey = __vela_native("createObject", null) as Record<string, symbol>;

// `Symbol(description)`, which the builtins call rather than the class.
function newSymbol(description?: unknown): symbol {
  return __vela_native("newSymbol", description === undefined ? undefined : stringOf(description));
}

// The key `Symbol.for` made `symbol` of.
function registeredKey(symbol: symbol): string | undefined {
  const description: string | undefined = __vela_native("symbolDescription", symbol);
  return description !== undefined && symbolRegistry.byKey[description] === symbol ? description : undefined;
}

function symbolText(symbol: symbol): string {
  const description: string | undefined = __vela_native("symbolDescription", symbol);
  return "Symbol(" + (description === undefined ? "" : description) + ")";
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
  declare static readonly hasInstance: unique symbol;
  declare static readonly isConcatSpreadable: unique symbol;
  declare static readonly unscopables: unique symbol;
  declare static readonly dispose: unique symbol;
  declare static readonly asyncDispose: unique symbol;
  constructor(description: unknown = undefined) {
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
      throw new TypeError(shownText(symbol) + " is not a symbol");
    }
    return registeredKey(symbol);
  }
  get description(): string | undefined {
    return __vela_native("symbolDescription", thisSymbolValue(this, "description"));
  }
  toString(): string {
    return symbolText(thisSymbolValue(this, "toString"));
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
__vela_native("defineProperty", Symbol, "hasInstance", newSymbol("Symbol.hasInstance"), 0);
__vela_native("defineProperty", Symbol, "isConcatSpreadable", newSymbol("Symbol.isConcatSpreadable"), 0);
__vela_native("defineProperty", Symbol, "unscopables", newSymbol("Symbol.unscopables"), 0);
__vela_native("defineProperty", Symbol, "dispose", newSymbol("Symbol.dispose"), 0);
__vela_native("defineProperty", Symbol, "asyncDispose", newSymbol("Symbol.asyncDispose"), 0);
__vela_native("setIntrinsic", 26, Symbol.hasInstance);

// Function.prototype[Symbol.hasInstance](value): OrdinaryHasInstance, which `instanceof`
// uses for a class without one of its own (the VM, without calling this).
// A method: it has no `prototype`.
const functionHasInstance = {
  hasInstance(this: unknown, value: unknown): boolean {
    if (__vela_native("proxyRecord", this) !== undefined) {
      if (typeof this !== "function" || !isObject(value)) return false;
      const proto = (this as Function & Properties).prototype;
      if (!isObject(proto)) throw new TypeError("Invalid prototype in instanceof");
      return !!__vela_call(Object.prototype.isPrototypeOf, proto, value);
    }
    return __vela_native("ordinaryHasInstance", this, value);
  },
}.hasInstance;
__vela_native("defineProperty", functionHasInstance, "name", "[Symbol.hasInstance]", 4);
__vela_native("defineProperty", Function.prototype, Symbol.hasInstance, functionHasInstance, 0);
__vela_native("setIntrinsic", 24, functionHasInstance);

// `value instanceof C` when `C` has a `[Symbol.hasInstance]` of its own: the VM calls this
// with `C` as `this`.
const instanceOfCall = function (this: unknown, value: unknown): boolean {
  const method = (this as Properties)[Symbol.hasInstance];
  if ((method === undefined || method === null) && typeof this === "function") {
    return !!__vela_call(functionHasInstance, this, value);
  }
  if (typeof method !== "function") {
    throw new TypeError(shownValue(method) + " is not a function");
  }
  return !!__vela_call(method, this, value);
};
__vela_native("setIntrinsic", 25, instanceOfCall);
// The VM tags module namespace objects with it.
__vela_native("setIntrinsic", 13, Symbol.toStringTag);

// Symbol.prototype[Symbol.toPrimitive](hint): the symbol, whatever the hint. A wrapper
// (`Object(symbol)`) converts to the symbol it holds through it.
const symbolToPrimitive = { convert(this: unknown, hint: unknown): symbol {
  if (typeof this === "symbol") {
    return this;
  }
  const boxed = primitiveOf(this);
  if (typeof boxed !== "symbol") {
    throw new TypeError("Symbol.prototype [ @@toPrimitive ] requires that 'this' be a Symbol");
  }
  return boxed;
} }.convert;
__vela_native("defineProperty", symbolToPrimitive, "name", "[Symbol.toPrimitive]", 4);
__vela_native("defineProperty", Symbol.prototype, Symbol.toPrimitive, symbolToPrimitive, 4);
__vela_native("defineProperty", Symbol.prototype, Symbol.toStringTag, "Symbol", 4);
