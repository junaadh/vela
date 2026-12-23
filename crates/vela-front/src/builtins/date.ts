// `Date`: a time value (milliseconds since 1970 UTC, or NaN) and the specification's
// arithmetic on it, its fields in UTC and local time, and its string forms. The VM
// gives the clock, the local zone's offset and name, and `Date.parse` (vela-vm
// src/heap/date.rs). Part of the prelude: see `builtins` in vela-front/src/lib.rs.

// [[DateValue]].
const dateValue: unique symbol = __vela_native("newPrivateSymbol", "DateValue");

interface DateSlots {
  [dateValue]: number;
}

const MS_PER_DAY = 86400000;
const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTH_NAMES = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
// Days before each month in a common year.
const DAYS_BEFORE = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];

function isDateObject(value: unknown): value is DateSlots {
  return hasSlot(value, dateValue);
}

// thisTimeValue.
function thisTimeValue(value: unknown): number {
  if (!isDateObject(value)) {
    throw new TypeError("this is not a Date object.");
  }
  return value[dateValue];
}

function floorDiv(a: number, b: number): number {
  return Math.floor(a / b);
}

function positiveModulo(a: number, b: number): number {
  const r = a % b;
  return r < 0 ? r + b : r + 0;
}

function dayOf(t: number): number {
  return floorDiv(t, MS_PER_DAY);
}

function timeWithinDay(t: number): number {
  return positiveModulo(t, MS_PER_DAY);
}

function isLeapYear(y: number): boolean {
  return (y % 4 === 0 && y % 100 !== 0) || y % 400 === 0;
}

function dayFromYear(y: number): number {
  return 365 * (y - 1970) + floorDiv(y - 1969, 4) - floorDiv(y - 1901, 100) + floorDiv(y - 1601, 400);
}

function yearFromTime(t: number): number {
  const day = dayOf(t);
  let y = Math.floor(day / 365.2425) + 1970;
  while (dayFromYear(y) > day) {
    y--;
  }
  while (dayFromYear(y + 1) <= day) {
    y++;
  }
  return y;
}

// The month (0-11) and the day of the month (1-31) of time `t`.
function monthAndDate(t: number): [number, number] {
  const year = yearFromTime(t);
  const inYear = dayOf(t) - dayFromYear(year);
  const leap = isLeapYear(year) ? 1 : 0;
  let month = 11;
  while (month > 0 && inYear < DAYS_BEFORE[month] + (month > 1 ? leap : 0)) {
    month--;
  }
  return [month, inYear - DAYS_BEFORE[month] - (month > 1 ? leap : 0) + 1];
}

function weekDay(t: number): number {
  return positiveModulo(dayOf(t) + 4, 7);
}

function hourFromTime(t: number): number {
  return floorDiv(timeWithinDay(t), 3600000);
}

function minFromTime(t: number): number {
  return positiveModulo(floorDiv(t, 60000), 60);
}

function secFromTime(t: number): number {
  return positiveModulo(floorDiv(t, 1000), 60);
}

function msFromTime(t: number): number {
  return positiveModulo(t, 1000);
}

// ToIntegerOrInfinity on a number.
function integerPart(n: number): number {
  if (n !== n) {
    return 0;
  }
  return __vela_native("trunc", n) + 0;
}

function finite(n: number): boolean {
  return n === n && n !== Infinity && n !== -Infinity;
}

// MakeTime.
function makeTime(hour: number, min: number, sec: number, ms: number): number {
  if (!finite(hour) || !finite(min) || !finite(sec) || !finite(ms)) {
    return NaN;
  }
  return integerPart(hour) * 3600000 + integerPart(min) * 60000 + integerPart(sec) * 1000 + integerPart(ms);
}

// MakeDay.
function makeDay(year: number, month: number, date: number): number {
  if (!finite(year) || !finite(month) || !finite(date)) {
    return NaN;
  }
  const m = integerPart(month);
  const ym = integerPart(year) + Math.floor(m / 12);
  if (Math.abs(ym) > 400000) {
    return NaN;
  }
  const mn = positiveModulo(m, 12);
  const day = dayFromYear(ym) + DAYS_BEFORE[mn] + (mn > 1 && isLeapYear(ym) ? 1 : 0);
  return day + integerPart(date) - 1;
}

