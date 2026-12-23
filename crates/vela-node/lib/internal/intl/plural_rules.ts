// Intl.PluralRules for en-US. Digit and rounding options are the NumberFormat ones.

import {
  canonicalizeLocaleList,
  getStringOption,
  supportedLocalesOf as supportedLocalesOfShared,
  toNumberOption,
  toObject,
} from 'node:internal/intl/common';
import {
  defaultFractionDigits,
  formatNumber,
  initializeNumberFormat,
  resolvedNumberOptions,
  setDigitOptions,
  type Slots as NumberSlots,
} from 'node:internal/intl/number_format';

const {
  ArrayPrototypePush,
  MathTrunc,
  NumberIsNaN,
  ObjectCreate,
  ObjectDefineProperty,
  RangeError,
  ReflectGet,
  SafeWeakMap,
  SymbolToStringTag,
  TypeError,
} = primordials;

interface Slots {
  locale: string;
  type: string;
  numbers: NumberSlots;
}

const slots = new SafeWeakMap<object, Slots>();

export let PluralRulesPrototype: object = {};

function pluralLocale(requested: string[]): string {
  for (let i = 0; i < requested.length; i++) {
    const tag = requested[i];
    if (tag === 'en' || (tag.length >= 3 && tag[0] === 'e' && tag[1] === 'n' && tag[2] === '-')) return 'en';
  }
  return 'en';
}

function unwrap(thisValue: unknown, method: string): Slots {
  if (thisValue !== null && (typeof thisValue === 'object' || typeof thisValue === 'function')) {
    const found = slots.get(thisValue as object);
    if (found !== undefined) return found;
  }
  throw new TypeError(`Method Intl.PluralRules.prototype.${method} called on incompatible receiver #<Object>`);
}

function operands(s: NumberSlots, value: number): { n: number; i: number; v: number } {
  const text = formatNumber(s, value);
  let start = 0;
  if (text.length > 0 && (text[0] === '-' || text[0] === '+')) start = 1;
  let integer = '';
  let fraction = '';
  let seenDot = false;
  let end = start;
  for (; end < text.length; end++) {
    const c = text[end];
    if (c === ',') continue;
    if (c === '.') {
      seenDot = true;
      continue;
    }
    if (c < '0' || c > '9') break;
    if (seenDot) fraction += c;
    else integer += c;
  }
  const n = value < 0 ? -value : value;
  // A compact suffix or a nonzero exponent scales the digits: 1M is not "one".
  const scaled = end < text.length && !(end + 2 === text.length && text[end] === 'E' && text[end + 1] === '0');
  const i = scaled ? 0 : integer === '' ? 0 : toNumberOption(integer);
  return { n, i: i === i ? i : 0, v: fraction.length };
}

function cardinal(i: number, v: number): string {
  if (i === 1 && v === 0) return 'one';
  return 'other';
}

function ordinal(n: number): string {
  if (n !== n || n === Infinity || n === -Infinity) return 'other';
  const value = n < 0 ? -n : n;
  if (value !== MathTrunc(value)) return 'other';
  const mod100 = value % 100;
  const mod10 = value % 10;
  if (mod10 === 1 && mod100 !== 11) return 'one';
  if (mod10 === 2 && mod100 !== 12) return 'two';
  if (mod10 === 3 && mod100 !== 13) return 'few';
  return 'other';
}

function selectValue(s: Slots, value: unknown): string {
  const n = toNumberOption(value);
  if (NumberIsNaN(n)) return 'other';
  const { numbers } = s;
  // A whole number written as such needs no writing to tell.
  if (MathTrunc(n) === n && numbers.minimumFractionDigits === 0 && numbers.notation === 'standard' &&
    numbers.roundingType === 'fractionDigits' && numbers.roundingIncrement === 1) {
    return s.type === 'ordinal' ? ordinal(n) : n === 1 || n === -1 ? 'one' : 'other';
  }
  const op = operands(s.numbers, n);
  if (s.type === 'ordinal') return ordinal(op.n);
  return cardinal(op.i, op.v);
}

