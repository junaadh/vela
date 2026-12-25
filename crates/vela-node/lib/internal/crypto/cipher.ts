// Ported from Node.js v26.12.1, lib/internal/crypto/cipher.js but its RSA functions, which are in
// sig.ts, and src/crypto/crypto_cipher.cc (MIT: see crates/vela-node/LICENSE).

import type { Buffer } from 'node:buffer';
import { secretBytes } from 'node:internal/crypto/hash';
import { prepareSecretKey } from 'node:internal/crypto/keys';
import { opensslError } from 'node:internal/crypto/pkey';
import { getBytes, getStringOption, kHandle, ownedBuffer } from 'node:internal/crypto/util';
import { codes } from 'node:internal/errors';
import LazyTransform from 'node:internal/streams/lazy_transform';
import type { LazyTransform as LazyTransformInstance } from 'node:internal/streams/lazy_transform';
import type { TransformCallback, TransformOptions } from 'node:internal/streams/transform';
import { kEmptyObject, normalizeEncoding } from 'node:internal/util';
import { isArrayBufferView } from 'node:internal/util/types';
import {
  validateEncoding, validateObject, validateOneOf, validateString, validateUint32,
} from 'node:internal/validators';
import { StringDecoder } from 'node:string_decoder';
import {
  cipherCreate, cipherFinal, cipherFree, cipherSetAAD, cipherSetAuthTag, cipherSetAutoPadding, cipherUpdate,
  getCipherInfo as hostGetCipherInfo,
} from 'vela:node/crypto';

const {
  Error,
  FunctionPrototypeCall,
  NumberIsInteger,
  ObjectAssign,
  ObjectSetPrototypeOf,
  RangeError,
  SafeFinalizationRegistry,
  TypeError,
  Uint8Array,
} = primordials;

const {
  ERR_CRYPTO_INVALID_STATE,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_UNKNOWN_ENCODING,
} = codes;

type Data = string | ArrayBufferView;
type StringDecoderInstance = InstanceType<typeof StringDecoder>;

const kCtsModes = ['CS1', 'CS2', 'CS3'];
const kXtsStandards = ['GB', 'IEEE'];

// What the host says is wrong (`CipherError` in src/crypto_cipher.rs), and its options.
const kUnknownCipher = 1;
const kKeyLength = 2;
const kIv = 3;
const kTagLength = 4;
const kCtsMode = 5;
const kXtsStandard = 6;
const kState = 7;
const kTagNotSet = 8;
const kFinalLength = 9;
const kHasCtsMode = 1;
const kHasXtsStandard = 2;

function coded(error: Error, code: string): Error {
  return ObjectAssign(error, { code });
}

function invalidTagLength(length: number): Error {
  return coded(new TypeError(`Invalid authentication tag length: ${length}`), 'ERR_CRYPTO_INVALID_AUTH_TAG');
}

// Frees the host's cipher of a handle that was never finished.
const ciphers = new SafeFinalizationRegistry<number>(cipherFree);

/** Node's native `CipherBase`. */
class CipherBase {
  /** The host's cipher; 0 once it is finished. */
  #id: number;
  #authTag: Uint8Array | undefined;

  constructor(isEncrypt: boolean, cipher: string, key: unknown, iv: Uint8Array | null, authTagLength: number,
    ctsMode: string | undefined, xtsStandard: string | undefined) {
    const options = (ctsMode === undefined ? 0 : kHasCtsMode) | (xtsStandard === undefined ? 0 : kHasXtsStandard);
    const id = cipherCreate(cipher, secretBytes(key), iv ?? new Uint8Array(0), isEncrypt, authTagLength, options);
    switch (-id) {
      case kUnknownCipher:
        throw coded(new Error('Unknown cipher'), 'ERR_CRYPTO_UNKNOWN_CIPHER');
      case kKeyLength:
        throw coded(new RangeError('Invalid key length'), 'ERR_CRYPTO_INVALID_KEYLEN');
      case kIv:
        throw coded(new TypeError('Invalid initialization vector'), 'ERR_CRYPTO_INVALID_IV');
      case kTagLength:
        throw invalidTagLength(authTagLength);
      case kCtsMode:
      case kXtsStandard:
        throw coded(new Error(`${cipher} does not support the ${-id === kCtsMode ? 'ctsMode' : 'xtsStandard'} option`),
          'ERR_CRYPTO_UNSUPPORTED_OPERATION');
    }
    this.#id = id;
    ciphers.register(this, id, this);
  }