// MakeDate.
function makeDate(day: number, time: number): number {
  if (!finite(day) || !finite(time)) {
    return NaN;
  }
  const tv = day * MS_PER_DAY + time;
  return finite(tv) ? tv : NaN;
}

// TimeClip.
function timeClip(time: number): number {
  if (!finite(time) || Math.abs(time) > 8.64e15) {
    return NaN;
  }
  return integerPart(time);
}

// LocalTime and UTC, with the zone's offset from the VM.
function localTime(t: number): number {
  return t + (__vela_native("dateOffset", t, false) as number);
}

function utcOf(t: number): number {
  if (!finite(t)) {
    return NaN;
  }
  return t - (__vela_native("dateOffset", t, true) as number);
}

function pad(n: number, width: number): string {
  let s = "" + n;
  while (s.length < width) {
    s = "0" + s;
  }
  return s;
}

// The parts of DateString, TimeString and TimeZoneString.
function yearString(year: number): string {
  return (year < 0 ? "-" : "") + pad(Math.abs(year), 4);
}

function dateString(tv: number): string {
  const [month, date] = monthAndDate(tv);
  return WEEKDAYS[weekDay(tv)] + " " + MONTH_NAMES[month] + " " + pad(date, 2) + " " + yearString(yearFromTime(tv));
}

function timeString(tv: number): string {
  return pad(hourFromTime(tv), 2) + ":" + pad(minFromTime(tv), 2) + ":" + pad(secFromTime(tv), 2) + " GMT";
}

// The long names the common zone abbreviations stand for, as ICU gives them to V8.
const ZONE_NAMES: Properties = {
  UTC: "Coordinated Universal Time",
  EST: "Eastern Standard Time",
  EDT: "Eastern Daylight Time",
  CST: "Central Standard Time",
  CDT: "Central Daylight Time",
  MST: "Mountain Standard Time",
  MDT: "Mountain Daylight Time",
  PST: "Pacific Standard Time",
  PDT: "Pacific Daylight Time",
  AKST: "Alaska Standard Time",
  AKDT: "Alaska Daylight Time",
  HST: "Hawaii-Aleutian Standard Time",
  BST: "British Summer Time",
  IST: "India Standard Time",
  CET: "Central European Standard Time",
  CEST: "Central European Summer Time",
  EET: "Eastern European Standard Time",
  EEST: "Eastern European Summer Time",
  WET: "Western European Standard Time",
  WEST: "Western European Summer Time",
  MSK: "Moscow Standard Time",
  JST: "Japan Standard Time",
  KST: "Korean Standard Time",
  HKT: "Hong Kong Standard Time",
  PKT: "Pakistan Standard Time",
  WIB: "Western Indonesia Time",
  SAST: "South Africa Standard Time",
  AEST: "Australian Eastern Standard Time",
  AEDT: "Australian Eastern Daylight Time",
  ACST: "Australian Central Standard Time",
  ACDT: "Australian Central Daylight Time",
  AWST: "Australian Western Standard Time",
  NST: "Newfoundland Standard Time",
  NDT: "Newfoundland Daylight Time",
  NZST: "New Zealand Standard Time",
  NZDT: "New Zealand Daylight Time",
};

// TimeZoneString: `GMT+0500 (name)`; a zone without a known name is named by its
// offset, as ICU names it (`GMT+05:00`).
function timeZoneString(tv: number): string {
  const offset = (__vela_native("dateOffset", tv, false) as number) / 60000;
  const sign = offset >= 0 ? "+" : "-";
  const hours = pad(Math.floor(Math.abs(offset) / 60), 2);
  const minutes = pad(Math.abs(offset) % 60, 2);
  const abbreviation = __vela_native("dateZoneName", tv) as string;
  let name = ZONE_NAMES[abbreviation] as string | undefined;
  if (name === undefined) {
    name = "GMT" + sign + hours + ":" + minutes;
  }
  return sign + hours + minutes + " (" + name + ")";
}

// The en-US forms `toLocaleString` and its kin give by themselves, as patterns for the VM's
// `dateFormat` (4/5/2003 and 6:07:08 AM). Intl takes a locale, options, and what is not a Date.
const DATE_PATTERN = "\x03/\x08/\x01";
const TIME_PATTERN = "\x0f:\x16:\x18 \x1c";

