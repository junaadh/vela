// Ported from Node.js v26.12.1, lib/internal/crypto/webcrypto.js (MIT: see crates/vela-node/LICENSE).

import { defineToStringTag, lazyDOMException, makeEnumerable } from 'node:internal/util';
import { isPromise } from 'node:internal/util/types';
import { codes } from 'node:internal/errors';
import { converters as webidl, requiredArguments } from 'node:internal/webidl';
import { Buffer } from 'node:buffer';
import { copyUsages, createKey, CryptoKey, keyAlgorithm, keyExtractable, keyType, keyUsages, rawKey,
} from 'node:internal/crypto/cryptokey';
import type { KeyUsage } from 'node:internal/crypto/cryptokey';
import {
  bufferBytes, normalizeAlgorithm, toAlgorithmIdentifier, toBoolean, toBufferSource, toCryptoKey, toDOMString,
  toEnforcedUnsignedLong, toJsonWebKey, toKeyFormat, toKeyUsages, validateAlgorithm, validateMaxBufferLength,
} from 'node:internal/crypto/algorithms';
import type { Algorithm, AlgorithmName, Operation } from 'node:internal/crypto/algorithms';
import * as asymmetric from 'node:internal/crypto/asymmetric';
import * as symmetric from 'node:internal/crypto/symmetric';
import { invalidAccess, kHashNames, notSupported, operationError, verifyUsages,
} from 'node:internal/crypto/webcrypto_util';
import type { HashName, JsonWebKey } from 'node:internal/crypto/webcrypto_util';

const {
  ArrayIsArray,
  ArrayPrototypeIncludes,
  JSONParse,
  JSONStringify,
  MathCeil,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectKeys,
  ObjectPrototypeHasOwnProperty,
  ObjectSetPrototypeOf,
  PromiseReject,
  PromiseResolve,
  ReflectApply,
  StringPrototypeRepeat,
  StringPrototypeSlice,
  StringPrototypeStartsWith,
  Uint8Array,
  ArrayBuffer,
  ArrayBufferIsView,
  ArrayPrototype,
} = primordials;
const { ERR_ILLEGAL_CONSTRUCTOR, ERR_INVALID_ARG_TYPE, ERR_INVALID_ARG_VALUE, ERR_INVALID_THIS } = codes;

type Data = ArrayBuffer | ArrayBufferView;
type KeyData = Uint8Array | JsonWebKey;

const kArgumentContexts = [
  '1st argument', '2nd argument', '3rd argument', '4th argument', '5th argument', '6th argument', '7th argument',
];

// The receiver and the number of arguments; each argument is converted with what this gives.
function prepare(receiver: unknown, method: string, count: number, required: number): string {
  if (receiver !== subtle) throw new ERR_INVALID_THIS('SubtleCrypto');
  const prefix = `Failed to execute '${method}' on 'SubtleCrypto'`;
  requiredArguments(count, required, { prefix });
  return prefix;
}

function argument(prefix: string, index: number): { prefix: string; context: string } {
  return { prefix, context: kArgumentContexts[index] };
}

function hasUsage(key: CryptoKey, usage: KeyUsage): boolean {
  return ArrayPrototypeIncludes(keyUsages(key), usage);
}

function requireAlgorithm(algorithm: Algorithm, key: CryptoKey): void {
  if (algorithm.name !== keyAlgorithm(key).name) throw invalidAccess('Key algorithm mismatch');
}

function normalizeEither(algorithm: unknown, first: Operation, second: Operation): Algorithm {
  try {
    return normalizeAlgorithm(algorithm, first);
  } catch {
    return normalizeAlgorithm(algorithm, second);
  }
}

// ---------------------------------------------------------------------------
// Digest, generation, derivation
// ---------------------------------------------------------------------------

function digestImpl(receiver: unknown, args: ArrayLike<unknown>): ArrayBuffer {
  const prefix = prepare(receiver, 'digest', args.length, 2);
  const algorithm = toAlgorithmIdentifier(args[0], argument(prefix, 0));
  const data = toBufferSource(args[1], argument(prefix, 1));
  const normalized = normalizeAlgorithm(algorithm, 'digest');
  return symmetric.digestBytes(normalized, bufferBytes(data));
}

