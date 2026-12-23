// Ported from Node.js v26.12.1, lib/internal/crypto/webcrypto.js (MIT: see crates/vela-node/LICENSE).

import { customInspectSymbol, defineToStringTag, makeEnumerable } from 'node:internal/util';
import { inspect } from 'node:util';
import { codes } from 'node:internal/errors';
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
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    const bits = rawKey(key).length * 8;
    const plain = toBytes(data);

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
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    const bits = rawKey(key).length * 8;
    const input = toBytes(data);

    if (upper === 'AES-GCM') {
      const iv = toBytes(alg.iv);
      const tagBits = alg.tagLength !== undefined ? Number(alg.tagLength) : 128;
      const tagBytes = tagBits / 8;
      if (input.length < tagBytes) {
        throw domError('Ciphertext shorter than auth tag', 'OperationError');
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
];
for (let i = 0; i < subtleMethods.length; i++) {
  ObjectDefineProperty(SubtleCrypto.prototype, subtleMethods[i].name, {
    __proto__: null, value: subtleMethods[i], writable: true, enumerable: true, configurable: true,
  });
}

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
