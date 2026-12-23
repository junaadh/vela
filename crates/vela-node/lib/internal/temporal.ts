// Temporal: the classes, and reading what they are given in the order the specification
// says. The values and the arithmetic are Rust's (src/temporal.rs); its errors, and the
// texts of those thrown here, are V8's.

import * as host from 'vela:node/temporal';
import { receiverText, toNumberOption, toPrimitive, toStringOption } from 'node:internal/intl/common';

const {
  BigInt,
  DatePrototypeGetTime,
  MathFloor,
  MathTrunc,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectGetOwnPropertyDescriptor,
  RangeError,
  ReflectOwnKeys,
  String,
  SymbolToStringTag,
  TypeError,
} = primordials;

// The classes' numbers: src/temporal.rs has the same.
const DATE = 1;
const TIME = 2;
const DATE_TIME = 3;
const ZONED = 4;
const DURATION = 5;
const INSTANT = 6;
const YEAR_MONTH = 7;
const MONTH_DAY = 8;

type Table = Record<string, number | null | undefined>;
type PropBag = Record<string, unknown>;

// Those of a value's properties.
const PROPERTIES: Table = {
  __proto__: null,
  era: 0, eraYear: 1, year: 2, month: 3, monthCode: 4, day: 5, dayOfWeek: 6, dayOfYear: 7, weekOfYear: 8,
  yearOfWeek: 9, daysInWeek: 10, daysInMonth: 11, daysInYear: 12, monthsInYear: 13, inLeapYear: 14, calendarId: 15,
  hour: 16, minute: 17, second: 18, millisecond: 19, microsecond: 20, nanosecond: 21,
  epochMilliseconds: 22, epochNanoseconds: 23, offset: 24, offsetNanoseconds: 25, hoursInDay: 26, timeZoneId: 27,
};
const CALENDAR_ID = 15;
const TIME_ZONE_ID = 27;

// The places of a bag's numbers in what the host reads; NaN is a field left out.
const YEAR = 0;
const MONTH = 1;
const DAY = 2;
const ERA_YEAR = 3;
const HOUR = 4;
const MINUTE = 5;
const SECOND = 6;
const MILLISECOND = 7;
const MICROSECOND = 8;
const NANOSECOND = 9;
const OVERFLOW = 10;
const DISAMBIGUATION = 11;
const OFFSET = 12;
const FIELDS = 13;

// Units by either name.
const UNITS: Table = {
  __proto__: null, auto: 0,
  nanosecond: 1, nanoseconds: 1, microsecond: 2, microseconds: 2, millisecond: 3, milliseconds: 3, second: 4,
  seconds: 4, minute: 5, minutes: 5, hour: 6, hours: 6, day: 7, days: 7, week: 8, weeks: 8, month: 9, months: 9,
  year: 10, years: 10,
};
const AUTO = 0;
const HOURS = 6;
const DAYS = 7;
const NONE = -1;
const ROUNDING_MODES: Table = {
  __proto__: null,
  ceil: 0, floor: 1, expand: 2, trunc: 3, halfCeil: 4, halfFloor: 5, halfExpand: 6, halfTrunc: 7, halfEven: 8,
};
const TRUNC = 3;
const HALF_EXPAND = 6;
const OVERFLOWS: Table = { __proto__: null, constrain: 0, reject: 1 };
const DISAMBIGUATIONS: Table = { __proto__: null, compatible: 0, earlier: 1, later: 2, reject: 3 };
const OFFSETS: Table = { __proto__: null, use: 0, prefer: 1, ignore: 2, reject: 3 };
const PREFER = 1;
const REJECT = 3;
const CALENDAR_NAMES: Table = { __proto__: null, auto: 0, always: 1, never: 2, critical: 3 };
const OFFSETS_SHOWN: Table = { __proto__: null, auto: 0, never: 1 };
const ZONES_SHOWN: Table = { __proto__: null, auto: 0, never: 1, critical: 2 };
const DIRECTIONS: Table = { __proto__: null, next: 0, previous: 1 };

function refuseType(message: string): TypeError {
  return new TypeError('Temporal error: ' + message);
}

function refuseRange(message: string): RangeError {
  return new RangeError('Temporal error: ' + message);
}

function isObject(value: unknown): value is object {
  return (typeof value === 'object' && value !== null) || typeof value === 'function';
}

// Conversions of what fields are given.

function toInteger(value: unknown): number {
  const number = typeof value === 'number' ? value : toNumberOption(value);
  if (number - number !== 0) throw refuseRange('Expected finite integer.');
  return MathTrunc(number);
}

function toPositive(value: unknown): number {
  const number = toInteger(value);
  if (number <= 0) throw refuseRange('Expected positive integer.');
  return number;
}

function toWhole(value: unknown): number {
  const number = typeof value === 'number' ? value : toNumberOption(value);
  if (number - number !== 0 || MathTrunc(number) !== number) throw refuseRange('Expected finite integer.');
  return number;
}

function toMonthCode(value: unknown): string {
  const code = isObject(value) ? toPrimitive(value, false) : value;
  if (typeof code !== 'string') throw refuseType('Month code out of range.');
  host.checkMonthCode(code);
  return code;
}

function toOffset(value: unknown): string {
  const offset = isObject(value) ? toPrimitive(value, false) : value;
  if (typeof offset !== 'string') throw refuseType('Offset must be string.');
  host.checkOffset(offset);
  return offset;
}

/** ToBigInt, which takes no number. */
function epochOf(value: unknown): bigint {
  const epoch = isObject(value) ? toPrimitive(value, true) : value;
  if (typeof epoch === 'bigint') return epoch;
  if (typeof epoch === 'string' || typeof epoch === 'boolean') return BigInt(epoch);
  throw new TypeError(`Cannot convert ${String(epoch)} to a BigInt`);
}

function calendarOf(value: object, kind: number): string | undefined {
  return kind === DATE || kind === DATE_TIME || kind === ZONED || kind === YEAR_MONTH || kind === MONTH_DAY
    ? host.get(value, kind, CALENDAR_ID) as string
    : undefined;
}

function toCalendar(value: unknown): string {
  if (isObject(value)) {
    const own = calendarOf(value, host.kind(value));
    if (own !== undefined) return own;
  }
  if (typeof value !== 'string') throw refuseType('Calendar must be string or calendared Temporal object.');
  return host.calendar(value, false);
}

// A constructor takes a calendar's id alone.
function calendarArgument(value: unknown): string | undefined {
  if (value === undefined) return undefined;
  if (typeof value !== 'string') throw refuseType('Calendar must be string.');
  return host.calendar(value, true);
}

function toTimeZone(value: unknown): string {
  if (isObject(value) && host.kind(value) === ZONED) return host.get(value, ZONED, TIME_ZONE_ID) as string;
  if (typeof value !== 'string') throw refuseType('Time zone must be string or ZonedDateTime object.');
  return host.timeZone(value, false);
}

// Options.

function optionsOf(options: unknown): object {
  if (options === undefined) return ObjectCreate(null) as object;
  if (!isObject(options)) throw new TypeError('invalid_argument');
  return options;
}

/** The number in `table` of option `name`; `absent` is what it is when not given, which with none it must be. */
function choose(options: object, name: string, table: Table, absent: number | undefined, method: string): number {
  const raw = (options as PropBag)[name];
  if (raw === undefined && absent !== undefined) return absent;
  const text = toStringOption(raw);
  const found = table[text];
  if (typeof found !== 'number') throw new RangeError(`Value ${text} out of range for Temporal.${method} options property ${name}`);
  return found;
}

/** A unit that must be given, where `absent` is undefined, and may not be left to the method. */
function unitOf(options: object, name: string, absent: number | undefined, method: string): number {
  const unit = choose(options, name, UNITS, absent, method);
  if (unit === AUTO) throw refuseRange('Auto unit not allowed here');
  return unit;
}

