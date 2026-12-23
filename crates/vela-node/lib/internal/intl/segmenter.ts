// Intl.Segmenter for en-US grapheme, word, and sentence breaks matching the edge texts.

import {
  canonicalizeLocaleList,
  getStringOption,
  resolveLocale,
  supportedLocalesOf as supportedLocalesOfShared,
  toNumberOption,
  toObject,
  toStringOption,
} from 'node:internal/intl/common';

const {
  ArrayPrototypePush,
  MathTrunc,
  NumberIsNaN,
  ObjectCreate,
  ObjectDefineProperty,
  ReflectGet,
  SafeWeakMap,
  StringPrototypeCharCodeAt,
  StringPrototypeSlice,
  SymbolIterator,
  SymbolToStringTag,
  TypeError,
} = primordials;

interface Slots {
  locale: string;
  granularity: string;
}

interface SegmentData {
  segment: string;
  index: number;
  input: string;
  isWordLike?: boolean;
}

const slots = new SafeWeakMap<object, Slots>();

export let SegmenterPrototype: object = {};

function unwrap(thisValue: unknown, method: string): Slots {
  if (thisValue !== null && (typeof thisValue === 'object' || typeof thisValue === 'function')) {
    const found = slots.get(thisValue as object);
    if (found !== undefined) return found;
  }
  throw new TypeError(`Method Intl.Segmenter.prototype.${method} called on incompatible receiver #<Object>`);
}

function codeAt(text: string, index: number): number {
  const first = StringPrototypeCharCodeAt(text, index);
  if (first >= 0xd800 && first <= 0xdbff && index + 1 < text.length) {
    const second = StringPrototypeCharCodeAt(text, index + 1);
    if (second >= 0xdc00 && second <= 0xdfff) return 0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00);
  }
  return first;
}

function widthAt(text: string, index: number): number {
  const first = StringPrototypeCharCodeAt(text, index);
  if (first >= 0xd800 && first <= 0xdbff && index + 1 < text.length) {
    const second = StringPrototypeCharCodeAt(text, index + 1);
    if (second >= 0xdc00 && second <= 0xdfff) return 2;
  }
  return 1;
}

function isMark(code: number): boolean {
  return (code >= 0x0300 && code <= 0x036f) || code === 0xfe0e || code === 0xfe0f || (code >= 0x1f3fb && code <= 0x1f3ff);
}

function isRegional(code: number): boolean {
  return code >= 0x1f1e6 && code <= 0x1f1ff;
}

function isCjk(code: number): boolean {
  return code >= 0x4e00 && code <= 0x9fff;
}

function isLetter(code: number): boolean {
  return (code >= 65 && code <= 90) || (code >= 97 && code <= 122) || (code >= 0x00c0 && code <= 0x024f) || isCjk(code);
}

function isDigit(code: number): boolean {
  return code >= 48 && code <= 57;
}

function isSpace(code: number): boolean {
  return code === 32 || code === 9 || code === 10 || code === 13 || code === 0x00a0;
}

function graphemes(input: string): SegmentData[] {
  const out: SegmentData[] = [];
  let i = 0;
  while (i < input.length) {
    const start = i;
    const first = codeAt(input, i);
    i += widthAt(input, i);
    if (first === 13 && i < input.length && codeAt(input, i) === 10) i += 1;
    else if (isRegional(first) && i < input.length && isRegional(codeAt(input, i))) i += widthAt(input, i);
    while (i < input.length) {
      const next = codeAt(input, i);
      if (isMark(next)) {
        i += widthAt(input, i);
      } else if (next === 0x200d && i + widthAt(input, i) < input.length) {
        i += widthAt(input, i);
        i += widthAt(input, i);
        while (i < input.length && isMark(codeAt(input, i))) i += widthAt(input, i);
      } else {
        break;
      }
    }
    ArrayPrototypePush(out, { segment: StringPrototypeSlice(input, start, i), index: start, input });
  }
  return out;
}

function words(input: string): SegmentData[] {
  const out: SegmentData[] = [];
  let i = 0;
  while (i < input.length) {
    const start = i;
    const code = codeAt(input, i);
    if (isSpace(code)) {
      i += widthAt(input, i);
      while (i < input.length && isSpace(codeAt(input, i))) i += widthAt(input, i);
      ArrayPrototypePush(out, { segment: StringPrototypeSlice(input, start, i), index: start, input, isWordLike: false });
      continue;
    }
    if (isCjk(code)) {
      i += widthAt(input, i);
      while (i < input.length && isCjk(codeAt(input, i))) i += widthAt(input, i);
      ArrayPrototypePush(out, { segment: StringPrototypeSlice(input, start, i), index: start, input, isWordLike: true });
      continue;
    }
    if (isLetter(code) || isDigit(code) || code === 95) {
      i += widthAt(input, i);
      while (i < input.length) {
        const next = codeAt(input, i);
        if ((isLetter(next) && !isCjk(next)) || isDigit(next) || next === 95 || isMark(next)) {
          i += widthAt(input, i);
          continue;
        }
        if ((next === 39 || next === 0x2019) && i + 1 < input.length && isLetter(codeAt(input, i + 1))) {
          i += 1;
          continue;
        }
        if ((next === 46 || next === 44) && isDigit(codeAt(input, i - 1)) && i + 1 < input.length && isDigit(codeAt(input, i + 1))) {
          i += 1;
          continue;
        }
        break;
      }
      ArrayPrototypePush(out, { segment: StringPrototypeSlice(input, start, i), index: start, input, isWordLike: true });
      continue;
    }
    // emoji and other clusters stay together and are not word-like
    const cluster = graphemes(StringPrototypeSlice(input, i))[0];
    const len = cluster === undefined ? widthAt(input, i) : cluster.segment.length;
    i += len;
    ArrayPrototypePush(out, { segment: StringPrototypeSlice(input, start, i), index: start, input, isWordLike: false });
  }
  return out;
}

