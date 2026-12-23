// Intl.ListFormat for en-US and en-GB.

import {
  canonicalizeLocaleList,
  getStringOption,
  resolveLocale,
  supportedLocalesOf as supportedLocalesOfShared,
  toObject,
} from 'node:internal/intl/common';

const {
  Object: ObjectCtor,
  ArrayPrototypePush,
  FunctionPrototypeCall,
  ObjectCreate,
  ObjectDefineProperty,
  ReflectGet,
  SafeWeakMap,
  SymbolIterator,
  SymbolToStringTag,
  TypeError,
} = primordials;

interface Slots {
  locale: string;
  type: string;
  style: string;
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

function notIterable(value: unknown): TypeError {
  if (value === null) return new TypeError('object null is not iterable (cannot read property Symbol(Symbol.iterator))');
  if (typeof value === 'object' || typeof value === 'function') {
    return new TypeError('object is not iterable (cannot read property Symbol(Symbol.iterator))');
  }
  return new TypeError(`${typeof value} ${String(value)} is not iterable (cannot read property Symbol(Symbol.iterator))`);
}

function collect(list: unknown): string[] {
  if (list === undefined) return [];
  if (list === null || (typeof list !== 'object' && typeof list !== 'function' && typeof list !== 'string')) {
    throw notIterable(list);
  }
  const object = typeof list === 'string' ? ObjectCtor(list) as object : list as object;
  const method = ReflectGet(object, SymbolIterator);
  if (typeof method !== 'function') throw notIterable(list);
  const iterator = FunctionPrototypeCall(method as (this: unknown) => unknown, object);
  if (iterator === null || (typeof iterator !== 'object' && typeof iterator !== 'function')) {
    throw new TypeError('Result of the Symbol.iterator method is not an object');
  }
  const next = ReflectGet(iterator as object, 'next');
  if (typeof next !== 'function') throw new TypeError('Iterator does not have a next method');
  const values: string[] = [];
  while (true) {
    const step = FunctionPrototypeCall(next as (this: unknown) => unknown, iterator);
    if (step === null || (typeof step !== 'object' && typeof step !== 'function')) {
      throw new TypeError('Iterator result is not an object');
    }
    if (ReflectGet(step as object, 'done')) break;
    const value = ReflectGet(step as object, 'value');
    if (typeof value !== 'string') {
      const ret = ReflectGet(iterator as object, 'return');
      if (typeof ret === 'function') FunctionPrototypeCall(ret as (this: unknown) => unknown, iterator);
      throw new TypeError('Iterable yielded ' + String(value) + ' which is not a string');
    }
    ArrayPrototypePush(values, value);
  }
  return values;
}

/** Separator Intl.ListFormat uses between unit-style items. Duration lists use the same one. */
export function unitListSeparator(style: string): string {
  return style === 'narrow' ? ' ' : ', ';
}

function separators(s: Slots, count: number): { middle: string; last: string } {
  if (s.type === 'unit') {
    const middle = unitListSeparator(s.style);
    return { middle, last: middle };
  }
  const middle = ', ';
  if (s.type === 'disjunction') {
    return { middle, last: count > 2 ? ', or ' : ' or ' };
  }
  if (s.style === 'narrow') return { middle, last: ', ' };
  const word = s.style === 'short' ? '&' : 'and';
  const oxford = s.locale !== 'en-GB' && count > 2;
  return { middle, last: (oxford ? ', ' : ' ') + word + ' ' };
}

function partsOf(s: Slots, list: unknown): ListPart[] {
  const values = collect(list);
  const parts: ListPart[] = [];
  const sep = separators(s, values.length);
  for (let i = 0; i < values.length; i++) {
    if (i > 0) {
      ArrayPrototypePush(parts, { type: 'literal', value: i === values.length - 1 ? sep.last : sep.middle });
    }
    ArrayPrototypePush(parts, { type: 'element', value: values[i] });
  }
  return parts;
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
  return { locale, type, style };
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
      const parts = partsOf(unwrap(this, 'format'), list);
      let text = '';
      for (let i = 0; i < parts.length; i++) text += parts[i].value;
      return text;
    },
    formatToParts(this: unknown, list?: unknown): ListPart[] {
      return partsOf(unwrap(this, 'formatToParts'), list);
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