/** Refuses a unit that a time cannot be written to, once every option was read. */
function checkTextUnit(unit: number): void {
  if (unit >= DAYS) throw refuseRange('Found date unit, expect time unit');
}

function overflowOf(options: unknown, method: string): number {
  return options === undefined ? 0 : choose(optionsOf(options), 'overflow', OVERFLOWS, 0, method);
}

function incrementOf(options: object): number {
  const raw = (options as PropBag).roundingIncrement;
  if (raw === undefined) return 1;
  const value = toInteger(raw);
  if (value < 1 || value > 1e9) throw refuseRange('Integer out of range.');
  return value;
}

/** How many digits of a second to write: -1 is as many as there are. */
function digitsOf(options: object): number {
  const raw = (options as PropBag).fractionalSecondDigits;
  if (raw === undefined) return -1;
  if (typeof raw !== 'number') {
    if (toStringOption(raw) !== 'auto') throw new RangeError('fractionalSecondDigits value is out of range.');
    return -1;
  }
  const digits = MathFloor(raw);
  if (!(digits >= 0 && digits <= 9)) throw new RangeError('fractionalSecondDigits value is out of range.');
  return digits;
}

/** What `round` and `total` were given: a unit alone is an object with it. */
function unitOptions(value: unknown, name: string): object {
  if (value === undefined) {
    throw refuseType(name === 'unit' ? 'Must specify a totalOf parameter' : 'Must specify a roundTo parameter.');
  }
  if (typeof value === 'string') return { __proto__: null, [name]: value } as object;
  return optionsOf(value);
}

// Property bags.

class Bag {
  numbers: number[] = [NaN, NaN, NaN, NaN, NaN, NaN, NaN, NaN, NaN, NaN, 0, 0, 0];
  monthCode: string | undefined = undefined;
  era: string | undefined = undefined;
  offset: string | undefined = undefined;
  timeZone: string | undefined = undefined;
  calendar: string | undefined = undefined;
  /** Whether a field was given. */
  any = false;

  field(value: unknown, at: number, convert: (value: unknown) => number): void {
    if (value === undefined) return;
    this.numbers[at] = convert(value);
    this.any = true;
  }

  // Those of a date, a time and a zoned time are read as one, by name.

  dayAndEra(source: PropBag, day: boolean): void {
    if (day) this.field(source.day, DAY, toPositive);
    const calendar = this.calendar;
    if (calendar === undefined || calendar === 'iso8601' || calendar === 'chinese' || calendar === 'dangi') return;
    const era = source.era;
    if (era !== undefined) {
      this.era = toStringOption(era);
      this.any = true;
    }
    this.field(source.eraYear, ERA_YEAR, toInteger);
  }

  hourToMinute(source: PropBag): void {
    this.field(source.hour, HOUR, toInteger);
    this.field(source.microsecond, MICROSECOND, toInteger);
    this.field(source.millisecond, MILLISECOND, toInteger);
    this.field(source.minute, MINUTE, toInteger);
  }

  months(source: PropBag): void {
    this.field(source.month, MONTH, toPositive);
    const code = source.monthCode;
    if (code !== undefined) {
      this.monthCode = toMonthCode(code);
      this.any = true;
    }
  }

  offsetOf(source: PropBag): void {
    const offset = source.offset;
    if (offset !== undefined) {
      this.offset = toOffset(offset);
      this.any = true;
    }
  }

  zone(source: PropBag): void {
    const zone = source.timeZone;
    if (zone !== undefined) this.timeZone = toTimeZone(zone);
  }

  /** The fields of a value of class `kind`, or for a partial one all but its time zone. */
  read(source: object, kind: number, partial: boolean): void {
    const bag = source as PropBag;
    const timed = kind === DATE_TIME || kind === ZONED;
    this.dayAndEra(bag, kind !== YEAR_MONTH);
    if (timed) this.hourToMinute(bag);
    this.months(bag);
    if (timed) this.field(bag.nanosecond, NANOSECOND, toInteger);
    if (kind === ZONED) this.offsetOf(bag);
    if (timed) this.field(bag.second, SECOND, toInteger);
    if (kind === ZONED && !partial) this.zone(bag);
    this.field(bag.year, YEAR, toInteger);
  }

  time(source: object): void {
    const bag = source as PropBag;
    this.hourToMinute(bag);
    this.field(bag.nanosecond, NANOSECOND, toInteger);
    this.field(bag.second, SECOND, toInteger);
    if (!this.any) throw refuseType('Must specify at least one time field.');
  }

  make(kind: number): object {
    return host.fromFields(kind, this.numbers, this.monthCode, this.era, this.calendar, this.offset, this.timeZone);
  }

  change(value: object): object {
    return host.with(value, this.numbers, this.monthCode, this.era, this.offset);
  }
}

function bagOf(source: object, kind: number, of: number, calendarRead?: unknown): Bag {
  const bag = new Bag();
  const own = calendarOf(source, of);
  if (own !== undefined) bag.calendar = own;
  else {
    const calendar = calendarRead !== undefined ? calendarRead : (source as PropBag).calendar;
    if (calendar !== undefined) bag.calendar = toCalendar(calendar);
  }
  bag.read(source, kind, false);
  return bag;
}

/** The fields given to a `with`, which are not a value's, nor say a calendar or a time zone. */
function changes(value: object, kind: number, fields: unknown): Bag {
  if (!isObject(fields)) throw refuseType('Argument to with() must contain some date/time fields.');
  const other = host.kind(fields);
  if ((other !== 0 && other !== DURATION && other !== INSTANT) ||
      (fields as PropBag).calendar !== undefined || (fields as PropBag).timeZone !== undefined) {
    throw refuseType('Argument to with() must contain some date/time fields.');
  }
  const bag = new Bag();
  if (kind === TIME) bag.time(fields);
  else {
    bag.calendar = calendarOf(value, kind);
    bag.read(fields, kind, true);
    if (!bag.any) throw refuseType('Must specify at least one calendar field.');
  }
  return bag;
}

// What each class's `from` takes. With no `method` there are no options to read.

const ARGUMENTS = ['', 'Date', '', 'DateTime', '', '', '', 'YearMonth', 'MonthDay'];

function toPlain(kind: number, item: unknown, options?: unknown, method = ''): object {
  if (isObject(item)) {
    const of = host.kind(item);
    if (of === kind || (of === ZONED && kind <= DATE_TIME) || (of === DATE_TIME && kind === DATE) ||
        (of === DATE && kind === DATE_TIME)) {
      if (method === '') return of === kind ? item : host.convert(item, kind);
      overflowOf(options, method);
      return host.convert(item, kind);
    }
    if (of === 0 && kind === DATE) {
      const bag = item as PropBag;
      const cal = bag.calendar;
      if (cal === undefined) {
        const d = bag.day;
        const day = typeof d === 'number' && (d | 0) === d && d > 0 ? d : d === undefined ? NaN : toPositive(d);
        const m = bag.month;
        const month = typeof m === 'number' && (m | 0) === m && m > 0 ? m : m === undefined ? NaN : toPositive(m);
        const mc = bag.monthCode;
        const monthCode = mc === undefined ? undefined : toMonthCode(mc);
        const y = bag.year;
        const year = typeof y === 'number' && (y | 0) === y ? y : y === undefined ? NaN : toInteger(y);
        const over = method === '' || options === undefined ? 0 : overflowOf(options, method);
        return host.fromDate(year, month, day, monthCode, over);
      }
      const bagObj = bagOf(item, kind, of, cal);
      if (method !== '') bagObj.numbers[OVERFLOW] = overflowOf(options, method);
      return bagObj.make(kind);
    }
    const bag = bagOf(item, kind, of);
    if (method !== '') bag.numbers[OVERFLOW] = overflowOf(options, method);
    return bag.make(kind);
  }
  if (typeof item !== 'string') throw refuseType(ARGUMENTS[kind] + ' argument must be object or string.');
  const value = host.parse(kind, item, 0, REJECT);
  if (method !== '') overflowOf(options, method);
  return value;
}