function sentences(input: string): SegmentData[] {
  const out: SegmentData[] = [];
  let start = 0;
  for (let i = 0; i < input.length; i++) {
    const code = StringPrototypeCharCodeAt(input, i);
    if ((code === 46 || code === 33 || code === 63) && (i + 1 === input.length || isSpace(StringPrototypeCharCodeAt(input, i + 1)))) {
      let end = i + 1;
      while (end < input.length && isSpace(StringPrototypeCharCodeAt(input, end))) end++;
      ArrayPrototypePush(out, { segment: StringPrototypeSlice(input, start, end), index: start, input });
      start = end;
      i = end - 1;
    }
  }
  if (start < input.length) {
    ArrayPrototypePush(out, { segment: StringPrototypeSlice(input, start), index: start, input });
  }
  return out;
}

function segmentList(input: string, granularity: string): SegmentData[] {
  if (granularity === 'word') return words(input);
  if (granularity === 'sentence') return sentences(input);
  return graphemes(input);
}

export function initializeSegmenter(locales: unknown, options: unknown): Slots {
  const requested = canonicalizeLocaleList(locales);
  const locale = resolveLocale(requested);
  let opts: object;
  if (options === undefined) opts = ObjectCreate(null) as object;
  else opts = toObject(options, 'invalid_argument');
  getStringOption(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit', 'Segmenter');
  const granularity = getStringOption(opts, 'granularity', ['grapheme', 'word', 'sentence'], 'grapheme', 'Segmenter') as string;
  return { locale, granularity };
}

export function createSegmenter(newTarget: Function, locales: unknown, options: unknown): object {
  const protoRaw = ReflectGet(newTarget, 'prototype');
  const proto = protoRaw !== null && (typeof protoRaw === 'object' || typeof protoRaw === 'function')
    ? protoRaw as object
    : SegmenterPrototype;
  const object = ObjectCreate(proto) as object;
  slots.set(object, initializeSegmenter(locales, options));
  return object;
}

export function installSegmenterPrototype(prototype: object, Segmenter: Function): void {
  SegmenterPrototype = prototype;
  const methods = {
    resolvedOptions(this: unknown): Record<string, unknown> {
      const s = unwrap(this, 'resolvedOptions');
      return { locale: s.locale, granularity: s.granularity };
    },
    segment(this: unknown, input?: unknown): object {
      const s = unwrap(this, 'segment');
      const text = toStringOption(input === undefined ? 'undefined' : input);
      const list = segmentList(text, s.granularity);
      const segments = {
        containing(index?: unknown): SegmentData | undefined {
          let at = index === undefined ? 0 : toNumberOption(index);
          if (NumberIsNaN(at)) at = 0;
          at = MathTrunc(at);
          if (at < 0 || at >= text.length) return undefined;
          for (let i = 0; i < list.length; i++) {
            const item = list[i];
            if (at >= item.index && at < item.index + item.segment.length) return item;
          }
          return undefined;
        },
      };
      const iteratorFactory = {
        [SymbolIterator](): object {
          let pos = 0;
          const iterator = {
            next(): { value: SegmentData | undefined; done: boolean } {
              if (pos < list.length) {
                const value = list[pos];
                pos++;
                return { value, done: false };
              }
              return { value: undefined, done: true };
            },
            [SymbolIterator](): object {
              return iterator;
            },
          };
          ObjectDefineProperty(iterator, SymbolToStringTag, {
            __proto__: null,
            value: 'Segmenter String Iterator',
            writable: false,
            enumerable: false,
            configurable: true,
          });
          return iterator;
        },
      };
      ObjectDefineProperty(segments, 'containing', {
        __proto__: null,
        value: segments.containing,
        writable: true,
        enumerable: true,
        configurable: true,
      });
      ObjectDefineProperty(segments, SymbolIterator, {
        __proto__: null,
        value: iteratorFactory[SymbolIterator],
        writable: true,
        enumerable: false,
        configurable: true,
      });
      return segments;
    },
  };
  ObjectDefineProperty(prototype, 'constructor', { __proto__: null, value: Segmenter, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'resolvedOptions', { __proto__: null, value: methods.resolvedOptions, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, 'segment', { __proto__: null, value: methods.segment, writable: true, enumerable: false, configurable: true });
  ObjectDefineProperty(prototype, SymbolToStringTag, { __proto__: null, value: 'Intl.Segmenter', writable: false, enumerable: false, configurable: true });
}

export function supportedSegmenterLocalesOf(locales: unknown, options: unknown): string[] {
  return supportedLocalesOfShared(locales, options, 'Segmenter');
}
