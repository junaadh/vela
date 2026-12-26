// Ported from Node.js v26.12.1, lib/crypto.js and lib/internal/crypto/*
// (MIT: see crates/vela-node/LICENSE). `node:crypto` re-exports this module.
// The host binding is called from here.

import { Buffer, kMaxLength } from 'node:buffer';
import type { TransformOptions } from 'node:internal/streams/transform';
import { Cipheriv, Decipheriv, createCipheriv, createDecipheriv, getCipherInfo } from 'node:internal/crypto/cipher';
export { Cipheriv, Decipheriv, createCipheriv, createDecipheriv, getCipherInfo };
import { codes } from 'node:internal/errors';
import { getOptionValue } from 'node:internal/options';
import { validateBoolean, validateInt32, validateNumber, validateObject, validateUint32 } from 'node:internal/validators';
import { generatePrime, generatePrimeSync, checkPrime, checkPrimeSync } from 'node:internal/crypto/random';
import { createMac, getMacs } from 'node:internal/crypto/provider_mac';
export { createMac, getMacs };
import { pbkdf2, pbkdf2Sync } from 'node:internal/crypto/pbkdf2';
import { hkdf, hkdfSync } from 'node:internal/crypto/hkdf';
export { pbkdf2, pbkdf2Sync, hkdf, hkdfSync };
import {
  Hash as HashImpl, Hmac as HmacImpl, hash,
} from 'node:internal/crypto/hash';
import type { HashConstructor, HashInstance, HashOptions, HmacConstructor, HmacInstance } from 'node:internal/crypto/hash';
export type { HashConstructor, HashInstance, HashOptions, HmacConstructor, HmacInstance };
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
  randomBytes as hostRandomBytes,
  randomUUID as hostRandomUUID,
  timingSafeEqual as hostTimingSafeEqual,
} from 'vela:node/crypto';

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
  String,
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

function bufToBytes(buf: Buffer | Uint8Array): Uint8Array {
  return buf;
}

function bytesToBuffer(bytes: Uint8Array): Buffer {
  return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

const hashCallable: (...args: never[]) => unknown = HashImpl as (...args: never[]) => unknown;
export const Hash: HashConstructor = deprecate(
  hashCallable,
  'crypto.Hash constructor is deprecated.',
  'DEP0179',
) as HashConstructor;

export function createHash(algorithm: string, options?: HashOptions): HashInstance {
  return new HashImpl(algorithm, options);
}

export { hash };

const hmacCallable: (...args: never[]) => unknown = HmacImpl as (...args: never[]) => unknown;
export const Hmac: HmacConstructor = deprecate(
  hmacCallable,
  'crypto.Hmac constructor is deprecated.',
  'DEP0181',
) as HmacConstructor;

export function createHmac(algorithm: string, key: unknown,
  options?: TransformOptions & { encoding?: string }): HmacInstance {
  return new HmacImpl(algorithm, key, options);
}

export function getHashes(): string[] {
  return hostGetHashes();
}

export function getCiphers(): string[] {
  return hostGetCiphers();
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
  prepareSecretKey,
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
const cipherListProperty = { __proto__: null, writable: true, configurable: true, enumerable: true };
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
  // What it is depends on the command line, which is read when it is asked for.
  get defaultCipherList(): string {
    const value = String(getOptionValue('--tls-cipher-list'));
    ObjectDefineProperty(this, 'defaultCipherList', { ...cipherListProperty, value });
    return value;
  },
  set defaultCipherList(value: string) {
    ObjectDefineProperty(this, 'defaultCipherList', { ...cipherListProperty, value });
  },
};

import { Crypto, crypto as webcryptoInstance, CryptoKey, SubtleCrypto, subtle } from 'node:internal/crypto/webcrypto';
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

const webcryptoObject = webcryptoInstance as Crypto & {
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
