// The English regions write en-US's dates with their own order, widths and punctuation.

import { char } from 'node:internal/intl/common';
import { AU_NUMBERS, CA_NUMBERS, GB_NUMBERS, IE_NUMBERS, IN_NUMBERS, NZ_NUMBERS, ZA_NUMBERS, type NumberRegion } from 'node:internal/intl/region_numbers';

const { ArrayPrototypePush, ObjectCreate, StringPrototypeIndexOf, StringPrototypeSlice } = primordials;

/** Which of the day and month a numeric date pads. */
interface Widths { day: boolean; month: boolean }

export interface Region {
  /** Numeric dates: day/month/year, or year, month and day joined by `join`. */
  order: 'dmy' | 'ymd';
  join: string;
  /** Padding of a whole numeric date, one with no year, one with a weekday, and `dateStyle: 'short'`. */
  full: Widths;
  bare: Widths;
  withWeekday: Widths;
  short: Widths;
  shortYear: 'numeric' | '2-digit';
  /** Textual dates put the day first; CA writes them as US does. */
  dayFirst: boolean;
  am: string;
  pm: string;
  /** The hour cycle of a locale that asks for none. */
  cycle: 'h12' | 'h23';
  fraction: string;
  numbers: NumberRegion;
}

const BOTH: Widths = { day: true, month: true };
const NEITHER: Widths = { day: false, month: false };
const MONTH: Widths = { day: false, month: true };

function region(numbers: NumberRegion, changes: Partial<Region>): Region {
  return {
    order: 'dmy', join: '/', full: BOTH, bare: NEITHER, withWeekday: BOTH, short: BOTH,
    shortYear: 'numeric', dayFirst: true, am: 'am', pm: 'pm', cycle: 'h12', fraction: '.', numbers, ...changes,
  };
}

const GB = region(GB_NUMBERS, { bare: BOTH, cycle: 'h23' });
const CA = region(CA_NUMBERS, { order: 'ymd', join: '-', bare: BOTH, dayFirst: false, am: 'a.m.', pm: 'p.m.' });
const AU = region(AU_NUMBERS, { short: NEITHER, shortYear: '2-digit' });
const NZ = region(NZ_NUMBERS, { full: MONTH });
const IE = region(IE_NUMBERS, { full: NEITHER, withWeekday: NEITHER, cycle: 'h23' });
const IN = region(IN_NUMBERS, { full: NEITHER, withWeekday: NEITHER, shortYear: '2-digit', am: 'AM', pm: 'PM' });
const ZA = region(ZA_NUMBERS, { order: 'ymd', bare: BOTH, cycle: 'h23', fraction: ',' });

function named(code: string): Region | undefined {
  switch (code) {
    case 'GB': return GB;
    case 'CA': return CA;
    case 'AU': return AU;
    case 'NZ': return NZ;
    case 'IE': return IE;
    case 'IN': return IN;
    case 'ZA': return ZA;
    default: return undefined;
  }
}

/** The region of the first supported tag that writes dates its own way. */
export function regionOf(locale: string): Region | undefined {
  let at = StringPrototypeIndexOf(locale, '-');
  while (at >= 0) {
    const next = StringPrototypeIndexOf(locale, '-', at + 1);
    const subtag = StringPrototypeSlice(locale, at + 1, next < 0 ? locale.length : next);
    if (subtag.length === 2) return named(subtag);
    // With a script, ICU falls back to plain English.
    if (subtag.length === 1 || subtag.length === 4) break;
    at = next;
  }
  return undefined;
}

export interface RegionSlots {
  region: Region | undefined;
  weekday: string | undefined;
  era: string | undefined;
  year: string | undefined;
  month: string | undefined;
  day: string | undefined;
  dateStyle: string | undefined;
  calendar: string;
}

export interface RegionPart {
  type: string;
  value: string;
}

function numeric(width: string | undefined): boolean {
  return width === 'numeric' || width === '2-digit';
}

/** Whether a textual date pads its day: ZA beside a short month, and in its long and full styles. */
export function padsTextualDay(r: Region, s: RegionSlots): boolean {
  if (r.fraction !== ',' || s.day === undefined || s.calendar === 'japanese') return false;
  if (s.dateStyle !== undefined) return true;
  return s.month !== 'long' && s.weekday !== 'long' && s.year !== '2-digit' && s.era === undefined;
}

/** The padding of the day and month of a numeric date of these fields. */
export function regionWidths(r: Region, s: RegionSlots): Widths {
  // A Japanese year of an era has its date unpadded.
  if (s.calendar === 'japanese' && s.month !== '2-digit' && s.day !== '2-digit') return NEITHER;
  // AU writes a two-digit year's date unpadded, and a padded month takes the day with it.
  if (r === AU && s.year !== undefined && s.dateStyle === undefined) {
    if (s.month === '2-digit') return BOTH;
    if (s.year === '2-digit' && s.day !== '2-digit') return NEITHER;
  }
  // ZA writes a date with no year month first and padded, unless both were asked padded.
  const zaBare = r.fraction === ',' && s.year === undefined;
  if (s.month === '2-digit' || s.day === '2-digit') {
    return { day: zaBare || s.day === '2-digit', month: zaBare || s.month === '2-digit' };
  }
  if (s.day === undefined) return MONTH;
  // A date with its era has one pattern; CA's is US's.
  if (s.era !== undefined && s.year !== undefined) return r.dayFirst ? BOTH : NEITHER;
  if (s.dateStyle === 'short') return r.short;
  if (s.weekday !== undefined) return r.withWeekday;
  return s.year === undefined ? r.bare : r.full;
}

