// Ported from Node.js v26.12.1, lib/internal/crypto/aes.js, chacha20_poly1305.js, mac.js,
// hash.js, hkdf.js, pbkdf2.js and argon2.js, their Web Crypto parts
// (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { codes } from 'node:internal/errors';
import {
  aesOcb as hostAesOcb,
  argon2d as hostArgon2d,
  argon2i as hostArgon2i,
  argon2id as hostArgon2id,
  cipherCreate as hostCipherCreate,
  cipherFinal as hostCipherFinal,
  cipherSetAAD as hostCipherSetAAD,
  cipherSetAuthTag as hostCipherSetAuthTag,
  cipherSetAutoPadding as hostCipherSetAutoPadding,
  cipherUpdate as hostCipherUpdate,
  cshake as hostCshake,
  hash as hostHash,
  hkdfSync as hostHkdfSync,
  hmac as hostHmac,
  kangarooTwelve as hostKangarooTwelve,
  kmac as hostKmac,
  pbkdf2Sync as hostPbkdf2Sync,
  randomBytes as hostRandomBytes,
  timingSafeEqual as hostTimingSafeEqual,
  turboShake as hostTurboShake,
} from 'vela:node/crypto';
import { createKey, keyAlgorithm, rawKey } from 'node:internal/crypto/cryptokey';
import type { CryptoKey, KeyUsage, KeyAlgorithm } from 'node:internal/crypto/cryptokey';
import { validateAlgorithm, validateKmacKeyLength, validateMaxBufferLength } from 'node:internal/crypto/algorithms';
import type { Algorithm, AlgorithmName } from 'node:internal/crypto/algorithms';
import {
  dataError, hostBytes, kHashNames, notSupported, numBitsToBytes, operationError, syntaxError, toArrayBuffer,
  truncateToBitLength, usagesNotEmpty, validateJwk, verifyUsages,
  part,
} from 'node:internal/crypto/webcrypto_util';
import type { HashName, JsonWebKey } from 'node:internal/crypto/webcrypto_util';

const {
  ArrayPrototypeIncludes,
  MathCeil,
  MathFloor,
  TypedArrayPrototypeSet,
  Uint8Array,
  ArrayBuffer,
  BigInt,
  Number,
} = primordials;
const { ERR_INVALID_ARG_VALUE } = codes;

const kCipherUsages: readonly KeyUsage[] = ['encrypt', 'decrypt', 'wrapKey', 'unwrapKey'];
const kWrapUsages: readonly KeyUsage[] = ['wrapKey', 'unwrapKey'];
const kMacUsages: readonly KeyUsage[] = ['sign', 'verify'];
const kDeriveUsages: readonly KeyUsage[] = ['deriveKey', 'deriveBits'];

function random(length: number): Uint8Array {
  return hostBytes(hostRandomBytes(length));
}

// ---------------------------------------------------------------------------
// AES and ChaCha20-Poly1305
// ---------------------------------------------------------------------------

function cipherUsages(name: AlgorithmName): readonly KeyUsage[] {
  return name === 'AES-KW' ? kWrapUsages : kCipherUsages;
}

/** A JWK's `alg` for an AES key of `length` bits. */
export function aesJwkName(name: string, length: number): string {
  switch (name) {
    case 'AES-CBC': return `A${length}CBC`;
    case 'AES-CTR': return `A${length}CTR`;
    case 'AES-GCM': return `A${length}GCM`;
    case 'AES-KW': return `A${length}KW`;
    default: return `A${length}OCB`;
  }
}

export function cipherGenerate(algorithm: Algorithm, extractable: boolean, usages: readonly KeyUsage[]): CryptoKey {
  const { name } = algorithm;
  verifyUsages(name, usages, cipherUsages(name));
  const chacha = name === 'ChaCha20-Poly1305';
  if (!chacha) validateAlgorithm(algorithm, 'generateKey');
  usagesNotEmpty(usages);
  const length = chacha ? 256 : algorithm.length as number;
  return createKey('secret', extractable, chacha ? { name } : { name, length }, usages, random(length / 8));
}

// The key bytes of an `oct` JWK that allows what is asked of it.
function jwkSecret(jwk: JsonWebKey, extractable: boolean, usages: readonly KeyUsage[], use: 'enc' | 'sig'): Uint8Array {
  validateJwk(jwk, 'oct', extractable, usages, use);
  return Buffer.from(jwk.k as string, 'base64url');
}

