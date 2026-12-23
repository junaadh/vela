// Intl.NumberFormat for en-US, following ECMA-402. Formatting data is en-US only:
// another locale may resolve, but the patterns, symbols, and digits stay en-US.

import {
  absFinite,
  compareDigits,
  finite,
  fromBigInt,
  fromNumber,
  isZero,
  magnitudeExp,
  mulPow10,
  subDigits,
  compareFinite,
  padInteger,
  parseNumericString,
  roundToQuantum,
  scalePow10,
  toFixedDigits,
  type FiniteDecimal,
  type MathValue,
  type RoundingMode,
} from 'node:internal/intl/decimal';
import { COMPACT_LONG, COMPACT_SHORT, UNITS, currencyData, type CurrencyData, type UnitData } from 'node:internal/intl/data';

const {
  ArrayPrototypePush,
  BigIntPrototypeToString,
  FunctionPrototypeCall,
  MathFloor,
  MathMax,
  MathMin,
  Number,
  NumberPrototypeToString,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectPrototypeHasOwnProperty,
  ObjectPrototypeToString,
  ReflectGet,
  SafeWeakMap,
  String,
  StringPrototypeCharAt,
  StringPrototypeCharCodeAt,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  SymbolToStringTag,
  TypeError,
  RangeError,
} = primordials;

export interface NumberFormatPart {
  type: string;
  value: string;
  source?: string;
}

interface Slots {
  locale: string;
  numberingSystem: string;
  style: string;
  currency: string | undefined;
  currencyDisplay: string;
  currencySign: string;
  unit: string | undefined;
  unitDisplay: string;
  notation: string;
  compactDisplay: string;
  signDisplay: string;
  useGrouping: string | false;
  minimumIntegerDigits: number;
  minimumFractionDigits: number | undefined;
  maximumFractionDigits: number | undefined;
  minimumSignificantDigits: number | undefined;
  maximumSignificantDigits: number | undefined;
  roundingIncrement: number;
  roundingMode: RoundingMode;
  roundingPriority: string;
  trailingZeroDisplay: string;
  roundingType: 'fractionDigits' | 'significantDigits' | 'morePrecision' | 'lessPrecision';
  boundFormat: ((value?: unknown) => string) | undefined;
}

const slots = new SafeWeakMap<object, Slots>();

const ROUNDING_MODES: RoundingMode[] = [
  'ceil', 'floor', 'expand', 'trunc', 'halfCeil', 'halfFloor', 'halfExpand', 'halfTrunc', 'halfEven',
];
const INCREMENTS = [1, 2, 5, 10, 20, 25, 50, 100, 200, 250, 500, 1000, 2000, 2500, 5000];

function char(text: string, index: number): string {
  return StringPrototypeCharAt(text, index);
}

function includes(list: readonly string[], value: string): boolean {
  for (let i = 0; i < list.length; i++) if (list[i] === value) return true;
  return false;
}

function toObject(value: unknown, message: string): object {
  if (value === null || value === undefined) throw new TypeError(message);
  if (typeof value === 'object' || typeof value === 'function') return value as object;
  return ObjectCreate(null) as object;
}

function toStringOption(value: unknown): string {
  if (typeof value === 'string') return value;
  if (typeof value === 'number') return NumberPrototypeToString(value, 10);
  if (typeof value === 'bigint') return BigIntPrototypeToString(value, 10);
  if (typeof value === 'boolean') return value ? 'true' : 'false';
  if (value === null) return 'null';
  if (value === undefined) return 'undefined';
  if (typeof value === 'symbol') throw new TypeError('Cannot convert a Symbol value to a string');
  const object = value as object;
  const toString = ReflectGet(object, 'toString');
  if (typeof toString === 'function') {
    const result = FunctionPrototypeCall(toString as (this: unknown) => unknown, object);
    if (typeof result === 'string') return result;
    if (typeof result !== 'object' || result === null) return String(result);
  }
  const valueOf = ReflectGet(object, 'valueOf');
  if (typeof valueOf === 'function') {
    const result = FunctionPrototypeCall(valueOf as (this: unknown) => unknown, object);
    if (typeof result !== 'object' || result === null) return String(result);
  }
  throw new TypeError('Cannot convert object to primitive value');
}

function toNumberOption(value: unknown): number {
  if (typeof value === 'number') return value;
  if (typeof value === 'string') return Number(value);
  if (typeof value === 'boolean') return value ? 1 : 0;
  if (value === null) return 0;
  if (value === undefined) return NumberNaN();
  if (typeof value === 'bigint') throw new TypeError('Cannot convert a BigInt value to a number');
  if (typeof value === 'symbol') throw new TypeError('Cannot convert a Symbol value to a number');
  return Number(toPrimitive(value as object, true));
}

function NumberNaN(): number {
  return Number('NaN');
}

function toPrimitive(value: object, hintNumber: boolean): unknown {
  const exotic = ReflectGet(value, Symbol.toPrimitive);
  if (exotic !== undefined && exotic !== null) {
    if (typeof exotic !== 'function') throw new TypeError('Cannot convert object to primitive value');
    const result = FunctionPrototypeCall(exotic as (this: unknown, hint: string) => unknown, value, hintNumber ? 'number' : 'default');
    if (typeof result !== 'object' || result === null) return result;
    throw new TypeError('Cannot convert object to primitive value');
  }
  const first = hintNumber ? 'valueOf' : 'toString';
  const second = hintNumber ? 'toString' : 'valueOf';
  const a = ReflectGet(value, first);
  if (typeof a === 'function') {
    const result = FunctionPrototypeCall(a as (this: unknown) => unknown, value);
    if (typeof result !== 'object' || result === null) return result;
  }
  const b = ReflectGet(value, second);
  if (typeof b === 'function') {
    const result = FunctionPrototypeCall(b as (this: unknown) => unknown, value);
    if (typeof result !== 'object' || result === null) return result;
  }
  throw new TypeError('Cannot convert object to primitive value');
}