function generateKeyImpl(receiver: unknown, args: ArrayLike<unknown>): CryptoKey | asymmetric.Pair {
  const prefix = prepare(receiver, 'generateKey', args.length, 3);
  const algorithm = toAlgorithmIdentifier(args[0], argument(prefix, 0));
  const extractable = toBoolean(args[1], argument(prefix, 1));
  const usages = toKeyUsages(args[2], argument(prefix, 2));
  const normalized = normalizeAlgorithm(algorithm, 'generateKey');
  switch (normalized.name) {
    case 'RSASSA-PKCS1-v1_5':
    case 'RSA-PSS':
    case 'RSA-OAEP':
      return asymmetric.rsaGenerate(normalized, extractable, usages);
    case 'Ed25519':
    case 'X25519':
      return asymmetric.okpGenerate(normalized, extractable, usages);
    case 'ECDSA':
    case 'ECDH':
      return asymmetric.ecGenerate(normalized, extractable, usages);
    case 'HMAC':
    case 'KMAC128':
    case 'KMAC256':
      return symmetric.macGenerate(normalized, extractable, usages);
    default:
      return symmetric.cipherGenerate(normalized, extractable, usages);
  }
}

// The bits of a derivation, by the base key's algorithm.
function derive(algorithm: Algorithm, baseKey: CryptoKey, length: number | null): ArrayBuffer {
  switch (algorithm.name) {
    case 'X25519':
    case 'ECDH':
      return asymmetric.agreementBits(algorithm, baseKey, length);
    default:
      return symmetric.deriveFromSecret(algorithm, baseKey, length);
  }
}

function requireDerivation(algorithm: Algorithm, baseKey: CryptoKey, usage: 'deriveKey' | 'deriveBits'): void {
  if (!hasUsage(baseKey, usage)) throw invalidAccess(`baseKey does not have ${usage} usage`);
  requireAlgorithm(algorithm, baseKey);
}

function deriveBitsImpl(receiver: unknown, args: ArrayLike<unknown>): ArrayBuffer {
  const prefix = prepare(receiver, 'deriveBits', args.length, 2);
  const algorithm = toAlgorithmIdentifier(args[0], argument(prefix, 0));
  const baseKey = toCryptoKey(args[1], argument(prefix, 1));
  const given = args.length > 2 ? args[2] : null;
  const length = given === null || given === undefined ? null : toEnforcedUnsignedLong(given, argument(prefix, 2));
  const normalized = normalizeAlgorithm(algorithm, 'deriveBits');
  requireDerivation(normalized, baseKey, 'deriveBits');
  return derive(normalized, baseKey, length);
}

/** The bits a key of this algorithm is derived from; null for all there are. */
function keyLength(algorithm: Algorithm): number | null {
  validateAlgorithm(algorithm, 'get key length');
  const { name, length, hash } = algorithm;
  switch (name) {
    case 'HMAC':
      if (length === 0) throw new ERR_INVALID_ARG_VALUE('algorithm.length', length, 'must not be zero');
      return length === undefined ? symmetric.blockSize(hash?.name) as number : length;
    case 'KMAC128':
    case 'KMAC256':
      return length ?? (name === 'KMAC128' ? 128 : 256);
    case 'HKDF':
    case 'PBKDF2':
    case 'Argon2d':
    case 'Argon2i':
    case 'Argon2id':
      return null;
    case 'ChaCha20-Poly1305':
      return 256;
    default:
      if (length !== 128 && length !== 192 && length !== 256) throw operationError('Invalid key length');
      return length;
  }
}

