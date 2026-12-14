// Ported from Node.js v26.12.1, lib/internal/encoding.js
// (MIT: see crates/vela-node/LICENSE).

import { FastBuffer } from 'node:internal/buffer';
import { codes } from 'node:internal/errors';
import {
  getConstructorOf,
  customInspectSymbol as inspect,
  kEmptyObject,
  kEnumerableProperty,
} from 'node:internal/util';
import {
  isAnyArrayBuffer,
  isArrayBufferView,
  isUint8Array,
} from 'node:internal/util/types';
import {
  validateString,
  validateObject,
  kValidateObjectAllowObjectsAndNull,
} from 'node:internal/validators';
import { unfinishedBytesUtf8, mergePrefixUtf8 } from 'node:internal/encoding/util';

const {
  Boolean,
  ObjectDefineProperties,
  ObjectGetOwnPropertyDescriptors,
  ObjectSetPrototypeOf,
  ObjectValues,
  SafeMap,
  StringFromCharCode,
  StringFromCodePoint,
  StringPrototypeCharCodeAt,
  StringPrototypeSlice,
  StringPrototypeToLowerCase,
  SymbolToStringTag,
  Uint8Array,
} = primordials;

const {
  ERR_ENCODING_INVALID_ENCODED_DATA,
  ERR_ENCODING_NOT_SUPPORTED,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_THIS,
} = codes;

const CONVERTER_FLAGS_FATAL = 0x2;
const CONVERTER_FLAGS_IGNORE_BOM = 0x4;

const empty = new FastBuffer();

// WHATWG windows-1252 mapping for 0x80..0x9F (all other bytes 0x00..0xFF map 1:1).
const WINDOWS_1252_80_9F = [
  0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021,
  0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x008D, 0x017D, 0x008F,
  0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
  0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D, 0x017E, 0x0178,
];

const encodings: Map<string, string> = new SafeMap([
  ['unicode-1-1-utf-8', 'utf-8'],
  ['unicode11utf8', 'utf-8'],
  ['unicode20utf8', 'utf-8'],
  ['utf8', 'utf-8'],
  ['utf-8', 'utf-8'],
  ['x-unicode20utf8', 'utf-8'],
  ['ansi_x3.4-1968', 'windows-1252'],
  ['ascii', 'windows-1252'],
  ['cp1252', 'windows-1252'],
  ['cp819', 'windows-1252'],
  ['csisolatin1', 'windows-1252'],
  ['ibm819', 'windows-1252'],
  ['iso-8859-1', 'windows-1252'],
  ['iso-ir-100', 'windows-1252'],
  ['iso8859-1', 'windows-1252'],
  ['iso88591', 'windows-1252'],
  ['iso_8859-1', 'windows-1252'],
  ['iso_8859-1:1987', 'windows-1252'],
  ['l1', 'windows-1252'],
  ['latin1', 'windows-1252'],
  ['us-ascii', 'windows-1252'],
  ['windows-1252', 'windows-1252'],
  ['x-cp1252', 'windows-1252'],
  ['unicodefffe', 'utf-16be'],
  ['utf-16be', 'utf-16be'],
  ['csunicode', 'utf-16le'],
  ['iso-10646-ucs-2', 'utf-16le'],
  ['ucs-2', 'utf-16le'],
  ['unicode', 'utf-16le'],
  ['unicodefeff', 'utf-16le'],
  ['utf-16le', 'utf-16le'],
  ['utf-16', 'utf-16le'],
]);

function trimAsciiWhitespace(label: string): string {
  let s = 0;
  let e = label.length;
  while (s < e && (
    label[s] === '\u0009' ||
    label[s] === '\u000a' ||
    label[s] === '\u000c' ||
    label[s] === '\u000d' ||
    label[s] === '\u0020')) {
    s++;
  }
  while (e > s && (
    label[e - 1] === '\u0009' ||
    label[e - 1] === '\u000a' ||
    label[e - 1] === '\u000c' ||
    label[e - 1] === '\u000d' ||
    label[e - 1] === '\u0020')) {
    e--;
  }
  return StringPrototypeSlice(label, s, e);
}

function getEncodingFromLabel(label: string): string | undefined {
  const enc = encodings.get(label);
  if (enc !== undefined) return enc;
  return encodings.get(trimAsciiWhitespace(StringPrototypeToLowerCase(label)));
}

