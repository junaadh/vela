// Ported from Node.js v26.12.1, lib/internal/crypto/webcrypto.js (MIT: see crates/vela-node/LICENSE).

import { customInspectSymbol, defineToStringTag, makeEnumerable } from 'node:internal/util';
import { inspect } from 'node:util';
import { codes } from 'node:internal/errors';
import { messaging_copy_symbol } from 'node:internal/per_context/domexception';
import { Buffer } from 'node:buffer';
import {
  hash as hostHash,
  hmac as hostHmac,
  randomBytes as hostRandomBytes,
  timingSafeEqual as hostTimingSafeEqual,
  pbkdf2Sync as hostPbkdf2Sync,
  hkdfSync as hostHkdfSync,
  cipherCreate as hostCipherCreate,
  cipherUpdate as hostCipherUpdate,
  cipherFinal as hostCipherFinal,
  cipherSetAAD as hostCipherSetAAD,
  cipherSetAuthTag as hostCipherSetAuthTag,
  cipherGetAuthTag as hostCipherGetAuthTag,
  keyParsePrivate as hostKeyParsePrivate,
  keyParsePublic as hostKeyParsePublic,
  rsaCrypt as hostRsaCrypt,
  rsaDetails as hostRsaDetails,
} from 'vela:node/crypto';

const {
  ArrayIsArray,
  ArrayPrototypeIncludes,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  JSONParse,
  JSONStringify,
  NumberIsFinite,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectFreeze,
  PromiseReject,
  PromiseResolve,
  String,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  Symbol,
  Uint8Array,
} = primordials;
const { ERR_ILLEGAL_CONSTRUCTOR, ERR_INVALID_THIS } = codes;

function domError(message: string, name: string): Error {
  return new DOMException(message, name);
}

function toBytes(data: unknown): Uint8Array {
  if (data instanceof ArrayBuffer || data instanceof SharedArrayBuffer) {
    return new Uint8Array(data);
  }
  if (ArrayBuffer.isView(data)) {
    return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  }
  throw new TypeError('Expected BufferSource');
}

function bytesToArrayBuffer(bytes: Uint8Array): ArrayBuffer {
  if (bytes.byteOffset === 0 && bytes.byteLength === bytes.buffer.byteLength) {
    return bytes.buffer as ArrayBuffer;
  }
  return bytes.slice().buffer as ArrayBuffer;
}

function concatToArrayBuffer(a: Uint8Array, b: Uint8Array): ArrayBuffer {
  const out = new Uint8Array(a.byteLength + b.byteLength);
  out.set(a, 0);
  out.set(b, a.byteLength);
  return out.buffer as ArrayBuffer;
}

function exponentBytes(exponent: string): Uint8Array {
  let value = BigInt(exponent);
  const bytes: number[] = [];
  while (value > 0n) {
    bytes.push(Number(value & 0xffn));
    value >>= 8n;
  }
  bytes.reverse();
  return new Uint8Array(bytes.length === 0 ? [0] : bytes);
}

function importRsaOaep(
  format: 'spki' | 'pkcs8',
  keyData: unknown,
  alg: { name: string; [k: string]: unknown },
  extractable: boolean,
  keyUsages: string[],
): CryptoKey {
  const der = toBytes(keyData);
  const hash = normalizeAlg(alg.hash);
  let spki: Uint8Array;
  let material: Uint8Array;
  let type: 'public' | 'private';
  if (format === 'spki') {
    const [ok, , parsed] = hostKeyParsePublic(der);
    if (!ok) throw domError('Invalid key data', 'DataError');
    spki = parsed;
    material = parsed;
    type = 'public';
  } else {
    const [ok, , pkcs8, parsedSpki] = hostKeyParsePrivate(der);
    if (!ok) throw domError('Invalid key data', 'DataError');
    spki = parsedSpki;
    material = pkcs8;
    type = 'private';
  }
  const [detailsOk, modulusLength, exponent] = hostRsaDetails(spki);
  if (!detailsOk) throw domError('Invalid key data', 'DataError');
  return createKey(type, extractable, {
    name: 'RSA-OAEP',
    modulusLength,
    publicExponent: exponentBytes(exponent),
    hash: { name: StringPrototypeToUpperCase(hash.name) },
  }, keyUsages, material);
}

function rsaOaepCrypt(key: CryptoKey, data: Uint8Array, encrypt: boolean): ArrayBuffer {
  if (StringPrototypeToUpperCase(String(key.algorithm.name)) !== 'RSA-OAEP') {
    throw domError('Key algorithm mismatch', 'InvalidAccessError');
  }
  if (encrypt && key.type !== 'public') {
    throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
  }
  if (!encrypt && key.type !== 'private') {
    throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
  }
  const hash = normalizeHashName(key.algorithm.hash);
  const [ok, bytes] = hostRsaCrypt(rawKey(key), data, encrypt, true, hash);
  if (!ok) throw domError('The operation failed for an operation-specific reason', 'OperationError');
  return bytesToArrayBuffer(bytes);
}

function normalizeAlg(alg: unknown): { name: string; [k: string]: unknown } {
  if (typeof alg === 'string') {
    return { name: alg };
  }
  if (alg && typeof alg === 'object' && 'name' in alg) {
    return alg as { name: string; [k: string]: unknown };
  }
  throw new TypeError('Invalid algorithm');
}

