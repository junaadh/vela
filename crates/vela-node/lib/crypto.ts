import { Buffer, kMaxLength } from 'node:buffer';
import { Transform } from 'node:stream';
import type {
  Transform as TransformInstance,
  TransformCallback,
  TransformOptions,
} from 'node:internal/streams/transform';
import { codes } from 'node:internal/errors';
import { validateInt32, validateUint32 } from 'node:internal/validators';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';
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
  timingSafeEqual as hostTimingSafeEqual,
  pbkdf2Sync as hostPbkdf2Sync,
  pbkdf2Async as hostPbkdf2Async,
  hkdfSync as hostHkdfSync,
  hkdfAsync as hostHkdfAsync,
} from 'vela:node/crypto';

const {
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  Error,
  NumberIsSafeInteger,
  ObjectFreeze,
  ObjectSetPrototypeOf,
  RangeError,
  TypeError,
  Uint8Array,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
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
  if (data instanceof KeyObject) {
    return data._keyData;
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

function bufToBytes(buf: Buffer | Uint8Array): number[] {
  const out: number[] = [];
  for (let i = 0; i < buf.length; i++) {
    ArrayPrototypePush(out, buf[i]);
  }
  return out;
}

function bytesToBuffer(bytes: number[]): Buffer {
  const u8 = new Uint8Array(bytes.length);
  for (let i = 0; i < bytes.length; i++) {
    u8[i] = bytes[i];
  }
  return Buffer.from(u8.buffer, u8.byteOffset, u8.byteLength);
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

export const Hash: HashConstructor = function (
  this: HashInstance | undefined,
  algorithm: string,
  options?: HashOptions,
): HashInstance {
  if (!(this instanceof Hash)) {
    return new Hash(algorithm, options);
  }
  if (typeof algorithm !== 'string') {
    throw new ERR_INVALID_ARG_TYPE('algorithm', 'string', algorithm);
  }
  Transform.call(this, options);
  const [ok, errMsg] = hostHash(algorithm, [], options?.outputLength ?? -1);
  if (!ok) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_HASH_UNKNOWN', errMsg);
  }
  this._algorithm = algorithm;
  this._chunks = [];
  this._finalized = false;
  this._outputLength = options?.outputLength;
  return this;
} as HashConstructor;

ObjectSetPrototypeOf(Hash.prototype, Transform.prototype);
ObjectSetPrototypeOf(Hash, Transform);

Hash.prototype.copy = function copy(this: HashInstance, options?: HashOptions): HashInstance {
  if (this._finalized) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_HASH_FINALIZED', 'Digest already called');
  }
  const clone = new Hash(this._algorithm, options);
  clone._chunks = ArrayPrototypeSlice(this._chunks);
  return clone;
};

Hash.prototype.update = function update(
  this: HashInstance,
  data: BinaryLike,
  inputEncoding?: string,
): HashInstance {
  if (this._finalized) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_HASH_FINALIZED', 'Digest already called');
  }
  const buf = toBuffer(data, 'data', inputEncoding);
  ArrayPrototypePush(this._chunks, buf);
  return this;
};