function encodeUtf8String(input: string): Uint8Array {
  const len = input.length;
  // Allocate worst-case 3 bytes per UTF-16 code unit, then slice.
  const out = new Uint8Array(len * 3);
  let pos = 0;
  for (let i = 0; i < len; i++) {
    let code = StringPrototypeCharCodeAt(input, i);
    if (code < 0x80) {
      out[pos++] = code;
    } else if (code < 0x800) {
      out[pos++] = 0xc0 | (code >> 6);
      out[pos++] = 0x80 | (code & 0x3f);
    } else if (code >= 0xd800 && code <= 0xdbff) {
      if (i + 1 < len) {
        const next = StringPrototypeCharCodeAt(input, i + 1);
        if (next >= 0xdc00 && next <= 0xdfff) {
          code = 0x10000 + ((code - 0xd800) << 10) + (next - 0xdc00);
          i++;
          out[pos++] = 0xf0 | (code >> 18);
          out[pos++] = 0x80 | ((code >> 12) & 0x3f);
          out[pos++] = 0x80 | ((code >> 6) & 0x3f);
          out[pos++] = 0x80 | (code & 0x3f);
          continue;
        }
      }
      // Unpaired high surrogate -> U+FFFD
      out[pos++] = 0xef;
      out[pos++] = 0xbf;
      out[pos++] = 0xbd;
    } else if (code >= 0xdc00 && code <= 0xdfff) {
      // Unpaired low surrogate -> U+FFFD
      out[pos++] = 0xef;
      out[pos++] = 0xbf;
      out[pos++] = 0xbd;
    } else {
      out[pos++] = 0xe0 | (code >> 12);
      out[pos++] = 0x80 | ((code >> 6) & 0x3f);
      out[pos++] = 0x80 | (code & 0x3f);
    }
  }
  return out.subarray(0, pos);
}

function encodeIntoUtf8(src: string, dest: Uint8Array): { read: number; written: number } {
  const len = src.length;
  const maxBytes = dest.length;
  let read = 0;
  let written = 0;

  while (read < len) {
    const code = StringPrototypeCharCodeAt(src, read);
    if (code < 0x80) {
      if (written + 1 > maxBytes) break;
      dest[written++] = code;
      read++;
    } else if (code < 0x800) {
      if (written + 2 > maxBytes) break;
      dest[written++] = 0xc0 | (code >> 6);
      dest[written++] = 0x80 | (code & 0x3f);
      read++;
    } else if (code >= 0xd800 && code <= 0xdbff) {
      if (read + 1 < len) {
        const next = StringPrototypeCharCodeAt(src, read + 1);
        if (next >= 0xdc00 && next <= 0xdfff) {
          if (written + 4 > maxBytes) break;
          const cp = 0x10000 + ((code - 0xd800) << 10) + (next - 0xdc00);
          dest[written++] = 0xf0 | (cp >> 18);
          dest[written++] = 0x80 | ((cp >> 12) & 0x3f);
          dest[written++] = 0x80 | ((cp >> 6) & 0x3f);
          dest[written++] = 0x80 | (cp & 0x3f);
          read += 2;
          continue;
        }
      }
      if (written + 3 > maxBytes) break;
      dest[written++] = 0xef;
      dest[written++] = 0xbf;
      dest[written++] = 0xbd;
      read++;
    } else if (code >= 0xdc00 && code <= 0xdfff) {
      if (written + 3 > maxBytes) break;
      dest[written++] = 0xef;
      dest[written++] = 0xbf;
      dest[written++] = 0xbd;
      read++;
    } else {
      if (written + 3 > maxBytes) break;
      dest[written++] = 0xe0 | (code >> 12);
      dest[written++] = 0x80 | ((code >> 6) & 0x3f);
      dest[written++] = 0x80 | (code & 0x3f);
      read++;
    }
  }

  return { read, written };
}

