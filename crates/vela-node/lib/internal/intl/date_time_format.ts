// Intl.DateTimeFormat for en-US, following ECMA-402. Patterns and names are the
// ICU en-US forms Node 26 prints. Other locales may resolve, but the writing stays en-US.

import {
  canonicalizeLocaleList,
  getBooleanOption,
  getNumberOption,
  getStringOption,
  supportedLocalesOf as supportedLocalesOfShared,
  toObject,
  toStringOption,
  unicodeTypeOk,
  localeKeyword,
  resolveLocale,
  withKeywords,
} from 'node:internal/intl/common';
import {
  ERA_LONG,
  ERA_NARROW,
  ERA_SHORT,
  MONTH_LONG,
  MONTH_NARROW,
  MONTH_SHORT,
  WEEKDAY_LONG,
  WEEKDAY_NARROW,
  WEEKDAY_SHORT,
} from 'node:internal/intl/date_data';
import { patternOf, PROBE } from 'node:internal/intl/date_pattern';
import {
  applyCalendarDefaults,
  calendarFields,
  emitCalendarDate,
  resolveDateCalendar,
  yearInCycle,
  yearNameOf,
} from 'node:internal/intl/calendar';
import { localizeDateParts, resolveNumbering } from 'node:internal/intl/numbering';
import { type Region, padsTextualDay, regionDate, regionOf, regionWidths } from 'node:internal/intl/region';
import { canonicalTimeZone, zoneInfo, zoneNamesAt } from 'node:internal/intl/time_zone';
import * as temporal from 'vela:node/temporal';

const {
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  StringPrototypeStartsWith,
  Date,
  DateNow,
  DatePrototypeGetTime,
  DatePrototypeGetUTCDate,
  DatePrototypeGetUTCDay,
  DatePrototypeGetUTCFullYear,
  DatePrototypeGetUTCHours,
  DatePrototypeGetUTCMilliseconds,
  DatePrototypeGetUTCMinutes,
  DatePrototypeGetUTCMonth,
  DatePrototypeGetUTCSeconds,
  MathAbs,
  MathFloor,
  Number,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectPrototypeHasOwnProperty,
  ObjectPrototypeToString,
  RangeError,
  ReflectGet,
  SafeWeakMap,
  String,
  StringPrototypeSlice,
  StringPrototypeToLowerCase,
  SymbolToStringTag,
  TypeError,
} = primordials;

export interface DateTimeFormatPart {
  type: string;
  value: string;
  source?: string;
}

interface Slots {
  locale: string;
  calendar: string;
  /** How an English region writes, where it is not as US does. */
  region: Region | undefined;
  /** The `hour` asked for, before a 24-hour clock padded it. */
  askedHour: string | undefined;
  /** The minute, and the second if there is one, were asked for in two digits. */
  exactTime: boolean;
  numberingSystem: string;
  timeZone: string;
  /** The zone is the system's and has no name to ask for it by. */
  systemZone: boolean;
  hourCycle: string | undefined;
  hour12: boolean | undefined;
  weekday: string | undefined;
  era: string | undefined;
  year: string | undefined;
  month: string | undefined;
  day: string | undefined;
  /** `day` is only reported, not written. */
  hiddenDay: boolean;
  dayPeriod: string | undefined;
  hour: string | undefined;
  minute: string | undefined;
  second: string | undefined;
  fractionalSecondDigits: number | undefined;
  timeZoneName: string | undefined;
  dateStyle: string | undefined;
  timeStyle: string | undefined;
  boundFormat: ((date?: unknown) => string) | undefined;
  /** No field was asked for: those there are the defaults. */
  implied: boolean;
  /** The cycle of an hour, if one comes to be written. */
  cycle: string;
  /** What Temporal values are written by, by the number of their class. */
  temporal: (Slots | undefined)[] | undefined;
  /** What the VM writes a date by; '' when it cannot, and undefined until a date is formatted. */
  pattern: string | undefined;
  // What the native writer calls the zone, for instants from `namesFrom` up to `namesUntil`.
  zoneNames: [standard: string, daylight: string];
  namesFrom: number;
  namesUntil: number;
}

interface Civil {
  year: number;
  month: number;
  day: number;
  weekday: number;
  hour: number;
  minute: number;
  second: number;
  ms: number;
  offsetMs: number;
  daylight: boolean;
  zoneId: string;
  epochMs: number;
}

const slots = new SafeWeakMap<object, Slots>();

// The fields whose presence keeps `toLocale*String` from adding its defaults.
const DATE_DEFAULTS = ['weekday', 'year', 'month', 'day'] as const;
const TIME_DEFAULTS = ['dayPeriod', 'hour', 'minute', 'second', 'fractionalSecondDigits'] as const;
const COMPONENTS = [
  'weekday', 'era', 'year', 'month', 'day', 'dayPeriod', 'hour', 'minute', 'second',
  'fractionalSecondDigits', 'timeZoneName',
] as const;

function pad2(n: number): string {
  const v = n < 0 ? -n : n;
  return (v < 10 ? '0' : '') + v;
}

function hasDateField(s: Slots): boolean {
  return s.weekday !== undefined || s.era !== undefined || s.year !== undefined ||
    s.month !== undefined || s.day !== undefined;
}

function hasTimeField(s: Slots): boolean {
  return s.dayPeriod !== undefined || s.hour !== undefined || s.minute !== undefined ||
    s.second !== undefined || s.fractionalSecondDigits !== undefined;
}

function applyStyle(s: Slots): void {
  if (s.dateStyle === 'full') {
    s.weekday = 'long';
    s.year = 'numeric';
    s.month = 'long';
    s.day = 'numeric';
  } else if (s.dateStyle === 'long') {
    s.year = 'numeric';
    s.month = 'long';
    s.day = 'numeric';
  } else if (s.dateStyle === 'medium') {
    s.year = 'numeric';
    s.month = 'short';
    s.day = 'numeric';
  } else if (s.dateStyle === 'short') {
    s.year = '2-digit';
    s.month = 'numeric';
    s.day = 'numeric';
  }
  if (s.timeStyle === 'full' || s.timeStyle === 'long') {
    s.hour = 'numeric';
    s.minute = '2-digit';
    s.second = '2-digit';
    s.timeZoneName = s.timeStyle === 'full' ? 'long' : 'short';
  } else if (s.timeStyle === 'medium') {
    s.hour = 'numeric';
    s.minute = '2-digit';
    s.second = '2-digit';
  } else if (s.timeStyle === 'short') {
    s.hour = 'numeric';
    s.minute = '2-digit';
  }
}

function matchFields(s: Slots): void {
  if (s.dateStyle !== undefined || s.timeStyle !== undefined) {
    applyStyle(s);
    return;
  }
  // ToDateTimeOptions: an era or a zone name alone still asks for the whole date.
  if (s.weekday === undefined && s.year === undefined && s.month === undefined && s.day === undefined && !hasTimeField(s)) {
    s.year = 'numeric';
    s.month = 'numeric';
    s.day = 'numeric';
    s.implied = true;
  }
  // ICU reports a day for an hour and second without a minute, and writes none.
  if (s.hour !== undefined && s.second !== undefined && s.minute === undefined && s.day === undefined) {
    s.day = 'numeric';
    s.hiddenDay = true;
  }
  if (s.minute !== undefined && s.second !== undefined) {
    s.minute = '2-digit';
    s.second = '2-digit';
  }
  if (s.hour !== undefined && s.minute !== undefined) s.minute = '2-digit';
  if (s.minute === undefined && s.second !== undefined) s.second = 'numeric';
  if (s.hour === undefined && s.minute !== undefined && s.second === undefined) s.minute = 'numeric';
  if (s.fractionalSecondDigits !== undefined && s.second === undefined && (s.hour !== undefined || s.minute !== undefined)) {
    s.second = '2-digit';
  }
}

function resolveHourCycle(hour12: boolean | undefined, hourCycle: string | undefined, locale: string | undefined): string {
  // `hour12` picks between the locale's cycles of that kind.
  if (hour12 === true) return locale === 'h11' ? 'h11' : 'h12';
  if (hour12 === false) return locale === 'h24' ? 'h24' : 'h23';
  return hourCycle ?? locale ?? 'h12';
}