Hash.prototype.digest = function digest(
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

Hash.prototype._transform = function _transform(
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

Hash.prototype._flush = function _flush(this: HashInstance, callback: TransformCallback): void {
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

export const Hmac: HmacConstructor = function (
  this: HmacInstance | undefined,
  algorithm: string,
  key: BinaryLike,
  options?: TransformOptions,
): HmacInstance {
  if (!(this instanceof Hmac)) {
    return new Hmac(algorithm, key, options);
  }
  if (typeof algorithm !== 'string') {
    throw new ERR_INVALID_ARG_TYPE('hmac', 'string', algorithm);
  }
  Transform.call(this, options);
  const keyBuf = toBuffer(key, 'key');
  const [ok, errMsg] = hostHmac(algorithm, [], []);
  if (!ok) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_INVALID_DIGEST', errMsg);
  }
  this._algorithm = algorithm;
  this._key = keyBuf;
  this._chunks = [];
  this._finalized = false;
  return this;
} as HmacConstructor;

ObjectSetPrototypeOf(Hmac.prototype, Transform.prototype);
ObjectSetPrototypeOf(Hmac, Transform);

Hmac.prototype.update = function update(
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

Hmac.prototype.digest = function digest(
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

Hmac.prototype._transform = function _transform(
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

Hmac.prototype._flush = function _flush(this: HmacInstance, callback: TransformCallback): void {
  try {
    this.push(this.digest());
    callback();
  } catch (err) {
    callback(err instanceof Error ? err : new Error(String(err)));
  }
};

export function createHash(algorithm: string, options?: HashOptions): HashInstance {
  return new Hash(algorithm, options);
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

export function createHmac(algorithm: string, key: BinaryLike, options?: TransformOptions): HmacInstance {
  return new Hmac(algorithm, key, options);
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
  return [];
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

function resolveFillRange(
  buf: ArrayBufferView,
  offset?: number,
  size?: number,
): [number, number] {
  const byteLength = buf.byteLength;
  const off = offset === undefined ? 0 : offset;
  if (typeof off !== 'number') {
    throw new ERR_INVALID_ARG_TYPE('offset', 'number', off);
  }
  if (!NumberIsSafeInteger(off) || off < 0 || off > byteLength) {
    throw new ERR_OUT_OF_RANGE('offset', `>= 0 and <= ${byteLength}`, off);
  }
  const len = size === undefined ? byteLength - off : size;
  if (typeof len !== 'number') {
    throw new ERR_INVALID_ARG_TYPE('size', 'number', len);
  }
  if (!NumberIsSafeInteger(len) || len < 0 || off + len > byteLength) {
    throw new ERR_OUT_OF_RANGE('size', `>= 0 and <= ${byteLength - off}`, len);
  }
  return [off, len];
}

export function randomFillSync<T extends ArrayBufferView>(
  buffer: T,
  offset?: number,
  size?: number,
): T {
  if (!isArrayBufferView(buffer)) {
    throw new ERR_INVALID_ARG_TYPE('buffer', ['Buffer', 'TypedArray', 'DataView'], buffer);
  }
  const [off, len] = resolveFillRange(buffer, offset, size);
  const [ok, errMsg, bytes] = hostRandomBytes(len);
  if (!ok) {
    throw new Error(errMsg);
  }
  const view = new Uint8Array(buffer.buffer, buffer.byteOffset + off, len);
  for (let i = 0; i < len; i++) {
    view[i] = bytes[i];
  }
  return buffer;
}

export function randomFill<T extends ArrayBufferView>(
  buffer: T,
  offsetOrCb: number | ((err: Error | null, buf: T) => void),
  sizeOrCb?: number | ((err: Error | null, buf: T) => void),
  maybeCb?: (err: Error | null, buf: T) => void,
): void {
  if (!isArrayBufferView(buffer)) {
    throw new ERR_INVALID_ARG_TYPE('buffer', ['Buffer', 'TypedArray', 'DataView'], buffer);
  }
  let offset: number | undefined;
  let size: number | undefined;
  let callback: (err: Error | null, buf: T) => void;

  if (typeof offsetOrCb === 'function') {
    callback = offsetOrCb;
  } else if (typeof sizeOrCb === 'function') {
    offset = offsetOrCb;
    callback = sizeOrCb;
  } else if (typeof maybeCb === 'function') {
    offset = offsetOrCb;
    size = sizeOrCb;
    callback = maybeCb;
  } else {
    throw new ERR_INVALID_ARG_TYPE('callback', 'Function', maybeCb);
  }

  const [off, len] = resolveFillRange(buffer, offset, size);
  const [ok, errMsg, bytes] = hostRandomBytes(len);
  if (!ok) {
    process.nextTick(callback, new Error(errMsg), buffer);
    return;
  }
  const view = new Uint8Array(buffer.buffer, buffer.byteOffset + off, len);
  for (let i = 0; i < len; i++) {
    view[i] = bytes[i];
  }
  process.nextTick(callback, null, buffer);
}

const HEX_CHARS = '0123456789abcdef';

export function randomUUID(options?: { disableEntropyCache?: boolean }): string {
  if (options !== undefined) {
    if (options === null || typeof options !== 'object') {
      throw new ERR_INVALID_ARG_TYPE('options', 'Object', options);
    }
    if (
      options.disableEntropyCache !== undefined &&
      typeof options.disableEntropyCache !== 'boolean'
    ) {
      throw new ERR_INVALID_ARG_TYPE(
        'options.disableEntropyCache',
        'boolean',
        options.disableEntropyCache,
      );
    }
  }
  const [ok, errMsg, bytes] = hostRandomBytes(16);
  if (!ok) {
    throw new Error(errMsg);
  }
  // RFC 4122 version 4
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;

  let out = '';
  for (let i = 0; i < 16; i++) {
    if (i === 4 || i === 6 || i === 8 || i === 10) {
      out += '-';
    }
    const b = bytes[i];
    out += HEX_CHARS[(b >> 4) & 0x0f] + HEX_CHARS[b & 0x0f];
  }
  return out;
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
  if (!isArrayBufferView(typedArray)) {
    throw new ERR_INVALID_ARG_TYPE('typedArray', 'TypedArray', typedArray);
  }
  if (typedArray.byteLength > 65536) {
    throw new ERR_OUT_OF_RANGE('typedArray.byteLength', '<= 65536', typedArray.byteLength);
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
): [number[], number[], number, number, string] {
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
): [string, number[], number[], number[], number] {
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
  const u8 = new Uint8Array(out.length);
  for (let i = 0; i < out.length; i++) {
    u8[i] = out[i];
  }
  return u8.buffer;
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
          const u8 = new Uint8Array(out.length);
          for (let i = 0; i < out.length; i++) {
            u8[i] = out[i];
          }
          callback(null, u8.buffer);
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

export class KeyObject {
  _keyData: Buffer;
  type: 'secret' | 'public' | 'private';

  constructor(type: 'secret' | 'public' | 'private', keyData: Buffer) {
    this.type = type;
    this._keyData = keyData;
  }

  get symmetricKeySize(): number | undefined {
    return this.type === 'secret' ? this._keyData.length : undefined;
  }

  export(options?: { format?: string }): Buffer | { kty: string; k: string } {
    if (options?.format === 'jwk') {
      return { kty: 'oct', k: this._keyData.toString('base64url') };
    }
    return Buffer.from(this._keyData);
  }

  equals(other: KeyObject): boolean {
    if (!(other instanceof KeyObject)) {
      throw new ERR_INVALID_ARG_TYPE('otherKeyObject', 'KeyObject', other);
    }
    return this.type === other.type &&
      this._keyData.length === other._keyData.length &&
      timingSafeEqual(this._keyData, other._keyData);
  }
}

export class SecretKeyObject extends KeyObject {
  constructor(keyData: Buffer) {
    super('secret', keyData);
  }
}

export function createSecretKey(key: BinaryLike, encoding?: string): KeyObject {
  const buf = toBuffer(key, 'key', encoding);
  return new SecretKeyObject(Buffer.from(buf));
}

export const constants = ObjectFreeze({});

import { CryptoKey, SubtleCrypto, subtle } from 'node:internal/crypto/webcrypto';
import {
  DiffieHellman,
  DiffieHellmanGroup,
  createDiffieHellman,
  createDiffieHellmanGroup,
  getDiffieHellman,
} from 'node:internal/crypto/diffiehellman';

export const webcrypto = {
  getRandomValues,
  randomUUID,
  subtle,
  CryptoKey,
  SubtleCrypto,
};

export const crypto = webcrypto;
export {
  CryptoKey,
  SubtleCrypto,
  subtle,
  DiffieHellman,
  DiffieHellmanGroup,
  createDiffieHellman,
  createDiffieHellmanGroup,
  getDiffieHellman,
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
  KeyObject,
  createSecretKey,
  createHash,
  hash,
  createHmac,
  createCipheriv,
  createDecipheriv,
  getHashes,
  getCiphers,
  getCipherInfo,
  getCurves,
  getFips,
  randomBytes,
  pseudoRandomBytes,
  randomFillSync,
  randomFill,
  randomUUID,
  randomInt,
  getRandomValues,
  timingSafeEqual,
  pbkdf2Sync,
  pbkdf2,
  hkdfSync,
  hkdf,
  webcrypto,
  subtle,
  CryptoKey,
  SubtleCrypto,
  constants,
};

export { cryptoExports as 'module.exports' };
export default cryptoExports;
