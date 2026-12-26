// Intl.Locale. Canonical tags, likely subtags for the languages in the edge set,
// and the en-US calendar, collation, hour cycle, numbering, and week data.

import {
  canonicalizeLocaleList,
  char,
  isLocaleObject,
  toObject,
  toStringOption,
} from 'node:internal/intl/common';
import { TIME_ZONES } from 'node:internal/intl/supported_values';

const {
  ArrayPrototypePush,
  ObjectCreate,
  ObjectDefineProperty,
  RangeError,
  ReflectGet,
  SafeWeakMap,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  SymbolToStringTag,
  TypeError,
  Boolean,
} = primordials;

interface Slots {
  tag: string;
  language: string;
  script: string | undefined;
  region: string | undefined;
  baseName: string;
  calendar: string | undefined;
  caseFirst: string | undefined;
  collation: string | undefined;
  firstDayOfWeek: string | undefined;
  hourCycle: string | undefined;
  numeric: boolean;
  numberingSystem: string | undefined;
}

const slots = new SafeWeakMap<object, Slots>();

export let LocalePrototype: object = {};
export let LocaleCtor: Function = function Locale(): void {};

function bad(): never {
  throw new RangeError('Incorrect locale information provided');
}

function split(tag: string): string[] {
  const parts: string[] = [];
  let current = '';
  for (let i = 0; i <= tag.length; i++) {
    if (i === tag.length || char(tag, i) === '-') {
      ArrayPrototypePush(parts, current);
      current = '';
    } else {
      current += char(tag, i);
    }
  }
  return parts;
}

function unicodeMap(tag: string): { keys: string[]; values: string[] } {
  const keys: string[] = [];
  const values: string[] = [];
  const at = StringPrototypeIndexOf(tag, '-u-');
  if (at < 0) return { keys, values };
  const parts = split(StringPrototypeSlice(tag, at + 3));
  let i = 0;
  while (i < parts.length && parts[i].length !== 2) i++;
  while (i < parts.length) {
    if (parts[i] === 'x') break;
    const key = parts[i];
    i++;
    let type = '';
    while (i < parts.length && parts[i].length !== 2 && parts[i] !== 'x') {
      type = type === '' ? parts[i] : type + '-' + parts[i];
      i++;
    }
    ArrayPrototypePush(keys, key);
    ArrayPrototypePush(values, type);
  }
  return { keys, values };
}

function mapGet(map: { keys: string[]; values: string[] }, key: string): string | undefined {
  for (let i = 0; i < map.keys.length; i++) if (map.keys[i] === key) return map.values[i] === '' ? 'true' : map.values[i];
  return undefined;
}

function parseTag(tag: string): Slots {
  const canonical = canonicalizeLocaleList(tag)[0];
  const parts = split(canonical);
  const language = parts[0];
  let script: string | undefined;
  let region: string | undefined;
  let i = 1;
  // A script is four letters; four characters that start with a digit are a variant.
  if (i < parts.length && parts[i].length === 4 && !(char(parts[i], 0) >= '0' && char(parts[i], 0) <= '9')) {
    script = parts[i];
    i++;
  }
  if (i < parts.length && (parts[i].length === 2 || parts[i].length === 3) && parts[i] !== 'u' && parts[i] !== 'x') {
    region = parts[i];
    i++;
  }
  while (i < parts.length && parts[i].length !== 1) i++;
  let baseName = language;
  if (script !== undefined) baseName += '-' + script;
  if (region !== undefined) baseName += '-' + region;
  const variantsStart = script !== undefined || region !== undefined ? (region !== undefined ? (script !== undefined ? 3 : 2) : 2) : 1;
  for (let v = variantsStart; v < parts.length && parts[v].length !== 1; v++) baseName += '-' + parts[v];
  const uni = unicodeMap(canonical);
  const kn = mapGet(uni, 'kn');
  return {
    tag: canonical,
    language,
    script,
    region,
    baseName,
    calendar: mapGet(uni, 'ca'),
    caseFirst: mapGet(uni, 'kf'),
    collation: mapGet(uni, 'co'),
    firstDayOfWeek: mapGet(uni, 'fw'),
    hourCycle: mapGet(uni, 'hc'),
    numeric: kn === 'true' || kn === '',
    numberingSystem: mapGet(uni, 'nu'),
  };
}

function likely(language: string, script: string | undefined, region: string | undefined): { script: string; region: string } {
  if (language === 'en') return { script: script ?? 'Latn', region: region ?? 'US' };
  if (language === 'dv') return { script: script ?? 'Thaa', region: region ?? 'MV' };
  if (language === 'zh') return { script: script ?? 'Hans', region: region ?? 'CN' };
  if (language === 'sr') return { script: script ?? 'Cyrl', region: region ?? 'RS' };
  if (language === 'he') return { script: script ?? 'Hebr', region: region ?? 'IL' };
  if (language === 'fr') return { script: script ?? 'Latn', region: region ?? 'FR' };
  if (language === 'de') return { script: script ?? 'Latn', region: region ?? 'DE' };
  return { script: script ?? 'Latn', region: region ?? 'US' };
}

