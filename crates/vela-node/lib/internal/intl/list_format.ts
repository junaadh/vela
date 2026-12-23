// Intl.ListFormat for en-US and en-GB.

import {
  canonicalizeLocaleList,
  getStringOption,
  resolveLocale,
  supportedLocalesOf as supportedLocalesOfShared,
  toObject,
} from 'node:internal/intl/common';

const {
  ArrayPrototypePush,
  ObjectCreate,
  ObjectDefineProperty,
  ReflectGet,
  SafeWeakMap,
  String: StringCtor,
  SymbolToStringTag,
  TypeError,
} = primordials;

interface Slots {
  locale: string;
  type: string;
  style: string;
  middle: string;
  pair: string;
  last: string;
}

interface ListPart {
  type: 'literal' | 'element';
  value: string;
}

const slots = new SafeWeakMap<object, Slots>();

export let ListFormatPrototype: object = {};

function unwrap(thisValue: unknown, method: string): Slots {
  if (thisValue !== null && (typeof thisValue === 'object' || typeof thisValue === 'function')) {
    const found = slots.get(thisValue as object);
    if (found !== undefined) return found;
  }
  throw new TypeError(`Method Intl.ListFormat.prototype.${method} called on incompatible receiver #<Object>`);
}

function collect(list: unknown): string[] {
  if (list === undefined) return [];
  // Node's wording for what has no iterator at all.
  if (list === null || (typeof list !== 'object' && typeof list !== 'function' && typeof list !== 'string')) {
    const shown = list === null ? 'object null' : typeof list + ' ' + StringCtor(list);
    throw new TypeError(shown + ' is not iterable (cannot read property Symbol(Symbol.iterator))');
  }
  const values: string[] = [];
  for (const item of list as Iterable<unknown>) {
    if (typeof item !== 'string') {
      throw new TypeError(`Iterable yielded ${StringCtor(item)} which is not a string`);
    }
    ArrayPrototypePush(values, item);
  }
  return values;
}

/** Separator Intl.ListFormat uses between unit-style items. Duration lists use the same one. */
export function unitListSeparator(style: string): string {
  return style === 'narrow' ? ' ' : ', ';
}

function separatorAt(s: Slots, count: number, index: number): string {
  if (index === count - 1) return count === 2 ? s.pair : s.last;
  return s.middle;
}

export function initializeListFormat(locales: unknown, options: unknown): Slots {
  const requested = canonicalizeLocaleList(locales);
  const locale = resolveLocale(requested);
  let opts: object;
  if (options === undefined) opts = ObjectCreate(null) as object;
  else opts = toObject(options, 'invalid_argument');
  getStringOption(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit', 'ListFormat');
  const type = getStringOption(opts, 'type', ['conjunction', 'disjunction', 'unit'], 'conjunction', 'ListFormat') as string;
  const style = getStringOption(opts, 'style', ['long', 'short', 'narrow'], 'long', 'ListFormat') as string;
  let middle: string;
  let pair: string;
  let last: string;
  if (type === 'unit') {
    middle = unitListSeparator(style);
    pair = middle;
    last = middle;
  } else if (type === 'disjunction') {
    middle = ', ';
    pair = ' or ';
    last = locale === 'en-GB' ? ' or ' : ', or ';
  } else if (style === 'narrow') {
    middle = ', ';
    pair = ', ';
    last = ', ';
  } else {
    const word = style === 'short' && locale !== 'en-GB' ? '&' : 'and';
    middle = ', ';
    pair = ' ' + word + ' ';
    last = (locale !== 'en-GB' ? ', ' : ' ') + word + ' ';
  }
  return { locale, type, style, middle, pair, last };
}

export function createListFormat(newTarget: Function, locales: unknown, options: unknown): object {
  const protoRaw = ReflectGet(newTarget, 'prototype');
  const proto = protoRaw !== null && (typeof protoRaw === 'object' || typeof protoRaw === 'function')
    ? protoRaw as object
    : ListFormatPrototype;
  const object = ObjectCreate(proto) as object;
  slots.set(object, initializeListFormat(locales, options));
  return object;
}

export function installListFormatPrototype(prototype: object, ListFormat: Function): void {
  ListFormatPrototype = prototype;
  const methods = {
    resolvedOptions(this: unknown): Record<string, unknown> {
      const s = unwrap(this, 'resolvedOptions');
      return { locale: s.locale, type: s.type, style: s.style };
    },
    format(this: unknown, list?: unknown): string {
      const s = unwrap(this, 'format');
      const values = collect(list);
      if (values.length === 0) return '';
      let text = values[0];
      for (let i = 1; i < values.length; i++) {
        text += separatorAt(s, values.length, i) + values[i];
      }
      return text;
    },
    formatToParts(this: unknown, list?: unknown): ListPart[] {
      const s = unwrap(this, 'formatToParts');
      const values = collect(list);
      const parts: ListPart[] = [];
      for (let i = 0; i < values.length; i++) {
        if (i > 0) {
          ArrayPrototypePush(parts, { type: 'literal', value: separatorAt(s, values.length, i) });
        }
        ArrayPrototypePush(parts, { type: 'element', value: values[i] });
      }
      return parts;
    },
  };
  ObjectDefineProperty(prototype, 'constructor', { __proto__: null, value: ListFormat, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'resolvedOptions', { __proto__: null, value: methods.resolvedOptions, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'format', { __proto__: null, value: methods.format, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'formatToParts', { __proto__: null, value: methods.formatToParts, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, SymbolToStringTag, { __proto__: null, value: 'Intl.ListFormat', writable: false, enumerable: false, configurable: true });
}

export function supportedListLocalesOf(locales: unknown, options: unknown): string[] {
  return supportedLocalesOfShared(locales, options, 'ListFormat');
}
