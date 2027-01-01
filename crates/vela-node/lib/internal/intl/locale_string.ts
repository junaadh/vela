// Number.prototype.toLocaleString, BigInt.prototype.toLocaleString, and what the prelude's Date
// methods and String.prototype.localeCompare ask when given locales or options. They load Intl
// only when called, and do not read globalThis.Intl.
import { loadFor } from 'node:internal/util';
import { isDate } from 'node:internal/util/types';

const {
  BigInt,
  BigIntPrototypeValueOf,
  Number,
  NumberPrototypeValueOf,
  ObjectDefineProperty,
  ObjectPrototypeHasOwnProperty,
  StringPrototypeSplit,
  TypeError,
} = primordials;

declare function __vela_native(name: 'setIntrinsic', index: number, value: unknown): void;
declare function __vela_native(
  name: 'numberFormat', value: number, least: number, most: number, percent: number, grouped: boolean,
): string | undefined;

// No code of the library calls these for a program, so one that names none of them is without Intl.
const loadIntl = loadFor(['toLocaleString', 'toLocaleDateString', 'toLocaleTimeString'], () => require('node:internal/intl') as {
  numberToLocaleString(value: number, locales: unknown, options: unknown): string;
  bigintToLocaleString(value: bigint, locales: unknown, options: unknown): string;
  dateToLocaleString(
    kind: 'toLocaleString' | 'toLocaleDateString' | 'toLocaleTimeString',
    date: unknown,
    locales: unknown,
    options: unknown,
  ): string;
});
const loadCollator = loadFor(['localeCompare'], () => require('node:internal/intl/collator') as {
  localeComparer(locales: unknown, options: unknown): (a: string, b: string) => number;
});
const loadCommon = loadFor(['toTemporalInstant'], () => require('node:internal/intl/common') as typeof import('node:internal/intl/common'));
const loadTemporal = loadFor(['toTemporalInstant'], () => require('node:internal/temporal') as typeof import('node:internal/temporal'));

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
    if (locales === undefined && options === undefined) {
      const text = __vela_native('numberFormat', value, 0, 3, 0, true);
      if (text !== undefined) return text;
    }
    return loadIntl().numberToLocaleString(value, locales, options);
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
    return loadIntl().bigintToLocaleString(value, locales, options);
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

// Date.prototype keeps the prelude methods (redefining them would break the
// protoGuard JSON.stringify uses). Node registers the Intl path once; the
// methods call it when it is present.

const dateLocale = {
  format(
    date: unknown,
    kind: 'toLocaleString' | 'toLocaleDateString' | 'toLocaleTimeString',
    locales: unknown,
    options: unknown,
  ): string {
    return loadIntl().dateToLocaleString(kind, date, locales, options);
  },
};
__vela_native('setIntrinsic', 112, dateLocale.format);

const dateTemporal = {
  instant(date: unknown): object {
    if (!isDate(date)) {
      const { receiverText } = loadCommon();
      throw new TypeError('Method Date.prototype.toTemporalInstant called on incompatible receiver ' + receiverText(date));
    }
    return loadTemporal().instantOfDate(date);
  },
};
__vela_native('setIntrinsic', 118, dateTemporal.instant);

const zoneLocale = {
  // What Date.prototype.toString calls the zone in standard and in daylight time; '' for its offset.
  names(id: string | undefined): [string, string] {
    if (id === undefined) return ['', ''];
    const { ZONE_LINKS, ZONE_NAMES, ZONE_STRING_NAMES } = require('node:internal/intl/date_data') as {
      ZONE_LINKS: Record<string, string>;
      ZONE_NAMES: Record<string, string>;
      ZONE_STRING_NAMES: Record<string, string>;
    };
    const zone = ObjectPrototypeHasOwnProperty(ZONE_LINKS, id) ? ZONE_LINKS[id] : id;
    if (ObjectPrototypeHasOwnProperty(ZONE_STRING_NAMES, zone)) {
      const names = StringPrototypeSplit(ZONE_STRING_NAMES[zone], '|');
      return [names[0], names[1]];
    }
    if (!ObjectPrototypeHasOwnProperty(ZONE_NAMES, zone)) return ['', ''];
    const names = StringPrototypeSplit(ZONE_NAMES[zone], '|');
    return [names[2], names[3]];
  },
};
__vela_native('setIntrinsic', 114, zoneLocale.names);

let lastLocales: string | undefined;
let lastCompare: ((a: string, b: string) => number) | undefined;

const stringLocale = {
  compare(left: string, right: string, locales: unknown, options: unknown): number {
    // A sort asks with the same locale each time.
    if (options === undefined && lastCompare !== undefined && locales === lastLocales) return lastCompare(left, right);
    const compare = loadCollator().localeComparer(locales, options);
    if (options === undefined && typeof locales === 'string') {
      lastLocales = locales;
      lastCompare = compare;
    }
    return compare(left, right);
  },
};
__vela_native('setIntrinsic', 113, stringLocale.compare);