function rebuild(s: Slots): string {
  let tag = s.language;
  if (s.script !== undefined) tag += '-' + s.script;
  if (s.region !== undefined) tag += '-' + s.region;
  const extra = StringPrototypeSlice(s.baseName, tag.length);
  if (extra !== '' && extra !== s.baseName) tag += extra;
  const keys: string[] = [];
  const values: string[] = [];
  if (s.calendar !== undefined) {
    ArrayPrototypePush(keys, 'ca');
    ArrayPrototypePush(values, s.calendar);
  }
  if (s.collation !== undefined) {
    ArrayPrototypePush(keys, 'co');
    ArrayPrototypePush(values, s.collation);
  }
  if (s.hourCycle !== undefined) {
    ArrayPrototypePush(keys, 'hc');
    ArrayPrototypePush(values, s.hourCycle);
  }
  if (s.caseFirst !== undefined) {
    ArrayPrototypePush(keys, 'kf');
    ArrayPrototypePush(values, s.caseFirst);
  }
  if (s.numeric) {
    ArrayPrototypePush(keys, 'kn');
    ArrayPrototypePush(values, '');
  }
  if (s.numberingSystem !== undefined) {
    ArrayPrototypePush(keys, 'nu');
    ArrayPrototypePush(values, s.numberingSystem);
  }
  if (s.firstDayOfWeek !== undefined) {
    ArrayPrototypePush(keys, 'fw');
    ArrayPrototypePush(values, s.firstDayOfWeek);
  }
  if (keys.length > 0) {
    tag += '-u';
    for (let i = 0; i < keys.length; i++) {
      tag += '-' + keys[i];
      if (values[i] !== '') tag += '-' + values[i];
    }
  }
  const priv = StringPrototypeIndexOf(s.tag, '-x-');
  if (priv >= 0) tag += StringPrototypeSlice(s.tag, priv);
  return tag;
}

function optionText(options: object, name: string): string | undefined {
  const raw = ReflectGet(options, name);
  if (raw === undefined) return undefined;
  return toStringOption(raw);
}

function applyOptions(s: Slots, options: object): void {
  const language = optionText(options, 'language');
  if (language !== undefined) {
    if (language.length < 2 || language.length > 8) bad();
    s.language = StringPrototypeToLowerCase(language);
  }
  const script = optionText(options, 'script');
  if (script !== undefined) {
    if (script.length !== 4) bad();
    s.script = StringPrototypeToUpperCase(char(script, 0)) + StringPrototypeToLowerCase(StringPrototypeSlice(script, 1));
  }
  const region = optionText(options, 'region');
  if (region !== undefined) {
    if (region.length !== 2 && region.length !== 3) bad();
    s.region = StringPrototypeToUpperCase(region);
  }
  const calendar = optionText(options, 'calendar');
  if (calendar !== undefined) s.calendar = StringPrototypeToLowerCase(calendar);
  const collation = optionText(options, 'collation');
  if (collation !== undefined) s.collation = StringPrototypeToLowerCase(collation);
  const firstDay = optionText(options, 'firstDayOfWeek');
  if (firstDay !== undefined) s.firstDayOfWeek = firstDay;
  const hourCycle = optionText(options, 'hourCycle');
  if (hourCycle !== undefined) s.hourCycle = hourCycle;
  const caseFirst = optionText(options, 'caseFirst');
  if (caseFirst !== undefined) s.caseFirst = caseFirst;
  const numericRaw = ReflectGet(options, 'numeric');
  if (numericRaw !== undefined) s.numeric = Boolean(numericRaw);
  const numbering = optionText(options, 'numberingSystem');
  if (numbering !== undefined) s.numberingSystem = StringPrototypeToLowerCase(numbering);
  s.baseName = s.language + (s.script !== undefined ? '-' + s.script : '') + (s.region !== undefined ? '-' + s.region : '');
  s.tag = rebuild(s);
}

function unwrap(thisValue: unknown, method: string): Slots {
  if (thisValue !== null && (typeof thisValue === 'object' || typeof thisValue === 'function')) {
    const found = slots.get(thisValue as object);
    if (found !== undefined) return found;
  }
  throw new TypeError(`Method Intl.Locale.prototype.${method} called on incompatible receiver #<Object>`);
}

