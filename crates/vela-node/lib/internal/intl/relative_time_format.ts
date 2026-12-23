// Intl.RelativeTimeFormat for en-US. The numeric part is Intl.NumberFormat.

import {
  canonicalizeLocaleList,
  getStringOption,
  resolveLocale,
  withKeywords,
  supportedLocalesOf as supportedLocalesOfShared,
  toNumberOption,
  toObject,
  toStringOption,
  unicodeTypeOk,
} from 'node:internal/intl/common';
import { resolveNumbering } from 'node:internal/intl/numbering';
import {
  formatNumber,
  formatNumberParts,
  initializeNumberFormat,
  type NumberFormatPart,
  type Slots as NumberSlots,
} from 'node:internal/intl/number_format';

const {
  ObjectIs,
  ArrayPrototypePush,
  NumberIsFinite,
  ObjectCreate,
  ObjectDefineProperty,
  RangeError,
  ReflectGet,
  SafeWeakMap,
  StringPrototypeToLowerCase,
  SymbolToStringTag,
  TypeError,
} = primordials;

interface Slots {
  locale: string;
  style: string;
  numeric: string;
  numberingSystem: string;
  numbers: NumberSlots;
}

interface RelativePart {
  type: string;
  value: string;
  unit?: string;
}

const slots = new SafeWeakMap<object, Slots>();

export let RelativeTimeFormatPrototype: object = {};

function unwrap(thisValue: unknown, method: string): Slots {
  if (thisValue !== null && (typeof thisValue === 'object' || typeof thisValue === 'function')) {
    const found = slots.get(thisValue as object);
    if (found !== undefined) return found;
  }
  throw new TypeError(`Method Intl.RelativeTimeFormat.prototype.${method} called on incompatible receiver #<Object>`);
}

function canonicalUnit(unit: string): string | undefined {
  if (unit === 'second' || unit === 'seconds') return 'second';
  if (unit === 'minute' || unit === 'minutes') return 'minute';
  if (unit === 'hour' || unit === 'hours') return 'hour';
  if (unit === 'day' || unit === 'days') return 'day';
  if (unit === 'week' || unit === 'weeks') return 'week';
  if (unit === 'month' || unit === 'months') return 'month';
  if (unit === 'quarter' || unit === 'quarters') return 'quarter';
  if (unit === 'year' || unit === 'years') return 'year';
  return undefined;
}

function unitWord(unit: string, style: string, one: boolean): string {
  if (style === 'long') {
    if (unit === 'second') return one ? 'second' : 'seconds';
    if (unit === 'minute') return one ? 'minute' : 'minutes';
    if (unit === 'hour') return one ? 'hour' : 'hours';
    if (unit === 'day') return one ? 'day' : 'days';
    if (unit === 'week') return one ? 'week' : 'weeks';
    if (unit === 'month') return one ? 'month' : 'months';
    if (unit === 'quarter') return one ? 'quarter' : 'quarters';
    return one ? 'year' : 'years';
  }
  if (style === 'short') {
    if (unit === 'second') return 'sec.';
    if (unit === 'minute') return 'min.';
    if (unit === 'hour') return 'hr.';
    if (unit === 'day') return one ? 'day' : 'days';
    if (unit === 'week') return 'wk.';
    if (unit === 'month') return 'mo.';
    if (unit === 'quarter') return one ? 'qtr.' : 'qtrs.';
    return 'yr.';
  }
  if (unit === 'second') return 's';
  if (unit === 'minute') return 'm';
  if (unit === 'hour') return 'h';
  if (unit === 'day') return 'd';
  if (unit === 'week') return 'w';
  if (unit === 'month') return 'mo';
  if (unit === 'quarter') return 'q';
  return 'y';
}

function autoText(unit: string, value: number, style: string): string | undefined {
  if (value !== 0 && value !== -1 && value !== 1) return undefined;
  if (value === 0 || ObjectIs(value, -0)) {
    if (unit === 'second') return 'now';
    if (unit === 'minute') return 'this minute';
    if (unit === 'hour') return 'this hour';
    if (unit === 'day') return 'today';
    if (style === 'long') {
      if (unit === 'week') return 'this week';
      if (unit === 'month') return 'this month';
      if (unit === 'quarter') return 'this quarter';
      return 'this year';
    }
    if (unit === 'week') return 'this wk.';
    if (unit === 'month') return 'this mo.';
    if (unit === 'quarter') return 'this qtr.';
    return 'this yr.';
  }
  if (unit === 'second' || unit === 'minute' || unit === 'hour') return undefined;
  if (unit === 'day') return value < 0 ? 'yesterday' : 'tomorrow';
  const past = value < 0;
  if (style === 'long') {
    if (unit === 'week') return past ? 'last week' : 'next week';
    if (unit === 'month') return past ? 'last month' : 'next month';
    if (unit === 'quarter') return past ? 'last quarter' : 'next quarter';
    return past ? 'last year' : 'next year';
  }
  if (unit === 'week') return past ? 'last wk.' : 'next wk.';
  if (unit === 'month') return past ? 'last mo.' : 'next mo.';
  if (unit === 'quarter') return past ? 'last qtr.' : 'next qtr.';
  return past ? 'last yr.' : 'next yr.';
}