function deriveKeyImpl(receiver: unknown, args: ArrayLike<unknown>): CryptoKey {
  const prefix = prepare(receiver, 'deriveKey', args.length, 5);
  const algorithm = toAlgorithmIdentifier(args[0], argument(prefix, 0));
  const baseKey = toCryptoKey(args[1], argument(prefix, 1));
  const derived = toAlgorithmIdentifier(args[2], argument(prefix, 2));
  const extractable = toBoolean(args[3], argument(prefix, 3));
  const usages = toKeyUsages(args[4], argument(prefix, 4));
  const normalized = normalizeAlgorithm(algorithm, 'deriveBits');
  const forImport = normalizeAlgorithm(derived, 'importKey');
  const forLength = normalizeAlgorithm(derived, 'get key length');
  requireDerivation(normalized, baseKey, 'deriveKey');
  const secret = derive(normalized, baseKey, keyLength(forLength));
  return importSync('raw-secret', new Uint8Array(secret), forImport, extractable, usages);
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

function requireType(key: CryptoKey, type: 'public' | 'private'): void {
  if (keyType(key) !== type) throw invalidAccess(`Key must be a ${type} key`);
}

function exportSpki(key: CryptoKey): ArrayBuffer | undefined {
  if (keyType(key) === 'secret') return undefined;
  requireType(key, 'public');
  return new Uint8Array(rawKey(key)).buffer as ArrayBuffer;
}

function exportPkcs8(key: CryptoKey): ArrayBuffer | undefined {
  if (keyType(key) === 'secret') return undefined;
  requireType(key, 'private');
  return new Uint8Array(rawKey(key)).buffer as ArrayBuffer;
}

function exportRawPublic(key: CryptoKey): ArrayBuffer | undefined {
  switch (keyAlgorithm(key).name) {
    case 'ECDSA':
    case 'ECDH':
    case 'Ed25519':
    case 'X25519':
      requireType(key, 'public');
      return new Uint8Array(asymmetric.rawPublicKey(key)).buffer as ArrayBuffer;
    default:
      return undefined;
  }
}

function exportRawSecret(key: CryptoKey, format: string): ArrayBuffer | undefined {
  switch (keyAlgorithm(key).name) {
    case 'AES-CTR':
    case 'AES-CBC':
    case 'AES-GCM':
    case 'AES-KW':
    case 'HMAC':
      break;
    case 'AES-OCB':
    case 'KMAC128':
    case 'KMAC256':
    case 'ChaCha20-Poly1305':
      if (format !== 'raw-secret') return undefined;
      break;
    default:
      return undefined;
  }
  return new Uint8Array(rawKey(key)).buffer as ArrayBuffer;
}

function exportJwk(key: CryptoKey): JsonWebKey | undefined {
  const algorithm = keyAlgorithm(key);
  const { name } = algorithm;
  const hash = algorithm.hash?.name as HashName;
  let alg: string | undefined;
  switch (name) {
    case 'RSASSA-PKCS1-v1_5':
      alg = kHashNames[hash].jwkRsa;
      break;
    case 'RSA-PSS':
      alg = kHashNames[hash].jwkRsaPss;
      break;
    case 'RSA-OAEP':
      alg = kHashNames[hash].jwkRsaOaep;
      break;
    case 'ECDSA':
    case 'ECDH':
    case 'X25519':
      break;
    case 'Ed25519':
      alg = name;
      break;
    case 'ChaCha20-Poly1305':
      alg = 'C20P';
      break;
    case 'HMAC':
      alg = kHashNames[hash].jwkHmac;
      break;
    case 'KMAC128':
      alg = 'K128';
      break;
    case 'KMAC256':
      alg = 'K256';
      break;
    default:
      alg = symmetric.aesJwkName(name, algorithm.length as number);
  }
  // The members in the order OpenSSL adds them to what Node gives it.
  // None is assigned: a setter on `Object.prototype` would see the key.
  return {
    key_ops: copyUsages(keyUsages(key)) as string[],
    ext: keyExtractable(key),
    ...(alg === undefined ? undefined : { alg }),
    ...(keyType(key) === 'secret'
      ? { kty: 'oct', k: Buffer.from(rawKey(key)).toString('base64url') }
      : asymmetric.asymmetricJwk(key)),
  };
}

function exportSync(format: string, key: CryptoKey): ArrayBuffer | JsonWebKey {
  const { name } = keyAlgorithm(key);
  try {
    normalizeAlgorithm({ name }, 'exportKey');
  } catch {
    throw notSupported(`${name} key export is not supported`);
  }
  if (!keyExtractable(key)) throw invalidAccess('key is not extractable');
  const type = keyType(key);
  let result: ArrayBuffer | JsonWebKey | undefined;
  switch (format) {
    case 'spki':
      result = exportSpki(key);
      break;
    case 'pkcs8':
      result = exportPkcs8(key);
      break;
    case 'jwk':
      result = exportJwk(key);
      break;
    case 'raw-secret':
      if (type === 'secret') result = exportRawSecret(key, format);
      break;
    case 'raw-public':
      result = exportRawPublic(key);
      break;
    case 'raw':
      result = type === 'secret' ? exportRawSecret(key, format) : exportRawPublic(key);
      break;
  }
  if (!result) throw notSupported(`Unable to export ${name} ${type} key using ${format} format`);
  return result;
}

function exportKeyImpl(receiver: unknown, args: ArrayLike<unknown>): ArrayBuffer | JsonWebKey {
  const prefix = prepare(receiver, 'exportKey', args.length, 2);
  const format = toKeyFormat(args[0], argument(prefix, 0)) as string;
  const key = toCryptoKey(args[1], argument(prefix, 1));
  return exportSync(format, key);
}

// ---------------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------------

function importAs(
  format: string,
  keyData: KeyData,
  algorithm: Algorithm,
  extractable: boolean,
  usages: readonly KeyUsage[],
): CryptoKey | undefined {
  // "raw-public" and "raw-secret" are "raw" to the algorithms that had it first.
  const alias = (other: string): string => (format === other ? 'raw' : format);
  switch (algorithm.name) {
    case 'RSASSA-PKCS1-v1_5':
    case 'RSA-PSS':
    case 'RSA-OAEP':
      return asymmetric.rsaImport(format, keyData, algorithm, extractable, usages);
    case 'ECDSA':
    case 'ECDH':
      return asymmetric.ecImport(alias('raw-public'), keyData, algorithm, extractable, usages);
    case 'Ed25519':
    case 'X25519':
      return asymmetric.okpImport(alias('raw-public'), keyData, algorithm, extractable, usages);
    case 'HMAC':
    case 'KMAC128':
    case 'KMAC256':
      return symmetric.macImport(format, keyData, algorithm, extractable, usages);
    case 'HKDF':
    case 'PBKDF2':
      return symmetric.secretImport(alias('raw-secret'), keyData, algorithm, extractable, usages);
    case 'Argon2d':
    case 'Argon2i':
    case 'Argon2id':
      return format === 'raw-secret'
        ? symmetric.secretImport(format, keyData, algorithm, extractable, usages) : undefined;
    default:
      return symmetric.cipherImport(format, keyData, algorithm, extractable, usages);
  }
}

function importSync(
  format: string,
  keyData: KeyData,
  algorithm: Algorithm,
  extractable: boolean,
  usages: readonly KeyUsage[],
): CryptoKey {
  const key = importAs(format, keyData, algorithm, extractable, usages);
  if (!key) throw notSupported(`Unable to import ${algorithm.name} using ${format} format`);
  const type = keyType(key);
  if (type !== 'public' && keyUsages(key).length === 0) {
    throw lazyDOMException(`Usages cannot be empty when importing a ${type} key.`, 'SyntaxError');
  }
  return key;
}

/** `KeyObject.prototype.toCryptoKey`: the import of a key's DER, or of a secret's bytes. */
export function importKeyObject(
  type: 'secret' | 'public' | 'private',
  bytes: Uint8Array,
  algorithm: unknown,
  extractable: unknown,
  usages: unknown,
): CryptoKey {
  const prefix = "Failed to execute 'toCryptoKey' on 'KeyObject'";
  const normalized = normalizeAlgorithm(toAlgorithmIdentifier(algorithm, argument(prefix, 0)), 'importKey');
  const extract = toBoolean(extractable, argument(prefix, 1));
  const uses = toKeyUsages(usages, argument(prefix, 2));
  const asymmetricName = ArrayPrototypeIncludes(
    ['RSASSA-PKCS1-v1_5', 'RSA-PSS', 'RSA-OAEP', 'ECDSA', 'ECDH', 'Ed25519', 'X25519'], normalized.name);
  if (asymmetricName === (type === 'secret')) throw notSupported('Unrecognized algorithm name');
  const format = type === 'secret' ? 'raw-secret' : type === 'public' ? 'spki' : 'pkcs8';
  return importSync(format, new Uint8Array(bytes), normalized, extract, uses);
}

function importKeyImpl(receiver: unknown, args: ArrayLike<unknown>): CryptoKey {
  const prefix = prepare(receiver, 'importKey', args.length, 5);
  const format = toKeyFormat(args[0], argument(prefix, 0)) as string;
  const given = args[1];
  const isBytes = ArrayBufferIsView(given) || given instanceof ArrayBuffer;
  const keyData = isBytes
    ? toBufferSource(given, argument(prefix, 1))
    : toJsonWebKey(given, argument(prefix, 1)) as JsonWebKey;
  const algorithm = toAlgorithmIdentifier(args[2], argument(prefix, 2));
  const extractable = toBoolean(args[3], argument(prefix, 3));
  const usages = toKeyUsages(args[4], argument(prefix, 4));
  const normalized = normalizeAlgorithm(algorithm, 'importKey');
  if ((format === 'jwk') === isBytes) {
    throw new ERR_INVALID_ARG_TYPE('keyData', format === 'jwk' ? 'JsonWebKey' : 'BufferSource', keyData);
  }
  return importSync(format, isBytes ? bufferBytes(keyData as Data) : keyData as JsonWebKey, normalized, extractable,
    usages);
}

// ---------------------------------------------------------------------------
// Encryption, wrapping and signatures
// ---------------------------------------------------------------------------

function cipherOrWrap(encrypt: boolean, algorithm: Algorithm, key: CryptoKey, data: Uint8Array): ArrayBuffer {
  validateMaxBufferLength(data, 'data');
  if (algorithm.name === 'RSA-OAEP') return asymmetric.rsaOaep(encrypt, key, data, algorithm);
  return symmetric.cipherRun(encrypt, key, data, algorithm);
}

function cryptImpl(receiver: unknown, args: ArrayLike<unknown>, encrypt: boolean): ArrayBuffer {
  const method = encrypt ? 'encrypt' : 'decrypt';
  const prefix = prepare(receiver, method, args.length, 3);
  const algorithm = toAlgorithmIdentifier(args[0], argument(prefix, 0));
  const key = toCryptoKey(args[1], argument(prefix, 1));
  const data = toBufferSource(args[2], argument(prefix, 2));
  const normalized = normalizeAlgorithm(algorithm, method);
  requireAlgorithm(normalized, key);
  if (!hasUsage(key, method)) throw invalidAccess(`Unable to use this key to ${method}`);
  return cipherOrWrap(encrypt, normalized, key, bufferBytes(data));
}

// The JSON a wrapped key is, with nothing a program put on `Object.prototype`.
function detach(value: unknown): void {
  if (value === null || typeof value !== 'object') return;
  ObjectSetPrototypeOf(value, null);
  if (ArrayIsArray(value)) {
    ObjectSetPrototypeOf(value, ArrayPrototype);
    for (let i = 0; i < value.length; i++) detach(value[i]);
    return;
  }
  const keys = ObjectKeys(value);
  for (let i = 0; i < keys.length; i++) detach((value as Record<string, unknown>)[keys[i]]);
}

function parseJwk(data: ArrayBuffer): JsonWebKey {
  let key: JsonWebKey;
  try {
    const result: unknown = JSONParse(new TextDecoder('utf-8', { fatal: true }).decode(data));
    detach(result);
    key = toJsonWebKey(result) as JsonWebKey;
  } catch (cause) {
    throw new DOMException('Invalid wrapped JWK key', { name: 'DataError', cause });
  }
  if (key.kty === undefined) throw lazyDOMException('Invalid wrapped JWK key', 'DataError');
  return key;
}

function wrapKeyImpl(receiver: unknown, args: ArrayLike<unknown>): ArrayBuffer {
  const prefix = prepare(receiver, 'wrapKey', args.length, 4);
  const format = toKeyFormat(args[0], argument(prefix, 0)) as string;
  const key = toCryptoKey(args[1], argument(prefix, 1));
  const wrappingKey = toCryptoKey(args[2], argument(prefix, 2));
  const algorithm = toAlgorithmIdentifier(args[3], argument(prefix, 3));
  const normalized = normalizeEither(algorithm, 'wrapKey', 'encrypt');
  requireAlgorithm(normalized, wrappingKey);
  if (!hasUsage(wrappingKey, 'wrapKey')) throw invalidAccess('Unable to use this key to wrapKey');
  const exported = exportSync(format, key);
  let bytes: Uint8Array;
  if (format === 'jwk') {
    detach(exported);
    let json = JSONStringify(exported);
    if (normalized.name === 'AES-KW' && json.length % 8 !== 0) {
      json += StringPrototypeRepeat(' ', 8 - (json.length % 8));
    }
    bytes = new TextEncoder().encode(json);
  } else {
    bytes = new Uint8Array(exported as ArrayBuffer);
  }
  return cipherOrWrap(true, normalized, wrappingKey, bytes);
}

function unwrapKeyImpl(receiver: unknown, args: ArrayLike<unknown>): CryptoKey {
  const prefix = prepare(receiver, 'unwrapKey', args.length, 7);
  const format = toKeyFormat(args[0], argument(prefix, 0)) as string;
  const wrapped = toBufferSource(args[1], argument(prefix, 1));
  const unwrappingKey = toCryptoKey(args[2], argument(prefix, 2));
  const algorithm = toAlgorithmIdentifier(args[3], argument(prefix, 3));
  const unwrapped = toAlgorithmIdentifier(args[4], argument(prefix, 4));
  const extractable = toBoolean(args[5], argument(prefix, 5));
  const usages = toKeyUsages(args[6], argument(prefix, 6));
  const normalized = normalizeEither(algorithm, 'unwrapKey', 'decrypt');
  const forImport = normalizeAlgorithm(unwrapped, 'importKey');
  requireAlgorithm(normalized, unwrappingKey);
  if (!hasUsage(unwrappingKey, 'unwrapKey')) throw invalidAccess('Unable to use this key to unwrapKey');
  const bytes = cipherOrWrap(false, normalized, unwrappingKey, bufferBytes(wrapped));
  const keyData = format === 'jwk' ? parseJwk(bytes) : new Uint8Array(bytes);
  return importSync(format, keyData, forImport, extractable, usages);
}

function signVerify(algorithm: object | string, key: CryptoKey, data: Uint8Array,
  signature: Uint8Array | undefined): ArrayBuffer | boolean {
  const operation = signature === undefined ? 'sign' : 'verify';
  const normalized = normalizeAlgorithm(algorithm, operation);
  requireAlgorithm(normalized, key);
  if (!hasUsage(key, operation)) throw invalidAccess(`Unable to use this key to ${operation}`);
  validateMaxBufferLength(data, 'data');
  switch (normalized.name) {
    case 'RSA-PSS':
    case 'RSASSA-PKCS1-v1_5':
      return asymmetric.rsaSignVerify(key, data, normalized, signature);
    case 'ECDSA':
      return asymmetric.ecdsaSignVerify(key, data, normalized, signature);
    case 'Ed25519':
      return asymmetric.eddsaSignVerify(key, data, signature);
    default:
      return symmetric.macSignVerify(key, data, normalized, signature);
  }
}

function signImpl(receiver: unknown, args: ArrayLike<unknown>): ArrayBuffer | boolean {
  const prefix = prepare(receiver, 'sign', args.length, 3);
  const algorithm = toAlgorithmIdentifier(args[0], argument(prefix, 0));
  const key = toCryptoKey(args[1], argument(prefix, 1));
  const data = toBufferSource(args[2], argument(prefix, 2));
  return signVerify(algorithm, key, bufferBytes(data), undefined);
}

function verifyImpl(receiver: unknown, args: ArrayLike<unknown>): ArrayBuffer | boolean {
  const prefix = prepare(receiver, 'verify', args.length, 4);
  const algorithm = toAlgorithmIdentifier(args[0], argument(prefix, 0));
  const key = toCryptoKey(args[1], argument(prefix, 1));
  const signature = toBufferSource(args[2], argument(prefix, 2));
  const data = toBufferSource(args[3], argument(prefix, 3));
  return signVerify(algorithm, key, bufferBytes(data), bufferBytes(signature));
}

// ---------------------------------------------------------------------------
// Public keys and key encapsulation
// ---------------------------------------------------------------------------

function publicUsages(name: string): readonly KeyUsage[] {
  switch (name) {
    case 'RSA-OAEP': return ['encrypt', 'wrapKey'];
    case 'ECDH':
    case 'X25519': return [];
    default: return ['verify'];
  }
}

function getPublicKeyImpl(receiver: unknown, args: ArrayLike<unknown>): CryptoKey {
  const prefix = prepare(receiver, 'getPublicKey', args.length, 2);
  const key = toCryptoKey(args[0], argument(prefix, 0));
  const usages = toKeyUsages(args[1], argument(prefix, 1));
  const type = keyType(key);
  if (type !== 'private') {
    throw lazyDOMException('key must be a private key', type === 'secret' ? 'NotSupportedError' : 'InvalidAccessError');
  }
  const algorithm = keyAlgorithm(key);
  verifyUsages(algorithm.name, usages, publicUsages(algorithm.name));
  return createKey('public', true, algorithm, usages, asymmetric.publicSpki(key));
}

// No algorithm here encapsulates a key, so normalizing one always throws; the
// methods are here to refuse as Node's do.
function encapsulationImpl(receiver: unknown, args: ArrayLike<unknown>, method: string, required: number): never {
  const prefix = prepare(receiver, method, args.length, required);
  const algorithm = toAlgorithmIdentifier(args[0], argument(prefix, 0));
  toCryptoKey(args[1], argument(prefix, 1));
  let index = 2;
  if (StringPrototypeStartsWith(method, 'decapsulate')) {
    toBufferSource(args[index], argument(prefix, index));
    index++;
  }
  let shared: object | string | undefined;
  if (required - index === 3) {
    shared = toAlgorithmIdentifier(args[index], argument(prefix, index));
    toBoolean(args[index + 1], argument(prefix, index + 1));
    toKeyUsages(args[index + 2], argument(prefix, index + 2));
  }
  normalizeAlgorithm(algorithm, StringPrototypeStartsWith(method, 'en') ? 'encapsulate' : 'decapsulate');
  if (shared !== undefined) normalizeAlgorithm(shared, 'importKey');
  throw notSupported();
}

// ---------------------------------------------------------------------------
// supports()
// ---------------------------------------------------------------------------

function canImportRawSecret(algorithm: Algorithm, length: number): boolean {
  switch (algorithm.name) {
    case 'AES-OCB':
    case 'AES-KW':
    case 'AES-GCM':
    case 'AES-CTR':
    case 'AES-CBC':
      return length === 128 || length === 192 || length === 256;
    case 'ChaCha20-Poly1305':
      return length === 256;
    case 'HKDF':
    case 'PBKDF2':
    case 'Argon2i':
    case 'Argon2d':
    case 'Argon2id':
      return true;
    case 'HMAC':
    case 'KMAC128':
    case 'KMAC256':
      if (algorithm.name === 'HMAC' && length === 0) return false;
      return algorithm.length === undefined || MathCeil(algorithm.length / 8) * 8 === length;
    default:
      return false;
  }
}

function check(operation: string, algorithm: unknown, length: number | null): boolean {
  let op = operation;
  if (op === 'encapsulateBits' || op === 'encapsulateKey') op = 'encapsulate';
  if (op === 'decapsulateBits' || op === 'decapsulateKey') op = 'decapsulate';
  let normalized: Algorithm;
  try {
    normalized = normalizeAlgorithm(algorithm, op as Operation);
    validateAlgorithm(normalized, op as Operation);
  } catch {
    if (op === 'wrapKey') return check('encrypt', algorithm, null);
    if (op === 'unwrapKey') return check('decrypt', algorithm, null);
    return false;
  }
  if (op === 'generateKey') {
    return !(normalized.name === 'HMAC' && normalized.length === undefined &&
      StringPrototypeStartsWith((normalized.hash as { name: string }).name, 'SHA3-'));
  }
  if (op !== 'deriveBits') return true;
  switch (normalized.name) {
    case 'HKDF':
    case 'PBKDF2':
    case 'Argon2d':
    case 'Argon2i':
    case 'Argon2id':
      symmetric.validateDeriveLength(normalized, length);
      break;
    case 'X25519':
      return !((length as number) > 256);
    case 'ECDH': {
      const curve = keyAlgorithm(normalized.public as CryptoKey).namedCurve;
      return !((length as number) > (curve === 'P-256' ? 256 : curve === 'P-384' ? 384 : 528));
    }
  }
  return true;
}

const kOperations = [
  'decapsulateBits', 'decapsulateKey', 'decrypt', 'deriveBits', 'deriveKey', 'digest', 'encapsulateBits',
  'encapsulateKey', 'encrypt', 'exportKey', 'generateKey', 'getPublicKey', 'importKey', 'sign', 'unwrapKey', 'verify',
  'wrapKey',
];

function supportsImpl(args: ArrayLike<unknown>): boolean {
  const prefix = "Failed to execute 'supports' on 'SubtleCrypto'";
  requiredArguments(args.length, 2, { prefix });
  let operation = toDOMString(args[0], argument(prefix, 0));
  const algorithm = toAlgorithmIdentifier(args[1], argument(prefix, 1));
  const third = args.length > 2 ? args[2] : null;
  let length: number | null = null;
  let additional: object | string | undefined;
  if (third === null || third === undefined || typeof third === 'number') {
    if (typeof third === 'number') length = toEnforcedUnsignedLong(third, argument(prefix, 2));
  } else {
    additional = toAlgorithmIdentifier(third, argument(prefix, 2));
  }
  if (!ArrayPrototypeIncludes(kOperations, operation)) return false;
  if (additional !== undefined && operation === 'deriveKey') {
    if (!check('importKey', additional, null)) return false;
    try {
      length = keyLength(normalizeAlgorithm(additional, 'get key length'));
    } catch {
      return false;
    }
    operation = 'deriveBits';
  } else if (additional !== undefined && operation === 'wrapKey') {
    if (!check('exportKey', additional, null)) return false;
  } else if (additional !== undefined && operation === 'unwrapKey') {
    if (!check('importKey', additional, null)) return false;
  } else if (operation === 'getPublicKey') {
    let name: AlgorithmName;
    try {
      name = normalizeAlgorithm(algorithm, 'exportKey').name;
    } catch {
      return false;
    }
    switch (StringPrototypeSlice(name, 0, 2)) {
      case 'RS':
      case 'EC':
      case 'Ed':
      case 'X2':
        return true;
      default:
        return false;
    }
  } else if (additional !== undefined && (operation === 'encapsulateKey' || operation === 'decapsulateKey')) {
    try {
      const shared = normalizeAlgorithm(additional, 'importKey');
      validateAlgorithm(shared, 'importKey');
      if (!canImportRawSecret(shared, 256)) return false;
    } catch {
      return false;
    }
  }
  try {
    return check(operation, algorithm, length);
  } catch {
    return false;
  }
}

// ---------------------------------------------------------------------------
// The interfaces
// ---------------------------------------------------------------------------

export class SubtleCrypto {
  constructor() {
    throw new ERR_ILLEGAL_CONSTRUCTOR();
  }
}

// A method never throws: what it throws, its promise rejects with.
function promised(run: () => unknown): Promise<unknown> {
  let value: unknown;
  try {
    value = run();
  } catch (error) {
    return PromiseReject(error);
  }
  if (value === null || typeof value !== 'object' || isPromise(value) || ObjectPrototypeHasOwnProperty(value, 'then')) {
    return PromiseResolve(value);
  }
  // Resolving reads `then`: one of its own hides what a program put on a prototype.
  ObjectDefineProperty(value, 'then', { __proto__: null, value: undefined, configurable: true });
  const promise = PromiseResolve(value);
  delete (value as { then?: undefined }).then;
  return promise;
}

// Plain functions, as Node's are: each has its name, its `length` and a `prototype`.
const methods = {
  encrypt: function encrypt(this: unknown, algorithm: unknown, key: unknown, data: unknown) {
    return promised(() => cryptImpl(this, arguments, true));
  },
  decrypt: function decrypt(this: unknown, algorithm: unknown, key: unknown, data: unknown) {
    return promised(() => cryptImpl(this, arguments, false));
  },
  sign: function sign(this: unknown, algorithm: unknown, key: unknown, data: unknown) {
    return promised(() => signImpl(this, arguments));
  },
  verify: function verify(this: unknown, algorithm: unknown, key: unknown, signature: unknown, data: unknown) {
    return promised(() => verifyImpl(this, arguments));
  },
  digest: function digest(this: unknown, algorithm: unknown, data: unknown) {
    return promised(() => digestImpl(this, arguments));
  },
  generateKey: function generateKey(this: unknown, algorithm: unknown, extractable: unknown, usages: unknown) {
    return promised(() => generateKeyImpl(this, arguments));
  },
  deriveKey: function deriveKey(this: unknown, algorithm: unknown, baseKey: unknown, derived: unknown, extractable: unknown,
    usages: unknown) {
    return promised(() => deriveKeyImpl(this, arguments));
  },
  deriveBits: function deriveBits(this: unknown, algorithm: unknown, baseKey: unknown, length: unknown = null) {
    return promised(() => deriveBitsImpl(this, arguments));
  },
  importKey: function importKey(this: unknown, format: unknown, keyData: unknown, algorithm: unknown, extractable: unknown,
    usages: unknown) {
    return promised(() => importKeyImpl(this, arguments));
  },
  exportKey: function exportKey(this: unknown, format: unknown, key: unknown) {
    return promised(() => exportKeyImpl(this, arguments));
  },
  wrapKey: function wrapKey(this: unknown, format: unknown, key: unknown, wrappingKey: unknown, algorithm: unknown) {
    return promised(() => wrapKeyImpl(this, arguments));
  },
  unwrapKey: function unwrapKey(this: unknown, format: unknown, wrapped: unknown, unwrappingKey: unknown, algorithm: unknown,
    unwrappedAlgorithm: unknown, extractable: unknown, usages: unknown) {
    return promised(() => unwrapKeyImpl(this, arguments));
  },
  getPublicKey: function getPublicKey(this: unknown, key: unknown, usages: unknown) {
    return promised(() => getPublicKeyImpl(this, arguments));
  },
  encapsulateBits: function encapsulateBits(this: unknown, algorithm: unknown, key: unknown) {
    return promised(() => encapsulationImpl(this, arguments, 'encapsulateBits', 2));
  },
  encapsulateKey: function encapsulateKey(this: unknown, algorithm: unknown, key: unknown, shared: unknown, extractable: unknown,
    usages: unknown) {
    return promised(() => encapsulationImpl(this, arguments, 'encapsulateKey', 5));
  },
  decapsulateBits: function decapsulateBits(this: unknown, algorithm: unknown, key: unknown, ciphertext: unknown) {
    return promised(() => encapsulationImpl(this, arguments, 'decapsulateBits', 3));
  },
  decapsulateKey: function decapsulateKey(this: unknown, algorithm: unknown, key: unknown, ciphertext: unknown, shared: unknown,
    extractable: unknown, usages: unknown) {
    return promised(() => encapsulationImpl(this, arguments, 'decapsulateKey', 6));
  },
};

const methodNames = ObjectKeys(methods) as (keyof typeof methods)[];
for (let i = 0; i < methodNames.length; i++) {
  ObjectDefineProperty(SubtleCrypto.prototype, methodNames[i], {
    __proto__: null, value: methods[methodNames[i]], writable: true, enumerable: true, configurable: true,
  });
}

const statics = {
  supports(operation: unknown, algorithm: unknown, lengthOrAlgorithm: unknown = null): boolean {
    return supportsImpl(arguments);
  },
};

ObjectDefineProperty(SubtleCrypto, 'supports', {
  __proto__: null, value: statics.supports, writable: true, enumerable: true, configurable: true,
});

export const subtle = ObjectCreate(SubtleCrypto.prototype) as SubtleCrypto;

export class Crypto {
  constructor() {
    throw new ERR_ILLEGAL_CONSTRUCTOR();
  }

  get subtle(): SubtleCrypto {
    if (this !== crypto) throw new ERR_INVALID_THIS('Crypto');
    return subtle;
  }
}

export const crypto = ObjectCreate(Crypto.prototype) as Crypto;

defineToStringTag(Crypto, 'Crypto');
defineToStringTag(SubtleCrypto, 'SubtleCrypto');
makeEnumerable(Crypto.prototype, ['subtle']);

export { CryptoKey, rawKey };

export default {
  Crypto,
  CryptoKey,
  SubtleCrypto,
  subtle,
};
