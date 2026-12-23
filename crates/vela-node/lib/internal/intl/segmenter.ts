// Intl.Segmenter. The VM finds the boundaries, by Unicode's rules (vela-vm's heap/locale.rs).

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
  ArrayPrototypeIndexOf,
  IteratorPrototype,
  MathTrunc,
  NumberIsNaN,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectSetPrototypeOf,
  ReflectDeleteProperty,
  ReflectGet,
  SafeWeakMap,
  String: StringCtor,
  StringPrototypeSlice,
  SymbolIterator,
  SymbolToStringTag,
  TypeError,
} = primordials;

interface Slots {
  locale: string;
  granularity: string;
  kind: number;
}

interface SegmentData {
  segment: string;
  index: number;
  input: string;
  isWordLike?: boolean;
}

const slots = new SafeWeakMap<object, Slots>();

// Each segment's end, doubled, plus one where it is like a word.
declare function __vela_native(name: 'segmentEnds', text: string, kind: number): number[];

const KINDS = ['grapheme', 'word', 'sentence'];
const WORD = 1;

export let SegmenterPrototype: object = {};

function unwrap(thisValue: unknown, method: string): Slots {
  if (thisValue !== null && (typeof thisValue === 'object' || typeof thisValue === 'function')) {
    const found = slots.get(thisValue as object);
    if (found !== undefined) return found;
  }
  throw new TypeError(`Method Intl.Segmenter.prototype.${method} called on incompatible receiver #<Object>`);
}

function isObject(value: unknown): value is object {
  return value !== null && (typeof value === 'object' || typeof value === 'function');
}

function segmentAt(input: string, ends: number[], kind: number, at: number): SegmentData {
  const index = at === 0 ? 0 : ends[at - 1] >> 1;
  const end = ends[at];
  const segment = StringPrototypeSlice(input, index, end >> 1);
  return kind === WORD ? { segment, index, input, isWordLike: (end & 1) === 1 } : { segment, index, input };
}

class SegmentIterator {
  #input: string;
  #ends: number[];
  #kind: number;
  #at = 0;
  constructor(input: string, ends: number[], kind: number) {
    this.#input = input;
    this.#ends = ends;
    this.#kind = kind;
  }
  next(): { value: SegmentData | undefined; done: boolean } {
    if (!isObject(this) || !(#ends in this)) {
      throw new TypeError('Method %SegmentIterator.prototype%.next called on incompatible receiver ' + StringCtor(this));
    }
    const at = this.#at;
    if (at >= this.#ends.length) return { value: undefined, done: true };
    this.#at = at + 1;
    return { value: segmentAt(this.#input, this.#ends, this.#kind, at), done: false };
  }
}

class Segments {
  #input: string;
  #ends: number[];
  #kind: number;
  constructor(input: string, kind: number) {
    this.#input = input;
    this.#ends = __vela_native('segmentEnds', input, kind);
    this.#kind = kind;
  }
  containing(index?: unknown): SegmentData | undefined {
    if (!isObject(this) || !(#ends in this)) {
      throw new TypeError('Method %Segments.prototype%.containing called on incompatible receiver ' + StringCtor(this));
    }
    let at = index === undefined ? 0 : toNumberOption(index);
    if (NumberIsNaN(at)) at = 0;
    at = MathTrunc(at);
    if (at < 0 || at >= this.#input.length) return undefined;
    // The first segment that ends after it.
    const ends = this.#ends;
    let low = 0;
    let high = ends.length - 1;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (ends[middle] >> 1 > at) high = middle;
      else low = middle + 1;
    }
    return segmentAt(this.#input, ends, this.#kind, low);
  }
  [SymbolIterator](): SegmentIterator {
    if (!isObject(this) || !(#ends in this)) {
      throw new TypeError('Method %Segments.prototype%[Symbol.iterator] called on incompatible receiver ' + StringCtor(this));
    }
    return new SegmentIterator(this.#input, this.#ends, this.#kind);
  }
}

// Neither names its class.
ReflectDeleteProperty(SegmentIterator.prototype, 'constructor');
ReflectDeleteProperty(Segments.prototype, 'constructor');
ObjectSetPrototypeOf(SegmentIterator.prototype, IteratorPrototype);
ObjectDefineProperty(SegmentIterator.prototype, SymbolToStringTag, {
  __proto__: null,
  value: 'Segmenter String Iterator',
  writable: false,
  enumerable: false,
  configurable: true,
});

export function initializeSegmenter(locales: unknown, options: unknown): Slots {
  const requested = canonicalizeLocaleList(locales);
  const locale = resolveLocale(requested);
  let opts: object;
  if (options === undefined) opts = ObjectCreate(null) as object;
  else opts = toObject(options, 'invalid_argument');
  getStringOption(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit', 'Segmenter');
  const granularity = getStringOption(opts, 'granularity', KINDS, 'grapheme', 'Segmenter') as string;
  return { locale, granularity, kind: ArrayPrototypeIndexOf(KINDS, granularity) };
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
      return new Segments(text, s.kind);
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
