// Ported from Node.js v26.12.1, lib/internal/crypto/sig.js and cipher.js, their parts for
// asymmetric keys (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { codes } from 'node:internal/errors';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';
import {
  children, greater, integers, magnitude, part, read, signatureFromDer, signatureToDer, spkiBits,
} from 'node:internal/crypto/der';
import { validateFunction, validateString } from 'node:internal/validators';
import Writable from 'node:internal/streams/writable';
import type { Writable as WritableStream, WritableOptions } from 'node:internal/streams/writable';
import { createHashHandle } from 'node:internal/crypto/hash';
import type { HashHandle } from 'node:internal/crypto/hash';
import * as dsa from 'node:internal/crypto/dsa';
import { isKeyObject, kConsumePrivate, kConsumePublic, readKey } from 'node:internal/crypto/keys';
import { codedError, integerOf, opensslError, pssDigest } from 'node:internal/crypto/pkey';
import type { KeyObjectHandle } from 'node:internal/crypto/pkey';
import { getBytes } from 'node:internal/crypto/util';
import {
  ecCurve as hostEcCurve,
  keySign,
  keyVerify,
  bnModPow,
  rsaCrypt as hostRsaCrypt,
  rsaSign as hostRsaSign,
  rsaVerify as hostRsaVerify,
} from 'vela:node/crypto';

const {
  ArrayPrototypeIncludes,
  StringPrototypeStartsWith,
  StringPrototypeToLowerCase,
  BigInt,
  Number,
  Error,
  ObjectSetPrototypeOf,
  Uint8Array,
} = primordials;

const { ERR_INVALID_ARG_TYPE, ERR_INVALID_ARG_VALUE } = codes;

function numsToBuf(nums: Uint8Array): Buffer {
  return Buffer.from(nums.buffer, nums.byteOffset, nums.byteLength);
}

// Every hash OpenSSL signs ECDSA with, by its name in lower case without "rsa-".
const kEcDigests = [
  'md5', 'sha1', 'sha224', 'sha256', 'sha384', 'sha512', 'sha-1', 'sha-224', 'sha-256', 'sha-384', 'sha-512',
  'sha512-224', 'sha512-256', 'sha-512/224', 'sha-512/256', 'sha512/224', 'sha512/256',
  'sha3-224', 'sha3-256', 'sha3-384', 'sha3-512',
];

// Of those, the ones RSA is not used with here.
const kNotRsaDigests = ['md5', 'sha512-224', 'sha512-256', 'sha-512/224', 'sha-512/256', 'sha512/224', 'sha512/256'];

function ecDigest(algorithm: string): string | undefined {
  let digest = primordials.StringPrototypeToLowerCase(algorithm);
  if (primordials.StringPrototypeStartsWith(digest, 'rsa-')) digest = primordials.StringPrototypeSlice(digest, 4);
  if (digest === 'dss1') return 'sha1';
  return ArrayPrototypeIncludes(kEcDigests, digest) ? digest : undefined;
}

function unsupportedForKeytype(): Error {
  return opensslError('03000096', 'digital envelope routines', 'operation not supported for this keytype',
    'ERR_OSSL_EVP_OPERATION_NOT_SUPPORTED_FOR_THIS_KEYTYPE');
}

// OpenSSL reports this one without a stack of errors.
function unsupportedPadding(): Error {
  return codedError(Error, 'ERR_OSSL_ILLEGAL_OR_UNSUPPORTED_PADDING_MODE',
    'error:1C8000A5:Provider routines::illegal or unsupported padding mode');
}

