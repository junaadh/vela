// Ported from Node.js v26.12.1, lib/crypto.js and lib/internal/crypto/*
// (MIT: see crates/vela-node/LICENSE). `node:crypto` re-exports this module.
// The host binding is called from here.

import { Buffer, kMaxLength } from 'node:buffer';
import { Transform } from 'node:stream';
import type {
  Transform as TransformInstance,
  TransformCallback,
  TransformOptions,
} from 'node:internal/streams/transform';
import { codes } from 'node:internal/errors';
import { validateBoolean, validateInt32, validateNumber, validateObject, validateUint32 } from 'node:internal/validators';
import { generatePrime, generatePrimeSync, checkPrime, checkPrimeSync } from 'node:internal/crypto/random';
import { createMac, getMacs } from 'node:internal/crypto/provider_mac';
export { createMac, getMacs };
import { deprecate, lazyDOMException } from 'node:internal/util';
import {
  isAnyArrayBuffer,
  isArrayBufferView,
  isDataView,
  isFloat16Array,
  isFloat32Array,
  isFloat64Array,
  isSharedArrayBuffer,
  isTypedArray,
} from 'node:internal/util/types';
import { QuotaExceededError } from 'node:internal/per_context/domexception';
import {
  getHashes as hostGetHashes,
  getCiphers as hostGetCiphers,
  getCipherInfo as hostGetCipherInfo,
  hash as hostHash,
  hmac as hostHmac,
  cipherCreate as hostCipherCreate,
  cipherUpdate as hostCipherUpdate,
  cipherFinal as hostCipherFinal,
  cipherSetAutoPadding as hostCipherSetAutoPadding,
  cipherSetAAD as hostCipherSetAAD,
  cipherSetAuthTag as hostCipherSetAuthTag,
  cipherGetAuthTag as hostCipherGetAuthTag,
  randomBytes as hostRandomBytes,
  randomUUID as hostRandomUUID,
  timingSafeEqual as hostTimingSafeEqual,
  pbkdf2Sync as hostPbkdf2Sync,
  pbkdf2Async as hostPbkdf2Async,
  hkdfSync as hostHkdfSync,
  hkdfAsync as hostHkdfAsync,
} from 'vela:node/crypto';
import { kHandle } from 'node:internal/crypto/util';

const {
  ArrayBufferIsView,
  ArrayBufferPrototypeGetByteLength,
  ArrayBufferPrototypeGetResizable,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  DateNow,
  DataViewPrototypeGetBuffer,
  DataViewPrototypeGetByteLength,
  DataViewPrototypeGetByteOffset,
  Error,
  MathMin,
  NumberIsNaN,
  NumberIsSafeInteger,
  NumberPrototypeToString,
  ObjectDefineProperty,
  ObjectFreeze,
  ObjectSetPrototypeOf,
  RangeError,
  StringPrototypePadStart,
  StringPrototypeSlice,
  TypeError,
  TypedArrayPrototypeGetBuffer,
  TypedArrayPrototypeGetByteLength,
  TypedArrayPrototypeGetByteOffset,
  TypedArrayPrototypeGetLength,
  TypedArrayPrototypeGetSymbolToStringTag,
  Uint8Array,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_THIS,
  ERR_OUT_OF_RANGE,
} = codes;

export type BinaryLike = string | ArrayBufferView | ArrayBuffer;

interface CodedError extends Error {
  code?: string;
}

function makeCryptoError(
  Ctor: typeof Error | typeof RangeError | typeof TypeError,
  code: string,
  message: string,
): CodedError {
  const err = new Ctor(message) as CodedError;
  err.code = code;
  return err;
}

function toBuffer(data: unknown, name: string, inputEncoding?: string): Buffer {
  if (isKeyObject(data)) {
    const { data: bytes } = getKeyObjectHandle(data);
    return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  }
  if (typeof data === 'string') {
    return Buffer.from(data, inputEncoding ?? 'utf8');
  }
  if (Buffer.isBuffer(data)) {
    return data;
  }
  if (isArrayBufferView(data)) {
    return Buffer.from(data.buffer, data.byteOffset, data.byteLength);
  }
  if (isAnyArrayBuffer(data)) {
    return Buffer.from(data);
  }
  throw new ERR_INVALID_ARG_TYPE(
    name,
    ['string', 'Buffer', 'TypedArray', 'DataView', 'ArrayBuffer'],
    data,
  );
}

const EMPTY_U8 = new Uint8Array(0);

function bufToBytes(buf: Buffer | Uint8Array): Uint8Array {
  return buf;
}

function bytesToBuffer(bytes: Uint8Array): Buffer {
  return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

function encodeDigest(buf: Buffer, outputEncoding?: string): Buffer | string {
  if (outputEncoding === undefined || outputEncoding === 'buffer') {
    return buf;
  }
  return buf.toString(outputEncoding);
}

export interface HashOptions extends TransformOptions {
  outputLength?: number;
}

export interface HashInstance extends TransformInstance {
  _algorithm: string;
  _chunks: Buffer[];
  _finalized: boolean;
  _outputLength?: number;
  [kHandle]: { update(data: Buffer): boolean };
  copy(options?: HashOptions): HashInstance;
  update(data: BinaryLike, inputEncoding?: string): this;
  digest(): Buffer;
  digest(encoding: string): string;
  digest(encoding?: string): Buffer | string;
}

export interface HashConstructor {
  new (algorithm: string, options?: HashOptions): HashInstance;
  (algorithm: string, options?: HashOptions): HashInstance;
  readonly prototype: HashInstance;
}

function hashDigestSize(algorithm: string): number | undefined {
  const name = algorithm.trim().toLowerCase().replace(/-/g, '');
  switch (name) {
    case 'md5':
    case 'shake128':
      return 16;
    case 'sha1':
    case 'sha-1':
      return 20;
    case 'sha224':
    case 'sha512224':
    case 'sha512/224':
    case 'sha3224':
      return 28;
    case 'sha256':
    case 'sha512256':
    case 'sha512/256':
    case 'sha3256':
    case 'shake256':
      return 32;
    case 'sha384':
    case 'sha3384':
      return 48;
    case 'sha512':
    case 'sha3512':
      return 64;
    default:
      return undefined;
  }
}

function isXofHash(algorithm: string): boolean {
  const name = algorithm.trim().toLowerCase().replace(/-/g, '');
  return name === 'shake128' || name === 'shake256';
}

let shakeLengthWarned = false;

function hashOutputLength(algorithm: string, options?: HashOptions): number | undefined {
  if (options === undefined || options === null || typeof options !== 'object') {
    return undefined;
  }
  const outputLength = options.outputLength;
  if (outputLength === undefined) {
    return undefined;
  }
  validateUint32(outputLength, 'options.outputLength');
  const length = outputLength + 0;
  if (!isXofHash(algorithm)) {
    const size = hashDigestSize(algorithm);
    if (size !== undefined && length !== size) {
      const error = new Error('error:0300009C:digital envelope routines::not XOF or invalid length') as CodedError;
      error.code = 'ERR_OSSL_EVP_NOT_XOF_OR_INVALID_LENGTH';
      throw error;
    }
  }
  return length;
}

const HashImpl: HashConstructor = function (
  this: HashInstance | undefined,
  algorithm: string,
  options?: HashOptions,
): HashInstance {
  if (!(this instanceof HashImpl)) {
    return new HashImpl(algorithm, options);
  }
  if (typeof algorithm !== 'string') {
    throw new ERR_INVALID_ARG_TYPE('algorithm', 'string', algorithm);
  }
  const outputLength = hashOutputLength(algorithm, options);
  if (outputLength === undefined && isXofHash(algorithm) && !shakeLengthWarned) {
    shakeLengthWarned = true;
    process.emitWarning(
      'Creating SHAKE128/256 digests without an explicit options.outputLength is deprecated.',
      'DeprecationWarning',
      'DEP0198',
    );
  }
  Transform.call(this, options);
  const [ok, errMsg] = hostHash(algorithm, EMPTY_U8, outputLength ?? -1);
  if (!ok) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_HASH_UNKNOWN', errMsg);
  }
  this._algorithm = algorithm;
  this._chunks = [];
  this._finalized = false;
  this._outputLength = outputLength;
  this[kHandle] = {
    // `copy` gives the hash chunks of its own.
    update: (data: Buffer): boolean => {
      ArrayPrototypePush(this._chunks, data);
      return true;
    },
  };
  return this;
} as HashConstructor;

