// The numbering systems of en-US: the digits of each, and the symbols the two Arabic ones have.

import { char, localeKeyword } from 'node:internal/intl/common';

const {
  ArrayPrototypePush,
  StringFromCodePoint,
  Number,
} = primordials;

// The code point of each system's zero; the other digits follow it.
const ZERO: Record<string, number | null> = {
  __proto__: null,
  adlm: 0x1e950, ahom: 0x11730, arab: 0x660, arabext: 0x6f0, bali: 0x1b50, beng: 0x9e6,
  bhks: 0x11c50, brah: 0x11066, cakm: 0x11136, cham: 0xaa50, deva: 0x966, diak: 0x11950,
  fullwide: 0xff10, gara: 0x10d40, gong: 0x11da0, gonm: 0x11d50, gujr: 0xae6, gukh: 0x16130,
  guru: 0xa66, hmng: 0x16b50, hmnp: 0x1e140, java: 0xa9d0, kali: 0xa900, kawi: 0x11f50,
  khmr: 0x17e0, knda: 0xce6, krai: 0x16d70, lana: 0x1a80, lanatham: 0x1a90, laoo: 0xed0,
  latn: 0x30, lepc: 0x1c40, limb: 0x1946, mathbold: 0x1d7ce, mathdbl: 0x1d7d8, mathmono: 0x1d7f6,
  mathsanb: 0x1d7ec, mathsans: 0x1d7e2, mlym: 0xd66, modi: 0x11650, mong: 0x1810, mroo: 0x16a60,
  mtei: 0xabf0, mymr: 0x1040, mymrepka: 0x116da, mymrpao: 0x116d0, mymrshan: 0x1090, mymrtlng: 0xa9f0,
  nagm: 0x1e4f0, newa: 0x11450, nkoo: 0x7c0, olck: 0x1c50, onao: 0x1e5f1, orya: 0xb66,
  osma: 0x104a0, outlined: 0x1ccf0, rohg: 0x10d30, saur: 0xa8d0, segment: 0x1fbf0, shrd: 0x111d0,
  sind: 0x112f0, sinh: 0xde6, sora: 0x110f0, sund: 0x1bb0, sunu: 0x11bf0, takr: 0x116c0,
  talu: 0x19d0, tamldec: 0xbe6, telu: 0xc66, thai: 0xe50, tibt: 0xf20, tirh: 0x114d0,
  tnsa: 0x16ac0, tols: 0x11de0, vaii: 0xa620, wara: 0x118e0, wcho: 0x1e2f0,
  hanidec: 0x3007,
};

// Han digits are not in a row.
const HANIDEC = ['〇', '一', '二', '三', '四', '五', '六', '七', '八', '九'];

export interface Numbering {
  system: string;
  /** The `nu` keyword the resolved locale keeps. */
  keyword: string | undefined;
}

/**
 * The numbering system of a service: the option if it names one, or else the locale's.
 * The locale keeps its keyword unless the option chose another.
 */
export function resolveNumbering(requested: string[], option: string | undefined): Numbering {
  let keyword = localeKeyword(requested, 'nu');
  if (keyword !== undefined && typeof ZERO[keyword] !== 'number') keyword = undefined;
  const chosen = option !== undefined && typeof ZERO[option] === 'number' ? option : undefined;
  if (chosen !== undefined && chosen !== keyword) return { system: chosen, keyword: undefined };
  return { system: keyword ?? 'latn', keyword };
}

/** `text` with its ASCII digits written in `system`. */
export function localDigits(text: string, system: string): string {
  const zero = ZERO[system];
  if (typeof zero !== 'number' || system === 'latn') return text;
  let out = '';
  for (let i = 0; i < text.length; i++) {
    const c = char(text, i);
    if (c >= '0' && c <= '9') out += system === 'hanidec' ? HANIDEC[Number(c)] : StringFromCodePoint(zero + Number(c));
    else out += c;
  }
  return out;
}

interface Part {
  type: string;
  value: string;
}

export const ARABIC_DECIMAL = '\u066b';
const ARABIC_GROUP = '\u066c';
const ARABIC_PERCENT = '\u066a';
/** Arabic letter mark, and left-to-right mark. */
const ALM = '\u061c';
const LRM = '\u200e';

/** A date's parts in `system`. */
export function localizeDateParts(parts: Part[], system: string): void {
  const arabic = system === 'arab' || system === 'arabext';
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i];
    if (arabic && part.type === 'literal' && part.value === '.' && i + 1 < parts.length && parts[i + 1].type === 'fractionalSecond') {
      part.value = ARABIC_DECIMAL;
    } else part.value = localDigits(part.value, system);
  }
}

/** Arabic digits write a currency after the number, without accounting's parentheses. */
function currencyLast(parts: Part[]): Part[] {
  let currency: Part | undefined;
  let parenthesised = false;
  for (let i = 0; i < parts.length; i++) {
    if (parts[i].type === 'currency') currency = parts[i];
    if (parts[i].type === 'literal' && parts[i].value === '(') parenthesised = true;
  }
  // A currency's name already follows.
  if (currency === undefined || (parts.length > 0 && parts[parts.length - 1] === currency)) return parts;
  const out: Part[] = [];
  if (parenthesised) ArrayPrototypePush(out, { type: 'minusSign', value: '-' });
  for (let i = 0; i < parts.length; i++) {
    const { type, value } = parts[i];
    if (type === 'currency' || (type === 'literal' && (value === '(' || value === ')' || value === '\u00a0'))) continue;
    ArrayPrototypePush(out, parts[i]);
  }
  ArrayPrototypePush(out, { type: 'literal', value: '\u00a0' });
  ArrayPrototypePush(out, currency);
  return out;
}

/** A number's parts in `system`. */
export function localizeNumberParts(parts: Part[], system: string, currencyStyle: boolean): Part[] {
  const arab = system === 'arab';
  const extended = system === 'arabext';
  if (!arab && !extended) {
    for (let i = 0; i < parts.length; i++) parts[i].value = localDigits(parts[i].value, system);
    return parts;
  }
  const source = arab && currencyStyle ? currencyLast(parts) : parts;
  const out: Part[] = [];
  for (let i = 0; i < source.length; i++) {
    const { type, value } = source[i];
    if (type === 'minusSign' || type === 'plusSign' || type === 'exponentMinusSign') {
      ArrayPrototypePush(out, { type: 'literal', value: arab ? ALM : LRM });
      ArrayPrototypePush(out, { type, value });
      if (extended) ArrayPrototypePush(out, { type: 'literal', value: LRM });
    } else if (type === 'percentSign' || (type === 'unit' && value === '%')) {
      ArrayPrototypePush(out, { type, value: ARABIC_PERCENT });
      if (arab) ArrayPrototypePush(out, { type: 'literal', value: ALM });
    } else if (type === 'decimal') {
      ArrayPrototypePush(out, { type, value: ARABIC_DECIMAL });
    } else if (type === 'group') {
      ArrayPrototypePush(out, { type, value: ARABIC_GROUP });
    } else if (type === 'exponentSeparator') {
      ArrayPrototypePush(out, { type, value: arab ? '\u0627\u0633' : '\u00d7\u06f1\u06f0^' });
    } else {
      ArrayPrototypePush(out, { type, value: localDigits(value, system) });
    }
  }
  return out;
}