function normalizeHashName(alg: unknown): string {
  const name = StringPrototypeToUpperCase(normalizeAlg(alg).name);
  switch (name) {
    case 'SHA-1': return 'sha1';
    case 'SHA-256': return 'sha256';
    case 'SHA-384': return 'sha384';
    case 'SHA-512': return 'sha512';
    default:
      throw domError(`Unrecognized algorithm name: ${name}`, 'NotSupportedError');
  }
}

const kConstruct: unique symbol = Symbol('kConstruct') as typeof kConstruct;
// The key's bytes, for `node:crypto`'s `KeyObject.from`.
export let rawKey: (key: CryptoKey) => Uint8Array;

export class CryptoKey {
  #type: 'secret' | 'public' | 'private';
  #extractable: boolean;
  #algorithm: Record<string, unknown>;
  #usages: string[];
  #raw: Uint8Array;

  static {
    rawKey = (key) => key.#raw;
  }

  // Made by `createKey`; a program's `createKey()` throws.
  constructor(...args: unknown[]) {
    if (args[0] !== kConstruct) throw new ERR_ILLEGAL_CONSTRUCTOR();
    this.#type = args[1] as 'secret' | 'public' | 'private';
    this.#extractable = Boolean(args[2]);
    this.#algorithm = ObjectFreeze({ ...(args[3] as object) }) as Record<string, unknown>;
    this.#usages = ObjectFreeze(ArrayPrototypeSlice(args[4] as string[])) as string[];
    this.#raw = args[5] as Uint8Array;
  }

  get type(): 'secret' | 'public' | 'private' {
    return this.#type;
  }

  get extractable(): boolean {
    return this.#extractable;
  }

  get algorithm(): Record<string, unknown> {
    return this.#algorithm;
  }

  get usages(): string[] {
    return this.#usages;
  }