function signatureAlgorithm(algorithm: string | null, key: KeyObjectHandle): string {
  const type = key.kind;
  if (type === 'ed25519') {
    if (algorithm == null) return 'ed25519';
    throw opensslError('1C80007A', 'Provider routines', 'invalid digest', 'ERR_OSSL_INVALID_DIGEST');
  }
  if (type === 'x25519') {
    throw unsupportedForKeytype();
  }
  // An EC, DSA or RSA key signs with SHA-256 unless told otherwise.
  if (algorithm == null && (type === 'ec' || type === 'dsa' || type === 'rsa' || type === 'rsa-pss')) return 'sha256';
  if (typeof algorithm === 'string' && (type === 'ec' || type === 'dsa')) {
    const digest = ecDigest(algorithm);
    if (type === 'dsa' && (digest === 'md5' || StringPrototypeStartsWith(StringPrototypeToLowerCase(algorithm), 'shake'))) {
      throw opensslError('1C8000AE', 'Provider routines', 'digest not allowed', 'ERR_OSSL_DIGEST_NOT_ALLOWED');
    }
    if (digest !== undefined) return digest;
  }
  if (typeof algorithm === 'string' && (type === 'rsa' || type === 'rsa-pss')) {
    const digest = ecDigest(algorithm);
    if (digest !== undefined && !ArrayPrototypeIncludes(kNotRsaDigests, digest)) return digest;
  }
  if (typeof algorithm === 'string') throw new codes.ERR_CRYPTO_INVALID_DIGEST(algorithm);
  throw new ERR_INVALID_ARG_VALUE('algorithm', algorithm);
}

function checkSignDigest(algorithm: string): void {
  if (ecDigest(algorithm) !== undefined) return;
  const digest = primordials.StringPrototypeToLowerCase(algorithm).replace(/-/g, '');
  if (digest === 'sha1' || digest === 'sha256' || digest === 'sha384' || digest === 'sha512' || digest === 'sha512256') return;
  throw new codes.ERR_CRYPTO_INVALID_DIGEST(algorithm);
}

/** A digest by the name the host hashes with. */
function hostName(digest: string): string {
  return digest.replace('sha-', 'sha').replace('/', '-');
}

/** Whether an ECDSA or DSA signature is `r` and `s` side by side rather than DER. */
function isP1363(options: KeyOptions): boolean {
  const { dsaEncoding } = options;
  if (dsaEncoding === undefined || dsaEncoding === 'der') return false;
  if (dsaEncoding === 'ieee-p1363') return true;
  throw new ERR_INVALID_ARG_VALUE('options.dsaEncoding', dsaEncoding);
}

// The bytes of `r`, and of `s`, for a key of the curve of `spki`.
function scalarSize(spki: Uint8Array): number {
  const curve = hostEcCurve(spki);
  return curve === 'secp384r1' ? 48 : curve === 'secp521r1' ? 66 : 32;
}

// What OpenSSL only finds when it runs the job reaches the callback, if there is one.
function atRun<T>(check: () => T, callback: unknown): () => T {
  try {
    const value = check();
    return () => value;
  } catch (error) {
    if (callback === undefined) throw error;
    return () => { throw error; };
  }
}

function oneShot<T>(operation: () => T, callback?: (err: unknown, value?: T) => void): T | undefined {
  if (callback === undefined) return operation();
  validateFunction(callback, 'callback');
  process.nextTick(() => {
    let result;
    try { result = operation(); } catch (err) { callback(err); return; }
    callback(null, result);
  });
}

const RSA_PKCS1_PADDING = 1;
const RSA_PKCS1_PSS_PADDING = 6;
const RSA_PSS_SALTLEN_DIGEST = -1;
const RSA_PSS_SALTLEN_MAX_SIGN = -2;
const RSA_PSS_SALTLEN_AUTO = -2;

interface KeyOptions {
  key: unknown;
  padding?: number;
  saltLength?: number;
  context?: Uint8Array;
  dsaEncoding?: unknown;
}

function rejectUnsupportedContext(options: KeyOptions): void {
  if (options.context !== undefined && options.context.byteLength > 0) {
    throw codedError(Error, 'ERR_CRYPTO_OPERATION_FAILED', 'Context parameter is unsupported');
  }
}

function keyOptions(key: unknown): KeyOptions {
  if (key && typeof key === 'object' && !isKeyObject(key) && 'key' in (key as Record<string, unknown>)) {
    return key as KeyOptions;
  }
  return { key };
}