function padded(value: string, pad: boolean): string {
  return pad && value.length === 1 ? '0' + value : value;
}

function add(out: RegionPart[], type: string, value: string): void {
  if (type === 'literal' && out.length > 0 && out[out.length - 1].type === 'literal') out[out.length - 1].value += value;
  else ArrayPrototypePush(out, { type, value });
}

/** What goes between a weekday and the date after it. */
function weekdayGap(r: Region, s: RegionSlots): string {
  if (!r.dayFirst) return ', ';
  const textual = !numeric(s.month);
  const short = s.weekday === 'short' && s.month !== 'long';
  const irish = r.cycle === 'h23' && r.order === 'dmy' && !r.bare.day;
  const australian = r.shortYear === '2-digit' && !r.short.day;
  if (s.dateStyle === 'full') return irish ? ' ' : ', ';
  if (s.era !== undefined) return ', ';
  if (s.day === undefined) return ', ';
  if (s.year !== undefined) {
    if (australian) return ' ';
    return irish && textual && short ? ' ' : ', ';
  }
  // British and Australian dates with no year take none; India and Canada keep it.
  if (australian || (r.cycle === 'h23' && r.bare.day && r.order === 'dmy')) return ' ';
  if (!textual || r.am === 'AM') return ', ';
  return short ? ', ' : ' ';
}

/** `parts`, an en-US date, as region `r` writes it. */
export function regionDate(parts: RegionPart[], r: Region, s: RegionSlots): void {
  const found: Record<string, number | undefined> = ObjectCreate(null) as Record<string, number | undefined>;
  for (let i = 0; i < parts.length; i++) found[parts[i].type] ??= i;
  const { weekday, year, month, day } = found;
  const out: RegionPart[] = [];
  let last: number;
  if (weekday !== undefined && day !== undefined && month === undefined) {
    add(out, 'weekday', parts[weekday].value);
    add(out, 'literal', ' ');
    add(out, 'day', parts[day].value);
    if (year !== undefined) {
      add(out, 'literal', ' ');
      add(out, 'year', parts[year].value);
    }
    last = year ?? weekday;
  } else if (month === undefined || (day === undefined && (year === undefined || !numeric(s.month)))) {
    return;
  } else if (numeric(s.month)) {
    // CA writes a whole date with its era as US does.
    if (!r.dayFirst && s.era !== undefined && year !== undefined) return;
    const widths = regionWidths(r, s);
    const m = padded(parts[month].value, widths.month);
    const d = day === undefined ? undefined : padded(parts[day].value, widths.day);
    if (weekday !== undefined) {
      add(out, 'weekday', parts[weekday].value);
      add(out, 'literal', weekdayGap(r, s));
    }
    const monthFirst = year === undefined && (r.join === '-' || (r.order === 'ymd' && !(s.month === '2-digit' && s.day === '2-digit')));
    // A month with its year, or a date with its era, has the year last outside CA.
    if (r.order === 'ymd' && year !== undefined && (r.join === '-' || (day !== undefined && s.era === undefined))) {
      add(out, 'year', parts[year].value);
      add(out, 'literal', r.join);
      add(out, 'month', m);
      if (d !== undefined) {
        add(out, 'literal', r.join);
        add(out, 'day', d);
      }
    } else if (monthFirst && d !== undefined) {
      add(out, 'month', m);
      add(out, 'literal', r.join);
      add(out, 'day', d);
    } else {
      if (d !== undefined) {
        add(out, 'day', d);
        add(out, 'literal', r.join);
      }
      add(out, 'month', m);
      if (year !== undefined) {
        add(out, 'literal', r.join);
        add(out, 'year', parts[year].value);
      }
    }
    last = year ?? day ?? month;
  } else {
    if (!r.dayFirst || day === undefined) return;
    if (weekday !== undefined) {
      add(out, 'weekday', parts[weekday].value);
      add(out, 'literal', weekdayGap(r, s));
    }
    add(out, 'day', padded(parts[day].value, padsTextualDay(r, s)));
    add(out, 'literal', ' ');
    add(out, 'month', parts[month].value);
    if (year !== undefined) {
      const before = parts[year - 1].value;
      add(out, 'literal', char(before, before.length - 1) === '’' ? ' ’' : ' ');
      add(out, 'year', parts[year].value);
    }
    last = year ?? day;
  }
  for (let i = last + 1; i < parts.length; i++) add(out, parts[i].type, parts[i].value);
  parts.length = 0;
  for (let i = 0; i < out.length; i++) ArrayPrototypePush(parts, out[i]);
}
