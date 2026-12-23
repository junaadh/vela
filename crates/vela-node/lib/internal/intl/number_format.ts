// Intl.NumberFormat for en-US, following ECMA-402. Formatting data is en-US only:
// another locale may resolve, but the patterns, symbols, and digits stay en-US.

import {
  absFinite,
  fromBigInt,
  fromNumber,
  isZero,
  magnitudeExp,
  padInteger,
  parseNumericString,
  roundToQuantum,
  scalePow10,
  toFixedDigits,
  type FiniteDecimal,
  type MathValue,
  type RoundingMode,
} from 'node:internal/intl/decimal';
import { UNITS, currencyData, type CurrencyData, type UnitData } from 'node:internal/intl/data';
import {
  canonicalizeLocaleList,
  char,
  getNumberOption,
  getStringOption,
  receiverText,
  resolveLocale,
  withKeywords,
  supportedLocalesOf as supportedLocalesOfShared,
  toObject,
  toPrimitive,
  toStringOption,
  unicodeTypeOk,
} from 'node:internal/intl/common';
import { localizeNumberParts, resolveNumbering } from 'node:internal/intl/numbering';
import { regionOf } from 'node:internal/intl/region';
import { COMPACT_LONG, COMPACT_SHORT, type CompactStep, type NumberRegion } from 'node:internal/intl/region_numbers';

const {
  ArrayPrototypePush,
  FunctionPrototypeCall,
  MathMax,
  MathMin,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectPrototypeHasOwnProperty,
  ObjectPrototypeToString,
  ReflectGet,
  SafeWeakMap,
  String,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  SymbolToStringTag,
  TypeError,
  RangeError,
  MathAbs,
} = primordials;

export interface NumberFormatPart {
  type: string;
  value: string;
  source?: string;
}

export interface Slots {
  locale: string;
  numberingSystem: string;
  region: NumberRegion | undefined;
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
  /** What the VM writes a number by; null where it cannot, undefined until one is formatted. */
  simple: SimpleFormat | null | undefined;
}

interface SimpleFormat {
  least: number;
  most: number;
  percent: number;
  grouped: boolean;
  prefix: string;
  suffix: string;
  /** 0 halves away from zero, 1 halves to even, 2 towards zero. */
  rounding: number;
  digits: number;
}

const slots = new SafeWeakMap<object, Slots>();

const ROUNDING_MODES: RoundingMode[] = [
  'ceil', 'floor', 'expand', 'trunc', 'halfCeil', 'halfFloor', 'halfExpand', 'halfTrunc', 'halfEven',
];
const INCREMENTS = [1, 2, 5, 10, 20, 25, 50, 100, 200, 250, 500, 1000, 2000, 2500, 5000];

export function defaultFractionDigits(style: string, currency: string | undefined, notation: string): { min: number; max: number } {
  // A currency's own digits are the default only in standard notation.
  if (style === 'currency' && currency !== undefined && notation === 'standard') {
    const digits = currencyData(currency).digits;
    return { min: digits, max: digits };
  }
  if (style === 'percent') return { min: 0, max: 0 };
  return { min: 0, max: 3 };
}