function rsaDigest(digest: string, options: KeyOptions, verifyMode: boolean, key: KeyObjectHandle):
  { hash: string; salt: number } {
  const pss = key.kind === 'rsa-pss';
  if (key.pss !== undefined && pssDigest(digest) !== key.pss.hashAlgorithm) {
    throw opensslError('1C8000AE', 'Provider routines', 'digest not allowed', 'ERR_OSSL_DIGEST_NOT_ALLOWED');
  }
  if (options.padding !== undefined && (typeof options.padding !== 'number' || options.padding !== (options.padding >> 0))) {
    throw new ERR_INVALID_ARG_VALUE('options.padding', options.padding);
  }
  const padding = options.padding ?? (pss ? RSA_PKCS1_PSS_PADDING : verifyMode ? undefined : RSA_PKCS1_PADDING);
  if (pss && padding !== RSA_PKCS1_PSS_PADDING) {
    throw unsupportedPadding();
  }
  if (padding !== undefined && padding !== RSA_PKCS1_PADDING && padding !== RSA_PKCS1_PSS_PADDING) {
    if (padding === 4) {
      throw unsupportedPadding();
    }
    throw new ERR_INVALID_ARG_VALUE('options.padding', padding);
  }
  if (options.saltLength !== undefined && (typeof options.saltLength !== 'number' || options.saltLength !== (options.saltLength >> 0))) {
    throw new ERR_INVALID_ARG_VALUE('options.saltLength', options.saltLength);
  }
  if (padding === RSA_PKCS1_PSS_PADDING) {
    const salt = options.saltLength ?? key.pss?.saltLength ??
      (verifyMode ? RSA_PSS_SALTLEN_AUTO : RSA_PSS_SALTLEN_MAX_SIGN);
    return { hash: `pss-${digest}`, salt };
  }
  return { hash: digest, salt: RSA_PSS_SALTLEN_DIGEST };
}

function byteView(data: Uint8Array): Uint8Array {
  if (data instanceof Uint8Array) return data;
  if (isArrayBufferView(data)) {
    const view = data as ArrayBufferView;
    return new Uint8Array(view.buffer, view.byteOffset, view.byteLength);
  }
  if (isAnyArrayBuffer(data)) return new Uint8Array(data);
  throw new ERR_INVALID_ARG_TYPE('data', ['Buffer', 'TypedArray', 'DataView', 'ArrayBuffer'], data);
}

export function sign(algorithm: string | null | undefined, data: unknown, key: unknown,
  callback?: (err: unknown, sig?: Buffer) => void) {
  if (algorithm != null) validateString(algorithm, 'algorithm');
  if (callback !== undefined) validateFunction(callback, 'callback');
  return signMessage(algorithm ?? null, getBytes(data, 'data'), false, key, callback);
}

/** With `prehashed`, `data` is the digest `algorithm` gave of the message. */
function signMessage(algorithm: string | null, data: Uint8Array, prehashed: boolean, key: unknown,
  callback?: (err: unknown, sig?: Buffer) => void) {
  if (!key) throw new codes.ERR_CRYPTO_SIGN_KEY_REQUIRED();
  const options = keyOptions(key);
  const context = atRun(() => rejectUnsupportedContext(options), callback);
  const privateKey = readKey(key, kConsumePrivate);
  const p1363 = isP1363(options);
  const chosenDigest = atRun(() => signatureAlgorithm(algorithm, privateKey), callback);
  const bytes = byteView(data);
  return oneShot(() => {
    context();
    const digest = chosenDigest();
    const rsa = privateKey.kind === 'rsa' || privateKey.kind === 'rsa-pss';
    const chosen = rsa ? rsaDigest(digest, options, false, privateKey) : { hash: digest, salt: 0 };
    const signature = rsa
      ? hostRsaSign(chosen.hash, privateKey.data, bytes, chosen.salt, prehashed)
      : privateKey.kind === 'dsa' ? dsa.sign(hostName(digest), privateKey.data, bytes, prehashed)
        : keySign(digest, privateKey.data, bytes, prehashed);
    if (!signature.length) throw new Error('Signing failed');
    if (privateKey.kind === 'dsa') return numsToBuf(p1363 ? signature : signatureToDer(signature));
    if (p1363 && privateKey.kind === 'ec') {
      return numsToBuf(signatureFromDer(signature, scalarSize(privateKey.spki as Uint8Array)));
    }
    return numsToBuf(signature);
  }, callback);
}