function getStringOption(
  options: object,
  name: string,
  values: readonly string[] | undefined,
  fallback: string | undefined,
): string | undefined {
  const raw = ReflectGet(options, name);
  if (raw === undefined) return fallback;
  const value = toStringOption(raw);
  if (values !== undefined && !includes(values, value)) {
    throw new RangeError(`Value ${value} out of range for Intl.NumberFormat options property ${name}`);
  }
  return value;
}

function getNumberOption(options: object, name: string, min: number, max: number, fallback: number | undefined): number | undefined {
  const raw = ReflectGet(options, name);
  if (raw === undefined) return fallback;
  const value = toNumberOption(raw);
  if (value !== value || value < min || value > max) {
    throw new RangeError(`${name} value is out of range.`);
  }
  return MathFloor(value);
}

function defaultFractionDigits(style: string, currency: string | undefined, notation: string): { min: number; max: number } {
  // A currency's own digits are the default only in standard notation.
  if (style === 'currency' && currency !== undefined && notation === 'standard') {
    const digits = currencyData(currency).digits;
    return { min: digits, max: digits };
  }
  if (style === 'percent') return { min: 0, max: 0 };
  return { min: 0, max: 3 };
}

function setDigitOptions(slotsOut: Slots, options: object, mnfdDefault: number, mxfdDefault: number): void {
  const mnid = getNumberOption(options, 'minimumIntegerDigits', 1, 21, 1) as number;
  let mnfd = getNumberOption(options, 'minimumFractionDigits', 0, 100, undefined);
  let mxfd = getNumberOption(options, 'maximumFractionDigits', 0, 100, undefined);
  let mnsd = getNumberOption(options, 'minimumSignificantDigits', 1, 21, undefined);
  let mxsd = getNumberOption(options, 'maximumSignificantDigits', 1, 21, undefined);
  slotsOut.minimumIntegerDigits = mnid;
  const roundingIncrement = getNumberOption(options, 'roundingIncrement', 1, 5000, 1) as number;
  let allowed = false;
  for (let i = 0; i < INCREMENTS.length; i++) if (INCREMENTS[i] === roundingIncrement) allowed = true;
  if (!allowed) throw new RangeError('roundingIncrement value is out of range.');
  slotsOut.roundingIncrement = roundingIncrement;
  slotsOut.roundingMode = getStringOption(options, 'roundingMode', ROUNDING_MODES, 'halfExpand') as RoundingMode;
  slotsOut.roundingPriority = getStringOption(options, 'roundingPriority', ['auto', 'morePrecision', 'lessPrecision'], 'auto') as string;
  slotsOut.trailingZeroDisplay = getStringOption(options, 'trailingZeroDisplay', ['auto', 'stripIfInteger'], 'auto') as string;

  if (slotsOut.roundingPriority === 'auto') {
    if (mnsd !== undefined || mxsd !== undefined) {
      slotsOut.roundingType = 'significantDigits';
      slotsOut.minimumSignificantDigits = mnsd ?? 1;
      slotsOut.maximumSignificantDigits = mxsd ?? 21;
      if ((slotsOut.minimumSignificantDigits as number) > (slotsOut.maximumSignificantDigits as number)) {
        throw new RangeError('maximumSignificantDigits value is out of range.');
      }
    } else if (mnfd !== undefined || mxfd !== undefined) {
      slotsOut.roundingType = 'fractionDigits';
      const min = mnfd ?? (mxfd === undefined ? mnfdDefault : MathMin(mnfdDefault, mxfd));
      const max = mxfd ?? (mnfd === undefined ? mxfdDefault : MathMax(mxfdDefault, mnfd));
      if (min > max) throw new RangeError('maximumFractionDigits value is out of range.');
      slotsOut.minimumFractionDigits = min;
      slotsOut.maximumFractionDigits = max;
    } else if (slotsOut.notation === 'compact') {
      slotsOut.roundingType = 'morePrecision';
      slotsOut.minimumFractionDigits = 0;
      slotsOut.maximumFractionDigits = 0;
      slotsOut.minimumSignificantDigits = 1;
      slotsOut.maximumSignificantDigits = 2;
      slotsOut.roundingPriority = 'morePrecision';
    } else {
      slotsOut.roundingType = 'fractionDigits';
      slotsOut.minimumFractionDigits = mnfdDefault;
      slotsOut.maximumFractionDigits = mxfdDefault;
    }
  } else {
    slotsOut.roundingType = slotsOut.roundingPriority as 'morePrecision' | 'lessPrecision';
    slotsOut.minimumSignificantDigits = mnsd ?? 1;
    slotsOut.maximumSignificantDigits = mxsd ?? 21;
    if ((slotsOut.minimumSignificantDigits as number) > (slotsOut.maximumSignificantDigits as number)) {
      throw new RangeError('maximumSignificantDigits value is out of range.');
    }
    const min = mnfd ?? mnfdDefault;
    let max = mxfd ?? mxfdDefault;
    if (mnfd === undefined && mxfd === undefined) {
      slotsOut.minimumFractionDigits = mnfdDefault;
      slotsOut.maximumFractionDigits = mxfdDefault;
    } else {
      if (mnfd !== undefined && mxfd === undefined) max = MathMax(mnfd, mxfdDefault);
      if (mxfd !== undefined && mnfd === undefined) {
        slotsOut.minimumFractionDigits = MathMin(mnfdDefault, mxfd);
      } else {
        slotsOut.minimumFractionDigits = min;
      }
      slotsOut.maximumFractionDigits = max;
      if ((slotsOut.minimumFractionDigits as number) > (slotsOut.maximumFractionDigits as number)) {
        throw new RangeError('maximumFractionDigits value is out of range.');
      }
    }
  }

  if (roundingIncrement !== 1) {
    if (slotsOut.roundingType !== 'fractionDigits') throw new TypeError('RoundingType is not fractionDigits');
    if (slotsOut.minimumFractionDigits !== slotsOut.maximumFractionDigits) {
      throw new RangeError('maximumFractionDigits value is out of range.');
    }
  }
}