function dateLocaleText(date: unknown, kind: string, pattern: string, locales: unknown, options: unknown): string {
  if (locales !== undefined || options !== undefined || !isDateObject(date)) {
    const hook = __vela_native("getIntrinsic", 112);
    if (typeof hook === "function") {
      return __vela_call(hook, undefined, date, kind, locales, options) as string;
    }
  }
  const tv = thisTimeValue(date);
  return tv !== tv ? "Invalid Date" : (__vela_native("dateFormat", undefined, tv, pattern) as string);
}

// The time a `Date` called with fields means: local fields, to UTC, clipped.
function fromFields(values: unknown[], local: boolean): number {
  const y = toNumber(values[0]);
  const m = values.length > 1 ? toNumber(values[1]) : 0;
  const dt = values.length > 2 ? toNumber(values[2]) : 1;
  const h = values.length > 3 ? toNumber(values[3]) : 0;
  const min = values.length > 4 ? toNumber(values[4]) : 0;
  const s = values.length > 5 ? toNumber(values[5]) : 0;
  const milli = values.length > 6 ? toNumber(values[6]) : 0;
  let yr = y;
  if (y === y) {
    const yi = integerPart(y);
    if (yi >= 0 && yi <= 99) {
      yr = 1900 + yi;
    }
  }
  const finalDate = makeDate(makeDay(yr, m, dt), makeTime(h, min, s, milli));
  return timeClip(local ? utcOf(finalDate) : finalDate);
}

// Sets the time value of `date`, returning it.
function setTimeValue(date: unknown, tv: number): number {
  (date as DateSlots)[dateValue] = tv;
  return tv;
}

