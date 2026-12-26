// Locale lists and option reads shared by Intl.NumberFormat and Intl.DateTimeFormat.

const {
  ArrayPrototypePush,
  BigIntPrototypeToString,
  FunctionPrototypeCall,
  FunctionPrototypeToString,
  MathFloor,
  Number,
  NumberPrototypeToString,
  ObjectCreate,
  ObjectPrototypeToString,
  ReflectGet,
  String,
  StringPrototypeCharAt,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  SymbolToStringTag,
  TypeError,
  RangeError,
  Boolean,
} = primordials;
const SymbolToPrimitive: typeof Symbol.toPrimitive = primordials.SymbolToPrimitive;

const { getConstructorName } = internalBinding('util');

export function char(text: string, index: number): string {
  return StringPrototypeCharAt(text, index);
}

export function includes(list: readonly string[], value: string): boolean {
  for (let i = 0; i < list.length; i++) if (list[i] === value) return true;
  return false;
}

/** `value` as V8 names a receiver it refuses. */
export function receiverText(value: unknown): string {
  if (typeof value === 'function') return FunctionPrototypeToString(value);
  if (typeof value !== 'object' || value === null) return String(value);
  const tag = ObjectPrototypeToString(value);
  return tag === '[object Object]' ? `#<${getConstructorName(value)}>` : tag;
}

export function toObject(value: unknown, message: string): object {
  if (value === null || value === undefined) throw new TypeError(message);
  if (typeof value === 'object' || typeof value === 'function') return value as object;
  return ObjectCreate(null) as object;
}

export function toStringOption(value: unknown): string {
  if (typeof value === 'string') return value;
  if (typeof value === 'number') return NumberPrototypeToString(value, 10);
  if (typeof value === 'bigint') return BigIntPrototypeToString(value, 10);
  if (typeof value === 'boolean') return value ? 'true' : 'false';
  if (value === null) return 'null';
  if (value === undefined) return 'undefined';
  if (typeof value === 'symbol') throw new TypeError('Cannot convert a Symbol value to a string');
  const object = value as object;
  const toString = ReflectGet(object, 'toString');
  if (typeof toString === 'function') {
    const result = FunctionPrototypeCall(toString as (this: unknown) => unknown, object);
    if (typeof result === 'string') return result;
    if (typeof result !== 'object' || result === null) return String(result);
  }
  const valueOf = ReflectGet(object, 'valueOf');
  if (typeof valueOf === 'function') {
    const result = FunctionPrototypeCall(valueOf as (this: unknown) => unknown, object);
    if (typeof result !== 'object' || result === null) return String(result);
  }
  throw new TypeError('Cannot convert object to primitive value');
}

function NumberNaN(): number {
  return Number('NaN');
}

export function toNumberOption(value: unknown): number {
  if (typeof value === 'number') return value;
  if (typeof value === 'string') return Number(value);
  if (typeof value === 'boolean') return value ? 1 : 0;
  if (value === null) return 0;
  if (value === undefined) return NumberNaN();
  if (typeof value === 'bigint') throw new TypeError('Cannot convert a BigInt value to a number');
  if (typeof value === 'symbol') throw new TypeError('Cannot convert a Symbol value to a number');
  return Number(toPrimitive(value as object, true));
}

export function toPrimitive(value: object, hintNumber: boolean): unknown {
  const exotic = ReflectGet(value, SymbolToPrimitive);
  if (exotic !== undefined && exotic !== null) {
    if (typeof exotic !== 'function') throw new TypeError('Cannot convert object to primitive value');
    const result = FunctionPrototypeCall(exotic as (this: unknown, hint: string) => unknown, value, hintNumber ? 'number' : 'default');
    if (typeof result !== 'object' || result === null) return result;
    throw new TypeError('Cannot convert object to primitive value');
  }
  const first = hintNumber ? 'valueOf' : 'toString';
  const second = hintNumber ? 'toString' : 'valueOf';
  const a = ReflectGet(value, first);
  if (typeof a === 'function') {
    const result = FunctionPrototypeCall(a as (this: unknown) => unknown, value);
    if (typeof result !== 'object' || result === null) return result;
  }
  const b = ReflectGet(value, second);
  if (typeof b === 'function') {
    const result = FunctionPrototypeCall(b as (this: unknown) => unknown, value);
    if (typeof result !== 'object' || result === null) return result;
  }
  throw new TypeError('Cannot convert object to primitive value');
}