function isLanguageTag(tag: string): boolean {
  if (tag === '' || char(tag, 0) === '-' || char(tag, tag.length - 1) === '-') return false;
  let i = 0;
  let parts = 0;
  while (i < tag.length) {
    let n = 0;
    while (i < tag.length && char(tag, i) !== '-') {
      const c = char(tag, i);
      const alnum = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9');
      if (!alnum) return false;
      n++;
      i++;
    }
    if (n === 0 || n > 8) return false;
    parts++;
    if (i < tag.length && char(tag, i) === '-') i++;
  }
  if (parts === 0) return false;
  const dash = StringPrototypeIndexOf(tag, '-');
  const first = StringPrototypeSlice(tag, 0, dash === -1 ? tag.length : dash);
  if (first.length < 2 || first.length > 8) return false;
  for (let k = 0; k < first.length; k++) {
    const c = char(first, k);
    if (!((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z'))) return false;
  }
  return true;
}

function canonicalizeTag(tag: string): string {
  const parts: string[] = [];
  let current = '';
  for (let i = 0; i <= tag.length; i++) {
    if (i === tag.length || char(tag, i) === '-') {
      ArrayPrototypePush(parts, current);
      current = '';
    } else {
      current += char(tag, i);
    }
  }
  if (parts.length === 0) return tag;
  parts[0] = StringPrototypeToLowerCase(parts[0]);
  for (let i = 1; i < parts.length; i++) {
    const p = parts[i];
    if (p.length === 4) {
      parts[i] = StringPrototypeToUpperCase(char(p, 0)) + StringPrototypeToLowerCase(StringPrototypeSlice(p, 1));
    } else if (p.length === 2) {
      parts[i] = StringPrototypeToUpperCase(p);
    } else {
      parts[i] = StringPrototypeToLowerCase(p);
    }
  }
  let out = parts[0];
  for (let i = 1; i < parts.length; i++) out += '-' + parts[i];
  return out;
}

export function canonicalizeLocaleList(locales: unknown): string[] {
  if (locales === undefined) return [];
  const seen: string[] = [];
  const add = (value: unknown): void => {
    if (typeof value !== 'string' && (typeof value !== 'object' || value === null)) {
      throw new TypeError('Language ID should be string or object.');
    }
    const tag = typeof value === 'string' ? value : toStringOption(value);
    if (!isLanguageTag(tag)) throw new RangeError('Invalid language tag: ' + tag);
    const canonical = canonicalizeTag(tag);
    if (!includes(seen, canonical)) ArrayPrototypePush(seen, canonical);
  };
  if (typeof locales === 'string') {
    add(locales);
    return seen;
  }
  const object = (typeof locales === 'object' && locales !== null) || typeof locales === 'function'
    ? locales as object
    : toObject(locales, 'Cannot convert undefined or null to object');
  const lengthRaw = ReflectGet(object, 'length');
  const length = lengthRaw === undefined ? 0 : toNumberOption(lengthRaw) >>> 0;
  for (let i = 0; i < length; i++) {
    const item = ReflectGet(object, String(i));
    if (item !== undefined) add(item);
  }
  return seen;
}

function languageOf(tag: string): string {
  let out = '';
  for (let i = 0; i < tag.length; i++) {
    if (char(tag, i) === '-') break;
    out += char(tag, i);
  }
  return StringPrototypeToLowerCase(out);
}

// The limit of this Intl: the only locale data is English (United States). As a Node
// built with small-icu does, another language resolves to en-US and `resolvedOptions`
// says so. Other English regions keep their tag and are written the en-US way.
function isSupported(tag: string): boolean {
  return languageOf(tag) === 'en';
}

export function resolveLocale(requested: string[]): string {
  for (let i = 0; i < requested.length; i++) {
    if (isSupported(requested[i])) {
      const extension = StringPrototypeIndexOf(requested[i], '-u-');
      return extension < 0 ? requested[i] : StringPrototypeSlice(requested[i], 0, extension);
    }
  }
  return 'en-US';
}

export function supportedLocalesOf(locales: unknown, options: unknown): string[] {
  if (options !== undefined) {
    const opts = toObject(options, 'Cannot convert undefined or null to object');
    getStringOption(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit');
  }
  const requested = canonicalizeLocaleList(locales);
  const out: string[] = [];
  for (let i = 0; i < requested.length; i++) {
    if (isSupported(requested[i])) ArrayPrototypePush(out, requested[i]);
  }
  return out;
}

function currencyCode(value: string): string {
  if (value.length !== 3) throw new RangeError('Invalid currency code : ' + value);
  for (let i = 0; i < 3; i++) {
    const c = char(value, i);
    if (!((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z'))) {
      throw new RangeError('Invalid currency code : ' + value);
    }
  }
  return StringPrototypeToUpperCase(value);
}

function isUnit(name: string): boolean {
  return ObjectPrototypeHasOwnProperty(UNITS, name);
}

function unitId(value: string): string {
  if (isUnit(value)) return value;
  const dash = StringPrototypeIndexOf(value, '-per-');
  if (dash > 0) {
    const num = StringPrototypeSlice(value, 0, dash);
    const den = StringPrototypeSlice(value, dash + 5);
    if (isUnit(num) && isUnit(den)) return value;
  }
  throw new RangeError(`Invalid unit argument for Intl.NumberFormat() '${value}'`);
}

function numberingSystemOk(value: string): boolean {
  if (value.length < 3) return false;
  let part = 0;
  for (let i = 0; i < value.length; i++) {
    const c = char(value, i);
    if (c === '-') {
      if (part < 3 || part > 8) return false;
      part = 0;
      continue;
    }
    const ok = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9');
    if (!ok) return false;
    part++;
  }
  return part >= 3 && part <= 8;
}

export function initializeNumberFormat(locales: unknown, options: unknown): Slots {
  const requested = canonicalizeLocaleList(locales);
  const locale = resolveLocale(requested);
  let opts: object;
  if (options === undefined) opts = ObjectCreate(null) as object;
  else opts = toObject(options, 'Intl.NumberFormat called on null or undefined');

  getStringOption(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit');
  const numberingRaw = ReflectGet(opts, 'numberingSystem');
  let numberingSystem = 'latn';
  if (numberingRaw !== undefined) {
    numberingSystem = toStringOption(numberingRaw);
    if (!numberingSystemOk(numberingSystem)) throw new RangeError('Invalid numberingSystem : ' + numberingSystem);
    numberingSystem = StringPrototypeToLowerCase(numberingSystem);
  }
  const style = getStringOption(opts, 'style', ['decimal', 'percent', 'currency', 'unit'], 'decimal') as string;
  const currencyRaw = ReflectGet(opts, 'currency');
  let currency: string | undefined;
  if (currencyRaw !== undefined) currency = currencyCode(toStringOption(currencyRaw));
  const currencyDisplay = getStringOption(opts, 'currencyDisplay', ['code', 'symbol', 'narrowSymbol', 'name'], 'symbol') as string;
  const currencySign = getStringOption(opts, 'currencySign', ['standard', 'accounting'], 'standard') as string;
  const unitRaw = ReflectGet(opts, 'unit');
  let unit: string | undefined;
  if (unitRaw !== undefined) unit = unitId(toStringOption(unitRaw));
  if (style === 'currency' && currency === undefined) throw new TypeError('Currency code is required with currency style.');
  if (style === 'unit' && unit === undefined) throw new TypeError(`Invalid unit argument for Intl.NumberFormat() ''`);
  const unitDisplay = getStringOption(opts, 'unitDisplay', ['short', 'narrow', 'long'], 'short') as string;
  const notation = getStringOption(opts, 'notation', ['standard', 'scientific', 'engineering', 'compact'], 'standard') as string;

  const defaults = defaultFractionDigits(style, currency, notation);
  const created: Slots = {
    locale,
    numberingSystem,
    style,
    currency,
    currencyDisplay,
    currencySign,
    unit,
    unitDisplay,
    notation,
    compactDisplay: 'short',
    signDisplay: 'auto',
    useGrouping: notation === 'compact' ? 'min2' : 'auto',
    minimumIntegerDigits: 1,
    minimumFractionDigits: undefined,
    maximumFractionDigits: undefined,
    minimumSignificantDigits: undefined,
    maximumSignificantDigits: undefined,
    roundingIncrement: 1,
    roundingMode: 'halfExpand',
    roundingPriority: 'auto',
    trailingZeroDisplay: 'auto',
    roundingType: 'fractionDigits',
    boundFormat: undefined,
  };
  setDigitOptions(created, opts, defaults.min, defaults.max);
  created.compactDisplay = getStringOption(opts, 'compactDisplay', ['short', 'long'], 'short') as string;
  const groupingRaw = ReflectGet(opts, 'useGrouping');
  if (groupingRaw !== undefined) {
    if (groupingRaw === true) created.useGrouping = 'always';
    else if (groupingRaw === false || groupingRaw === null || groupingRaw === 0) created.useGrouping = false;
    else {
      const text = toStringOption(groupingRaw);
      if (text === 'true' || text === 'false') {
        created.useGrouping = notation === 'compact' ? 'min2' : 'auto';
      } else if (text === 'min2' || text === 'auto' || text === 'always') {
        created.useGrouping = text;
      } else {
        throw new RangeError(`Value ${text} out of range for Intl.NumberFormat options property useGrouping`);
      }
    }
  }
  created.signDisplay = getStringOption(opts, 'signDisplay', ['auto', 'never', 'always', 'exceptZero', 'negative'], 'auto') as string;
  return created;
}

function toMathematicalValue(value: unknown): MathValue {
  if (value === undefined) return { kind: 'nan' };
  if (typeof value === 'number') return fromNumber(value);
  if (typeof value === 'bigint') return fromBigInt(value);
  if (typeof value === 'string') return parseNumericString(value);
  if (typeof value === 'boolean') return fromNumber(value ? 1 : 0);
  if (value === null) return fromNumber(0);
  if (typeof value === 'symbol') throw new TypeError('Cannot convert a Symbol value to a number');
  const primitive = toPrimitive(value as object, true);
  return toMathematicalValue(primitive);
}

function roundSignificant(value: FiniteDecimal, minSig: number, maxSig: number, mode: RoundingMode): FiniteDecimal {
  if (isZero(value)) {
    return value;
  }
  const mag = magnitudeExp(value);
  const quantumExp = mag - maxSig + 1;
  return roundToQuantum(value, 1, quantumExp, mode);
}

function allZeros(text: string): boolean {
  if (text === '') return true;
  for (let i = 0; i < text.length; i++) if (char(text, i) !== '0') return false;
  return true;
}

interface Rounded {
  rounded: FiniteDecimal;
  minFrac: number;
  maxFrac: number;
  /** Whether significant digits, not fraction digits, decided the result. */
  significant: boolean;
}

function applyRounding(value: FiniteDecimal, s: Slots): Rounded {
  if (s.roundingType === 'fractionDigits') {
    const maxFrac = s.maximumFractionDigits as number;
    const minFrac = s.minimumFractionDigits as number;
    return { rounded: roundToQuantum(value, s.roundingIncrement, -maxFrac, s.roundingMode), minFrac, maxFrac, significant: false };
  }
  if (s.roundingType === 'significantDigits') {
    const rounded = roundSignificant(value, s.minimumSignificantDigits as number, s.maximumSignificantDigits as number, s.roundingMode);
    return { rounded, minFrac: 0, maxFrac: 100, significant: true };
  }
  const frac = roundToQuantum(value, s.roundingIncrement, -(s.maximumFractionDigits as number), s.roundingMode);
  const sig = roundSignificant(value, s.minimumSignificantDigits as number, s.maximumSignificantDigits as number, s.roundingMode);
  const fracErr = absDiff(value, frac);
  const sigErr = absDiff(value, sig);
  const cmp = compareFinite(fracErr, sigErr);
  let useFrac: boolean;
  if (cmp === 0) useFrac = s.roundingType === 'lessPrecision';
  else if (s.roundingType === 'morePrecision') useFrac = cmp < 0;
  else useFrac = cmp > 0;
  if (useFrac) {
    return { rounded: frac, minFrac: s.minimumFractionDigits as number, maxFrac: s.maximumFractionDigits as number, significant: false };
  }
  return { rounded: sig, minFrac: 0, maxFrac: 100, significant: true };
}

/** `|a - b|`, to see which of two roundings stayed closer to the value. */
function absDiff(a: FiniteDecimal, b: FiniteDecimal): FiniteDecimal {
  const exp = a.exp < b.exp ? a.exp : b.exp;
  const ac = mulPow10(a.coeff, a.exp - exp);
  const bc = mulPow10(b.coeff, b.exp - exp);
  return finite(false, compareDigits(ac, bc) >= 0 ? subDigits(ac, bc) : subDigits(bc, ac), exp);
}

function groupInteger(integer: string, grouping: string | false): NumberFormatPart[] {
  const parts: NumberFormatPart[] = [];
  if (grouping === false || (grouping === 'min2' && integer.length < 5)) {
    ArrayPrototypePush(parts, { type: 'integer', value: integer });
    return parts;
  }
  const first = integer.length % 3 === 0 ? 3 : integer.length % 3;
  ArrayPrototypePush(parts, { type: 'integer', value: StringPrototypeSlice(integer, 0, first) });
  for (let i = first; i < integer.length; i += 3) {
    ArrayPrototypePush(parts, { type: 'group', value: ',' });
    ArrayPrototypePush(parts, { type: 'integer', value: StringPrototypeSlice(integer, i, i + 3) });
  }
  return parts;
}

function showSign(s: Slots, value: MathValue, roundedZero: boolean): '' | '-' | '+' {
  const negative = value.kind === 'nan' ? false : value.kind === 'inf' ? value.negative : value.negative || value.negativeZero;
  const zero = value.kind === 'finite' && (isZero(value) || roundedZero);
  const nan = value.kind === 'nan';
  switch (s.signDisplay) {
    case 'never':
      return '';
    case 'always':
      return negative ? '-' : '+';
    case 'exceptZero':
      if (zero || nan) return nan && !negative ? '' : negative && !zero ? '-' : '';
      return negative ? '-' : '+';
    case 'negative':
      return negative && !zero && !nan ? '-' : '';
    default:
      if (nan) return '';
      return negative ? '-' : '';
  }
}

function pluralOne(integer: string, fraction: string): boolean {
  return integer === '1' && fraction === '';
}

function formatFiniteParts(value: FiniteDecimal, s: Slots): { parts: NumberFormatPart[]; roundedZero: boolean } {
  let working = value;
  if (s.style === 'percent') working = scalePow10(working, 2);

  let compactExp = 0;
  let exponent = 0;
  let scientific = false;
  if (s.notation === 'compact' && !isZero(working)) {
    let mag = magnitudeExp(absFinite(working));
    if (mag >= 3) {
      compactExp = mag >= 12 ? 12 : mag - (mag % 3);
      working = scalePow10(working, -compactExp);
    }
  } else if ((s.notation === 'scientific' || s.notation === 'engineering') && !isZero(working)) {
    scientific = true;
    exponent = magnitudeExp(absFinite(working));
    if (s.notation === 'engineering') {
      const mod = ((exponent % 3) + 3) % 3;
      exponent -= mod;
    }
    working = scalePow10(working, -exponent);
  } else if ((s.notation === 'scientific' || s.notation === 'engineering') && isZero(working)) {
    scientific = true;
    exponent = 0;
  }

  let { rounded, minFrac, maxFrac, significant } = applyRounding(working, s);

  if (s.notation === 'compact' && compactExp < 12 && !isZero(rounded) && magnitudeExp(rounded) >= 3) {
    compactExp += 3;
    const source = s.style === 'percent' ? scalePow10(value, 2) : value;
    working = scalePow10(absFinite(source), -compactExp);
    const again = applyRounding(working, s);
    rounded = again.rounded;
    minFrac = again.minFrac;
    maxFrac = again.maxFrac;
    significant = again.significant;
  }

  if (scientific && !isZero(rounded)) {
    const limit = s.notation === 'engineering' ? 3 : 1;
    if (magnitudeExp(rounded) >= limit) {
      exponent += limit;
      rounded = scalePow10(rounded, -limit);
    }
  }

  if (significant) {
    if (!isZero(rounded)) {
      const mag = magnitudeExp(rounded);
      const usedSig = rounded.coeff.length;
      const minSig = s.minimumSignificantDigits ?? 1;
      const fracFromSig = MathMax(0, minSig - mag - 1);
      minFrac = MathMax(minFrac, fracFromSig);
      maxFrac = MathMax(maxFrac, MathMax(0, usedSig - mag - 1));
    } else {
      minFrac = MathMax(0, (s.minimumSignificantDigits ?? 1) - 1);
    }
  }

  let { integer, fraction } = toFixedDigits(rounded, maxFrac);
  integer = padInteger(integer, s.minimumIntegerDigits);
  const roundedZero = integer === '0' && allZeros(fraction);
  if (s.trailingZeroDisplay === 'stripIfInteger' && allZeros(fraction)) fraction = '';
  else {
    while (fraction.length > minFrac && char(fraction, fraction.length - 1) === '0') {
      fraction = StringPrototypeSlice(fraction, 0, -1);
    }
    while (fraction.length < minFrac) fraction += '0';
  }

  const parts: NumberFormatPart[] = [];
  const grouped = groupInteger(integer, s.useGrouping);
  for (let i = 0; i < grouped.length; i++) ArrayPrototypePush(parts, grouped[i]);
  if (fraction !== '') {
    ArrayPrototypePush(parts, { type: 'decimal', value: '.' });
    ArrayPrototypePush(parts, { type: 'fraction', value: fraction });
  }
  if (s.notation === 'compact' && compactExp > 0) {
    const idx = compactExp / 3;
    const short = s.compactDisplay !== 'long' || s.style === 'currency';
    const label = short ? COMPACT_SHORT[idx] : COMPACT_LONG[idx];
    if (!short) ArrayPrototypePush(parts, { type: 'literal', value: ' ' });
    ArrayPrototypePush(parts, { type: 'compact', value: label });
  }
  if (scientific) {
    ArrayPrototypePush(parts, { type: 'exponentSeparator', value: 'E' });
    if (exponent < 0) ArrayPrototypePush(parts, { type: 'exponentMinusSign', value: '-' });
    ArrayPrototypePush(parts, { type: 'exponentInteger', value: String(exponent < 0 ? -exponent : exponent) });
  }

  return { parts, roundedZero };
}

function pluralOneFromParts(parts: NumberFormatPart[]): boolean {
  let integer = '';
  let fraction = '';
  for (let i = 0; i < parts.length; i++) {
    if (parts[i].type === 'integer') integer += parts[i].value;
    if (parts[i].type === 'fraction') fraction += parts[i].value;
  }
  return pluralOne(integer, fraction);
}

function unitDisplayText(unit: UnitData, display: string, one: boolean): { text: string; space: boolean } {
  if (display === 'long') return { text: one ? unit.longOne : unit.longOther, space: true };
  if (display === 'narrow') return { text: unit.narrow, space: unit.spacedNarrow };
  return { text: one ? unit.short : unit.shortOther, space: unit.spacedShort };
}

function splitCurrencySymbol(symbol: string): { currency: string; space: string | undefined } {
  if (char(symbol, symbol.length - 1) === '\u00a0') {
    return { currency: StringPrototypeSlice(symbol, 0, -1), space: '\u00a0' };
  }
  return { currency: symbol, space: undefined };
}

function formatParts(s: Slots, value: unknown): NumberFormatPart[] {
  const mv = toMathematicalValue(value);
  if (mv.kind === 'nan' || mv.kind === 'inf') {
    const parts: NumberFormatPart[] = [];
    const sign = showSign(s, mv, false);
    const negativeAccounting = s.style === 'currency' && s.currencySign === 'accounting' && s.currencyDisplay !== 'name' && mv.kind === 'inf' && mv.negative && s.signDisplay !== 'never';
    if (negativeAccounting) ArrayPrototypePush(parts, { type: 'literal', value: '(' });
    else if (sign === '-') ArrayPrototypePush(parts, { type: 'minusSign', value: '-' });
    else if (sign === '+') ArrayPrototypePush(parts, { type: 'plusSign', value: '+' });
    if (s.style === 'currency' && s.currency !== undefined && s.currencyDisplay !== 'name') {
      const data = currencyData(s.currency);
      const raw = s.currencyDisplay === 'code' ? s.currency : s.currencyDisplay === 'narrowSymbol' ? data.narrow : data.symbol;
      const split = splitCurrencySymbol(s.currencyDisplay === 'code' ? s.currency + '\u00a0' : raw);
      ArrayPrototypePush(parts, { type: 'currency', value: split.currency });
      if (split.space !== undefined) ArrayPrototypePush(parts, { type: 'literal', value: split.space });
    }
    ArrayPrototypePush(parts, { type: mv.kind === 'nan' ? 'nan' : 'infinity', value: mv.kind === 'nan' ? 'NaN' : '∞' });
    if (s.style === 'percent') ArrayPrototypePush(parts, { type: 'percentSign', value: '%' });
    if (s.style === 'unit' && s.unit !== undefined) {
      const display = unitDisplayText(UNITS[s.unit], s.unitDisplay, false);
      if (display.space) ArrayPrototypePush(parts, { type: 'literal', value: ' ' });
      ArrayPrototypePush(parts, { type: 'unit', value: display.text });
    }
    if (s.style === 'currency' && s.currency !== undefined && s.currencyDisplay === 'name') {
      ArrayPrototypePush(parts, { type: 'literal', value: ' ' });
      ArrayPrototypePush(parts, { type: 'currency', value: currencyData(s.currency).other });
    }
    if (negativeAccounting) ArrayPrototypePush(parts, { type: 'literal', value: ')' });
    return parts;
  }

  const built = formatFiniteParts(mv, s);
  const parts: NumberFormatPart[] = [];
  const sign = showSign(s, mv, built.roundedZero);
  const negativeAccounting = s.style === 'currency' && s.currencySign === 'accounting' && s.currencyDisplay !== 'name' &&
    (mv.negative || mv.negativeZero) && s.signDisplay !== 'never' &&
    !(s.signDisplay === 'exceptZero' && built.roundedZero) &&
    !(s.signDisplay === 'negative' && built.roundedZero);

  if (negativeAccounting) ArrayPrototypePush(parts, { type: 'literal', value: '(' });
  else if (sign === '-' && !(s.signDisplay === 'never')) ArrayPrototypePush(parts, { type: 'minusSign', value: '-' });
  else if (sign === '+') ArrayPrototypePush(parts, { type: 'plusSign', value: '+' });

  if (s.style === 'currency' && s.currency !== undefined && s.currencyDisplay !== 'name') {
    const data = currencyData(s.currency);
    const raw = s.currencyDisplay === 'code' ? s.currency + '\u00a0' : s.currencyDisplay === 'narrowSymbol' ? data.narrow : data.symbol;
    const split = splitCurrencySymbol(raw);
    ArrayPrototypePush(parts, { type: 'currency', value: split.currency });
    if (split.space !== undefined) ArrayPrototypePush(parts, { type: 'literal', value: split.space });
  }

  for (let i = 0; i < built.parts.length; i++) ArrayPrototypePush(parts, built.parts[i]);

  if (s.style === 'percent') ArrayPrototypePush(parts, { type: 'percentSign', value: '%' });
  if (s.style === 'unit' && s.unit !== undefined) {
    const display = unitDisplayText(UNITS[s.unit], s.unitDisplay, pluralOneFromParts(built.parts));
    if (display.space) ArrayPrototypePush(parts, { type: 'literal', value: ' ' });
    ArrayPrototypePush(parts, { type: 'unit', value: display.text });
  }
  if (s.style === 'currency' && s.currency !== undefined && s.currencyDisplay === 'name') {
    ArrayPrototypePush(parts, { type: 'literal', value: ' ' });
    ArrayPrototypePush(parts, { type: 'currency', value: pluralOneFromParts(built.parts) ? currencyData(s.currency).one : currencyData(s.currency).other });
  }
  if (negativeAccounting) ArrayPrototypePush(parts, { type: 'literal', value: ')' });
  return parts;
}

function joinParts(parts: NumberFormatPart[]): string {
  let out = '';
  for (let i = 0; i < parts.length; i++) out += parts[i].value;
  return out;
}

function receiverText(value: unknown): string {
  if (value === undefined) return 'undefined';
  if (value === null) return 'null';
  if (typeof value === 'object' || typeof value === 'function') {
    const tag = ObjectPrototypeToString(value);
    if (tag === '[object Object]') return '#<Object>';
    return tag;
  }
  return String(value);
}

function unwrap(thisValue: unknown, method: string): Slots {
  if (thisValue !== null && (typeof thisValue === 'object' || typeof thisValue === 'function')) {
    const found = slots.get(thisValue as object);
    if (found !== undefined) return found;
  }
  throw new TypeError(`Method Intl.NumberFormat.prototype.${method} called on incompatible receiver ${receiverText(thisValue)}`);
}

function unwrapFormat(thisValue: unknown): Slots {
  if (thisValue !== null && (typeof thisValue === 'object' || typeof thisValue === 'function')) {
    const found = slots.get(thisValue as object);
    if (found !== undefined) return found;
  }
  throw new TypeError('Method UnwrapNumberFormat called on incompatible receiver ' + (thisValue !== null && (typeof thisValue === 'object' || typeof thisValue === 'function') ? 'undefined' : receiverText(thisValue)));
}

/**
 * ICU's en-US range: a unit or currency name both ends share is written once, and the
 * dash is spaced when a sign or other affix stays on either side of it.
 */
function collapsedLength(s: Slots, left: NumberFormatPart[], right: NumberFormatPart[]): number {
  if (s.style !== 'unit' && !(s.style === 'currency' && s.currencyDisplay === 'name')) return 0;
  const type = s.style === 'unit' ? 'unit' : 'currency';
  const last = left[left.length - 1];
  const other = right[right.length - 1];
  if (last.type !== type || other.type !== type) return 0;
  const spaced = left.length > 1 && left[left.length - 2].type === 'literal';
  return spaced ? 2 : 1;
}

function bareNumber(parts: NumberFormatPart[], length: number): boolean {
  for (let i = 0; i < length; i++) {
    const type = parts[i].type;
    if (type !== 'integer' && type !== 'group' && type !== 'decimal' && type !== 'fraction' &&
        type !== 'nan' && type !== 'infinity') {
      return false;
    }
  }
  return true;
}

function markSource(parts: NumberFormatPart[], source: string): NumberFormatPart[] {
  const out: NumberFormatPart[] = [];
  for (let i = 0; i < parts.length; i++) {
    ArrayPrototypePush(out, { type: parts[i].type, value: parts[i].value, source });
  }
  return out;
}

export function formatNumber(s: Slots, value: unknown): string {
  return joinParts(formatParts(s, value));
}

export function formatNumberParts(s: Slots, value: unknown): NumberFormatPart[] {
  return formatParts(s, value);
}

export function formatNumberRange(s: Slots, start: unknown, end: unknown, partsMode: boolean): string | NumberFormatPart[] {
  if (start === undefined || end === undefined) {
    throw new TypeError('Invalid ' + (start === undefined ? 'start' : 'end') + ' : undefined');
  }
  const x = toMathematicalValue(start);
  const y = toMathematicalValue(end);
  if (x.kind === 'nan') throw new RangeError('Invalid start : NaN');
  if (y.kind === 'nan') throw new RangeError('Invalid end : NaN');
  const leftParts = formatParts(s, start);
  const rightParts = formatParts(s, end);
  const left = joinParts(leftParts);
  const right = joinParts(rightParts);
  if (left === right) {
    if (!partsMode) return '~' + left;
    const out: NumberFormatPart[] = [{ type: 'approximatelySign', value: '~', source: 'shared' }];
    const shared = markSource(leftParts, 'shared');
    for (let i = 0; i < shared.length; i++) ArrayPrototypePush(out, shared[i]);
    return out;
  }
  const shared = collapsedLength(s, leftParts, rightParts);
  const leftLength = leftParts.length - shared;
  const sep = bareNumber(leftParts, leftLength) && bareNumber(rightParts, rightParts.length - shared) ? '–' : ' – ';
  const out: NumberFormatPart[] = [];
  for (let i = 0; i < leftLength; i++) {
    ArrayPrototypePush(out, { type: leftParts[i].type, value: leftParts[i].value, source: 'startRange' });
  }
  ArrayPrototypePush(out, { type: 'literal', value: sep, source: 'shared' });
  for (let i = 0; i < rightParts.length; i++) {
    const source = i < rightParts.length - shared ? 'endRange' : 'shared';
    ArrayPrototypePush(out, { type: rightParts[i].type, value: rightParts[i].value, source });
  }
  return partsMode ? out : joinParts(out);
}

export function resolvedNumberOptions(s: Slots): Record<string, unknown> {
  const out: Record<string, unknown> = {
    locale: s.locale,
    numberingSystem: s.numberingSystem,
    style: s.style,
  };
  if (s.style === 'currency') {
    out.currency = s.currency;
    out.currencyDisplay = s.currencyDisplay;
    out.currencySign = s.currencySign;
  }
  if (s.style === 'unit') {
    out.unit = s.unit;
    out.unitDisplay = s.unitDisplay;
  }
  out.minimumIntegerDigits = s.minimumIntegerDigits;
  if (s.roundingType === 'fractionDigits') {
    out.minimumFractionDigits = s.minimumFractionDigits;
    out.maximumFractionDigits = s.maximumFractionDigits;
  } else if (s.roundingType === 'significantDigits') {
    out.minimumSignificantDigits = s.minimumSignificantDigits;
    out.maximumSignificantDigits = s.maximumSignificantDigits;
  } else {
    out.minimumFractionDigits = s.minimumFractionDigits;
    out.maximumFractionDigits = s.maximumFractionDigits;
    out.minimumSignificantDigits = s.minimumSignificantDigits;
    out.maximumSignificantDigits = s.maximumSignificantDigits;
  }
  out.useGrouping = s.useGrouping;
  out.notation = s.notation;
  if (s.notation === 'compact') out.compactDisplay = s.compactDisplay;
  out.signDisplay = s.signDisplay;
  out.roundingIncrement = s.roundingIncrement;
  out.roundingMode = s.roundingMode;
  out.roundingPriority = s.notation === 'compact' && s.roundingPriority === 'morePrecision' ? 'morePrecision' : s.roundingPriority;
  out.trailingZeroDisplay = s.trailingZeroDisplay;
  return out;
}

export function createNumberFormat(newTarget: Function, locales: unknown, options: unknown): object {
  const protoRaw = ReflectGet(newTarget, 'prototype');
  const proto = protoRaw !== null && (typeof protoRaw === 'object' || typeof protoRaw === 'function')
    ? protoRaw as object
    : NumberFormatPrototype;
  const object = ObjectCreate(proto) as object;
  slots.set(object, initializeNumberFormat(locales, options));
  return object;
}

export const NumberFormatPrototype: object = {};

export function installNumberFormatPrototype(prototype: object, NumberFormat: Function): void {
  const methods = {
    resolvedOptions(this: unknown): Record<string, unknown> {
      return resolvedNumberOptions(unwrap(this, 'resolvedOptions'));
    },
    formatToParts(this: unknown, value?: unknown): NumberFormatPart[] {
      return formatNumberParts(unwrap(this, 'formatToParts'), value);
    },
    formatRange(this: unknown, start: unknown, end: unknown): string {
      return formatNumberRange(unwrap(this, 'formatRange'), start, end, false) as string;
    },
    formatRangeToParts(this: unknown, start: unknown, end: unknown): NumberFormatPart[] {
      return formatNumberRange(unwrap(this, 'formatRangeToParts'), start, end, true) as NumberFormatPart[];
    },
  };
  ObjectDefineProperty(prototype, 'constructor', { __proto__: null, value: NumberFormat, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'resolvedOptions', { __proto__: null, value: methods.resolvedOptions, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'formatToParts', { __proto__: null, value: methods.formatToParts, writable: true, enumerable: false, configurable: true });
  // A method, not an accessor in a literal: the function itself is what is defined.
  const getter = {
    format(this: unknown): (value?: unknown) => string {
      const s = unwrapFormat(this);
      if (s.boundFormat === undefined) {
        const self = this;
        const bound = (value?: unknown): string => formatNumber(unwrap(self, 'format'), value);
        ObjectDefineProperty(bound, 'name', { __proto__: null, value: '' });
        s.boundFormat = bound;
      }
      return s.boundFormat;
    },
  }.format;
  ObjectDefineProperty(getter, 'name', { __proto__: null, value: 'get format' });
  ObjectDefineProperty(prototype, 'format', { __proto__: null, get: getter, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'formatRange', { __proto__: null, value: methods.formatRange, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'formatRangeToParts', { __proto__: null, value: methods.formatRangeToParts, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, SymbolToStringTag, { __proto__: null, value: 'Intl.NumberFormat', writable: false, enumerable: false, configurable: true });
}

let defaultFormatter: object | undefined;

export function localeFormat(value: unknown, locales: unknown, options: unknown): string {
  if (locales === undefined && options === undefined) {
    if (defaultFormatter === undefined) defaultFormatter = createNumberFormat(NumberFormatCtor, undefined, undefined);
    const format = ReflectGet(defaultFormatter, 'format') as (value?: unknown) => string;
    return FunctionPrototypeCall(format, defaultFormatter, value);
  }
  const formatter = createNumberFormat(NumberFormatCtor, locales, options);
  const format = ReflectGet(formatter, 'format') as (value?: unknown) => string;
  return FunctionPrototypeCall(format, formatter, value);
}

export let NumberFormatCtor: Function = function NumberFormat(): void {};

export function setNumberFormatCtor(ctor: Function): void {
  NumberFormatCtor = ctor;
}

