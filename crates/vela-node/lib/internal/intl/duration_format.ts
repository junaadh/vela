// Intl.DurationFormat for en-US. Numbers come from NumberFormat; unit lists use the
// ListFormat unit separator.

import {
  canonicalizeLocaleList,
  char,
  getStringOption,
  resolveLocale,
  supportedLocalesOf as supportedLocalesOfShared,
  toNumberOption,
  toObject,
  toStringOption,
  unicodeTypeOk,
} from 'node:internal/intl/common';
import { unitListSeparator } from 'node:internal/intl/list_format';
import {
  formatNumber,
  formatNumberParts,
  initializeNumberFormat,
  type Slots as NumberSlots,
} from 'node:internal/intl/number_format';

const {
  ArrayPrototypePush,
  BigInt,
  MathFloor,
  NumberIsFinite,
  NumberIsInteger,
  ObjectCreate,
  ObjectDefineProperty,
  RangeError,
  ReflectGet,
  SafeWeakMap,
  StringPrototypeToLowerCase,
  SymbolToStringTag,
  TypeError,
} = primordials;

const UNITS_ORDER = [
  'years', 'months', 'weeks', 'days', 'hours', 'minutes', 'seconds',
  'milliseconds', 'microseconds', 'nanoseconds',
] as const;

type UnitName = typeof UNITS_ORDER[number];

const SINGULAR: Record<UnitName, string> = {
  years: 'year',
  months: 'month',
  weeks: 'week',
  days: 'day',
  hours: 'hour',
  minutes: 'minute',
  seconds: 'second',
  milliseconds: 'millisecond',
  microseconds: 'microsecond',
  nanoseconds: 'nanosecond',
};

interface Slots {
  /** The formatters of each unit, for the first number written and for those after it. */
  numbers: (NumberSlots | undefined)[];
  locale: string;
  numberingSystem: string;
  style: string;
  years: string;
  yearsDisplay: string;
  months: string;
  monthsDisplay: string;
  weeks: string;
  weeksDisplay: string;
  days: string;
  daysDisplay: string;
  hours: string;
  hoursDisplay: string;
  minutes: string;
  minutesDisplay: string;
  seconds: string;
  secondsDisplay: string;
  milliseconds: string;
  millisecondsDisplay: string;
  microseconds: string;
  microsecondsDisplay: string;
  nanoseconds: string;
  nanosecondsDisplay: string;
  fractionalDigits: number | undefined;
}

interface DurationRecord {
  values: number[];
  provided: boolean[];
  negative: boolean;
}

interface DurationPart {
  type: string;
  value: string;
  unit?: string;
}

const slots = new SafeWeakMap<object, Slots>();

export let DurationFormatPrototype: object = {};

function unwrap(thisValue: unknown, method: string): Slots {
  if (thisValue !== null && (typeof thisValue === 'object' || typeof thisValue === 'function')) {
    const found = slots.get(thisValue as object);
    if (found !== undefined) return found;
  }
  throw new TypeError(`Method Intl.DurationFormat.prototype.${method} called on incompatible receiver #<Object>`);
}

function unitStyleOf(s: Slots, unit: UnitName): string {
  if (unit === 'years') return s.years;
  if (unit === 'months') return s.months;
  if (unit === 'weeks') return s.weeks;
  if (unit === 'days') return s.days;
  if (unit === 'hours') return s.hours;
  if (unit === 'minutes') return s.minutes;
  if (unit === 'seconds') return s.seconds;
  if (unit === 'milliseconds') return s.milliseconds;
  if (unit === 'microseconds') return s.microseconds;
  return s.nanoseconds;
}

function unitDisplayOf(s: Slots, unit: UnitName): string {
  if (unit === 'years') return s.yearsDisplay;
  if (unit === 'months') return s.monthsDisplay;
  if (unit === 'weeks') return s.weeksDisplay;
  if (unit === 'days') return s.daysDisplay;
  if (unit === 'hours') return s.hoursDisplay;
  if (unit === 'minutes') return s.minutesDisplay;
  if (unit === 'seconds') return s.secondsDisplay;
  if (unit === 'milliseconds') return s.millisecondsDisplay;
  if (unit === 'microseconds') return s.microsecondsDisplay;
  return s.nanosecondsDisplay;
}