export function initializeDateTimeFormat(locales: unknown, options: unknown): Slots {
  const requested = canonicalizeLocaleList(locales);
  let opts: object;
  if (options === undefined) opts = ObjectCreate(null) as object;
  else opts = toObject(options, 'Intl.DateTimeFormat called on null or undefined');

  getStringOption(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit', 'DateTimeFormat');
  const calendarRaw = ReflectGet(opts, 'calendar');
  let calendarOption: string | undefined;
  let calendarOk = true;
  if (calendarRaw !== undefined) {
    calendarOption = toStringOption(calendarRaw);
    calendarOk = unicodeTypeOk(calendarOption);
  }
  const resolved = resolveDateCalendar(requested, calendarOption, calendarOk);
  const calendar = resolved.calendar;
  const numberingRaw = ReflectGet(opts, 'numberingSystem');
  let numberingOption: string | undefined;
  if (numberingRaw !== undefined) {
    numberingOption = toStringOption(numberingRaw);
    if (!unicodeTypeOk(numberingOption)) throw new RangeError('Invalid numberingSystem : ' + numberingOption);
    numberingOption = StringPrototypeToLowerCase(numberingOption);
  }
  const numbering = resolveNumbering(requested, numberingOption);
  let localeCycle = localeKeyword(requested, 'hc');
  if (localeCycle !== 'h11' && localeCycle !== 'h12' && localeCycle !== 'h23' && localeCycle !== 'h24') localeCycle = undefined;
  const hour12 = getBooleanOption(opts, 'hour12', undefined);
  const hourCycleOpt = getStringOption(opts, 'hourCycle', ['h11', 'h12', 'h23', 'h24'], undefined, 'DateTimeFormat');
  const timeZoneRaw = ReflectGet(opts, 'timeZone');
  let timeZone: string;
  if (timeZoneRaw === undefined) {
    const info = zoneInfo(undefined, DateNow());
    timeZone = info === undefined ? 'UTC' : info[0];
  } else {
    const given = toStringOption(timeZoneRaw);
    const canonical = canonicalTimeZone(given);
    if (canonical === undefined) throw new RangeError('Invalid time zone specified: ' + given);
    timeZone = canonical;
  }
  const weekday = getStringOption(opts, 'weekday', ['long', 'short', 'narrow'], undefined, 'DateTimeFormat');
  const era = getStringOption(opts, 'era', ['long', 'short', 'narrow'], undefined, 'DateTimeFormat');
  const year = getStringOption(opts, 'year', ['numeric', '2-digit'], undefined, 'DateTimeFormat');
  const month = getStringOption(opts, 'month', ['numeric', '2-digit', 'long', 'short', 'narrow'], undefined, 'DateTimeFormat');
  const day = getStringOption(opts, 'day', ['numeric', '2-digit'], undefined, 'DateTimeFormat');
  const dayPeriod = getStringOption(opts, 'dayPeriod', ['narrow', 'short', 'long'], undefined, 'DateTimeFormat');
  const hour = getStringOption(opts, 'hour', ['numeric', '2-digit'], undefined, 'DateTimeFormat');
  const minute = getStringOption(opts, 'minute', ['numeric', '2-digit'], undefined, 'DateTimeFormat');
  const second = getStringOption(opts, 'second', ['numeric', '2-digit'], undefined, 'DateTimeFormat');
  const fractionalSecondDigits = getNumberOption(opts, 'fractionalSecondDigits', 1, 3, undefined);
  const timeZoneName = getStringOption(
    opts,
    'timeZoneName',
    ['short', 'long', 'shortOffset', 'longOffset', 'shortGeneric', 'longGeneric'],
    undefined,
    'DateTimeFormat',
  );
  getStringOption(opts, 'formatMatcher', ['basic', 'best fit'], 'best fit', 'DateTimeFormat');
  const dateStyle = getStringOption(opts, 'dateStyle', ['full', 'long', 'medium', 'short'], undefined, 'DateTimeFormat');
  const timeStyle = getStringOption(opts, 'timeStyle', ['full', 'long', 'medium', 'short'], undefined, 'DateTimeFormat');

  if ((dateStyle !== undefined || timeStyle !== undefined)) {
    for (let i = 0; i < COMPONENTS.length; i++) {
      if (ReflectGet(opts, COMPONENTS[i]) !== undefined) throw new TypeError('Invalid option : option');
    }
  }

  const created: Slots = {
    locale: '',
    calendar,
    region: regionOf(resolveLocale(requested)),
    askedHour: hour,
    exactTime: minute === '2-digit' && (second === '2-digit' || (second === undefined && fractionalSecondDigits === undefined)),
    numberingSystem: numbering.system,
    timeZone,
    // One the database has no name for has to be read as the system's.
    systemZone: timeZoneRaw === undefined && canonicalTimeZone(timeZone) === undefined,
    hourCycle: undefined,
    hour12: undefined,
    weekday,
    era,
    year,
    month,
    day,
    hiddenDay: false,
    dayPeriod,
    hour,
    minute,
    second,
    fractionalSecondDigits,
    timeZoneName,
    dateStyle,
    timeStyle,
    boundFormat: undefined,
    implied: false,
    cycle: '',
    temporal: undefined,
    pattern: undefined,
    zoneNames: ['', ''],
    namesFrom: 0,
    namesUntil: 0,
  };
  const region = created.region;
  // A region with a 24-hour clock has its own when neither was asked for.
  created.cycle = region?.cycle === 'h23' && hour12 === undefined && hourCycleOpt === undefined && localeCycle === undefined
    ? 'h23'
    : resolveHourCycle(hour12, hourCycleOpt, localeCycle);
  matchFields(created);
  if (region !== undefined) {
    // A 24-hour region's time style stays padded when `hour12` asks for the other clock.
    if (region.cycle === 'h23' && timeStyle !== undefined && hour12 === true) created.askedHour = '2-digit';
    if (dateStyle === 'short') created.year = region.shortYear;
    // A region's 24-hour patterns name no part of the day.
    if (created.cycle === 'h23' && created.hour !== undefined) created.dayPeriod = undefined;
  }
  applyCalendarDefaults(created);
  if (created.hour !== undefined || created.timeStyle !== undefined) {
    setHourCycle(created);
  }
  // The locale keeps `hc` when it decided the cycle, or was not asked against one.
  const timed = created.hour !== undefined || created.timeStyle !== undefined;
  const keepsCycle = timed ? localeCycle === created.cycle : hour12 === undefined && hourCycleOpt === undefined;
  created.locale = withKeywords(resolveLocale(requested), resolved.keyword, keepsCycle ? localeCycle : undefined, numbering.keyword);
  return created;
}

function setHourCycle(s: Slots): void {
  s.hourCycle = s.cycle;
  s.hour12 = s.cycle === 'h11' || s.cycle === 'h12';
  if (s.hour !== undefined && !s.hour12) s.hour = '2-digit';
}

// Temporal's classes, as src/temporal.rs numbers them.
const PLAIN_DATE = 1;
const PLAIN_TIME = 2;
const PLAIN_DATE_TIME = 3;
const ZONED_DATE_TIME = 4;
const DURATION = 5;
const INSTANT = 6;
const PLAIN_YEAR_MONTH = 7;
const PLAIN_MONTH_DAY = 8;
const CALENDAR_ID = 15;
const TIME_ZONE_ID = 27;

/** The number of the Temporal class `value` is of, but for a Duration, which is no time. */
function temporalKind(value: unknown): number {
  if (typeof value !== 'object' || value === null) return 0;
  const kind = temporal.kind(value);
  return kind === DURATION ? 0 : kind;
}

function refuseTemporal(value: unknown): TypeError {
  return new TypeError('Invalid argument for Temporal ' + (typeof value === 'object' && value !== null ? ObjectPrototypeToString(value) : String(value)));
}

/** The slots that write `value`, of Temporal class `kind`: those fields of `s` that it has. */
function temporalSlots(s: Slots, kind: number, value: unknown): Slots {
  if (kind === ZONED_DATE_TIME) throw refuseTemporal(value);
  if (kind !== INSTANT && kind !== PLAIN_TIME) {
    const calendar = temporal.get(value, kind, CALENDAR_ID);
    if (calendar !== s.calendar && (calendar !== 'iso8601' || kind === PLAIN_YEAR_MONTH || kind === PLAIN_MONTH_DAY)) {
      throw new RangeError('Mismatched calendars.');
    }
  }
  s.temporal ??= [];
  let own = s.temporal[kind];
  if (own === undefined) {
    own = temporalFields(s, kind);
    if (!hasDateField(own) && !hasTimeField(own)) throw refuseTemporal(value);
    s.temporal[kind] = own;
  }
  return own;
}

function temporalFields(s: Slots, kind: number): Slots {
  const own = cloneSlots(s);
  const timed = kind === PLAIN_TIME || kind === PLAIN_DATE_TIME || kind === INSTANT;
  if (kind !== INSTANT) {
    own.timeZone = 'UTC';
    own.systemZone = false;
    own.timeZoneName = undefined;
  }
  if (s.implied && s.era !== undefined && kind !== PLAIN_TIME && kind !== PLAIN_MONTH_DAY) {
    // Unlike a Date's, an era alone is written alone. Those two have none.
    own.year = undefined;
    own.month = undefined;
    own.day = undefined;
  } else if (s.implied && timed) {
    // Whichever hour cycle was asked for is of no account.
    own.cycle = 'h12';
    own.hour = 'numeric';
    own.minute = '2-digit';
    own.second = '2-digit';
    setHourCycle(own);
  }
  if (!timed) {
    own.dayPeriod = undefined;
    own.hour = undefined;
    own.minute = undefined;
    own.second = undefined;
    own.fractionalSecondDigits = undefined;
    own.timeStyle = undefined;
  }
  if (kind === PLAIN_TIME || kind === PLAIN_YEAR_MONTH || kind === PLAIN_MONTH_DAY) own.weekday = undefined;
  if (kind === PLAIN_TIME || kind === PLAIN_MONTH_DAY) {
    own.era = undefined;
    own.year = undefined;
  }
  if (kind === PLAIN_TIME || kind === PLAIN_YEAR_MONTH) own.day = undefined;
  if (kind === PLAIN_TIME) {
    own.month = undefined;
    own.dateStyle = undefined;
    own.hiddenDay = false;
  }
  if (own.calendar === 'iso8601') {
    // ICU matches the pattern before the fields are dropped: a month that was beside a year
    // or a day stays padded, and only a Date's time style pads the hour.
    if (own.month === 'numeric' && own.year === undefined && own.day === undefined && (s.year !== undefined || s.day !== undefined)) {
      own.month = '2-digit';
    }
    if (own.hour === '2-digit' && own.cycle !== 'h23') own.hour = 'numeric';
  }
  return own;
}

const CLASS_NAMES = ['', 'PlainDate', 'PlainTime', 'PlainDateTime', 'ZonedDateTime', '', 'Instant', 'PlainYearMonth', 'PlainMonthDay'];

export function temporalToLocaleString(value: object, locales: unknown, options: unknown): string {
  const kind = temporal.kind(value);
  const given = copyOptions(options, `Temporal.${CLASS_NAMES[kind]}.prototype.toLocaleString called on null or undefined`);
  if (kind === ZONED_DATE_TIME) return zonedToLocaleString(value, locales, given);
  if (kind !== PLAIN_TIME && kind !== PLAIN_DATE_TIME && kind !== INSTANT && ReflectGet(given, 'timeStyle') !== undefined) {
    throw new TypeError('Invalid option : timeStyle');
  }
  if (kind === PLAIN_TIME && ReflectGet(given, 'dateStyle') !== undefined) throw new TypeError('Invalid option : dateStyle');
  const own = temporalSlots(initializeDateTimeFormat(locales, given), kind, value);
  return formatText(own, temporal.epochMilliseconds(value));
}

function zonedToLocaleString(value: object, locales: unknown, given: object): string {
  const zone = temporal.get(value, ZONED_DATE_TIME, TIME_ZONE_ID);
  if (ReflectGet(given, 'timeZone') !== undefined) throw new TypeError('Invalid time zone specified: ' + zone);
  ObjectDefineProperty(given, 'timeZone', { __proto__: null, value: zone, writable: true, enumerable: true, configurable: true });
  const s = initializeDateTimeFormat(locales, given);
  const calendar = temporal.get(value, ZONED_DATE_TIME, CALENDAR_ID);
  if (calendar !== 'iso8601' && calendar !== s.calendar) throw new RangeError('Mismatched calendars.');
  const own = temporalFields(s, INSTANT);
  if (s.implied && s.era === undefined && s.timeZoneName === undefined) own.timeZoneName = 'short';
  return formatText(own, temporal.epochMilliseconds(value));
}

/** The parts of a range, whose ends are of the same class if one is Temporal's. */
function rangeParts(s: Slots, start: unknown, end: unknown): DateTimeFormatPart[] {
  if (start === undefined || end === undefined) throw new TypeError('Invalid time value');
  const kind = temporalKind(start);
  const other = temporalKind(end);
  if (kind === 0 && other === 0) return formatRangeParts(s, toTimeValue(start), toTimeValue(end));
  if (kind !== other) throw refuseTemporal(end);
  const own = temporalSlots(s, kind, start);
  temporalSlots(s, kind, end);
  return formatRangeParts(own, temporal.epochMilliseconds(start as object), temporal.epochMilliseconds(end as object));
}

function timeClip(time: number): number {
  if (time !== time || time === Infinity || time === -Infinity || MathAbs(time) > 8.64e15) return Number('NaN');
  return time < 0 ? -MathFloor(-time) : MathFloor(time);
}

function toTimeValue(value: unknown): number {
  if (value === undefined) return timeClip(DateNow());
  let n: number;
  if (typeof value === 'number') n = value;
  else if (typeof value === 'string') n = Number(value);
  else if (typeof value === 'boolean') n = value ? 1 : 0;
  else if (value === null) n = 0;
  else if (typeof value === 'bigint') throw new TypeError('Cannot convert a BigInt value to a number');
  else if (typeof value === 'symbol') throw new TypeError('Cannot convert a Symbol value to a number');
  else n = +(value as number);
  const clipped = timeClip(n);
  if (clipped !== clipped) throw new RangeError('Invalid time value');
  return clipped;
}

function civilOf(epochMs: number, s: Slots): Civil {
  const info = zoneInfo(s.systemZone ? undefined : s.timeZone, epochMs);
  if (info === undefined) throw new RangeError('Invalid time zone specified: ' + s.timeZone);
  const local = epochMs + info[1];
  const date = new Date(local);
  return {
    year: DatePrototypeGetUTCFullYear(date),
    month: DatePrototypeGetUTCMonth(date) + 1,
    day: DatePrototypeGetUTCDate(date),
    weekday: DatePrototypeGetUTCDay(date),
    hour: DatePrototypeGetUTCHours(date),
    minute: DatePrototypeGetUTCMinutes(date),
    second: DatePrototypeGetUTCSeconds(date),
    ms: DatePrototypeGetUTCMilliseconds(date),
    offsetMs: info[1],
    daylight: info[2],
    zoneId: info[0],
    epochMs,
  };
}

function push(parts: DateTimeFormatPart[], type: string, value: string): void {
  // ICU gives literals that meet as one.
  if (type === 'literal' && parts.length > 0 && parts[parts.length - 1].type === 'literal') {
    parts[parts.length - 1].value += value;
  } else ArrayPrototypePush(parts, { type, value });
}

function monthText(month: number, width: string, region?: Region): string {
  if (width === 'long') return MONTH_LONG[month - 1];
  // Four letters outside the US and Canada.
  if (width === 'short') return month === 9 && region?.dayFirst ? 'Sept' : MONTH_SHORT[month - 1];
  if (width === 'narrow') return MONTH_NARROW[month - 1];
  if (width === '2-digit') return pad2(month);
  return '' + month;
}

function weekdayText(weekday: number, width: string): string {
  if (width === 'short') return WEEKDAY_SHORT[weekday];
  if (width === 'narrow') return WEEKDAY_NARROW[weekday];
  return WEEKDAY_LONG[weekday];
}

function dayText(day: number, width: string): string {
  return width === '2-digit' ? pad2(day) : '' + day;
}

// Without an era in the pattern too, a year before 1 is written as its era year.
function yearNumber(c: Civil): number {
  return c.year <= 0 ? 1 - c.year : c.year;
}

function yearText(c: Civil, width: string): string {
  const y = yearNumber(c);
  return width === '2-digit' ? pad2(y % 100) : '' + y;
}

/** The year, after the apostrophe that stands for its century where the pattern has one. */
function pushYear(parts: DateTimeFormatPart[], c: Civil, width: string, apostrophe: boolean): void {
  if (apostrophe) push(parts, 'literal', '’');
  push(parts, 'year', yearText(c, width));
}

function eraText(c: Civil, width: string): string {
  const index = c.year <= 0 ? 0 : 1;
  if (width === 'long') return ERA_LONG[index];
  if (width === 'narrow') return ERA_NARROW[index];
  return ERA_SHORT[index];
}

function numericMonth(width: string | undefined): boolean {
  return width === 'numeric' || width === '2-digit';
}

function textMonth(width: string | undefined): boolean {
  return width === 'long' || width === 'short' || width === 'narrow';
}

function fallbackDate(parts: DateTimeFormatPart[], s: Slots, c: Civil): void {
  if (s.year !== undefined) {
    pushYear(parts, c, s.year, s.year === '2-digit');
    if (s.era === 'short' && s.day !== undefined) {
      push(parts, 'literal', ' ');
      push(parts, 'era', eraText(c, s.era));
    }
  } else if (s.era !== undefined) {
    push(parts, 'era', eraText(c, s.era));
  } else if (s.weekday !== undefined) {
    push(parts, 'weekday', weekdayText(c.weekday, s.weekday));
  } else if (s.month !== undefined) {
    push(parts, 'month', monthText(c.month, s.month, s.region));
  } else if (s.day !== undefined) {
    push(parts, 'day', dayText(c.day, s.day));
  }
  if (s.day !== undefined && s.year !== undefined) {
    push(parts, 'literal', ' (day: ');
    push(parts, 'day', dayText(c.day, s.day));
    push(parts, 'literal', ')');
  } else if (s.month !== undefined && (s.year !== undefined || s.era !== undefined || s.weekday !== undefined)) {
    push(parts, 'literal', ' (month: ');
    push(parts, 'month', monthText(c.month, s.month, s.region));
    push(parts, 'literal', ')');
  }
}

function emitDate(parts: DateTimeFormatPart[], s: Slots, c: Civil): void {
  const w = s.weekday;
  const y = s.year;
  const m = s.month;
  const d = s.day;
  const apostropheYear = y === '2-digit' && (m === undefined || m === 'short' || m === 'narrow') &&
    !(w !== undefined && d !== undefined && (m === 'short' || m === 'narrow'));

  if (w === undefined && y === undefined && m === undefined && d !== undefined) {
    if (s.era !== 'short') {
      push(parts, 'day', dayText(c.day, d));
      return;
    }
    push(parts, 'era', eraText(c, s.era));
    push(parts, 'literal', ' (day: ');
    push(parts, 'day', dayText(c.day, d));
    push(parts, 'literal', ')');
    return;
  }
  // ICU has no pattern for an era with a month alone and spells the fields out.
  if (s.era === 'short' && w === undefined && y === undefined && d === undefined && m !== undefined) {
    push(parts, 'era', eraText(c, s.era));
    push(parts, 'literal', ' (month: ');
    push(parts, 'month', monthText(c.month, m, s.region));
    push(parts, 'literal', ')');
    return;
  }
  if (w === undefined && y === undefined && m !== undefined && d === undefined) {
    push(parts, 'month', monthText(c.month, m, s.region));
    return;
  }
  if (w === undefined && y === undefined && m !== undefined && d !== undefined) {
    push(parts, 'month', monthText(c.month, m, s.region));
    push(parts, 'literal', numericMonth(m) ? '/' : ' ');
    push(parts, 'day', dayText(c.day, d));
    return;
  }
  if (w === undefined && y !== undefined && m === undefined && d === undefined) {
    pushYear(parts, c, y, y === '2-digit');
    return;
  }
  if (w === undefined && y !== undefined && m === undefined && d !== undefined) {
    fallbackDate(parts, s, c);
    return;
  }
  if (w === undefined && y !== undefined && m !== undefined && d === undefined) {
    if (numericMonth(m)) {
      push(parts, 'month', monthText(c.month, m, s.region));
      push(parts, 'literal', '/');
      pushYear(parts, c, y, false);
    } else {
      push(parts, 'month', monthText(c.month, m, s.region));
      push(parts, 'literal', ' ');
      pushYear(parts, c, y, y === '2-digit' && (m === 'short' || m === 'narrow'));
    }
    return;
  }
  if (w === undefined && y !== undefined && m !== undefined && d !== undefined) {
    if (numericMonth(m)) {
      push(parts, 'month', monthText(c.month, m, s.region));
      push(parts, 'literal', '/');
      push(parts, 'day', dayText(c.day, d));
      push(parts, 'literal', '/');
      pushYear(parts, c, y, false);
    } else {
      push(parts, 'month', monthText(c.month, m, s.region));
      push(parts, 'literal', ' ');
      push(parts, 'day', dayText(c.day, d));
      push(parts, 'literal', ', ');
      pushYear(parts, c, y, y === '2-digit' && (m === 'short' || m === 'narrow'));
    }
    return;
  }
  if (w !== undefined && y === undefined && m === undefined && d === undefined) {
    push(parts, 'weekday', weekdayText(c.weekday, w));
    return;
  }
  if (w !== undefined && y === undefined && m === undefined && d !== undefined) {
    push(parts, 'day', dayText(c.day, d));
    push(parts, 'literal', ' ');
    push(parts, 'weekday', weekdayText(c.weekday, w));
    return;
  }
  if (w !== undefined && y === undefined && m !== undefined && d === undefined) {
    if ((w === 'long' && m === 'narrow') || (w === 'short' && (m === '2-digit' || m === 'long' || m === 'narrow'))) {
      fallbackDate(parts, s, c);
      return;
    }
    push(parts, 'weekday', weekdayText(c.weekday, w));
    push(parts, 'literal', numericMonth(m) || textMonth(m) ? ', ' : ' ');
    push(parts, 'month', monthText(c.month, m, s.region));
    return;
  }
  if (w !== undefined && y === undefined && m !== undefined && d !== undefined) {
    push(parts, 'weekday', weekdayText(c.weekday, w));
    push(parts, 'literal', ', ');
    push(parts, 'month', monthText(c.month, m, s.region));
    push(parts, 'literal', numericMonth(m) ? '/' : ' ');
    push(parts, 'day', dayText(c.day, d));
    return;
  }
  if (w !== undefined && y !== undefined && m === undefined && d === undefined) {
    push(parts, 'weekday', weekdayText(c.weekday, w));
    push(parts, 'literal', ', ');
    pushYear(parts, c, y, y === '2-digit');
    return;
  }
  if (w !== undefined && y !== undefined && m === undefined && d !== undefined) {
    push(parts, 'day', dayText(c.day, d));
    push(parts, 'literal', ' ');
    push(parts, 'weekday', weekdayText(c.weekday, w));
    push(parts, 'literal', ' ');
    pushYear(parts, c, y, y === '2-digit');
    return;
  }
  if (w !== undefined && y !== undefined && m !== undefined && d === undefined) {
    push(parts, 'weekday', weekdayText(c.weekday, w));
    push(parts, 'literal', ', ');
    if (numericMonth(m)) {
      push(parts, 'month', monthText(c.month, m, s.region));
      push(parts, 'literal', '/');
      pushYear(parts, c, y, false);
    } else {
      push(parts, 'month', monthText(c.month, m, s.region));
      push(parts, 'literal', ' ');
      pushYear(parts, c, y, y === '2-digit' && (m === 'short' || m === 'narrow'));
    }
    return;
  }
  if (w !== undefined && y !== undefined && m !== undefined && d !== undefined) {
    push(parts, 'weekday', weekdayText(c.weekday, w));
    push(parts, 'literal', ', ');
    if (numericMonth(m)) {
      push(parts, 'month', monthText(c.month, m, s.region));
      push(parts, 'literal', '/');
      push(parts, 'day', dayText(c.day, d));
      push(parts, 'literal', '/');
      pushYear(parts, c, y, false);
    } else {
      push(parts, 'month', monthText(c.month, m, s.region));
      push(parts, 'literal', ' ');
      push(parts, 'day', dayText(c.day, d));
      push(parts, 'literal', ', ');
      pushYear(parts, c, y, apostropheYear);
    }
    return;
  }
  if (s.era !== undefined && y === undefined && m !== undefined && d === undefined && w === undefined) {
    if (s.era === 'short' && m === 'short') {
      fallbackDate(parts, s, c);
      return;
    }
    push(parts, 'month', monthText(c.month, m, s.region));
    return;
  }
  fallbackDate(parts, s, c);
}

function hourValue(c: Civil, cycle: string): number {
  if (cycle === 'h11') return c.hour % 12;
  if (cycle === 'h12') return c.hour % 12 === 0 ? 12 : c.hour % 12;
  if (cycle === 'h24') return c.hour === 0 ? 24 : c.hour;
  return c.hour;
}

function dayPeriodText(c: Civil, width: string, s: Slots): string {
  // Noon is as exact as what is shown.
  const exactNoon = c.hour === 12 && (s.minute === undefined || (c.minute === 0 && (s.second === undefined || c.second === 0)));
  if (exactNoon) return width === 'narrow' ? 'n' : 'noon';
  if (c.hour < 12) return 'in the morning';
  if (c.hour < 18) return 'in the afternoon';
  if (c.hour < 21) return 'in the evening';
  return 'at night';
}

function gmtName(offsetMs: number, longForm: boolean): string {
  const sign = offsetMs < 0 ? '-' : '+';
  const abs = MathFloor(MathAbs(offsetMs) / 1000);
  const hours = MathFloor(abs / 3600);
  const minutes = MathFloor(abs / 60) % 60;
  const seconds = abs % 60;
  let text = 'GMT' + sign + (longForm ? pad2(hours) : hours);
  if (longForm || minutes !== 0 || seconds !== 0) text += ':' + pad2(minutes);
  if (seconds !== 0) text += ':' + pad2(seconds);
  return text;
}

function zoneDisplay(s: Slots, c: Civil): string {
  const style = s.timeZoneName as string;
  if (style === 'shortOffset') return gmtName(c.offsetMs, false);
  if (style === 'longOffset') return gmtName(c.offsetMs, true);
  const generic = style === 'shortGeneric' || style === 'longGeneric';
  const at = generic
    ? (style === 'longGeneric' ? 1 : 0)
    : (style === 'long' ? 2 : 0) + (c.daylight ? 1 : 0);
  const name = zoneNamesAt(c.zoneId, c.epochMs, generic).names[at];
  if (name !== '') return name;
  return gmtName(c.offsetMs, style === 'long' || style === 'longGeneric');
}

// ICU has no pattern for these: it writes the second after the rest, "6 AM UTC (second: 8)".
function secondAside(s: Slots): boolean {
  return s.hour !== undefined && s.second !== undefined && s.minute === undefined;
}

function meridiem(s: Slots, c: Civil): string {
  if (s.region === undefined) return c.hour < 12 ? 'AM' : 'PM';
  return c.hour < 12 ? s.region.am : s.region.pm;
}

/**
 * Whether a region with a 24-hour clock of its own leaves the hour beside minutes unpadded, as
 * its patterns do not: where the other fields are in two digits as asked, or it has seconds and
 * a zone. A weekday alone comes with a pattern that pads.
 */
function plainHour(s: Slots): boolean {
  if (s.region?.cycle !== 'h23' || s.askedHour === '2-digit' || s.timeStyle !== undefined || s.minute === undefined) return false;
  if (s.weekday !== undefined && s.month === undefined && s.day === undefined) return false;
  return s.exactTime || (s.second !== undefined && s.timeZoneName !== undefined && s.fractionalSecondDigits === undefined);
}

function emitTime(parts: DateTimeFormatPart[], s: Slots, c: Civil): void {
  const cycle = s.hourCycle ?? 'h12';
  const hour12 = cycle === 'h11' || cycle === 'h12';
  if (s.hour !== undefined) {
    const hv = hourValue(c, cycle);
    // A 24-hour region's time styles pad a twelve-hour clock too.
    const pads = (s.hour === '2-digit' && !plainHour(s)) || (s.timeStyle !== undefined && s.askedHour === '2-digit');
    push(parts, 'hour', pads ? pad2(hv) : '' + hv);
    if (s.minute !== undefined) {
      push(parts, 'literal', ':');
      push(parts, 'minute', s.minute === '2-digit' ? pad2(c.minute) : '' + c.minute);
      if (s.second !== undefined) {
        push(parts, 'literal', ':');
        push(parts, 'second', s.second === '2-digit' ? pad2(c.second) : '' + c.second);
        if (s.fractionalSecondDigits !== undefined) {
          push(parts, 'literal', s.region?.fraction ?? '.');
          const frac = padMs(c.ms, s.fractionalSecondDigits);
          push(parts, 'fractionalSecond', frac);
        }
      }
    } else if (s.second !== undefined) {
      if (hour12 && s.dayPeriod === undefined) {
        push(parts, 'literal', ' ');
        push(parts, 'dayPeriod', meridiem(s, c));
      }
      if (s.timeZoneName !== undefined) {
        push(parts, 'literal', ' ');
        push(parts, 'timeZoneName', zoneDisplay(s, c));
      }
      push(parts, 'literal', ' (second: ');
      push(parts, 'second', '' + c.second);
      push(parts, 'literal', ')');
      return;
    }
    if (s.dayPeriod !== undefined) {
      push(parts, 'literal', ' ');
      push(parts, 'dayPeriod', dayPeriodText(c, s.dayPeriod, s));
    } else if (hour12) {
      push(parts, 'literal', ' ');
      push(parts, 'dayPeriod', meridiem(s, c));
    }
    return;
  }
  if (s.minute !== undefined && s.second !== undefined) {
    push(parts, 'minute', pad2(c.minute));
    push(parts, 'literal', ':');
    push(parts, 'second', pad2(c.second));
    if (s.fractionalSecondDigits !== undefined) {
      push(parts, 'literal', s.region?.fraction ?? '.');
      push(parts, 'fractionalSecond', padMs(c.ms, s.fractionalSecondDigits));
    }
    return;
  }
  if (s.minute !== undefined) {
    push(parts, 'minute', '' + c.minute);
    return;
  }
  if (s.second !== undefined) {
    push(parts, 'second', '' + c.second);
    if (s.fractionalSecondDigits !== undefined) {
      push(parts, 'literal', s.region?.fraction ?? '.');
      push(parts, 'fractionalSecond', padMs(c.ms, s.fractionalSecondDigits));
    }
    return;
  }
  if (s.fractionalSecondDigits !== undefined) {
    push(parts, 'fractionalSecond', padMs(c.ms, s.fractionalSecondDigits));
    return;
  }
  if (s.dayPeriod !== undefined) {
    push(parts, 'dayPeriod', dayPeriodText(c, s.dayPeriod, s));
  }
}

function padMs(ms: number, digits: number): string {
  let text = '' + ms;
  while (text.length < 3) text = '0' + text;
  return StringPrototypeSlice(text, 0, digits);
}

function dateTimeGlue(s: Slots): string {
  if (s.dateStyle !== undefined) return s.dateStyle === 'full' || s.dateStyle === 'long' ? ' at ' : ', ';
  if (s.month === 'long') return ' at ';
  // ICU has patterns of its own for a weekday with an ordinary time.
  const weekdayAlone = s.weekday !== undefined && s.era === undefined && s.year === undefined && s.month === undefined &&
    (s.day === undefined || s.hiddenDay);
  // An hour of a 24-hour clock without minutes is not one of them.
  const twelve = s.hourCycle === undefined || s.hourCycle === 'h11' || s.hourCycle === 'h12';
  const ordinaryTime = s.hour !== undefined && (s.minute !== undefined || (s.second === undefined && twelve)) &&
    s.fractionalSecondDigits === undefined && s.timeZoneName === undefined;
  // India keeps the comma after a weekday.
  return weekdayAlone && ordinaryTime && !(s.region?.am === 'AM') ? ' ' : ', ';
}

declare function __vela_native(
  name: 'dateFormat', zone: string | undefined, epochMs: number, pattern: string, standard: string, daylight: string,
): string | undefined;

function preparePattern(s: Slots): string {
  const style = s.timeZoneName;
  const long = style === 'long' || style === 'longOffset' || style === 'longGeneric';
  // The native writer knows only the Gregorian calendar and Latin digits, "AM" and "Sep".
  const spelled = s.region !== undefined && ((s.region.dayFirst && s.month === 'short') ||
    (s.region.am !== 'AM' && (s.hourCycle === 'h11' || s.hourCycle === 'h12')));
  if (s.calendar !== 'gregory' || s.numberingSystem !== 'latn' || spelled) {
    s.pattern = '';
    return s.pattern;
  }
  // Periods like "in the morning" depend on the hour, eras on the year.
  const pattern = s.dayPeriod !== undefined || s.era !== undefined
    ? undefined
    : patternOf(partsOfCivil(s, { ...PROBE, offsetMs: 0, daylight: false, zoneId: 'UTC', epochMs: 0 }), s.hourCycle, long);
  s.pattern = pattern ?? '';
  return s.pattern;
}

/** The names the native writer is given at `epochMs`, looked up again only when they change. */
function writerNames(s: Slots, epochMs: number): [standard: string, daylight: string] {
  if (epochMs >= s.namesFrom && epochMs < s.namesUntil) return s.zoneNames;
  const style = s.timeZoneName;
  const generic = style === 'shortGeneric' || style === 'longGeneric';
  if (!generic && style !== 'short' && style !== 'long') {
    s.namesFrom = -Infinity;
    s.namesUntil = Infinity;
    return s.zoneNames;
  }
  const span = zoneNamesAt(s.timeZone, epochMs, generic);
  const at = style === 'longGeneric' ? 1 : style === 'long' ? 2 : 0;
  s.zoneNames = [span.names[at], span.names[generic ? at : at + 1]];
  s.namesFrom = span.from;
  s.namesUntil = span.until;
  return s.zoneNames;
}

function formatText(s: Slots, epochMs: number): string {
  const pattern = s.pattern ?? preparePattern(s);
  if (pattern !== '') {
    const names = writerNames(s, epochMs);
    const text = __vela_native('dateFormat', s.systemZone ? undefined : s.timeZone, epochMs, pattern, names[0], names[1]);
    if (text !== undefined) return text;
  }
  return joinParts(formatPartsOf(s, epochMs));
}

function formatPartsOf(s: Slots, epochMs: number): DateTimeFormatPart[] {
  return partsOfCivil(s, civilOf(epochMs, s));
}

function writesAsGregorian(calendar: string): boolean {
  return calendar !== 'iso8601' && calendar !== 'hebrew' && calendar !== 'chinese' && calendar !== 'dangi';
}

function partsOfCivil(s: Slots, c: Civil): DateTimeFormatPart[] {
  const region = s.region;
  const parts: DateTimeFormatPart[] = [];
  const dated = s.hiddenDay ? { ...s, day: undefined } : s;
  if (s.calendar !== 'gregory') {
    if (hasDateField(dated) || dated.era !== undefined) emitCalendarDate(parts, dated, c.year, c.month, c.day, c.weekday);
  } else if (hasDateField(dated) || s.era !== undefined) {
    emitDate(parts, dated, c);
    if (region !== undefined) regionDate(parts, region, dated);
  }
  // The calendars with Gregorian patterns are written as the region writes its dates.
  if (region !== undefined && region.dayFirst && s.calendar !== 'gregory' && writesAsGregorian(s.calendar) &&
      (region.order === 'dmy' || textMonth(s.month))) {
    regionDate(parts, region, dated);
  }
  if (s.calendar === 'gregory' && s.era !== undefined && parts.length > 0) {
    let hasEra = false;
    for (let i = 0; i < parts.length; i++) if (parts[i].type === 'era') hasEra = true;
    if (!hasEra) {
      // A weekday alone takes it after a comma.
      const weekdayAlone = dated.weekday !== undefined && dated.year === undefined && dated.month === undefined &&
        dated.day === undefined;
      push(parts, 'literal', weekdayAlone ? ', ' : ' ');
      push(parts, 'era', eraText(c, s.era));
    }
  }
  const dateLength = parts.length;
  const timed = hasTimeField(s);
  if (timed) {
    if (dateLength > 0) push(parts, 'literal', dateTimeGlue(s));
    emitTime(parts, s, c);
  }
  // An hour and second without a minute have the zone inside.
  if (s.timeZoneName !== undefined && s.dayPeriod !== undefined && s.hour === undefined && s.minute === undefined &&
      s.second === undefined && s.fractionalSecondDigits === undefined) {
    // ICU has no pattern for a day period with a zone: it puts the period aside.
    parts.length = dateLength;
    if (dateLength > 0) push(parts, 'literal', dateTimeGlue(s));
    push(parts, 'timeZoneName', zoneDisplay(s, c));
    push(parts, 'literal', ' ├AM/PM: ');
    push(parts, 'dayPeriod', dayPeriodText(c, s.dayPeriod, s));
    push(parts, 'literal', '┤');
  } else if (s.timeZoneName !== undefined && !secondAside(s)) {
    push(parts, 'literal', timed || dateLength === 0 ? ' ' : dateTimeGlue(s));
    push(parts, 'timeZoneName', zoneDisplay(s, c));
  }
  if (s.numberingSystem !== 'latn') localizeDateParts(parts, s.numberingSystem);
  return parts;
}

function joinParts(parts: DateTimeFormatPart[]): string {
  let out = '';
  for (let i = 0; i < parts.length; i++) out += parts[i].value;
  return out;
}

function markSource(parts: DateTimeFormatPart[], source: string): DateTimeFormatPart[] {
  const out: DateTimeFormatPart[] = [];
  for (let i = 0; i < parts.length; i++) {
    ArrayPrototypePush(out, { type: parts[i].type, value: parts[i].value, source });
  }
  return out;
}

const RANGE_SEP = '\u2009\u2013\u2009';

function sameCivilDay(a: Civil, b: Civil): boolean {
  return a.year === b.year && a.month === b.month && a.day === b.day;
}

function cloneSlots(s: Slots): Slots {
  return {
    locale: s.locale,
    calendar: s.calendar,
    region: s.region,
    askedHour: s.askedHour,
    exactTime: s.exactTime,
    numberingSystem: s.numberingSystem,
    timeZone: s.timeZone,
    systemZone: s.systemZone,
    hourCycle: s.hourCycle,
    hour12: s.hour12,
    weekday: s.weekday,
    era: s.era,
    year: s.year,
    month: s.month,
    day: s.day,
    hiddenDay: s.hiddenDay,
    dayPeriod: s.dayPeriod,
    hour: s.hour,
    minute: s.minute,
    second: s.second,
    fractionalSecondDigits: s.fractionalSecondDigits,
    timeZoneName: s.timeZoneName,
    dateStyle: s.dateStyle,
    timeStyle: s.timeStyle,
    boundFormat: undefined,
    implied: s.implied,
    cycle: s.cycle,
    temporal: undefined,
    pattern: undefined,
    zoneNames: ['', ''],
    namesFrom: 0,
    namesUntil: 0,
  };
}

// The fields a range can differ in, coarsest first, as ICU compares them.
const ERA = 0;
const YEAR = 1;
const MONTH = 2;
const DAY = 3;
const HOUR = 4;
const MINUTE = 5;
const SECOND = 6;
const FRACTION = 7;
const NOTHING = 8;

/** The coarsest field in which two ends differ, as far as `s` can write it. */
function differingField(s: Slots, a: Civil, b: Civil): number {
  if ((a.year <= 0) !== (b.year <= 0)) return ERA;
  if (a.year !== b.year) return YEAR;
  if (a.month !== b.month) return MONTH;
  if (a.day !== b.day) return DAY;
  if (a.hour !== b.hour) return HOUR;
  if (a.minute !== b.minute) return MINUTE;
  if (a.second !== b.second) return SECOND;
  const digits = s.fractionalSecondDigits;
  return digits !== undefined && padMs(a.ms, digits) !== padMs(b.ms, digits) ? FRACTION : NOTHING;
}

/** The finest field `s` shows: ends that differ only below it are one value. A day period does not count. */
function finestField(s: Slots): number {
  if (s.fractionalSecondDigits !== undefined) return FRACTION;
  if (s.second !== undefined) return SECOND;
  if (s.minute !== undefined) return MINUTE;
  if (s.hour !== undefined) return HOUR;
  if (s.day !== undefined || s.weekday !== undefined) return DAY;
  if (s.month !== undefined) return MONTH;
  if (s.year !== undefined) return YEAR;
  if (s.era !== undefined && s.dayPeriod !== undefined) return ERA;
  // Only a day period, a zone name or an era: the date comes with it.
  return DAY;
}

/** The year, month and day of `c` as its calendar counts them, to compare ends by. */
function inCalendar(c: Civil, calendar: string): void {
  const date = calendarFields(c.year, c.month, c.day, calendar);
  c.year = date.year;
  c.month = date.month;
  c.day = date.day;
}

function partIndex(parts: DateTimeFormatPart[], type: string): number {
  for (let i = 0; i < parts.length; i++) if (parts[i].type === type) return i;
  return -1;
}

function appendRange(out: DateTimeFormatPart[], parts: DateTimeFormatPart[], from: number, to: number, source: string): void {
  for (let i = from; i < to; i++) ArrayPrototypePush(out, { type: parts[i].type, value: parts[i].value, source });
}

/**
 * The ends of a range in the Chinese or Korean calendar that are told apart by their year:
 * beside a month in words by its name, and else by its number in the sixty-year cycle.
 */
function cycleYear(parts: DateTimeFormatPart[], s: Slots, related: number): DateTimeFormatPart[] {
  const out: DateTimeFormatPart[] = [];
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i];
    if (part.type !== 'relatedYear') {
      ArrayPrototypePush(out, part);
      continue;
    }
    if (numericMonth(s.month as string)) ArrayPrototypePush(out, { type: 'year', value: '' + yearInCycle(related), source: part.source });
    else ArrayPrototypePush(out, { type: 'yearName', value: yearNameOf(related), source: part.source });
    // The name in parentheses would repeat it.
    if (i + 2 < parts.length && parts[i + 2].type === 'yearName') {
      i += 3;
      // The closing parenthesis may have the range's separator with it.
      const after = StringPrototypeSlice(parts[i].value, 1);
      if (after !== '') ArrayPrototypePush(out, { type: 'literal', value: after, source: parts[i].source });
    }
  }
  return out;
}