function checkJwkAlg(jwk: JsonWebKey, expected: string | undefined): void {
  if (jwk.alg !== undefined && expected !== undefined && jwk.alg !== expected) {
    throw dataError('JWK "alg" does not match the requested algorithm');
  }
}

export function cipherImport(
  format: string,
  keyData: Uint8Array | JsonWebKey,
  algorithm: Algorithm,
  extractable: boolean,
  usages: readonly KeyUsage[],
): CryptoKey | undefined {
  const { name } = algorithm;
  const chacha = name === 'ChaCha20-Poly1305';
  verifyUsages(name, usages, cipherUsages(name));
  const checkLength = (length: number): void => {
    if (chacha) {
      if (length !== 256) throw dataError('Invalid key length');
    } else if (length !== 128 && length !== 192 && length !== 256) {
      throw dataError('Invalid key length');
    }
  };
  let raw: Uint8Array;
  switch (format) {
    case 'raw':
      if (name === 'AES-OCB' || chacha) return undefined;
      raw = keyData as Uint8Array;
      break;
    case 'raw-secret':
      raw = keyData as Uint8Array;
      break;
    case 'jwk': {
      const jwk = keyData as JsonWebKey;
      raw = jwkSecret(jwk, extractable, usages, 'enc');
      if (!chacha) checkLength(raw.length * 8);
      checkJwkAlg(jwk, chacha ? 'C20P' : aesJwkName(name, raw.length * 8));
      break;
    }
    default:
      return undefined;
  }
  const length = raw.length * 8;
  checkLength(length);
  return createKey('secret', extractable, chacha ? { name } : { name, length }, usages, raw);
}

function concat(a: Uint8Array, b: Uint8Array): ArrayBuffer {
  const out = new Uint8Array(a.length + b.length);
  TypedArrayPrototypeSet(out, a, 0);
  TypedArrayPrototypeSet(out, b, a.length);
  return out.buffer as ArrayBuffer;
}

// A new host cipher; `tagLength` in bytes, -1 for none.
function cipher(name: string, key: Uint8Array, iv: Uint8Array, encrypt: boolean, tagLength: number): number {
  const id = hostCipherCreate(name, key, iv, encrypt, tagLength, 0);
  if (id <= 0) throw operationError();
  return id;
}

function update(id: number, data: Uint8Array): Uint8Array {
  const out = hostCipherUpdate(id, data);
  if (out === undefined) throw operationError();
  return out;
}

/** The end of the output, and the tag. The cipher is gone, whatever comes of it. */
function finish(id: number): { out: Uint8Array; tag: Uint8Array } {
  const { 0: error, 1: out, 2: tag } = hostCipherFinal(id);
  if (error !== 0) throw operationError();
  return { out, tag };
}

function aead(encrypt: boolean, name: string, key: Uint8Array, data: Uint8Array, algorithm: Algorithm): ArrayBuffer {
  const tagLength = (algorithm.tagLength ?? 128) / 8;
  if (!encrypt && data.length < tagLength) throw operationError();
  const id = cipher(name, key, algorithm.iv as Uint8Array, encrypt, tagLength);
  if (algorithm.additionalData !== undefined) hostCipherSetAAD(id, algorithm.additionalData);
  if (!encrypt) hostCipherSetAuthTag(id, part(data, data.length - tagLength));
  const head = update(id, encrypt ? data : part(data, 0, data.length - tagLength));
  // Without the tag, or with a wrong one, nothing comes of a decryption.
  const { out, tag } = finish(id);
  return encrypt ? concat(new Uint8Array(concat(head, out)), tag) : concat(head, out);
}