class Date {
  constructor(...values: unknown[]) {
    // Called as a function: the current time as a string, whatever the arguments.
    if (this === undefined) {
      const now: number = __vela_native("dateNow");
      return (dateString(localTime(now)) + " " + timeString(localTime(now)) + timeZoneString(now)) as unknown as Date;
    }
    let tv: number;
    if (values.length === 0) {
      tv = __vela_native("dateNow");
    } else if (values.length === 1) {
      const value = values[0];
      if (isDateObject(value)) {
        tv = value[dateValue];
      } else {
        const v = toPrimitive(value, false);
        tv = typeof v === "string" ? __vela_native("dateParse", v) : toNumber(v);
      }
      tv = timeClip(tv);
    } else {
      tv = fromFields(values, true);
    }
    __vela_native("defineProperty", this, dateValue, tv, 1);
  }
  static now(): number {
    return __vela_native("dateNow");
  }
  static parse(string: unknown): number {
    return __vela_native("dateParse", stringOf(string));
  }
  static UTC(year: unknown, month?: unknown, date?: unknown, hours?: unknown, minutes?: unknown, seconds?: unknown, ms?: unknown): number {
    const values: unknown[] = [];
    for (let i = 0; i < arguments.length; i++) {
      values.push(arguments[i]);
    }
    if (values.length === 0) {
      values.push(undefined);
    }
    return fromFields(values, false);
  }
  getTime(): number {
    return thisTimeValue(this);
  }
  valueOf(): number {
    return thisTimeValue(this);
  }
  getTimezoneOffset(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : (t - localTime(t)) / 60000;
  }
  getFullYear(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : yearFromTime(localTime(t));
  }
  getUTCFullYear(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : yearFromTime(t);
  }
  getYear(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : yearFromTime(localTime(t)) - 1900;
  }
  getMonth(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : monthAndDate(localTime(t))[0];
  }
  getUTCMonth(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : monthAndDate(t)[0];
  }
  getDate(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : monthAndDate(localTime(t))[1];
  }
  getUTCDate(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : monthAndDate(t)[1];
  }
  getDay(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : weekDay(localTime(t));
  }
  getUTCDay(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : weekDay(t);
  }
  getHours(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : hourFromTime(localTime(t));
  }
  getUTCHours(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : hourFromTime(t);
  }
  getMinutes(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : minFromTime(localTime(t));
  }
  getUTCMinutes(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : minFromTime(t);
  }
  getSeconds(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : secFromTime(localTime(t));
  }
  getUTCSeconds(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : secFromTime(t);
  }
  getMilliseconds(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : msFromTime(localTime(t));
  }
  getUTCMilliseconds(): number {
    const t = thisTimeValue(this);
    return t !== t ? NaN : msFromTime(t);
  }
  setTime(time: unknown): number {
    thisTimeValue(this);
    return setTimeValue(this, timeClip(toNumber(time)));
  }
  setMilliseconds(ms: unknown): number {
    return setTimeFields(this, true, 3, arguments.length, [ms]);
  }
  setUTCMilliseconds(ms: unknown): number {
    return setTimeFields(this, false, 3, arguments.length, [ms]);
  }
  setSeconds(sec: unknown, ms?: unknown): number {
    return setTimeFields(this, true, 2, arguments.length, [sec, ms]);
  }
  setUTCSeconds(sec: unknown, ms?: unknown): number {
    return setTimeFields(this, false, 2, arguments.length, [sec, ms]);
  }
  setMinutes(min: unknown, sec?: unknown, ms?: unknown): number {
    return setTimeFields(this, true, 1, arguments.length, [min, sec, ms]);
  }
  setUTCMinutes(min: unknown, sec?: unknown, ms?: unknown): number {
    return setTimeFields(this, false, 1, arguments.length, [min, sec, ms]);
  }
  setHours(hour: unknown, min?: unknown, sec?: unknown, ms?: unknown): number {
    return setTimeFields(this, true, 0, arguments.length, [hour, min, sec, ms]);
  }
  setUTCHours(hour: unknown, min?: unknown, sec?: unknown, ms?: unknown): number {
    return setTimeFields(this, false, 0, arguments.length, [hour, min, sec, ms]);
  }
  setDate(date: unknown): number {
    return setDateFields(this, true, 2, arguments.length, [date]);
  }
  setUTCDate(date: unknown): number {
    return setDateFields(this, false, 2, arguments.length, [date]);
  }
  setMonth(month: unknown, date?: unknown): number {
    return setDateFields(this, true, 1, arguments.length, [month, date]);
  }
  setUTCMonth(month: unknown, date?: unknown): number {
    return setDateFields(this, false, 1, arguments.length, [month, date]);
  }
  setFullYear(year: unknown, month?: unknown, date?: unknown): number {
    return setDateFields(this, true, 0, arguments.length, [year, month, date]);
  }
  setUTCFullYear(year: unknown, month?: unknown, date?: unknown): number {
    return setDateFields(this, false, 0, arguments.length, [year, month, date]);
  }
  setYear(year: unknown): number {
    const t = thisTimeValue(this);
    const y = toNumber(year);
    if (y !== y) {
      return setTimeValue(this, NaN);
    }
    const yi = integerPart(y);
    const yyyy = yi >= 0 && yi <= 99 ? 1900 + yi : y;
    const local = t !== t ? 0 : localTime(t);
    const [month, date] = monthAndDate(local);
    const d = makeDay(yyyy, month, date);
    return setTimeValue(this, timeClip(utcOf(makeDate(d, timeWithinDay(local)))));
  }
  toISOString(): string {
    const tv = thisTimeValue(this);
    if (!finite(tv)) {
      throw new RangeError("Invalid time value");
    }
    return __vela_native("dateIso", tv);
  }
  toJSON(_key?: unknown): unknown {
    const O = this as unknown as Properties;
    const tv = toPrimitive(O, false, "number");
    if (typeof tv === "number" && !finite(tv)) {
      return null;
    }
    const toISO = O.toISOString;
    if (typeof toISO !== "function") {
      throw new TypeError("toISOString is not a function");
    }
    return __vela_call(toISO, O);
  }
  toString(): string {
    const tv = thisTimeValue(this);
    if (tv !== tv) {
      return "Invalid Date";
    }
    const t = localTime(tv);
    return dateString(t) + " " + timeString(t) + timeZoneString(tv);
  }
  toDateString(): string {
    const tv = thisTimeValue(this);
    return tv !== tv ? "Invalid Date" : dateString(localTime(tv));
  }
  toTimeString(): string {
    const tv = thisTimeValue(this);
    return tv !== tv ? "Invalid Date" : timeString(localTime(tv)) + timeZoneString(tv);
  }
  toUTCString(): string {
    const tv = thisTimeValue(this);
    if (tv !== tv) {
      return "Invalid Date";
    }
    const [month, date] = monthAndDate(tv);
    return (
      WEEKDAYS[weekDay(tv)] + ", " + pad(date, 2) + " " + MONTH_NAMES[month] + " " + yearString(yearFromTime(tv)) + " " +
      timeString(tv)
    );
  }
  toLocaleString(): string {
    return dateLocaleText(this, "toLocaleString", DATE_PATTERN + ", " + TIME_PATTERN, arguments[0], arguments[1]);
  }
  toLocaleDateString(): string {
    return dateLocaleText(this, "toLocaleDateString", DATE_PATTERN, arguments[0], arguments[1]);
  }
  toLocaleTimeString(): string {
    return dateLocaleText(this, "toLocaleTimeString", TIME_PATTERN, arguments[0], arguments[1]);
  }
}

