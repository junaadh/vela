// Locale lists and option reads shared by Intl.NumberFormat and Intl.DateTimeFormat.

const {
  ArrayPrototypePush,
  BigIntPrototypeToString,
  FunctionPrototypeCall,
  MathFloor,
  Number,
  NumberPrototypeToString,
  ObjectCreate,
  ReflectGet,
  String,
  StringPrototypeCharAt,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  TypeError,
  RangeError,
} = primordials;

export function char(text: string, index: number): string {
  return StringPrototypeCharAt(text, index);
}

export function includes(list: readonly string[], value: string): boolean {
  for (let i = 0; i < list.length; i++) if (list[i] === value) return true;
  return false;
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
  const exotic = ReflectGet(value, Symbol.toPrimitive);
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
    throw new RangeError(`Value ${value} out of range for Intl.${service} options property ${name}`);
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

function canonicalizeTag(tag: string): string {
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
  if (parts.length === 0) return tag;
  parts[0] = StringPrototypeToLowerCase(parts[0]);
  for (let i = 1; i < parts.length; i++) {
    const p = parts[i];
    if (p.length === 4) {
      parts[i] = StringPrototypeToUpperCase(char(p, 0)) + StringPrototypeToLowerCase(StringPrototypeSlice(p, 1));
    } else if (p.length === 2) {
      parts[i] = StringPrototypeToUpperCase(p);
    } else {
      parts[i] = StringPrototypeToLowerCase(p);
    }
  }
  let out = parts[0];
  for (let i = 1; i < parts.length; i++) out += '-' + parts[i];
  return out;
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
  if (typeof locales === 'string') {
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
function isSupported(tag: string): boolean {
  return languageOf(tag) === 'en';
}

export function resolveLocale(requested: string[]): string {
  for (let i = 0; i < requested.length; i++) {
    if (isSupported(requested[i])) {
      const extension = StringPrototypeIndexOf(requested[i], '-u-');
      return extension < 0 ? requested[i] : StringPrototypeSlice(requested[i], 0, extension);
    }
  }
  return 'en-US';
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
