// Intl.Collator for en-US. The VM compares (heap/locale.rs); options reach it as one number.

import {
  canonicalizeLocaleList,
  char,
  getBooleanOption,
  getStringOption,
  resolveLocale,
  supportedLocalesOf as supportedLocalesOfShared,
  toObject,
  toStringOption,
  unicodeTypeOk,
} from 'node:internal/intl/common';

const {
  ObjectCreate,
  ObjectDefineProperty,
  RangeError,
  ReflectGet,
  SafeWeakMap,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  StringPrototypeToLowerCase,
  SymbolToStringTag,
  TypeError,
} = primordials;

interface Slots {
  locale: string;
  usage: string;
  sensitivity: string;
  ignorePunctuation: boolean;
  collation: string;
  numeric: boolean;
  caseFirst: string;
  boundCompare: ((a?: unknown, b?: unknown) => number) | undefined;
}

const slots = new SafeWeakMap<object, Slots>();

export let CollatorPrototype: object = {};

declare function __vela_native(name: 'collate', a: string, b: string, options: number): number;

function optionsNumber(s: Slots): number {
  const sensitivity = s.sensitivity === 'variant' ? 0 : s.sensitivity === 'accent' ? 1 : s.sensitivity === 'case' ? 2 : 3;
  const caseFirst = s.caseFirst === 'upper' ? 1 : s.caseFirst === 'lower' ? 2 : 0;
  return sensitivity + 4 * caseFirst + (s.numeric ? 12 : 0) + (s.ignorePunctuation ? 24 : 0);
}

function unwrap(thisValue: unknown, method: string): Slots {
  if (thisValue !== null && (typeof thisValue === 'object' || typeof thisValue === 'function')) {
    const found = slots.get(thisValue as object);
    if (found !== undefined) return found;
  }
  throw new TypeError(`Method Intl.Collator.prototype.${method} called on incompatible receiver #<Object>`);
}

function unicodeValue(tag: string, key: string): string | undefined {
  const at = StringPrototypeIndexOf(tag, '-u-');
  if (at < 0) return undefined;
  let i = at + 3;
  while (i < tag.length) {
    if (char(tag, i) === '-' && i + 2 < tag.length && char(tag, i + 2) === '-') break;
    if (i + 1 < tag.length && (i === at + 3 || char(tag, i - 1) === '-')) {
      const k = StringPrototypeSlice(tag, i, i + 2);
      if (k === key) {
        let j = i + 2;
        if (j >= tag.length || char(tag, j) !== '-') return '';
        j++;
        let end = j;
        while (end < tag.length && char(tag, end) !== '-') end++;
        if (end - j === 2) return '';
        return StringPrototypeSlice(tag, j, end);
      }
    }
    i++;
  }
  return undefined;
}

function collatorLocale(requested: string[]): { locale: string; numeric: boolean | undefined; caseFirst: string | undefined } {
  const base = resolveLocale(requested);
  let chosen = '';
  for (let i = 0; i < requested.length; i++) {
    const tag = requested[i];
    if (tag === 'en' || (tag.length >= 3 && char(tag, 0) === 'e' && char(tag, 1) === 'n' && char(tag, 2) === '-')) {
      chosen = tag;
      break;
    }
  }
  if (chosen === '') return { locale: base, numeric: undefined, caseFirst: undefined };
  const kn = unicodeValue(chosen, 'kn');
  const kf = unicodeValue(chosen, 'kf');
  let locale = base;
  const ext = StringPrototypeIndexOf(chosen, '-u-');
  if (ext >= 0 && (kn !== undefined || kf !== undefined)) {
    locale = chosen;
    const x = StringPrototypeIndexOf(locale, '-x-');
    if (x >= 0) locale = StringPrototypeSlice(locale, 0, x);
  }
  let numeric: boolean | undefined;
  if (kn !== undefined) numeric = kn !== 'false';
  return { locale, numeric, caseFirst: kf };
}

function readCollatorOptions(options: unknown, service: string, nullMessage: string): object {
  if (options === undefined) return ObjectCreate(null) as object;
  return toObject(options, nullMessage);
}

