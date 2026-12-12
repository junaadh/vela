// `Number` and its constants.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

class Number {
  // `Number()` is 0, `Number(undefined)` is NaN.
  constructor(...values) {
    return values.length === 0 ? 0 : toNumber(values[0]);
  }
  static isNaN(value) {
    return typeof value === "number" && value !== value;
  }
  static isFinite(value) {
    return typeof value === "number" && isFinite(value);
  }
  static isInteger(value) {
    return typeof value === "number" && isFinite(value) && __vela_native("trunc", value) === value;
  }
  static isSafeInteger(value) {
    return Number.isInteger(value) && __vela_native("abs", value) <= 9007199254740991;
  }
  toFixed(digits) {
    return __vela_native("toFixed", this, digits === undefined ? 0 : digits);
  }
  toString(radix) {
    return __vela_native("numberToString", this, radix);
  }
  valueOf() {
    return this;
  }
}
Number.MAX_SAFE_INTEGER = 9007199254740991;
Number.MIN_SAFE_INTEGER = -9007199254740991;
Number.MAX_VALUE = 1.7976931348623157e308;
Number.MIN_VALUE = 5e-324;
Number.EPSILON = 2.220446049250313e-16;
Number.POSITIVE_INFINITY = Infinity;
Number.NEGATIVE_INFINITY = -Infinity;
Number.NaN = NaN;
Number.parseInt = parseInt;
Number.parseFloat = parseFloat;