  update(data: unknown, encoding?: string): Buffer {
    const out = cipherUpdate(this.#id, getBytes(data, 'data', normalizeEncoding(encoding) ?? 'utf8'));
    if (out === undefined) throw new Error('Trying to add data in unsupported state');
    return ownedBuffer(out);
  }

  final(): Buffer {
    if (this.#id === 0) throw coded(new Error('Invalid state'), 'ERR_CRYPTO_INVALID_STATE');
    const { 0: error, 1: out, 2: tag } = cipherFinal(this.#id);
    ciphers.unregister(this);
    this.#id = 0;
    switch (error) {
      case 0:
        if (tag.length > 0) this.#authTag = tag;
        return ownedBuffer(out);
      case kTagNotSet:
        throw opensslError('1C800077', 'Provider routines', 'tag not set', 'ERR_OSSL_TAG_NOT_SET');
      case kFinalLength:
        throw opensslError('1C80006B', 'Provider routines', 'wrong final block length',
          'ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH');
      default:
        throw opensslError('1C800064', 'Provider routines', 'bad decrypt', 'ERR_OSSL_BAD_DECRYPT');
    }
  }

  setAutoPadding(autoPadding: boolean): boolean {
    return cipherSetAutoPadding(this.#id, autoPadding);
  }

  getAuthTag(): Buffer | undefined {
    return this.#authTag === undefined ? undefined : ownedBuffer(this.#authTag);
  }

  setAuthTag(tag: Uint8Array): boolean {
    const error = cipherSetAuthTag(this.#id, tag);
    if (error === kTagLength) throw invalidTagLength(tag.length);
    return error !== kState;
  }

  setAAD(aad: Uint8Array): boolean {
    return cipherSetAAD(this.#id, aad);
  }
}

export interface CipherOptions extends TransformOptions {
  authTagLength?: number;
  ctsMode?: string;
  xtsStandard?: string;
}

interface CipherInstance extends LazyTransformInstance {
  [kHandle]: CipherBase;
  _decoder: StringDecoderInstance | null;
  update(data: Data): Buffer;
  update(data: Data, inputEncoding?: string | null, outputEncoding?: string): Buffer | string;
  final(): Buffer;
  final(outputEncoding?: string): Buffer | string;
  setAutoPadding(autoPadding?: boolean): this;
  setAAD(buffer: unknown, options?: { plaintextLength?: number; encoding?: string }): this;
}

export interface CipherivInstance extends CipherInstance {
  getAuthTag(): Buffer;
}

export interface DecipherivInstance extends CipherInstance {
  setAuthTag(buffer: unknown, encoding?: string): this;
}

interface CipherConstructor<T> {
  new (cipher: string, key: unknown, iv: unknown, options?: CipherOptions): T;
  (this: unknown, cipher: string, key: unknown, iv: unknown, options?: CipherOptions): T;
  readonly prototype: T;
}

function getDecoder(decoder: StringDecoderInstance | null, encoding: string): StringDecoderInstance {
  const normalizedEncoding = normalizeEncoding(encoding);
  decoder ||= new StringDecoder(encoding);
  if (decoder.encoding !== normalizedEncoding) {
    if (normalizedEncoding === undefined) {
      throw new ERR_UNKNOWN_ENCODING(encoding);
    }
    throw new ERR_INVALID_ARG_VALUE(
      'outputEncoding',
      encoding,
      `cannot be changed from '${decoder.encoding}'`,
    );
  }
  return decoder;
}

function getUIntOption(options: { [name: string]: unknown } | null | undefined, key: string): number {
  let value;
  if (options && (value = options[key]) != null) {
    if ((value as number) >>> 0 !== value)
      throw new ERR_INVALID_ARG_VALUE(`options.${key}`, value);
    // Coerce -0 to +0.
    return value + 0;
  }
  return -1;
}

function createCipherWithIV(self: CipherInstance, cipher: string, key: unknown, options: CipherOptions | undefined,
  isEncrypt: boolean, iv: unknown): void {
  validateString(cipher, 'cipher');
  const encoding = getStringOption(options, 'encoding');
  key = prepareSecretKey(key, encoding);
  const ivBytes = iv === null ? null : getBytes(iv, 'iv');
  let authTagLength = -1;
  let ctsMode: string | undefined;
  let xtsStandard: string | undefined;
  if (options != null) {
    authTagLength = getUIntOption(options as { [name: string]: unknown }, 'authTagLength');
    ctsMode = getStringOption(options, 'ctsMode') ?? undefined;
    xtsStandard = getStringOption(options, 'xtsStandard') ?? undefined;
    if (ctsMode !== undefined)
      validateOneOf(ctsMode, 'options.ctsMode', kCtsModes);
    if (xtsStandard !== undefined)
      validateOneOf(xtsStandard, 'options.xtsStandard', kXtsStandards);
  }

  self[kHandle] = new CipherBase(isEncrypt, cipher, key, ivBytes, authTagLength, ctsMode, xtsStandard);
  self._decoder = null;

  FunctionPrototypeCall(LazyTransform, self, options);
}

// The Cipheriv class is part of the legacy Node.js crypto API. It exposes
// a stream-based encryption/decryption model. For backwards compatibility
// the Cipheriv class is defined using the legacy function syntax rather than
// ES6 classes.

export const Cipheriv = function Cipheriv(this: unknown, cipher: string, key: unknown, iv: unknown,
  options?: CipherOptions) {
  if (!(this instanceof (Cipheriv as CipherConstructor<CipherivInstance>)))
    return new (Cipheriv as CipherConstructor<CipherivInstance>)(cipher, key, iv, options);

  createCipherWithIV(this, cipher, key, options, true, iv);
} as CipherConstructor<CipherivInstance>;

// The Decipheriv class is part of the legacy Node.js crypto API, as Cipheriv.
export const Decipheriv = function Decipheriv(this: unknown, cipher: string, key: unknown, iv: unknown,
  options?: CipherOptions) {
  if (!(this instanceof (Decipheriv as CipherConstructor<DecipherivInstance>)))
    return new (Decipheriv as CipherConstructor<DecipherivInstance>)(cipher, key, iv, options);

  createCipherWithIV(this, cipher, key, options, false, iv);
} as CipherConstructor<DecipherivInstance>;

function _transform(this: CipherInstance, chunk: unknown, encoding: string, callback: TransformCallback): void {
  this.push(this[kHandle].update(chunk, encoding));
  callback();
}

function _flush(this: CipherInstance, callback: TransformCallback): void {
  try {
    this.push(this[kHandle].final());
  } catch (e) {
    callback(e as Error);
    return;
  }
  callback();
}

function update(this: CipherInstance, data: Data, inputEncoding?: string | null,
  outputEncoding?: string): Buffer | string {
  if (typeof data === 'string') {
    validateEncoding(data, inputEncoding);
  } else if (!isArrayBufferView(data)) {
    throw new ERR_INVALID_ARG_TYPE(
      'data', ['string', 'Buffer', 'TypedArray', 'DataView'], data);
  }

  const ret = this[kHandle].update(data, inputEncoding ?? undefined);

  if (outputEncoding && outputEncoding !== 'buffer') {
    this._decoder = getDecoder(this._decoder, outputEncoding);
    return this._decoder.write(ret);
  }

  return ret;
}

function final(this: CipherInstance, outputEncoding?: string): Buffer | string {
  const ret = this[kHandle].final();

  if (outputEncoding && outputEncoding !== 'buffer') {
    this._decoder = getDecoder(this._decoder, outputEncoding);
    return this._decoder.end(ret);
  }

  return ret;
}

function setAutoPadding(this: CipherInstance, ap?: boolean): CipherInstance {
  // Without an argument it is false too, as `!!undefined` is in Node.
  if (!this[kHandle].setAutoPadding(!!ap))
    throw new ERR_CRYPTO_INVALID_STATE('setAutoPadding');
  return this;
}

function getAuthTag(this: CipherivInstance): Buffer {
  const ret = this[kHandle].getAuthTag();
  if (ret === undefined)
    throw new ERR_CRYPTO_INVALID_STATE('getAuthTag');
  return ret;
}

function setAuthTag(this: DecipherivInstance, tagbuf: unknown, encoding?: string): DecipherivInstance {
  if (!this[kHandle].setAuthTag(getBytes(tagbuf, 'buffer', encoding)))
    throw new ERR_CRYPTO_INVALID_STATE('setAuthTag');
  return this;
}

function setAAD(this: CipherInstance, aadbuf: unknown,
  options?: { plaintextLength?: number; encoding?: string }): CipherInstance {
  const encoding = getStringOption(options, 'encoding');
  // Only CCM reads the length, which the host does not have.
  getUIntOption(options, 'plaintextLength');
  if (!this[kHandle].setAAD(getBytes(aadbuf, 'aadbuf', encoding)))
    throw new ERR_CRYPTO_INVALID_STATE('setAAD');
  return this;
}

ObjectSetPrototypeOf(Cipheriv.prototype, LazyTransform.prototype);
ObjectSetPrototypeOf(Cipheriv, LazyTransform);
ObjectAssign(Cipheriv.prototype, { _transform, _flush, update, final, setAutoPadding, getAuthTag, setAAD });

ObjectSetPrototypeOf(Decipheriv.prototype, LazyTransform.prototype);
ObjectSetPrototypeOf(Decipheriv, LazyTransform);
ObjectAssign(Decipheriv.prototype, { _transform, _flush, update, final, setAutoPadding, setAuthTag, setAAD });

export function createCipheriv(cipher: string, key: unknown, iv: unknown, options?: CipherOptions): CipherivInstance {
  return new Cipheriv(cipher, key, iv, options);
}

export function createDecipheriv(cipher: string, key: unknown, iv: unknown,
  options?: CipherOptions): DecipherivInstance {
  return new Decipheriv(cipher, key, iv, options);
}

export interface CipherInfo {
  mode: string;
  name: string;
  nid: number;
  keyLength: number;
  blockSize: number | undefined;
  ivLength: number | undefined;
}

function lookUp(name: string, nid: number, keyLength: number | undefined,
  ivLength: number | undefined): CipherInfo | undefined {
  const found = hostGetCipherInfo(name, nid);
  if (found === undefined) return undefined;
  const { 0: mode, 1: canonical, 2: number, 3: itsKey, 4: blockSize, 5: itsIv } = found;
  if (keyLength !== undefined && keyLength !== itsKey) return undefined;
  // For GCM modes, any IV length is accepted.
  if (ivLength !== undefined && mode !== 'gcm' && ivLength !== itsIv) return undefined;
  return {
    __proto__: null,
    mode,
    name: canonical,
    nid: number,
    keyLength: itsKey,
    // Stream ciphers do not have a meaningful block size.
    blockSize: mode === 'stream' ? undefined : blockSize,
    // Ciphers that do not use an IV do not have one.
    ivLength: (ivLength ?? itsIv) || undefined,
  } as CipherInfo;
}

const kMinNid = 1;
const kMaxNid = 2_147_483_647;
export function getCipherInfo(nameOrNid: string | number,
  options: { keyLength?: number; ivLength?: number } = kEmptyObject): CipherInfo | undefined {
  validateObject(options, 'options');
  let { keyLength, ivLength } = options;
  if (keyLength !== undefined) {
    validateUint32(keyLength, 'options.keyLength');
    // Coerce -0 to +0.
    keyLength += 0;
  }
  if (ivLength !== undefined) {
    validateUint32(ivLength, 'options.ivLength');
    // Coerce -0 to +0.
    ivLength += 0;
  }

  if (typeof nameOrNid === 'string') {
    if (nameOrNid.length === 0) return undefined;
    return lookUp(nameOrNid, 0, keyLength, ivLength);
  } else if (typeof nameOrNid === 'number') {
    if (!NumberIsInteger(nameOrNid) || nameOrNid < kMinNid || nameOrNid > kMaxNid) {
      return undefined;
    }
    return lookUp('', nameOrNid, keyLength, ivLength);
  }

  throw new ERR_INVALID_ARG_TYPE(
    'nameOrNid',
    ['string', 'number'],
    nameOrNid);
}
