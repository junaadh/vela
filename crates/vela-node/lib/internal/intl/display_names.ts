// Intl.DisplayNames for en-US.

import {
  canonicalizeLocaleList,
  char,
  getStringOption,
  resolveLocale,
  supportedLocalesOf as supportedLocalesOfShared,
  toObject,
  toStringOption,
} from 'node:internal/intl/common';
import {
  CALENDAR_NAMES,
  CURRENCY_NAMES,
  FIELD_LONG,
  FIELD_NARROW,
  FIELD_SHORT,
  LANGUAGE_DIALECT,
  LANGUAGE_DIALECT_SHORT,
  LANGUAGE_STANDARD,
  REGION_LONG,
  REGION_SHORT,
  SCRIPT_NAMES,
} from 'node:internal/intl/display_data';

const {
  ObjectCreate,
  ObjectDefineProperty,
  ObjectPrototypeHasOwnProperty,
  RangeError,
  ReflectGet,
  SafeWeakMap,
  StringPrototypeSlice,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  SymbolToStringTag,
  TypeError,
} = primordials;

interface Slots {
  locale: string;
  style: string;
  type: string;
  fallback: string;
  languageDisplay: string;
}

const slots = new SafeWeakMap<object, Slots>();

export let DisplayNamesPrototype: object = {};

function unwrap(thisValue: unknown, method: string): Slots {
  if (thisValue !== null && (typeof thisValue === 'object' || typeof thisValue === 'function')) {
    const found = slots.get(thisValue as object);
    if (found !== undefined) return found;
  }
  throw new TypeError(`Method Intl.DisplayNames.prototype.${method} called on incompatible receiver #<Object>`);
}

function lookup(table: Record<string, string>, code: string): string | undefined {
  if (ObjectPrototypeHasOwnProperty(table, code)) return table[code];
  return undefined;
}

function validRegion(code: string): boolean {
  if (code.length === 2) {
    return ((char(code, 0) >= 'A' && char(code, 0) <= 'Z') || (char(code, 0) >= 'a' && char(code, 0) <= 'z')) &&
      ((char(code, 1) >= 'A' && char(code, 1) <= 'Z') || (char(code, 1) >= 'a' && char(code, 1) <= 'z'));
  }
  if (code.length === 3) {
    return char(code, 0) >= '0' && char(code, 0) <= '9' &&
      char(code, 1) >= '0' && char(code, 1) <= '9' &&
      char(code, 2) >= '0' && char(code, 2) <= '9';
  }
  return false;
}