  // The structured clone of a key: its own copy of all it holds.
  [messaging_copy_symbol](): CryptoKey | undefined {
    if (!(#raw in this)) return undefined;
    const algorithm = { ...this.#algorithm } as { hash?: object; publicExponent?: Uint8Array };
    if (algorithm.hash !== undefined) algorithm.hash = { ...algorithm.hash };
    if (algorithm.publicExponent !== undefined) algorithm.publicExponent = new Uint8Array(algorithm.publicExponent);
    return createKey(this.#type, this.#extractable, algorithm, this.#usages, this.#raw);
  }

  [customInspectSymbol](depth: number, options: { depth?: number | null }): unknown {
    if (depth < 0) return this;
    const inner = { ...options, depth: options.depth == null ? null : options.depth - 1 };
    return `CryptoKey ${inspect({
      type: this.#type,
      extractable: this.#extractable,
      algorithm: this.#algorithm,
      usages: this.#usages,
    }, inner)}`;
  }
}

function createKey(
  type: 'secret' | 'public' | 'private',
  extractable: boolean,
  algorithm: Record<string, unknown>,
  usages: string[],
  raw: Uint8Array,
): CryptoKey {
  return new CryptoKey(kConstruct, type, extractable, algorithm, usages, raw);
}

function checkUsage(key: CryptoKey, usage: string): void {
  if (!ArrayPrototypeIncludes(key.usages, usage)) {
    throw domError(`Key does not support ${usage}`, 'InvalidAccessError');
  }
}

// Web IDL's refusal of an argument, as Node words it.
function argumentError(method: string, message: string, code: string): TypeError {
  const error = new TypeError(`Failed to execute '${method}' on 'SubtleCrypto': ${message}`) as TypeError & { code: string };
  error.code = code;
  return error;
}

function requireCryptoKey(key: unknown, method: string, position: string): CryptoKey {
  if (!(key instanceof CryptoKey)) {
    throw argumentError(method, `${position} argument is not of type CryptoKey.`, 'ERR_INVALID_ARG_TYPE');
  }
  return key;
}

function requireKeyFormat(format: unknown, method: string): string {
  const value = String(format);
  if (value !== 'raw' && value !== 'pkcs8' && value !== 'spki' && value !== 'jwk') {
    throw argumentError(method, `1st argument '${value}' is not a valid enum value of type KeyFormat.`, 'ERR_INVALID_ARG_VALUE');
  }
  return value;
}

function requireUsages(keyUsages: unknown, method: string, position: string): string[] {
  if (!ArrayIsArray(keyUsages)) {
    throw argumentError(method, `${position} argument cannot be converted to sequence.`, 'ERR_INVALID_ARG_TYPE');
  }
  const out: string[] = [];
  for (let i = 0; i < keyUsages.length; i++) ArrayPrototypePush(out, String(keyUsages[i]));
  return out;
}

// The algorithms that wrap a key: the ones that encrypt.
function requireWrapping(alg: { name: string }, key: CryptoKey, usage: string): void {
  const upper = StringPrototypeToUpperCase(alg.name);
  if (upper !== 'AES-GCM' && upper !== 'AES-CBC' && upper !== 'AES-CTR' && upper !== 'RSA-OAEP') {
    if (upper === 'AES-KW' && algorithmName(key) !== upper) {
      throw domError('Key algorithm mismatch', 'InvalidAccessError');
    }
    throw domError('Unrecognized algorithm name', 'NotSupportedError');
  }
  if (algorithmName(key) !== upper) throw domError('Key algorithm mismatch', 'InvalidAccessError');
  if (!ArrayPrototypeIncludes(key.usages, usage)) {
    throw domError(`Unable to use this key to ${usage}`, 'InvalidAccessError');
  }
}

function algorithmName(key: CryptoKey): string {
  return StringPrototypeToUpperCase(String(key.algorithm.name));
}

function utf8Bytes(text: string): Uint8Array {
  return new Uint8Array(Buffer.from(text, 'utf8'));
}

function bytesToUtf8(bytes: Uint8Array): string {
  return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength).toString('utf8');
}

function exportJwk(key: CryptoKey): Record<string, unknown> {
  if (key.type !== 'secret') {
    throw domError(`Unsupported export format: jwk`, 'NotSupportedError');
  }
  return {
    kty: 'oct',
    k: Buffer.from(rawKey(key)).toString('base64url'),
    ext: key.extractable,
    key_ops: ArrayPrototypeSlice(key.usages),
  };
}

function exportKeyBytes(format: string, key: CryptoKey): Uint8Array {
  if (!key.extractable) {
    throw domError('key is not extractable', 'InvalidAccessError');
  }
  const name = algorithmName(key);
  if (format === 'raw') {
    if (key.type !== 'secret') throw domError('Unsupported export format: raw', 'NotSupportedError');
    return rawKey(key);
  }
  if (format === 'jwk') {
    return utf8Bytes(JSONStringify(exportJwk(key)));
  }
  if (format === 'spki') {
    if (key.type !== 'public' || name !== 'RSA-OAEP') {
      throw domError('Unsupported export format: spki', 'NotSupportedError');
    }
    return rawKey(key);
  }
  if (format === 'pkcs8') {
    if (key.type !== 'private' || name !== 'RSA-OAEP') {
      throw domError('Unsupported export format: pkcs8', 'NotSupportedError');
    }
    return rawKey(key);
  }
  throw domError(`Unsupported key format: ${format}`, 'NotSupportedError');
}

function parseWrappedKey(format: string, bytes: Uint8Array): unknown {
  if (format !== 'jwk') return bytes;
  try {
    return JSONParse(bytesToUtf8(bytes));
  } catch {
    throw domError('Invalid JWK', 'DataError');
  }
}

type Algorithm = { name: string; [k: string]: unknown };

function isBytes(value: unknown, length?: number): boolean {
  if (!ArrayBuffer.isView(value) && !(value instanceof ArrayBuffer)) return false;
  return length === undefined || value.byteLength === length;
}

function isHash(value: unknown): boolean {
  if (value === undefined || value === null) return false;
  const name = StringPrototypeToUpperCase(String(typeof value === 'object' ? (value as Algorithm).name : value));
  return name === 'SHA-1' || name === 'SHA-256' || name === 'SHA-384' || name === 'SHA-512';
}

function isAes(name: string): boolean {
  return name === 'AES-GCM' || name === 'AES-CBC' || name === 'AES-CTR';
}

function canCrypt(alg: Algorithm, name: string): boolean {
  if (name === 'AES-GCM') return isBytes(alg.iv);
  if (name === 'AES-CBC') return isBytes(alg.iv, 16);
  if (name === 'AES-CTR') {
    return isBytes(alg.counter, 16) && typeof alg.length === 'number' && alg.length >= 1 && alg.length <= 128;
  }
  return name === 'RSA-OAEP';
}

function canImport(alg: Algorithm, name: string): boolean {
  if (name === 'HMAC' || name === 'RSA-OAEP') return isHash(alg.hash);
  return isAes(name) || name === 'PBKDF2' || name === 'HKDF';
}

function canDerive(alg: Algorithm, name: string): boolean {
  if (!isHash(alg.hash) || !isBytes(alg.salt)) return false;
  if (name === 'HKDF') return isBytes(alg.info);
  return name === 'PBKDF2' && typeof alg.iterations === 'number' && alg.iterations > 0;
}

// `value` as an algorithm with its name in capitals, or null if it is none.
function namedAlgorithm(value: unknown): { alg: Algorithm; name: string } | null {
  if (typeof value !== 'string' && !(typeof value === 'object' && value !== null && 'name' in value)) return null;
  const alg = normalizeAlg(value);
  return { alg, name: StringPrototypeToUpperCase(String(alg.name)) };
}

// Whether the method named `operation` would take these parameters here.
function supportsOperation(operation: string, algorithm: unknown, extra: unknown): boolean {
  const named = namedAlgorithm(algorithm);
  if (named === null) return false;
  const { alg, name } = named;
  const other = extra === undefined || extra === null ? null : namedAlgorithm(extra);
  switch (operation) {
    case 'digest':
      return isHash(name);
    case 'encrypt':
    case 'decrypt':
      return canCrypt(alg, name);
    case 'sign':
    case 'verify':
      return name === 'HMAC';
    case 'generateKey':
      if (name === 'HMAC') return isHash(alg.hash);
      return isAes(name) && (alg.length === 128 || alg.length === 192 || alg.length === 256);
    case 'importKey':
      return canImport(alg, name);
    case 'exportKey':
      return isAes(name) || name === 'HMAC';
    case 'deriveBits':
      return canDerive(alg, name) && typeof extra === 'number' && extra % 8 === 0;
    case 'deriveKey':
      if (other === null || !canDerive(alg, name)) return false;
      if (other.name === 'HMAC') return isHash(other.alg.hash);
      return isAes(other.name) && (other.alg.length === 128 || other.alg.length === 192 || other.alg.length === 256);
    case 'wrapKey':
      if (!canCrypt(alg, name)) return false;
      return extra === undefined || (other !== null && (isAes(other.name) || other.name === 'HMAC' || other.name === 'RSA-OAEP'));
    case 'unwrapKey':
      if (!canCrypt(alg, name)) return false;
      return extra === undefined || (other !== null && canImport(other.alg, other.name));
    case 'getPublicKey':
      return name === 'RSA-OAEP';
    default:
      // ML-KEM's encapsulation is not here.
      return false;
  }
}

function aesName(bits: number, mode: string): string {
  if (bits !== 128 && bits !== 192 && bits !== 256) {
    throw domError(`Invalid AES key length: ${bits}`, 'OperationError');
  }
  return `aes-${bits}-${mode}`;
}

// What `SubtleCrypto`'s methods do.
class Operations {
  async digest(algorithm: unknown, data: BufferSource): Promise<ArrayBuffer> {
    const hashAlg = normalizeHashName(algorithm);
    const [ok, errMsg, out] = hostHash(hashAlg, toBytes(data), -1);
    if (!ok) {
      throw domError(errMsg, 'OperationError');
    }
    return bytesToArrayBuffer(out);
  }

  async importKey(
    format: string,
    keyData: unknown,
    algorithm: unknown,
    extractable: boolean,
    keyUsages: string[],
  ): Promise<CryptoKey> {
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    if (upper === 'RSA-OAEP' && (format === 'spki' || format === 'pkcs8')) {
      return importRsaOaep(format, keyData, alg, extractable, keyUsages);
    }
    let raw: Uint8Array;

    if (format === 'raw') {
      raw = toBytes(keyData);
    } else if (format === 'jwk') {
      if (!keyData || typeof keyData !== 'object') {
        throw domError('Invalid JWK', 'DataError');
      }
      const jwk = keyData as Record<string, unknown>;
      if (jwk.kty !== 'oct' || typeof jwk.k !== 'string') {
        throw domError('Unsupported JWK key type', 'DataError');
      }
      raw = Buffer.from(jwk.k, 'base64url');
    } else {
      throw domError(`Unsupported key format: ${format}`, 'NotSupportedError');
    }

    if (upper === 'HMAC') {
      if (raw.length === 0) throw domError('HMAC key cannot be empty', 'DataError');
      const hashName = StringPrototypeToUpperCase(normalizeAlg(alg.hash).name);
      const length = typeof alg.length === 'number' ? alg.length : raw.length * 8;
      return createKey('secret', extractable, { name: 'HMAC', length, hash: { name: hashName } }, keyUsages, raw);
    }
    if (upper === 'AES-GCM' || upper === 'AES-CBC' || upper === 'AES-CTR') {
      const bits = raw.length * 8;
      if (bits !== 128 && bits !== 192 && bits !== 256) {
        throw domError('Invalid AES key length', 'DataError');
      }
      return createKey('secret', extractable, { name: upper, length: bits }, keyUsages, raw);
    }
    if (upper === 'PBKDF2' || upper === 'HKDF') {
      if (extractable) {
        throw domError(`${upper} keys must not be extractable`, 'SyntaxError');
      }
      return createKey('secret', false, { name: upper }, keyUsages, raw);
    }
    throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
  }

  async exportKey(format: string, key: CryptoKey): Promise<ArrayBuffer | Record<string, unknown>> {
    if (!(key instanceof CryptoKey)) {
      throw new TypeError('Invalid CryptoKey');
    }
    if (!key.extractable) {
      throw domError('Key is not extractable', 'InvalidAccessError');
    }
    if (format === 'raw') {
      return bytesToArrayBuffer(rawKey(key));
    }
    if (format === 'jwk') {
      const buf = Buffer.from(rawKey(key));
      return {
        kty: 'oct',
        k: buf.toString('base64url'),
        ext: key.extractable,
        key_ops: ArrayPrototypeSlice(key.usages),
      };
    }
    throw domError(`Unsupported export format: ${format}`, 'NotSupportedError');
  }

  async generateKey(
    algorithm: unknown,
    extractable: boolean,
    keyUsages: string[],
  ): Promise<CryptoKey> {
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    if (upper === 'AES-GCM' || upper === 'AES-CBC' || upper === 'AES-CTR') {
      const length = Number(alg.length);
      if (length !== 128 && length !== 192 && length !== 256) {
        throw domError('Invalid AES key length', 'OperationError');
      }
      const [ok, errMsg, bytes] = hostRandomBytes(length / 8);
      if (!ok) throw domError(errMsg, 'OperationError');
      return createKey('secret', extractable, { name: upper, length }, keyUsages, bytes);
    }
    if (upper === 'HMAC') {
      const hashName = StringPrototypeToUpperCase(normalizeAlg(alg.hash).name);
      const defaultLen = hashName === 'SHA-1' || hashName === 'SHA-256' ? 512 : 1024;
      const length = typeof alg.length === 'number' ? alg.length : defaultLen;
      if (length <= 0 || length % 8 !== 0) {
        throw domError('Invalid HMAC key length', 'OperationError');
      }
      const [ok, errMsg, bytes] = hostRandomBytes(length / 8);
      if (!ok) throw domError(errMsg, 'OperationError');
      return createKey('secret', extractable, { name: 'HMAC', length, hash: { name: hashName } }, keyUsages, bytes);
    }
    throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
  }

  async sign(algorithm: unknown, key: CryptoKey, data: BufferSource): Promise<ArrayBuffer> {
    if (!(key instanceof CryptoKey)) throw new TypeError('Invalid CryptoKey');
    checkUsage(key, 'sign');
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    if (upper === 'HMAC') {
      const hashAlg = normalizeHashName(key.algorithm.hash);
      const [ok, errMsg, out] = hostHmac(hashAlg, rawKey(key), toBytes(data));
      if (!ok) throw domError(errMsg, 'OperationError');
      return bytesToArrayBuffer(out);
    }
    throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
  }

  async verify(
    algorithm: unknown,
    key: CryptoKey,
    signature: BufferSource,
    data: BufferSource,
  ): Promise<boolean> {
    if (!(key instanceof CryptoKey)) throw new TypeError('Invalid CryptoKey');
    checkUsage(key, 'verify');
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    if (upper === 'HMAC') {
      const hashAlg = normalizeHashName(key.algorithm.hash);
      const [ok, errMsg, out] = hostHmac(hashAlg, rawKey(key), toBytes(data));
      if (!ok) throw domError(errMsg, 'OperationError');
      const sigBytes = toBytes(signature);
      if (sigBytes.length !== out.length) return false;
      return hostTimingSafeEqual(out, sigBytes);
    }
    throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
  }

  async encrypt(algorithm: unknown, key: CryptoKey, data: BufferSource): Promise<ArrayBuffer> {
    if (!(key instanceof CryptoKey)) throw new TypeError('Invalid CryptoKey');
    checkUsage(key, 'encrypt');
    return this.encryptBytes(algorithm, key, toBytes(data));
  }

  encryptBytes(algorithm: unknown, key: CryptoKey, plain: Uint8Array): ArrayBuffer {
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    const bits = rawKey(key).length * 8;

    if (upper === 'AES-GCM') {
      const iv = toBytes(alg.iv);
      const tagBits = alg.tagLength !== undefined ? Number(alg.tagLength) : 128;
      if (!ArrayPrototypeIncludes([32, 64, 96, 104, 112, 120, 128], tagBits)) {
        throw domError('Invalid tagLength', 'OperationError');
      }
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'gcm'), rawKey(key), iv, true, tagBits / 8);
      if (!ok) throw domError(errMsg, 'OperationError');
      if (alg.additionalData !== undefined) {
        const [aOk, aErr] = hostCipherSetAAD(id, toBytes(alg.additionalData));
        if (!aOk) throw domError(aErr, 'OperationError');
      }
      const [uOk, uErr, ct] = hostCipherUpdate(id, plain);
      if (!uOk) throw domError(uErr, 'OperationError');
      const [fOk, fErr] = hostCipherFinal(id);
      if (!fOk) throw domError(fErr, 'OperationError');
      const [tOk, tErr, tag] = hostCipherGetAuthTag(id);
      if (!tOk) throw domError(tErr, 'OperationError');
      return concatToArrayBuffer(ct, tag);
    }
    if (upper === 'AES-CBC') {
      const iv = toBytes(alg.iv);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'cbc'), rawKey(key), iv, true, -1);
      if (!ok) throw domError(errMsg, 'OperationError');
      const [uOk, uErr, ct1] = hostCipherUpdate(id, plain);
      if (!uOk) throw domError(uErr, 'OperationError');
      const [fOk, fErr, ct2] = hostCipherFinal(id);
      if (!fOk) throw domError(fErr, 'OperationError');
      return concatToArrayBuffer(ct1, ct2);
    }
    if (upper === 'AES-CTR') {
      const counter = toBytes(alg.counter);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'ctr'), rawKey(key), counter, true, -1);
      if (!ok) throw domError(errMsg, 'OperationError');
      const [uOk, uErr, ct] = hostCipherUpdate(id, plain);
      if (!uOk) throw domError(uErr, 'OperationError');
      hostCipherFinal(id);
      return bytesToArrayBuffer(ct);
    }
    if (upper === 'RSA-OAEP') {
      return rsaOaepCrypt(key, plain, true);
    }
    throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
  }

  async decrypt(algorithm: unknown, key: CryptoKey, data: BufferSource): Promise<ArrayBuffer> {
    if (!(key instanceof CryptoKey)) throw new TypeError('Invalid CryptoKey');
    checkUsage(key, 'decrypt');
    return this.decryptBytes(algorithm, key, toBytes(data));
  }

  decryptBytes(algorithm: unknown, key: CryptoKey, input: Uint8Array): ArrayBuffer {
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    const bits = rawKey(key).length * 8;

    if (upper === 'AES-GCM') {
      const iv = toBytes(alg.iv);
      const tagBits = alg.tagLength !== undefined ? Number(alg.tagLength) : 128;
      const tagBytes = tagBits / 8;
      if (input.length < tagBytes) {
        throw domError('The operation failed for an operation-specific reason', 'OperationError');
      }
      const ct = input.subarray(0, input.length - tagBytes);
      const tag = input.subarray(input.length - tagBytes);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'gcm'), rawKey(key), iv, false, tagBytes);
      if (!ok) throw domError(errMsg, 'OperationError');
      if (alg.additionalData !== undefined) {
        const [aOk, aErr] = hostCipherSetAAD(id, toBytes(alg.additionalData));
        if (!aOk) throw domError(aErr, 'OperationError');
      }
      const [tOk, , tErr] = hostCipherSetAuthTag(id, tag);
      if (!tOk) throw domError(tErr, 'OperationError');
      const [uOk, uErr, pt] = hostCipherUpdate(id, ct);
      if (!uOk) throw domError(uErr, 'OperationError');
      const [fOk, fErr] = hostCipherFinal(id);
      if (!fOk) throw domError(fErr, 'OperationError');
      return bytesToArrayBuffer(pt);
    }
    if (upper === 'AES-CBC') {
      const iv = toBytes(alg.iv);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'cbc'), rawKey(key), iv, false, -1);
      if (!ok) throw domError(errMsg, 'OperationError');
      const [uOk, uErr, pt1] = hostCipherUpdate(id, input);
      if (!uOk) throw domError(uErr, 'OperationError');
      const [fOk, fErr, pt2] = hostCipherFinal(id);
      if (!fOk) throw domError(fErr, 'OperationError');
      return concatToArrayBuffer(pt1, pt2);
    }
    if (upper === 'AES-CTR') {
      const counter = toBytes(alg.counter);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'ctr'), rawKey(key), counter, false, -1);
      if (!ok) throw domError(errMsg, 'OperationError');
      const [uOk, uErr, pt] = hostCipherUpdate(id, input);
      if (!uOk) throw domError(uErr, 'OperationError');
      hostCipherFinal(id);
      return bytesToArrayBuffer(pt);
    }
    if (upper === 'RSA-OAEP') {
      return rsaOaepCrypt(key, input, false);
    }
    throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
  }

  async deriveBits(algorithm: unknown, baseKey: CryptoKey, length: number): Promise<ArrayBuffer> {
    if (!(baseKey instanceof CryptoKey)) throw new TypeError('Invalid CryptoKey');
    checkUsage(baseKey, 'deriveBits');
    if (typeof length !== 'number' || length < 0 || length % 8 !== 0) {
      throw domError('Invalid length', 'OperationError');
    }
    if (length === 0) return new ArrayBuffer(0);
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    const hashAlg = normalizeHashName(alg.hash);

    if (upper === 'PBKDF2') {
      const salt = toBytes(alg.salt);
      const iterations = Number(alg.iterations);
      if (!Number.isFinite(iterations) || iterations < 1) {
        throw domError('Invalid iterations', 'OperationError');
      }
      const [ok, errMsg, out] = hostPbkdf2Sync(rawKey(baseKey), salt, iterations, length / 8, hashAlg);
      if (!ok) throw domError(errMsg, 'OperationError');
      return bytesToArrayBuffer(out);
    }
    if (upper === 'HKDF') {
      const salt = toBytes(alg.salt);
      const info = toBytes(alg.info);
      const [ok, errMsg, out] = hostHkdfSync(hashAlg, rawKey(baseKey), salt, info, length / 8);
      if (!ok) throw domError(errMsg, 'OperationError');
      return bytesToArrayBuffer(out);
    }
    throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
  }

  async deriveKey(
    algorithm: unknown,
    baseKey: CryptoKey,
    derivedKeyType: unknown,
    extractable: boolean,
    keyUsages: string[],
  ): Promise<CryptoKey> {
    if (!(baseKey instanceof CryptoKey)) throw new TypeError('Invalid CryptoKey');
    checkUsage(baseKey, 'deriveKey');
    const derivedAlg = normalizeAlg(derivedKeyType);
    const upper = StringPrototypeToUpperCase(derivedAlg.name);
    let bits: number;
    if (upper === 'AES-GCM' || upper === 'AES-CBC' || upper === 'AES-CTR') {
      bits = Number(derivedAlg.length);
    } else if (upper === 'HMAC') {
      const h = StringPrototypeToUpperCase(normalizeAlg(derivedAlg.hash).name);
      bits = typeof derivedAlg.length === 'number' ? derivedAlg.length : (h === 'SHA-1' || h === 'SHA-256' ? 512 : 1024);
    } else {
      throw domError(`Unsupported derived key type: ${derivedAlg.name}`, 'NotSupportedError');
    }
    // Temporarily allow deriveBits internally
    const rawBits = await this.deriveBits(algorithm, createKey(baseKey.type, false, baseKey.algorithm, ['deriveBits'], rawKey(baseKey)), bits);
    return this.importKey('raw', rawBits, derivedAlg, extractable, keyUsages);
  }

  async wrapKey(
    format: unknown,
    key: unknown,
    wrappingKey: unknown,
    wrapAlgorithm: unknown,
  ): Promise<ArrayBuffer> {
    const keyFormat = requireKeyFormat(format, 'wrapKey');
    const toWrap = requireCryptoKey(key, 'wrapKey', '2nd');
    const wrapper = requireCryptoKey(wrappingKey, 'wrapKey', '3rd');
    const alg = normalizeAlg(wrapAlgorithm);
    requireWrapping(alg, wrapper, 'wrapKey');
    const exported = exportKeyBytes(keyFormat, toWrap);
    return this.encryptBytes(alg, wrapper, exported);
  }

  async unwrapKey(
    format: unknown,
    wrappedKey: unknown,
    unwrappingKey: unknown,
    unwrapAlgorithm: unknown,
    unwrappedKeyAlgorithm: unknown,
    extractable: boolean,
    keyUsages: unknown,
  ): Promise<CryptoKey> {
    const keyFormat = requireKeyFormat(format, 'unwrapKey');
    const wrapped = toBytes(wrappedKey);
    const unwrapper = requireCryptoKey(unwrappingKey, 'unwrapKey', '3rd');
    const alg = normalizeAlg(unwrapAlgorithm);
    normalizeAlg(unwrappedKeyAlgorithm);
    const usages = requireUsages(keyUsages, 'unwrapKey', '7th');
    requireWrapping(alg, unwrapper, 'unwrapKey');
    const plain = new Uint8Array(this.decryptBytes(alg, unwrapper, wrapped));
    return this.importKey(keyFormat, parseWrappedKey(keyFormat, plain), unwrappedKeyAlgorithm, extractable, usages);
  }

  async getPublicKey(key: unknown, keyUsages: unknown): Promise<CryptoKey> {
    const privateKey = requireCryptoKey(key, 'getPublicKey', '1st');
    const usages = requireUsages(keyUsages, 'getPublicKey', '2nd');
    if (privateKey.type !== 'private') {
      throw domError('key must be a private key', privateKey.type === 'secret' ? 'NotSupportedError' : 'InvalidAccessError');
    }
    // RSA-OAEP's are the only private keys here.
    for (let i = 0; i < usages.length; i++) {
      if (usages[i] !== 'encrypt' && usages[i] !== 'wrapKey') {
        throw domError('Unsupported key usage for RSA-OAEP key', 'SyntaxError');
      }
    }
    const [ok, , , spki] = hostKeyParsePrivate(rawKey(privateKey));
    if (!ok) throw domError('Invalid key data', 'DataError');
    return createKey('public', true, privateKey.algorithm, usages, spki);
  }

  // ML-KEM is not here, so no algorithm encapsulates: each rejects as Node does
  // for one it does not know, after the checks of its arguments.
  async encapsulateBits(_algorithm: unknown, key: unknown): Promise<never> {
    requireCryptoKey(key, 'encapsulateBits', '2nd');
    throw domError('Unrecognized algorithm name', 'NotSupportedError');
  }

  async encapsulateKey(
    _algorithm: unknown, key: unknown, sharedKeyAlgorithm: unknown, extractable: boolean, keyUsages: unknown,
  ): Promise<never> {
    requireCryptoKey(key, 'encapsulateKey', '2nd');
    requireUsages(keyUsages, 'encapsulateKey', '5th');
    throw domError('Unrecognized algorithm name', 'NotSupportedError');
  }

  async decapsulateBits(_algorithm: unknown, key: unknown, ciphertext: unknown): Promise<never> {
    requireCryptoKey(key, 'decapsulateBits', '2nd');
    if (!isBytes(ciphertext)) {
      throw argumentError('decapsulateBits',
        '3rd argument is not instance of ArrayBuffer, Buffer, TypedArray, or DataView.', 'ERR_INVALID_ARG_TYPE');
    }
    throw domError('Unrecognized algorithm name', 'NotSupportedError');
  }

  async decapsulateKey(
    _algorithm: unknown, key: unknown, ciphertext: unknown, sharedKeyAlgorithm: unknown,
    extractable: boolean, keyUsages: unknown,
  ): Promise<never> {
    requireCryptoKey(key, 'decapsulateKey', '2nd');
    requireUsages(keyUsages, 'decapsulateKey', '6th');
    throw domError('Unrecognized algorithm name', 'NotSupportedError');
  }
}