export function verify(algorithm: string | null | undefined, data: unknown, key: unknown, signature: unknown,
  callback?: (err: unknown, ok?: boolean) => void) {
  if (algorithm != null) validateString(algorithm, 'algorithm');
  if (callback !== undefined) validateFunction(callback, 'callback');
  return verifyMessage(algorithm ?? null, getBytes(data, 'data'), false, key, signature, callback);
}

function verifyMessage(algorithm: string | null, data: Uint8Array, prehashed: boolean, key: unknown,
  signature: unknown, callback?: (err: unknown, ok?: boolean) => void) {
  const options = keyOptions(key);
  const context = atRun(() => rejectUnsupportedContext(options), callback);
  const sig = getBytes(signature, 'signature');
  const publicKey = readKey(key, kConsumePublic);
  const p1363 = isP1363(options);
  const chosenDigest = atRun(() => signatureAlgorithm(algorithm, publicKey), callback);
  const bytes = byteView(data);
  return oneShot(() => {
    context();
    const digest = chosenDigest();
    const rsa = publicKey.kind === 'rsa' || publicKey.kind === 'rsa-pss';
    if (p1363 && publicKey.kind === 'ec') {
      if (sig.length !== 2 * scalarSize(publicKey.data)) return false;
      return keyVerify(digest, publicKey.data, bytes, signatureToDer(sig), prehashed);
    }
    if (publicKey.kind === 'dsa') {
      const spki = publicKey.publicHandle().data;
      const size = dsa.scalarSize(spki);
      let raw = sig;
      if (!p1363) {
        // Only the DER of the two numbers is a signature.
        try {
          raw = signatureFromDer(sig, size);
          if (Buffer.compare(signatureToDer(raw), sig) !== 0) return false;
        } catch {
          return false;
        }
      }
      return raw.length === 2 * size &&
        dsa.verify(hostName(digest), spki, bytes, part(raw, 0, size), part(raw, size), prehashed);
    }
    if (!rsa) return keyVerify(digest, publicKey.data, bytes, sig, prehashed);
    const chosen = rsaDigest(digest, options, true, publicKey);
    return hostRsaVerify(chosen.hash, publicKey.data, bytes, sig, chosen.salt, prehashed);
  }, callback);
}

interface CryptOptions {
  key: unknown;
  padding?: number;
  oaepHash?: unknown;
  mgf1Hash?: unknown;
  oaepLabel?: unknown;
  encoding?: string;
}

function oaepLabelBytes(label: unknown, encoding: string | undefined): Uint8Array {
  if (typeof label === 'string') {
    return Buffer.from(label, encoding === 'buffer' ? 'utf8' : encoding);
  }
  if (isArrayBufferView(label)) return new Uint8Array(label.buffer, label.byteOffset, label.byteLength);
  if (isAnyArrayBuffer(label)) return new Uint8Array(label);
  throw new ERR_INVALID_ARG_TYPE('key.oaepLabel', ['string', 'ArrayBuffer', 'Buffer', 'TypedArray', 'DataView'], label);
}

// The host hashes OAEP with these.
function checkOaepDigest(name: string): string {
  const canonical = pssDigest(name) ?? StringPrototypeToLowerCase(name);
  if (!ArrayPrototypeIncludes(
    ['sha1', 'sha224', 'sha256', 'sha384', 'sha512', 'sha3-224', 'sha3-256', 'sha3-384', 'sha3-512'], canonical)) {
    throw codedError(Error, 'ERR_OSSL_EVP_INVALID_DIGEST', 'Invalid digest used');
  }
  return canonical;
}

