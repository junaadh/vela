// Calendar fields and en-US names for Intl.DateTimeFormat. Date arithmetic is the
// Temporal host's: a plain object is given an ISO date in the calendar, then read back.

import { char, localeKeyword } from 'node:internal/intl/common';
import {
  MONTH_LONG,
  MONTH_NARROW,
  MONTH_SHORT,
  WEEKDAY_LONG,
  WEEKDAY_NARROW,
  WEEKDAY_SHORT,
} from 'node:internal/intl/date_data';
import { islamicDate } from 'node:internal/intl/islamic';
import * as host from 'vela:node/temporal';

const {
  ArrayPrototypePush,
  MathFloor,
  ObjectCreate,
  RangeError,
  StringPrototypeToLowerCase,
} = primordials;

const DATE = 1;
const ERA = 0;
const ERA_YEAR = 1;
const YEAR = 2;
const MONTH = 3;
const MONTH_CODE = 4;
const DAY = 5;
const IN_LEAP_YEAR = 14;

export interface CalendarPart {
  type: string;
  value: string;
}

export interface CalendarSlots {
  calendar: string;
  weekday: string | undefined;
  era: string | undefined;
  year: string | undefined;
  month: string | undefined;
  day: string | undefined;
  dateStyle: string | undefined;
  timeStyle: string | undefined;
  hour: string | undefined;
  implied: boolean;
}

interface CalendarDate {
  year: number;
  eraYear: number;
  month: number;
  monthCode: string;
  day: number;
  era: string;
  leap: boolean;
}

const CANON: Record<string, string | null> = {
  __proto__: null,
  gregory: 'gregory',
  iso8601: 'iso8601',
  buddhist: 'buddhist',
  japanese: 'japanese',
  roc: 'roc',
  hebrew: 'hebrew',
  islamic: 'islamic',
  'islamic-civil': 'islamic-civil',
  'islamic-tbla': 'islamic-tbla',
  'islamic-umalqura': 'islamic-umalqura',
  'islamic-rgsa': 'islamic-rgsa',
  islamicc: 'islamic-civil',
  persian: 'persian',
  indian: 'indian',
  coptic: 'coptic',
  ethiopic: 'ethiopic',
  ethioaa: 'ethioaa',
  'ethiopic-amete-alem': 'ethioaa',
  chinese: 'chinese',
  dangi: 'dangi',
};

function canonicalCalendar(value: string): string | undefined {
  const key = StringPrototypeToLowerCase(value);
  return CANON[key] ?? undefined;
}

/**
 * The calendar DateTimeFormat resolves, and the `ca` keyword its locale keeps. `option`
 * is the calendar option already turned into a string. An unknown option is refused.
 */
export function resolveDateCalendar(
  requested: string[],
  option: string | undefined,
  optionOk: boolean,
): { calendar: string; keyword: string | undefined } {
  const fromLocale = localeKeyword(requested, 'ca');
  const keyword = fromLocale === undefined ? undefined : canonicalCalendar(fromLocale);
  if (option === undefined) return { calendar: keyword ?? 'gregory', keyword };
  const calendar = optionOk ? canonicalCalendar(option) : undefined;
  if (calendar === undefined) throw new RangeError('Invalid calendar : ' + option);
  return { calendar, keyword: keyword === calendar ? keyword : undefined };
}