const operations = new Operations();

export class SubtleCrypto {
  constructor() {
    throw new ERR_ILLEGAL_CONSTRUCTOR();
  }
}

function requireSubtle(value: unknown): void {
  if (value !== subtle) throw new ERR_INVALID_THIS('SubtleCrypto');
}

// Plain functions, each with a `prototype` and the `length` Node's has.
const subtleMethods = [
  function encrypt(this: unknown, algorithm: unknown, key: CryptoKey, data: BufferSource) {
    requireSubtle(this);
    return operations.encrypt(algorithm, key, data);
  },
  function decrypt(this: unknown, algorithm: unknown, key: CryptoKey, data: BufferSource) {
    requireSubtle(this);
    return operations.decrypt(algorithm, key, data);
  },
  function sign(this: unknown, algorithm: unknown, key: CryptoKey, data: BufferSource) {
    requireSubtle(this);
    return operations.sign(algorithm, key, data);
  },
  function verify(this: unknown, algorithm: unknown, key: CryptoKey, signature: BufferSource, data: BufferSource) {
    requireSubtle(this);
    return operations.verify(algorithm, key, signature, data);
  },
  function digest(this: unknown, algorithm: unknown, data: BufferSource) {
    requireSubtle(this);
    return operations.digest(algorithm, data);
  },
  function generateKey(this: unknown, algorithm: unknown, extractable: boolean, keyUsages: string[]) {
    requireSubtle(this);
    return operations.generateKey(algorithm, extractable, keyUsages);
  },
  function deriveKey(
    this: unknown, algorithm: unknown, baseKey: CryptoKey, derivedKeyType: unknown,
    extractable: boolean, keyUsages: string[],
  ) {
    requireSubtle(this);
    return operations.deriveKey(algorithm, baseKey, derivedKeyType, extractable, keyUsages);
  },
  function deriveBits(this: unknown, algorithm: unknown, baseKey: CryptoKey, ...rest: [number]) {
    requireSubtle(this);
    return operations.deriveBits(algorithm, baseKey, rest[0]);
  },
  function importKey(
    this: unknown, format: string, keyData: unknown, algorithm: unknown,
    extractable: boolean, keyUsages: string[],
  ) {
    requireSubtle(this);
    return operations.importKey(format, keyData, algorithm, extractable, keyUsages);
  },
  function exportKey(this: unknown, format: string, key: CryptoKey) {
    requireSubtle(this);
    return operations.exportKey(format, key);
  },
  function wrapKey(this: unknown, format: unknown, key: unknown, wrappingKey: unknown, wrapAlgorithm: unknown) {
    requireSubtle(this);
    return operations.wrapKey(format, key, wrappingKey, wrapAlgorithm);
  },
  function unwrapKey(
    this: unknown, format: unknown, wrappedKey: unknown, unwrappingKey: unknown,
    unwrapAlgorithm: unknown, unwrappedKeyAlgorithm: unknown, extractable: boolean, keyUsages: unknown,
  ) {
    requireSubtle(this);
    return operations.unwrapKey(
      format, wrappedKey, unwrappingKey, unwrapAlgorithm, unwrappedKeyAlgorithm, extractable, keyUsages,
    );
  },
  function getPublicKey(this: unknown, key: unknown, keyUsages: unknown) {
    requireSubtle(this);
    return operations.getPublicKey(key, keyUsages);
  },
  function encapsulateBits(this: unknown, algorithm: unknown, key: unknown) {
    requireSubtle(this);
    return operations.encapsulateBits(algorithm, key);
  },
  function encapsulateKey(
    this: unknown, algorithm: unknown, key: unknown, sharedKeyAlgorithm: unknown,
    extractable: boolean, keyUsages: unknown,
  ) {
    requireSubtle(this);
    return operations.encapsulateKey(algorithm, key, sharedKeyAlgorithm, extractable, keyUsages);
  },
  function decapsulateBits(this: unknown, algorithm: unknown, key: unknown, ciphertext: unknown) {
    requireSubtle(this);
    return operations.decapsulateBits(algorithm, key, ciphertext);
  },
  function decapsulateKey(
    this: unknown, algorithm: unknown, key: unknown, ciphertext: unknown,
    sharedKeyAlgorithm: unknown, extractable: boolean, keyUsages: unknown,
  ) {
    requireSubtle(this);
    return operations.decapsulateKey(algorithm, key, ciphertext, sharedKeyAlgorithm, extractable, keyUsages);
  },
];
for (let i = 0; i < subtleMethods.length; i++) {
  ObjectDefineProperty(SubtleCrypto.prototype, subtleMethods[i].name, {
    __proto__: null, value: subtleMethods[i], writable: true, enumerable: true, configurable: true,
  });
}