/** The data of an RSA operation; a string is read in the `encoding` given with the key. */
function inputBytes(key: unknown, buffer: unknown): Uint8Array {
  const { encoding } = keyOptions(key) as { encoding?: string };
  if (typeof buffer === 'string') return Buffer.from(buffer, encoding === 'buffer' ? 'utf8' : encoding);
  if (isArrayBufferView(buffer) || isAnyArrayBuffer(buffer)) return byteView(buffer as Uint8Array);
  throw new ERR_INVALID_ARG_TYPE('buffer', ['string', 'ArrayBuffer', 'Buffer', 'TypedArray', 'DataView'], buffer);
}

/** RSA on the number that `buffer` is, as long as the modulus, with no padding. */
function unpadded(key: KeyObjectHandle, buffer: Uint8Array, encrypt: boolean): Buffer {
  const numbers = integers(encrypt ? spkiBits(key.data) : children(read(key.data).body)[2].body);
  // `n, e` of a public key; the version, `n, e, d` of a private one.
  const modulus = magnitude(numbers[encrypt ? 0 : 1]);
  const exponent = magnitude(numbers[encrypt ? 1 : 3]);
  if (buffer.length !== modulus.length) {
    throw buffer.length > modulus.length
      ? opensslError('0200006E', 'rsa routines', 'data too large for key size',
        'ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_KEY_SIZE')
      : opensslError('0200007A', 'rsa routines', 'data too small for key size',
        'ERR_OSSL_RSA_DATA_TOO_SMALL_FOR_KEY_SIZE');
  }
  if (!greater(modulus, magnitude(buffer))) {
    throw opensslError('02000084', 'rsa routines', 'data too large for modulus',
      'ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_MODULUS');
  }
  const out = Buffer.alloc(modulus.length);
  const result = magnitude(bnModPow(buffer, exponent, modulus) as Uint8Array);
  out.set(result, modulus.length - result.length);
  return out;
}

function crypt(input: unknown, buffer: Uint8Array, encrypt: boolean): Buffer {
  let padding = 4;
  let oaepHash = 'sha1';
  let label: Uint8Array = new Uint8Array(0);
  let mgfHash: string | undefined;
  if (input !== null && typeof input === 'object' && !isKeyObject(input) && 'key' in (input as CryptOptions)) {
    const options = input as CryptOptions;
    if (options.padding !== undefined) padding = options.padding;
    if (options.oaepHash !== undefined) {
      validateString(options.oaepHash, 'key.oaepHash');
      oaepHash = options.oaepHash as string;
    }
    if (options.mgf1Hash !== undefined) {
      validateString(options.mgf1Hash, 'key.mgf1Hash');
      mgfHash = options.mgf1Hash as string;
    }
    if (options.oaepLabel !== undefined) label = oaepLabelBytes(options.oaepLabel, options.encoding);
  }
  const oaep = padding !== RSA_PKCS1_PADDING && padding !== kNoPadding;
  if (oaep) {
    oaepHash = checkOaepDigest(oaepHash);
    if (mgfHash !== undefined) mgfHash = checkOaepDigest(mgfHash);
  }
  const material = readKey(input, encrypt ? kConsumePublic : kConsumePrivate);
  if (material.kind === 'rsa-pss') throw unsupportedForKeytype();
  if (material.kind === 'dsa') {
    throw opensslError('0308010C', 'digital envelope routines', 'unsupported', 'ERR_OSSL_EVP_UNSUPPORTED');
  }
  if (padding === kNoPadding) return unpadded(material, buffer, encrypt);
  const [ok, bytes] = hostRsaCrypt(material.data, buffer, encrypt, oaep, oaepHash, label, mgfHash ?? oaepHash);
  if (!ok) {
    if (encrypt) {
      throw opensslError('0200006E', 'rsa routines', 'data too large for key size',
        'ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_KEY_SIZE');
    }
    throw oaep
      ? opensslError('02000079', 'rsa routines', 'oaep decoding error', 'ERR_OSSL_RSA_OAEP_DECODING_ERROR')
      : opensslError('0200009F', 'rsa routines', 'pkcs decoding error', 'ERR_OSSL_RSA_PKCS_DECODING_ERROR');
  }
  return numsToBuf(bytes);
}