/** Defaults that ICU's calendar skeletons change after the usual field matching. */
export function applyCalendarDefaults(s: CalendarSlots): void {
  if (s.calendar === 'gregory') return;
  if (s.calendar === 'iso8601') {
    if (s.timeStyle !== undefined && s.hour !== undefined) s.hour = '2-digit';
    if (s.dateStyle === 'short') s.year = 'numeric';
    if (s.implied) {
      s.month = '2-digit';
      s.day = '2-digit';
    }
    return;
  }
  // A short date writes the whole year, which its era needs.
  if (s.dateStyle === 'short') s.year = 'numeric';
  if (s.calendar === 'hebrew') {
    if (s.dateStyle === 'short') {
      s.year = 'numeric';
      s.month = 'short';
      s.day = 'numeric';
    } else if (s.implied) {
      s.month = 'short';
    }
    return;
  }
  if (s.calendar === 'chinese' || s.calendar === 'dangi') {
    if (s.implied) s.year = undefined;
    // An era is not written beside a year; with a whole date it asks for the medium form.
    if (s.era !== undefined && yearShown(s) && s.month === 'numeric') s.month = 'short';
    return;
  }
  if (s.calendar === 'japanese' && s.implied && s.era === undefined) s.era = 'narrow';
}

function readNumber(value: unknown): number {
  return typeof value === 'number' ? value : NaN;
}

function readText(value: unknown): string {
  return typeof value === 'string' ? value : '';
}

function calendarDate(isoYear: number, isoMonth: number, isoDay: number, calendar: string): CalendarDate {
  // A host value is given to an object once.
  const holder = ObjectCreate(null) as object;
  host.initDate(holder, isoYear, isoMonth, isoDay, calendar);
  const eraYear = host.get(holder, DATE, ERA_YEAR);
  return {
    year: readNumber(host.get(holder, DATE, YEAR)),
    eraYear: typeof eraYear === 'number' ? eraYear : readNumber(host.get(holder, DATE, YEAR)),
    month: readNumber(host.get(holder, DATE, MONTH)),
    monthCode: readText(host.get(holder, DATE, MONTH_CODE)),
    day: readNumber(host.get(holder, DATE, DAY)),
    era: readText(host.get(holder, DATE, ERA)),
    leap: host.get(holder, DATE, IN_LEAP_YEAR) === true,
  };
}

function pad2(n: number): string {
  const v = n < 0 ? -n : n;
  return (v < 10 ? '0' : '') + v;
}

function push(parts: CalendarPart[], type: string, value: string): void {
  ArrayPrototypePush(parts, { type, value });
}

function numericMonth(width: string | undefined): boolean {
  return width === 'numeric' || width === '2-digit';
}

function leapMonth(code: string): boolean {
  return code.length > 3;
}

function digit(c: string): number {
  if (c === '1') return 1;
  if (c === '2') return 2;
  if (c === '3') return 3;
  if (c === '4') return 4;
  if (c === '5') return 5;
  if (c === '6') return 6;
  if (c === '7') return 7;
  if (c === '8') return 8;
  if (c === '9') return 9;
  return 0;
}

function monthNumber(code: string): number {
  return digit(char(code, 1)) * 10 + digit(char(code, 2));
}

const HEBREW_MONTH: Record<string, string | null> = {
  __proto__: null,
  M01: 'Tishri', M02: 'Heshvan', M03: 'Kislev', M04: 'Tevet', M05: 'Shevat', M05L: 'Adar I',
  M06: 'Adar', M07: 'Nisan', M08: 'Iyar', M09: 'Sivan', M10: 'Tamuz', M11: 'Av', M12: 'Elul',
};