// CTR whose counter is the low `length` bits of the block: those wrap, the others stay.
function ctr(encrypt: boolean, name: string, key: Uint8Array, data: Uint8Array, algorithm: Algorithm): ArrayBuffer {
  const counter = algorithm.counter as Uint8Array;
  const length = algorithm.length as number;
  let value = 0n;
  for (let i = 0; i < 16; i++) value = (value << 8n) | BigInt(counter[i]);
  const range = 1n << BigInt(length);
  const blocks = BigInt(MathCeil(data.length / 16));
  if (blocks > range) throw operationError();
  const left = range - (value & (range - 1n));
  const run = (start: Uint8Array, part: Uint8Array): Uint8Array => {
    const id = cipher(name, key, start, encrypt, -1);
    const head = update(id, part);
    return new Uint8Array(concat(head, finish(id).out));
  };
  if (blocks <= left) return run(counter, data).buffer as ArrayBuffer;
  const first = Number(left) * 16;
  const wrapped = new Uint8Array(16);
  let rest = value & ~(range - 1n);
  for (let i = 15; i >= 0; i--) {
    wrapped[i] = Number(rest & 0xffn);
    rest >>= 8n;
  }
  return concat(run(counter, part(data, 0, first)), run(wrapped, part(data, first)));
}

// RFC 3394.
function ecbBlock(key: Uint8Array, block: Uint8Array, encrypt: boolean): Uint8Array {
  const id = cipher(`aes-${key.length * 8}-ecb`, key, new Uint8Array(0), encrypt, -1);
  hostCipherSetAutoPadding(id, false);
  const head = update(id, block);
  return new Uint8Array(concat(head, finish(id).out));
}

function xorCounter(block: Uint8Array, value: number): void {
  let rest = value;
  for (let i = 7; i >= 0 && rest > 0; i--) {
    block[i] ^= rest % 256;
    rest = MathFloor(rest / 256);
  }
}

function keyWrap(encrypt: boolean, key: Uint8Array, data: Uint8Array): ArrayBuffer {
  if (data.length % 8 !== 0 || data.length < (encrypt ? 16 : 24)) throw operationError();
  const n = data.length / 8 - (encrypt ? 0 : 1);
  const out = new Uint8Array((n + 1) * 8);
  TypedArrayPrototypeSet(out, data, encrypt ? 8 : 0);
  const a = encrypt ? new Uint8Array([0xa6, 0xa6, 0xa6, 0xa6, 0xa6, 0xa6, 0xa6, 0xa6]) : new Uint8Array(part(out, 0, 8));
  const block = new Uint8Array(16);
  for (let step = 0; step < 6 * n; step++) {
    const t = encrypt ? step + 1 : 6 * n - step;
    const i = (t - 1) % n + 1;
    if (!encrypt) xorCounter(a, t);
    TypedArrayPrototypeSet(block, a, 0);
    TypedArrayPrototypeSet(block, part(out, i * 8, i * 8 + 8), 8);
    const result = ecbBlock(key, block, encrypt);
    TypedArrayPrototypeSet(a, part(result, 0, 8));
    if (encrypt) xorCounter(a, t);
    TypedArrayPrototypeSet(out, part(result, 8), i * 8);
  }
  if (encrypt) {
    TypedArrayPrototypeSet(out, a, 0);
    return out.buffer as ArrayBuffer;
  }
  let difference = 0;
  for (let i = 0; i < 8; i++) difference |= a[i] ^ 0xa6;
  if (difference !== 0) throw operationError();
  return toArrayBuffer(part(out, 8));
}

export function cipherRun(encrypt: boolean, key: CryptoKey, data: Uint8Array, algorithm: Algorithm): ArrayBuffer {
  validateAlgorithm(algorithm, 'encrypt');
  const raw = rawKey(key);
  const bits = raw.length * 8;
  switch (algorithm.name) {
    case 'AES-CTR':
      return ctr(encrypt, `aes-${bits}-ctr`, raw, data, algorithm);
    case 'AES-CBC': {
      const id = cipher(`aes-${bits}-cbc`, raw, algorithm.iv as Uint8Array, encrypt, -1);
      const head = update(id, data);
      return concat(head, finish(id).out);
    }
    case 'AES-GCM':
      return aead(encrypt, `aes-${bits}-gcm`, raw, data, algorithm);
    case 'AES-OCB': {
      const tagLength = (algorithm.tagLength ?? 128) / 8;
      const out = hostAesOcb(encrypt, raw, algorithm.iv as Uint8Array, algorithm.additionalData ?? new Uint8Array(0),
        data, tagLength);
      if (!out) throw operationError();
      return toArrayBuffer(out);
    }
    case 'ChaCha20-Poly1305':
      return aead(encrypt, 'chacha20-poly1305', raw, data, algorithm);
    default:
      return keyWrap(encrypt, raw, data);
  }
}