export function setDigitOptions(
  slotsOut: Slots,
  options: object,
  mnfdDefault: number,
  mxfdDefault: number,
  service: string = 'NumberFormat',
): void {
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
  slotsOut.roundingMode = getStringOption(options, 'roundingMode', ROUNDING_MODES, 'halfExpand', service) as RoundingMode;
  slotsOut.roundingPriority = getStringOption(options, 'roundingPriority', ['auto', 'morePrecision', 'lessPrecision'], 'auto', service) as string;
  slotsOut.trailingZeroDisplay = getStringOption(options, 'trailingZeroDisplay', ['auto', 'stripIfInteger'], 'auto', service) as string;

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

export { canonicalizeLocaleList, resolveLocale };

export function supportedLocalesOf(locales: unknown, options: unknown): string[] {
  return supportedLocalesOfShared(locales, options, 'NumberFormat');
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

export function initializeNumberFormat(locales: unknown, options: unknown): Slots {
  const requested = canonicalizeLocaleList(locales);
    let opts: object;
  if (options === undefined) opts = ObjectCreate(null) as object;
  else opts = toObject(options, 'Intl.NumberFormat called on null or undefined');

  getStringOption(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit', 'NumberFormat');
  const numberingRaw = ReflectGet(opts, 'numberingSystem');
  let numberingOption: string | undefined;
  if (numberingRaw !== undefined) {
    numberingOption = toStringOption(numberingRaw);
    if (!unicodeTypeOk(numberingOption)) throw new RangeError('Invalid numberingSystem : ' + numberingOption);
    numberingOption = StringPrototypeToLowerCase(numberingOption);
  }
  const numbering = resolveNumbering(requested, numberingOption);
  const locale = withKeywords(resolveLocale(requested), undefined, undefined, numbering.keyword);
  const style = getStringOption(opts, 'style', ['decimal', 'percent', 'currency', 'unit'], 'decimal', 'NumberFormat') as string;
  const currencyRaw = ReflectGet(opts, 'currency');
  let currency: string | undefined;
  if (currencyRaw !== undefined) currency = currencyCode(toStringOption(currencyRaw));
  const currencyDisplay = getStringOption(opts, 'currencyDisplay', ['code', 'symbol', 'narrowSymbol', 'name'], 'symbol', 'NumberFormat') as string;
  const currencySign = getStringOption(opts, 'currencySign', ['standard', 'accounting'], 'standard', 'NumberFormat') as string;
  const unitRaw = ReflectGet(opts, 'unit');
  let unit: string | undefined;
  if (unitRaw !== undefined) unit = unitId(toStringOption(unitRaw));
  if (style === 'currency' && currency === undefined) throw new TypeError('Currency code is required with currency style.');
  if (style === 'unit' && unit === undefined) throw new TypeError(`Invalid unit argument for Intl.NumberFormat() ''`);
  const unitDisplay = getStringOption(opts, 'unitDisplay', ['short', 'narrow', 'long'], 'short', 'NumberFormat') as string;
  const notation = getStringOption(opts, 'notation', ['standard', 'scientific', 'engineering', 'compact'], 'standard', 'NumberFormat') as string;

  const defaults = defaultFractionDigits(style, currency, notation);
  const created: Slots = {
    locale,
    numberingSystem: numbering.system,
    region: regionOf(locale)?.numbers,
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
    simple: undefined,
  };
  setDigitOptions(created, opts, defaults.min, defaults.max);
  created.compactDisplay = getStringOption(opts, 'compactDisplay', ['short', 'long'], 'short', 'NumberFormat') as string;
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
  created.signDisplay = getStringOption(opts, 'signDisplay', ['auto', 'never', 'always', 'exceptZero', 'negative'], 'auto', 'NumberFormat') as string;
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
  // Which of the two stops at the lower place, whether or not that changes this value.
  const maxFrac = s.maximumFractionDigits as number;
  const maxSig = s.maximumSignificantDigits as number;
  const sig = roundSignificant(value, s.minimumSignificantDigits as number, maxSig, s.roundingMode);
  const finer = (isZero(sig) ? 0 : magnitudeExp(sig)) - maxSig + 1 <= -maxFrac;
  if (finer !== (s.roundingType === 'morePrecision')) {
    const rounded = roundToQuantum(value, s.roundingIncrement, -maxFrac, s.roundingMode);
    return { rounded, minFrac: s.minimumFractionDigits as number, maxFrac, significant: false };
  }
  return { rounded: sig, minFrac: 0, maxFrac: 100, significant: true };
}

function groupInteger(integer: string, grouping: string | false, region: NumberRegion | undefined, accounting: boolean): NumberFormatPart[] {
  const parts: NumberFormatPart[] = [];
  if (grouping === false || (grouping === 'min2' && integer.length < 5)) {
    ArrayPrototypePush(parts, { type: 'integer', value: integer });
    return parts;
  }
  // The last group has three digits; those above it have two where the region counts in lakhs.
  const size = region?.lakh && !accounting ? 2 : 3;
  const group = region?.group ?? ',';
  const last = integer.length - 3;
  const first = last <= 0 ? integer.length : last % size === 0 ? size : last % size;
  ArrayPrototypePush(parts, { type: 'integer', value: StringPrototypeSlice(integer, 0, first) });
  for (let i = first; i < integer.length;) {
    const end = i < last ? i + size : integer.length;
    ArrayPrototypePush(parts, { type: 'group', value: group });
    ArrayPrototypePush(parts, { type: 'integer', value: StringPrototypeSlice(integer, i, end) });
    i = end;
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

/** The largest compact step a number of this magnitude reaches. */
function compactStep(steps: CompactStep[], magnitude: number): CompactStep | undefined {
  let found: CompactStep | undefined;
  for (let i = 0; i < steps.length && steps[i].exp <= magnitude; i++) found = steps[i];
  return found;
}

function formatFiniteParts(value: FiniteDecimal, s: Slots): { parts: NumberFormatPart[]; roundedZero: boolean } {
  let working = value;
  if (s.style === 'percent') working = scalePow10(working, 2);

  // A currency has only the short names.
  const short = s.compactDisplay !== 'long' || s.style === 'currency';
  const steps = short ? s.region?.compactShort ?? COMPACT_SHORT : s.region?.compactLong ?? COMPACT_LONG;
  let step: CompactStep | undefined;
  let exponent = 0;
  let scientific = false;
  if (s.notation === 'compact' && !isZero(working)) {
    step = compactStep(steps, magnitudeExp(absFinite(working)));
    if (step !== undefined) working = scalePow10(working, -step.exp);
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

  // Rounding may carry a number up to the next name.
  const carried = s.notation === 'compact' && !isZero(rounded) ? compactStep(steps, (step?.exp ?? 0) + magnitudeExp(rounded)) : step;
  if (carried !== undefined && carried !== step) {
    step = carried;
    const source = s.style === 'percent' ? scalePow10(value, 2) : value;
    working = scalePow10(absFinite(source), -step.exp);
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
  // India's accounting amounts are grouped by thousands.
  const accounting = s.style === 'currency' && s.currencySign === 'accounting' && s.currencyDisplay !== 'name';
  const grouped = groupInteger(integer, s.useGrouping, s.region, accounting);
  for (let i = 0; i < grouped.length; i++) ArrayPrototypePush(parts, grouped[i]);
  if (fraction !== '') {
    ArrayPrototypePush(parts, { type: 'decimal', value: s.region?.decimal ?? '.' });
    ArrayPrototypePush(parts, { type: 'fraction', value: fraction });
  }
  if (step !== undefined) {
    if (!short) ArrayPrototypePush(parts, { type: 'literal', value: step.space });
    ArrayPrototypePush(parts, { type: 'compact', value: step.label });
  }
  if (scientific) {
    ArrayPrototypePush(parts, { type: 'exponentSeparator', value: s.region?.exponent ?? 'E' });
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

/** A unit's words as the region writes them. */
function unitOf(s: Slots, name: string): UnitData {
  const base = UNITS[name];
  const changes = s.region?.units[name];
  return changes === undefined ? base : { ...base, ...changes };
}

/** A currency's symbols and names as the region writes them. */
function currencyOf(s: Slots, code: string): CurrencyData {
  const base = currencyData(code);
  const region = s.region;
  if (region === undefined) return base;
  const names = region.names[code];
  return {
    digits: base.digits,
    symbol: region.symbols[code] ?? base.symbol,
    narrow: region.narrows[code] ?? base.narrow,
    one: names === undefined ? base.one : names[0],
    other: names === undefined ? base.other : names[1],
  };
}

function formatParts(s: Slots, value: unknown): NumberFormatPart[] {
  const parts = formatLatinParts(s, value);
  if (s.numberingSystem === 'latn') return parts;
  return localizeNumberParts(parts, s.numberingSystem, s.style === 'currency');
}

function formatLatinParts(s: Slots, value: unknown): NumberFormatPart[] {
  const mv = toMathematicalValue(value);
  if (mv.kind === 'nan' || mv.kind === 'inf') {
    const parts: NumberFormatPart[] = [];
    const sign = showSign(s, mv, false);
    const negativeAccounting = s.style === 'currency' && s.currencySign === 'accounting' && s.currencyDisplay !== 'name' && mv.kind === 'inf' && mv.negative && s.signDisplay !== 'never';
    if (negativeAccounting) ArrayPrototypePush(parts, { type: 'literal', value: '(' });
    else if (sign === '-') ArrayPrototypePush(parts, { type: 'minusSign', value: '-' });
    else if (sign === '+') ArrayPrototypePush(parts, { type: 'plusSign', value: '+' });
    if (s.style === 'currency' && s.currency !== undefined && s.currencyDisplay !== 'name') {
      const data = currencyOf(s, s.currency);
      const raw = s.currencyDisplay === 'code' ? s.currency : s.currencyDisplay === 'narrowSymbol' ? data.narrow : data.symbol;
      const split = splitCurrencySymbol(s.currencyDisplay === 'code' ? s.currency + '\u00a0' : raw);
      // ICU puts its space only before a digit.
      ArrayPrototypePush(parts, { type: 'currency', value: split.currency });
    }
    ArrayPrototypePush(parts, { type: mv.kind === 'nan' ? 'nan' : 'infinity', value: mv.kind === 'nan' ? 'NaN' : '∞' });
    if (s.style === 'percent') ArrayPrototypePush(parts, { type: 'percentSign', value: '%' });
    if (s.style === 'unit' && s.unit !== undefined) {
      const display = unitDisplayText(unitOf(s, s.unit), s.unitDisplay, false);
      if (display.space) ArrayPrototypePush(parts, { type: 'literal', value: ' ' });
      ArrayPrototypePush(parts, { type: 'unit', value: display.text });
    }
    if (s.style === 'currency' && s.currency !== undefined && s.currencyDisplay === 'name') {
      ArrayPrototypePush(parts, { type: 'literal', value: ' ' });
      ArrayPrototypePush(parts, { type: 'currency', value: currencyOf(s, s.currency).other });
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
    const data = currencyOf(s, s.currency);
    const raw = s.currencyDisplay === 'code' ? s.currency + '\u00a0' : s.currencyDisplay === 'narrowSymbol' ? data.narrow : data.symbol;
    const split = splitCurrencySymbol(raw);
    ArrayPrototypePush(parts, { type: 'currency', value: split.currency });
    if (split.space !== undefined) ArrayPrototypePush(parts, { type: 'literal', value: split.space });
  }

  for (let i = 0; i < built.parts.length; i++) ArrayPrototypePush(parts, built.parts[i]);

  if (s.style === 'percent') ArrayPrototypePush(parts, { type: 'percentSign', value: '%' });
  if (s.style === 'unit' && s.unit !== undefined) {
    const display = unitDisplayText(unitOf(s, s.unit), s.unitDisplay, pluralOneFromParts(built.parts));
    if (display.space) ArrayPrototypePush(parts, { type: 'literal', value: ' ' });
    ArrayPrototypePush(parts, { type: 'unit', value: display.text });
  }
  if (s.style === 'currency' && s.currency !== undefined && s.currencyDisplay === 'name') {
    ArrayPrototypePush(parts, { type: 'literal', value: ' ' });
    ArrayPrototypePush(parts, { type: 'currency', value: pluralOneFromParts(built.parts) ? currencyOf(s, s.currency).one : currencyOf(s, s.currency).other });
  }
  if (negativeAccounting) ArrayPrototypePush(parts, { type: 'literal', value: ')' });
  return parts;
}

function joinParts(parts: NumberFormatPart[]): string {
  let out = '';
  for (let i = 0; i < parts.length; i++) out += parts[i].value;
  return out;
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
  // A percent sign is written at both ends.
  if (s.style === 'unit' && s.unit === 'percent' && s.unitDisplay !== 'long') return 0;
  const type = s.style === 'unit' ? 'unit' : 'currency';
  const last = left[left.length - 1];
  const other = right[right.length - 1];
  if (last.type !== type || other.type !== type) return 0;
  const spaced = left.length > 1 && left[left.length - 2].type === 'literal';
  return spaced ? 2 : 1;
}

function isNumberPart(type: string): boolean {
  return type === 'integer' || type === 'group' || type === 'decimal' || type === 'fraction' ||
    type === 'nan' || type === 'infinity';
}

function bareNumber(parts: NumberFormatPart[], from: number, to: number): boolean {
  for (let i = from; i < to; i++) if (!isNumberPart(parts[i].type)) return false;
  return true;
}

function writesSymbol(s: Slots): boolean {
  return s.style === 'percent' || (s.style === 'unit' && s.unit === 'percent' && s.unitDisplay !== 'long') ||
    (s.style === 'currency' && s.currencyDisplay !== 'name');
}

function samePart(a: NumberFormatPart, b: NumberFormatPart): boolean {
  return a.type === b.type && a.value === b.value;
}

/**
 * The range with the signs and symbols both ends have written once. ICU does so when they are
 * more than one character: "200% – 300%", but "-300–200%" and "CA$2.00–3.00".
 */
function collapsedAffixes(left: NumberFormatPart[], right: NumberFormatPart[]): NumberFormatPart[] | undefined {
  let head = 0;
  while (head < left.length && !isNumberPart(left[head].type)) head++;
  let tail = 0;
  while (tail < left.length - head && !isNumberPart(left[left.length - 1 - tail].type)) tail++;
  let rightHead = 0;
  while (rightHead < right.length && !isNumberPart(right[rightHead].type)) rightHead++;
  let rightTail = 0;
  while (rightTail < right.length - rightHead && !isNumberPart(right[right.length - 1 - rightTail].type)) rightTail++;
  if (head !== rightHead || tail !== rightTail) return undefined;
  let width = 0;
  for (let i = 0; i < head; i++) {
    if (!samePart(left[i], right[i])) return undefined;
    // Accounting parentheses count, the space beside a currency code does not.
    if (left[i].type !== 'literal' || left[i].value === '(') width += left[i].value.length;
  }
  for (let i = 1; i <= tail; i++) {
    if (!samePart(left[left.length - i], right[right.length - i])) return undefined;
    if (left[left.length - i].type !== 'literal' || left[left.length - i].value === ')') width += left[left.length - i].value.length;
  }
  if (width < 2) return undefined;
  const out: NumberFormatPart[] = [];
  const add = (part: NumberFormatPart, source: string): void => {
    ArrayPrototypePush(out, { type: part.type, value: part.value, source });
  };
  for (let i = 0; i < head; i++) add(left[i], 'shared');
  for (let i = head; i < left.length - tail; i++) add(left[i], 'startRange');
  add({ type: 'literal', value: '–' }, 'shared');
  for (let i = head; i < right.length - tail; i++) add(right[i], 'endRange');
  for (let i = right.length - tail; i < right.length; i++) add(right[i], 'shared');
  return out;
}

function markSource(parts: NumberFormatPart[], source: string): NumberFormatPart[] {
  const out: NumberFormatPart[] = [];
  for (let i = 0; i < parts.length; i++) {
    ArrayPrototypePush(out, { type: parts[i].type, value: parts[i].value, source });
  }
  return out;
}

declare function __vela_native(
  name: 'numberFormat', value: number, least: number, most: number, percent: number, grouped: boolean, prefix: string, suffix: string,
  rounding: number, digits: number,
): string | undefined;

// Most formatters only round to the nearest, group thousands and put a sign or symbol around.
function simpleFormat(s: Slots): SimpleFormat | null {
  const least = s.minimumFractionDigits;
  const most = s.maximumFractionDigits;
  const rounding = s.roundingMode === 'halfExpand' ? 0 : s.roundingMode === 'halfEven' ? 1 : s.roundingMode === 'trunc' ? 2 : undefined;
  const styled = s.style === 'decimal' || s.style === 'percent' ||
    (s.style === 'currency' && s.currencyDisplay !== 'name' && s.currencySign === 'standard') || s.style === 'unit';
  if (
    !styled || least === undefined || most === undefined || s.notation !== 'standard' ||
    (s.signDisplay !== 'auto' && s.signDisplay !== 'never') || s.useGrouping === 'min2' || s.roundingType !== 'fractionDigits' ||
    s.roundingIncrement !== 1 || rounding === undefined || s.trailingZeroDisplay !== 'auto' || s.numberingSystem !== 'latn' ||
    // The native writer groups by thousands with a comma and writes a point.
    (s.region !== undefined && (s.region.lakh || s.region.decimal !== '.'))
  ) return null;
  // What stands around a number, from one formatted in full (a unit's name in the plural).
  const parts = formatParts(s, 2);
  let prefix = '';
  let suffix = '';
  let seen = false;
  for (let i = 0; i < parts.length; i++) {
    const { type, value } = parts[i];
    if (type === 'integer' || type === 'group' || type === 'decimal' || type === 'fraction') seen = true;
    else if (seen) suffix += value;
    else prefix += value;
  }
  return { least, most, percent: s.style === 'percent' ? 2 : 0, grouped: s.useGrouping !== false, prefix, suffix, rounding, digits: s.minimumIntegerDigits };
}

export function formatNumber(s: Slots, value: unknown): string {
  if (typeof value === 'number') {
    let simple = s.simple;
    if (simple === undefined) {
      simple = simpleFormat(s);
      s.simple = simple;
    }
    const size = value < 0 ? -value : value;
    // What may round to one names its unit in the singular.
    if (simple !== null && !(s.style === 'unit' && size >= 0.5 && size < 1.5)) {
      const text = __vela_native(
        'numberFormat', s.signDisplay === 'never' ? MathAbs(value) : value, simple.least, simple.most, simple.percent, simple.grouped, simple.prefix, simple.suffix, simple.rounding, simple.digits,
      );
      if (text !== undefined) return text;
    }
  }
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
  if (shared === 0 && writesSymbol(s)) {
    const collapsed = collapsedAffixes(leftParts, rightParts);
    if (collapsed !== undefined) return partsMode ? collapsed : joinParts(collapsed);
  }
  // A sign before the second number needs no room.
  const right0 = rightParts[0].type === 'minusSign' ? 1 : 0;
  const sep = bareNumber(leftParts, 0, leftLength) && bareNumber(rightParts, right0, rightParts.length - shared) ? '–' : ' – ';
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
        const bound = (value?: unknown): string => formatNumber(s, value);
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