const ISLAMIC_LONG = [
  'Muharram', 'Safar', 'Rabiʻ I', 'Rabiʻ II', 'Jumada I', 'Jumada II',
  'Rajab', 'Shaʻban', 'Ramadan', 'Shawwal', 'Dhuʻl-Qiʻdah', 'Dhuʻl-Hijjah',
];
const ISLAMIC_SHORT = [
  'Muh.', 'Saf.', 'Rab. I', 'Rab. II', 'Jum. I', 'Jum. II',
  'Raj.', 'Sha.', 'Ram.', 'Shaw.', 'Dhuʻl-Q.', 'Dhuʻl-H.',
];
const PERSIAN_MONTH = [
  'Farvardin', 'Ordibehesht', 'Khordad', 'Tir', 'Mordad', 'Shahrivar',
  'Mehr', 'Aban', 'Azar', 'Dey', 'Bahman', 'Esfand',
];
const INDIAN_MONTH = [
  'Chaitra', 'Vaisakha', 'Jyaistha', 'Ashadha', 'Sravana', 'Bhadra',
  'Asvina', 'Kartika', 'Agrahayana', 'Pausa', 'Magha', 'Phalguna',
];
const COPTIC_MONTH = [
  'Tout', 'Baba', 'Hator', 'Kiahk', 'Toba', 'Amshir', 'Baramhat',
  'Baramouda', 'Bashans', 'Paona', 'Epep', 'Mesra', 'Nasie',
];
const ETHIOPIC_MONTH = [
  'Meskerem', 'Tikimt', 'Hidar', 'Tahsas', 'Ter', 'Yekatit', 'Megabit',
  'Miazia', 'Ginbot', 'Sene', 'Hamle', 'Nehasse', 'Pagumen',
];
const CHINESE_LONG = [
  'First Month', 'Second Month', 'Third Month', 'Fourth Month', 'Fifth Month', 'Sixth Month',
  'Seventh Month', 'Eighth Month', 'Ninth Month', 'Tenth Month', 'Eleventh Month', 'Twelfth Month',
];
const STEMS = ['jia', 'yi', 'bing', 'ding', 'wu', 'ji', 'geng', 'xin', 'ren', 'gui'];
const BRANCHES = ['zi', 'chou', 'yin', 'mao', 'chen', 'si', 'wu', 'wei', 'shen', 'you', 'xu', 'hai'];

function mod(n: number, m: number): number {
  const r = n % m;
  return r < 0 ? r + m : r;
}

/** The number of the Chinese year that began in the year `related`, from 1 to 60. */
export function yearInCycle(related: number): number {
  return mod(related - 4, 60) + 1;
}

export function yearNameOf(related: number): string {
  return STEMS[mod(related - 4, 10)] + '-' + BRANCHES[mod(related - 4, 12)];
}

function hebrewMonthName(code: string, leap: boolean): string {
  if (code === 'M06' && leap) return 'Adar II';
  return HEBREW_MONTH[code] ?? code;
}

function namedMonth(calendar: string, date: CalendarDate, width: string): string {
  const n = date.month;
  if (calendar === 'hebrew') return hebrewMonthName(date.monthCode, date.leap);
  if (calendar === 'islamic' || calendar === 'islamic-civil' || calendar === 'islamic-tbla' ||
      calendar === 'islamic-umalqura' || calendar === 'islamic-rgsa') {
    return width === 'short' ? ISLAMIC_SHORT[n - 1] : ISLAMIC_LONG[n - 1];
  }
  if (calendar === 'persian') return PERSIAN_MONTH[n - 1];
  if (calendar === 'indian') return INDIAN_MONTH[n - 1];
  if (calendar === 'coptic') return COPTIC_MONTH[n - 1];
  if (calendar === 'ethiopic' || calendar === 'ethioaa') return ETHIOPIC_MONTH[n - 1];
  if (calendar === 'chinese' || calendar === 'dangi') {
    const leap = leapMonth(date.monthCode);
    const index = monthNumber(date.monthCode) - 1;
    if (width === 'long') return CHINESE_LONG[index] + (leap ? 'bis' : '');
    if (width === 'narrow') return '' + monthNumber(date.monthCode) + (leap ? 'b' : '');
    return 'Mo' + monthNumber(date.monthCode) + (leap ? 'bis' : '');
  }
  if (width === 'long') return MONTH_LONG[n - 1];
  if (width === 'narrow') return MONTH_NARROW[n - 1];
  return MONTH_SHORT[n - 1];
}