ObjectSetPrototypeOf(HashImpl.prototype, Transform.prototype);
ObjectSetPrototypeOf(HashImpl, Transform);

HashImpl.prototype.copy = function copy(this: HashInstance, options?: HashOptions): HashInstance {
  if (this._finalized) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_HASH_FINALIZED', 'Digest already called');
  }
  const clone = new HashImpl(this._algorithm, options);
  clone._chunks = ArrayPrototypeSlice(this._chunks);
  return clone;
};

HashImpl.prototype.update = function update(
  this: HashInstance,
  data: BinaryLike,
  inputEncoding?: string,
): HashInstance {
  if (this._finalized) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_HASH_FINALIZED', 'Digest already called');
  }
  if (!this[kHandle].update(toBuffer(data, 'data', inputEncoding))) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_HASH_UPDATE_FAILED', 'Hash update failed');
  }
  return this;
};

HashImpl.prototype.digest = function digest(
  this: HashInstance,
  encoding?: string,
): Buffer | string {
  if (this._finalized) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_HASH_FINALIZED', 'Digest already called');
  }
  this._finalized = true;
  const combined = Buffer.concat(this._chunks);
  this._chunks = [];
  const [ok, errMsg, outBytes] = hostHash(this._algorithm, bufToBytes(combined), this._outputLength ?? -1);
  if (!ok) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_HASH_UNKNOWN', errMsg);
  }
  const result = bytesToBuffer(outBytes);
  return encodeDigest(result, encoding);
} as HashInstance['digest'];

HashImpl.prototype._transform = function _transform(
  this: HashInstance,
  chunk: unknown,
  encoding: string,
  callback: TransformCallback,
): void {
  try {
    this.update(chunk as BinaryLike, encoding);
    callback();
  } catch (err) {
    callback(err instanceof Error ? err : new Error(String(err)));
  }
};

HashImpl.prototype._flush = function _flush(this: HashInstance, callback: TransformCallback): void {
  try {
    this.push(this.digest());
    callback();
  } catch (err) {
    callback(err instanceof Error ? err : new Error(String(err)));
  }
};

export interface HmacInstance extends TransformInstance {
  _algorithm: string;
  _key: Buffer;
  _chunks: Buffer[];
  _finalized: boolean;
  update(data: BinaryLike, inputEncoding?: string): this;
  digest(): Buffer;
  digest(encoding: string): string;
  digest(encoding?: string): Buffer | string;
}

export interface HmacConstructor {
  new (algorithm: string, key: BinaryLike, options?: TransformOptions): HmacInstance;
  (algorithm: string, key: BinaryLike, options?: TransformOptions): HmacInstance;
  readonly prototype: HmacInstance;
}

const HmacImpl: HmacConstructor = function (
  this: HmacInstance | undefined,
  algorithm: string,
  key: BinaryLike,
  options?: TransformOptions,
): HmacInstance {
  if (!(this instanceof HmacImpl)) {
    return new HmacImpl(algorithm, key, options);
  }
  if (typeof algorithm !== 'string') {
    throw new ERR_INVALID_ARG_TYPE('hmac', 'string', algorithm);
  }
  Transform.call(this, options);
  const keyBuf = toBuffer(key, 'key');
  const [ok, errMsg] = hostHmac(algorithm, EMPTY_U8, EMPTY_U8);
  if (!ok) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_INVALID_DIGEST', errMsg);
  }
  this._algorithm = algorithm;
  this._key = keyBuf;
  this._chunks = [];
  this._finalized = false;
  return this;
} as HmacConstructor;

ObjectSetPrototypeOf(HmacImpl.prototype, Transform.prototype);
ObjectSetPrototypeOf(HmacImpl, Transform);

HmacImpl.prototype.update = function update(
  this: HmacInstance,
  data: BinaryLike,
  inputEncoding?: string,
): HmacInstance {
  if (this._finalized) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_HASH_FINALIZED', 'Digest already called');
  }
  const buf = toBuffer(data, 'data', inputEncoding);
  ArrayPrototypePush(this._chunks, buf);
  return this;
};

HmacImpl.prototype.digest = function digest(
  this: HmacInstance,
  encoding?: string,
): Buffer | string {
  if (this._finalized) {
    return encodeDigest(Buffer.alloc(0), encoding);
  }
  this._finalized = true;
  const combined = Buffer.concat(this._chunks);
  this._chunks = [];
  const [ok, errMsg, outBytes] = hostHmac(
    this._algorithm,
    bufToBytes(this._key),
    bufToBytes(combined),
  );
  if (!ok) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_INVALID_DIGEST', errMsg);
  }
  return encodeDigest(bytesToBuffer(outBytes), encoding);
} as HmacInstance['digest'];

HmacImpl.prototype._transform = function _transform(
  this: HmacInstance,
  chunk: unknown,
  encoding: string,
  callback: TransformCallback,
): void {
  try {
    this.update(chunk as BinaryLike, encoding);
    callback();
  } catch (err) {
    callback(err instanceof Error ? err : new Error(String(err)));
  }
};

HmacImpl.prototype._flush = function _flush(this: HmacInstance, callback: TransformCallback): void {
  try {
    this.push(this.digest());
    callback();
  } catch (err) {
    callback(err instanceof Error ? err : new Error(String(err)));
  }
};