function decodeUTF8(bytes: Uint8Array, ignoreBom: boolean, fatal: boolean): string {
  const len = bytes.length;
  let i = 0;
  if (!ignoreBom && len >= 3 && bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf) {
    i = 3;
  }
  let result = '';
  while (i < len) {
    const b0 = bytes[i];
    if (b0 < 0x80) {
      result += StringFromCharCode(b0);
      i++;
      continue;
    }
    if (b0 >= 0xc2 && b0 <= 0xdf) {
      if (i + 1 < len) {
        const b1 = bytes[i + 1];
        if ((b1 & 0xc0) === 0x80) {
          result += StringFromCharCode(((b0 & 0x1f) << 6) | (b1 & 0x3f));
          i += 2;
          continue;
        }
      }
      if (fatal) throw new ERR_ENCODING_INVALID_ENCODED_DATA('utf-8', 0);
      result += '\ufffd';
      i++;
      continue;
    }
    if (b0 >= 0xe0 && b0 <= 0xef) {
      const lower = b0 === 0xe0 ? 0xa0 : 0x80;
      const upper = b0 === 0xed ? 0x9f : 0xbf;
      if (i + 1 < len) {
        const b1 = bytes[i + 1];
        if (b1 >= lower && b1 <= upper) {
          if (i + 2 < len) {
            const b2 = bytes[i + 2];
            if ((b2 & 0xc0) === 0x80) {
              result += StringFromCharCode(((b0 & 0x0f) << 12) | ((b1 & 0x3f) << 6) | (b2 & 0x3f));
              i += 3;
              continue;
            }
          }
          if (fatal) throw new ERR_ENCODING_INVALID_ENCODED_DATA('utf-8', 0);
          result += '\ufffd';
          i += 2;
          continue;
        }
      }
      if (fatal) throw new ERR_ENCODING_INVALID_ENCODED_DATA('utf-8', 0);
      result += '\ufffd';
      i++;
      continue;
    }
    if (b0 >= 0xf0 && b0 <= 0xf4) {
      const lower = b0 === 0xf0 ? 0x90 : 0x80;
      const upper = b0 === 0xf4 ? 0x8f : 0xbf;
      if (i + 1 < len) {
        const b1 = bytes[i + 1];
        if (b1 >= lower && b1 <= upper) {
          if (i + 2 < len) {
            const b2 = bytes[i + 2];
            if ((b2 & 0xc0) === 0x80) {
              if (i + 3 < len) {
                const b3 = bytes[i + 3];
                if ((b3 & 0xc0) === 0x80) {
                  const cp = ((b0 & 0x07) << 18) | ((b1 & 0x3f) << 12) | ((b2 & 0x3f) << 6) | (b3 & 0x3f);
                  result += StringFromCodePoint(cp);
                  i += 4;
                  continue;
                }
              }
              if (fatal) throw new ERR_ENCODING_INVALID_ENCODED_DATA('utf-8', 0);
              result += '\ufffd';
              i += 3;
              continue;
            }
          }
          if (fatal) throw new ERR_ENCODING_INVALID_ENCODED_DATA('utf-8', 0);
          result += '\ufffd';
          i += 2;
          continue;
        }
      }
      if (fatal) throw new ERR_ENCODING_INVALID_ENCODED_DATA('utf-8', 0);
      result += '\ufffd';
      i++;
      continue;
    }
    if (fatal) throw new ERR_ENCODING_INVALID_ENCODED_DATA('utf-8', 0);
    result += '\ufffd';
    i++;
  }
  return result;
}

function decodeWindows1252(bytes: Uint8Array): string {
  let result = '';
  for (let i = 0; i < bytes.length; i++) {
    const b = bytes[i];
    if (b >= 0x80 && b <= 0x9f) {
      result += StringFromCharCode(WINDOWS_1252_80_9F[b - 0x80]);
    } else {
      result += StringFromCharCode(b);
    }
  }
  return result;
}

function decodeUTF16(
  bytes: Uint8Array,
  bigEndian: boolean,
  ignoreBom: boolean,
  fatal: boolean,
  encodingName: string,
): string {
  const len = bytes.length;
  let i = 0;
  let result = '';
  let seenFirst = ignoreBom;

  while (i + 1 < len) {
    const unit = bigEndian
      ? (bytes[i] << 8) | bytes[i + 1]
      : bytes[i] | (bytes[i + 1] << 8);
    i += 2;
    if (!seenFirst) {
      seenFirst = true;
      if (unit === 0xfeff) continue;
    }
    if (unit >= 0xd800 && unit <= 0xdbff) {
      if (i + 1 < len) {
        const next = bigEndian
          ? (bytes[i] << 8) | bytes[i + 1]
          : bytes[i] | (bytes[i + 1] << 8);
        if (next >= 0xdc00 && next <= 0xdfff) {
          i += 2;
          result += StringFromCharCode(unit, next);
          continue;
        }
      }
      if (fatal) throw new ERR_ENCODING_INVALID_ENCODED_DATA(encodingName, 0);
      result += '\ufffd';
      continue;
    }
    if (unit >= 0xdc00 && unit <= 0xdfff) {
      if (fatal) throw new ERR_ENCODING_INVALID_ENCODED_DATA(encodingName, 0);
      result += '\ufffd';
      continue;
    }
    result += StringFromCharCode(unit);
  }
  if (i < len) {
    if (fatal) throw new ERR_ENCODING_INVALID_ENCODED_DATA(encodingName, 0);
    result += '\ufffd';
  }
  return result;
}