function validCurrency(code: string): boolean {
  if (code.length !== 3) return false;
  for (let i = 0; i < 3; i++) {
    const c = char(code, i);
    if (!((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z'))) return false;
  }
  return true;
}

function validScript(code: string): boolean {
  if (code.length !== 4) return false;
  for (let i = 0; i < 4; i++) {
    const c = char(code, i);
    if (!((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z'))) return false;
  }
  return true;
}

function validLanguage(code: string): boolean {
  if (code === '' || char(code, 0) === '-' || char(code, code.length - 1) === '-') return false;
  for (let i = 0; i < code.length; i++) {
    const c = char(code, i);
    const ok = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c === '-';
    if (!ok) return false;
  }
  return true;
}

function canonicalScript(code: string): string {
  return StringPrototypeToUpperCase(char(code, 0)) + StringPrototypeToLowerCase(StringPrototypeSlice(code, 1));
}

function displayOf(s: Slots, codeRaw: unknown): string | undefined {
  const code = toStringOption(codeRaw);
  let name: string | undefined;
  let fallbackCode = code;
  if (s.type === 'region') {
    if (!validRegion(code)) throw new RangeError('invalid_argument');
    fallbackCode = code.length === 2 ? StringPrototypeToUpperCase(code) : code;
    const table = s.style === 'long' ? REGION_LONG : REGION_SHORT;
    name = lookup(table, fallbackCode);
  } else if (s.type === 'language') {
    if (!validLanguage(code)) throw new RangeError('invalid_argument');
    const canon = canonicalizeLocaleList(code)[0];
    fallbackCode = canon;
    const table = s.languageDisplay === 'standard'
      ? LANGUAGE_STANDARD
      : (s.style === 'long' ? LANGUAGE_DIALECT : LANGUAGE_DIALECT_SHORT);
    name = lookup(table, canon);
    if (name === undefined) name = lookup(table, code);
  } else if (s.type === 'script') {
    if (!validScript(code)) throw new RangeError('invalid_argument');
    fallbackCode = canonicalScript(code);
    name = lookup(SCRIPT_NAMES, fallbackCode);
  } else if (s.type === 'currency') {
    if (!validCurrency(code)) throw new RangeError('invalid_argument');
    fallbackCode = StringPrototypeToUpperCase(code);
    name = lookup(CURRENCY_NAMES, fallbackCode);
  } else if (s.type === 'calendar') {
    const lower = StringPrototypeToLowerCase(code);
    if (code === '!' || code === '') throw new RangeError('invalid_argument');
    for (let i = 0; i < code.length; i++) {
      const c = char(code, i);
      const ok = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c === '-';
      if (!ok) throw new RangeError('invalid_argument');
    }
    fallbackCode = lower;
    name = lookup(CALENDAR_NAMES, lower);
  } else {
    name = lookup(s.style === 'narrow' ? FIELD_NARROW : s.style === 'short' ? FIELD_SHORT : FIELD_LONG, code);
    if (name === undefined && lookup(FIELD_LONG, code) === undefined) throw new RangeError('invalid_argument');
    fallbackCode = code;
  }
  if (name !== undefined) return name;
  if (s.fallback === 'none') return undefined;
  return fallbackCode;
}

export function initializeDisplayNames(locales: unknown, options: unknown): Slots {
  const requested = canonicalizeLocaleList(locales);
  const locale = resolveLocale(requested);
  if (options === undefined || options === null) throw new TypeError('invalid_argument');
  const opts = toObject(options, 'invalid_argument');
  getStringOption(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit', 'DisplayNames');
  const style = getStringOption(opts, 'style', ['long', 'short', 'narrow'], 'long', 'DisplayNames') as string;
  const type = getStringOption(opts, 'type', ['language', 'region', 'script', 'currency', 'calendar', 'dateTimeField'], undefined, 'DisplayNames');
  if (type === undefined) throw new TypeError('invalid_argument');
  const fallback = getStringOption(opts, 'fallback', ['code', 'none'], 'code', 'DisplayNames') as string;
  const languageDisplay = getStringOption(opts, 'languageDisplay', ['dialect', 'standard'], 'dialect', 'DisplayNames') as string;
  return { locale, style, type, fallback, languageDisplay };
}

export function createDisplayNames(newTarget: Function, locales: unknown, options: unknown): object {
  const protoRaw = ReflectGet(newTarget, 'prototype');
  const proto = protoRaw !== null && (typeof protoRaw === 'object' || typeof protoRaw === 'function')
    ? protoRaw as object
    : DisplayNamesPrototype;
  const object = ObjectCreate(proto) as object;
  slots.set(object, initializeDisplayNames(locales, options));
  return object;
}

export function installDisplayNamesPrototype(prototype: object, DisplayNames: Function): void {
  DisplayNamesPrototype = prototype;
  const methods = {
    resolvedOptions(this: unknown): Record<string, unknown> {
      const s = unwrap(this, 'resolvedOptions');
      const out: Record<string, unknown> = {
        locale: s.locale,
        style: s.style,
        type: s.type,
        fallback: s.fallback,
      };
      if (s.type === 'language') out.languageDisplay = s.languageDisplay;
      return out;
    },
    of(this: unknown, code?: unknown): string | undefined {
      return displayOf(unwrap(this, 'of'), code);
    },
  };
  ObjectDefineProperty(prototype, 'constructor', { __proto__: null, value: DisplayNames, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'resolvedOptions', { __proto__: null, value: methods.resolvedOptions, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'of', { __proto__: null, value: methods.of, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, SymbolToStringTag, { __proto__: null, value: 'Intl.DisplayNames', writable: false, enumerable: false, configurable: true });
}

export function supportedDisplayLocalesOf(locales: unknown, options: unknown): string[] {
  return supportedLocalesOfShared(locales, options, 'DisplayNames');
}