const hashCallable: (...args: never[]) => unknown = HashImpl as (...args: never[]) => unknown;
export const Hash: HashConstructor = deprecate(
  hashCallable,
  'crypto.Hash constructor is deprecated.',
  'DEP0179',
) as HashConstructor;

export function createHash(algorithm: string, options?: HashOptions): HashInstance {
  return new HashImpl(algorithm, options);
}

export function hash(
  algorithm: string,
  data: BinaryLike,
  outputEncodingOrOptions: string | { outputEncoding?: string; outputLength?: number } = 'hex',
): Buffer | string {
  if (typeof algorithm !== 'string') {
    throw new ERR_INVALID_ARG_TYPE('algorithm', 'string', algorithm);
  }
  const buf = toBuffer(data, 'data');
  let outputEncoding = 'hex';
  let outputLength: number | undefined;
  if (typeof outputEncodingOrOptions === 'string') {
    outputEncoding = outputEncodingOrOptions;
  } else if (outputEncodingOrOptions !== null && typeof outputEncodingOrOptions === 'object') {
    if (outputEncodingOrOptions.outputEncoding !== undefined) {
      if (typeof outputEncodingOrOptions.outputEncoding !== 'string') {
        throw new ERR_INVALID_ARG_TYPE(
          'options.outputEncoding',
          'string',
          outputEncodingOrOptions.outputEncoding,
        );
      }
      outputEncoding = outputEncodingOrOptions.outputEncoding;
    }
    outputLength = outputEncodingOrOptions.outputLength;
  } else {
    throw new ERR_INVALID_ARG_TYPE('options', ['string', 'Object'], outputEncodingOrOptions);
  }
  const [ok, errMsg, outBytes] = hostHash(algorithm, bufToBytes(buf), outputLength ?? -1);
  if (!ok) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_HASH_UNKNOWN', errMsg);
  }
  const result = bytesToBuffer(outBytes);
  return encodeDigest(result, outputEncoding);
}

const hmacCallable: (...args: never[]) => unknown = HmacImpl as (...args: never[]) => unknown;
export const Hmac: HmacConstructor = deprecate(
  hmacCallable,
  'crypto.Hmac constructor is deprecated.',
  'DEP0181',
) as HmacConstructor;

export function createHmac(algorithm: string, key: BinaryLike, options?: TransformOptions): HmacInstance {
  return new HmacImpl(algorithm, key, options);
}

export function getHashes(): string[] {
  return hostGetHashes();
}

export function getCiphers(): string[] {
  return hostGetCiphers();
}

export interface CipherInfo {
  name: string;
  mode: string;
  keyLength: number;
  ivLength?: number;
  blockSize?: number;
}

export function getCipherInfo(
  nameOrNid: string | number,
  options?: { keyLength?: number; ivLength?: number },
): CipherInfo | undefined {
  if (typeof nameOrNid !== 'string' && typeof nameOrNid !== 'number') {
    throw new ERR_INVALID_ARG_TYPE('nameOrNid', ['string', 'number'], nameOrNid);
  }
  if (options !== undefined && options !== null && typeof options !== 'object') {
    throw new ERR_INVALID_ARG_TYPE('options', 'Object', options);
  }
  if (typeof nameOrNid !== 'string') {
    return undefined;
  }
  const [found, name, mode, keyLength, ivLength, blockSize] = hostGetCipherInfo(nameOrNid);
  if (!found) return undefined;
  if (options?.keyLength !== undefined && options.keyLength !== keyLength) {
    return undefined;
  }
  if (options?.ivLength !== undefined) {
    if (mode === 'ecb' && options.ivLength !== 0) return undefined;
    if (mode === 'gcm' && options.ivLength <= 0) return undefined;
    if (mode !== 'ecb' && mode !== 'gcm' && options.ivLength !== ivLength) return undefined;
  }
  const info: CipherInfo = { name, mode, keyLength };
  if (ivLength > 0) info.ivLength = ivLength;
  if (blockSize > 0) info.blockSize = blockSize;
  return info;
}

export interface CipherGCMOptions extends TransformOptions {
  authTagLength?: number;
}

export interface CipherivInstance extends TransformInstance {
  _handleId: number;
  _encrypt: boolean;
  _finalized: boolean;
  update(data: BinaryLike, inputEncoding?: string, outputEncoding?: string): Buffer | string;
  final(outputEncoding?: string): Buffer | string;
  setAutoPadding(autoPadding?: boolean): this;
  setAAD(buffer: BinaryLike, options?: { plaintextLength?: number; encoding?: string }): this;
  getAuthTag(): Buffer;
  setAuthTag(buffer: BinaryLike, encoding?: string): this;
}

export interface CipherivConstructor {
  new (cipher: string, key: BinaryLike, iv: BinaryLike | null, options?: CipherGCMOptions): CipherivInstance;
  (cipher: string, key: BinaryLike, iv: BinaryLike | null, options?: CipherGCMOptions): CipherivInstance;
  readonly prototype: CipherivInstance;
}

function initCipheriv(
  self: CipherivInstance,
  cipher: string,
  key: BinaryLike,
  iv: BinaryLike | null,
  encrypt: boolean,
  options?: CipherGCMOptions,
): void {
  if (typeof cipher !== 'string') {
    throw new ERR_INVALID_ARG_TYPE('cipher', 'string', cipher);
  }
  if (options !== undefined && options !== null && typeof options !== 'object') {
    throw new ERR_INVALID_ARG_TYPE('options', 'Object', options);
  }
  const keyBuf = toBuffer(key, 'key');
  const ivBuf = iv === null ? Buffer.alloc(0) : toBuffer(iv, 'iv');
  let authTagLen = -1;
  if (options?.authTagLength !== undefined) {
    validateUint32(options.authTagLength, 'options.authTagLength');
    authTagLen = options.authTagLength;
  }
  Transform.call(self, options);
  const [ok, errCode, errMsg, id] = hostCipherCreate(
    cipher,
    bufToBytes(keyBuf),
    bufToBytes(ivBuf),
    encrypt,
    authTagLen,
  );
  if (!ok) {
    const Ctor = errCode === 'ERR_CRYPTO_INVALID_KEYLEN' || errCode === 'ERR_CRYPTO_INVALID_IV' || errCode === 'ERR_CRYPTO_INVALID_AUTH_TAG'
      ? RangeError
      : Error;
    throw makeCryptoError(Ctor, errCode || 'ERR_CRYPTO_UNKNOWN_CIPHER', errMsg);
  }
  self._handleId = id;
  self._encrypt = encrypt;
  self._finalized = false;
}