function toTime(item: unknown, options?: unknown, method = ''): object {
  if (isObject(item)) {
    const of = host.kind(item);
    if (of === TIME || of === DATE_TIME || of === ZONED) {
      if (of === TIME && method === '') return item;
      if (method !== '') overflowOf(options, method);
      return host.convert(item, TIME);
    }
    const bag = new Bag();
    bag.time(item);
    if (method !== '') bag.numbers[OVERFLOW] = overflowOf(options, method);
    return bag.make(TIME);
  }
  if (typeof item !== 'string') throw refuseType('Time-like argument must be object or string');
  const value = host.parse(TIME, item, 0, REJECT);
  if (method !== '') overflowOf(options, method);
  return value;
}

function toZoned(item: unknown, options?: unknown, method = ''): object {
  if (isObject(item)) {
    const of = host.kind(item);
    if (of === ZONED) {
      if (method === '') return item;
      zonedOptions(options, REJECT, method);
      return host.convert(item, ZONED);
    }
    const bag = bagOf(item, ZONED, of);
    if (bag.timeZone === undefined) throw refuseType('Must specify time zone.');
    zonedOptions(method === '' ? undefined : options, REJECT, method, bag.numbers);
    return bag.make(ZONED);
  }
  if (typeof item !== 'string') throw refuseType('ZonedDateTime argument must be object or string.');
  if (method === '' || options === undefined) return host.parse(ZONED, item, 0, REJECT);
  // Text that is wrong is refused before an option is read.
  host.parse(ZONED, item, 0, OFFSETS.ignore as number);
  const chosen = zonedOptions(options, REJECT, method);
  return host.parse(ZONED, item, chosen[DISAMBIGUATION], chosen[OFFSET]);
}

function zonedOptions(
  options: unknown,
  offset: number,
  method: string,
  into: number[] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
): number[] {
  if (options === undefined) {
    into[OFFSET] = offset;
    return into;
  }
  const read = optionsOf(options);
  into[DISAMBIGUATION] = choose(read, 'disambiguation', DISAMBIGUATIONS, 0, method);
  into[OFFSET] = choose(read, 'offset', OFFSETS, offset, method);
  into[OVERFLOW] = choose(read, 'overflow', OVERFLOWS, 0, method);
  return into;
}

function toInstant(item: unknown): object {
  let text = item;
  if (isObject(item)) {
    const of = host.kind(item);
    if (of === INSTANT) return item;
    if (of === ZONED) return host.convert(item, INSTANT);
    text = toPrimitive(item, false);
  }
  if (typeof text !== 'string') throw refuseType('Instant argument must be Instant or string.');
  return host.parse(INSTANT, text, 0, REJECT);
}

/** The numbers of a duration, those not given being what they are in `base`, or 0. */
function durationNumbers(item: object, base: object | undefined): number[] {
  const bag = item as PropBag;
  let any = false;
  let v: unknown;
  // Exact ToTemporalPartialDurationRecord alphabetical property read order.
  v = bag.days;
  const days = v !== undefined ? (any = true, toWhole(v)) : base !== undefined ? host.get(base, DURATION, 3) as number : 0;
  v = bag.hours;
  const hours = v !== undefined ? (any = true, toWhole(v)) : base !== undefined ? host.get(base, DURATION, 4) as number : 0;
  v = bag.microseconds;
  const microseconds = v !== undefined ? (any = true, toWhole(v)) : base !== undefined ? host.get(base, DURATION, 8) as number : 0;
  v = bag.milliseconds;
  const milliseconds = v !== undefined ? (any = true, toWhole(v)) : base !== undefined ? host.get(base, DURATION, 7) as number : 0;
  v = bag.minutes;
  const minutes = v !== undefined ? (any = true, toWhole(v)) : base !== undefined ? host.get(base, DURATION, 5) as number : 0;
  v = bag.months;
  const months = v !== undefined ? (any = true, toWhole(v)) : base !== undefined ? host.get(base, DURATION, 1) as number : 0;
  v = bag.nanoseconds;
  const nanoseconds = v !== undefined ? (any = true, toWhole(v)) : base !== undefined ? host.get(base, DURATION, 9) as number : 0;
  v = bag.seconds;
  const seconds = v !== undefined ? (any = true, toWhole(v)) : base !== undefined ? host.get(base, DURATION, 6) as number : 0;
  v = bag.weeks;
  const weeks = v !== undefined ? (any = true, toWhole(v)) : base !== undefined ? host.get(base, DURATION, 2) as number : 0;
  v = bag.years;
  const years = v !== undefined ? (any = true, toWhole(v)) : base !== undefined ? host.get(base, DURATION, 0) as number : 0;
  if (!any) throw refuseType('Did not provide any valid Duration fields.');
  return [years, months, weeks, days, hours, minutes, seconds, milliseconds, microseconds, nanoseconds];
}

function toDuration(item: unknown): object {
  if (isObject(item)) {
    if (host.kind(item) === DURATION) return item;
    return host.fromFields(DURATION, durationNumbers(item, undefined));
  }
  if (typeof item !== 'string') throw refuseType('Duration argument must be Duration or string.');
  return host.parse(DURATION, item, 0, REJECT);
}

function relativeTo(options: object): object | undefined {
  const value = (options as PropBag).relativeTo;
  if (value === undefined) return undefined;
  if (isObject(value)) {
    const of = host.kind(value);
    if (of === DATE || of === ZONED) return value;
    if (of === DATE_TIME) return host.convert(value, DATE);
    const bag = bagOf(value, ZONED, of);
    bag.numbers[OFFSET] = REJECT;
    return bag.make(bag.timeZone === undefined ? DATE : ZONED);
  }
  if (typeof value !== 'string') throw refuseType('relativeTo must be object or string.');
  return host.relativeTo(value);
}

// What several classes do alike.

function difference(value: object, other: object, options: unknown, since: boolean, method: string): object {
  if (options === undefined) return host.difference(value, other, since, NONE, NONE, 1, TRUNC);
  const read = optionsOf(options);
  const largest = choose(read, 'largestUnit', UNITS, NONE, method);
  const increment = incrementOf(read);
  const mode = choose(read, 'roundingMode', ROUNDING_MODES, TRUNC, method);
  const smallest = choose(read, 'smallestUnit', UNITS, NONE, method);
  return host.difference(value, other, since, largest, smallest, increment, mode);
}

function sameCalendar(value: object, other: object): object {
  if (!host.sameCalendars(value, other)) throw new RangeError('Mismatched calendars.');
  return other;
}

function round(value: object, to: unknown, method: string): object {
  const options = unitOptions(to, 'smallestUnit');
  const increment = incrementOf(options);
  const mode = choose(options, 'roundingMode', ROUNDING_MODES, HALF_EXPAND, method);
  return host.round(value, unitOf(options, 'smallestUnit', undefined, method), increment, mode);
}

function addDuration(receiver: unknown, kind: number, duration: unknown, options: unknown, negate: boolean, method: string): object {
  if (options === undefined && isObject(duration)) {
    const fast = host.addSame(kind, receiver, duration, negate);
    if (fast === undefined) return host.addFields(kind, receiver as object, negate, 0, durationNumbers(duration, undefined));
    if (fast !== null) return fast as object;
    own(receiver, kind, negate ? 'subtract' : 'add');
  }
  const value = own(receiver, kind, negate ? 'subtract' : 'add');
  const amount = toDuration(duration);
  return host.add(value, amount, negate, method === '' ? 0 : overflowOf(options, method));
}