// The time setters: `first` is the first field given (0 hours, 1 minutes, 2 seconds,
// 3 milliseconds); fields not given keep their values.
function setTimeFields(date: unknown, local: boolean, first: number, given: number, values: unknown[]): number {
  const tv = thisTimeValue(date);
  const t = local && tv === tv ? localTime(tv) : tv;
  const fields = [hourFromTime(t), minFromTime(t), secFromTime(t), msFromTime(t)];
  const count = given < 1 ? 1 : given;
  for (let i = 0; i < count && first + i < 4; i++) {
    fields[first + i] = toNumber(values[i]);
  }
  if (tv !== tv) {
    return NaN;
  }
  const d = makeDate(dayOf(t), makeTime(fields[0], fields[1], fields[2], fields[3]));
  return setTimeValue(date, timeClip(local ? utcOf(d) : d));
}

// The date setters: `first` is 0 for the year, 1 the month, 2 the day of the month.
// `setFullYear` on an invalid date starts from +0.
function setDateFields(date: unknown, local: boolean, first: number, given: number, values: unknown[]): number {
  const tv = thisTimeValue(date);
  let t = local && tv === tv ? localTime(tv) : tv;
  if (t !== t) {
    if (first !== 0) {
      for (let i = 0; i < (given < 1 ? 1 : given) && first + i < 3; i++) {
        toNumber(values[i]);
      }
      return NaN;
    }
    t = 0;
  }
  const [month, day] = monthAndDate(t);
  const fields = [yearFromTime(t), month, day];
  const count = given < 1 ? 1 : given;
  for (let i = 0; i < count && first + i < 3; i++) {
    fields[first + i] = toNumber(values[i]);
  }
  const d = makeDate(makeDay(fields[0], fields[1], fields[2]), timeWithinDay(t));
  return setTimeValue(date, timeClip(local ? utcOf(d) : d));
}

__vela_native("classCall", Date, 1);
__vela_native("defineProperty", Date, "length", 7, 4);
// `toGMTString` is `toUTCString`, the same function.
__vela_native("defineProperty", Date.prototype, "toGMTString", Date.prototype.toUTCString, 5);

// Date.prototype[Symbol.toPrimitive](hint): a string first for "string" and "default".
const dateToPrimitive = function (this: unknown, hint: unknown): unknown {
  if (!isObject(this)) {
    throw new TypeError("Date.prototype [ @@toPrimitive ] called on non-object");
  }
  let order: string[];
  if (hint === "string" || hint === "default") {
    order = ["toString", "valueOf"];
  } else if (hint === "number") {
    order = ["valueOf", "toString"];
  } else {
    throw new TypeError("Invalid hint: " + shownText(hint));
  }
  for (const name of order) {
    const method = (this as Properties)[name];
    if (typeof method === "function") {
      const result = __vela_call(method, this);
      if (isPrimitive(result)) {
        return result;
      }
    }
  }
  throw new TypeError("Cannot convert object to primitive value");
};
__vela_native("defineProperty", dateToPrimitive, "name", "[Symbol.toPrimitive]", 4);
__vela_native("defineProperty", Date.prototype, Symbol.toPrimitive, dateToPrimitive, 4);

// For `JSON.stringify`, which writes a `Date` itself while this still holds.
const dateGuard = __vela_native("protoGuard", Date.prototype);
