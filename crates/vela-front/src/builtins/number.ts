// `Number` and its constants.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

function isIntegral(value: unknown): value is number {
  return typeof value === "number" && value - value === 0 && __vela_native("trunc", value) === value;
}

class Number {
  // Defined below, once the class exists.
  declare static readonly MAX_SAFE_INTEGER: number;
  declare static readonly MIN_SAFE_INTEGER: number;
  declare static readonly MAX_VALUE: number;
  declare static readonly MIN_VALUE: number;
  declare static readonly EPSILON: number;
  declare static readonly POSITIVE_INFINITY: number;
  declare static readonly NEGATIVE_INFINITY: number;
  declare static readonly NaN: number;
  declare static readonly parseInt: (string: string, radix?: number) => number;
  declare static readonly parseFloat: (string: string) => number;
  // `Number()` is 0, `Number(undefined)` is NaN.
  // `new Number(x)` is a wrapper holding that number.
  constructor(...values: unknown[]) {
    const target = new.target;
    let value = 0;
    if (values.length > 0) {
      // A BigInt converts here, though nowhere implicitly.
      const primitive = toPrimitive(values[0], false);
      value = typeof primitive === "bigint" ? __vela_native("bigintToNumber", primitive) : __vela_native("toNumber", primitive);
    }
    if (target === undefined) {
      return value;
    }
    hide(this, primitiveSlot, value);
  }
  static isNaN(value: unknown): boolean {
    return typeof value === "number" && value !== value;
  }
  static isFinite(value: unknown): boolean {
    // Not a number less itself is not a number, and so is an infinity less itself.
    return typeof value === "number" && value - value === 0;
  }
  static isInteger(value: unknown): boolean {
    return isIntegral(value);
  }
  static isSafeInteger(value: unknown): boolean {
    return isIntegral(value) && __vela_native("abs", value) <= 9007199254740991;
  }
  toFixed(fractionDigits?: number): string {
    const value = thisNumberValue(this, "toFixed");
    return __vela_native("toFixed", value, toInteger(fractionDigits));
  }
  toExponential(fractionDigits?: number): string {
    const value = thisNumberValue(this, "toExponential");
    const digits = toInteger(fractionDigits);
    if (!isFinite(value)) {
      return "" + value;
    }
    return __vela_native("toExponential", value, fractionDigits === undefined ? undefined : digits);
  }
  toPrecision(precision?: number): string {
    const value = thisNumberValue(this, "toPrecision");
    if (precision === undefined) {
      return "" + value;
    }
    const digits = toInteger(precision);
    if (!isFinite(value)) {
      return "" + value;
    }
    return __vela_native("toPrecision", value, digits);
  }
  toString(radix?: number): string {
    const value = thisNumberValue(this, "toString");
    return __vela_native("numberToString", value, radix === undefined ? undefined : toInteger(radix));
  }
  valueOf(): number {
    return thisNumberValue(this, "valueOf");
  }
  // Without a locale it writes what toString does; Node's bootstrap replaces it with Intl's.
  toLocaleString(): string {
    return __vela_native("numberToString", thisNumberValue(this, "toLocaleString"), undefined);
  }
}

// %Number.prototype% is itself a Number object, holding +0.
hide(Number.prototype, primitiveSlot, 0);

// thisNumberValue: a number, or the one a `Number` wrapper holds.
function thisNumberValue(value: unknown, method: string): number {
  if (typeof value === "number") {
    return value;
  }
  const boxed = primitiveOf(value);
  if (typeof boxed !== "number") {
    throw new TypeError("Number.prototype." + method + " requires that 'this' be a Number");
  }
  return boxed;
}
// Constants: read-only, not enumerable, not configurable.
__vela_native("defineProperty", Number, "length", 1, 4);
__vela_native("defineProperty", Number, "MAX_SAFE_INTEGER", 9007199254740991, 0);
__vela_native("defineProperty", Number, "MIN_SAFE_INTEGER", -9007199254740991, 0);
__vela_native("defineProperty", Number, "MAX_VALUE", 1.7976931348623157e308, 0);
__vela_native("defineProperty", Number, "MIN_VALUE", 5e-324, 0);
__vela_native("defineProperty", Number, "EPSILON", 2.220446049250313e-16, 0);
__vela_native("defineProperty", Number, "POSITIVE_INFINITY", Infinity, 0);
__vela_native("defineProperty", Number, "NEGATIVE_INFINITY", -Infinity, 0);
__vela_native("defineProperty", Number, "NaN", NaN, 0);
// The same functions as the globals.
__vela_native("defineProperty", Number, "parseInt", parseInt, 5);
__vela_native("defineProperty", Number, "parseFloat", parseFloat, 5);
