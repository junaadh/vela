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
  hash as hostHash,
  hmac as hostHmac,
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
  const [ok, errMsg] = hostHash(algorithm, []);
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
  const [ok, errMsg, outBytes] = hostHash(this._algorithm, bufToBytes(combined));
  if (!ok) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_HASH_UNKNOWN', errMsg);
  }
  let result = bytesToBuffer(outBytes);
  if (this._outputLength !== undefined && this._outputLength < result.length) {
    result = result.subarray(0, this._outputLength);
  }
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
  const [ok, errMsg, outBytes] = hostHash(algorithm, bufToBytes(buf));
  if (!ok) {
    throw makeCryptoError(Error, 'ERR_CRYPTO_HASH_UNKNOWN', errMsg);
  }
  let result = bytesToBuffer(outBytes);
  if (outputLength !== undefined && outputLength < result.length) {
    result = result.subarray(0, outputLength);
  }
  return encodeDigest(result, outputEncoding);
}

export function createHmac(algorithm: string, key: BinaryLike, options?: TransformOptions): HmacInstance {
  return new Hmac(algorithm, key, options);
}

export function getHashes(): string[] {
  return hostGetHashes();
}

export function getCiphers(): string[] {
  return [];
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

export const constants = ObjectFreeze({});

export const webcrypto = {
  getRandomValues,
  randomUUID,
};

export const crypto = webcrypto;

export default {
  Hash,
  Hmac,
  createHash,
  hash,
  createHmac,
  getHashes,
  getCiphers,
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
  constants,
};
