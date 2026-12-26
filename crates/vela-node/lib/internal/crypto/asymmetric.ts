// Ported from Node.js v26.12.1, lib/internal/crypto/rsa.js, ec.js, cfrg.js and
// diffiehellman.js, their Web Crypto parts (MIT: see crates/vela-node/LICENSE).
// A public key is kept as its SPKI and a private one as its PKCS#8, as OpenSSL writes them.

import { Buffer } from 'node:buffer';
import {
  ecCurve as hostEcCurve,
  ecPoint as hostEcPoint,
  ecPublic as hostEcPublic,
  generatePrivateKey as hostGeneratePrivateKey,
  generateRsaKey as hostGenerateRsaKey,
  keyAgreement as hostKeyAgreement,
  keyParsePrivate as hostKeyParsePrivate,
  keyParsePublic as hostKeyParsePublic,
  keySign as hostKeySign,
  keyVerify as hostKeyVerify,
  rsaCrypt as hostRsaCrypt,
  rsaDetails as hostRsaDetails,
  rsaEncode as hostRsaEncode,
  rsaSign as hostRsaSign,
  rsaVerify as hostRsaVerify,
} from 'vela:node/crypto';
import { createKey, keyAlgorithm, keyType, keyUsages, rawKey } from 'node:internal/crypto/cryptokey';
import type { CryptoKey, KeyUsage, KeyAlgorithm } from 'node:internal/crypto/cryptokey';
import { kNamedCurves, unsignedInt, validateAlgorithm } from 'node:internal/crypto/algorithms';
import type { Algorithm, AlgorithmName } from 'node:internal/crypto/algorithms';
import * as der from 'node:internal/crypto/der';
import type { OkpName } from 'node:internal/crypto/der';
import {
  dataError, invalidAccess, kHashNames, numBitsToBytes, operationError, toArrayBuffer, truncateToBitLength,
  usagesIn, usagesNotEmpty, validateJwk, verifyUsages,
  part,
} from 'node:internal/crypto/webcrypto_util';
import type { HashName, JsonWebKey } from 'node:internal/crypto/webcrypto_util';

const { JSONParse, TypedArrayPrototypeGetBuffer, Uint8Array, BigInt, Number } = primordials;

export type Pair = { publicKey: CryptoKey; privateKey: CryptoKey };

type Usages = { public: readonly KeyUsage[]; private: readonly KeyUsage[] };

const kSignUsages: Usages = { public: ['verify'], private: ['sign'] };
const kDeriveUsages: Usages = { public: [], private: ['deriveKey', 'deriveBits'] };
const kOaepUsages: Usages = { public: ['encrypt', 'wrapKey'], private: ['decrypt', 'unwrapKey'] };

function usagesFor(name: AlgorithmName): Usages {
  switch (name) {
    case 'RSA-OAEP': return kOaepUsages;
    case 'ECDH':
    case 'X25519': return kDeriveUsages;
    default: return kSignUsages;
  }
}

// What a new pair's two keys may do, of what was asked for.
function pairUsages(name: AlgorithmName, usages: readonly KeyUsage[]): { public: KeyUsage[]; private: KeyUsage[] } {
  const allowed = usagesFor(name);
  verifyUsages(name, usages, [...allowed.public, ...allowed.private]);
  return { public: usagesIn(usages, allowed.public), private: usagesIn(usages, allowed.private) };
}

function pair(
  algorithm: KeyAlgorithm,
  extractable: boolean,
  usages: { public: KeyUsage[]; private: KeyUsage[] },
  spki: Uint8Array,
  pkcs8: Uint8Array,
): Pair {
  return {
    publicKey: createKey('public', true, algorithm, usages.public, spki),
    privateKey: createKey('private', extractable, algorithm, usages.private, pkcs8),
  };
}

function generated(pkcs8: Uint8Array | undefined): [pkcs8: Uint8Array, spki: Uint8Array] {
  if (!pkcs8) throw operationError();
  const { 0: ok, 2: key, 3: spki } = hostKeyParsePrivate(pkcs8);
  if (!ok) throw operationError();
  return [key, spki];
}

export function rsaGenerate(algorithm: Algorithm, extractable: boolean, usages: readonly KeyUsage[]): Pair {
  const split = pairUsages(algorithm.name, usages);
  validateAlgorithm(algorithm, 'generateKey');
  usagesNotEmpty(split.private);
  const exponent = algorithm.publicExponent as Uint8Array;
  const { 0: pkcs8, 1: spki } = generated(
    hostGenerateRsaKey(algorithm.modulusLength as number, unsignedInt(exponent)));
  return pair(rsaKeyAlgorithm(algorithm, spki), extractable, split, spki, pkcs8);
}

