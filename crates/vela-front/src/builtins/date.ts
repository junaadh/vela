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

// thisTimeValue, as the getters have it: V8 words what they refuse in one way.
function thisTimeValue(value: unknown): number {
  if (!isDateObject(value)) {
    throw new TypeError("this is not a Date object.");
  }
  return value[dateValue];
}

// What the other methods say of a receiver that is no Date.
function incompatibleDate(method: string, value: unknown): TypeError {
  const shown = isObject(value) ? describeReceiver(value) : shownText(value);
  return new TypeError("Method Date.prototype." + method + " called on incompatible receiver " + shown);
}

// [[DateValue]] of the receiver of `method`.
function receiverTime(value: unknown, method: string): number {
  if (!isDateObject(value)) {
    throw incompatibleDate(method, value);
  }
  return value[dateValue];
}

function floorDiv(a: number, b: number): number {
  return __vela_native("floor", a / b);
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
  let y = __vela_native("floor", day / 365.2425) + 1970;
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
  // The limits are V8's.
  if (!(__vela_native("abs", year) <= 1000000 && __vela_native("abs", month) <= 10000000) || !finite(date)) {
    return NaN;
  }
  const m = integerPart(month);
  const ym = integerPart(year) + __vela_native("floor", m / 12);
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
  if (!finite(time) || __vela_native("abs", time) > 8.64e15) {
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
  return (year < 0 ? "-" : "") + pad(__vela_native("abs", year), 4);
}

function dateString(tv: number): string {
  const [month, date] = monthAndDate(tv);
  return WEEKDAYS[weekDay(tv)] + " " + MONTH_NAMES[month] + " " + pad(date, 2) + " " + yearString(yearFromTime(tv));
}

function timeString(tv: number): string {
  return pad(hourFromTime(tv), 2) + ":" + pad(minFromTime(tv), 2) + ":" + pad(secFromTime(tv), 2) + " GMT";
}

// The local zone's id and its long names in standard and in daylight time, once asked for.
let namedZone: string | undefined;
let zoneNames: string[] = ["", ""];

// TimeZoneString: `GMT+0500 (name)`; a zone without a known name is named by its
// offset, as ICU names it (`GMT+05:00`).
function timeZoneString(tv: number): string {
  const info = __vela_native("zoneInfo", undefined, tv, true);
  const offset = info[1] / 60000;
  const sign = offset >= 0 ? "+" : "-";
  const hours = pad(__vela_native("floor", __vela_native("abs", offset) / 60), 2);
  const minutes = pad(__vela_native("floor", __vela_native("abs", offset) % 60), 2);
  if (info[0] !== namedZone) {
    const hook = __vela_native("getIntrinsic", 114);
    zoneNames = typeof hook === "function" ? (hook(info[0]) as string[]) : ["", ""];
    namedZone = info[0];
  }
  const name = zoneNames[info[2] ? 1 : 0];
  return sign + hours + minutes + " (" + (name === "" ? "GMT" + sign + hours + ":" + minutes : name) + ")";
}

// The en-US forms `toLocaleString` and its kin give by themselves, as patterns for the VM's
// `dateFormat` (4/5/2003 and 6:07:08 AM). Intl takes a locale, options, and what is not a Date.
const DATE_PATTERN = "\x03/\x08/\x01";
const TIME_PATTERN = "\x0f:\x16:\x18 \x1c";
// Sat Apr 05 2003 06:07:08 GMT+0530 (India Standard Time)
const STRING_PATTERN = "\x0b \x06 \x09 \x01 \x12:\x16:\x18 GMT\x1f (\x1e)";

function dateLocaleText(date: unknown, kind: string, pattern: string, locales: unknown, options: unknown): string {
  if (!isDateObject(date)) {
    throw incompatibleDate(kind, date);
  }
  if (locales !== undefined || options !== undefined) {
    const hook = __vela_native("getIntrinsic", 112);
    if (typeof hook === "function") {
      return hook(date, kind, locales, options) as string;
    }
  }
  const tv = date[dateValue];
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
        const v = toPrimitive(value, false, "default");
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
    return t !== t ? NaN : __vela_native("trunc", (t - localTime(t)) / 60000) + 0;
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
    const t = receiverTime(this, "getYear");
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
    receiverTime(this, "setTime");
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
    const t = receiverTime(this, "setYear");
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
    const tv = receiverTime(this, "toISOString");
    if (!finite(tv)) {
      throw new RangeError("Invalid time value");
    }
    return __vela_native("dateIso", tv);
  }
  toJSON(_key?: unknown): unknown {
    if (this === undefined || this === null) {
      throw new TypeError("Cannot convert undefined or null to object");
    }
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
    const tv = receiverTime(this, "toString");
    if (tv !== tv) {
      return "Invalid Date";
    }
    // A year of four digits, whose zone is known by now.
    if (namedZone !== undefined && tv > -3e13 && tv < 2.5e14) {
      const text = __vela_native("dateFormat", undefined, tv, STRING_PATTERN, zoneNames[0], zoneNames[1]);
      if (text !== undefined) {
        return text;
      }
    }
    const t = localTime(tv);
    return dateString(t) + " " + timeString(t) + timeZoneString(tv);
  }
  toDateString(): string {
    const tv = receiverTime(this, "toDateString");
    return tv !== tv ? "Invalid Date" : dateString(localTime(tv));
  }
  toTimeString(): string {
    const tv = receiverTime(this, "toTimeString");
    return tv !== tv ? "Invalid Date" : timeString(localTime(tv)) + timeZoneString(tv);
  }
  toUTCString(): string {
    const tv = receiverTime(this, "toUTCString");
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
  toTemporalInstant(): unknown {
    if (!isDateObject(this)) {
      throw incompatibleDate("toTemporalInstant", this);
    } else {
      const tv = this[dateValue];
      if (tv !== tv) {
        throw new RangeError("The number NaN cannot be converted to a BigInt because it is not an integer");
      }
      const make = __vela_native("getIntrinsic", 119);
      if (make !== undefined) {
        return __vela_call(make, undefined, tv);
      }
    }
    return __vela_call(__vela_native("getIntrinsic", 118), undefined, this);
  }
}

// The time setters: `first` is the first field given (0 hours, 1 minutes, 2 seconds,
// 3 milliseconds); fields not given keep their values.
function setTimeFields(date: unknown, local: boolean, first: number, given: number, values: unknown[]): number {
  if (!isDateObject(date)) {
    throw incompatibleDate((local ? "set" : "setUTC") + ["Hours", "Minutes", "Seconds", "Milliseconds"][first], date);
  }
  const tv = date[dateValue];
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
  if (!isDateObject(date)) {
    throw incompatibleDate((local ? "set" : "setUTC") + ["FullYear", "Month", "Date"][first], date);
  }
  const tv = date[dateValue];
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
const dateToPrimitive = {
  "[Symbol.toPrimitive]"(this: unknown, hint: unknown): unknown {
    if (!isObject(this)) {
      throw new TypeError("Method Date.prototype [ @@toPrimitive ] called on incompatible receiver " + shownText(this));
    }
    let order: string[];
    if (hint === "string" || hint === "default") {
      order = ["toString", "valueOf"];
    } else if (hint === "number") {
      order = ["valueOf", "toString"];
    } else {
      throw new TypeError("Invalid hint: " + (isObject(hint) ? describeReceiver(hint) : shownText(hint)));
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
  },
}["[Symbol.toPrimitive]"];
__vela_native("defineProperty", Date.prototype, Symbol.toPrimitive, dateToPrimitive, 4);

// For `JSON.stringify`, which writes a `Date` itself while this still holds.
const dateGuard = __vela_native("protoGuard", Date.prototype);