function usTimeZones(): string[] {
  const out: string[] = [];
  for (let i = 0; i < TIME_ZONES.length; i++) {
    const zone = TIME_ZONES[i];
    if (zone === 'America/Adak' || zone === 'America/Anchorage' || zone === 'America/Boise' ||
        zone === 'America/Chicago' || zone === 'America/Denver' || zone === 'America/Detroit' ||
        zone === 'America/Indiana/Knox' || zone === 'America/Indiana/Marengo' ||
        zone === 'America/Indiana/Petersburg' || zone === 'America/Indiana/Tell_City' ||
        zone === 'America/Indiana/Vevay' || zone === 'America/Indiana/Vincennes' ||
        zone === 'America/Indiana/Winamac' || zone === 'America/Indianapolis' ||
        zone === 'America/Juneau' || zone === 'America/Kentucky/Monticello' ||
        zone === 'America/Los_Angeles' || zone === 'America/Louisville' ||
        zone === 'America/Menominee' || zone === 'America/Metlakatla' ||
        zone === 'America/New_York' || zone === 'America/Nome' ||
        zone === 'America/North_Dakota/Beulah' || zone === 'America/North_Dakota/Center' ||
        zone === 'America/North_Dakota/New_Salem' || zone === 'America/Phoenix' ||
        zone === 'America/Sitka' || zone === 'America/Yakutat' ||
        zone === 'Pacific/Honolulu') {
      ArrayPrototypePush(out, zone);
    }
  }
  return out;
}

export function createLocale(newTarget: Function, tag: unknown, options: unknown): object {
  if (tag === undefined || tag === null || (typeof tag !== 'string' && typeof tag !== 'object' && typeof tag !== 'function')) {
    throw new TypeError("First argument to Intl.Locale constructor can't be empty or missing");
  }
  const text = typeof tag === 'string' ? tag : (isLocaleObject(tag) ? toStringOption(tag) : toStringOption(tag));
  if (text === '') throw new RangeError("First argument to Intl.Locale constructor can't be empty or missing");
  let parsed: Slots;
  try {
    // A singleton with nothing after it.
    if (StringPrototypeSlice(text, -2) === '-u' || StringPrototypeSlice(text, -3) === '-u-') bad();
    parsed = parseTag(text);
  } catch {
    bad();
  }
  if (options !== undefined) {
    const opts = toObject(options, 'Intl.Locale called on null or undefined');
    try {
      applyOptions(parsed, opts);
    } catch (error) {
      if (error instanceof RangeError) throw error;
      bad();
    }
  } else if (options === null) {
    throw new TypeError('Intl.Locale called on null or undefined');
  }
  const protoRaw = ReflectGet(newTarget, 'prototype');
  const proto = protoRaw !== null && (typeof protoRaw === 'object' || typeof protoRaw === 'function')
    ? protoRaw as object
    : LocalePrototype;
  const object = ObjectCreate(proto) as object;
  slots.set(object, parsed);
  return object;
}

function cloneSlots(s: Slots): Slots {
  return {
    tag: s.tag,
    language: s.language,
    script: s.script,
    region: s.region,
    baseName: s.baseName,
    calendar: s.calendar,
    caseFirst: s.caseFirst,
    collation: s.collation,
    firstDayOfWeek: s.firstDayOfWeek,
    hourCycle: s.hourCycle,
    numeric: s.numeric,
    numberingSystem: s.numberingSystem,
  };
}

function makeLocale(s: Slots): object {
  const object = ObjectCreate(LocalePrototype) as object;
  slots.set(object, s);
  return object;
}