function readValueUnit(value: unknown, unitRaw: unknown): { value: number; unit: string } {
  const number = toNumberOption(value);
  if (!NumberIsFinite(number)) {
    throw new RangeError('Value need to be finite number for Intl.RelativeTimeFormat.prototype.format()');
  }
  const unitText = unitRaw === undefined ? 'undefined' : toStringOption(unitRaw);
  const unit = canonicalUnit(unitText);
  if (unit === undefined) {
    throw new RangeError(`Invalid unit argument for Intl.RelativeTimeFormat.prototype.format() '${unitText}'`);
  }
  return { value: number, unit };
}

function formatRelative(s: Slots, value: unknown, unitRaw: unknown, partsMode: boolean): string | RelativePart[] {
  const parsed = readValueUnit(value, unitRaw);
  if (s.numeric === 'auto') {
    const auto = autoText(parsed.unit, parsed.value, s.style);
    if (auto !== undefined) {
      if (!partsMode) return auto;
      return [{ type: 'literal', value: auto }];
    }
  }
  const abs = parsed.value < 0 || (parsed.value === 0 && 1 / parsed.value < 0) ? -parsed.value : parsed.value;
  const one = abs === 1;
  const word = unitWord(parsed.unit, s.style, one);
  const negative = parsed.value < 0 || (parsed.value === 0 && 1 / parsed.value < 0);
  const narrow = s.style === 'narrow';
  const prefix = negative ? '' : 'in ';
  const suffix = negative
    ? (narrow ? word + ' ago' : ' ' + word + ' ago')
    : (narrow ? word : ' ' + word);
  if (!partsMode) {
    const body = formatNumber(s.numbers, abs);
    return prefix + body + suffix;
  }
  const out: RelativePart[] = [];
  if (prefix !== '') ArrayPrototypePush(out, { type: 'literal', value: prefix });
  const parts = formatNumberParts(s.numbers, abs);
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i] as NumberFormatPart;
    ArrayPrototypePush(out, { type: part.type, value: part.value, unit: parsed.unit });
  }
  ArrayPrototypePush(out, { type: 'literal', value: suffix });
  return out;
}

export function initializeRelativeTimeFormat(locales: unknown, options: unknown): Slots {
  const requested = canonicalizeLocaleList(locales);
  let opts: object;
  if (options === undefined) opts = ObjectCreate(null) as object;
  else opts = toObject(options, 'Intl.RelativeTimeFormat called on null or undefined');
  getStringOption(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit', 'RelativeTimeFormat');
  const numberingRaw = ReflectGet(opts, 'numberingSystem');
  let numberingOption: string | undefined;
  if (numberingRaw !== undefined) {
    numberingOption = toStringOption(numberingRaw);
    if (!unicodeTypeOk(numberingOption)) throw new RangeError('Invalid numberingSystem : ' + numberingOption);
    numberingOption = StringPrototypeToLowerCase(numberingOption);
  }
  const numbering = resolveNumbering(requested, numberingOption);
  const locale = withKeywords(resolveLocale(requested), undefined, undefined, numbering.keyword);
  const style = getStringOption(opts, 'style', ['long', 'short', 'narrow'], 'long', 'RelativeTimeFormat') as string;
  const numeric = getStringOption(opts, 'numeric', ['always', 'auto'], 'always', 'RelativeTimeFormat') as string;
  const numbers = initializeNumberFormat(undefined, { numberingSystem: numbering.system, roundingMode: 'halfEven' });
  return { locale, style, numeric, numberingSystem: numbering.system, numbers };
}

export function createRelativeTimeFormat(newTarget: Function, locales: unknown, options: unknown): object {
  const protoRaw = ReflectGet(newTarget, 'prototype');
  const proto = protoRaw !== null && (typeof protoRaw === 'object' || typeof protoRaw === 'function')
    ? protoRaw as object
    : RelativeTimeFormatPrototype;
  const object = ObjectCreate(proto) as object;
  slots.set(object, initializeRelativeTimeFormat(locales, options));
  return object;
}

export function installRelativeTimeFormatPrototype(prototype: object, RelativeTimeFormat: Function): void {
  RelativeTimeFormatPrototype = prototype;
  const methods = {
    resolvedOptions(this: unknown): Record<string, unknown> {
      const s = unwrap(this, 'resolvedOptions');
      return { locale: s.locale, style: s.style, numeric: s.numeric, numberingSystem: s.numberingSystem };
    },
    format(this: unknown, value?: unknown, unit?: unknown): string {
      return formatRelative(unwrap(this, 'format'), value, unit, false) as string;
    },
    formatToParts(this: unknown, value?: unknown, unit?: unknown): RelativePart[] {
      return formatRelative(unwrap(this, 'formatToParts'), value, unit, true) as RelativePart[];
    },
  };
  ObjectDefineProperty(prototype, 'constructor', { __proto__: null, value: RelativeTimeFormat, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'resolvedOptions', { __proto__: null, value: methods.resolvedOptions, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'format', { __proto__: null, value: methods.format, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'formatToParts', { __proto__: null, value: methods.formatToParts, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, SymbolToStringTag, { __proto__: null, value: 'Intl.RelativeTimeFormat', writable: false, enumerable: false, configurable: true });
}

export function supportedRelativeLocalesOf(locales: unknown, options: unknown): string[] {
  return supportedLocalesOfShared(locales, options, 'RelativeTimeFormat');
}