export const Cipheriv: CipherivConstructor = function (
  this: CipherivInstance | undefined,
  cipher: string,
  key: BinaryLike,
  iv: BinaryLike | null,
  options?: CipherGCMOptions,
): CipherivInstance {
  if (!(this instanceof Cipheriv)) {
    return new Cipheriv(cipher, key, iv, options);
  }
  initCipheriv(this, cipher, key, iv, true, options);
  return this;
} as CipherivConstructor;

ObjectSetPrototypeOf(Cipheriv.prototype, Transform.prototype);
ObjectSetPrototypeOf(Cipheriv, Transform);

export const Decipheriv: CipherivConstructor = function (
  this: CipherivInstance | undefined,
  cipher: string,
  key: BinaryLike,
  iv: BinaryLike | null,
  options?: CipherGCMOptions,
): CipherivInstance {
  if (!(this instanceof Decipheriv)) {
    return new Decipheriv(cipher, key, iv, options);
  }
  initCipheriv(this, cipher, key, iv, false, options);
  return this;
} as CipherivConstructor;

ObjectSetPrototypeOf(Decipheriv.prototype, Transform.prototype);
ObjectSetPrototypeOf(Decipheriv, Transform);

function attachCipherMethods(proto: CipherivInstance): void {
  proto.update = function update(
    this: CipherivInstance,
    data: BinaryLike,
    inputEncoding?: string,
    outputEncoding?: string,
  ): Buffer | string {
    if (this._finalized) {
      throw makeCryptoError(Error, 'ERR_CRYPTO_INVALID_STATE', 'Cipher already finalized');
    }
    let inEnc = inputEncoding;
    let outEnc = outputEncoding;
    if (typeof data !== 'string' && outEnc === undefined && inEnc !== undefined) {
      outEnc = inEnc;
      inEnc = undefined;
    }
    const buf = toBuffer(data, 'data', inEnc);
    const [ok, errMsg, out] = hostCipherUpdate(this._handleId, bufToBytes(buf));
    if (!ok) {
      throw makeCryptoError(Error, 'ERR_CRYPTO_INVALID_STATE', errMsg);
    }
    return encodeDigest(bytesToBuffer(out), outEnc);
  };

  proto.final = function final(this: CipherivInstance, outputEncoding?: string): Buffer | string {
    if (this._finalized) {
      throw makeCryptoError(Error, 'ERR_CRYPTO_INVALID_STATE', 'Cipher already finalized');
    }
    this._finalized = true;
    const [ok, errMsg, out] = hostCipherFinal(this._handleId);
    if (!ok) {
      const code = errMsg.includes('wrong final block length')
        ? 'ERR_OSSL_EVP_WRONG_FINAL_BLOCK_LENGTH'
        : 'ERR_OSSL_BAD_DECRYPT';
      const err = makeCryptoError(Error, code, errMsg) as CodedError & { library?: string; reason?: string };
      err.library = 'Provider routines';
      err.reason = errMsg;
      throw err;
    }
    return encodeDigest(bytesToBuffer(out), outputEncoding);
  };

  proto.setAutoPadding = function setAutoPadding(this: CipherivInstance, autoPadding = true): CipherivInstance {
    const [ok, errMsg] = hostCipherSetAutoPadding(this._handleId, Boolean(autoPadding));
    if (!ok) {
      throw makeCryptoError(Error, 'ERR_CRYPTO_INVALID_STATE', errMsg);
    }
    return this;
  };

  proto.setAAD = function setAAD(
    this: CipherivInstance,
    buffer: BinaryLike,
    options?: { plaintextLength?: number; encoding?: string },
  ): CipherivInstance {
    const buf = toBuffer(buffer, 'buffer', options?.encoding);
    const [ok, errMsg] = hostCipherSetAAD(this._handleId, bufToBytes(buf));
    if (!ok) {
      throw makeCryptoError(Error, 'ERR_CRYPTO_INVALID_STATE', errMsg);
    }
    return this;
  };

  proto.getAuthTag = function getAuthTag(this: CipherivInstance): Buffer {
    const [ok, errMsg, tag] = hostCipherGetAuthTag(this._handleId);
    if (!ok) {
      throw makeCryptoError(Error, 'ERR_CRYPTO_INVALID_STATE', errMsg);
    }
    return bytesToBuffer(tag);
  };

  proto.setAuthTag = function setAuthTag(
    this: CipherivInstance,
    buffer: BinaryLike,
    encoding?: string,
  ): CipherivInstance {
    const buf = toBuffer(buffer, 'buffer', encoding);
    const [ok, errCode, errMsg] = hostCipherSetAuthTag(this._handleId, bufToBytes(buf));
    if (!ok) {
      const Ctor = errCode === 'ERR_CRYPTO_INVALID_AUTH_TAG' ? TypeError : Error;
      throw makeCryptoError(Ctor, errCode || 'ERR_CRYPTO_INVALID_STATE', errMsg);
    }
    return this;
  };

  proto._transform = function _transform(
    this: CipherivInstance,
    chunk: unknown,
    encoding: string,
    callback: TransformCallback,
  ): void {
    try {
      const buf = toBuffer(chunk, 'data', encoding === 'buffer' ? undefined : encoding);
      const [ok, errMsg, out] = hostCipherUpdate(this._handleId, bufToBytes(buf));
      if (!ok) {
        callback(makeCryptoError(Error, 'ERR_CRYPTO_INVALID_STATE', errMsg));
        return;
      }
      if (out.length > 0) {
        this.push(bytesToBuffer(out));
      }
      callback();
    } catch (err) {
      callback(err instanceof Error ? err : new Error(String(err)));
    }
  };

  proto._flush = function _flush(this: CipherivInstance, callback: TransformCallback): void {
    try {
      if (!this._finalized) {
        this._finalized = true;
        const [ok, errMsg, out] = hostCipherFinal(this._handleId);
        if (!ok) {
          const code = errMsg.includes('wrong final block length')
            ? 'ERR_OSSL_EVP_WRONG_FINAL_BLOCK_LENGTH'
            : 'ERR_OSSL_BAD_DECRYPT';
          const err = makeCryptoError(Error, code, errMsg) as CodedError & { library?: string; reason?: string };
          err.library = 'Provider routines';
          err.reason = errMsg;
          callback(err);
          return;
        }
        if (out.length > 0) {
          this.push(bytesToBuffer(out));
        }
      }
      callback();
    } catch (err) {
      callback(err instanceof Error ? err : new Error(String(err)));
    }
  };
}

attachCipherMethods(Cipheriv.prototype);
attachCipherMethods(Decipheriv.prototype);

export function createCipheriv(
  cipher: string,
  key: BinaryLike,
  iv: BinaryLike | null,
  options?: CipherGCMOptions,
): CipherivInstance {
  return new Cipheriv(cipher, key, iv, options);
}

export function createDecipheriv(
  cipher: string,
  key: BinaryLike,
  iv: BinaryLike | null,
  options?: CipherGCMOptions,
): CipherivInstance {
  return new Decipheriv(cipher, key, iv, options);
}

