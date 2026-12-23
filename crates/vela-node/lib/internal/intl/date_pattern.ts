// A formatter's output has the same shape for every date, so it is worked out once, as a
// pattern that the VM fills in: units below 32 are fields, the others themselves.
const { StringFromCharCode } = primordials;

import type { DateTimeFormatPart } from 'node:internal/intl/date_time_format';

// The numbers are those of `Fields::write` in vela-vm's heap/date.rs.
const FIELD = {
  year: 1, month: 3, day: 8, weekday: 10, hour: 13, minute: 21, second: 23, fractionalSecond: 25, dayPeriod: 28, zone: 29,
};

// The time a pattern is read from: every field a single digit, and no two alike.
export const PROBE = { year: 2003, month: 4, day: 5, weekday: 6, hour: 6, minute: 7, second: 8, ms: 9 };

function digitField(field: number, value: string): number {
  return value.length === 1 ? field : field + 1;
}

// The pattern `parts`, made from [PROBE], came from. `undefined` for what the VM does not write.
export function patternOf(parts: DateTimeFormatPart[], hourCycle: string | undefined, longOffset: boolean): string | undefined {
  let pattern = '';
  for (let i = 0; i < parts.length; i++) {
    const { type, value } = parts[i];
    let field: number;
    if (type === 'literal') {
      pattern += value;
      continue;
    }
    if (type === 'year') {
      if (value === '\u{2019}03') pattern += '\u{2019}';
      field = value === '2003' ? FIELD.year : FIELD.year + 1;
    } else if (type === 'month') {
      field = FIELD.month + (value === '4' ? 0 : value === '04' ? 1 : value === 'April' ? 2 : value === 'Apr' ? 3 : 4);
    } else if (type === 'day') field = digitField(FIELD.day, value);
    else if (type === 'weekday') field = FIELD.weekday + (value === 'Saturday' ? 0 : value === 'Sat' ? 1 : 2);
    else if (type === 'hour') {
      const cycle = hourCycle === 'h11' ? 0 : hourCycle === 'h23' ? 4 : hourCycle === 'h24' ? 6 : 2;
      field = digitField(FIELD.hour + cycle, value);
    } else if (type === 'minute') field = digitField(FIELD.minute, value);
    else if (type === 'second') field = digitField(FIELD.second, value);
    else if (type === 'fractionalSecond') field = FIELD.fractionalSecond + value.length - 1;
    else if (type === 'dayPeriod') field = FIELD.dayPeriod;
    else if (type === 'timeZoneName') field = FIELD.zone + (longOffset ? 1 : 0);
    else return undefined;
    pattern += StringFromCharCode(field);
  }
  return pattern;
}