export function ecGenerate(algorithm: Algorithm, extractable: boolean, usages: readonly KeyUsage[]): Pair {
  const split = pairUsages(algorithm.name, usages);
  validateAlgorithm(algorithm, 'generateKey');
  usagesNotEmpty(split.private);
  const namedCurve = algorithm.namedCurve as string;
  const { 0: pkcs8, 1: spki } = generated(hostGeneratePrivateKey(namedCurve));
  // The library's own structure may differ from the one an import would be rewritten to.
  const scalar = der.ecScalar(pkcs8);
  const point = der.spkiBits(spki);
  return pair({ name: algorithm.name, namedCurve }, extractable, split, spki, der.ecPkcs8(namedCurve, scalar, point));
}

export function okpGenerate(algorithm: Algorithm, extractable: boolean, usages: readonly KeyUsage[]): Pair {
  const split = pairUsages(algorithm.name, usages);
  usagesNotEmpty(split.private);
  const name = algorithm.name as OkpName;
  const { 0: pkcs8, 1: spki } = generated(hostGeneratePrivateKey(name === 'Ed25519' ? 'ed25519' : 'x25519'));
  return pair({ name }, extractable, split, spki, der.okpPkcs8(name, der.okpScalar(pkcs8)));
}

// ---------------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------------

type Parsed = { type: string; spki: Uint8Array; pkcs8?: Uint8Array };

function asymmetricType(meta: string): string {
  return (JSONParse(meta) as { asymmetricKeyType: string }).asymmetricKeyType;
}

function parseSpki(data: Uint8Array): Parsed {
  if (!der.isSpki(data)) throw dataError();
  const { 0: ok, 2: spki, 3: meta } = hostKeyParsePublic(data);
  if (!ok) throw dataError();
  return { type: asymmetricType(meta), spki };
}

function parsePkcs8(data: Uint8Array): Parsed {
  if (!der.isPkcs8(data)) throw dataError();
  const { 0: ok, 2: pkcs8, 3: spki, 4: meta } = hostKeyParsePrivate(data);
  if (!ok) throw dataError();
  return { type: asymmetricType(meta), spki, pkcs8: new Uint8Array(pkcs8) };
}

function base64url(value: string): Uint8Array {
  return Buffer.from(value, 'base64url');
}

function rsaKeyAlgorithm(algorithm: Algorithm, spki: Uint8Array): KeyAlgorithm {
  const { 0: ok, 1: modulusLength, 2: exponent } = hostRsaDetails(spki);
  if (!ok) throw dataError();
  let value = BigInt(exponent);
  let size = 1;
  while (value >> BigInt(8 * size) > 0n) size++;
  const publicExponent = new Uint8Array(size);
  for (let i = size - 1; i >= 0; i--) {
    publicExponent[i] = Number(value & 0xffn);
    value >>= 8n;
  }
  return { name: algorithm.name, modulusLength, publicExponent, hash: algorithm.hash };
}

function rsaFromJwk(jwk: JsonWebKey): Parsed {
  const n = base64url(jwk.n as string);
  const e = base64url(jwk.e as string);
  if (jwk.d === undefined) return parseSpki(der.rsaSpki(n, e));
  const numbers = [n, e, base64url(jwk.d), base64url(jwk.p as string), base64url(jwk.q as string),
    base64url(jwk.dp as string), base64url(jwk.dq as string), base64url(jwk.qi as string)];
  const { 0: ok, 2: pkcs8, 3: spki, 4: meta } = hostKeyParsePrivate(der.rsaPkcs1(numbers));
  if (!ok) throw dataError();
  return { type: asymmetricType(meta), spki, pkcs8 };
}

