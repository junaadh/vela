// `BigInt`: integers of any size. The arithmetic is the VM's; this is the class.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// The BigInt a `BigInt.prototype` method runs on.
function thisBigIntValue(value: unknown, method: string): bigint {
  if (typeof value === "bigint") {
    return value;
  }
  const boxed = primitiveOf(value);
  if (typeof boxed !== "bigint") {
    throw new TypeError("BigInt.prototype." + method + " requires that 'this' be a BigInt");
  }
  return boxed;
}

// Throws what `BigInt(primitive)` throws when the VM gave no BigInt for it.
function refuseBigInt(primitive: unknown, fromNumber: boolean): never {
  if (fromNumber && typeof primitive === "number") {
    throw new RangeError(
      "The number " + shownText(primitive) + " cannot be converted to a BigInt because it is not an integer",
    );
  }
  if (typeof primitive === "string") {
    throw new SyntaxError("Cannot convert " + primitive + " to a BigInt");
  }
  throw new TypeError("Cannot convert " + shownText(primitive) + " to a BigInt");
}

// ToBigInt: what `asIntN` and the 64-bit elements take. Numbers are refused.
function toBigInt(value: unknown): bigint {
  const primitive = toPrimitive(value, false, "number");
  const result: bigint | undefined = __vela_native("bigintFrom", primitive, false);
  if (result === undefined) {
    refuseBigInt(primitive, false);
  }
  return result;
}

// ToIndex for `asIntN`'s bit count.
function bitCount(value: unknown): number {
  const n = value === undefined ? 0 : __vela_native("trunc", toNumber(value));
  const count = n !== n ? 0 : n;
  if (count < 0 || count > 9007199254740991) {
    throw new RangeError("Invalid value: not (convertible to) a safe integer");
  }
  return count;
}

class BigInt {
  constructor(value?: unknown) {
    if (this !== undefined) {
      throw new TypeError("BigInt is not a constructor");
    }
    const primitive = toPrimitive(value, false, "number");
    const result: bigint | undefined = __vela_native("bigintFrom", primitive, true);
    if (result === undefined) {
      refuseBigInt(primitive, true);
    }
    return result;
  }
  static asIntN(bits: number, bigint: bigint): bigint {
    const count = bitCount(bits);
    return __vela_native("bigintAsN", count, toBigInt(bigint), true);
  }
  static asUintN(bits: number, bigint: bigint): bigint {
    const count = bitCount(bits);
    return __vela_native("bigintAsN", count, toBigInt(bigint), false);
  }
  toString(radix: number | undefined = undefined): string {
    const value = thisBigIntValue(this, "toString");
    let base = 10;
    if (radix !== undefined) {
      base = __vela_native("trunc", toNumber(radix));
      if (!(base >= 2 && base <= 36)) {
        throw new RangeError("toString() radix argument must be between 2 and 36");
      }
    }
    return __vela_native("bigintToString", value, base);
  }
  // As the `en-US` locale writes it: digits in groups of three.
  toLocaleString(): string {
    const digits: string = __vela_native("bigintToString", thisBigIntValue(this, "toLocaleString"), 10);
    const sign = digits.charAt(0) === "-" ? "-" : "";
    const body = sign === "" ? digits : digits.slice(1);
    let out = "";
    for (let i = 0; i < body.length; i++) {
      if (i > 0 && (body.length - i) % 3 === 0) {
        out += ",";
      }
      out += body.charAt(i);
    }
    return sign + out;
  }
  valueOf(): bigint {
    return thisBigIntValue(this, "valueOf");
  }
}
__vela_native("classCall", BigInt, 1);
__vela_native("setIntrinsic", 20, BigInt.prototype);
__vela_native("defineProperty", BigInt.prototype, Symbol.toStringTag, "BigInt", 4);