function monthValue(calendar: string, date: CalendarDate, width: string, monthAlone: boolean): string {
  if (calendar === 'hebrew') {
    // A month alone as a number counts the months the year has.
    if (width === 'narrow') return '' + hebrewMonthNumber(date.monthCode);
    if (monthAlone && width === 'numeric') return '' + date.month;
    if (monthAlone && width === '2-digit') return pad2(date.month);
    return hebrewMonthName(date.monthCode, date.leap);
  }
  if (calendar === 'chinese' || calendar === 'dangi') {
    const leap = leapMonth(date.monthCode);
    const n = monthNumber(date.monthCode);
    if (width === 'long') return CHINESE_LONG[n - 1] + (leap ? 'bis' : '');
    if (width === 'short') return 'Mo' + n + (leap ? 'bis' : '');
    if (width === 'narrow') return '' + n + (leap ? 'b' : '');
    if (width === '2-digit') return pad2(n) + (leap ? 'bis' : '');
    return '' + n + (leap ? 'bis' : '');
  }
  if (width === 'long' || width === 'short' || width === 'narrow') {
    if (calendar === 'iso8601' || calendar === 'buddhist' || calendar === 'japanese' || calendar === 'roc') {
      if (width === 'long') return MONTH_LONG[date.month - 1];
      if (width === 'narrow') return MONTH_NARROW[date.month - 1];
      return MONTH_SHORT[date.month - 1];
    }
    if (width === 'narrow') return '' + date.month;
    return namedMonth(calendar, date, width);
  }
  if (width === '2-digit') return pad2(date.month);
  return '' + date.month;
}

/** ICU numbers the Hebrew months from Tishri with a place for Adar I in every year. */
function hebrewMonthNumber(code: string): number {
  const n = monthNumber(code);
  if (leapMonth(code)) return 6;
  return n < 6 ? n : n + 1;
}

function displayYear(calendar: string, date: CalendarDate, isoYear: number): number {
  if (calendar === 'iso8601') return isoYear <= 0 ? 1 - isoYear : isoYear;
  if (calendar === 'japanese' || calendar === 'roc') return date.eraYear;
  if (calendar === 'coptic' && date.year < 1) return 1 - date.year;
  // Years before the Ethiopic era count from the world's.
  if (calendar === 'ethiopic' && date.year < 1) return date.year + 5500;
  return date.year;
}

function yearValue(calendar: string, date: CalendarDate, isoYear: number, width: string): string {
  const y = displayYear(calendar, date, isoYear);
  if (calendar === 'chinese' || calendar === 'dangi') return width === '2-digit' && y >= 0 && y < 10 ? '0' + y : '' + y;
  if (width === '2-digit') {
    const two = pad2((y < 0 ? -y : y) % 100);
    return y < 0 ? '-' + two : two;
  }
  return '' + y;
}

function eraWidthOf(s: CalendarSlots): string {
  if (s.era !== undefined) return s.era;
  if (s.calendar === 'japanese') {
    if (s.dateStyle === 'medium' || s.dateStyle === 'long' || s.dateStyle === 'full') return 'long';
    if (s.month === 'long' || s.month === 'short' || s.month === 'narrow') return 'long';
    if (s.year !== undefined && s.month === undefined) return 'long';
    if (s.weekday !== undefined && s.month !== undefined && !numericMonth(s.month)) return 'long';
    return 'narrow';
  }
  if (s.era === 'long') return 'long';
  return 'short';
}

