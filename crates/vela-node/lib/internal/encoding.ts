// Ported from Node.js v26.12.1, lib/internal/encoding.js
// (MIT: see crates/vela-node/LICENSE).

import { decodeUtf8, encodeUtf8, isUtf8, stringLengthUtf8, write } from 'vela:node/buffer';
import { nativeError, utf8Slice } from 'vela:node/buffer_binding';
import { decodeAll, decodeChunk, decodeSingleByte, openDecoder } from 'vela:node/encoding';
import { FastBuffer } from 'node:internal/buffer';
import { codes } from 'node:internal/errors';
import {
  encodingsMap,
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
  TypedArrayPrototypeGetLength,
  TypedArrayPrototypeGetBuffer,
  TypedArrayPrototypeGetByteOffset,
  StringPrototypeSlice,
  StringPrototypeToLowerCase,
  SymbolToStringTag,
  Uint8Array,
  ObjectCreate,
  Symbol,
  TypeError,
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

// The labels of the Encoding Standard, as Node's table has them.
const encodings: Map<string, string> = new SafeMap([
  ['unicode-1-1-utf-8', 'utf-8'],
  ['unicode11utf8', 'utf-8'],
  ['unicode20utf8', 'utf-8'],
  ['utf8', 'utf-8'],
  ['utf-8', 'utf-8'],
  ['x-unicode20utf8', 'utf-8'],
  ['866', 'ibm866'],
  ['cp866', 'ibm866'],
  ['csibm866', 'ibm866'],
  ['ibm866', 'ibm866'],
  ['csisolatin2', 'iso-8859-2'],
  ['iso-8859-2', 'iso-8859-2'],
  ['iso-ir-101', 'iso-8859-2'],
  ['iso8859-2', 'iso-8859-2'],
  ['iso88592', 'iso-8859-2'],
  ['iso_8859-2', 'iso-8859-2'],
  ['iso_8859-2:1987', 'iso-8859-2'],
  ['l2', 'iso-8859-2'],
  ['latin2', 'iso-8859-2'],
  ['csisolatin3', 'iso-8859-3'],
  ['iso-8859-3', 'iso-8859-3'],
  ['iso-ir-109', 'iso-8859-3'],
  ['iso8859-3', 'iso-8859-3'],
  ['iso88593', 'iso-8859-3'],
  ['iso_8859-3', 'iso-8859-3'],
  ['iso_8859-3:1988', 'iso-8859-3'],
  ['l3', 'iso-8859-3'],
  ['latin3', 'iso-8859-3'],
  ['csisolatin4', 'iso-8859-4'],
  ['iso-8859-4', 'iso-8859-4'],
  ['iso-ir-110', 'iso-8859-4'],
  ['iso8859-4', 'iso-8859-4'],
  ['iso88594', 'iso-8859-4'],
  ['iso_8859-4', 'iso-8859-4'],
  ['iso_8859-4:1988', 'iso-8859-4'],
  ['l4', 'iso-8859-4'],
  ['latin4', 'iso-8859-4'],
  ['csisolatincyrillic', 'iso-8859-5'],
  ['cyrillic', 'iso-8859-5'],
  ['iso-8859-5', 'iso-8859-5'],
  ['iso-ir-144', 'iso-8859-5'],
  ['iso8859-5', 'iso-8859-5'],
  ['iso88595', 'iso-8859-5'],
  ['iso_8859-5', 'iso-8859-5'],
  ['iso_8859-5:1988', 'iso-8859-5'],
  ['arabic', 'iso-8859-6'],
  ['asmo-708', 'iso-8859-6'],
  ['csiso88596e', 'iso-8859-6'],
  ['csiso88596i', 'iso-8859-6'],
  ['csisolatinarabic', 'iso-8859-6'],
  ['ecma-114', 'iso-8859-6'],
  ['iso-8859-6', 'iso-8859-6'],
  ['iso-8859-6-e', 'iso-8859-6'],
  ['iso-8859-6-i', 'iso-8859-6'],
  ['iso-ir-127', 'iso-8859-6'],
  ['iso8859-6', 'iso-8859-6'],
  ['iso88596', 'iso-8859-6'],
  ['iso_8859-6', 'iso-8859-6'],
  ['iso_8859-6:1987', 'iso-8859-6'],
  ['csisolatingreek', 'iso-8859-7'],
  ['ecma-118', 'iso-8859-7'],
  ['elot_928', 'iso-8859-7'],
  ['greek', 'iso-8859-7'],
  ['greek8', 'iso-8859-7'],
  ['iso-8859-7', 'iso-8859-7'],
  ['iso-ir-126', 'iso-8859-7'],
  ['iso8859-7', 'iso-8859-7'],
  ['iso88597', 'iso-8859-7'],
  ['iso_8859-7', 'iso-8859-7'],
  ['iso_8859-7:1987', 'iso-8859-7'],
  ['sun_eu_greek', 'iso-8859-7'],
  ['csiso88598e', 'iso-8859-8'],
  ['csisolatinhebrew', 'iso-8859-8'],
  ['hebrew', 'iso-8859-8'],
  ['iso-8859-8', 'iso-8859-8'],
  ['iso-8859-8-e', 'iso-8859-8'],
  ['iso-ir-138', 'iso-8859-8'],
  ['iso8859-8', 'iso-8859-8'],
  ['iso88598', 'iso-8859-8'],
  ['iso_8859-8', 'iso-8859-8'],
  ['iso_8859-8:1988', 'iso-8859-8'],
  ['visual', 'iso-8859-8'],
  ['csiso88598i', 'iso-8859-8-i'],
  ['iso-8859-8-i', 'iso-8859-8-i'],
  ['logical', 'iso-8859-8-i'],
  ['csisolatin6', 'iso-8859-10'],
  ['iso-8859-10', 'iso-8859-10'],
  ['iso-ir-157', 'iso-8859-10'],
  ['iso8859-10', 'iso-8859-10'],
  ['iso885910', 'iso-8859-10'],
  ['l6', 'iso-8859-10'],
  ['latin6', 'iso-8859-10'],
  ['iso-8859-13', 'iso-8859-13'],
  ['iso8859-13', 'iso-8859-13'],
  ['iso885913', 'iso-8859-13'],
  ['iso-8859-14', 'iso-8859-14'],
  ['iso8859-14', 'iso-8859-14'],
  ['iso885914', 'iso-8859-14'],
  ['csisolatin9', 'iso-8859-15'],
  ['iso-8859-15', 'iso-8859-15'],
  ['iso8859-15', 'iso-8859-15'],
  ['iso885915', 'iso-8859-15'],
  ['iso_8859-15', 'iso-8859-15'],
  ['l9', 'iso-8859-15'],
  ['iso-8859-16', 'iso-8859-16'],
  ['cskoi8r', 'koi8-r'],
  ['koi', 'koi8-r'],
  ['koi8', 'koi8-r'],
  ['koi8-r', 'koi8-r'],
  ['koi8_r', 'koi8-r'],
  ['koi8-ru', 'koi8-u'],
  ['koi8-u', 'koi8-u'],
  ['csmacintosh', 'macintosh'],
  ['mac', 'macintosh'],
  ['macintosh', 'macintosh'],
  ['x-mac-roman', 'macintosh'],
  ['dos-874', 'windows-874'],
  ['iso-8859-11', 'windows-874'],
  ['iso8859-11', 'windows-874'],
  ['iso885911', 'windows-874'],
  ['tis-620', 'windows-874'],
  ['windows-874', 'windows-874'],
  ['cp1250', 'windows-1250'],
  ['windows-1250', 'windows-1250'],
  ['x-cp1250', 'windows-1250'],
  ['cp1251', 'windows-1251'],
  ['windows-1251', 'windows-1251'],
  ['x-cp1251', 'windows-1251'],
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
  ['cp1253', 'windows-1253'],
  ['windows-1253', 'windows-1253'],
  ['x-cp1253', 'windows-1253'],
  ['cp1254', 'windows-1254'],
  ['csisolatin5', 'windows-1254'],
  ['iso-8859-9', 'windows-1254'],
  ['iso-ir-148', 'windows-1254'],
  ['iso8859-9', 'windows-1254'],
  ['iso88599', 'windows-1254'],
  ['iso_8859-9', 'windows-1254'],
  ['iso_8859-9:1989', 'windows-1254'],
  ['l5', 'windows-1254'],
  ['latin5', 'windows-1254'],
  ['windows-1254', 'windows-1254'],
  ['x-cp1254', 'windows-1254'],
  ['cp1255', 'windows-1255'],
  ['windows-1255', 'windows-1255'],
  ['x-cp1255', 'windows-1255'],
  ['cp1256', 'windows-1256'],
  ['windows-1256', 'windows-1256'],
  ['x-cp1256', 'windows-1256'],
  ['cp1257', 'windows-1257'],
  ['windows-1257', 'windows-1257'],
  ['x-cp1257', 'windows-1257'],
  ['cp1258', 'windows-1258'],
  ['windows-1258', 'windows-1258'],
  ['x-cp1258', 'windows-1258'],
  ['x-mac-cyrillic', 'x-mac-cyrillic'],
  ['x-mac-ukrainian', 'x-mac-cyrillic'],
  ['chinese', 'gbk'],
  ['csgb2312', 'gbk'],
  ['csiso58gb231280', 'gbk'],
  ['gb2312', 'gbk'],
  ['gb_2312', 'gbk'],
  ['gb_2312-80', 'gbk'],
  ['gbk', 'gbk'],
  ['iso-ir-58', 'gbk'],
  ['x-gbk', 'gbk'],
  ['gb18030', 'gb18030'],
  ['big5', 'big5'],
  ['big5-hkscs', 'big5'],
  ['cn-big5', 'big5'],
  ['csbig5', 'big5'],
  ['x-x-big5', 'big5'],
  ['cseucpkdfmtjapanese', 'euc-jp'],
  ['euc-jp', 'euc-jp'],
  ['x-euc-jp', 'euc-jp'],
  ['csiso2022jp', 'iso-2022-jp'],
  ['iso-2022-jp', 'iso-2022-jp'],
  ['csshiftjis', 'shift_jis'],
  ['ms932', 'shift_jis'],
  ['ms_kanji', 'shift_jis'],
  ['shift-jis', 'shift_jis'],
  ['shift_jis', 'shift_jis'],
  ['sjis', 'shift_jis'],
  ['windows-31j', 'shift_jis'],
  ['x-sjis', 'shift_jis'],
  ['cseuckr', 'euc-kr'],
  ['csksc56011987', 'euc-kr'],
  ['euc-kr', 'euc-kr'],
  ['iso-ir-149', 'euc-kr'],
  ['korean', 'euc-kr'],
  ['ks_c_5601-1987', 'euc-kr'],
  ['ks_c_5601-1989', 'euc-kr'],
  ['ksc5601', 'euc-kr'],
  ['ksc_5601', 'euc-kr'],
  ['windows-949', 'euc-kr'],
  ['csiso2022kr', 'replacement'],
  ['hz-gb-2312', 'replacement'],
  ['iso-2022-cn', 'replacement'],
  ['iso-2022-cn-ext', 'replacement'],
  ['iso-2022-kr', 'replacement'],
  ['replacement', 'replacement'],
  ['unicodefffe', 'utf-16be'],
  ['utf-16be', 'utf-16be'],
  ['csunicode', 'utf-16le'],
  ['iso-10646-ucs-2', 'utf-16le'],
  ['ucs-2', 'utf-16le'],
  ['unicode', 'utf-16le'],
  ['unicodefeff', 'utf-16le'],
  ['utf-16le', 'utf-16le'],
  ['utf-16', 'utf-16le'],
  ['x-user-defined', 'x-user-defined'],
]);

// The host's numbers (src/encoding.rs). `SingleByte`: the order of the tables that
// tools/encoding-tables.cjs writes.
const SingleByte: Map<string, number> = new SafeMap([
  ['ibm866', 0], ['iso-8859-2', 1], ['iso-8859-3', 2], ['iso-8859-4', 3], ['iso-8859-5', 4],
  ['iso-8859-6', 5], ['iso-8859-7', 6], ['iso-8859-8', 7], ['iso-8859-8-i', 7], ['iso-8859-10', 8],
  ['iso-8859-13', 9], ['iso-8859-14', 10], ['iso-8859-15', 11], ['iso-8859-16', 12], ['koi8-r', 13],
  ['koi8-u', 14], ['macintosh', 15], ['windows-874', 16], ['windows-1250', 17], ['windows-1251', 18],
  ['windows-1252', 19], ['windows-1253', 20], ['windows-1254', 21], ['windows-1255', 22],
  ['windows-1256', 23], ['windows-1257', 24], ['windows-1258', 25], ['x-mac-cyrillic', 26],
  ['x-user-defined', 27],
]);

// The other encodings but UTF-8; GBK's decoder is gb18030's.
const Legacy: Map<string, number> = new SafeMap([
  ['gbk', 0], ['gb18030', 0], ['big5', 1], ['euc-jp', 2], ['iso-2022-jp', 3], ['shift_jis', 4],
  ['euc-kr', 5], ['utf-16le', 6], ['utf-16be', 7],
]);

// Node makes one fatal decoder for `iso-8859-8` and `iso-8859-8-i`, whose error names the
// encoding that asked for it first.
let fatalHebrew: string | undefined;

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

/** Node's converters throw this in C++. */
function invalidData(encoding: string): Error {
  return nativeError(TypeError, 'ERR_ENCODING_INVALID_ENCODED_DATA',
                     `The encoded data was not valid for encoding ${encoding}`);
}

function decodeUTF8(bytes: Uint8Array, ignoreBom: boolean, fatal: boolean): string {
  const len = bytes.length;
  let i = 0;
  if (!ignoreBom && len >= 3 && bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf) {
    i = 3;
  }
  if (fatal && !isUtf8(bytes)) throw invalidData('utf-8');
  return utf8Slice(bytes, i, len);
}

type InspectFn = (obj: unknown, opts?: Record<string, unknown>) => string;
let lazyInspect: InspectFn | undefined;

class TextEncoder {
  #encoding = 'utf-8';

  get encoding(): string {
    return this.#encoding;
  }

  #encode(input: string): Uint8Array {
    return encodeUtf8(`${input}`);
  }

  encode(input = ''): Uint8Array {
    return this.#encode(input);
  }

  encodeInto(src: string, dest: Uint8Array): { read: number; written: number } {
    validateString(src, 'src');
    if (!dest || !isUint8Array(dest)) {
      throw new ERR_INVALID_ARG_TYPE('dest', 'Uint8Array', dest);
    }
    const written = write(dest, src, 0, TypedArrayPrototypeGetLength(dest), encodingsMap.utf8);
    // Buffer.write always stops at a complete code point.
    const bytes = new Uint8Array(TypedArrayPrototypeGetBuffer(dest), TypedArrayPrototypeGetByteOffset(dest), written);
    const read = stringLengthUtf8(bytes);
    return { read, written };
  }

  [inspect](depth: number, opts: Record<string, unknown>): unknown {
    if (typeof depth === 'number' && depth < 0) return this;
    const ctor = getConstructorOf(this);
    const obj: Record<string, unknown> = ObjectCreate({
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
  __proto__?: null;
  fatal?: boolean;
  ignoreBOM?: boolean;
}

interface TextDecodeOptions {
  stream?: boolean;
}

let validateDecoder: (obj: unknown) => void;
const kFlags = Symbol('flags');
const kHandle = Symbol('handle');

class TextDecoder {
  #encoding: string;
  #flags: number;
  #fatal: boolean;
  #ignoreBOM: boolean;
  #bomSeen = false;
  #chunk: Uint8Array | null = null;
  // Which decoder, if not UTF-8's: a number of `SingleByte` or of `Legacy`, else -1.
  #singleByte = -1;
  #legacy = -1;
  // The host's decoder of the stream under way, or 0.
  #stream = 0;

  static {
    validateDecoder = (obj) => {
      if (typeof obj !== 'object' || obj === null || !(#flags in obj)) {
        throw new ERR_INVALID_THIS('TextDecoder');
      }
    };
  }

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

    if (enc !== 'utf-8') {
      const table = SingleByte.get(enc);
      if (table !== undefined) {
        this.#singleByte = table;
        if (this.#fatal && table === 7) fatalHebrew ??= enc;
      } else {
        const legacy = Legacy.get(enc);
        // `replacement`: a label of the standard with no decoder.
        if (legacy === undefined) throw new ERR_ENCODING_NOT_SUPPORTED(enc);
        this.#legacy = legacy;
      }
    }
  }

  get encoding(): string {
    validateDecoder(this);
    return this.#encoding;
  }

  get fatal(): boolean {
    validateDecoder(this);
    return (this.#flags & CONVERTER_FLAGS_FATAL) === CONVERTER_FLAGS_FATAL;
  }

  get ignoreBOM(): boolean {
    validateDecoder(this);
    return (this.#flags & CONVERTER_FLAGS_IGNORE_BOM) === CONVERTER_FLAGS_IGNORE_BOM;
  }

  decode(input: unknown = empty, options: TextDecodeOptions | null = kEmptyObject as TextDecodeOptions): string {
    validateDecoder(this);
    // Most often: all the bytes at once, and no options.
    if (options === kEmptyObject && this.#encoding === 'utf-8' && !this.#chunk) {
      const text = decodeUtf8(input, this.#ignoreBOM || this.#bomSeen, this.#fatal);
      if (text !== undefined) {
        this.#bomSeen = false;
        return text;
      }
    }
    validateObject(options, 'options', kValidateObjectAllowObjectsAndNull);

    // A single byte is a character: nothing is kept, and there is no byte order mark.
    if (this.#singleByte >= 0) return this.#decodeSingleByte(parseInput(input));

    const stream = Boolean(options?.stream);
    // Node's C++ words this its own way where that gets the input first.
    if (!(this.#legacy < 0 && stream) && !isAnyArrayBuffer(input) && !isArrayBufferView(input)) {
      throw nativeError(TypeError, 'ERR_INVALID_ARG_TYPE',
                        `The "${this.#legacy < 0 ? 'list' : 'input'}" argument must be an instance of SharedArrayBuffer, ArrayBuffer or ArrayBufferView.`);
    }
    const u0 = parseInput(input);

    if (this.#legacy >= 0) return this.#decodeLegacy(u0, stream);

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

  #decodeSingleByte(bytes: Uint8Array): string {
    if (TypedArrayPrototypeGetLength(bytes) === 0) return '';
    const text = decodeSingleByte(this.#singleByte, bytes, this.#fatal);
    if (text === undefined) {
      const name = this.#singleByte === 7 ? fatalHebrew as string : this.#encoding;
      throw new ERR_ENCODING_INVALID_ENCODED_DATA(name, undefined);
    }
    return text;
  }

  #decodeLegacy(bytes: Uint8Array, stream: boolean): string {
    let handle = this.#stream;
    let text: string | undefined;
    if (handle === 0 && !stream) {
      text = decodeAll(this.#legacy, bytes, this.#fatal, this.#ignoreBOM);
    } else {
      if (handle === 0) handle = openDecoder(this.#legacy, this.#fatal, this.#ignoreBOM);
      // The host lets the decoder go as it ends the stream, whatever it gives.
      this.#stream = stream ? handle : 0;
      text = decodeChunk(handle, bytes, !stream);
    }
    if (text === undefined) {
      throw invalidData(this.#encoding);
    }
    return text;
  }

  [inspect](depth: number, opts: Record<string, unknown>): unknown {
    validateDecoder(this);
    const constructor = getConstructorOf(this) || TextDecoder;
    // Node returns `this`, of whose symbols `inspect` then says no more than this.
    if (typeof depth === 'number' && depth < 0) return `[${constructor.name}]`;
    const obj: Record<string, unknown> = ObjectCreate({ constructor });
    obj.encoding = this.encoding;
    obj.fatal = this.fatal;
    obj.ignoreBOM = this.ignoreBOM;
    if (opts.showHidden) {
      const hidden: Record<symbol, unknown> = obj;
      hidden[kFlags] = this.#flags;
      // Vela: Node's is ICU's converter, for the encodings that need one.
      hidden[kHandle] = undefined;
    }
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