// ---------------------------------------------------------------------------
// HMAC and KMAC
// ---------------------------------------------------------------------------

/** The block size in bits, HMAC's length when none is asked. */
export function blockSize(hash: HashName | undefined): number | undefined {
  switch (hash) {
    case 'SHA-1':
    case 'SHA-256': return 512;
    case 'SHA-384':
    case 'SHA-512': return 1024;
    case undefined: return undefined;
    default: throw notSupported('Explicit algorithm length member is required');
  }
}

export function macGenerate(algorithm: Algorithm, extractable: boolean, usages: readonly KeyUsage[]): CryptoKey {
  const { name, hash } = algorithm;
  verifyUsages(name, usages, kMacUsages);
  validateAlgorithm(algorithm, 'generateKey');
  const length = algorithm.length ??
    (name === 'HMAC' ? blockSize(hash?.name) as number : name === 'KMAC128' ? 128 : 256);
  usagesNotEmpty(usages);
  const raw = truncateToBitLength(length, random(numBitsToBytes(length)));
  return createKey('secret', extractable, name === 'HMAC' ? { name, length, hash } : { name, length }, usages, raw);
}

export function macImport(
  format: string,
  keyData: Uint8Array | JsonWebKey,
  algorithm: Algorithm,
  extractable: boolean,
  usages: readonly KeyUsage[],
): CryptoKey | undefined {
  const { name, hash } = algorithm;
  const hmac = name === 'HMAC';
  validateAlgorithm(algorithm, 'importKey');
  verifyUsages(name, usages, kMacUsages);
  let raw: Uint8Array;
  switch (format) {
    case 'raw':
      if (!hmac) return undefined;
      raw = keyData as Uint8Array;
      break;
    case 'raw-secret':
      raw = keyData as Uint8Array;
      break;
    case 'jwk': {
      const jwk = keyData as JsonWebKey;
      validateJwk(jwk, 'oct', extractable, usages, 'sig');
      checkJwkAlg(jwk, hmac ? kHashNames[(hash as { name: HashName }).name].jwkHmac : `K${name.slice(4)}`);
      raw = Buffer.from(jwk.k as string, 'base64url');
      break;
    }
    default:
      return undefined;
  }
  let length = raw.length * 8;
  if (length === 0 && hmac) throw dataError('Zero-length key is not supported');
  if (algorithm.length !== undefined) {
    if (numBitsToBytes(algorithm.length) !== raw.length) throw dataError('Invalid key length');
    if (algorithm.length % 8 !== 0) raw = truncateToBitLength(algorithm.length, raw);
    length = algorithm.length;
  }
  if (!hmac) validateKmacKeyLength(length);
  const keyAlgorithm: KeyAlgorithm = { name, length };
  if (hmac) keyAlgorithm.hash = hash;
  return createKey('secret', extractable, keyAlgorithm, usages, raw);
}

export function macSignVerify(key: CryptoKey, data: Uint8Array, algorithm: Algorithm,
  signature: Uint8Array | undefined): ArrayBuffer | boolean {
  const { name, hash } = keyAlgorithm(key);
  let mac: Uint8Array;
  if (name === 'HMAC') {
    mac = hostBytes(hostHmac(kHashNames[(hash as { name: HashName }).name].node, rawKey(key), data));
  } else {
    validateAlgorithm(algorithm, 'sign');
    mac = hostKmac(name === 'KMAC128' ? 128 : 256, rawKey(key), data, algorithm.customization ?? new Uint8Array(0),
      algorithm.outputLength as number);
  }
  if (signature === undefined) return toArrayBuffer(mac);
  return signature.length === mac.length && hostTimingSafeEqual(mac, signature);
}

// ---------------------------------------------------------------------------
// Keys to derive from, and derivation
// ---------------------------------------------------------------------------

export function secretImport(
  format: string,
  keyData: Uint8Array | JsonWebKey,
  algorithm: Algorithm,
  extractable: boolean,
  usages: readonly KeyUsage[],
): CryptoKey | undefined {
  const { name } = algorithm;
  if (extractable) throw syntaxError(`${name} keys are not extractable`);
  for (let i = 0; i < usages.length; i++) {
    if (!ArrayPrototypeIncludes(kDeriveUsages, usages[i])) throw syntaxError(`Unsupported key usage for a ${name} key`);
  }
  if (format !== 'raw' && format !== 'raw-secret') return undefined;
  return createKey('secret', false, { name }, usages, keyData as Uint8Array);
}

