// Time-zone identity and offset for Intl.DateTimeFormat: UTC and its aliases, offset strings and
// Etc/GMT±N here, and other names from the zone database.

import { char } from 'node:internal/intl/common';
import { ZONE_LINKS } from 'node:internal/intl/date_data';

const {
  MathAbs,
  MathFloor,
  ObjectPrototypeHasOwnProperty,
  StringPrototypeCharCodeAt,
  StringPrototypeSlice,
  StringPrototypeToLowerCase,
} = primordials;

export type ZoneInfo = [canonicalId: string, offsetMs: number, isDaylight: boolean];

function pad2(n: number): string {
  return n < 10 ? '0' + n : '' + n;
}

function digits(text: string, from: number, count: number): number | undefined {
  if (from + count > text.length) return undefined;
  let n = 0;
  for (let i = 0; i < count; i++) {
    const c = char(text, from + i);
    if (c < '0' || c > '9') return undefined;
    n = n * 10 + (StringPrototypeCharCodeAt(c, 0) - 48);
  }
  return n;
}

function canonicalOffset(sign: number, hours: number, minutes: number): string | undefined {
  if (hours > 23 || minutes > 59) return undefined;
  if (hours === 0 && minutes === 0) return '+00:00';
  return (sign < 0 ? '-' : '+') + pad2(hours) + ':' + pad2(minutes);
}

function parseOffsetId(id: string): ZoneInfo | undefined {
  if (id.length < 2) return undefined;
  const signChar = char(id, 0);
  if (signChar !== '+' && signChar !== '-') return undefined;
  const sign = signChar === '-' ? -1 : 1;
  let hours: number | undefined;
  let minutes = 0;
  if (id.length === 3) {
    hours = digits(id, 1, 2);
  } else if (id.length === 5) {
    hours = digits(id, 1, 2);
    minutes = digits(id, 3, 2) ?? -1;
  } else if (id.length === 6 && char(id, 3) === ':') {
    hours = digits(id, 1, 2);
    minutes = digits(id, 4, 2) ?? -1;
  } else {
    return undefined;
  }
  if (hours === undefined || minutes < 0) return undefined;
  const canonical = canonicalOffset(sign, hours, minutes);
  if (canonical === undefined) return undefined;
  return [canonical, sign * (hours * 60 + minutes) * 60000, false];
}

function parseEtcGmt(id: string): ZoneInfo | undefined {
  const lower = StringPrototypeToLowerCase(id);
  if (lower === 'etc/gmt' || lower === 'etc/gmt0' || lower === 'etc/gmt+0' || lower === 'etc/gmt-0') {
    return ['UTC', 0, false];
  }
  if (lower.length < 8 || StringPrototypeSlice(lower, 0, 7) !== 'etc/gmt') return undefined;
  const signChar = char(lower, 7);
  if (signChar !== '+' && signChar !== '-') return undefined;
  const rest = StringPrototypeSlice(lower, 8);
  if (rest.length === 0 || rest.length > 2) return undefined;
  let hours = 0;
  for (let i = 0; i < rest.length; i++) {
    const c = char(rest, i);
    if (c < '0' || c > '9') return undefined;
    hours = hours * 10 + (StringPrototypeCharCodeAt(c, 0) - 48);
  }
  if (signChar === '+' && hours > 12) return undefined;
  if (signChar === '-' && hours > 14) return undefined;
  // POSIX: Etc/GMT+5 is five hours behind UTC.
  const offsetHours = signChar === '+' ? -hours : hours;
  const canonical = 'Etc/GMT' + signChar + rest;
  return [canonical, offsetHours * 3600000, false];
}

function utcAlias(id: string): boolean {
  const lower = StringPrototypeToLowerCase(id);
  return lower === 'utc' || lower === 'gmt' || lower === 'etc/utc' || lower === 'etc/gmt' ||
    lower === 'etc/uct' || lower === 'etc/universal' || lower === 'etc/zulu' ||
    lower === 'uct' || lower === 'universal' || lower === 'zulu' ||
    lower === 'gmt0' || lower === 'gmt+0' || lower === 'gmt-0' ||
    lower === 'greenwich' || lower === 'etc/greenwich';
}

// `[id, offset, daylight]` from the zone database for a name in any case, or for the system's
// zone: the offset in milliseconds east of UTC at `epochMs`. `undefined` for unknown names.
declare function __vela_native(name: 'zoneInfo', id: string | undefined, epochMs: number): [string | undefined, number, boolean] | undefined;

function databaseZone(id: string | undefined, epochMs: number): ZoneInfo | undefined {
  const info = __vela_native('zoneInfo', id, epochMs);
  if (info === undefined) return undefined;
  const name = info[0];
  // A zone file without a name of its own.
  if (name === undefined) return [info[1] === 0 ? 'UTC' : offsetIdFromMs(info[1]), info[1], info[2]];
  return [ObjectPrototypeHasOwnProperty(ZONE_LINKS, name) ? ZONE_LINKS[name] : name, info[1], info[2]];
}

export function canonicalTimeZone(id: string): string | undefined {
  if (utcAlias(id)) return 'UTC';
  const offset = parseOffsetId(id);
  if (offset !== undefined) return offset[0];
  const etc = parseEtcGmt(id);
  if (etc !== undefined) return etc[0];
  const hosted = databaseZone(id, 0);
  if (hosted !== undefined) return hosted[0];
  return undefined;
}

export function zoneInfo(id: string | undefined, epochMs: number): ZoneInfo | undefined {
  if (id === undefined) return databaseZone(undefined, epochMs);
  if (utcAlias(id)) return ['UTC', 0, false];
  const offset = parseOffsetId(id);
  if (offset !== undefined) return offset;
  const etc = parseEtcGmt(id);
  if (etc !== undefined) return etc;
  return databaseZone(id, epochMs);
}

function offsetIdFromMs(offsetMs: number): string {
  const sign = offsetMs < 0 ? -1 : 1;
  const abs = MathAbs(offsetMs) / 60000;
  const hours = MathFloor(abs / 60);
  const minutes = abs % 60;
  return canonicalOffset(sign, hours, minutes) ?? '+00:00';
}
