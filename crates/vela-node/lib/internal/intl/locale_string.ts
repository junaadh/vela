// Number.prototype.toLocaleString and BigInt.prototype.toLocaleString. They load Intl only
// when called, and do not read globalThis.Intl.
const { BigInt, BigIntPrototypeValueOf, Number, NumberPrototypeValueOf, ObjectDefineProperty, TypeError } = primordials;

const numberLocale = {
  toLocaleString(this: unknown, locales?: unknown, options?: unknown): string {
    let value: number;
    if (typeof this === 'number') value = this;
    else {
      try {
        value = NumberPrototypeValueOf(this);
      } catch {
        throw new TypeError("Number.prototype.toLocaleString requires that 'this' be a Number");
      }
    }
    const intl = require('node:internal/intl') as {
      numberToLocaleString(value: number, locales: unknown, options: unknown): string;
    };
    return intl.numberToLocaleString(value, locales, options);
  },
};
const bigintLocale = {
  toLocaleString(this: unknown, locales?: unknown, options?: unknown): string {
    let value: bigint;
    if (typeof this === 'bigint') value = this;
    else {
      try {
        value = BigIntPrototypeValueOf(this);
      } catch {
        throw new TypeError("BigInt.prototype.toLocaleString requires that 'this' be a BigInt");
      }
    }
    const intl = require('node:internal/intl') as {
      bigintToLocaleString(value: bigint, locales: unknown, options: unknown): string;
    };
    return intl.bigintToLocaleString(value, locales, options);
  },
};
ObjectDefineProperty(Number.prototype, 'toLocaleString', {
  __proto__: null,
  value: numberLocale.toLocaleString,
  writable: true,
  enumerable: false,
  configurable: true,
});
ObjectDefineProperty(BigInt.prototype, 'toLocaleString', {
  __proto__: null,
  value: bigintLocale.toLocaleString,
  writable: true,
  enumerable: false,
  configurable: true,
});
ObjectDefineProperty(numberLocale.toLocaleString, 'length', { __proto__: null, value: 0 });
ObjectDefineProperty(bigintLocale.toLocaleString, 'length', { __proto__: null, value: 0 });