function requireBytes(length: number | null): number {
  if (length === null) throw operationError('length cannot be null');
  if (length % 8) throw operationError('length must be a multiple of 8');
  return length;
}

function digestSize(hash: HashName): number {
  switch (hash) {
    case 'SHA-1': return 20;
    case 'SHA-256':
    case 'SHA3-256': return 32;
    case 'SHA-384':
    case 'SHA3-384': return 48;
    default: return 64;
  }
}

export function validateDeriveLength(algorithm: Algorithm, length: number | null): number {
  const bits = requireBytes(length);
  switch (algorithm.name) {
    case 'HKDF':
      if (bits > 255 * digestSize((algorithm.hash as { name: HashName }).name) * 8) {
        throw operationError('length exceeds the maximum derived bit length');
      }
      break;
    case 'PBKDF2':
      if (algorithm.iterations === 0) throw operationError('iterations cannot be zero');
      if (bits !== 0 && (algorithm.iterations as number) > 0x7fffffff) {
        throw operationError('iterations exceeds the implementation limit');
      }
      break;
    default:
      if (bits < 32) throw operationError('length must be >= 32');
  }
  return bits;
}

/** HKDF, PBKDF2 and Argon2. */
export function deriveFromSecret(algorithm: Algorithm, baseKey: CryptoKey, length: number | null): ArrayBuffer {
  const bits = validateDeriveLength(algorithm, length);
  const secret = rawKey(baseKey);
  if (algorithm.name === 'HKDF') {
    validateAlgorithm(algorithm, 'deriveBits');
    if (bits === 0) return new ArrayBuffer(0);
    return toArrayBuffer(hostBytes(hostHkdfSync(kHashNames[(algorithm.hash as { name: HashName }).name].node, secret,
      algorithm.salt as Uint8Array, algorithm.info as Uint8Array, bits / 8)));
  }
  if (algorithm.name === 'PBKDF2') {
    if (bits === 0) return new ArrayBuffer(0);
    return toArrayBuffer(hostBytes(hostPbkdf2Sync(secret, algorithm.salt as Uint8Array,
      algorithm.iterations as number, bits / 8, kHashNames[(algorithm.hash as { name: HashName }).name].node)));
  }
  validateAlgorithm(algorithm, 'deriveBits');
  const argon2 = algorithm.name === 'Argon2d' ? hostArgon2d : algorithm.name === 'Argon2i' ? hostArgon2i : hostArgon2id;
  const out = argon2(secret, algorithm.nonce as Uint8Array, algorithm.secretValue ?? new Uint8Array(0),
    algorithm.associatedData ?? new Uint8Array(0), algorithm.parallelism as number, bits / 8,
    algorithm.memory as number, algorithm.passes as number);
  if (!out) throw operationError();
  return toArrayBuffer(out);
}

// ---------------------------------------------------------------------------
// Digests
// ---------------------------------------------------------------------------

export function digestBytes(algorithm: Algorithm, data: Uint8Array): ArrayBuffer {
  validateMaxBufferLength(data, 'data');
  validateAlgorithm(algorithm, 'digest');
  const output = (algorithm.outputLength as number) / 8;
  const empty = new Uint8Array(0);
  switch (algorithm.name) {
    case 'cSHAKE128':
    case 'cSHAKE256':
      return toArrayBuffer(hostCshake(algorithm.name === 'cSHAKE128' ? 128 : 256, data, output,
        algorithm.functionName ?? empty, algorithm.customization ?? empty));
    case 'TurboSHAKE128':
    case 'TurboSHAKE256':
      return toArrayBuffer(hostTurboShake(algorithm.name === 'TurboSHAKE128' ? 128 : 256,
        algorithm.domainSeparation ?? 0x1f, data, output));
    case 'KT128':
    case 'KT256':
      return toArrayBuffer(hostKangarooTwelve(algorithm.name === 'KT128' ? 128 : 256, data,
        algorithm.customization ?? empty, output));
    default:
      return toArrayBuffer(hostBytes(hostHash(kHashNames[algorithm.name as HashName].node, data, -1)));
  }
}