export function rsaImport(
  format: string,
  keyData: Uint8Array | JsonWebKey,
  algorithm: Algorithm,
  extractable: boolean,
  usages: readonly KeyUsage[],
): CryptoKey | undefined {
  const allowed = usagesFor(algorithm.name);
  let parsed: Parsed;
  switch (format) {
    case 'spki':
      verifyUsages(algorithm.name, usages, allowed.public);
      parsed = parseSpki(keyData as Uint8Array);
      break;
    case 'pkcs8':
      verifyUsages(algorithm.name, usages, allowed.private);
      parsed = parsePkcs8(keyData as Uint8Array);
      break;
    case 'jwk': {
      const jwk = keyData as JsonWebKey;
      verifyUsages(algorithm.name, usages, jwk.d === undefined ? allowed.public : allowed.private);
      validateJwk(jwk, 'RSA', extractable, usages, algorithm.name === 'RSA-OAEP' ? 'enc' : 'sig');
      if (jwk.alg !== undefined) {
        const names = kHashNames[(algorithm.hash as { name: HashName }).name];
        const expected = algorithm.name === 'RSASSA-PKCS1-v1_5' ? names.jwkRsa :
          algorithm.name === 'RSA-PSS' ? names.jwkRsaPss : names.jwkRsaOaep;
        if (jwk.alg !== expected) throw dataError('JWK "alg" does not match the requested algorithm');
      }
      parsed = rsaFromJwk(jwk);
      break;
    }
    default:
      return undefined;
  }
  if (parsed.type !== 'rsa') throw dataError('Invalid key type');
  return createKey(parsed.pkcs8 ? 'private' : 'public', extractable, rsaKeyAlgorithm(algorithm, parsed.spki),
    usages, parsed.pkcs8 ?? parsed.spki);
}

export function ecImport(
  format: string,
  keyData: Uint8Array | JsonWebKey,
  algorithm: Algorithm,
  extractable: boolean,
  usages: readonly KeyUsage[],
): CryptoKey | undefined {
  const name = algorithm.name;
  const namedCurve = algorithm.namedCurve as string;
  validateAlgorithm(algorithm, 'importKey');
  const allowed = usagesFor(name);
  const size = der.curveBytes(namedCurve);
  let point: Uint8Array;
  let scalar: Uint8Array | undefined;

  // Refuses a scalar that is out of range or not that of the point.
  const checkPair = (scalar: Uint8Array, point: Uint8Array): void => {
    const uncompressed = hostEcPoint(namedCurve, point, 4);
    const derived = hostEcPublic(namedCurve, scalar, 4);
    if (!uncompressed || !derived || Buffer.compare(derived, uncompressed) !== 0) throw dataError();
  };
  const fromParsed = (parsed: Parsed): Uint8Array => {
    if (parsed.type !== 'ec') throw dataError('Invalid key type');
    const bits = der.spkiBits(parsed.spki);
    if (hostEcCurve(parsed.spki) !== kNamedCurves[namedCurve]) throw dataError('Named curve mismatch');
    if (parsed.pkcs8) {
      scalar = der.padLeft(der.ecScalar(parsed.pkcs8), size);
      checkPair(scalar, bits);
    }
    return bits;
  };

  switch (format) {
    case 'spki':
      verifyUsages(name, usages, allowed.public);
      point = fromParsed(parseSpki(keyData as Uint8Array));
      break;
    case 'pkcs8':
      verifyUsages(name, usages, allowed.private);
      point = fromParsed(parsePkcs8(keyData as Uint8Array));
      break;
    case 'jwk': {
      const jwk = keyData as JsonWebKey;
      verifyUsages(name, usages, jwk.d === undefined ? allowed.public : allowed.private);
      validateJwk(jwk, 'EC', extractable, usages, name === 'ECDH' ? 'enc' : 'sig');
      if (jwk.crv !== namedCurve) throw dataError('JWK "crv" does not match the requested algorithm');
      if (name === 'ECDSA' && jwk.alg !== undefined) {
        const named = jwk.alg === 'ES256' ? 'P-256' : jwk.alg === 'ES384' ? 'P-384' :
          jwk.alg === 'ES512' ? 'P-521' : undefined;
        if (named !== namedCurve) throw dataError('JWK "alg" does not match the requested algorithm');
      }
      point = der.concat([[4], der.padLeft(base64url(jwk.x as string), size),
        der.padLeft(base64url(jwk.y as string), size)]);
      if (jwk.d !== undefined) {
        scalar = der.padLeft(base64url(jwk.d), size);
        checkPair(scalar, point);
      }
      break;
    }
    case 'raw':
      verifyUsages(name, usages, allowed.public);
      point = keyData as Uint8Array;
      break;
    default:
      return undefined;
  }
  // On the curve, and uncompressed from here on.
  const checked = hostEcPoint(namedCurve, point, 4);
  if (!checked) throw dataError();
  return scalar === undefined
    ? createKey('public', extractable, { name, namedCurve }, usages, der.ecSpki(namedCurve, checked))
    : createKey('private', extractable, { name, namedCurve }, usages, der.ecPkcs8(namedCurve, scalar, checked));
}