export function publicEncrypt(key: unknown, buffer: unknown): Buffer {
  return crypt(key, inputBytes(key, buffer), true);
}

export function privateDecrypt(key: unknown, buffer: unknown): Buffer {
  return crypt(key, inputBytes(key, buffer), false);
}

const kNoPadding = 3;

function rawPadding(input: unknown, name: string): void {
  const padding = keyOptions(input).padding;
  if (padding !== undefined && padding !== RSA_PKCS1_PADDING) {
    throw new ERR_INVALID_ARG_VALUE(`${name}.padding`, padding, padding === kNoPadding ? 'is not supported' : undefined);
  }
}

export function privateEncrypt(key: unknown, buffer: unknown): Buffer {
  rawPadding(key, 'key');
  const material = readKey(key, kConsumePrivate);
  if (material.kind !== 'rsa') throw unsupportedForKeytype();
  const out = hostRsaSign('raw', material.data, inputBytes(key, buffer), 0, false);
  if (!out.length) {
    throw opensslError('0200006E', 'rsa routines', 'data too large for key size',
      'ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_KEY_SIZE');
  }
  return numsToBuf(out);
}

// The inverse uses only the public key, so it is done here.
export function publicDecrypt(key: unknown, buffer: unknown): Buffer {
  rawPadding(key, 'key');
  const material = readKey(key, kConsumePublic);
  if (material.kind !== 'rsa') throw unsupportedForKeytype();
  const numbers = integers(spkiBits(material.data));
  const modulus = integerOf(numbers[0]);
  let exponent = integerOf(numbers[1]);
  let base = integerOf(inputBytes(key, buffer));
  if (base >= modulus) {
    throw opensslError('02000084', 'rsa routines', 'data too large for modulus',
      'ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_MODULUS');
  }
  let result = BigInt(1);
  while (exponent > BigInt(0)) {
    if (exponent & BigInt(1)) result = (result * base) % modulus;
    base = (base * base) % modulus;
    exponent >>= BigInt(1);
  }
  // 00 01 FF..FF 00 data, as wide as the modulus.
  const block = new Uint8Array(numbers[0].length);
  for (let i = block.length - 1; i >= 0; i--) {
    block[i] = Number(result & BigInt(0xff));
    result >>= BigInt(8);
  }
  let i = 2;
  while (i < block.length && block[i] === 0xff) i++;
  if (block[0] !== 0 || block[1] !== 1 || i < 10 || block[i] !== 0) {
    throw opensslError('0200008A', 'rsa routines', 'invalid padding', 'ERR_OSSL_RSA_INVALID_PADDING');
  }
  return Buffer.from(part(block, i + 1));
}

interface SignStream extends WritableStream {
  _algorithm: string;
  _hash: HashHandle;
  update(data: string | Uint8Array, encoding?: string): this;
  sign(key: unknown, encoding?: string): Buffer | string;
}

interface VerifyStream extends WritableStream {
  _algorithm: string;
  _hash: HashHandle;
  update(data: string | Uint8Array, encoding?: string): this;
  verify(key: unknown, signature: string | Uint8Array, encoding?: string): boolean;
}

interface SignConstructor {
  new (algorithm: string, options?: WritableOptions): SignStream;
  (algorithm: string, options?: WritableOptions): SignStream;
  readonly prototype: SignStream;
}

interface VerifyConstructor {
  new (algorithm: string, options?: WritableOptions): VerifyStream;
  (algorithm: string, options?: WritableOptions): VerifyStream;
  readonly prototype: VerifyStream;
}

/** The context `Sign` and `Verify` feed: the digest is all the key operation needs. */
function signContext(algorithm: string): HashHandle {
  const name = ecDigest(algorithm) ?? primordials.StringPrototypeToLowerCase(algorithm).replace(/-/g, '');
  return createHashHandle(name === 'sha512256' ? 'sha512-256' : name, -1);
}