export function getCurves(): string[] {
  return ArrayPrototypeSlice(kCurveNames);
}

export function getFips(): number {
  return 0;
}

export function randomBytes(size: number): Buffer;
export function randomBytes(size: number, callback: (err: Error | null, buf: Buffer) => void): void;
export function randomBytes(
  size: number,
  callback?: (err: Error | null, buf: Buffer) => void,
): Buffer | void {
  if (typeof size !== 'number') {
    throw new ERR_INVALID_ARG_TYPE('size', 'number', size);
  }
  if (!NumberIsSafeInteger(size) || size < 0 || size > kMaxLength) {
    throw new ERR_OUT_OF_RANGE('size', `>= 0 and <= ${kMaxLength}`, size);
  }
  if (callback !== undefined && typeof callback !== 'function') {
    throw new ERR_INVALID_ARG_TYPE('callback', 'Function', callback);
  }

  const [ok, errMsg, bytes] = hostRandomBytes(size);
  if (callback !== undefined) {
    if (!ok) {
      process.nextTick(callback, new Error(errMsg), Buffer.alloc(0));
    } else {
      process.nextTick(callback, null, bytesToBuffer(bytes));
    }
    return;
  }
  if (!ok) {
    throw new Error(errMsg);
  }
  return bytesToBuffer(bytes);
}

export const pseudoRandomBytes = randomBytes;

const kMaxInt32 = 2 ** 31 - 1;
const kMaxPossibleLength = MathMin(kMaxLength, kMaxInt32);

type RandomBuffer = ArrayBufferView | ArrayBuffer | SharedArrayBuffer;

function getByteLength(buf: RandomBuffer): number {
  if (isDataView(buf)) {
    return DataViewPrototypeGetByteLength(buf);
  }
  if (isTypedArray(buf)) {
    return TypedArrayPrototypeGetByteLength(buf);
  }
  if (isArrayBufferView(buf)) {
    throw new ERR_INVALID_ARG_TYPE('buf', ['ArrayBuffer', 'ArrayBufferView'], buf);
  }
  if (isSharedArrayBuffer(buf)) {
    return TypedArrayPrototypeGetByteLength(new Uint8Array(buf));
  }
  return ArrayBufferPrototypeGetByteLength(buf);
}

function getElementSize(buf: RandomBuffer): number {
  switch (TypedArrayPrototypeGetSymbolToStringTag(buf)) {
    case 'Int16Array':
    case 'Uint16Array':
    case 'Float16Array':
      return 2;
    case 'Int32Array':
    case 'Uint32Array':
    case 'Float32Array':
      return 4;
    case 'Float64Array':
    case 'BigInt64Array':
    case 'BigUint64Array':
      return 8;
    default:
      return 1;
  }
}

function assertOffset(offset: number, elementSize: number, length: number): number {
  validateNumber(offset, 'offset');
  offset *= elementSize;
  const maxLength = MathMin(length, kMaxPossibleLength);
  if (NumberIsNaN(offset) || offset > maxLength || offset < 0) {
    throw new ERR_OUT_OF_RANGE('offset', `>= 0 && <= ${maxLength}`, offset);
  }
  return offset >>> 0;
}

function assertSize(size: number, elementSize: number, offset: number, length: number): number {
  validateNumber(size, 'size');
  size *= elementSize;
  if (NumberIsNaN(size) || size > kMaxPossibleLength || size < 0) {
    throw new ERR_OUT_OF_RANGE('size', `>= 0 && <= ${kMaxPossibleLength}`, size);
  }
  if (size + offset > length) {
    throw new ERR_OUT_OF_RANGE('size + offset', `<= ${length}`, size + offset);
  }
  return size >>> 0;
}

function fillRandom(buf: RandomBuffer, offset: number, size: number): void {
  const [ok, errMsg, bytes] = hostRandomBytes(size);
  if (!ok) {
    throw new Error(errMsg);
  }
  let backing: ArrayBufferLike;
  let byteOffset: number;
  if (isDataView(buf)) {
    backing = DataViewPrototypeGetBuffer(buf);
    byteOffset = DataViewPrototypeGetByteOffset(buf);
  } else if (isTypedArray(buf)) {
    backing = TypedArrayPrototypeGetBuffer(buf);
    byteOffset = TypedArrayPrototypeGetByteOffset(buf);
  } else if (isArrayBufferView(buf)) {
    throw new ERR_INVALID_ARG_TYPE('buf', ['ArrayBuffer', 'ArrayBufferView'], buf);
  } else {
    backing = buf;
    byteOffset = 0;
  }
  const view = new Uint8Array(backing, byteOffset + offset, size);
  for (let i = 0; i < size; i++) {
    view[i] = bytes[i];
  }
}

function resolveRandomFill(
  buf: RandomBuffer,
  offset: number | undefined,
  size: number | undefined,
): [number, number] {
  if (!isAnyArrayBuffer(buf) && !isArrayBufferView(buf)) {
    throw new ERR_INVALID_ARG_TYPE('buf', ['ArrayBuffer', 'ArrayBufferView'], buf);
  }
  const elementSize = getElementSize(buf);
  const byteLength = getByteLength(buf);
  const off = assertOffset(offset === undefined ? 0 : offset, elementSize, byteLength);
  const len = size === undefined ?
    byteLength - off :
    assertSize(size, elementSize, off, byteLength);
  return [off, len];
}

export function randomFillSync<T extends RandomBuffer>(
  buffer: T,
  offset?: number,
  size?: number,
): T {
  const [off, len] = resolveRandomFill(buffer, offset, size);
  if (len === 0) {
    return buffer;
  }
  fillRandom(buffer, off, len);
  return buffer;
}

export function randomFill<T extends RandomBuffer>(
  buffer: T,
  offsetOrCb: number | ((err: Error | null, buf: T) => void),
  sizeOrCb?: number | ((err: Error | null, buf: T) => void),
  maybeCb?: (err: Error | null, buf: T) => void,
): void {
  if (!isAnyArrayBuffer(buffer) && !isArrayBufferView(buffer)) {
    throw new ERR_INVALID_ARG_TYPE('buf', ['ArrayBuffer', 'ArrayBufferView'], buffer);
  }
  let offset: number | undefined;
  let size: number | undefined;
  let callback: (err: Error | null, buf: T) => void;

  if (typeof offsetOrCb === 'function') {
    callback = offsetOrCb;
    offset = 0;
    size = isTypedArray(buffer) ? TypedArrayPrototypeGetLength(buffer) : undefined;
  } else if (typeof sizeOrCb === 'function') {
    offset = offsetOrCb;
    size = (isTypedArray(buffer) ? TypedArrayPrototypeGetLength(buffer) : getByteLength(buffer)) - offsetOrCb;
    callback = sizeOrCb;
  } else if (typeof maybeCb === 'function') {
    offset = offsetOrCb;
    size = sizeOrCb;
    callback = maybeCb;
  } else {
    throw new ERR_INVALID_ARG_TYPE('callback', 'Function', maybeCb);
  }

  const [off, len] = resolveRandomFill(buffer, offset, size);
  if (len !== 0) {
    try {
      fillRandom(buffer, off, len);
    } catch (err) {
      process.nextTick(callback, err as Error, buffer);
      return;
    }
  }
  process.nextTick(callback, null, buffer);
}