/** A Hebrew date with its era has the month before the day in a range. */
function monthBeforeDay(parts: DateTimeFormatPart[]): boolean {
  const day = partIndex(parts, 'day');
  const month = partIndex(parts, 'month');
  if (day < 0 || month < day) return false;
  const first = parts[day];
  parts[day] = parts[month];
  parts[month] = first;
  if (month + 2 < parts.length && parts[month + 2].type === 'year') parts[month + 1].value = ', ';
  return true;
}

/**
 * A range of dates of another calendar. The era is written once, a year both ends have after
 * a month in words too, and so is a month with no weekday before it.
 */
function calendarRangeParts(s: Slots, a: Civil, b: Civil, startMs: number, endMs: number): DateTimeFormatPart[] {
  const told = toldApart(s, a, b);
  const cyclic = s.calendar === 'chinese' || s.calendar === 'dangi';
  if (cyclic) {
    // A month in words alone tells the year by its name; an added year does too.
    const named = s.month === 'long' && s.day === undefined && s.year !== undefined;
    if (named || (!s.implied && told.year !== s.year)) {
      const parts = fullRangeParts(told, startMs, endMs);
      let split = 0;
      while (split < parts.length && parts[split].source !== 'endRange') split++;
      const out = cycleYear(ArrayPrototypeSlice(parts, 0, split), told, a.year);
      const rest = cycleYear(ArrayPrototypeSlice(parts, split), told, b.year);
      for (let i = 0; i < rest.length; i++) ArrayPrototypePush(out, rest[i]);
      return out;
    }
    // A written year is not collapsed.
    if (s.year !== undefined || s.implied) return fullRangeParts(s, startMs, endMs);
  }
  s = told;
  const hebrew = s.calendar === 'hebrew';
  const start = formatPartsOf(s, startMs);
  const end = formatPartsOf(s, endMs);
  // With an era, or a long month and no year, a Hebrew range has the month before the day.
  let swapped = false;
  if (hebrew && ((s.era !== undefined && s.year !== undefined) || (s.month === 'long' && s.year === undefined))) {
    swapped = monthBeforeDay(start);
    monthBeforeDay(end);
  }
  // Hebrew months are named where other calendars have numbers.
  const textual = textMonth(s.month) || (hebrew && s.month !== undefined && (s.day !== undefined || s.year !== undefined));
  const day = partIndex(start, 'day');
  const year = partIndex(start, 'year');
  const month = partIndex(start, 'month');
  const era = partIndex(start, 'era');
  const sameYear = textual && a.year === b.year && month >= 0 && year > 0 &&
    !(s.month === 'narrow' && s.weekday !== undefined && s.day === undefined);
  // What the end writes for both.
  let tail = 0;
  if (sameYear) tail = start.length - year + 1;
  else if (!cyclic && !(hebrew && s.year === undefined) && era > 0 && era === start.length - 1 && start[era].value === end[end.length - 1].value) tail = 2;
  const sameMonth = textual && day >= 0 && month >= 0 && s.weekday === undefined && a.month === b.month && a.year === b.year &&
    !(hebrew && s.era !== undefined && s.year === undefined);
  // The Hebrew calendar writes the day first.
  if (sameMonth && month > day) tail = start.length - day - 1;
  if (tail === 0 && !sameMonth) {
    let parts: DateTimeFormatPart[];
    if (swapped) {
      parts = [];
      appendRange(parts, start, 0, start.length, 'startRange');
      ArrayPrototypePush(parts, { type: 'literal', value: RANGE_SEP, source: 'shared' });
      appendRange(parts, end, 0, end.length, 'endRange');
    } else {
      parts = fullRangeParts(s, startMs, endMs);
    }
    // Hebrew years that differ have their era written after both.
    if (hebrew && s.era === undefined && s.month === undefined && s.day === undefined && s.weekday === undefined && a.year !== b.year) {
      ArrayPrototypePush(parts, { type: 'literal', value: ' ', source: 'shared' });
      ArrayPrototypePush(parts, { type: 'era', value: 'AM', source: 'shared' });
    }
    return parts;
  }
  const out: DateTimeFormatPart[] = [];
  const shared = sameMonth && month < day ? day : 0;
  appendRange(out, start, 0, shared, 'shared');
  appendRange(out, start, shared, start.length - tail, 'startRange');
  ArrayPrototypePush(out, { type: 'literal', value: RANGE_SEP, source: 'shared' });
  const from = shared === 0 ? 0 : partIndex(end, 'day');
  appendRange(out, end, from, end.length - tail, 'endRange');
  appendRange(out, end, end.length - tail, end.length, 'shared');
  return out;
}