export function initializeCollator(locales: unknown, options: unknown, service: string, nullMessage: string): Slots {
  const requested = canonicalizeLocaleList(locales);
  const resolved = collatorLocale(requested);
  const opts = readCollatorOptions(options, service, nullMessage);
  const usage = getStringOption(opts, 'usage', ['sort', 'search'], 'sort', service) as string;
  getStringOption(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit', service);
  const collationRaw = ReflectGet(opts, 'collation');
  let collation = 'default';
  if (collationRaw !== undefined) {
    collation = toStringOption(collationRaw);
    if (!unicodeTypeOk(collation) && collation !== 'default') throw new RangeError('Invalid collation : ' + collation);
    collation = StringPrototypeToLowerCase(collation);
    if (collation !== 'default') collation = 'default';
  }
  let numeric = getBooleanOption(opts, 'numeric', resolved.numeric);
  if (numeric === undefined) numeric = false;
  let caseFirst = getStringOption(opts, 'caseFirst', ['upper', 'lower', 'false'], resolved.caseFirst, service);
  if (caseFirst === undefined) caseFirst = 'false';
  const sensitivity = getStringOption(opts, 'sensitivity', ['base', 'accent', 'case', 'variant'], 'variant', service) as string;
  let ignorePunctuation = getBooleanOption(opts, 'ignorePunctuation', false);
  if (ignorePunctuation === undefined) ignorePunctuation = false;
  return {
    locale: resolved.locale,
    usage,
    sensitivity,
    ignorePunctuation,
    collation: 'default',
    numeric,
    caseFirst,
    boundCompare: undefined,
  };
}

export function createCollator(newTarget: Function, locales: unknown, options: unknown): object {
  const protoRaw = ReflectGet(newTarget, 'prototype');
  const proto = protoRaw !== null && (typeof protoRaw === 'object' || typeof protoRaw === 'function')
    ? protoRaw as object
    : CollatorPrototype;
  const object = ObjectCreate(proto) as object;
  slots.set(object, initializeCollator(locales, options, 'Collator', 'Intl.Collator called on null or undefined'));
  return object;
}

export function installCollatorPrototype(prototype: object, Collator: Function): void {
  CollatorPrototype = prototype;
  const methods = {
    resolvedOptions(this: unknown): Record<string, unknown> {
      const s = unwrap(this, 'resolvedOptions');
      return {
        locale: s.locale,
        usage: s.usage,
        sensitivity: s.sensitivity,
        ignorePunctuation: s.ignorePunctuation,
        collation: s.collation,
        numeric: s.numeric,
        caseFirst: s.caseFirst,
      };
    },
  };
  ObjectDefineProperty(prototype, 'constructor', { __proto__: null, value: Collator, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'resolvedOptions', { __proto__: null, value: methods.resolvedOptions, writable: true, enumerable: false, configurable: true });
  const getter = {
    compare(this: unknown): (a?: unknown, b?: unknown) => number {
      if (this === null || (typeof this !== 'object' && typeof this !== 'function') || slots.get(this as object) === undefined) {
        throw new TypeError('Method get Intl.Collator.prototype.compare called on incompatible receiver #<Object>');
      }
      const s = slots.get(this as object) as Slots;
      if (s.boundCompare === undefined) {
        const asked = optionsNumber(s);
        // Without a name, as the specification has it: no frame either.
        const bound = { '': (a?: unknown, b?: unknown): number => {
          const left = typeof a === 'string' ? a : toStringOption(a);
          const right = typeof b === 'string' ? b : toStringOption(b);
          return __vela_native('collate', left, right, asked);
        } }[''];
        ObjectDefineProperty(bound, 'length', { __proto__: null, value: 2 });
        s.boundCompare = bound;
      }
      return s.boundCompare;
    },
  }.compare;
  ObjectDefineProperty(getter, 'name', { __proto__: null, value: 'get compare' });
  ObjectDefineProperty(prototype, 'compare', { __proto__: null, get: getter, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, SymbolToStringTag, { __proto__: null, value: 'Intl.Collator', writable: false, enumerable: false, configurable: true });
}

export function supportedCollatorLocalesOf(locales: unknown, options: unknown): string[] {
  return supportedLocalesOfShared(locales, options, 'Collator');
}

export function localeComparer(locales: unknown, options: unknown): (a: string, b: string) => number {
  const asked = optionsNumber(
    initializeCollator(locales, options, 'String.prototype.localeCompare', 'Cannot convert undefined or null to object'),
  );
  return (a: string, b: string): number => __vela_native('collate', a, b, asked);
}