export function randomUUID(options?: { disableEntropyCache?: boolean }): string {
  if (options !== undefined) validateObject(options, 'options');
  const disableEntropyCache = options?.disableEntropyCache === undefined ? false : options.disableEntropyCache;
  validateBoolean(disableEntropyCache, 'options.disableEntropyCache');
  return hostRandomUUID(!disableEntropyCache);
}

/** A version 4 UUID with the time in milliseconds over its first 48 bits, and 7 as its version. */
export function randomUUIDv7(options?: { disableEntropyCache?: boolean }): string {
  const random = randomUUID(options);
  const time = StringPrototypePadStart(NumberPrototypeToString(DateNow(), 16), 12, '0');
  return `${StringPrototypeSlice(time, 0, 8)}-${StringPrototypeSlice(time, 8)}-7${StringPrototypeSlice(random, 15)}`;
}

const MAX_RANDOM_RANGE = 0xffff_ffff_ffff; // 2^48 - 1

function generateRandomInt(min: number, max: number): number {
  const range = max - min;
  if (!NumberIsSafeInteger(min) || !NumberIsSafeInteger(max)) {
    throw new ERR_INVALID_ARG_TYPE('min/max', 'safe integer', !NumberIsSafeInteger(min) ? min : max);
  }
  if (range <= 0 || range > MAX_RANDOM_RANGE) {
    throw new ERR_OUT_OF_RANGE('max - min', `> 0 and <= ${MAX_RANDOM_RANGE}`, range);
  }
  const limit = MAX_RANDOM_RANGE - ((MAX_RANDOM_RANGE + 1) % range);
  while (true) {
    const [ok, errMsg, bytes] = hostRandomBytes(6);
    if (!ok) {
      throw new Error(errMsg);
    }
    const val =
      bytes[0] * 0x10000000000 +
      bytes[1] * 0x100000000 +
      bytes[2] * 0x1000000 +
      bytes[3] * 0x10000 +
      bytes[4] * 0x100 +
      bytes[5];
    if (val <= limit) {
      return min + (val % range);
    }
  }
}

export function randomInt(max: number): number;
export function randomInt(min: number, max: number): number;
export function randomInt(max: number, callback: (err: Error | null, value: number) => void): void;
export function randomInt(
  min: number,
  max: number,
  callback: (err: Error | null, value: number) => void,
): void;
export function randomInt(
  minOrMax: number,
  maxOrCb?: number | ((err: Error | null, value: number) => void),
  maybeCb?: (err: Error | null, value: number) => void,
): number | void {
  let min: number;
  let max: number;
  let callback: ((err: Error | null, value: number) => void) | undefined;

  if (typeof maxOrCb === 'function') {
    min = 0;
    max = minOrMax;
    callback = maxOrCb;
  } else if (maxOrCb === undefined) {
    min = 0;
    max = minOrMax;
  } else {
    min = minOrMax;
    max = maxOrCb;
    callback = maybeCb;
  }

  const value = generateRandomInt(min, max);
  if (callback !== undefined) {
    if (typeof callback !== 'function') {
      throw new ERR_INVALID_ARG_TYPE('callback', 'Function', callback);
    }
    process.nextTick(callback, null, value);
    return;
  }
  return value;
}

export function getRandomValues<T extends ArrayBufferView>(typedArray: T): T {
  // Web IDL ArrayBufferView: a Proxy is not a view, and a SharedArrayBuffer or
  // resizable ArrayBuffer backing store is rejected.
  if (!ArrayBufferIsView(typedArray)) {
    throw new TypeError('The data argument must be an integer-type TypedArray');
  }
  let backing: ArrayBufferLike;
  if (isDataView(typedArray)) {
    backing = DataViewPrototypeGetBuffer(typedArray);
  } else if (isTypedArray(typedArray)) {
    backing = TypedArrayPrototypeGetBuffer(typedArray);
  } else {
    throw new TypeError('The data argument must be an integer-type TypedArray');
  }
  let resizable = false;
  try {
    resizable = ArrayBufferPrototypeGetResizable(backing);
  } catch {
    if (isSharedArrayBuffer(backing)) {
      throw new TypeError('The provided ArrayBufferView value must not be shared');
    }
    throw new TypeError('The data argument must be an integer-type TypedArray');
  }
  if (resizable) {
    throw new TypeError('The provided ArrayBufferView value must not be resizable');
  }
  if (!isTypedArray(typedArray) ||
      isFloat16Array(typedArray) ||
      isFloat32Array(typedArray) ||
      isFloat64Array(typedArray)) {
    throw lazyDOMException(
      'The data argument must be an integer-type TypedArray',
      'TypeMismatchError');
  }
  if (!isTypedArray(typedArray)) {
    throw lazyDOMException(
      'The data argument must be an integer-type TypedArray',
      'TypeMismatchError');
  }
  const byteLength = TypedArrayPrototypeGetByteLength(typedArray);
  if (byteLength > 65536) {
    throw new QuotaExceededError(
      'The requested length exceeds 65,536 bytes');
  }
  return randomFillSync(typedArray);
}

export function timingSafeEqual(a: ArrayBufferView, b: ArrayBufferView): boolean {
  if (!isArrayBufferView(a)) {
    throw new ERR_INVALID_ARG_TYPE('buf1', ['Buffer', 'TypedArray', 'DataView'], a);
  }
  if (!isArrayBufferView(b)) {
    throw new ERR_INVALID_ARG_TYPE('buf2', ['Buffer', 'TypedArray', 'DataView'], b);
  }
  if (a.byteLength !== b.byteLength) {
    throw makeCryptoError(
      RangeError,
      'ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH',
      'Input buffers must have the same byte length',
    );
  }
  const u8a = new Uint8Array(a.buffer, a.byteOffset, a.byteLength);
  const u8b = new Uint8Array(b.buffer, b.byteOffset, b.byteLength);
  return hostTimingSafeEqual(bufToBytes(u8a), bufToBytes(u8b));
}

function validatePbkdf2Args(
  password: BinaryLike,
  salt: BinaryLike,
  iterations: number,
  keylen: number,
  digest: string,
): [Uint8Array, Uint8Array, number, number, string] {
  const pwBytes = bufToBytes(toBuffer(password, 'password'));
  const saltBytes = bufToBytes(toBuffer(salt, 'salt'));
  validateInt32(iterations, 'iterations', 1);
  validateInt32(keylen, 'keylen', 0);
  if (typeof digest !== 'string') {
    throw new ERR_INVALID_ARG_TYPE('digest', 'string', digest);
  }
  return [pwBytes, saltBytes, iterations, keylen, digest];
}