/** ISO 8601 writes the year first: what both ends begin with is written once. */
function isoRangeParts(s: Slots, a: Civil, b: Civil, startMs: number, endMs: number): DateTimeFormatPart[] {
  const start = formatPartsOf(s, startMs);
  const end = formatPartsOf(s, endMs);
  const textual = textMonth(s.month);
  const month = partIndex(start, 'month');
  const day = partIndex(start, 'day');
  const sameYear = textual && month >= 0 && a.year === b.year && partIndex(start, 'year') >= 0;
  const sameMonth = textual && month >= 0 && day >= 0 && s.weekday === undefined && a.year === b.year && a.month === b.month;
  let head = partIndex(start, 'era') === 0 && a.year > 0 === b.year > 0 ? 2 : 0;
  if (sameYear) head = month;
  if (sameMonth) head = day;
  // Years alone join with a bare dash.
  if (head === 0 && (month >= 0 || day >= 0)) return fullRangeParts(s, startMs, endMs);
  const out: DateTimeFormatPart[] = [];
  appendRange(out, start, 0, head, 'shared');
  appendRange(out, start, head, start.length, 'startRange');
  const tight = sameMonth || (sameYear && day < 0) || (month < 0 && day < 0 && start.length > 0);
  ArrayPrototypePush(out, { type: 'literal', value: tight ? '–' : RANGE_SEP, source: 'shared' });
  appendRange(out, end, head, end.length, 'endRange');
  return out;
}