export function initializePluralRules(locales: unknown, options: unknown): Slots {
  const requested = canonicalizeLocaleList(locales);
  const locale = pluralLocale(requested);
  let opts: object;
  if (options === undefined) opts = ObjectCreate(null) as object;
  else opts = toObject(options, 'Intl.PluralRules called on null or undefined');
  getStringOption(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit', 'PluralRules');
  const type = getStringOption(opts, 'type', ['cardinal', 'ordinal'], 'cardinal', 'PluralRules') as string;
  const notation = getStringOption(opts, 'notation', ['standard', 'scientific', 'engineering', 'compact'], 'standard', 'PluralRules') as string;
  const compactDisplay = getStringOption(opts, 'compactDisplay', ['short', 'long'], 'short', 'PluralRules') as string;
  const defaults = defaultFractionDigits('decimal', undefined, notation);
  const numbers = initializeNumberFormat(undefined, { useGrouping: false, notation, compactDisplay });
  numbers.locale = locale;
  numbers.notation = notation;
  numbers.compactDisplay = compactDisplay;
  setDigitOptions(numbers, opts, defaults.min, defaults.max, 'PluralRules');
  numbers.compactDisplay = compactDisplay;
  return { locale, type, numbers };
}

export function createPluralRules(newTarget: Function, locales: unknown, options: unknown): object {
  const protoRaw = ReflectGet(newTarget, 'prototype');
  const proto = protoRaw !== null && (typeof protoRaw === 'object' || typeof protoRaw === 'function')
    ? protoRaw as object
    : PluralRulesPrototype;
  const object = ObjectCreate(proto) as object;
  slots.set(object, initializePluralRules(locales, options));
  return object;
}

export function installPluralRulesPrototype(prototype: object, PluralRules: Function): void {
  PluralRulesPrototype = prototype;
  const methods = {
    resolvedOptions(this: unknown): Record<string, unknown> {
      const s = unwrap(this, 'resolvedOptions');
      const numbers = resolvedNumberOptions(s.numbers);
      const out: Record<string, unknown> = {
        locale: s.locale,
        type: s.type,
        notation: numbers.notation,
      };
      if (numbers.notation === 'compact') out.compactDisplay = numbers.compactDisplay;
      out.minimumIntegerDigits = numbers.minimumIntegerDigits;
      if (numbers.minimumFractionDigits !== undefined && numbers.notation !== 'compact') {
        out.minimumFractionDigits = numbers.minimumFractionDigits;
        out.maximumFractionDigits = numbers.maximumFractionDigits;
      }
      if (numbers.minimumSignificantDigits !== undefined) {
        out.minimumSignificantDigits = numbers.minimumSignificantDigits;
        out.maximumSignificantDigits = numbers.maximumSignificantDigits;
      }
      const categories: string[] = [];
      if (s.type === 'ordinal') {
        ArrayPrototypePush(categories, 'one');
        ArrayPrototypePush(categories, 'two');
        ArrayPrototypePush(categories, 'few');
        ArrayPrototypePush(categories, 'other');
      } else {
        ArrayPrototypePush(categories, 'one');
        ArrayPrototypePush(categories, 'other');
      }
      out.pluralCategories = categories;
      out.roundingIncrement = numbers.roundingIncrement;
      out.roundingMode = numbers.roundingMode;
      out.roundingPriority = numbers.roundingPriority;
      out.trailingZeroDisplay = numbers.trailingZeroDisplay;
      return out;
    },
    select(this: unknown, value?: unknown): string {
      return selectValue(unwrap(this, 'select'), value);
    },
    selectRange(this: unknown, start?: unknown, end?: unknown): string {
      unwrap(this, 'selectRange');
      if (start === undefined) throw new TypeError('Invalid startRange : undefined');
      if (end === undefined) throw new TypeError('Invalid endRange : undefined');
      const x = toNumberOption(start);
      const y = toNumberOption(end);
      if (NumberIsNaN(x)) throw new RangeError('Invalid startRange : NaN');
      if (NumberIsNaN(y)) throw new RangeError('Invalid endRange : NaN');
      return 'other';
    },
  };
  ObjectDefineProperty(prototype, 'constructor', { __proto__: null, value: PluralRules, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'resolvedOptions', { __proto__: null, value: methods.resolvedOptions, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'select', { __proto__: null, value: methods.select, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'selectRange', { __proto__: null, value: methods.selectRange, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, SymbolToStringTag, { __proto__: null, value: 'Intl.PluralRules', writable: false, enumerable: false, configurable: true });
}

export function supportedPluralLocalesOf(locales: unknown, options: unknown): string[] {
  return supportedLocalesOfShared(locales, options, 'PluralRules');
}