/** `asked`: the era's width is the option's, not the date style's. */
function eraValue(calendar: string, date: CalendarDate, isoYear: number, width: string, asked = true): string {
  if (calendar === 'iso8601') {
    const bc = isoYear <= 0;
    if (width === 'long') return bc ? 'Before Christ' : 'Anno Domini';
    if (width === 'narrow') return bc ? 'B' : 'A';
    return bc ? 'BC' : 'AD';
  }
  if (calendar === 'japanese') {
    const era = date.era;
    if (era === 'reiwa' || era === 'heisei' || era === 'showa' || era === 'taisho' || era === 'meiji') {
      if (width === 'narrow') {
        if (era === 'reiwa') return 'R';
        if (era === 'heisei') return 'H';
        if (era === 'showa') return 'S';
        if (era === 'taisho') return 'T';
        return 'M';
      }
      if (era === 'reiwa') return 'Reiwa';
      if (era === 'heisei') return 'Heisei';
      if (era === 'showa') return 'Shōwa';
      if (era === 'taisho') return 'Taishō';
      return 'Meiji';
    }
    const bc = era === 'bce' || isoYear <= 0;
    if (width === 'long' && asked) return bc ? 'Before Christ' : 'Anno Domini';
    if (width === 'narrow') return bc ? 'B' : 'A';
    return bc ? 'BC' : 'AD';
  }
  if (calendar === 'roc') return date.era === 'broc' || date.year < 1 ? 'B.R.O.C.' : 'Minguo';
  if (calendar === 'buddhist') return 'BE';
  if (calendar === 'hebrew') return 'AM';
  if (calendar === 'persian') return 'AP';
  if (calendar === 'indian') return 'Śaka';
  if (calendar === 'ethioaa') return 'AA';
  if (calendar === 'ethiopic') return date.year < 1 ? 'AA' : 'AM';
  if (calendar === 'coptic') return date.year < 1 || date.era === '' ? '' : 'AM';
  if (calendar === 'islamic' || calendar === 'islamic-civil' || calendar === 'islamic-tbla' ||
      calendar === 'islamic-umalqura' || calendar === 'islamic-rgsa') {
    return width === 'long' ? 'Anno Hegirae' : 'AH';
  }
  return '';
}

function copticEra(date: CalendarDate, width: string): string {
  if (date.year < 1) return '';
  return width === 'long' ? 'Anno Martyrum' : 'AM';
}

function showsEra(calendar: string): boolean {
  return calendar !== 'hebrew' && calendar !== 'chinese' && calendar !== 'dangi' && calendar !== 'iso8601';
}

function weekdayValue(weekday: number, width: string): string {
  if (width === 'short') return WEEKDAY_SHORT[weekday];
  if (width === 'narrow') return WEEKDAY_NARROW[weekday];
  return WEEKDAY_LONG[weekday];
}

function dayValue(day: number, width: string | undefined): string {
  return width === '2-digit' ? pad2(day) : '' + day;
}

/** The number of the sixty-year cycle, which is the era of the Chinese and Korean calendars. */
function cycleOf(related: number): string {
  return '' + (MathFloor((related + 2636) / 60) + 1);
}

function yearShown(s: CalendarSlots): boolean {
  if (s.year !== undefined) return true;
  return (s.calendar === 'chinese' || s.calendar === 'dangi') && s.implied;
}

function yearNameShown(s: CalendarSlots): boolean {
  if (s.calendar !== 'chinese' && s.calendar !== 'dangi') return false;
  if (!yearShown(s)) return false;
  if (s.month === 'long') return true;
  if (s.month === undefined && s.day === undefined) return true;
  return s.dateStyle === 'long' || s.dateStyle === 'full';
}

function appendYear(parts: CalendarPart[], s: CalendarSlots, date: CalendarDate, isoYear: number): void {
  const chinese = s.calendar === 'chinese' || s.calendar === 'dangi';
  const width = s.year ?? 'numeric';
  push(parts, chinese ? 'relatedYear' : 'year', yearValue(s.calendar, date, isoYear, width));
  if (yearNameShown(s)) {
    push(parts, 'literal', '(');
    push(parts, 'yearName', yearNameOf(date.year));
    push(parts, 'literal', ')');
  }
}

function eraOf(s: CalendarSlots, date: CalendarDate, isoYear: number): string {
  const width = eraWidthOf(s);
  if (s.calendar === 'coptic') return copticEra(date, s.era === 'long' ? 'long' : width);
  return eraValue(s.calendar, date, isoYear, width, s.era !== undefined);
}

