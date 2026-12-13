// Copyright Joyent, Inc. and other Node contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.
// Ported from Node.js v26.12.1, lib/string_decoder.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports, and the
// binding (`internalBinding('string_decoder')`), which is node:internal/vela/string_decoder_binding.

import { Buffer } from 'node:buffer';
import { codes } from 'node:internal/errors';
import { encodingsMap, normalizeEncoding } from 'node:internal/util';
import {
  kIncompleteCharactersStart,
  kIncompleteCharactersEnd,
  kMissingBytes,
  kBufferedBytes,
  kEncodingField,
  kSize,
  decode,
  flush,
} from 'node:internal/vela/string_decoder_binding';

const {
  ArrayBufferIsView,
  ObjectDefineProperties,
  TypedArrayPrototypeSubarray,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_THIS,
  ERR_UNKNOWN_ENCODING,
} = codes;

// A unique symbol keeps its type only in a binding that declares it.
const kNativeDecoder: unique symbol = primordials.Symbol('kNativeDecoder') as typeof kNativeDecoder;

/** What a view to decode may be, or a string (given back as it is). */
type Input = string | ArrayBufferView;

interface StringDecoder {
  encoding: string;
  [kNativeDecoder]: Buffer;
  write(buf: Input): string;
  end(buf?: Input): string;
  text(buf: Buffer, offset: number): string;
  readonly lastChar: Buffer;
  readonly lastNeed: number;
  readonly lastTotal: number;
}

interface StringDecoderConstructor {
  /** A plain function too: called without `new` it has no `this` and throws. */
  (this: StringDecoder, encoding?: string): void;
  new (encoding?: string): StringDecoder;
  prototype: StringDecoder;
}

/**
 * StringDecoder provides an interface for efficiently splitting a series of
 * buffers into a series of JS strings without breaking apart multibyte
 * characters.
 * @param {string} [encoding]
 */
// Vela: an anonymous function expression (named `StringDecoder` by its binding), typed as
// the constructor it is.
const StringDecoder: StringDecoderConstructor = function(this: StringDecoder, encoding?: string): void {
  const normalized = normalizeEncoding(encoding);
  if (normalized === undefined) {
    throw new ERR_UNKNOWN_ENCODING(encoding);
  }
  this.encoding = normalized;
  this[kNativeDecoder] = Buffer.alloc(kSize);
  this[kNativeDecoder][kEncodingField] = encodingsMap[this.encoding];
} as StringDecoderConstructor;

/**
 * Returns a decoded string, omitting any incomplete multi-bytes
 * characters at the end of the Buffer, or TypedArray, or DataView
 * @param {string | Buffer | TypedArray | DataView} buf
 * @returns {string}
 * @throws {TypeError} Throws when buf is not in one of supported types
 */
StringDecoder.prototype.write = function write(this: StringDecoder, buf: Input): string {
  if (typeof buf === 'string')
    return buf;
  if (!ArrayBufferIsView(buf))
    throw new ERR_INVALID_ARG_TYPE('buf',
                                   ['Buffer', 'TypedArray', 'DataView'],
                                   buf);
  if (!this[kNativeDecoder]) {
    throw new ERR_INVALID_THIS('StringDecoder');
  }
  return decode(this[kNativeDecoder], buf);
};

/**
 * Returns any remaining input stored in the internal buffer as a string.
 * After end() is called, the stringDecoder object can be reused for new
 * input.
 * @param {string | Buffer | TypedArray | DataView} [buf]
 * @returns {string}
 */
StringDecoder.prototype.end = function end(this: StringDecoder, buf?: Input): string {
  const ret = buf === undefined ? '' : this.write(buf);
  if (this[kNativeDecoder][kBufferedBytes] > 0)
    return ret + flush(this[kNativeDecoder]);
  return ret;
};

/* Everything below this line is undocumented legacy stuff. */
/**
 *
 * @param {string | Buffer | TypedArray | DataView} buf
 * @param {number} offset
 * @returns {string}
 */
StringDecoder.prototype.text = function text(this: StringDecoder, buf: Buffer, offset: number): string {
  this[kNativeDecoder][kMissingBytes] = 0;
  this[kNativeDecoder][kBufferedBytes] = 0;
  return this.write(buf.slice(offset));
};

ObjectDefineProperties(StringDecoder.prototype, {
  lastChar: {
    __proto__: null,
    configurable: true,
    enumerable: true,
    get(this: StringDecoder): Uint8Array {
      return TypedArrayPrototypeSubarray(this[kNativeDecoder],
                                         kIncompleteCharactersStart,
                                         kIncompleteCharactersEnd);
    },
  },
  lastNeed: {
    __proto__: null,
    configurable: true,
    enumerable: true,
    get(this: StringDecoder): number {
      return this[kNativeDecoder][kMissingBytes];
    },
  },
  lastTotal: {
    __proto__: null,
    configurable: true,
    enumerable: true,
    get(this: StringDecoder): number {
      return this[kNativeDecoder][kBufferedBytes] +
             this[kNativeDecoder][kMissingBytes];
    },
  },
});

export default { StringDecoder };
export { StringDecoder };