function append(out: DateTimeFormatPart[], parts: DateTimeFormatPart[], source: string): void {
  for (let i = 0; i < parts.length; i++) {
    ArrayPrototypePush(out, { type: parts[i].type, value: parts[i].value, source });
  }
}

function formatRangeParts(s: Slots, startMs: number, endMs: number): DateTimeFormatPart[] {
  let parts = latinRangeParts(s, startMs, endMs);
  // A range of a two-digit year has no apostrophe.
  if (s.year === '2-digit') parts = withoutApostrophes(parts);
  if (s.weekday !== undefined && s.month !== undefined && s.day === undefined && s.year === undefined) parts = joinedMonth(parts);
  // What a range writes itself is in Latin digits.
  if (s.numberingSystem !== 'latn') localizeDateParts(parts, s.numberingSystem);
  return parts;
}

function withoutApostrophes(parts: DateTimeFormatPart[]): DateTimeFormatPart[] {
  let ranged = false;
  for (let i = 0; i < parts.length; i++) if (parts[i].source !== 'shared') ranged = true;
  if (!ranged) return parts;
  const out: DateTimeFormatPart[] = [];
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i];
    const last = part.value.length - 1;
    if (part.type === 'literal' && part.value[last] === '’') {
      if (last === 0) continue;
      part.value = StringPrototypeSlice(part.value, 0, last);
    }
    ArrayPrototypePush(out, part);
  }
  return out;
}