export function getStringOption(
  options: object,
  name: string,
  values: readonly string[] | undefined,
  fallback: string | undefined,
  service: string,
): string | undefined {
  const raw = ReflectGet(options, name);
  if (raw === undefined) return fallback;
  const value = toStringOption(raw);
  if (values !== undefined && !includes(values, value)) {
    const owner = StringPrototypeIndexOf(service, '.') >= 0 ? service : 'Intl.' + service;
    throw new RangeError(`Value ${value} out of range for ${owner} options property ${name}`);
  }
  return value;
}

export function getNumberOption(
  options: object,
  name: string,
  min: number,
  max: number,
  fallback: number | undefined,
): number | undefined {
  const raw = ReflectGet(options, name);
  if (raw === undefined) return fallback;
  const value = toNumberOption(raw);
  if (value !== value || value < min || value > max) {
    throw new RangeError(`${name} value is out of range.`);
  }
  return MathFloor(value);
}

export function getBooleanOption(options: object, name: string, fallback: boolean | undefined): boolean | undefined {
  const raw = ReflectGet(options, name);
  if (raw === undefined) return fallback;
  return Boolean(raw);
}

function isLanguageTag(tag: string): boolean {
  if (tag === '' || char(tag, 0) === '-' || char(tag, tag.length - 1) === '-') return false;
  let i = 0;
  let parts = 0;
  while (i < tag.length) {
    let n = 0;
    while (i < tag.length && char(tag, i) !== '-') {
      const c = char(tag, i);
      const alnum = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9');
      if (!alnum) return false;
      n++;
      i++;
    }
    if (n === 0 || n > 8) return false;
    parts++;
    if (i < tag.length && char(tag, i) === '-') i++;
  }
  if (parts === 0) return false;
  const dash = StringPrototypeIndexOf(tag, '-');
  const first = StringPrototypeSlice(tag, 0, dash === -1 ? tag.length : dash);
  if (first.length < 2 || first.length > 8) return false;
  for (let k = 0; k < first.length; k++) {
    const c = char(first, k);
    if (!((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z'))) return false;
  }
  return true;
}

function splitTag(tag: string): string[] {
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

function languageAlias(language: string): string {
  if (language === 'iw') return 'he';
  if (language === 'in') return 'id';
  if (language === 'ji') return 'yi';
  return language;
}

function isSingleton(part: string): boolean {
  return part.length === 1;
}

function sortKeys(keys: string[]): void {
  for (let i = 1; i < keys.length; i++) {
    const item = keys[i];
    let j = i;
    while (j > 0 && keys[j - 1] > item) {
      keys[j] = keys[j - 1];
      j--;
    }
    keys[j] = item;
  }
}

function canonicalizeUnicode(parts: string[], start: number, end: number): string[] {
  const attributes: string[] = [];
  const keys: string[] = [];
  const types: string[] = [];
  let i = start;
  while (i < end && parts[i].length !== 2) {
    ArrayPrototypePush(attributes, StringPrototypeToLowerCase(parts[i]));
    i++;
  }
  sortKeys(attributes);
  while (i < end) {
    const key = StringPrototypeToLowerCase(parts[i]);
    i++;
    let type = '';
    while (i < end && parts[i].length !== 2) {
      type = type === '' ? StringPrototypeToLowerCase(parts[i]) : type + '-' + StringPrototypeToLowerCase(parts[i]);
      i++;
    }
    if (key === 'kn' && (type === '' || type === 'true')) type = '';
    ArrayPrototypePush(keys, key);
    ArrayPrototypePush(types, type);
  }
  for (let a = 1; a < keys.length; a++) {
    const key = keys[a];
    const type = types[a];
    let b = a;
    while (b > 0 && keys[b - 1] > key) {
      keys[b] = keys[b - 1];
      types[b] = types[b - 1];
      b--;
    }
    keys[b] = key;
    types[b] = type;
  }
  const out: string[] = [];
  for (let a = 0; a < attributes.length; a++) ArrayPrototypePush(out, attributes[a]);
  for (let a = 0; a < keys.length; a++) {
    ArrayPrototypePush(out, keys[a]);
    if (types[a] !== '') {
      const bits = splitTag(types[a]);
      for (let b = 0; b < bits.length; b++) ArrayPrototypePush(out, bits[b]);
    }
  }
  return out;
}

function canonicalizeTag(tag: string): string {
  const parts = splitTag(tag);
  if (parts.length === 0) return tag;
  const language = languageAlias(StringPrototypeToLowerCase(parts[0]));
  let script = '';
  let region = '';
  const variants: string[] = [];
  let i = 1;
  if (i < parts.length && parts[i].length === 4 && !(char(parts[i], 0) >= '0' && char(parts[i], 0) <= '9')) {
    script = StringPrototypeToUpperCase(char(parts[i], 0)) + StringPrototypeToLowerCase(StringPrototypeSlice(parts[i], 1));
    i++;
  }
  if (i < parts.length && (parts[i].length === 2 || parts[i].length === 3) && !isSingleton(parts[i])) {
    region = StringPrototypeToUpperCase(parts[i]);
    i++;
  }
  while (i < parts.length && !isSingleton(parts[i])) {
    ArrayPrototypePush(variants, StringPrototypeToLowerCase(parts[i]));
    i++;
  }
  let out = language;
  if (script !== '') out += '-' + script;
  if (region !== '') out += '-' + region;
  for (let v = 0; v < variants.length; v++) out += '-' + variants[v];
  while (i < parts.length) {
    const singleton = StringPrototypeToLowerCase(parts[i]);
    i++;
    const start = i;
    while (i < parts.length && !isSingleton(parts[i])) i++;
    if (singleton === 'x') {
      out += '-x';
      for (let p = start; p < i; p++) out += '-' + StringPrototypeToLowerCase(parts[p]);
      break;
    }
    if (singleton === 'u') {
      const uni = canonicalizeUnicode(parts, start, i);
      if (uni.length > 0) {
        out += '-u';
        for (let p = 0; p < uni.length; p++) out += '-' + uni[p];
      }
    } else {
      out += '-' + singleton;
      for (let p = start; p < i; p++) out += '-' + StringPrototypeToLowerCase(parts[p]);
    }
  }
  return out;
}

export function isLocaleObject(value: unknown): boolean {
  if (value === null || (typeof value !== 'object' && typeof value !== 'function')) return false;
  const tag = ReflectGet(value as object, SymbolToStringTag);
  if (tag === 'Intl.Locale') return true;
  return ObjectPrototypeToString(value) === '[object Intl.Locale]';
}

export function canonicalizeLocaleList(locales: unknown): string[] {
  if (locales === undefined) return [];
  const seen: string[] = [];
  const add = (value: unknown): void => {
    if (typeof value !== 'string' && (typeof value !== 'object' || value === null)) {
      throw new TypeError('Language ID should be string or object.');
    }
    const tag = typeof value === 'string' ? value : toStringOption(value);
    if (!isLanguageTag(tag)) throw new RangeError('Invalid language tag: ' + tag);
    const canonical = canonicalizeTag(tag);
    if (!includes(seen, canonical)) ArrayPrototypePush(seen, canonical);
  };
  if (typeof locales === 'string' || isLocaleObject(locales)) {
    add(locales);
    return seen;
  }
  const object = (typeof locales === 'object' && locales !== null) || typeof locales === 'function'
    ? locales as object
    : toObject(locales, 'Cannot convert undefined or null to object');
  const lengthRaw = ReflectGet(object, 'length');
  const length = lengthRaw === undefined ? 0 : toNumberOption(lengthRaw) >>> 0;
  for (let i = 0; i < length; i++) {
    const item = ReflectGet(object, String(i));
    if (item !== undefined) add(item);
  }
  return seen;
}

function languageOf(tag: string): string {
  let out = '';
  for (let i = 0; i < tag.length; i++) {
    if (char(tag, i) === '-') break;
    out += char(tag, i);
  }
  return StringPrototypeToLowerCase(out);
}

// The limit of this Intl: the only locale data is English (United States). As a Node
// built with small-icu does, another language resolves to en-US and `resolvedOptions`
// says so. Other English regions keep their tag and are written the en-US way.
export function isSupported(tag: string): boolean {
  return languageOf(tag) === 'en';
}

/** Where the extensions of a tag begin, at its first one-character subtag. */
function extensionStart(tag: string): number {
  for (let at = StringPrototypeIndexOf(tag, '-'); at >= 0; at = StringPrototypeIndexOf(tag, '-', at + 1)) {
    if (at + 2 === tag.length || char(tag, at + 2) === '-') return at;
  }
  return tag.length;
}

export function resolveLocale(requested: string[]): string {
  for (let i = 0; i < requested.length; i++) {
    if (isSupported(requested[i])) return StringPrototypeSlice(requested[i], 0, extensionStart(requested[i]));
  }
  return 'en-US';
}

function isKey(part: string): boolean {
  if (part.length !== 2) return false;
  const a = char(part, 0);
  const b = char(part, 1);
  return ((a >= 'a' && a <= 'z') || (a >= '0' && a <= '9')) && ((b >= 'a' && b <= 'z') || (b >= '0' && b <= '9'));
}

/** The value of `key` in the `-u-` extension of the locale that resolves, in lower case. */
export function localeKeyword(requested: string[], key: string): string | undefined {
  let tag = '';
  for (let i = 0; i < requested.length && tag === ''; i++) if (isSupported(requested[i])) tag = requested[i];
  // After -x- everything is private.
  const priv = StringPrototypeIndexOf(tag, '-x-');
  if (priv >= 0) tag = StringPrototypeSlice(tag, 0, priv);
  const at = StringPrototypeIndexOf(tag, '-u-');
  if (at < 0) return undefined;
  let found = false;
  let value = '';
  let part = '';
  for (let i = at + 3; i <= tag.length; i++) {
    if (i < tag.length && char(tag, i) !== '-') {
      part += char(tag, i);
      continue;
    }
    const next = StringPrototypeToLowerCase(part);
    part = '';
    // A singleton ends the extension, and another key ends a value.
    if (next.length === 1 || (found && isKey(next))) break;
    if (found) value = value === '' ? next : value + '-' + next;
    else found = next === key;
  }
  return value === '' ? undefined : value;
}

/** `base` with the keywords a service kept, which are given in their keys' order. */
export function withKeywords(base: string, ca: string | undefined, hc: string | undefined, nu: string | undefined): string {
  let keywords = '';
  if (ca !== undefined) keywords += '-ca-' + ca;
  if (hc !== undefined) keywords += '-hc-' + hc;
  if (nu !== undefined) keywords += '-nu-' + nu;
  return keywords === '' ? base : base + '-u' + keywords;
}

export function supportedLocalesOf(locales: unknown, options: unknown, service: string): string[] {
  if (options !== undefined) {
    const opts = toObject(options, 'Cannot convert undefined or null to object');
    getStringOption(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit', service);
  }
  const requested = canonicalizeLocaleList(locales);
  const out: string[] = [];
  for (let i = 0; i < requested.length; i++) {
    if (isSupported(requested[i])) ArrayPrototypePush(out, requested[i]);
  }
  return out;
}

export function unicodeTypeOk(value: string): boolean {
  if (value.length < 3) return false;
  let part = 0;
  for (let i = 0; i < value.length; i++) {
    const c = char(value, i);
    if (c === '-') {
      if (part < 3 || part > 8) return false;
      part = 0;
      continue;
    }
    const ok = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9');
    if (!ok) return false;
    part++;
  }
  return part >= 3 && part <= 8;
}