function plainText(receiver: unknown, kind: number, method: string): string {
  const out = host.textPlain(kind, receiver);
  if (out !== null) return out as string;
  own(receiver, kind, method);
  return '';
}

function dateText(value: object, options: unknown, method: string): string {
  const shown = options === undefined ? 0 : choose(optionsOf(options), 'calendarName', CALENDAR_NAMES, 0, method);
  return host.text(value, shown, -1, NONE, TRUNC);
}

/** Text of a value with a time and, by the method's name, other parts. */
function timeText(value: object, options: unknown, method: string, dated: boolean): string {
  if (options === undefined) return host.text(value, 0, -1, NONE, TRUNC);
  const read = optionsOf(options);
  const shown = dated ? choose(read, 'calendarName', CALENDAR_NAMES, 0, method) : 0;
  const digits = digitsOf(read);
  const mode = choose(read, 'roundingMode', ROUNDING_MODES, TRUNC, method);
  const smallest = unitOf(read, 'smallestUnit', NONE, method);
  checkTextUnit(smallest);
  return host.text(value, shown, digits, smallest, mode);
}

function localeText(value: object, locales: unknown, options: unknown): string {
  const intl = require('node:internal/intl') as typeof import('node:internal/intl');
  return intl.temporalToLocaleString(value, locales, options);
}

function systemZone(): string {
  const { zoneInfo } = require('node:internal/intl/time_zone') as typeof import('node:internal/intl/time_zone');
  const info = zoneInfo(undefined, 0);
  return info === undefined ? 'UTC' : info[0];
}

function nowIn(zone: unknown): object {
  return host.toZoned(host.now(), zone === undefined ? systemZone() : toTimeZone(zone), undefined, 0);
}

function noValue(name: string): TypeError {
  return new TypeError(`Do not use Temporal.${name}.prototype.valueOf; use Temporal.${name}.prototype.compare for comparison.`);
}

/** `value`, which must be of class `kind`. */
function own(value: unknown, kind: number, method: string): object {
  if (host.kind(value) !== kind) {
    throw new TypeError(`Method Temporal.${NAMES[kind]}.prototype.${method} called on incompatible receiver ${receiverText(value)}`);
  }
  return value as object;
}

const NAMES = [
  '', 'PlainDate', 'PlainTime', 'PlainDateTime', 'ZonedDateTime', 'Duration', 'Instant', 'PlainYearMonth', 'PlainMonthDay',
];

function notConstructed(kind: number): TypeError {
  // V8 names the other class for a PlainMonthDay.
  return new TypeError('Method invoked on an object that is not Temporal.' + NAMES[kind === MONTH_DAY ? YEAR_MONTH : kind] + '.');
}

// The constructors are functions, for V8's say so when they are called. What the classes
// below have is moved to them.

function PlainDate(this: object, isoYear: unknown, isoMonth: unknown, isoDay: unknown, calendar?: unknown): void {
  if (new.target === undefined) throw notConstructed(DATE);
  host.initDate(this, toInteger(isoYear), toInteger(isoMonth), toInteger(isoDay), calendarArgument(calendar));
}

function PlainTime(
  this: object,
  hour?: unknown, minute?: unknown, second?: unknown, millisecond?: unknown, microsecond?: unknown, nanosecond?: unknown,
): void {
  if (new.target === undefined) throw notConstructed(TIME);
  const numbers = [
    0, 0, 0, 0,
    hour === undefined ? 0 : toInteger(hour),
    minute === undefined ? 0 : toInteger(minute),
    second === undefined ? 0 : toInteger(second),
    millisecond === undefined ? 0 : toInteger(millisecond),
    microsecond === undefined ? 0 : toInteger(microsecond),
    nanosecond === undefined ? 0 : toInteger(nanosecond),
  ];
  host.init(this, TIME, numbers);
}

function PlainDateTime(
  this: object,
  isoYear: unknown, isoMonth: unknown, isoDay: unknown,
  hour?: unknown, minute?: unknown, second?: unknown, millisecond?: unknown, microsecond?: unknown, nanosecond?: unknown,
  calendar?: unknown,
): void {
  if (new.target === undefined) throw notConstructed(DATE_TIME);
  const numbers = [
    toInteger(isoYear),
    toInteger(isoMonth),
    toInteger(isoDay),
    0,
    hour === undefined ? 0 : toInteger(hour),
    minute === undefined ? 0 : toInteger(minute),
    second === undefined ? 0 : toInteger(second),
    millisecond === undefined ? 0 : toInteger(millisecond),
    microsecond === undefined ? 0 : toInteger(microsecond),
    nanosecond === undefined ? 0 : toInteger(nanosecond),
  ];
  host.init(this, DATE_TIME, numbers, calendarArgument(calendar));
}

function ZonedDateTime(this: object, epochNanoseconds: unknown, timeZone: unknown, calendar?: unknown): void {
  if (new.target === undefined) throw notConstructed(ZONED);
  const epoch = epochOf(epochNanoseconds);
  if (typeof timeZone !== 'string') throw refuseType('Time zone must be string');
  host.initEpoch(this, epoch, host.timeZone(timeZone, true), calendarArgument(calendar));
}

function Duration(
  this: object,
  years?: unknown, months?: unknown, weeks?: unknown, days?: unknown, hours?: unknown,
  minutes?: unknown, seconds?: unknown, milliseconds?: unknown, microseconds?: unknown, nanoseconds?: unknown,
): void {
  if (new.target === undefined) throw notConstructed(DURATION);
  const numbers = [
    years === undefined ? 0 : toWhole(years),
    months === undefined ? 0 : toWhole(months),
    weeks === undefined ? 0 : toWhole(weeks),
    days === undefined ? 0 : toWhole(days),
    hours === undefined ? 0 : toWhole(hours),
    minutes === undefined ? 0 : toWhole(minutes),
    seconds === undefined ? 0 : toWhole(seconds),
    milliseconds === undefined ? 0 : toWhole(milliseconds),
    microseconds === undefined ? 0 : toWhole(microseconds),
    nanoseconds === undefined ? 0 : toWhole(nanoseconds),
  ];
  host.init(this, DURATION, numbers);
}

function Instant(this: object, epochNanoseconds: unknown): void {
  if (new.target === undefined) throw notConstructed(INSTANT);
  host.initEpoch(this, epochOf(epochNanoseconds));
}

function PlainYearMonth(this: object, isoYear: unknown, isoMonth: unknown, calendar?: unknown, referenceISODay?: unknown): void {
  if (new.target === undefined) throw notConstructed(YEAR_MONTH);
  const year = toInteger(isoYear);
  const month = toInteger(isoMonth);
  const cal = calendarArgument(calendar);
  const day = referenceISODay === undefined ? 1 : toInteger(referenceISODay);
  host.init(this, YEAR_MONTH, [year, month, day], cal);
}

function PlainMonthDay(this: object, isoMonth: unknown, isoDay: unknown, calendar?: unknown, referenceISOYear?: unknown): void {
  if (new.target === undefined) throw notConstructed(MONTH_DAY);
  const month = toInteger(isoMonth);
  const day = toInteger(isoDay);
  const cal = calendarArgument(calendar);
  const year = referenceISOYear === undefined ? 1972 : toInteger(referenceISOYear);
  host.init(this, MONTH_DAY, [year, month, day], cal);
}