/**
 * ICU has no interval pattern for dates with an era and no year, or a weekday and day with no
 * month: the two are written whole.
 */
function writtenWhole(s: Slots): boolean {
  return !hasTimeField(s) && ((s.era !== undefined && s.year === undefined) ||
    (s.weekday !== undefined && s.day !== undefined && s.month === undefined));
}

/**
 * A range has interval patterns of its own: in them a padded day, month or twelve-hour hour
 * is plain, and a zone written as an offset is left out.
 */
function rangeSlots(s: Slots, sameDay: boolean): Slots {
  if (s.calendar !== 'gregory') return s;
  const timed = hasTimeField(s);
  // ICU has no interval pattern for an era with no year, or a weekday and day with no month:
  // the two dates are written whole.
  if (writtenWhole(s)) return s;
  // Two days written with their dates keep the zone.
  const offset = (s.timeZoneName === 'shortOffset' || s.timeZoneName === 'longOffset') &&
    (!timed || sameDay || (!hasDateField(s) && s.era === undefined));
  const hour = timed && s.hour === '2-digit' && (s.cycle === 'h12' || s.cycle === 'h11');
  const day = !timed && s.day === '2-digit';
  const month = !timed && s.month === '2-digit' && (s.day !== undefined || s.year !== undefined);
  if (!offset && !hour && !day && !month) return s;
  const out = cloneSlots(s);
  if (offset) out.timeZoneName = undefined;
  if (hour) out.hour = 'numeric';
  if (day) out.day = 'numeric';
  if (month) out.month = 'numeric';
  return out;
}

/** A range writes a weekday and month with a comma, where one date has "(month: …)". */
function joinedMonth(parts: DateTimeFormatPart[]): DateTimeFormatPart[] {
  let ranged = false;
  for (let i = 0; i < parts.length; i++) if (parts[i].source !== 'shared') ranged = true;
  if (!ranged) return parts;
  const out: DateTimeFormatPart[] = [];
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i];
    if (part.type === 'literal' && part.value === ' (month: ') part.value = ', ';
    else if (part.type === 'literal' && StringPrototypeStartsWith(part.value, ')')) {
      part.value = StringPrototypeSlice(part.value, 1);
      if (part.value === '') continue;
    }
    ArrayPrototypePush(out, part);
  }
  return out;
}