export function okpImport(
  format: string,
  keyData: Uint8Array | JsonWebKey,
  algorithm: Algorithm,
  extractable: boolean,
  usages: readonly KeyUsage[],
): CryptoKey | undefined {
  const name = algorithm.name as OkpName;
  const allowed = usagesFor(name);
  const lowered = name === 'Ed25519' ? 'ed25519' : 'x25519';
  let publicKey: Uint8Array;
  let scalar: Uint8Array | undefined;

  const fromParsed = (parsed: Parsed): Uint8Array => {
    if (parsed.type !== lowered) throw dataError('Invalid key type');
    if (parsed.pkcs8) scalar = der.okpScalar(parsed.pkcs8);
    return der.spkiBits(parsed.spki);
  };

  switch (format) {
    case 'spki':
      verifyUsages(name, usages, allowed.public);
      publicKey = fromParsed(parseSpki(keyData as Uint8Array));
      break;
    case 'pkcs8':
      verifyUsages(name, usages, allowed.private);
      publicKey = fromParsed(parsePkcs8(keyData as Uint8Array));
      break;
    case 'jwk': {
      const jwk = keyData as JsonWebKey;
      verifyUsages(name, usages, jwk.d === undefined ? allowed.public : allowed.private);
      validateJwk(jwk, 'OKP', extractable, usages, name === 'X25519' ? 'enc' : 'sig');
      if (jwk.crv !== name) throw dataError('JWK "crv" Parameter and algorithm name mismatch');
      if (jwk.alg !== undefined && name === 'Ed25519' && jwk.alg !== name && jwk.alg !== 'EdDSA') {
        throw dataError('JWK "alg" does not match the requested algorithm');
      }
      publicKey = base64url(jwk.x as string);
      if (jwk.d !== undefined) {
        scalar = base64url(jwk.d);
        if (scalar.length !== 32) throw dataError();
        const { 1: derived } = generated(der.okpPkcs8(name, scalar));
        if (Buffer.compare(der.okpSpki(name, publicKey), derived) !== 0) throw dataError();
      }
      break;
    }
    case 'raw':
      verifyUsages(name, usages, allowed.public);
      publicKey = keyData as Uint8Array;
      break;
    default:
      return undefined;
  }
  if (publicKey.length !== 32) throw dataError();
  return scalar === undefined
    ? createKey('public', extractable, { name }, usages, der.okpSpki(name, publicKey))
    : createKey('private', extractable, { name }, usages, der.okpPkcs8(name, scalar));
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

/** An EC point, or the 32 bytes of an Ed25519 or X25519 public key. */
export function rawPublicKey(key: CryptoKey): Uint8Array {
  return der.spkiBits(rawKey(key));
}

export function publicSpki(key: CryptoKey): Uint8Array {
  if (keyType(key) === 'public') return rawKey(key);
  const { 1: spki } = generated(rawKey(key));
  return spki;
}

function base64(bytes: Uint8Array): string {
  return Buffer.from(bytes).toString('base64url');
}

/** The members of a JWK that are the key's own, in OpenSSL's order. */
export function asymmetricJwk(key: CryptoKey): JsonWebKey {
  const { name, namedCurve } = keyAlgorithm(key);
  const secret = keyType(key) === 'private';
  switch (name) {
    case 'ECDSA':
    case 'ECDH': return ecJwk(namedCurve as string, rawKey(key), publicSpki(key), secret);
    case 'Ed25519':
    case 'X25519': return okpJwk(name, rawKey(key), publicSpki(key), secret);
    default: return rsaJwk(rawKey(key), secret);
  }
}

// Each takes the key as it is kept, an SPKI or, when `secret`, a PKCS#8.

export function ecJwk(curve: string, data: Uint8Array, spki: Uint8Array, secret: boolean): JsonWebKey {
  const size = der.curveBytes(curve);
  const point = der.spkiBits(spki);
  const jwk: JsonWebKey = {
    kty: 'EC',
    x: base64(part(point, 1, 1 + size)),
    y: base64(part(point, 1 + size)),
    crv: curve,
  };
  return secret ? { ...jwk, d: base64(der.ecScalar(data)) } : jwk;
}

export function okpJwk(name: OkpName, data: Uint8Array, spki: Uint8Array, secret: boolean): JsonWebKey {
  const jwk: JsonWebKey = { kty: 'OKP', crv: name, x: base64(der.spkiBits(spki)) };
  return secret ? { ...jwk, d: base64(der.okpScalar(data)) } : jwk;
}

export function rsaJwk(data: Uint8Array, secret: boolean): JsonWebKey {
  const { 0: ok, 1: pkcs1 } = hostRsaEncode(data, !secret, true);
  if (!ok) throw operationError();
  const numbers = der.integers(pkcs1);
  if (!secret) return { kty: 'RSA', n: base64(numbers[0]), e: base64(numbers[1]) };
  return {
    kty: 'RSA',
    n: base64(numbers[1]),
    e: base64(numbers[2]),
    d: base64(numbers[3]),
    p: base64(numbers[4]),
    q: base64(numbers[5]),
    dp: base64(numbers[6]),
    dq: base64(numbers[7]),
    qi: base64(numbers[8]),
  };
}

// ---------------------------------------------------------------------------
// Operations
// ---------------------------------------------------------------------------

function hashName(hash: { name: string } | undefined): string {
  return kHashNames[(hash as { name: HashName }).name].node;
}

function requireType(key: CryptoKey, type: 'public' | 'private'): void {
  if (keyType(key) !== type) throw invalidAccess(`Key must be a ${type} key`);
}

export function rsaOaep(encrypt: boolean, key: CryptoKey, data: Uint8Array, algorithm: Algorithm): ArrayBuffer {
  validateAlgorithm(algorithm, 'encrypt');
  if (keyType(key) !== (encrypt ? 'public' : 'private')) {
    throw invalidAccess('The requested operation is not valid for the provided key');
  }
  const { 0: ok, 1: bytes } = hostRsaCrypt(rawKey(key), data, encrypt, true, hashName(keyAlgorithm(key).hash),
    algorithm.label ?? new Uint8Array(0), hashName(keyAlgorithm(key).hash));
  if (!ok) throw operationError();
  return toArrayBuffer(bytes);
}

export function rsaSignVerify(key: CryptoKey, data: Uint8Array, algorithm: Algorithm,
  signature: Uint8Array | undefined): ArrayBuffer | boolean {
  requireType(key, signature === undefined ? 'private' : 'public');
  const { name, hash } = keyAlgorithm(key);
  let digest = hashName(hash);
  let salt = -1;
  if (name === 'RSA-PSS') {
    salt = algorithm.saltLength as number;
    if (salt > 0x7fffffff) {
      if (signature !== undefined) return false;
      throw operationError();
    }
    digest = `pss-${digest}`;
  }
  if (signature !== undefined) return hostRsaVerify(digest, rawKey(key), data, signature, salt, false);
  const out = hostRsaSign(digest, rawKey(key), data, salt, false);
  if (out.length === 0) throw operationError();
  return toArrayBuffer(out);
}

export function ecdsaSignVerify(key: CryptoKey, data: Uint8Array, algorithm: Algorithm,
  signature: Uint8Array | undefined): ArrayBuffer | boolean {
  requireType(key, signature === undefined ? 'private' : 'public');
  const digest = hashName(algorithm.hash);
  const size = der.curveBytes(keyAlgorithm(key).namedCurve as string);
  if (signature !== undefined) {
    return signature.length === 2 * size &&
      hostKeyVerify(digest, rawKey(key), data, der.signatureToDer(signature), false);
  }
  const out = hostKeySign(digest, rawKey(key), data, false);
  if (out.length === 0) throw operationError();
  return toArrayBuffer(der.signatureFromDer(out, size));
}

export function eddsaSignVerify(key: CryptoKey, data: Uint8Array,
  signature: Uint8Array | undefined): ArrayBuffer | boolean {
  requireType(key, signature === undefined ? 'private' : 'public');
  if (signature !== undefined) return hostKeyVerify('ed25519', rawKey(key), data, signature, false);
  const out = hostKeySign('ed25519', rawKey(key), data, false);
  if (out.length === 0) throw operationError();
  return toArrayBuffer(out);
}

/** ECDH and X25519; `length` in bits, or null for all of the secret. */
export function agreementBits(algorithm: Algorithm, baseKey: CryptoKey, length: number | null): ArrayBuffer {
  validateAlgorithm(algorithm, 'deriveBits');
  const key = algorithm.public as CryptoKey;
  if (keyType(baseKey) !== 'private') throw invalidAccess('baseKey must be a private key');
  const theirs = keyAlgorithm(key);
  const ours = keyAlgorithm(baseKey);
  if (theirs.name !== ours.name) throw invalidAccess('The public and private keys must be of the same type');
  if (theirs.name === 'ECDH' && theirs.namedCurve !== ours.namedCurve) throw invalidAccess('Named curve mismatch');
  const secret = hostKeyAgreement(rawKey(baseKey), rawKey(key));
  if (!secret) throw operationError();
  if (length === null) return toArrayBuffer(secret);
  const size = numBitsToBytes(length);
  if (secret.length < size) throw operationError('derived bit length is too small');
  if (length % 8 === 0) return toArrayBuffer(part(secret, 0, size));
  return TypedArrayPrototypeGetBuffer(truncateToBitLength(length, secret)) as ArrayBuffer;
}