class DateMethods {
  static from(item: unknown, options: unknown = undefined): object {
    if (typeof item === 'string' && options === undefined) return host.parse(DATE, item, 0, REJECT);
    return toPlain(DATE, item, options, 'PlainDate.from');
  }
  static compare(one: unknown, two: unknown): number {
    if (isObject(one) && isObject(two)) {
      const order = host.compareSame(DATE, one, two);
      if (order === order) return order;
    }
    const first = toPlain(DATE, one);
    return host.compare(first, toPlain(DATE, two));
  }
  toPlainYearMonth(): object {
    return host.convert(own(this, DATE, 'toPlainYearMonth'), YEAR_MONTH);
  }
  toPlainMonthDay(): object {
    return host.convert(own(this, DATE, 'toPlainMonthDay'), MONTH_DAY);
  }
  add(duration: unknown, options: unknown = undefined): object {
    return addDuration(this, DATE, duration, options, false, 'PlainDate.prototype.add');
  }
  subtract(duration: unknown, options: unknown = undefined): object {
    return addDuration(this, DATE, duration, options, true, 'PlainDate.prototype.subtract');
  }
  with(fields: unknown, options: unknown = undefined): object {
    const value = own(this, DATE, 'with');
    const bag = changes(value, DATE, fields);
    bag.numbers[OVERFLOW] = overflowOf(options, 'PlainDate.prototype.with');
    return bag.change(value);
  }
  withCalendar(calendar: unknown): object {
    return host.withCalendar(own(this, DATE, 'withCalendar'), toCalendar(calendar));
  }
  until(other: unknown, options: unknown = undefined): object {
    if (options === undefined && (isObject(other) || typeof other === 'string')) {
      const fast = host.differenceSame(DATE, this, other, false);
      if (fast !== null) return fast as object;
    }
    const value = own(this, DATE, 'until');
    return difference(value, sameCalendar(value, toPlain(DATE, other)), options, false, 'PlainDate.prototype.until');
  }
  since(other: unknown, options: unknown = undefined): object {
    if (options === undefined && (isObject(other) || typeof other === 'string')) {
      const fast = host.differenceSame(DATE, this, other, true);
      if (fast !== null) return fast as object;
    }
    const value = own(this, DATE, 'since');
    return difference(value, sameCalendar(value, toPlain(DATE, other)), options, true, 'PlainDate.prototype.since');
  }
  equals(other: unknown): boolean {
    return host.equals(own(this, DATE, 'equals'), toPlain(DATE, other));
  }
  toPlainDateTime(time: unknown = undefined): object {
    const value = own(this, DATE, 'toPlainDateTime');
    return host.withTime(value, time === undefined ? undefined : toTime(time));
  }
  toZonedDateTime(item: unknown): object {
    const value = own(this, DATE, 'toZonedDateTime');
    let zone = item;
    let time: unknown;
    if (isObject(item) && host.kind(item) !== ZONED) {
      const bag = item as PropBag;
      const given = bag.timeZone;
      if (given !== undefined) {
        zone = toTimeZone(given);
        time = bag.plainTime;
      }
    }
    const id = toTimeZone(zone);
    return host.toZoned(value, id, time === undefined ? undefined : toTime(time), 0);
  }
  toString(options: unknown = undefined): string {
    if (options === undefined) return plainText(this, DATE, 'toString');
    return dateText(own(this, DATE, 'toString'), options, 'PlainDate.prototype.toString');
  }
  toLocaleString(locales: unknown = undefined, options: unknown = undefined): string {
    return localeText(own(this, DATE, 'toLocaleString'), locales, options);
  }
  toJSON(): string {
    return plainText(this, DATE, 'toJSON');
  }
  valueOf(): never {
    throw noValue('PlainDate');
  }
}

class TimeMethods {
  static from(item: unknown, options: unknown = undefined): object {
    if (typeof item === 'string' && options === undefined) return host.parse(TIME, item, 0, REJECT);
    return toTime(item, options, 'PlainTime.from');
  }
  static compare(one: unknown, two: unknown): number {
    if (isObject(one) && isObject(two)) {
      const order = host.compareSame(TIME, one, two);
      if (order === order) return order;
    }
    const first = toTime(one);
    return host.compare(first, toTime(two));
  }
  add(duration: unknown): object {
    return addDuration(this, TIME, duration, undefined, false, '');
  }
  subtract(duration: unknown): object {
    return addDuration(this, TIME, duration, undefined, true, '');
  }
  with(fields: unknown, options: unknown = undefined): object {
    const value = own(this, TIME, 'with');
    const bag = changes(value, TIME, fields);
    bag.numbers[OVERFLOW] = overflowOf(options, 'PlainTime.prototype.with');
    return bag.change(value);
  }
  until(other: unknown, options: unknown = undefined): object {
    if (options === undefined && (isObject(other) || typeof other === 'string')) {
      const fast = host.differenceSame(TIME, this, other, false);
      if (fast !== null) return fast as object;
    }
    return difference(own(this, TIME, 'until'), toTime(other), options, false, 'PlainTime.prototype.until');
  }
  since(other: unknown, options: unknown = undefined): object {
    if (options === undefined && (isObject(other) || typeof other === 'string')) {
      const fast = host.differenceSame(TIME, this, other, true);
      if (fast !== null) return fast as object;
    }
    return difference(own(this, TIME, 'since'), toTime(other), options, true, 'PlainTime.prototype.since');
  }
  round(roundTo: unknown): object {
    // V8 names the method of the date and time.
    return round(own(this, TIME, 'round'), roundTo, 'PlainDateTime.prototype.round');
  }
  equals(other: unknown): boolean {
    return host.equals(own(this, TIME, 'equals'), toTime(other));
  }
  toLocaleString(locales: unknown = undefined, options: unknown = undefined): string {
    return localeText(own(this, TIME, 'toLocaleString'), locales, options);
  }
  toString(options: unknown = undefined): string {
    if (options === undefined) return plainText(this, TIME, 'toString');
    return timeText(own(this, TIME, 'toString'), options, 'PlainTime.prototype.toString', false);
  }
  toJSON(): string {
    return plainText(this, TIME, 'toJSON');
  }
  valueOf(): never {
    throw noValue('PlainTime');
  }
}

class DateTimeMethods {
  static from(item: unknown, options: unknown = undefined): object {
    if (typeof item === 'string' && options === undefined) return host.parse(DATE_TIME, item, 0, REJECT);
    return toPlain(DATE_TIME, item, options, 'PlainDateTime.from');
  }
  static compare(one: unknown, two: unknown): number {
    if (isObject(one) && isObject(two)) {
      const order = host.compareSame(DATE_TIME, one, two);
      if (order === order) return order;
    }
    const first = toPlain(DATE_TIME, one);
    return host.compare(first, toPlain(DATE_TIME, two));
  }
  with(fields: unknown, options: unknown = undefined): object {
    const value = own(this, DATE_TIME, 'with');
    const bag = changes(value, DATE_TIME, fields);
    bag.numbers[OVERFLOW] = overflowOf(options, 'PlainDateTime.prototype.with');
    return bag.change(value);
  }
  withCalendar(calendar: unknown): object {
    return host.withCalendar(own(this, DATE_TIME, 'withCalendar'), toCalendar(calendar));
  }
  withPlainTime(time: unknown = undefined): object {
    const value = own(this, DATE_TIME, 'withPlainTime');
    return host.withTime(value, time === undefined ? undefined : toTime(time));
  }
  add(duration: unknown, options: unknown = undefined): object {
    return addDuration(this, DATE_TIME, duration, options, false, 'PlainDateTime.prototype.add');
  }
  subtract(duration: unknown, options: unknown = undefined): object {
    return addDuration(this, DATE_TIME, duration, options, true, 'PlainDateTime.prototype.subtract');
  }
  until(other: unknown, options: unknown = undefined): object {
    if (options === undefined && (isObject(other) || typeof other === 'string')) {
      const fast = host.differenceSame(DATE_TIME, this, other, false);
      if (fast !== null) return fast as object;
    }
    const value = own(this, DATE_TIME, 'until');
    return difference(value, sameCalendar(value, toPlain(DATE_TIME, other)), options, false, 'PlainDateTime.prototype.until');
  }
  since(other: unknown, options: unknown = undefined): object {
    if (options === undefined && (isObject(other) || typeof other === 'string')) {
      const fast = host.differenceSame(DATE_TIME, this, other, true);
      if (fast !== null) return fast as object;
    }
    const value = own(this, DATE_TIME, 'since');
    return difference(value, sameCalendar(value, toPlain(DATE_TIME, other)), options, true, 'PlainDateTime.prototype.since');
  }
  round(roundTo: unknown): object {
    return round(own(this, DATE_TIME, 'round'), roundTo, 'PlainDateTime.prototype.round');
  }
  equals(other: unknown): boolean {
    return host.equals(own(this, DATE_TIME, 'equals'), toPlain(DATE_TIME, other));
  }
  toLocaleString(locales: unknown = undefined, options: unknown = undefined): string {
    return localeText(own(this, DATE_TIME, 'toLocaleString'), locales, options);
  }
  toJSON(): string {
    return plainText(this, DATE_TIME, 'toJSON');
  }
  toString(options: unknown = undefined): string {
    if (options === undefined) return plainText(this, DATE_TIME, 'toString');
    return timeText(own(this, DATE_TIME, 'toString'), options, 'DateTime.prototype.toString', true);
  }
  valueOf(): never {
    throw noValue('PlainDateTime');
  }
  toZonedDateTime(timeZone: unknown, options: unknown = undefined): object {
    const value = own(this, DATE_TIME, 'toZonedDateTime');
    const zone = toTimeZone(timeZone);
    const chosen = options === undefined
      ? 0
      : choose(optionsOf(options), 'disambiguation', DISAMBIGUATIONS, 0, 'PlainDateTime.prototype.toZonedDateTime');
    return host.toZoned(value, zone, undefined, chosen);
  }
  toPlainDate(): object {
    return host.convert(own(this, DATE_TIME, 'toPlainDate'), DATE);
  }
  toPlainTime(): object {
    return host.convert(own(this, DATE_TIME, 'toPlainTime'), TIME);
  }
}