function latinRangeParts(s: Slots, startMs: number, endMs: number): DateTimeFormatPart[] {
  const a = civilOf(startMs, s);
  const b = civilOf(endMs, s);
  if (s.calendar !== 'gregory') {
    inCalendar(a, s.calendar);
    inCalendar(b, s.calendar);
  }
  const differs = differingField(s, a, b);
  if (differs > finestField(s)) return markSource(formatPartsOf(s, startMs), 'shared');
  s = rangeSlots(s, differs > DAY);
  // ISO 8601 pads a time style's hour, but not in a range.
  if (s.calendar === 'iso8601' && s.hour === '2-digit' && s.timeStyle !== undefined && s.hourCycle !== 'h23') {
    s = cloneSlots(s);
    s.hour = 'numeric';
  }
  if (s.calendar === 'gregory' && writtenWhole(s)) return fullRangeParts(toldApart(s, a, b), startMs, endMs);
  if (!hasTimeField(s)) return dateRangeParts(s, a, b, startMs, endMs);
  if (differs <= DAY) return fullRangeParts(datedSlots(s, differs), startMs, endMs);
  if (!hasDateField(s)) return timeRangeParts(s, a, b, startMs, endMs, false);
  // The date once, then the range of the times.
  const dateSlots = cloneSlots(s);
  dateSlots.hour = undefined;
  dateSlots.minute = undefined;
  dateSlots.second = undefined;
  dateSlots.fractionalSecondDigits = undefined;
  dateSlots.dayPeriod = undefined;
  dateSlots.timeZoneName = undefined;
  dateSlots.timeStyle = undefined;
  const out = markSource(formatPartsOf(dateSlots, startMs), 'shared');
  if (out.length > 0 && out[out.length - 1].type === 'literal') out[out.length - 1].value += ', ';
  else ArrayPrototypePush(out, { type: 'literal', value: ', ', source: 'shared' });
  const timeSlots = cloneSlots(s);
  timeSlots.weekday = undefined;
  timeSlots.era = undefined;
  timeSlots.year = undefined;
  timeSlots.month = undefined;
  timeSlots.day = undefined;
  timeSlots.dateStyle = undefined;
  const times = timeRangeParts(timeSlots, a, b, startMs, endMs, true);
  for (let i = 0; i < times.length; i++) ArrayPrototypePush(out, times[i]);
  return out;
}

/** An hour, with or without minutes: what ICU has interval patterns for. */
function hasIntervalTime(s: Slots): boolean {
  // It has none for a day period with a zone name.
  return s.hour !== undefined && s.second === undefined && s.fractionalSecondDigits === undefined &&
    (s.dayPeriod === undefined || s.timeZoneName === undefined);
}

/** The slots for ends on different days: each is written whole, with the date it needs to be told apart. */
function datedSlots(s: Slots, differs: number): Slots {
  const dated = hasDateField(s) || s.era !== undefined;
  // Another era is told apart by the era alone.
  if (differs === ERA && s.era !== undefined) return s;
  if (dated && !hasIntervalTime(s)) return s;
  // What is added is the differing field, where the pattern does not name it, and those below.
  let year = false;
  let month = false;
  let day = false;
  if (!dated) year = month = day = true;
  else if (differs <= YEAR) year = month = day = s.year === undefined;
  else if (differs === MONTH) {
    month = s.month === undefined;
    day = month || s.year === undefined;
  } else day = true;
  const out = cloneSlots(s);
  if (year) out.year ??= 'numeric';
  if (month) out.month ??= 'numeric';
  if (day) out.day ??= 'numeric';
  return out;
}

function fullRangeParts(s: Slots, startMs: number, endMs: number): DateTimeFormatPart[] {
  const out: DateTimeFormatPart[] = [];
  append(out, formatPartsOf(s, startMs), 'startRange');
  const last = out.length - 1;
  // A literal that ends the start is one with the separator.
  if (out[last].type === 'literal') out[last] = { type: 'literal', value: out[last].value + RANGE_SEP, source: 'shared' };
  else ArrayPrototypePush(out, { type: 'literal', value: RANGE_SEP, source: 'shared' });
  append(out, formatPartsOf(s, endMs), 'endRange');
  const end = out[out.length - 1];
  if (end.type === 'literal') end.source = 'shared';
  return out;
}

/** `dated`: the date was written before the times. */
function timeRangeParts(
  s: Slots, a: Civil, b: Civil, startMs: number, endMs: number, dated: boolean,
): DateTimeFormatPart[] {
  const interval = hasIntervalTime(s);
  let ends = s;
  // A long zone name is written short in a range that shares anything.
  if ((dated || interval) && (s.timeZoneName === 'long' || s.timeZoneName === 'longGeneric')) {
    ends = cloneSlots(s);
    ends.timeZoneName = s.timeZoneName === 'long' ? 'short' : 'shortGeneric';
  }
  if (!interval) return fullRangeParts(ends, startMs, endMs);
  const unzoned = cloneSlots(ends);
  unzoned.timeZoneName = undefined;
  const start = formatPartsOf(unzoned, startMs);
  const end = formatPartsOf(ends, endMs);
  const cycle = s.hourCycle ?? 'h12';
  const samePeriod = (cycle === 'h11' || cycle === 'h12') && (a.hour < 12) === (b.hour < 12);
  let cut = start.length;
  if (samePeriod) {
    while (cut > 0 && (start[cut - 1].type === 'dayPeriod' || start[cut - 1].value === ' ')) cut--;
  }
  // The day period, when both ends have the same one, and the zone follow both.
  let shared = end.length;
  for (let i = 0; i < end.length; i++) {
    if (end[i].type === 'timeZoneName' || (samePeriod && end[i].type === 'dayPeriod')) {
      shared = i - 1;
      break;
    }
  }
  const out: DateTimeFormatPart[] = [];
  for (let i = 0; i < cut; i++) ArrayPrototypePush(out, { type: start[i].type, value: start[i].value, source: 'startRange' });
  ArrayPrototypePush(out, { type: 'literal', value: RANGE_SEP, source: 'shared' });
  for (let i = 0; i < end.length; i++) {
    ArrayPrototypePush(out, { type: end[i].type, value: end[i].value, source: i < shared ? 'endRange' : 'shared' });
  }
  return out;
}

function dateRangeParts(s: Slots, a: Civil, b: Civil, startMs: number, endMs: number): DateTimeFormatPart[] {
  if (s.calendar === 'iso8601') return isoRangeParts(toldApart(s, a, b), a, b, startMs, endMs);
  if (s.calendar !== 'gregory') return calendarRangeParts(s, a, b, startMs, endMs);
  // An era both ends have follows a range that names years.
  if (s.era !== undefined && s.year !== undefined && s.timeZoneName === undefined && (a.year <= 0) === (b.year <= 0)) {
    const plain = cloneSlots(s);
    plain.era = undefined;
    const out = dateRangeParts(plain, a, b, startMs, endMs);
    ArrayPrototypePush(out, { type: 'literal', value: ' ', source: 'shared' });
    ArrayPrototypePush(out, { type: 'era', value: eraText(a, s.era), source: 'shared' });
    return out;
  }
  const out: DateTimeFormatPart[] = [];
  if (s.timeZoneName === undefined && s.month !== undefined && textMonth(s.month) && s.day !== undefined && s.year !== undefined && a.year === b.year) {
    if (a.month === b.month) {
      if (s.weekday !== undefined) {
        push(out, 'weekday', weekdayText(a.weekday, s.weekday));
        push(out, 'literal', ', ');
      }
      push(out, 'month', monthText(a.month, s.month));
      push(out, 'literal', ' ');
      push(out, 'day', dayText(a.day, s.day));
      push(out, 'literal', RANGE_SEP);
      if (s.weekday !== undefined) {
        push(out, 'weekday', weekdayText(b.weekday, s.weekday));
        push(out, 'literal', ', ');
        push(out, 'month', monthText(b.month, s.month));
        push(out, 'literal', ' ');
      }
      push(out, 'day', dayText(b.day, s.day));
      push(out, 'literal', ', ');
      push(out, 'year', yearText(a, s.year));
      return tagCollapsed(out, a, b, s);
    }
    const startParts = formatPartsOf({ ...s, boundFormat: undefined, year: undefined }, startMs);
    for (let i = 0; i < startParts.length; i++) ArrayPrototypePush(out, startParts[i]);
    push(out, 'literal', RANGE_SEP);
    const endParts = formatPartsOf(s, endMs);
    for (let i = 0; i < endParts.length; i++) ArrayPrototypePush(out, endParts[i]);
    const tagged = tagRange(out, startParts.length);
    // The year, written once, and what joins it on belong to both.
    for (let i = tagged.length - 1; i > 0; i--) {
      if (tagged[i].type !== 'year') continue;
      tagged[i].source = 'shared';
      tagged[i - 1].source = 'shared';
      break;
    }
    return tagged;
  }

  if (s.timeZoneName === undefined && s.month !== undefined && textMonth(s.month) && s.day !== undefined && s.year === undefined && s.weekday === undefined && a.year === b.year) {
    if (a.month === b.month) {
      push(out, 'month', monthText(a.month, s.month));
      push(out, 'literal', ' ');
      push(out, 'day', dayText(a.day, s.day));
      push(out, 'literal', RANGE_SEP);
      push(out, 'day', dayText(b.day, s.day));
      return tagCollapsed(out, a, b, s);
    }
    return fullRangeParts(s, startMs, endMs);
  }

  if (s.timeZoneName === undefined && s.month !== undefined && textMonth(s.month) && s.year !== undefined && s.day === undefined && s.weekday === undefined && a.year === b.year && a.month !== b.month) {
    push(out, 'month', monthText(a.month, s.month));
    push(out, 'literal', RANGE_SEP);
    push(out, 'month', monthText(b.month, s.month));
    push(out, 'literal', ' ');
    push(out, 'year', yearText(a, s.year));
    return tagCollapsed(out, a, b, s);
  }

  return fullRangeParts(toldApart(s, a, b), startMs, endMs);
}

/** A day of the month is told apart by the month and year it is in. */
function toldApart(s: Slots, a: Civil, b: Civil): Slots {
  const plain = s.day !== undefined && s.year === undefined && s.timeZoneName === undefined && s.era === undefined &&
    (s.month !== undefined || s.weekday === undefined);
  const year = plain && a.year !== b.year;
  if (!year && !(plain && s.month === undefined && a.month !== b.month)) return s;
  const out = cloneSlots(s);
  out.month ??= 'numeric';
  if (year) out.year = 'numeric';
  return out;
}

function tagRange(parts: DateTimeFormatPart[], startLen: number): DateTimeFormatPart[] {
  const out: DateTimeFormatPart[] = [];
  for (let i = 0; i < parts.length; i++) {
    let source = 'shared';
    if (i < startLen) source = 'startRange';
    else if (parts[i].value === RANGE_SEP) source = 'shared';
    else source = 'endRange';
    ArrayPrototypePush(out, { type: parts[i].type, value: parts[i].value, source });
  }
  return out;
}