export function pbkdf2Sync(
  password: BinaryLike,
  salt: BinaryLike,
  iterations: number,
  keylen: number,
  digest: string,
): Buffer {
  const [pw, sl, iters, klen, alg] = validatePbkdf2Args(password, salt, iterations, keylen, digest);
  const [ok, errMsg, out] = hostPbkdf2Sync(pw, sl, iters, klen, alg);
  if (!ok) {
    throw makeCryptoError(TypeError, 'ERR_CRYPTO_INVALID_DIGEST', errMsg);
  }
  return bytesToBuffer(out);
}

export function pbkdf2(
  password: BinaryLike,
  salt: BinaryLike,
  iterations: number,
  keylen: number,
  digest: string,
  callback: (err: Error | null, derivedKey?: Buffer) => void,
): void {
  const [pw, sl, iters, klen, alg] = validatePbkdf2Args(password, salt, iterations, keylen, digest);
  if (typeof callback !== 'function') {
    throw new ERR_INVALID_ARG_TYPE('callback', 'Function', callback);
  }
  hostPbkdf2Async(pw, sl, iters, klen, alg).then(
    ([ok, errMsg, out]) => {
      process.nextTick(() => {
        if (!ok) {
          callback(makeCryptoError(TypeError, 'ERR_CRYPTO_INVALID_DIGEST', errMsg));
        } else {
          callback(null, bytesToBuffer(out));
        }
      });
    },
    (err: unknown) => {
      process.nextTick(() => {
        callback(err instanceof Error ? err : new Error(String(err)));
      });
    },
  );
}

function validateHkdfArgs(
  digest: string,
  ikm: BinaryLike,
  salt: BinaryLike,
  info: BinaryLike,
  keylen: number,
): [string, Uint8Array, Uint8Array, Uint8Array, number] {
  if (typeof digest !== 'string') {
    throw new ERR_INVALID_ARG_TYPE('digest', 'string', digest);
  }
  const ikmBytes = bufToBytes(toBuffer(ikm, 'ikm'));
  const saltBytes = bufToBytes(toBuffer(salt, 'salt'));
  const infoBytes = bufToBytes(toBuffer(info, 'info'));
  if (typeof keylen !== 'number') {
    throw new ERR_INVALID_ARG_TYPE('keylen', 'number', keylen);
  }
  if (!NumberIsSafeInteger(keylen) || keylen < 0 || keylen > kMaxLength) {
    throw new ERR_OUT_OF_RANGE('keylen', `>= 0 and <= ${kMaxLength}`, keylen);
  }
  return [digest, ikmBytes, saltBytes, infoBytes, keylen];
}

export function hkdfSync(
  digest: string,
  ikm: BinaryLike,
  salt: BinaryLike,
  info: BinaryLike,
  keylen: number,
): ArrayBuffer {
  const [alg, ikmB, saltB, infoB, klen] = validateHkdfArgs(digest, ikm, salt, info, keylen);
  const [ok, errMsg, out] = hostHkdfSync(alg, ikmB, saltB, infoB, klen);
  if (!ok) {
    throw makeCryptoError(RangeError, 'ERR_CRYPTO_INVALID_KEYLEN', errMsg);
  }
  return out.buffer as ArrayBuffer;
}

export function hkdf(
  digest: string,
  ikm: BinaryLike,
  salt: BinaryLike,
  info: BinaryLike,
  keylen: number,
  callback: (err: Error | null, derivedKey?: ArrayBuffer) => void,
): void {
  const [alg, ikmB, saltB, infoB, klen] = validateHkdfArgs(digest, ikm, salt, info, keylen);
  if (typeof callback !== 'function') {
    throw new ERR_INVALID_ARG_TYPE('callback', 'Function', callback);
  }
  hostHkdfAsync(alg, ikmB, saltB, infoB, klen).then(
    ([ok, errMsg, out]) => {
      process.nextTick(() => {
        if (!ok) {
          callback(makeCryptoError(RangeError, 'ERR_CRYPTO_INVALID_KEYLEN', errMsg));
        } else {
          callback(null, out.buffer as ArrayBuffer);
        }
      });
    },
    (err: unknown) => {
      process.nextTick(() => {
        callback(err instanceof Error ? err : new Error(String(err)));
      });
    },
  );
}

import {
  KeyObject,
  PrivateKeyObject,
  PublicKeyObject,
  SecretKeyObject,
  createPrivateKey,
  createPublicKey,
  createSecretKey,
  getKeyObjectHandle,
  isKeyObject,
} from 'node:internal/crypto/keys';
import { generateKey, generateKeyPair, generateKeyPairSync, generateKeySync } from 'node:internal/crypto/keygen';
import {
  sign,
  verify,
  publicEncrypt,
  privateDecrypt,
  privateEncrypt,
  publicDecrypt,
  createSign,
  createVerify,
  Sign,
  Verify,
} from 'node:internal/crypto/sig';
import { X509Certificate } from 'node:internal/crypto/x509';

// Node's `internalBinding('constants').crypto` (node_constants.cc), plus the
// `defaultCipherList` getter `lib/crypto.js` installs on that object.
const defaultCipherList =
  'TLS_AES_256_GCM_SHA384:TLS_CHACHA20_POLY1305_SHA256:TLS_AES_128_GCM_SHA256:ECDHE-RSA-AES128-GCM-SHA256:ECDHE-ECDSA-AES128-GCM-SHA256:ECDHE-RSA-AES256-GCM-SHA384:ECDHE-ECDSA-AES256-GCM-SHA384:DHE-RSA-AES128-GCM-SHA256:ECDHE-RSA-AES128-SHA256:DHE-RSA-AES128-SHA256:ECDHE-RSA-AES256-SHA384:DHE-RSA-AES256-SHA384:ECDHE-RSA-AES256-SHA256:DHE-RSA-AES256-SHA256:HIGH:!aNULL:!eNULL:!EXPORT:!DES:!RC4:!MD5:!PSK:!SRP:!CAMELLIA';