class ZonedMethods {
  static from(item: unknown, options: unknown = undefined): object {
    if (typeof item === 'string' && options === undefined) return host.parse(ZONED, item, 0, REJECT);
    return toZoned(item, options, 'ZonedDateTime.from');
  }
  static compare(one: unknown, two: unknown): number {
    if (isObject(one) && isObject(two)) {
      const order = host.compareSame(ZONED, one, two);
      if (order === order) return order;
    }
    const first = toZoned(one);
    return host.compare(first, toZoned(two));
  }
  with(fields: unknown, options: unknown = undefined): object {
    const value = own(this, ZONED, 'with');
    const bag = changes(value, ZONED, fields);
    zonedOptions(options, PREFER, 'ZonedDateTime.prototype.with', bag.numbers);
    return bag.change(value);
  }
  withCalendar(calendar: unknown): object {
    return host.withCalendar(own(this, ZONED, 'withCalendar'), toCalendar(calendar));
  }
  withPlainTime(time: unknown = undefined): object {
    const value = own(this, ZONED, 'withPlainTime');
    return host.withTime(value, time === undefined ? undefined : toTime(time));
  }
  withTimeZone(timeZone: unknown): object {
    return host.toZoned(own(this, ZONED, 'withTimeZone'), toTimeZone(timeZone), undefined, 0);
  }
  add(duration: unknown, options: unknown = undefined): object {
    return addDuration(this, ZONED, duration, options, false, 'ZonedDateTime.prototype.add');
  }
  subtract(duration: unknown, options: unknown = undefined): object {
    return addDuration(this, ZONED, duration, options, true, 'ZonedDateTime.prototype.subtract');
  }
  until(other: unknown, options: unknown = undefined): object {
    if (options === undefined && (isObject(other) || typeof other === 'string')) {
      const fast = host.differenceSame(ZONED, this, other, false);
      if (fast !== null) return fast as object;
    }
    const value = own(this, ZONED, 'until');
    // V8 names the other method.
    return difference(value, sameCalendar(value, toZoned(other)), options, false, 'ZonedDateTime.prototype.since');
  }
  since(other: unknown, options: unknown = undefined): object {
    if (options === undefined && (isObject(other) || typeof other === 'string')) {
      const fast = host.differenceSame(ZONED, this, other, true);
      if (fast !== null) return fast as object;
    }
    const value = own(this, ZONED, 'since');
    return difference(value, sameCalendar(value, toZoned(other)), options, true, 'ZonedDateTime.prototype.since');
  }
  round(roundTo: unknown): object {
    return round(own(this, ZONED, 'round'), roundTo, 'PlainDateTime.prototype.round');
  }
  equals(other: unknown): boolean {
    return host.equals(own(this, ZONED, 'equals'), toZoned(other));
  }
  toLocaleString(locales: unknown = undefined, options: unknown = undefined): string {
    return localeText(own(this, ZONED, 'toLocaleString'), locales, options);
  }
  toString(options: unknown = undefined): string {
    if (options === undefined) return plainText(this, ZONED, 'toString');
    const value = own(this, ZONED, 'toString');
    const method = 'ZonedDateTime.prototype.toString';
    const read = optionsOf(options);
    let shown = choose(read, 'calendarName', CALENDAR_NAMES, 0, method);
    const digits = digitsOf(read);
    shown += choose(read, 'offset', OFFSETS_SHOWN, 0, method) * 4;
    const mode = choose(read, 'roundingMode', ROUNDING_MODES, TRUNC, method);
    const smallest = unitOf(read, 'smallestUnit', NONE, method);
    shown += choose(read, 'timeZoneName', ZONES_SHOWN, 0, method) * 16;
    checkTextUnit(smallest);
    if (smallest === HOURS) throw refuseRange('smallestUnit cannot be Hour.');
    return host.text(value, shown, digits, smallest, mode);
  }
  toJSON(): string {
    return plainText(this, ZONED, 'toJSON');
  }
  valueOf(): never {
    throw noValue('ZonedDateTime');
  }
  startOfDay(): object {
    return host.startOfDay(own(this, ZONED, 'startOfDay'));
  }
  getTimeZoneTransition(direction: unknown): object | null {
    const value = own(this, ZONED, 'getTimeZoneTransition');
    if (direction === undefined) throw refuseType('Must specify a direction parameter.');
    const options = typeof direction === 'string' ? { __proto__: null, direction } as object : optionsOf(direction);
    const chosen = choose(options, 'direction', DIRECTIONS, undefined, 'ZonedDateTime.prototype.getTimeZoneTransition');
    return host.transition(value, chosen === 0);
  }
  toInstant(): object {
    return host.convert(own(this, ZONED, 'toInstant'), INSTANT);
  }
  toPlainDate(): object {
    return host.convert(own(this, ZONED, 'toPlainDate'), DATE);
  }
  toPlainTime(): object {
    return host.convert(own(this, ZONED, 'toPlainTime'), TIME);
  }
  toPlainDateTime(): object {
    return host.convert(own(this, ZONED, 'toPlainDateTime'), DATE_TIME);
  }
}