function writeEra(parts: CalendarPart[], s: CalendarSlots, date: CalendarDate, isoYear: number): void {
  push(parts, 'literal', ' ');
  push(parts, 'era', eraOf(s, date, isoYear));
}

/** Days from 1 January 1970 to a proleptic Gregorian date. */
function daysFromIso(year: number, month: number, day: number): number {
  const y = month <= 2 ? year - 1 : year;
  const era = MathFloor(y / 400);
  const yoe = y - era * 400;
  const doy = MathFloor((153 * (month + (month > 2 ? -3 : 9)) + 2) / 5) + day - 1;
  return era * 146097 + yoe * 365 + MathFloor(yoe / 4) - MathFloor(yoe / 100) + doy - 719468;
}

/**
 * The fields of an ISO date in a calendar. ICU's Buddhist, Japanese and Minguo calendars
 * are its Gregorian one, which is Julian before 15 October 1582.
 */
export function calendarFields(isoYear: number, isoMonth: number, isoDay: number, calendar: string): CalendarDate {
  if (calendar === 'iso8601') {
    return { year: isoYear, eraYear: isoYear <= 0 ? 1 - isoYear : isoYear, month: isoMonth, monthCode: '', day: isoDay, era: '', leap: false };
  }
  const julian = (calendar === 'buddhist' || calendar === 'japanese' || calendar === 'roc') &&
    (isoYear < 1582 || (isoYear === 1582 && (isoMonth < 10 || (isoMonth === 10 && isoDay < 15))));
  if (calendar === 'islamic' || calendar === 'islamic-rgsa') {
    const date = islamicDate(daysFromIso(isoYear, isoMonth, isoDay));
    return { year: date.year, eraYear: date.year, month: date.month, monthCode: '', day: date.day, era: '', leap: false };
  }
  if (!julian) return calendarDate(isoYear, isoMonth, isoDay, calendar);
  const shift = MathFloor((14 - isoMonth) / 12);
  const y = isoYear + 4800 - shift;
  const dayNumber = isoDay + MathFloor((153 * (isoMonth + 12 * shift - 3) + 2) / 5) + 365 * y +
    MathFloor(y / 4) - MathFloor(y / 100) + MathFloor(y / 400) - 32045;
  const c = dayNumber + 32082;
  const d = MathFloor((4 * c + 3) / 1461);
  const e = c - MathFloor((1461 * d) / 4);
  const m = MathFloor((5 * e + 2) / 153);
  const day = e - MathFloor((153 * m + 2) / 5) + 1;
  const month = m + 3 - 12 * MathFloor(m / 10);
  const year = d - 4800 + MathFloor(m / 10);
  const before = year <= 0 ? 1 - year : year;
  const shown = calendar === 'buddhist' ? year + 543 : calendar === 'roc' ? year - 1911 : year;
  return {
    year: shown,
    eraYear: calendar === 'japanese' ? before : shown <= 0 ? 1 - shown : shown,
    month,
    monthCode: '',
    day,
    era: calendar === 'japanese' ? (year <= 0 ? 'bce' : 'ce') : calendar === 'roc' ? 'broc' : '',
    leap: false,
  };
}

/** Writes the date fields of a calendar other than gregory. */
/**
 * The Hebrew, Chinese and Korean calendars have no pattern for an era with a month or a
 * day alone: the fields are spelled out.
 */
function spellsOut(s: CalendarSlots): boolean {
  if (s.calendar !== 'hebrew' && s.calendar !== 'chinese' && s.calendar !== 'dangi') return false;
  if (s.era === undefined || yearShown(s)) return false;
  if (s.month !== undefined && s.day === undefined) return s.era === 'short' || (s.month === 'long' && s.weekday === undefined);
  return s.era === 'short' && s.month === undefined && s.weekday === undefined && s.day !== undefined;
}

