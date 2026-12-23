// The Intl object. NumberFormat is en-US ECMA-402; the other classes are the
// bootstrap fallbacks, moved here so start-up does not load them.

import { hideOwnFunctions } from 'node:internal/namespace';
import { canonicalizeLocaleList } from 'node:internal/intl/common';
import {
  createNumberFormat,
  installNumberFormatPrototype,
  localeFormat,
  setNumberFormatCtor,
  supportedLocalesOf,
} from 'node:internal/intl/number_format';
import {
  createDateTimeFormat,
  dateToLocale,
  installDateTimeFormatPrototype,
  setDateTimeFormatCtor,
  supportedDateLocalesOf,
} from 'node:internal/intl/date_time_format';

const {
  ArrayIsArray,
  ArrayPrototypeMap,
  ArrayPrototypePush,
  MathTrunc,
  Number,
  ObjectDefineProperty,
  RangeError,
  String,
  SymbolIterator,
  SymbolToStringTag,
  TypeError,
} = primordials;

interface ListPart { type: 'literal' | 'element'; value: string }

class ListFormat {
  #locale: string;
  #style: string;
  #type: string;
  constructor(locales?: string | string[], options: { type?: string; style?: string } = {}) {
    const locale = ArrayIsArray(locales) ? locales[0] : locales;
    this.#locale = locale === 'en' || locale === 'en-GB' ? locale : 'en-US';
    const { type = 'conjunction', style = 'long' } = options;
    if (type !== 'conjunction' && type !== 'disjunction' && type !== 'unit') {
      throw new RangeError('Invalid list type');
    }
    if (style !== 'long' && style !== 'short' && style !== 'narrow') {
      throw new RangeError('Invalid list style');
    }
    this.#type = type;
    this.#style = style;
  }
  resolvedOptions(): { locale: string; type: string; style: string } {
    return { locale: this.#locale, type: this.#type, style: this.#style };
  }
  formatToParts(list: Iterable<string> = []): ListPart[] {
    const values: string[] = [];
    for (const item of list) {
      if (typeof item !== 'string') throw new TypeError('List items must be strings');
      ArrayPrototypePush(values, item);
    }
    const parts: ListPart[] = [];
    const separator = this.#type === 'unit' && this.#style === 'narrow' ? ' ' : ', ';
    let last = separator;
    if (this.#type === 'disjunction' || (this.#type === 'conjunction' && this.#style !== 'narrow')) {
      const word = this.#type === 'disjunction' ? 'or' : this.#style === 'short' ? '&' : 'and';
      last = (values.length > 2 && this.#locale !== 'en-GB' ? ', ' : ' ') + word + ' ';
    }
    for (let i = 0; i < values.length; i++) {
      if (i > 0) {
        ArrayPrototypePush(parts, { type: 'literal', value: i === values.length - 1 ? last : separator });
      }
      ArrayPrototypePush(parts, { type: 'element', value: values[i] });
    }
    return parts;
  }
  format(list?: Iterable<string>): string {
    const parts = this.formatToParts(list);
    let text = '';
    for (let i = 0; i < parts.length; i++) text += parts[i].value;
    return text;
  }
  get [SymbolToStringTag](): string { return 'Intl.ListFormat'; }
}

class Collator {
  compare(a: string, b: string): number {
    return a < b ? -1 : a > b ? 1 : 0;
  }
  resolvedOptions(): Record<string, unknown> {
    return { locale: 'en-US' };
  }
}

interface SegmentData {
  segment: string;
  index: number;
  input: string;
  isWordLike?: boolean;
}

function splitSegments(input: string, granularity: string): SegmentData[] {
  const out: SegmentData[] = [];
  const len = input.length;
  if (len === 0) return out;
  if (granularity === 'word') {
    let i = 0;
    while (i < len) {
      const start = i;
      const cp = input.codePointAt(i) ?? 0;
      const step = cp > 0xffff ? 2 : 1;
      const ch = input.slice(i, i + step);
      if (/[A-Za-z0-9_]/.test(ch) || cp >= 0x00c0) {
        i += step;
        while (i < len) {
          const c2 = input.codePointAt(i) ?? 0;
          const s2 = c2 > 0xffff ? 2 : 1;
          const ch2 = input.slice(i, i + s2);
          if (!(/[A-Za-z0-9_]/.test(ch2) || c2 >= 0x00c0)) break;
          i += s2;
        }
        out.push({ segment: input.slice(start, i), index: start, input, isWordLike: true });
      } else if (/\s/.test(ch)) {
        i += step;
        while (i < len && /\s/.test(input[i])) i++;
        out.push({ segment: input.slice(start, i), index: start, input, isWordLike: false });
      } else {
        i += step;
        out.push({ segment: input.slice(start, i), index: start, input, isWordLike: false });
      }
    }
    return out;
  }
  if (granularity === 'sentence') {
    let start = 0;
    for (let i = 0; i < len; i++) {
      const ch = input[i];
      if ((ch === '.' || ch === '!' || ch === '?') && (i + 1 === len || /\s/.test(input[i + 1]))) {
        let end = i + 1;
        while (end < len && /\s/.test(input[end])) end++;
        out.push({ segment: input.slice(start, end), index: start, input });
        start = end;
        i = end - 1;
      }
    }
    if (start < len) {
      out.push({ segment: input.slice(start), index: start, input });
    }
    return out;
  }
  let i = 0;
  while (i < len) {
    const start = i;
    const cp = input.codePointAt(i) ?? 0;
    i += cp > 0xffff ? 2 : 1;
    while (i < len) {
      const next = input.codePointAt(i) ?? 0;
      const step = next > 0xffff ? 2 : 1;
      if (
        (next >= 0x0300 && next <= 0x036f) ||
        next === 0xfe0e ||
        next === 0xfe0f ||
        (next >= 0x1f3fb && next <= 0x1f3ff)
      ) {
        i += step;
      } else if (next === 0x200d && i + step < len) {
        i += step;
        const after = input.codePointAt(i) ?? 0;
        i += after > 0xffff ? 2 : 1;
      } else {
        break;
      }
    }
    out.push({ segment: input.slice(start, i), index: start, input });
  }
  return out;
}

class Segmenter {
  #locale: string;
  #granularity: string;
  constructor(locales?: string | string[], options?: { granularity?: string }) {
    const loc = ArrayIsArray(locales) ? locales[0] : locales;
    this.#locale = typeof loc === 'string' && loc.length > 0 ? loc : 'en-US';
    const g = options?.granularity ?? 'grapheme';
    if (g !== 'grapheme' && g !== 'word' && g !== 'sentence') {
      throw new RangeError(`Value ${g} out of range for Intl.Segmenter options property granularity`);
    }
    this.#granularity = g;
  }
  segment(input: string): {
    containing(index?: number): SegmentData | undefined;
    [Symbol.iterator](): IterableIterator<SegmentData>;
  } {
    const str = String(input);
    const list = splitSegments(str, this.#granularity);
    return {
      containing(index = 0): SegmentData | undefined {
        const idx = MathTrunc(Number(index));
        if (idx < 0 || idx >= str.length) return undefined;
        for (let i = 0; i < list.length; i++) {
          const item = list[i];
          if (idx >= item.index && idx < item.index + item.segment.length) {
            return item;
          }
        }
        return undefined;
      },
      [SymbolIterator](): IterableIterator<SegmentData> {
        let pos = 0;
        const iter: IterableIterator<SegmentData> = {
          next(): IteratorResult<SegmentData> {
            if (pos < list.length) {
              return { value: list[pos++], done: false };
            }
            return { value: undefined, done: true };
          },
          [SymbolIterator]() {
            return iter;
          },
        };
        return iter;
      },
    };
  }
  resolvedOptions(): { locale: string; granularity: string } {
    return { locale: this.#locale, granularity: this.#granularity };
  }
  static supportedLocalesOf(locales?: string | string[]): string[] {
    if (locales === undefined) return [];
    return ArrayIsArray(locales) ? ArrayPrototypeMap(locales, String) : [String(locales)];
  }
}

function NumberFormat(this: unknown, locales?: unknown, options?: unknown): object {
  const target = new.target === undefined ? NumberFormat : new.target;
  return createNumberFormat(target, locales, options);
}

function DateTimeFormat(this: unknown, locales?: unknown, options?: unknown): object {
  const target = new.target === undefined ? DateTimeFormat : new.target;
  return createDateTimeFormat(target, locales, options);
}

ObjectDefineProperty(NumberFormat, 'length', { __proto__: null, value: 0 });
ObjectDefineProperty(NumberFormat, 'prototype', { __proto__: null, writable: false });
installNumberFormatPrototype(NumberFormat.prototype as object, NumberFormat);
setNumberFormatCtor(NumberFormat);

ObjectDefineProperty(DateTimeFormat, 'length', { __proto__: null, value: 0 });
ObjectDefineProperty(DateTimeFormat, 'prototype', { __proto__: null, writable: false });
installDateTimeFormatPrototype(DateTimeFormat.prototype as object, DateTimeFormat);
setDateTimeFormatCtor(DateTimeFormat);

const supported = {
  supportedLocalesOf(locales?: unknown, options?: unknown): string[] {
    return supportedLocalesOf(locales, options);
  },
};
ObjectDefineProperty(NumberFormat, 'supportedLocalesOf', {
  __proto__: null,
  value: supported.supportedLocalesOf,
  writable: true,
  enumerable: false,
  configurable: true,
});
ObjectDefineProperty(supported.supportedLocalesOf, 'length', { __proto__: null, value: 1 });

const dateSupported = {
  supportedLocalesOf(locales?: unknown, options?: unknown): string[] {
    return supportedDateLocalesOf(locales, options);
  },
};
ObjectDefineProperty(DateTimeFormat, 'supportedLocalesOf', {
  __proto__: null,
  value: dateSupported.supportedLocalesOf,
  writable: true,
  enumerable: false,
  configurable: true,
});
ObjectDefineProperty(dateSupported.supportedLocalesOf, 'length', { __proto__: null, value: 1 });

function getCanonicalLocales(locales?: unknown): string[] {
  return canonicalizeLocaleList(locales);
}

export const Intl: {
  getCanonicalLocales: typeof getCanonicalLocales;
  NumberFormat: typeof NumberFormat;
  DateTimeFormat: typeof DateTimeFormat;
  Collator: typeof Collator;
  ListFormat: typeof ListFormat;
  Segmenter: typeof Segmenter;
} = {
  getCanonicalLocales,
  NumberFormat,
  DateTimeFormat,
  Collator,
  ListFormat,
  Segmenter,
};

hideOwnFunctions(Intl);
ObjectDefineProperty(Intl, SymbolToStringTag, {
  __proto__: null,
  value: 'Intl',
  writable: false,
  enumerable: false,
  configurable: true,
});

export function numberToLocaleString(value: number, locales: unknown, options: unknown): string {
  return localeFormat(value, locales, options);
}

export function bigintToLocaleString(value: bigint, locales: unknown, options: unknown): string {
  return localeFormat(value, locales, options);
}

export function dateToLocaleString(
  kind: 'toLocaleString' | 'toLocaleDateString' | 'toLocaleTimeString',
  date: unknown,
  locales: unknown,
  options: unknown,
): string {
  return dateToLocale(kind, date, locales, options);
}