function isDigitalStyle(style: string): boolean {
  return style === 'numeric' || style === '2-digit';
}

function allowedStyles(unit: UnitName): string[] {
  if (unit === 'years' || unit === 'months' || unit === 'weeks' || unit === 'days') {
    return ['long', 'short', 'narrow'];
  }
  if (unit === 'hours' || unit === 'minutes' || unit === 'seconds') {
    return ['long', 'short', 'narrow', 'numeric', '2-digit'];
  }
  return ['long', 'short', 'narrow', 'numeric'];
}

function digitalDefault(unit: UnitName): string {
  if (unit === 'years' || unit === 'months' || unit === 'weeks' || unit === 'days') return 'short';
  return 'numeric';
}

function isTimeUnit(unit: UnitName): boolean {
  return unit !== 'years' && unit !== 'months' && unit !== 'weeks' && unit !== 'days';
}

function readFractionalDigits(options: object): number | undefined {
  const raw = ReflectGet(options, 'fractionalDigits');
  if (raw === undefined) return undefined;
  // Node rejects null; ToNumber(null) is 0, which would otherwise sit inside 0..9.
  if (raw === null) throw new RangeError('fractionalDigits value is out of range.');
  const value = toNumberOption(raw);
  if (value !== value || value < 0 || value > 9) {
    throw new RangeError('fractionalDigits value is out of range.');
  }
  return MathFloor(value);
}

