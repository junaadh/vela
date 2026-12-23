// Ported from Node.js v26.12.1, lib/internal/crypto/webcrypto.js (MIT: see crates/vela-node/LICENSE).

import { defineToStringTag, makeEnumerable } from 'node:internal/util';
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
  ObjectFreeze,
  PromiseReject,
  PromiseResolve,
  String,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  Uint8Array,
} = primordials;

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
  return new CryptoKey(type, extractable, {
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
  const [ok, bytes] = hostRsaCrypt(key._raw, data, encrypt, true, hash);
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

export class CryptoKey {
  type: 'secret' | 'public' | 'private';
  extractable: boolean;
  algorithm: Record<string, unknown>;
  usages: string[];
  _raw: Uint8Array;

  constructor(
    type: 'secret' | 'public' | 'private',
    extractable: boolean,
    algorithm: Record<string, unknown>,
    usages: string[],
    raw: Uint8Array,
  ) {
    this.type = type;
    this.extractable = Boolean(extractable);
    this.algorithm = ObjectFreeze({ ...algorithm });
    this.usages = ObjectFreeze(ArrayPrototypeSlice(usages)) as unknown as string[];
    this._raw = raw;
  }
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

export class SubtleCrypto {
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
      return new CryptoKey('secret', extractable, { name: 'HMAC', hash: { name: hashName }, length }, keyUsages, raw);
    }
    if (upper === 'AES-GCM' || upper === 'AES-CBC' || upper === 'AES-CTR') {
      const bits = raw.length * 8;
      if (bits !== 128 && bits !== 192 && bits !== 256) {
        throw domError('Invalid AES key length', 'DataError');
      }
      return new CryptoKey('secret', extractable, { name: upper, length: bits }, keyUsages, raw);
    }
    if (upper === 'PBKDF2' || upper === 'HKDF') {
      if (extractable) {
        throw domError(`${upper} keys must not be extractable`, 'SyntaxError');
      }
      return new CryptoKey('secret', false, { name: upper }, keyUsages, raw);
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
      return bytesToArrayBuffer(key._raw);
    }
    if (format === 'jwk') {
      const buf = Buffer.from(key._raw);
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
      return new CryptoKey('secret', extractable, { name: upper, length }, keyUsages, bytes);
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
      return new CryptoKey('secret', extractable, { name: 'HMAC', hash: { name: hashName }, length }, keyUsages, bytes);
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
      const [ok, errMsg, out] = hostHmac(hashAlg, key._raw, toBytes(data));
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
      const [ok, errMsg, out] = hostHmac(hashAlg, key._raw, toBytes(data));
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
    const bits = key._raw.length * 8;
    const plain = toBytes(data);

    if (upper === 'AES-GCM') {
      const iv = toBytes(alg.iv);
      const tagBits = alg.tagLength !== undefined ? Number(alg.tagLength) : 128;
      if (!ArrayPrototypeIncludes([32, 64, 96, 104, 112, 120, 128], tagBits)) {
        throw domError('Invalid tagLength', 'OperationError');
      }
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'gcm'), key._raw, iv, true, tagBits / 8);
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
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'cbc'), key._raw, iv, true, -1);
      if (!ok) throw domError(errMsg, 'OperationError');
      const [uOk, uErr, ct1] = hostCipherUpdate(id, plain);
      if (!uOk) throw domError(uErr, 'OperationError');
      const [fOk, fErr, ct2] = hostCipherFinal(id);
      if (!fOk) throw domError(fErr, 'OperationError');
      return concatToArrayBuffer(ct1, ct2);
    }
    if (upper === 'AES-CTR') {
      const counter = toBytes(alg.counter);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'ctr'), key._raw, counter, true, -1);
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
    const bits = key._raw.length * 8;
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
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'gcm'), key._raw, iv, false, tagBytes);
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
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'cbc'), key._raw, iv, false, -1);
      if (!ok) throw domError(errMsg, 'OperationError');
      const [uOk, uErr, pt1] = hostCipherUpdate(id, input);
      if (!uOk) throw domError(uErr, 'OperationError');
      const [fOk, fErr, pt2] = hostCipherFinal(id);
      if (!fOk) throw domError(fErr, 'OperationError');
      return concatToArrayBuffer(pt1, pt2);
    }
    if (upper === 'AES-CTR') {
      const counter = toBytes(alg.counter);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'ctr'), key._raw, counter, false, -1);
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
      const [ok, errMsg, out] = hostPbkdf2Sync(baseKey._raw, salt, iterations, length / 8, hashAlg);
      if (!ok) throw domError(errMsg, 'OperationError');
      return bytesToArrayBuffer(out);
    }
    if (upper === 'HKDF') {
      const salt = toBytes(alg.salt);
      const info = toBytes(alg.info);
      const [ok, errMsg, out] = hostHkdfSync(hashAlg, baseKey._raw, salt, info, length / 8);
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
    const rawBits = await this.deriveBits(algorithm, new CryptoKey(baseKey.type, false, baseKey.algorithm, ['deriveBits'], baseKey._raw), bits);
    return this.importKey('raw', rawBits, derivedAlg, extractable, keyUsages);
  }
}

export const subtle = new SubtleCrypto();

export class Crypto {
  constructor() {
    throw new TypeError('Illegal constructor');
  }

  get subtle(): SubtleCrypto {
    return subtle;
  }
}

defineToStringTag(Crypto, 'Crypto');
defineToStringTag(CryptoKey, 'CryptoKey');
defineToStringTag(SubtleCrypto, 'SubtleCrypto');
makeEnumerable(Crypto.prototype, ['subtle']);
makeEnumerable(SubtleCrypto.prototype, [
  'decrypt', 'deriveBits', 'deriveKey', 'digest', 'encrypt', 'exportKey', 'generateKey', 'importKey', 'sign', 'verify',
]);

export default {
  Crypto,
  CryptoKey,
  SubtleCrypto,
  subtle,
};