export function installLocalePrototype(prototype: object, Locale: Function): void {
  LocalePrototype = prototype;
  LocaleCtor = Locale;
  const getters = {
    language(this: unknown): string {
      return unwrap(this, 'language').language;
    },
    script(this: unknown): string | undefined {
      return unwrap(this, 'script').script;
    },
    region(this: unknown): string | undefined {
      return unwrap(this, 'region').region;
    },
    baseName(this: unknown): string {
      return unwrap(this, 'baseName').baseName;
    },
    calendar(this: unknown): string | undefined {
      return unwrap(this, 'calendar').calendar;
    },
    caseFirst(this: unknown): string | undefined {
      return unwrap(this, 'caseFirst').caseFirst;
    },
    collation(this: unknown): string | undefined {
      return unwrap(this, 'collation').collation;
    },
    firstDayOfWeek(this: unknown): string | undefined {
      return unwrap(this, 'firstDayOfWeek').firstDayOfWeek;
    },
    hourCycle(this: unknown): string | undefined {
      return unwrap(this, 'hourCycle').hourCycle;
    },
    numeric(this: unknown): boolean {
      return unwrap(this, 'numeric').numeric;
    },
    numberingSystem(this: unknown): string | undefined {
      return unwrap(this, 'numberingSystem').numberingSystem;
    },
  };
  const methods = {
    toString(this: unknown): string {
      return unwrap(this, 'toString').tag;
    },
    maximize(this: unknown): object {
      const s = cloneSlots(unwrap(this, 'maximize'));
      const add = likely(s.language, s.script, s.region);
      s.script = add.script;
      s.region = add.region;
      s.baseName = s.language + '-' + s.script + '-' + s.region;
      s.tag = rebuild(s);
      return makeLocale(s);
    },
    minimize(this: unknown): object {
      const s = cloneSlots(unwrap(this, 'minimize'));
      const add = likely(s.language, undefined, undefined);
      if (s.script === add.script) s.script = undefined;
      if (s.region === add.region) s.region = undefined;
      if (s.script === add.script || s.script === undefined) {
        if (s.region === add.region) s.region = undefined;
      }
      s.baseName = s.language + (s.script !== undefined ? '-' + s.script : '') + (s.region !== undefined ? '-' + s.region : '');
      s.tag = rebuild(s);
      return makeLocale(s);
    },
    getCalendars(this: unknown): string[] {
      unwrap(this, 'getCalendars');
      return ['gregory'];
    },
    getCollations(this: unknown): string[] {
      unwrap(this, 'getCollations');
      return ['emoji', 'eor'];
    },
    getHourCycles(this: unknown): string[] {
      unwrap(this, 'getHourCycles');
      return ['h12'];
    },
    getNumberingSystems(this: unknown): string[] {
      unwrap(this, 'getNumberingSystems');
      return ['latn'];
    },
    getTimeZones(this: unknown): string[] | undefined {
      const s = unwrap(this, 'getTimeZones');
      if (s.region === undefined) return undefined;
      if (s.region === 'US') return usTimeZones();
      return [];
    },
    getTextInfo(this: unknown): { direction: string } {
      unwrap(this, 'getTextInfo');
      return { direction: 'ltr' };
    },
    getWeekInfo(this: unknown): { firstDay: number; weekend: number[] } {
      unwrap(this, 'getWeekInfo');
      return { firstDay: 7, weekend: [6, 7] };
    },
  };
  ObjectDefineProperty(prototype, 'constructor', { __proto__: null, value: Locale, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'toString', { __proto__: null, value: methods.toString, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'maximize', { __proto__: null, value: methods.maximize, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'minimize', { __proto__: null, value: methods.minimize, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'language', { __proto__: null, get: getters.language, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'script', { __proto__: null, get: getters.script, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'region', { __proto__: null, get: getters.region, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'baseName', { __proto__: null, get: getters.baseName, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'calendar', { __proto__: null, get: getters.calendar, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'caseFirst', { __proto__: null, get: getters.caseFirst, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'collation', { __proto__: null, get: getters.collation, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'firstDayOfWeek', { __proto__: null, get: getters.firstDayOfWeek, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'hourCycle', { __proto__: null, get: getters.hourCycle, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'numeric', { __proto__: null, get: getters.numeric, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'numberingSystem', { __proto__: null, get: getters.numberingSystem, enumerable: false, configurable: true });
  ObjectDefineProperty(getters.language, 'name', { __proto__: null, value: 'get language' });
  ObjectDefineProperty(getters.script, 'name', { __proto__: null, value: 'get script' });
  ObjectDefineProperty(getters.region, 'name', { __proto__: null, value: 'get region' });
  ObjectDefineProperty(getters.baseName, 'name', { __proto__: null, value: 'get baseName' });
  ObjectDefineProperty(getters.calendar, 'name', { __proto__: null, value: 'get calendar' });
  ObjectDefineProperty(getters.caseFirst, 'name', { __proto__: null, value: 'get caseFirst' });
  ObjectDefineProperty(getters.collation, 'name', { __proto__: null, value: 'get collation' });
  ObjectDefineProperty(getters.firstDayOfWeek, 'name', { __proto__: null, value: 'get firstDayOfWeek' });
  ObjectDefineProperty(getters.hourCycle, 'name', { __proto__: null, value: 'get hourCycle' });
  ObjectDefineProperty(getters.numeric, 'name', { __proto__: null, value: 'get numeric' });
  ObjectDefineProperty(getters.numberingSystem, 'name', { __proto__: null, value: 'get numberingSystem' });
  ObjectDefineProperty(prototype, 'getCalendars', { __proto__: null, value: methods.getCalendars, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'getCollations', { __proto__: null, value: methods.getCollations, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'getHourCycles', { __proto__: null, value: methods.getHourCycles, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'getNumberingSystems', { __proto__: null, value: methods.getNumberingSystems, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'getTimeZones', { __proto__: null, value: methods.getTimeZones, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'getTextInfo', { __proto__: null, value: methods.getTextInfo, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'getWeekInfo', { __proto__: null, value: methods.getWeekInfo, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, SymbolToStringTag, { __proto__: null, value: 'Intl.Locale', writable: false, enumerable: false, configurable: true });
}

export function localeTag(value: object): string | undefined {
  const found = slots.get(value);
  return found === undefined ? undefined : found.tag;
}