function updateContext(hash: HashHandle, data: string | Uint8Array, encoding?: string): void {
  if (typeof data !== 'string' && !isArrayBufferView(data)) {
    throw new ERR_INVALID_ARG_TYPE('data', ['string', 'Buffer', 'TypedArray', 'DataView'], data);
  }
  hash.update(data, encoding || 'utf8');
}

/** The digest of what was given so far, the context going on. */
function digestSoFar(hash: HashHandle): Buffer {
  return hash.copy(-1).digest();
}

function chunkOf(data: string | Uint8Array, encoding?: string): Buffer {
  if (typeof data === 'string') return Buffer.from(data, encoding || 'utf8');
  if (Buffer.isBuffer(data)) return data;
  if (isArrayBufferView(data)) return Buffer.from(data.buffer, data.byteOffset, data.byteLength);
  throw new ERR_INVALID_ARG_TYPE('data', ['string', 'Buffer', 'TypedArray', 'DataView'], data);
}

export const Sign: SignConstructor = function (
  this: SignStream | undefined,
  algorithm: string,
  options?: WritableOptions,
): SignStream {
  if (!(this instanceof Sign)) return new Sign(algorithm, options);
  validateString(algorithm, 'algorithm');
  checkSignDigest(algorithm);
  Writable.call(this, options);
  this._algorithm = algorithm;
  this._hash = signContext(algorithm);
  return this;
} as SignConstructor;

ObjectSetPrototypeOf(Sign.prototype, Writable.prototype);
ObjectSetPrototypeOf(Sign, Writable);

Sign.prototype._write = function _write(this: SignStream, chunk: unknown, encoding: string, callback: (err?: Error | null) => void): void {
  this.update(chunk as string | Uint8Array, encoding);
  callback();
};

Sign.prototype.update = function update(this: SignStream, data: string | Uint8Array, encoding?: string): SignStream {
  updateContext(this._hash, data, encoding);
  return this;
};

Sign.prototype.sign = function signChunk(this: SignStream, key: unknown, encoding?: string): Buffer | string {
  const signature = signMessage(this._algorithm, digestSoFar(this._hash), true, key) as Buffer;
  if (encoding && encoding !== 'buffer') return signature.toString(encoding);
  return signature;
};

export const Verify: VerifyConstructor = function (
  this: VerifyStream | undefined,
  algorithm: string,
  options?: WritableOptions,
): VerifyStream {
  if (!(this instanceof Verify)) return new Verify(algorithm, options);
  validateString(algorithm, 'algorithm');
  checkSignDigest(algorithm);
  Writable.call(this, options);
  this._algorithm = algorithm;
  this._hash = signContext(algorithm);
  return this;
} as VerifyConstructor;

ObjectSetPrototypeOf(Verify.prototype, Writable.prototype);
ObjectSetPrototypeOf(Verify, Writable);

Verify.prototype._write = function _write(this: VerifyStream, chunk: unknown, encoding: string, callback: (err?: Error | null) => void): void {
  this.update(chunk as string | Uint8Array, encoding);
  callback();
};
Verify.prototype.update = function update(this: VerifyStream, data: string | Uint8Array, encoding?: string): VerifyStream {
  updateContext(this._hash, data, encoding);
  return this;
};

Verify.prototype.verify = function verifyChunk(
  this: VerifyStream,
  key: unknown,
  signature: string | Uint8Array,
  encoding?: string,
): boolean {
  const bytes = typeof signature === 'string' ? Buffer.from(signature, encoding || 'utf8') : chunkOf(signature);
  return verifyMessage(this._algorithm, digestSoFar(this._hash), true, key, bytes) as boolean;
};

export function createSign(algorithm: string, options?: WritableOptions): SignStream {
  return new Sign(algorithm, options);
}

export function createVerify(algorithm: string, options?: WritableOptions): VerifyStream {
  return new Verify(algorithm, options);
}