export function initializeDurationFormat(locales: unknown, options: unknown): Slots {
  const requested = canonicalizeLocaleList(locales);
  const locale = resolveLocale(requested);
  let opts: object;
  if (options === undefined) opts = ObjectCreate(null) as object;
  else opts = toObject(options, 'invalid_argument');

  getStringOption(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit', 'DurationFormat');
  const numberingRaw = ReflectGet(opts, 'numberingSystem');
  let numberingSystem = 'latn';
  if (numberingRaw !== undefined) {
    numberingSystem = toStringOption(numberingRaw);
    if (!unicodeTypeOk(numberingSystem)) throw new RangeError('Invalid numberingSystem : ' + numberingSystem);
    numberingSystem = StringPrototypeToLowerCase(numberingSystem);
  }
  const style = getStringOption(opts, 'style', ['long', 'short', 'narrow', 'digital'], 'short', 'DurationFormat') as string;

  const resolved: Record<string, string> = {};
  let prevDigital = false;
  let prevFractional = false;
  for (let i = 0; i < UNITS_ORDER.length; i++) {
    const unit = UNITS_ORDER[i];
    const raw = getStringOption(opts, unit, allowedStyles(unit), undefined, 'DurationFormat');
    const clock = unit === 'hours' || unit === 'minutes' || unit === 'seconds';
    const subsecond = isTimeUnit(unit) && !clock;
    let unitStyle: string;
    // A style that was asked for is always shown, unless the next option says otherwise.
    let displayDefault = 'always';
    if (raw !== undefined) {
      unitStyle = raw;
    } else if (style === 'digital') {
      unitStyle = digitalDefault(unit);
      if (!clock) displayDefault = 'auto';
    } else if (prevDigital) {
      unitStyle = digitalDefault(unit);
      if (unit !== 'minutes' && unit !== 'seconds') displayDefault = 'auto';
    } else {
      unitStyle = style;
      displayDefault = 'auto';
    }
    // A numeric unit below the second is a fraction of the one before it.
    const fractional = subsecond && unitStyle === 'numeric';
    if (fractional) displayDefault = 'auto';
    const display = getStringOption(opts, unit + 'Display', ['auto', 'always'], displayDefault, 'DurationFormat') as string;
    if ((display === 'always' && fractional) || (prevFractional && !fractional) ||
      (prevDigital && !isDigitalStyle(unitStyle))) {
      throw new RangeError('Invalid object : #<Object>');
    }
    // Minutes and seconds that follow a colon have two digits.
    if (prevDigital && unitStyle === 'numeric' && (unit === 'minutes' || unit === 'seconds')) unitStyle = '2-digit';
    if (isDigitalStyle(unitStyle)) prevDigital = true;
    if (fractional) prevFractional = true;
    resolved[unit] = unitStyle;
    resolved[unit + 'Display'] = display;
  }
  const fractionalDigits = readFractionalDigits(opts);

  return {
    numbers: [],
    locale,
    numberingSystem,
    style,
    years: resolved.years,
    yearsDisplay: resolved.yearsDisplay,
    months: resolved.months,
    monthsDisplay: resolved.monthsDisplay,
    weeks: resolved.weeks,
    weeksDisplay: resolved.weeksDisplay,
    days: resolved.days,
    daysDisplay: resolved.daysDisplay,
    hours: resolved.hours,
    hoursDisplay: resolved.hoursDisplay,
    minutes: resolved.minutes,
    minutesDisplay: resolved.minutesDisplay,
    seconds: resolved.seconds,
    secondsDisplay: resolved.secondsDisplay,
    milliseconds: resolved.milliseconds,
    millisecondsDisplay: resolved.millisecondsDisplay,
    microseconds: resolved.microseconds,
    microsecondsDisplay: resolved.microsecondsDisplay,
    nanoseconds: resolved.nanoseconds,
    nanosecondsDisplay: resolved.nanosecondsDisplay,
    fractionalDigits,
  };
}

function emptyRecord(): DurationRecord {
  return {
    values: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    provided: [false, false, false, false, false, false, false, false, false, false],
    negative: false,
  };
}

function acceptField(record: DurationRecord, index: number, value: number): void {
  if (!NumberIsFinite(value) || !NumberIsInteger(value)) {
    throw new RangeError('Temporal error: Expected finite integer.');
  }
  if (record.provided[index] && record.values[index] !== 0 && value !== 0 && (record.values[index] < 0) !== (value < 0)) {
    throw new RangeError('Temporal error: Duration was not valid.');
  }
  record.provided[index] = true;
  record.values[index] = record.values[index] + value;
  if (value !== 0) {
    const sign = value < 0;
    for (let i = 0; i < record.values.length; i++) {
      if (i !== index && record.provided[i] && record.values[i] !== 0 && (record.values[i] < 0) !== sign) {
        throw new RangeError('Temporal error: Duration was not valid.');
      }
    }
    record.negative = sign;
  }
}

function isDigit(c: string): boolean {
  return c >= '0' && c <= '9';
}

function digitValue(c: string): number {
  if (c === '0') return 0;
  if (c === '1') return 1;
  if (c === '2') return 2;
  if (c === '3') return 3;
  if (c === '4') return 4;
  if (c === '5') return 5;
  if (c === '6') return 6;
  if (c === '7') return 7;
  if (c === '8') return 8;
  return 9;
}

function parseDurationBody(text: string): DurationRecord {
  const record = emptyRecord();
  let i = 0;
  let sign = 1;
  if (text.length === 0) throw new RangeError('Temporal error: Parsing ended abruptly.');
  const first = char(text, 0);
  if (first === '+' || first === '-') {
    if (first === '-') sign = -1;
    i = 1;
    if (i >= text.length) throw new RangeError('Temporal error: Parsing ended abruptly.');
  }
  if (char(text, i) !== 'P') throw new RangeError('Temporal error: Invalid duration designator.');
  i++;
  if (i >= text.length) throw new RangeError('Temporal error: Invalid duration designator.');

  let inTime = false;
  let saw = false;
  let fractionUsed = false;
  let dateRank = 0;
  let timeRank = 0;
  const dateRankOf: Record<string, number> = { Y: 1, M: 2, W: 3, D: 4 };
  const timeRankOf: Record<string, number> = { H: 1, M: 2, S: 3 };
  const dateIndex: Record<string, number> = { Y: 0, M: 1, W: 2, D: 3 };
  const timeIndex: Record<string, number> = { H: 4, M: 5, S: 6 };

  while (i < text.length) {
    if (char(text, i) === 'T') {
      if (inTime || fractionUsed) throw new RangeError('Temporal error: Invalid duration designator.');
      inTime = true;
      i++;
      if (i >= text.length) throw new RangeError('Temporal error: Parsing ended abruptly.');
      continue;
    }
    if (fractionUsed) throw new RangeError('Temporal error: Invalid duration designator.');
    if (!isDigit(char(text, i))) throw new RangeError('Temporal error: Invalid duration designator.');
    let whole = 0;
    while (i < text.length && isDigit(char(text, i))) {
      whole = whole * 10 + digitValue(char(text, i));
      i++;
    }
    let frac = '';
    if (i < text.length && (char(text, i) === '.' || char(text, i) === ',')) {
      i++;
      if (i >= text.length || !isDigit(char(text, i))) throw new RangeError('Temporal error: Parsing ended abruptly.');
      while (i < text.length && isDigit(char(text, i))) {
        frac += char(text, i);
        i++;
      }
      fractionUsed = true;
    }
    if (i >= text.length) throw new RangeError('Temporal error: Parsing ended abruptly.');
    const designator = char(text, i);
    i++;
    if (!inTime) {
      const rank = dateRankOf[designator];
      if (rank === undefined || rank <= dateRank) throw new RangeError('Temporal error: Invalid duration designator.');
      if (frac !== '') throw new RangeError('Temporal error: Invalid duration designator.');
      dateRank = rank;
      acceptField(record, dateIndex[designator], sign * whole);
      saw = true;
    } else {
      const rank = timeRankOf[designator];
      if (rank === undefined || rank <= timeRank) throw new RangeError('Temporal error: Invalid duration designator.');
      timeRank = rank;
      if (frac === '') acceptField(record, timeIndex[designator], sign * whole);
      else applyFraction(record, designator, whole, frac, sign);
      saw = true;
    }
  }
  if (!saw) throw new RangeError('Temporal error: Invalid duration designator.');
  return record;
}

function applyFraction(record: DurationRecord, designator: string, whole: number, frac: string, sign: number): void {
  let nanos = 0;
  let scale = 100000000;
  const limit = frac.length < 9 ? frac.length : 9;
  for (let i = 0; i < limit; i++) {
    nanos += digitValue(char(frac, i)) * scale;
    scale = scale / 10;
  }
  for (let i = 9; i < frac.length; i++) {
    if (digitValue(char(frac, i)) !== 0) throw new RangeError('Temporal error: Expected finite integer.');
  }
  let totalNs = 0;
  if (designator === 'S') totalNs = whole * 1000000000 + nanos;
  else if (designator === 'M') totalNs = (whole * 60 * 1000000000) + (nanos * 60);
  else totalNs = (whole * 3600 * 1000000000) + (nanos * 3600);
  if (!NumberIsFinite(totalNs) || !NumberIsInteger(totalNs)) {
    throw new RangeError('Temporal error: Expected finite integer.');
  }

  const hours = MathFloor(totalNs / 3600000000000);
  totalNs -= hours * 3600000000000;
  const minutes = MathFloor(totalNs / 60000000000);
  totalNs -= minutes * 60000000000;
  const seconds = MathFloor(totalNs / 1000000000);
  totalNs -= seconds * 1000000000;
  const milliseconds = MathFloor(totalNs / 1000000);
  totalNs -= milliseconds * 1000000;
  const microseconds = MathFloor(totalNs / 1000);
  const nanoseconds = totalNs - microseconds * 1000;

  if (designator === 'H') {
    acceptField(record, 4, sign * hours);
    if (minutes !== 0) acceptField(record, 5, sign * minutes);
    if (seconds !== 0) acceptField(record, 6, sign * seconds);
  } else if (designator === 'M') {
    acceptField(record, 5, sign * minutes);
    if (seconds !== 0) acceptField(record, 6, sign * seconds);
  } else {
    acceptField(record, 6, sign * seconds);
  }
  if (milliseconds !== 0) acceptField(record, 7, sign * milliseconds);
  if (microseconds !== 0) acceptField(record, 8, sign * microseconds);
  if (nanoseconds !== 0) acceptField(record, 9, sign * nanoseconds);
}

// The limits of a Temporal duration: years, months and weeks below 2^32, and the rest
// below 2^53 seconds in all.
const NANOS_PER_UNIT = [86400000000000, 3600000000000, 60000000000, 1000000000, 1000000, 1000, 1];

function checkRange(record: DurationRecord, calendarMessage: string): DurationRecord {
  for (let i = 0; i < 3; i++) {
    const value = record.values[i];
    if (value >= 4294967296 || value <= -4294967296) throw new RangeError(calendarMessage);
  }
  let nanos = BigInt(0);
  for (let i = 0; i < NANOS_PER_UNIT.length; i++) {
    const value = record.values[i + 3];
    nanos += BigInt(value < 0 ? -value : value) * BigInt(NANOS_PER_UNIT[i]);
  }
  if (nanos >= BigInt(9007199254740992) * BigInt(1000000000)) {
    throw new RangeError('Temporal error: Duration was not valid.');
  }
  return record;
}

function toDurationRecord(value: unknown): DurationRecord {
  if (typeof value === 'string') {
    return checkRange(parseDurationBody(value), 'Temporal error: Provided Duration field value exceeds supported range.');
  }
  if (value === null || value === undefined || (typeof value !== 'object' && typeof value !== 'function')) {
    throw new TypeError('Temporal error: Duration argument must be Duration or string.');
  }
  const object = value as object;
  const record = emptyRecord();
  let seen = false;
  for (let i = 0; i < UNITS_ORDER.length; i++) {
    const raw = ReflectGet(object, UNITS_ORDER[i]);
    if (raw === undefined) continue;
    seen = true;
    acceptField(record, i, toNumberOption(raw));
  }
  if (!seen) throw new TypeError('Temporal error: Did not provide any valid Duration fields.');
  return checkRange(record, 'Temporal error: Duration was not valid.');
}

// What a unit that takes in the smaller ones is worth: seconds (or milliseconds, or
// microseconds) with everything below as its exact decimal fraction.
function withFraction(record: DurationRecord, index: number): { text: string; zero: boolean } {
  let total = BigInt(0);
  let scale = BigInt(1);
  for (let i = index; i < UNITS_ORDER.length; i++) {
    const value = record.values[i];
    total = total * BigInt(1000) + BigInt(value < 0 ? -value : value);
    if (i > index) scale *= BigInt(1000);
  }
  let fraction = '' + (total % scale);
  const digits = (UNITS_ORDER.length - 1 - index) * 3;
  while (fraction.length < digits) fraction = '0' + fraction;
  return {
    text: (record.negative ? '-' : '') + (total / scale) + '.' + fraction,
    zero: total === BigInt(0),
  };
}

// Whether the minutes are written though zero: between hours and seconds that are.
function minutesRequired(s: Slots, record: DurationRecord): boolean {
  return s.secondsDisplay === 'always' || record.values[6] !== 0 || record.values[7] !== 0 ||
    record.values[8] !== 0 || record.values[9] !== 0;
}

function numberFormatOf(s: Slots, unit: UnitName, style: string, folds: boolean, signed: boolean): NumberSlots {
  const options: Record<string, unknown> = { __proto__: null, numberingSystem: s.numberingSystem };
  if (folds) {
    options.minimumFractionDigits = s.fractionalDigits ?? 0;
    options.maximumFractionDigits = s.fractionalDigits ?? 9;
    options.roundingMode = 'trunc';
  }
  if (signed) options.signDisplay = 'never';
  if (style === '2-digit') options.minimumIntegerDigits = 2;
  if (isDigitalStyle(style)) {
    options.useGrouping = false;
  } else {
    options.style = 'unit';
    options.unit = SINGULAR[unit];
    options.unitDisplay = style;
  }
  return initializeNumberFormat(s.locale, options);
}

// PartitionDurationFormatPattern: each unit is written by a NumberFormat, the numeric
// ones are joined with colons, and the groups are listed.
// Without `apart` each number is one part.
function formatParts(s: Slots, duration: unknown, apart: boolean): DurationPart[] {
  const record = toDurationRecord(duration);
  const groups: DurationPart[][] = [];
  let separated = false;
  let signed = false;
  for (let i = 0; i < UNITS_ORDER.length; i++) {
    const unit = UNITS_ORDER[i];
    const style = unitStyleOf(s, unit);
    const folds = (unit === 'seconds' || unit === 'milliseconds' || unit === 'microseconds') &&
      unitStyleOf(s, UNITS_ORDER[i + 1]) === 'numeric';
    let value: number | string = record.values[i];
    let zero = value === 0;
    if (folds) {
      let smaller = false;
      for (let j = i + 1; j < UNITS_ORDER.length; j++) if (record.values[j] !== 0) smaller = true;
      if (smaller) {
        const sum = withFraction(record, i);
        value = sum.text;
        zero = sum.zero;
      }
    }
    const required = unit === 'minutes' && separated && minutesRequired(s, record);
    if (!zero || unitDisplayOf(s, unit) !== 'auto' || required) {
      if (!signed && zero && record.negative) value = -0;
      const at = i * 2 + (signed ? 1 : 0);
      const format = s.numbers[at] ?? (s.numbers[at] = numberFormatOf(s, unit, style, folds, signed));
      signed = true;
      // As V8 has it, numeric seconds follow whatever was written after a colon, and
      // numeric minutes do when the hours are numeric, written or not.
      const joined = groups.length > 0 && isDigitalStyle(style) &&
        (unit === 'seconds' || (unit === 'minutes' && isDigitalStyle(s.hours)));
      if (!joined) ArrayPrototypePush(groups, []);
      const group = groups[groups.length - 1];
      if (joined) ArrayPrototypePush(group, { type: 'literal', value: ':' });
      if (apart) {
        const number = formatNumberParts(format, value);
        for (let p = 0; p < number.length; p++) {
          ArrayPrototypePush(group, { type: number[p].type, value: number[p].value, unit: SINGULAR[unit] });
        }
      } else {
        ArrayPrototypePush(group, { type: 'integer', value: formatNumber(format, value) });
      }
      if (isDigitalStyle(style)) separated = true;
    }
    if (folds) break;
  }

  const separator = unitListSeparator(s.style === 'narrow' ? 'narrow' : 'short');
  const parts: DurationPart[] = [];
  for (let i = 0; i < groups.length; i++) {
    if (i > 0) ArrayPrototypePush(parts, { type: 'literal', value: separator });
    for (let p = 0; p < groups[i].length; p++) ArrayPrototypePush(parts, groups[i][p]);
  }
  return parts;
}

function join(parts: DurationPart[]): string {
  let text = '';
  for (let i = 0; i < parts.length; i++) text += parts[i].value;
  return text;
}

export function createDurationFormat(newTarget: Function, locales: unknown, options: unknown): object {
  const protoRaw = ReflectGet(newTarget, 'prototype');
  const proto = protoRaw !== null && (typeof protoRaw === 'object' || typeof protoRaw === 'function')
    ? protoRaw as object
    : DurationFormatPrototype;
  const object = ObjectCreate(proto) as object;
  slots.set(object, initializeDurationFormat(locales, options));
  return object;
}

export function installDurationFormatPrototype(prototype: object, DurationFormat: Function): void {
  DurationFormatPrototype = prototype;
  const methods = {
    resolvedOptions(this: unknown): Record<string, unknown> {
      const s = unwrap(this, 'resolvedOptions');
      const out: Record<string, unknown> = {
        locale: s.locale,
        numberingSystem: s.numberingSystem,
        style: s.style,
        years: s.years,
        yearsDisplay: s.yearsDisplay,
        months: s.months,
        monthsDisplay: s.monthsDisplay,
        weeks: s.weeks,
        weeksDisplay: s.weeksDisplay,
        days: s.days,
        daysDisplay: s.daysDisplay,
        hours: s.hours,
        hoursDisplay: s.hoursDisplay,
        minutes: s.minutes,
        minutesDisplay: s.minutesDisplay,
        seconds: s.seconds,
        secondsDisplay: s.secondsDisplay,
        milliseconds: s.milliseconds,
        millisecondsDisplay: s.millisecondsDisplay,
        microseconds: s.microseconds,
        microsecondsDisplay: s.microsecondsDisplay,
        nanoseconds: s.nanoseconds,
        nanosecondsDisplay: s.nanosecondsDisplay,
      };
      if (s.fractionalDigits !== undefined) out.fractionalDigits = s.fractionalDigits;
      return out;
    },
    format(this: unknown, duration?: unknown): string {
      return join(formatParts(unwrap(this, 'format'), duration, false));
    },
    formatToParts(this: unknown, duration?: unknown): DurationPart[] {
      return formatParts(unwrap(this, 'formatToParts'), duration, true);
    },
  };
  ObjectDefineProperty(prototype, 'constructor', { __proto__: null, value: DurationFormat, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'resolvedOptions', { __proto__: null, value: methods.resolvedOptions, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'format', { __proto__: null, value: methods.format, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'formatToParts', { __proto__: null, value: methods.formatToParts, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, SymbolToStringTag, { __proto__: null, value: 'Intl.DurationFormat', writable: false, enumerable: false, configurable: true });
}

export function supportedDurationLocalesOf(locales: unknown, options: unknown): string[] {
  return supportedLocalesOfShared(locales, options, 'DurationFormat');
}