class DurationMethods {
  static from(item: unknown): object {
    if (typeof item === 'string') return host.parse(DURATION, item, 0, REJECT);
    const value = toDuration(item);
    return value === item ? host.convert(value, DURATION) : value;
  }
  static compare(one: unknown, two: unknown, options: unknown = undefined): number {
    const first = toDuration(one);
    const second = toDuration(two);
    return host.compareDurations(first, second, options === undefined ? undefined : relativeTo(optionsOf(options)));
  }
  with(fields: unknown): object {
    const value = own(this, DURATION, 'with');
    if (!isObject(fields)) throw refuseType('Must provide a duration.');
    return host.fromFields(DURATION, durationNumbers(fields, value));
  }
  negated(): object {
    return host.negated(own(this, DURATION, 'negated'));
  }
  abs(): object {
    return host.abs(own(this, DURATION, 'abs'));
  }
  add(other: unknown): object {
    return addDuration(this, DURATION, other, undefined, false, '');
  }
  subtract(other: unknown): object {
    return addDuration(this, DURATION, other, undefined, true, '');
  }
  round(roundTo: unknown): object {
    const value = own(this, DURATION, 'round');
    const method = 'Duration.prototype.round';
    const options = unitOptions(roundTo, 'smallestUnit');
    const largest = choose(options, 'largestUnit', UNITS, NONE, method);
    const from = relativeTo(options);
    const increment = incrementOf(options);
    const mode = choose(options, 'roundingMode', ROUNDING_MODES, HALF_EXPAND, method);
    return host.roundDuration(value, largest, unitOf(options, 'smallestUnit', NONE, method), increment, mode, from);
  }
  total(totalOf: unknown): number {
    const value = own(this, DURATION, 'total');
    const options = unitOptions(totalOf, 'unit');
    const from = relativeTo(options);
    return host.total(value, unitOf(options, 'unit', undefined, 'Duration.prototype.total'), from);
  }
  toLocaleString(locales: unknown = undefined, options: unknown = undefined): string {
    const value = own(this, DURATION, 'toLocaleString');
    const { durationToLocaleString } = require('node:internal/intl') as typeof import('node:internal/intl');
    return durationToLocaleString(value, locales, options);
  }
  toString(options: unknown = undefined): string {
    if (options === undefined) return plainText(this, DURATION, 'toString');
    return timeText(own(this, DURATION, 'toString'), options, 'Duration.prototype.toString', false);
  }
  toJSON(): string {
    return plainText(this, DURATION, 'toJSON');
  }
  valueOf(): never {
    throw noValue('Duration');
  }
}

class InstantMethods {
  static from(item: unknown): object {
    if (typeof item === 'string') return host.parse(INSTANT, item, 0, REJECT);
    const value = toInstant(item);
    return value === item ? host.convert(value, INSTANT) : value;
  }
  static fromEpochMilliseconds(epochMilliseconds: unknown): object {
    const value = toWhole(epochMilliseconds);
    return host.instant(value);
  }
  static fromEpochNanoseconds(epochNanoseconds: unknown): object {
    return host.instantOf(epochOf(epochNanoseconds));
  }
  static compare(one: unknown, two: unknown): number {
    if (isObject(one) && isObject(two)) {
      const order = host.compareSame(INSTANT, one, two);
      if (order === order) return order;
    }
    const first = toInstant(one);
    return host.compare(first, toInstant(two));
  }
  add(duration: unknown): object {
    return addDuration(this, INSTANT, duration, undefined, false, '');
  }
  subtract(duration: unknown): object {
    return addDuration(this, INSTANT, duration, undefined, true, '');
  }
  until(other: unknown, options: unknown = undefined): object {
    if (options === undefined && (isObject(other) || typeof other === 'string')) {
      const fast = host.differenceSame(INSTANT, this, other, false);
      if (fast !== null) return fast as object;
    }
    return difference(own(this, INSTANT, 'until'), toInstant(other), options, false, 'Instant.prototype.until');
  }
  since(other: unknown, options: unknown = undefined): object {
    if (options === undefined && (isObject(other) || typeof other === 'string')) {
      const fast = host.differenceSame(INSTANT, this, other, true);
      if (fast !== null) return fast as object;
    }
    return difference(own(this, INSTANT, 'since'), toInstant(other), options, true, 'Instant.prototype.since');
  }
  round(roundTo: unknown): object {
    return round(own(this, INSTANT, 'round'), roundTo, 'Instant.prototype.round');
  }
  equals(other: unknown): boolean {
    return host.equals(own(this, INSTANT, 'equals'), toInstant(other));
  }
  toLocaleString(locales: unknown = undefined, options: unknown = undefined): string {
    return localeText(own(this, INSTANT, 'toLocaleString'), locales, options);
  }
  toString(options: unknown = undefined): string {
    if (options === undefined) return plainText(this, INSTANT, 'toString');
    const value = own(this, INSTANT, 'toString');
    const method = 'Instant.prototype.toString';
    const read = optionsOf(options);
    const digits = digitsOf(read);
    const mode = choose(read, 'roundingMode', ROUNDING_MODES, TRUNC, method);
    const smallest = unitOf(read, 'smallestUnit', NONE, method);
    const zone = (read as PropBag).timeZone;
    checkTextUnit(smallest);
    if (smallest === HOURS) throw new RangeError('smallestUnit value is out of range.');
    return host.text(value, 0, digits, smallest, mode, zone === undefined ? undefined : toTimeZone(zone));
  }
  toJSON(): string {
    return plainText(this, INSTANT, 'toJSON');
  }
  valueOf(): never {
    throw noValue('Instant');
  }
  toZonedDateTimeISO(timeZone: unknown): object {
    return host.toZoned(own(this, INSTANT, 'toZonedDateTimeISO'), toTimeZone(timeZone), undefined, 0);
  }
}

/** A PlainYearMonth's date on a day, or a PlainMonthDay's in a year. */
function complete(value: object, kind: number, item: unknown): object {
  if (!isObject(item)) throw refuseType('year argument must be an object.');
  const bag = new Bag();
  const source = item as PropBag;
  if (kind === YEAR_MONTH) bag.field(source.day, DAY, toPositive);
  else {
    bag.calendar = calendarOf(value, kind);
    bag.dayAndEra(source, false);
    bag.field(source.year, YEAR, toInteger);
  }
  return host.complete(value, bag.numbers, bag.era);
}

class YearMonthMethods {
  static from(item: unknown, options: unknown = undefined): object {
    if (typeof item === 'string' && options === undefined) return host.parse(YEAR_MONTH, item, 0, REJECT);
    return toPlain(YEAR_MONTH, item, options, 'PlainYearMonth.from');
  }
  static compare(one: unknown, two: unknown): number {
    if (isObject(one) && isObject(two)) {
      const order = host.compareSame(YEAR_MONTH, one, two);
      if (order === order) return order;
    }
    const first = toPlain(YEAR_MONTH, one);
    return host.compare(first, toPlain(YEAR_MONTH, two));
  }
  with(fields: unknown, options: unknown = undefined): object {
    const value = own(this, YEAR_MONTH, 'with');
    const bag = changes(value, YEAR_MONTH, fields);
    bag.numbers[OVERFLOW] = overflowOf(options, 'PlainYearMonth.prototype.with');
    return bag.change(value);
  }
  add(duration: unknown, options: unknown = undefined): object {
    return addDuration(this, YEAR_MONTH, duration, options, false, 'PlainYearMonth.prototype.add');
  }
  subtract(duration: unknown, options: unknown = undefined): object {
    return addDuration(this, YEAR_MONTH, duration, options, true, 'PlainYearMonth.prototype.subtract');
  }
  until(other: unknown, options: unknown = undefined): object {
    if (options === undefined && (isObject(other) || typeof other === 'string')) {
      const fast = host.differenceSame(YEAR_MONTH, this, other, false);
      if (fast !== null) return fast as object;
    }
    const value = own(this, YEAR_MONTH, 'until');
    return difference(value, sameCalendar(value, toPlain(YEAR_MONTH, other)), options, false, 'PlainYearMonth.prototype.until');
  }
  since(other: unknown, options: unknown = undefined): object {
    if (options === undefined && (isObject(other) || typeof other === 'string')) {
      const fast = host.differenceSame(YEAR_MONTH, this, other, true);
      if (fast !== null) return fast as object;
    }
    const value = own(this, YEAR_MONTH, 'since');
    return difference(value, sameCalendar(value, toPlain(YEAR_MONTH, other)), options, true, 'PlainYearMonth.prototype.since');
  }
  equals(other: unknown): boolean {
    return host.equals(own(this, YEAR_MONTH, 'equals'), toPlain(YEAR_MONTH, other));
  }
  toLocaleString(locales: unknown = undefined, options: unknown = undefined): string {
    return localeText(own(this, YEAR_MONTH, 'toLocaleString'), locales, options);
  }
  toString(options: unknown = undefined): string {
    if (options === undefined) return plainText(this, YEAR_MONTH, 'toString');
    return dateText(own(this, YEAR_MONTH, 'toString'), options, 'PlainYearMonth.prototype.toString');
  }
  toJSON(): string {
    return plainText(this, YEAR_MONTH, 'toJSON');
  }
  valueOf(): never {
    throw noValue('PlainYearMonth');
  }
  toPlainDate(item: unknown): object {
    return complete(own(this, YEAR_MONTH, 'toPlainDate'), YEAR_MONTH, item);
  }
}