export const constants: Record<string, number | string> = {
  OPENSSL_VERSION_NUMBER: 810549360,
  SSL_OP_ALL: 2147485776,
  SSL_OP_ALLOW_NO_DHE_KEX: 1024,
  SSL_OP_ALLOW_UNSAFE_LEGACY_RENEGOTIATION: 262144,
  SSL_OP_CIPHER_SERVER_PREFERENCE: 4194304,
  SSL_OP_CISCO_ANYCONNECT: 32768,
  SSL_OP_COOKIE_EXCHANGE: 8192,
  SSL_OP_CRYPTOPRO_TLSEXT_BUG: 2147483648,
  SSL_OP_DONT_INSERT_EMPTY_FRAGMENTS: 2048,
  SSL_OP_LEGACY_SERVER_CONNECT: 4,
  SSL_OP_NO_COMPRESSION: 131072,
  SSL_OP_NO_ENCRYPT_THEN_MAC: 524288,
  SSL_OP_NO_QUERY_MTU: 4096,
  SSL_OP_NO_RENEGOTIATION: 1073741824,
  SSL_OP_NO_SESSION_RESUMPTION_ON_RENEGOTIATION: 65536,
  SSL_OP_NO_SSLv2: 0,
  SSL_OP_NO_SSLv3: 33554432,
  SSL_OP_NO_TICKET: 16384,
  SSL_OP_NO_TLSv1: 67108864,
  SSL_OP_NO_TLSv1_1: 268435456,
  SSL_OP_NO_TLSv1_2: 134217728,
  SSL_OP_NO_TLSv1_3: 536870912,
  SSL_OP_PRIORITIZE_CHACHA: 2097152,
  SSL_OP_TLS_ROLLBACK_BUG: 8388608,
  ENGINE_METHOD_RSA: 1,
  ENGINE_METHOD_DSA: 2,
  ENGINE_METHOD_DH: 4,
  ENGINE_METHOD_RAND: 8,
  ENGINE_METHOD_EC: 2048,
  ENGINE_METHOD_CIPHERS: 64,
  ENGINE_METHOD_DIGESTS: 128,
  ENGINE_METHOD_PKEY_METHS: 512,
  ENGINE_METHOD_PKEY_ASN1_METHS: 1024,
  ENGINE_METHOD_ALL: 65535,
  ENGINE_METHOD_NONE: 0,
  DH_CHECK_P_NOT_SAFE_PRIME: 2,
  DH_CHECK_P_NOT_PRIME: 1,
  DH_UNABLE_TO_CHECK_GENERATOR: 4,
  DH_NOT_SUITABLE_GENERATOR: 8,
  RSA_PKCS1_PADDING: 1,
  RSA_NO_PADDING: 3,
  RSA_PKCS1_OAEP_PADDING: 4,
  RSA_X931_PADDING: 5,
  RSA_PKCS1_PSS_PADDING: 6,
  RSA_PSS_SALTLEN_DIGEST: -1,
  RSA_PSS_SALTLEN_MAX_SIGN: -2,
  RSA_PSS_SALTLEN_AUTO: -2,
  defaultCoreCipherList: defaultCipherList,
  TLS1_VERSION: 769,
  TLS1_1_VERSION: 770,
  TLS1_2_VERSION: 771,
  TLS1_3_VERSION: 772,
  POINT_CONVERSION_COMPRESSED: 2,
  POINT_CONVERSION_UNCOMPRESSED: 4,
  POINT_CONVERSION_HYBRID: 6,
  defaultCipherList,
};

import { Crypto, CryptoKey, SubtleCrypto, subtle } from 'node:internal/crypto/webcrypto';
import {
  DiffieHellman,
  DiffieHellmanGroup,
  createDiffieHellman,
  createDiffieHellmanGroup,
  getDiffieHellman,
  createECDH,
  ECDH,
  diffieHellman,
  kCurveNames,
} from 'node:internal/crypto/diffiehellman';

// `Crypto`'s own methods, which need what this module has.
const fillRandomValues = getRandomValues;
const makeRandomUUID = randomUUID;
const cryptoMethods = [
  function getRandomValues<T extends ArrayBufferView>(this: unknown, typedArray: T): T {
    if (this !== webcryptoObject) throw new ERR_INVALID_THIS('Crypto');
    return fillRandomValues(typedArray);
  },
  function randomUUID(this: unknown): string {
    if (this !== webcryptoObject) throw new ERR_INVALID_THIS('Crypto');
    return makeRandomUUID();
  },
];
for (let i = 0; i < cryptoMethods.length; i++) {
  ObjectDefineProperty(Crypto.prototype, cryptoMethods[i].name, {
    __proto__: null, value: cryptoMethods[i], writable: true, enumerable: true, configurable: true,
  });
}

const webcryptoObject = Object.create(Crypto.prototype) as Crypto & {
  getRandomValues: typeof getRandomValues;
  randomUUID: typeof randomUUID;
};

export const webcrypto = webcryptoObject;

export const crypto = webcrypto;
export {
  KeyObject,
  SecretKeyObject,
  PublicKeyObject,
  PrivateKeyObject,
  createSecretKey,
  createPublicKey,
  createPrivateKey,
  generateKeyPair,
  generateKeyPairSync,
  generateKey,
  generateKeySync,
  sign,
  verify,
  publicEncrypt,
  privateDecrypt,
  privateEncrypt,
  publicDecrypt,
  createSign,
  createVerify,
  Sign,
  Verify,
  X509Certificate,
  Crypto,
  CryptoKey,
  SubtleCrypto,
  subtle,
  DiffieHellman,
  DiffieHellmanGroup,
  createDiffieHellman,
  createDiffieHellmanGroup,
  getDiffieHellman,
  createECDH,
  ECDH,
  diffieHellman,
  generatePrime,
  generatePrimeSync,
  checkPrime,
  checkPrimeSync,
};

const cryptoExports = {
  Hash,
  Hmac,
  Cipheriv,
  Decipheriv,
  DiffieHellman,
  DiffieHellmanGroup,
  createDiffieHellman,
  createDiffieHellmanGroup,
  getDiffieHellman,
  createECDH,
  ECDH,
  diffieHellman,
  KeyObject,
  SecretKeyObject,
  PublicKeyObject,
  PrivateKeyObject,
  createSecretKey,
  createPublicKey,
  createPrivateKey,
  generateKeyPair,
  generateKeyPairSync,
  generateKey,
  generateKeySync,
  sign,
  verify,
  publicEncrypt,
  privateDecrypt,
  privateEncrypt,
  publicDecrypt,
  createSign,
  createVerify,
  Sign,
  Verify,
  X509Certificate,
  createHash,
  hash,
  createHmac,
  createMac,
  createCipheriv,
  createDecipheriv,
  getHashes,
  getCiphers,
  getMacs,
  getCipherInfo,
  getCurves,
  getFips,
  randomBytes,
  pseudoRandomBytes,
  randomFillSync,
  randomFill,
  randomUUID,
  randomUUIDv7,
  generatePrime,
  generatePrimeSync,
  checkPrime,
  checkPrimeSync,
  randomInt,
  getRandomValues,
  timingSafeEqual,
  pbkdf2Sync,
  pbkdf2,
  hkdfSync,
  hkdf,
  crypto,
  webcrypto,
  subtle,
  Crypto,
  CryptoKey,
  SubtleCrypto,
  constants,
};

export { cryptoExports as 'module.exports' };
export default cryptoExports;