type InspectFn = (obj: unknown, opts?: Record<string, unknown>) => string;
let lazyInspect: InspectFn | undefined;

class TextEncoder {
  #encoding = 'utf-8';

  get encoding(): string {
    return this.#encoding;
  }

  encode(input = ''): Uint8Array {
    return encodeUtf8String(`${input}`);
  }

  encodeInto(src: string, dest: Uint8Array): { read: number; written: number } {
    validateString(src, 'src');
    if (!dest || !isUint8Array(dest)) {
      throw new ERR_INVALID_ARG_TYPE('dest', 'Uint8Array', dest);
    }
    return encodeIntoUtf8(src, dest);
  }

  [inspect](depth: number, opts: Record<string, unknown>): unknown {
    if (typeof depth === 'number' && depth < 0) return this;
    const ctor = getConstructorOf(this);
    const obj: Record<string, unknown> = Object.create({
      constructor: ctor === null ? TextEncoder : ctor,
    });
    obj.encoding = this.#encoding;
    lazyInspect ??= (require('node:internal/util/inspect') as { inspect: InspectFn }).inspect;
    return lazyInspect(obj, opts);
  }
}

ObjectDefineProperties(TextEncoder.prototype, {
  encode: kEnumerableProperty,
  encodeInto: kEnumerableProperty,
  encoding: kEnumerableProperty,
  [SymbolToStringTag]: { __proto__: null, configurable: true, value: 'TextEncoder' },
});

function parseInput(input: unknown): Uint8Array {
  if (isAnyArrayBuffer(input)) {
    try {
      return new FastBuffer(input as ArrayBuffer);
    } catch {
      return empty;
    }
  } else if (isArrayBufferView(input)) {
    try {
      const view = input as ArrayBufferView;
      return new FastBuffer(view.buffer, view.byteOffset, view.byteLength);
    } catch {
      return empty;
    }
  } else {
    throw new ERR_INVALID_ARG_TYPE('input', ['ArrayBuffer', 'ArrayBufferView'], input);
  }
}

interface TextDecoderOptions {
  fatal?: boolean;
  ignoreBOM?: boolean;
}

interface TextDecodeOptions {
  stream?: boolean;
}

class TextDecoder {
  #encoding: string;
  #flags: number;
  #fatal: boolean;
  #ignoreBOM: boolean;
  #bomSeen = false;
  #chunk: Uint8Array | null = null;

  constructor(encoding = 'utf-8', options: TextDecoderOptions | null = kEmptyObject as TextDecoderOptions) {
    const label = `${encoding}`;
    validateObject(options, 'options', kValidateObjectAllowObjectsAndNull);

    const enc = getEncodingFromLabel(label);
    if (enc === undefined) {
      throw new ERR_ENCODING_NOT_SUPPORTED(label);
    }

    let flags = 0;
    if (options !== null) {
      flags |= options.fatal ? CONVERTER_FLAGS_FATAL : 0;
      flags |= options.ignoreBOM ? CONVERTER_FLAGS_IGNORE_BOM : 0;
    }

    this.#encoding = enc;
    this.#flags = flags;
    this.#fatal = Boolean(options?.fatal);
    this.#ignoreBOM = Boolean(options?.ignoreBOM);
  }

  get encoding(): string {
    return this.#encoding;
  }