class MonthDayMethods {
  static from(item: unknown, options: unknown = undefined): object {
    if (typeof item === 'string' && options === undefined) return host.parse(MONTH_DAY, item, 0, REJECT);
    return toPlain(MONTH_DAY, item, options, 'PlainMonthDay.from');
  }
  with(fields: unknown, options: unknown = undefined): object {
    const value = own(this, MONTH_DAY, 'with');
    const bag = changes(value, MONTH_DAY, fields);
    bag.numbers[OVERFLOW] = overflowOf(options, 'PlainMonthDay.prototype.with');
    return bag.change(value);
  }
  equals(other: unknown): boolean {
    return host.equals(own(this, MONTH_DAY, 'equals'), toPlain(MONTH_DAY, other));
  }
  toLocaleString(locales: unknown = undefined, options: unknown = undefined): string {
    return localeText(own(this, MONTH_DAY, 'toLocaleString'), locales, options);
  }
  toString(options: unknown = undefined): string {
    if (options === undefined) return plainText(this, MONTH_DAY, 'toString');
    return dateText(own(this, MONTH_DAY, 'toString'), options, 'PlainMonthDay.prototype.toString');
  }
  toJSON(): string {
    return plainText(this, MONTH_DAY, 'toJSON');
  }
  valueOf(): never {
    throw noValue('PlainMonthDay');
  }
  toPlainDate(item: unknown): object {
    return complete(own(this, MONTH_DAY, 'toPlainDate'), MONTH_DAY, item);
  }
}

class NowMethods {
  static timeZoneId(): string {
    return systemZone();
  }
  static plainDateTimeISO(timeZone: unknown = undefined): object {
    return host.convert(nowIn(timeZone), DATE_TIME);
  }
  static zonedDateTimeISO(timeZone: unknown = undefined): object {
    return nowIn(timeZone);
  }
  static plainDateISO(timeZone: unknown = undefined): object {
    return host.convert(nowIn(timeZone), DATE);
  }
  static plainTimeISO(timeZone: unknown = undefined): object {
    return host.convert(nowIn(timeZone), TIME);
  }
}

function defineTag(object: object, value: string): void {
  ObjectDefineProperty(object, SymbolToStringTag, { __proto__: null, value, writable: false, enumerable: false, configurable: true });
}

function move(from: object, to: object): void {
  const keys = ReflectOwnKeys(from);
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    if (key === 'length' || key === 'name' || key === 'prototype' || key === 'constructor') continue;
    ObjectDefineProperty(to, key, ObjectGetOwnPropertyDescriptor(from, key) as PropertyDescriptor);
  }
}

function defineGetter(proto: object, kind: number, name: string, id: number): void {
  const { get } = {
    get(this: unknown): unknown {
      const value = host.get(this, kind, id);
      if (value === null) own(this, kind, name);
      return value;
    },
  };
  ObjectDefineProperty(get, 'name', { __proto__: null, value: 'get ' + name });
  host.attachGetter(get, kind, id);
  ObjectDefineProperty(proto, name, { __proto__: null, get, set: undefined, enumerable: false, configurable: true });
}

function build(constructor: Function, kind: number, length: number, methods: Function, getters: readonly string[]): object {
  const proto = constructor.prototype as object;
  ObjectDefineProperty(constructor, 'length', { __proto__: null, value: length });
  ObjectDefineProperty(constructor, 'prototype', { __proto__: null, writable: false });
  move(methods, constructor);
  for (let i = 0; i < getters.length; i++) defineGetter(proto, kind, getters[i], kind === DURATION ? i : PROPERTIES[getters[i]] as number);
  move(methods.prototype as object, proto);
  defineTag(proto, 'Temporal.' + NAMES[kind]);
  return proto;
}

const IN_DATE = ['dayOfWeek', 'dayOfYear', 'weekOfYear', 'yearOfWeek'];
const IN_MONTH = ['daysInWeek', 'daysInMonth', 'daysInYear', 'monthsInYear', 'inLeapYear'];
const IN_TIME = ['hour', 'minute', 'second', 'millisecond', 'microsecond', 'nanosecond'];
const NAMED = ['calendarId', 'era', 'eraYear', 'year', 'month', 'monthCode'];

host.setClasses([
  build(PlainDate, DATE, 3, DateMethods,
        ['era', 'eraYear', 'calendarId', 'year', 'month', 'monthCode', 'day', ...IN_DATE, ...IN_MONTH]),
  build(PlainTime, TIME, 0, TimeMethods, IN_TIME),
  build(PlainDateTime, DATE_TIME, 3, DateTimeMethods, [...NAMED, 'day', ...IN_TIME, ...IN_DATE, ...IN_MONTH]),
  build(ZonedDateTime, ZONED, 2, ZonedMethods, [
    'timeZoneId', ...NAMED, 'day', ...IN_TIME, 'epochMilliseconds', 'epochNanoseconds', ...IN_DATE, 'hoursInDay',
    ...IN_MONTH, 'offsetNanoseconds', 'offset',
  ]),
  // In the order of a duration's numbers.
  build(Duration, DURATION, 0, DurationMethods, [
    'years', 'months', 'weeks', 'days', 'hours', 'minutes', 'seconds', 'milliseconds', 'microseconds', 'nanoseconds',
    'sign', 'blank',
  ]),
  build(Instant, INSTANT, 1, InstantMethods, ['epochMilliseconds', 'epochNanoseconds']),
  build(PlainYearMonth, YEAR_MONTH, 2, YearMonthMethods, [...NAMED, 'daysInYear', 'daysInMonth', 'monthsInYear', 'inLeapYear']),
  build(PlainMonthDay, MONTH_DAY, 2, MonthDayMethods, ['calendarId', 'monthCode', 'day']),
]);

const Now = {};
ObjectDefineProperty(host.now, 'name', { __proto__: null, value: 'instant', configurable: true });
ObjectDefineProperty(Now, 'instant', { __proto__: null, value: host.now, writable: true, enumerable: false, configurable: true });
move(NowMethods, Now);
defineTag(Now, 'Temporal.Now');

declare function __vela_native(name: 'setIntrinsic', index: number, value: unknown): void;
__vela_native('setIntrinsic', 119, host.instant);

export const Temporal = {};
const members: [string, unknown][] = [
  ['Now', Now], ['PlainDate', PlainDate], ['PlainTime', PlainTime], ['PlainDateTime', PlainDateTime],
  ['ZonedDateTime', ZonedDateTime], ['Duration', Duration], ['Instant', Instant], ['PlainYearMonth', PlainYearMonth],
  ['PlainMonthDay', PlainMonthDay],
];
for (let i = 0; i < members.length; i++) {
  ObjectDefineProperty(Temporal, members[i][0], {
    __proto__: null, value: members[i][1], writable: true, enumerable: false, configurable: true,
  });
}
defineTag(Temporal, 'Temporal');

/** Date.prototype.toTemporalInstant. */
export function instantOfDate(date: unknown): object {
  const time = DatePrototypeGetTime(date as Date);
  if (time !== time) throw new RangeError('The number NaN cannot be converted to a BigInt because it is not an integer');
  return host.instant(time);
}