export function emitCalendarDate(
  parts: CalendarPart[],
  s: CalendarSlots,
  isoYear: number,
  isoMonth: number,
  isoDay: number,
  weekday: number,
): void {
  const date = calendarFields(isoYear, isoMonth, isoDay, s.calendar);
  // A narrow month, or a padded Hebrew one, beside a weekday alone is named for what it is.
  const beside = s.weekday !== undefined && s.day === undefined && s.year === undefined &&
    (s.month === 'narrow' || ((s.calendar === 'hebrew' || s.calendar === 'iso8601') && s.month === '2-digit'));
  if (beside) {
    push(parts, 'weekday', weekdayValue(weekday, s.weekday as string));
    push(parts, 'literal', ' (month: ');
    push(parts, 'month', monthValue(s.calendar, date, s.month as string, s.month === '2-digit'));
    push(parts, 'literal', ')');
  } else if (spellsOut(s)) {
    push(parts, 'era', s.calendar === 'hebrew' ? 'AM' : cycleOf(date.year));
    push(parts, 'literal', s.month !== undefined ? ' (month: ' : ' (day: ');
    if (s.month !== undefined) push(parts, 'month', monthValue(s.calendar, date, s.month, false));
    else push(parts, 'day', dayValue(date.day, s.day));
    push(parts, 'literal', ')');
  } else if (s.calendar === 'iso8601') emitIso(parts, s, date, isoYear, weekday);
  else if (s.calendar === 'hebrew') emitHebrew(parts, s, date, isoYear, weekday);
  else if (s.calendar === 'chinese' || s.calendar === 'dangi') emitChinese(parts, s, date, isoYear, weekday);
  else emitStandard(parts, s, date, isoYear, weekday);
}

function emitStandard(
  parts: CalendarPart[], s: CalendarSlots, date: CalendarDate, isoYear: number, weekday: number,
): void {
  const y = s.year !== undefined;
  const m = s.month;
  const d = s.day;
  const numeric = numericMonth(m);
  if (s.weekday !== undefined) {
    push(parts, 'weekday', weekdayValue(weekday, s.weekday));
    if (m !== undefined || d !== undefined || y) push(parts, 'literal', ', ');
  }
  if (m !== undefined) {
    const alone = d === undefined && !y && s.weekday === undefined;
    push(parts, 'month', monthValue(s.calendar, date, m, alone));
    if (d !== undefined) push(parts, 'literal', numeric && m !== 'narrow' ? '/' : ' ');
    else if (y) push(parts, 'literal', numeric ? '/' : ' ');
  }
  if (d !== undefined) {
    const dayWidth = d === '2-digit' || m === '2-digit' ? '2-digit' : d;
    push(parts, 'day', dayValue(date.day, dayWidth));
    if (y) push(parts, 'literal', numeric && m !== 'narrow' ? '/' : m !== undefined || s.weekday !== undefined ? ', ' : ' ');
  }
  if (y) {
    push(parts, 'year', yearValue(s.calendar, date, isoYear, s.year as string));
    if (s.era !== undefined || showsEra(s.calendar)) writeEra(parts, s, date, isoYear);
  } else if (s.era !== undefined) {
    if (parts.length > 0) push(parts, 'literal', s.weekday !== undefined && m === undefined && d === undefined ? ', ' : ' ');
    push(parts, 'era', eraOf(s, date, isoYear));
  }
}