  get fatal(): boolean {
    return (this.#flags & CONVERTER_FLAGS_FATAL) === CONVERTER_FLAGS_FATAL;
  }

  get ignoreBOM(): boolean {
    return (this.#flags & CONVERTER_FLAGS_IGNORE_BOM) === CONVERTER_FLAGS_IGNORE_BOM;
  }

  decode(input: unknown = empty, options: TextDecodeOptions | null = kEmptyObject as TextDecodeOptions): string {
    if (!(this instanceof TextDecoder)) {
      throw new ERR_INVALID_THIS('TextDecoder');
    }
    validateObject(options, 'options', kValidateObjectAllowObjectsAndNull);

    const u0 = parseInput(input);
    const stream = Boolean(options?.stream);

    if (this.#encoding === 'windows-1252') {
      return decodeWindows1252(u0);
    }

    if (this.#encoding === 'utf-8') {
      const chunk = this.#chunk;
      const ignoreBom = this.#ignoreBOM || this.#bomSeen;
      if (!stream) {
        this.#bomSeen = false;
        if (!chunk) return decodeUTF8(u0, ignoreBom, this.#fatal);
      }

      let u = u0;
      if (u.length === 0 && stream) return '';
      let prefix: Uint8Array | undefined;
      if (chunk) {
        const merged = mergePrefixUtf8(u, chunk);
        if (u.length < 3) {
          u = merged;
        } else {
          prefix = merged;
          const add = prefix.length - chunk.length;
          if (add > 0) u = u.subarray(add);
        }
        this.#chunk = null;
      }

      if (stream) {
        const trail = unfinishedBytesUtf8(u, u.length);
        if (trail > 0) {
          this.#chunk = new FastBuffer(u.subarray(u.length - trail));
          if (!prefix && trail === u.length) return '';
          u = u.subarray(0, u.length - trail);
        }
      }

      try {
        const res = (prefix ? decodeUTF8(prefix, ignoreBom, this.#fatal) : '') +
          decodeUTF8(u, ignoreBom || Boolean(prefix), this.#fatal);
        if (stream) this.#bomSeen = true;
        return res;
      } catch (e) {
        this.#chunk = null;
        throw e;
      }
    }

    // utf-16le / utf-16be
    const bigEndian = this.#encoding === 'utf-16be';
    let bytes = u0;
    if (this.#chunk) {
      const combined = new Uint8Array(this.#chunk.length + bytes.length);
      combined.set(this.#chunk);
      combined.set(bytes, this.#chunk.length);
      bytes = combined;
      this.#chunk = null;
    }

    if (stream) {
      let hold = bytes.length % 2;
      const evenLen = bytes.length - hold;
      if (evenLen >= 2) {
        const lastIdx = evenLen - 2;
        const lastUnit = bigEndian
          ? (bytes[lastIdx] << 8) | bytes[lastIdx + 1]
          : bytes[lastIdx] | (bytes[lastIdx + 1] << 8);
        if (lastUnit >= 0xd800 && lastUnit <= 0xdbff) {
          hold += 2;
        }
      }
      if (hold > 0) {
        this.#chunk = new Uint8Array(bytes.subarray(bytes.length - hold));
        bytes = bytes.subarray(0, bytes.length - hold);
      }
    }

    const ignoreBom = this.#ignoreBOM || this.#bomSeen;
    try {
      const res = decodeUTF16(bytes, bigEndian, ignoreBom, this.#fatal, this.#encoding);
      if (stream) {
        if (bytes.length >= 2) this.#bomSeen = true;
      } else {
        this.#bomSeen = false;
      }
      return res;
    } catch (e) {
      this.#chunk = null;
      throw e;
    }
  }

  [inspect](depth: number, opts: Record<string, unknown>): unknown {
    if (typeof depth === 'number' && depth < 0) return this;
    const constructor = getConstructorOf(this) || TextDecoder;
    const obj: Record<string, unknown> = Object.create({ constructor });
    obj.encoding = this.encoding;
    obj.fatal = this.fatal;
    obj.ignoreBOM = this.ignoreBOM;
    lazyInspect ??= (require('node:internal/util/inspect') as { inspect: InspectFn }).inspect;
    return `${constructor.name} ${lazyInspect(obj, opts)}`;
  }
}

const tdDescriptors = ObjectGetOwnPropertyDescriptors(TextDecoder.prototype);
const descValues = ObjectValues(tdDescriptors);
for (let i = 0; i < descValues.length; i++) {
  ObjectSetPrototypeOf(descValues[i], null);
}
ObjectDefineProperties(TextDecoder.prototype, {
  decode: kEnumerableProperty,
  encoding: kEnumerableProperty,
  fatal: kEnumerableProperty,
  ignoreBOM: kEnumerableProperty,
  [SymbolToStringTag]: { __proto__: null, configurable: true, value: 'TextDecoder' },
});

let utf8Decoder: TextDecoder | undefined;
function getUtf8Decoder(): TextDecoder {
  utf8Decoder ??= new TextDecoder();
  return utf8Decoder;
}

export {
  getEncodingFromLabel,
  getUtf8Decoder,
  TextDecoder,
  TextEncoder,
};