const supports = {
  supports(operation: unknown, algorithm: unknown, extra: unknown = undefined): boolean {
    if (arguments.length < 2) {
      throw argumentError('supports', `2 arguments required, but only ${arguments.length} present.`, 'ERR_MISSING_ARGS');
    }
    if (typeof extra === 'number' && !NumberIsFinite(extra)) {
      throw argumentError('supports', '3rd argument is not a finite number.', 'ERR_INVALID_ARG_TYPE');
    }
    return supportsOperation(String(operation), algorithm, extra);
  },
}.supports;

ObjectDefineProperty(SubtleCrypto, 'supports', {
  __proto__: null, value: supports, writable: true, enumerable: true, configurable: true,
});

export const subtle = ObjectCreate(SubtleCrypto.prototype) as SubtleCrypto;

export class Crypto {
  constructor() {
    throw new ERR_ILLEGAL_CONSTRUCTOR();
  }

  get subtle(): SubtleCrypto {
    return subtle;
  }
}

defineToStringTag(Crypto, 'Crypto');
defineToStringTag(CryptoKey, 'CryptoKey');
defineToStringTag(SubtleCrypto, 'SubtleCrypto');
makeEnumerable(Crypto.prototype, ['subtle']);
makeEnumerable(CryptoKey.prototype, ['type', 'extractable', 'algorithm', 'usages']);

export default {
  Crypto,
  CryptoKey,
  SubtleCrypto,
  subtle,
};
