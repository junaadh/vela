// `Number` and its constants.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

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
  constructor(...values: unknown[]) {
    if (values.length === 0) {
      return 0;
    }
    // A BigInt converts here, though nowhere implicitly.
    const primitive = toPrimitive(values[0], false);
    return typeof primitive === "bigint" ? __vela_native("bigintToNumber", primitive) : __vela_native("toNumber", primitive);
  }
  static isNaN(value: unknown): boolean {
    return typeof value === "number" && value !== value;
  }
  static isFinite(value: unknown): boolean {
    return typeof value === "number" && isFinite(value);
  }
  static isInteger(value: unknown): boolean {
    return typeof value === "number" && isFinite(value) && __vela_native("trunc", value) === value;
  }
  static isSafeInteger(value: unknown): boolean {
    return Number.isInteger(value) && __vela_native("abs", value) <= 9007199254740991;
  }
  toFixed(fractionDigits?: number): string {
    return __vela_native("toFixed", this, fractionDigits === undefined ? 0 : fractionDigits);
  }
  toString(radix?: number): string {
    return __vela_native("numberToString", this, radix);
  }
  valueOf(): this {
    return this;
  }
}
// Constants: read-only, not enumerable, not configurable.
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