function emitChinese(
  parts: CalendarPart[], s: CalendarSlots, date: CalendarDate, isoYear: number, weekday: number,
): void {
  const y = yearShown(s);
  const m = s.month;
  const d = s.day;
  const slash = numericMonth(m) && m !== 'narrow';
  if (s.weekday !== undefined) {
    push(parts, 'weekday', weekdayValue(weekday, s.weekday));
    if (m !== undefined || d !== undefined || y) push(parts, 'literal', ', ');
  }
  if (m !== undefined) {
    push(parts, 'month', monthValue(s.calendar, date, m, false));
    if (d !== undefined) push(parts, 'literal', slash ? '/' : ' ');
    else if (y) push(parts, 'literal', slash ? '/' : ' ');
  }
  if (d !== undefined) {
    push(parts, 'day', dayValue(date.day, d === '2-digit' || m === '2-digit' ? '2-digit' : d));
    if (y) push(parts, 'literal', slash ? '/' : ', ');
  }
  if (y) appendYear(parts, s, date, isoYear);
  else if (s.era !== undefined) {
    if (parts.length > 0) push(parts, 'literal', s.era === 'short' && m === undefined && d === undefined ? ', ' : ' ');
    push(parts, 'era', cycleOf(date.year));
  }
}

function emitHebrew(
  parts: CalendarPart[], s: CalendarSlots, date: CalendarDate, isoYear: number, weekday: number,
): void {
  const y = s.year !== undefined;
  const m = s.month;
  const d = s.day;
  if (s.weekday !== undefined) {
    push(parts, 'weekday', weekdayValue(weekday, s.weekday));
    if (m !== undefined || d !== undefined || y) push(parts, 'literal', ', ');
  }
  if (d !== undefined) {
    push(parts, 'day', dayValue(date.day, d === '2-digit' || m === '2-digit' ? '2-digit' : d));
    if (m !== undefined || y) push(parts, 'literal', ' ');
  }
  if (m !== undefined) {
    const alone = d === undefined && !y && s.era === undefined;
    push(parts, 'month', monthValue('hebrew', date, m, alone));
    if (y) push(parts, 'literal', ' ');
  }
  if (y) {
    push(parts, 'year', yearValue('hebrew', date, isoYear, s.year as string));
    if (s.era !== undefined) writeEra(parts, s, date, isoYear);
  } else if (s.era !== undefined) {
    if (parts.length > 0) push(parts, 'literal', s.era === 'short' && m === undefined && d === undefined ? ', ' : ' ');
    push(parts, 'era', 'AM');
  }
}

function emitIso(
  parts: CalendarPart[], s: CalendarSlots, date: CalendarDate, isoYear: number, weekday: number,
): void {
  const y = s.year !== undefined;
  const m = s.month;
  const d = s.day;
  const numeric = m !== undefined && numericMonth(m);
  const together = y || d !== undefined;
  const monthWidth = numeric && together && m === 'numeric' ? '2-digit' : m;
  const dayWidth = d === 'numeric' && (numeric || (y && m === undefined)) ? '2-digit' : d;
  // Beside a month with no day, the weekday comes first.
  const weekdayFirst = m !== undefined && d === undefined && s.era === undefined;
  if (s.weekday !== undefined && weekdayFirst) {
    push(parts, 'weekday', weekdayValue(weekday, s.weekday));
    push(parts, 'literal', ', ');
  }

  if (s.era !== undefined) {
    push(parts, 'era', eraValue('iso8601', date, isoYear, s.era));
    if (y || m !== undefined || d !== undefined || s.weekday !== undefined) push(parts, 'literal', ' ');
  }
  if (y) {
    push(parts, 'year', yearValue('iso8601', date, isoYear, s.year as string));
    if (m !== undefined || d !== undefined) push(parts, 'literal', m === undefined || numeric ? '-' : ' ');
  }
  if (m !== undefined) {
    push(parts, 'month', monthValue('iso8601', date, monthWidth as string, !together && d === undefined && !y));
    if (d !== undefined) push(parts, 'literal', numeric ? '-' : ' ');
  } else if (y && d !== undefined) {
    push(parts, 'literal', '-');
  }
  if (d !== undefined) push(parts, 'day', dayValue(date.day, dayWidth));
  if (s.weekday !== undefined && !weekdayFirst) {
    if (parts.length > 0) push(parts, 'literal', ', ');
    push(parts, 'weekday', weekdayValue(weekday, s.weekday));
  }
}