// The source of each part of a collapsed range: a field written once is shared, and a
// literal belongs to an end only when both its neighbours do.
function tagCollapsed(parts: DateTimeFormatPart[], a: Civil, b: Civil, s: Slots): DateTimeFormatPart[] {
  const sources: string[] = [];
  let seenSep = false;
  for (let i = 0; i < parts.length; i++) {
    const type = parts[i].type;
    let source = 'shared';
    if (parts[i].value === RANGE_SEP) {
      seenSep = true;
    } else if (type === 'day' || type === 'weekday' ||
        (type === 'month' && (a.month !== b.month || s.weekday !== undefined)) ||
        (type === 'year' && a.year !== b.year)) {
      source = seenSep ? 'endRange' : 'startRange';
    }
    ArrayPrototypePush(sources, source);
  }
  const out: DateTimeFormatPart[] = [];
  for (let i = 0; i < parts.length; i++) {
    const p = parts[i];
    let source = sources[i];
    if (p.type === 'literal' && i > 0 && i + 1 < parts.length && sources[i - 1] === sources[i + 1]) source = sources[i - 1];
    ArrayPrototypePush(out, { type: p.type, value: p.value, source });
  }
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
  throw new TypeError(`Method Intl.DateTimeFormat.prototype.${method} called on incompatible receiver ${receiverText(thisValue)}`);
}

function unwrapFormat(thisValue: unknown): Slots {
  if (thisValue !== null && (typeof thisValue === 'object' || typeof thisValue === 'function')) {
    const found = slots.get(thisValue as object);
    if (found !== undefined) return found;
  }
  throw new TypeError('Method UnwrapDateTimeFormat called on incompatible receiver ' + receiverText(thisValue));
}

const STYLES = ['dateStyle', 'timeStyle'] as const;
const FIELDS = [
  'weekday', 'era', 'year', 'month', 'day', 'dayPeriod', 'hour', 'minute', 'second', 'fractionalSecondDigits', 'timeZoneName',
] as const;

export function resolvedDateOptions(s: Slots): Record<string, unknown> {
  const out: Record<string, unknown> = {
    locale: s.locale,
    calendar: s.calendar,
    numberingSystem: s.numberingSystem,
    timeZone: s.timeZone,
  };
  // Defined, not set: a program may have put setters on Object.prototype.
  const define = (name: string, value: unknown): void => {
    if (value === undefined) return;
    ObjectDefineProperty(out, name, { __proto__: null, value, writable: true, enumerable: true, configurable: true });
  };
  define('hourCycle', s.hourCycle);
  if (s.hourCycle !== undefined) define('hour12', s.hour12);
  const names = s.dateStyle !== undefined || s.timeStyle !== undefined ? STYLES : FIELDS;
  for (let i = 0; i < names.length; i++) define(names[i], s[names[i]]);
  // A region's numeric date pads what was asked for as numeric.
  const region = s.region;
  if (region !== undefined && s.dateStyle === undefined && s.timeStyle === undefined) {
    if (numericMonth(s.month) && (s.day !== undefined || s.year !== undefined)) {
      const widths = regionWidths(region, s);
      if (widths.month) out.month = '2-digit';
      if (widths.day && s.day !== undefined) out.day = '2-digit';
    } else if (region.dayFirst && textMonth(s.month) && padsTextualDay(region, s)) {
      out.day = '2-digit';
    }
    if (s.hour !== undefined && plainHour(s)) out.hour = 'numeric';
  }
  return out;
}

export function createDateTimeFormat(newTarget: Function, locales: unknown, options: unknown): object {
  const protoRaw = ReflectGet(newTarget, 'prototype');
  const proto = protoRaw !== null && (typeof protoRaw === 'object' || typeof protoRaw === 'function')
    ? protoRaw as object
    : DateTimeFormatPrototype;
  const object = ObjectCreate(proto) as object;
  slots.set(object, initializeDateTimeFormat(locales, options));
  return object;
}

export const DateTimeFormatPrototype: object = {};

export function installDateTimeFormatPrototype(prototype: object, DateTimeFormat: Function): void {
  const methods = {
    resolvedOptions(this: unknown): Record<string, unknown> {
      return resolvedDateOptions(unwrap(this, 'resolvedOptions'));
    },
    formatToParts(this: unknown, date?: unknown): DateTimeFormatPart[] {
      const s = unwrap(this, 'formatToParts');
      const kind = temporalKind(date);
      if (kind !== 0) return formatPartsOf(temporalSlots(s, kind, date), temporal.epochMilliseconds(date as object));
      return formatPartsOf(s, toTimeValue(date));
    },
    formatRange(this: unknown, start: unknown, end: unknown): string {
      return joinParts(rangeParts(unwrap(this, 'formatRange'), start, end));
    },
    formatRangeToParts(this: unknown, start: unknown, end: unknown): DateTimeFormatPart[] {
      return rangeParts(unwrap(this, 'formatRangeToParts'), start, end);
    },
  };
  ObjectDefineProperty(prototype, 'constructor', { __proto__: null, value: DateTimeFormat, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'resolvedOptions', { __proto__: null, value: methods.resolvedOptions, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'formatToParts', { __proto__: null, value: methods.formatToParts, writable: true, enumerable: false, configurable: true });
  const getter = {
    format(this: unknown): (date?: unknown) => string {
      const s = unwrapFormat(this);
      if (s.boundFormat === undefined) {
        // Without a name, as the specification has it: no frame either.
        s.boundFormat = { '': (date?: unknown): string => {
          const kind = temporalKind(date);
          if (kind !== 0) return formatText(temporalSlots(s, kind, date), temporal.epochMilliseconds(date as object));
          return formatText(s, toTimeValue(date));
        } }[''];
      }
      return s.boundFormat;
    },
  }.format;
  ObjectDefineProperty(getter, 'name', { __proto__: null, value: 'get format' });
  ObjectDefineProperty(prototype, 'format', { __proto__: null, get: getter, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'formatRange', { __proto__: null, value: methods.formatRange, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'formatRangeToParts', { __proto__: null, value: methods.formatRangeToParts, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, SymbolToStringTag, { __proto__: null, value: 'Intl.DateTimeFormat', writable: false, enumerable: false, configurable: true });
}

export function supportedDateLocalesOf(locales: unknown, options: unknown): string[] {
  return supportedLocalesOfShared(locales, options, 'DateTimeFormat');
}

function copyOptions(options: unknown, refusal = 'Cannot convert undefined or null to object'): object {
  const out = ObjectCreate(null) as object;
  if (options === undefined) return out;
  const src = toObject(options, refusal);
  // Read in the same order the constructor does, so a proxy sees one pass.
  const names = [
    'localeMatcher', 'calendar', 'numberingSystem', 'hour12', 'hourCycle', 'timeZone',
    'weekday', 'era', 'year', 'month', 'day', 'dayPeriod', 'hour', 'minute', 'second',
    'fractionalSecondDigits', 'timeZoneName', 'formatMatcher', 'dateStyle', 'timeStyle',
  ];
  for (let i = 0; i < names.length; i++) {
    const value = ReflectGet(src, names[i]);
    if (value !== undefined) ObjectDefineProperty(out, names[i], { __proto__: null, value, writable: true, enumerable: true, configurable: true });
  }
  return out;
}

function hasAny(options: object, names: readonly string[]): boolean {
  for (let i = 0; i < names.length; i++) if (ReflectGet(options, names[i]) !== undefined) return true;
  return false;
}

export function toDateTimeOptions(options: unknown, required: 'date' | 'time' | 'any', defaults: 'date' | 'time' | 'all'): object {
  const copied = copyOptions(options);
  if (required === 'date' && ReflectGet(copied, 'timeStyle') !== undefined) throw new TypeError('Invalid option : timeStyle');
  if (required === 'time' && ReflectGet(copied, 'dateStyle') !== undefined) throw new TypeError('Invalid option : dateStyle');
  const needDefaults = ReflectGet(copied, 'dateStyle') === undefined && ReflectGet(copied, 'timeStyle') === undefined &&
    !(required !== 'time' && hasAny(copied, DATE_DEFAULTS)) && !(required !== 'date' && hasAny(copied, TIME_DEFAULTS));
  if (needDefaults && defaults !== 'time') addNumeric(copied, ['year', 'month', 'day']);
  if (needDefaults && defaults !== 'date') addNumeric(copied, ['hour', 'minute', 'second']);
  return copied;
}

function addNumeric(options: object, names: readonly string[]): void {
  for (let i = 0; i < names.length; i++) {
    ObjectDefineProperty(options, names[i], { __proto__: null, value: 'numeric', writable: true, enumerable: true, configurable: true });
  }
}


export let DateTimeFormatCtor: Function = function DateTimeFormat(): void {};

export function setDateTimeFormatCtor(ctor: Function): void {
  DateTimeFormatCtor = ctor;
}

/** What a `Date` method last wrote with: for a locale's name and no options, in the local zone, as V8 keeps it. */
interface LastFormat {
  locale: string;
  zone: string | undefined;
  slots: Slots;
}
const lastFormats: Record<'toLocaleString' | 'toLocaleDateString' | 'toLocaleTimeString', LastFormat | undefined> = {
  toLocaleString: undefined,
  toLocaleDateString: undefined,
  toLocaleTimeString: undefined,
};

export function dateToLocale(kind: 'toLocaleString' | 'toLocaleDateString' | 'toLocaleTimeString', date: unknown, locales: unknown, options: unknown): string {
  let tv: number;
  try {
    tv = DatePrototypeGetTime(date);
  } catch {
    throw new TypeError(`Method Date.prototype.${kind} called on incompatible receiver ${receiverText(date)}`);
  }
  if (tv !== tv) return 'Invalid Date';
  const kept = options === undefined && typeof locales === 'string';
  const last = lastFormats[kind];
  const zone = kept ? zoneInfo(undefined, tv)?.[0] : undefined;
  if (kept && last !== undefined && last.locale === locales && last.zone === zone) return formatText(last.slots, tv);
  const required = kind === 'toLocaleDateString' ? 'date' : kind === 'toLocaleTimeString' ? 'time' : 'any';
  const defaults = kind === 'toLocaleDateString' ? 'date' : kind === 'toLocaleTimeString' ? 'time' : 'all';
  const made = initializeDateTimeFormat(locales, toDateTimeOptions(options, required, defaults));
  if (kept) lastFormats[kind] = { locale: locales, zone, slots: made };
  return formatText(made, tv);
}
