// Ported from Node.js v26.12.1, lib/internal/crypto/keys.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { ownedBuffer } from 'node:internal/crypto/util';
import { codes } from 'node:internal/errors';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';
import { CryptoKey, rawKey } from 'node:internal/crypto/webcrypto';
import { signatureFromDer, signatureToDer } from 'node:internal/crypto/der';
import { ecJwk, okpJwk, publicSpki, rsaJwk } from 'node:internal/crypto/asymmetric';
import { keyAlgorithm, keyExtractable, keyType } from 'node:internal/crypto/cryptokey';
import type { JsonWebKey } from 'node:internal/crypto/webcrypto_util';
import { messaging_copy_symbol } from 'node:internal/per_context/domexception';
import { addHostClass } from 'node:internal/uncloneable';
import {
  ecCurve as hostEcCurve,
  ecSec1 as hostEcSec1,
  generateRsaKey as hostGenerateRsaKey,
  keyExportPem as hostKeyExportPem,
  keyParsePrivate as hostKeyParsePrivate,
  keyParsePublic as hostKeyParsePublic,
  rsaCrypt as hostRsaCrypt,
  rsaDetails as hostRsaDetails,
  rsaEncode as hostRsaEncode,
  rsaSign as hostRsaSign,
  rsaVerify as hostRsaVerify,
  timingSafeEqual as hostTimingSafeEqual,
} from 'vela:node/crypto';

const {
  ArrayPrototypeIncludes,
  Error,
  JSONParse,
  ObjectDefineProperties,
  ObjectSetPrototypeOf,
  SymbolToStringTag,
  Uint8Array,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
} = codes;

function bufToNums(buf: Uint8Array): Uint8Array {
  return buf;
}

function numsToBuf(nums: Uint8Array): Buffer {
  return Buffer.from(nums.buffer, nums.byteOffset, nums.byteLength);
}

function rawEd25519(der: Buffer, privateKey: boolean): Buffer {
  // PKCS#8 ends with OCTET STRING 0x04 0x20 and the 32-byte seed. SPKI ends
  // with BIT STRING payload: 0x00 plus the 32-byte public key.
  if (privateKey) {
    if (der.length >= 34 && der[der.length - 34] === 0x04 && der[der.length - 33] === 0x20) {
      return ownedBuffer(der.subarray(der.length - 32));
    }
  } else if (der.length >= 32) {
    return ownedBuffer(der.subarray(der.length - 32));
  }
  throw new Error('Key export failed');
}

function ed25519Pkcs8(seed: Uint8Array): Buffer {
  return Buffer.concat([
    Buffer.from([0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20]),
    Buffer.from(seed),
  ]);
}

function ed25519Spki(pub: Uint8Array): Buffer {
  return Buffer.concat([
    Buffer.from([0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00]),
    Buffer.from(pub),
  ]);
}

function rawKeyInput(input: unknown): Buffer | null {
  if (!input || typeof input !== 'object' || input instanceof KeyObject) return null;
  const obj = input as { key?: unknown; format?: string; asymmetricKeyType?: string };
  if (obj.format !== 'raw-private' && obj.format !== 'raw-public') return null;
  if (obj.asymmetricKeyType !== 'ed25519') {
    throw new ERR_INVALID_ARG_VALUE('asymmetricKeyType', obj.asymmetricKeyType);
  }
  const bytes = inputToBytes(obj.key, 'key');
  if (bytes.length !== 32) throw new ERR_INVALID_ARG_VALUE('key', bytes);
  return obj.format === 'raw-private' ? ed25519Pkcs8(bytes) : ed25519Spki(bytes);
}

function inputToBytes(input: unknown, name: string): Buffer {
  if (typeof input === 'string') {
    return Buffer.from(input, 'utf8');
  }
  if (Buffer.isBuffer(input)) {
    return input;
  }
  if (isArrayBufferView(input)) {
    return Buffer.from(input.buffer, input.byteOffset, input.byteLength);
  }
  if (isAnyArrayBuffer(input)) {
    return Buffer.from(input);
  }
  if (input && typeof input === 'object' && 'key' in (input as Record<string, unknown>)) {
    const obj = input as { key: unknown; encoding?: string };
    if (typeof obj.key === 'string') {
      return Buffer.from(obj.key, obj.encoding || 'utf8');
    }
    return inputToBytes(obj.key, name);
  }
  throw new ERR_INVALID_ARG_TYPE(
    name,
    ['string', 'Buffer', 'TypedArray', 'DataView', 'ArrayBuffer', 'KeyObject', 'Object'],
    input,
  );
}

// What `node:crypto` calls the type of a Web Crypto key's algorithm. An RSA key is a plain
// one whatever it was made to do.
function asymmetricTypeOf(name: string): string {
  switch (name) {
    case 'ECDSA':
    case 'ECDH': return 'ec';
    case 'Ed25519': return 'ed25519';
    case 'X25519': return 'x25519';
    default: return 'rsa';
  }
}

// The name a JWK has for each curve it can write, by OpenSSL's.
const kJwkCurves: Record<string, string> = {
  prime256v1: 'P-256', secp384r1: 'P-384', secp521r1: 'P-521', secp256k1: 'secp256k1',
};

function asymmetricKeyJwk(key: KeyObject): JsonWebKey {
  const secret = key.type === 'private';
  const spki = key._spkiDer ?? key._keyData;
  switch (key.asymmetricKeyType) {
    case 'rsa': return rsaJwk(key._keyData, secret);
    case 'ec': {
      const curve = hostEcCurve(spki);
      if (kJwkCurves[curve] === undefined) throw new codes.ERR_CRYPTO_JWK_UNSUPPORTED_CURVE(curve);
      return ecJwk(kJwkCurves[curve], key._keyData, spki, secret);
    }
    case 'ed25519': return okpJwk('Ed25519', key._keyData, spki, secret);
    case 'x25519': return okpJwk('X25519', key._keyData, spki, secret);
    default: throw new codes.ERR_CRYPTO_JWK_UNSUPPORTED_KEY_TYPE();
  }
}

export class KeyObject {
  // Not enumerable: Node's key shows none of what it holds.
  declare _keyData: Buffer;
  declare _spkiDer: Buffer | null;
  declare readonly type: 'secret' | 'public' | 'private';
  declare asymmetricKeyType?: string;

  constructor(
    type: 'secret' | 'public' | 'private',
    keyData: Buffer,
    spkiDer: Buffer | null = null,
    asymmetricKeyType?: string,
  ) {
    ObjectDefineProperties(this, {
      _keyData: { __proto__: null, value: keyData },
      _spkiDer: { __proto__: null, value: spkiDer },
      type: { __proto__: null, value: type },
      asymmetricKeyType: { __proto__: null, value: asymmetricKeyType, writable: true },
    });
  }

  // The structured clone of a key: its own copy of all it holds. Node clones a key
  // marked uncloneable, which its copying comes before.
  [messaging_copy_symbol](): KeyObject | undefined {
    if (this._keyData === undefined) return undefined;
    const data = ownedBuffer(this._keyData);
    if (this.type === 'secret') return new SecretKeyObject(data);
    if (this.type === 'public') return new PublicKeyObject(data, this.asymmetricKeyType);
    const spki = this._spkiDer === null ? data : ownedBuffer(this._spkiDer);
    return new PrivateKeyObject(data, spki, this.asymmetricKeyType);
  }

  get symmetricKeySize(): number | undefined {
    return this.type === 'secret' ? this._keyData.length : undefined;
  }

  get asymmetricKeyDetails(): { modulusLength?: number; publicExponent?: bigint; namedCurve?: string } | undefined {
    if (this.type === 'secret') {
      return undefined;
    }
    if (this.asymmetricKeyType === 'ec') {
      const curve = hostEcCurve(bufToNums(this._spkiDer ?? this._keyData));
      return curve ? { namedCurve: curve } : undefined;
    }
    if (this.asymmetricKeyType !== 'rsa' && this.asymmetricKeyType !== 'rsa-pss') {
      return {};
    }
    const spki = this._spkiDer ?? this._keyData;
    const [ok, bits, exponent] = hostRsaDetails(bufToNums(spki));
    if (!ok) return undefined;
    return { modulusLength: bits, publicExponent: BigInt(exponent) };
  }

  export(options?: { format?: string; type?: string }): Buffer | string | { kty: string; k: string } | JsonWebKey {
    if (this.type === 'secret') {
      if (options?.format === 'jwk') {
        return { kty: 'oct', k: this._keyData.toString('base64url') };
      }
      return ownedBuffer(this._keyData);
    }
    const format = options?.format ?? 'pem';
    if (format === 'jwk') return asymmetricKeyJwk(this);
    const type = options?.type ?? (this.type === 'public' ? 'spki' : 'pkcs8');
    let der = this.type === 'public' ? (this._spkiDer ?? this._keyData) : this._keyData;
    let label = this.type === 'public' ? 'PUBLIC KEY' : 'PRIVATE KEY';
    if (this.asymmetricKeyType === 'rsa' || this.asymmetricKeyType === 'rsa-pss') {
      const pkcs1 = type === 'pkcs1';
      if (type !== 'pkcs1' && type !== 'spki' && type !== 'pkcs8') {
        throw new ERR_INVALID_ARG_VALUE('options.type', type);
      }
      const [ok, encoded] = hostRsaEncode(bufToNums(der), this.type === 'public', pkcs1);
      if (!ok) throw new Error('Key export failed');
      der = numsToBuf(encoded);
      if (pkcs1) label = this.type === 'public' ? 'RSA PUBLIC KEY' : 'RSA PRIVATE KEY';
    } else if (this.asymmetricKeyType === 'ec' && this.type === 'private' && type === 'sec1') {
      const [ok, encoded] = hostEcSec1(bufToNums(der));
      if (!ok) throw new Error('Key export failed');
      der = numsToBuf(encoded);
      label = 'EC PRIVATE KEY';
    }
    if (format === 'raw-public' && this.type === 'public' && this.asymmetricKeyType === 'ed25519') {
      return rawEd25519(der, false);
    }
    if (format === 'raw-private' && this.type === 'private' && this.asymmetricKeyType === 'ed25519') {
      return rawEd25519(der, true);
    }
    if (format === 'der') {
      return ownedBuffer(der);
    }
    if (format === 'pem') {
      return hostKeyExportPem(bufToNums(der), label);
    }
    throw new ERR_INVALID_ARG_VALUE('options.format', format);
  }

  equals(other: KeyObject): boolean {
    if (!(other instanceof KeyObject)) {
      throw new ERR_INVALID_ARG_TYPE('otherKeyObject', 'KeyObject', other);
    }
    if (this.type !== other.type || this._keyData.length !== other._keyData.length) {
      return false;
    }
    return hostTimingSafeEqual(bufToNums(this._keyData), bufToNums(other._keyData));
  }

  static from(key: unknown): SecretKeyObject | PublicKeyObject | PrivateKeyObject {
    if (!isCryptoKey(key)) {
      throw new ERR_INVALID_ARG_TYPE('key', 'CryptoKey', key);
    }
    if (!keyExtractable(key)) {
      process.emitWarning(
        'Passing a non-extractable CryptoKey to KeyObject.from() is deprecated.',
        'DeprecationWarning',
        'DEP0204',
      );
    }
    const raw = Buffer.from(rawKey(key));
    if (keyType(key) === 'secret') return new SecretKeyObject(raw);
    const kind = asymmetricTypeOf(keyAlgorithm(key).name);
    if (keyType(key) === 'public') return new PublicKeyObject(raw, kind);
    return new PrivateKeyObject(raw, Buffer.from(publicSpki(key)), kind);
  }
}
ObjectDefineProperties(KeyObject.prototype, {
  [SymbolToStringTag]: { __proto__: null, configurable: true, value: 'KeyObject' },
});
addHostClass(KeyObject);

export class SecretKeyObject extends KeyObject {
  constructor(keyData: Buffer) {
    super('secret', keyData, null);
  }
}

export class PublicKeyObject extends KeyObject {
  constructor(spkiDer: Buffer, asymmetricKeyType?: string) {
    super('public', spkiDer, spkiDer, asymmetricKeyType);
  }
}

export class PrivateKeyObject extends KeyObject {
  constructor(pkcs8Der: Buffer, spkiDer: Buffer, asymmetricKeyType?: string) {
    super('private', pkcs8Der, spkiDer, asymmetricKeyType);
  }
}

export function createSecretKey(
  key: string | ArrayBufferView | ArrayBuffer,
  encoding?: string,
): SecretKeyObject {
  let buf: Buffer;
  if (typeof key === 'string') {
    buf = Buffer.from(key, encoding || 'utf8');
  } else if (Buffer.isBuffer(key)) {
    buf = Buffer.from(key);
  } else if (isArrayBufferView(key)) {
    buf = Buffer.from(key.buffer, key.byteOffset, key.byteLength);
  } else if (isAnyArrayBuffer(key)) {
    buf = Buffer.from(new Uint8Array(key));
  } else {
    throw new ERR_INVALID_ARG_TYPE(
      'key',
      ['string', 'ArrayBuffer', 'Buffer', 'TypedArray', 'DataView'],
      key,
    );
  }
  return new SecretKeyObject(Buffer.from(buf));
}

export function createPublicKey(key: unknown): PublicKeyObject {
  if (key instanceof PublicKeyObject) {
    return key;
  }
  if (key instanceof PrivateKeyObject && key._spkiDer) {
    return new PublicKeyObject(Buffer.from(key._spkiDer), key.asymmetricKeyType);
  }
  const raw = rawKeyInput(key);
  const bytes = raw ?? inputToBytes(key, 'key');
  const [ok, errMsg, spkiNums, metaJson] = hostKeyParsePublic(bufToNums(bytes));
  if (ok) {
    let keyType: string | undefined;
    try {
      const meta = JSONParse(metaJson) as { asymmetricKeyType?: string };
      keyType = meta.asymmetricKeyType;
    } catch {
      // ignore
    }
    return new PublicKeyObject(numsToBuf(spkiNums), keyType);
  }
  // Node accepts a private key here and returns the matching public key.
  const [privOk, , , privSpki, privMeta] = hostKeyParsePrivate(bufToNums(bytes));
  if (!privOk) {
    throw new Error(errMsg || 'Invalid public key');
  }
  let keyType: string | undefined;
  try {
    const meta = JSONParse(privMeta) as { asymmetricKeyType?: string };
    keyType = meta.asymmetricKeyType;
  } catch {
    // ignore
  }
  return new PublicKeyObject(numsToBuf(privSpki), keyType);
}

export function createPrivateKey(key: unknown): PrivateKeyObject {
  if (key instanceof PrivateKeyObject) {
    return key;
  }
  const raw = rawKeyInput(key);
  const bytes = raw ?? inputToBytes(key, 'key');
  const [ok, errMsg, pkcs8Nums, spkiNums, metaJson] = hostKeyParsePrivate(bufToNums(bytes));
  if (!ok) {
    throw opensslKeyError(errMsg || 'Invalid private key');
  }
  let keyType: string | undefined;
  try {
    const meta = JSONParse(metaJson) as { asymmetricKeyType?: string };
    keyType = meta.asymmetricKeyType;
  } catch {
    // ignore
  }
  return new PrivateKeyObject(numsToBuf(pkcs8Nums), numsToBuf(spkiNums), keyType);
}

export function isKeyObject(obj: unknown): obj is KeyObject {
  return obj instanceof KeyObject;
}

export function isCryptoKey(obj: unknown): obj is CryptoKey {
  return obj instanceof CryptoKey;
}

export function getKeyObjectHandle(key: KeyObject): KeyObject {
  return key;
}

export function getKeyObjectType(key: KeyObject): string {
  return key.type;
}

export default {
  KeyObject,
  SecretKeyObject,
  PublicKeyObject,
  PrivateKeyObject,
  createSecretKey,
  createPublicKey,
  createPrivateKey,
  isKeyObject,
  isCryptoKey,
  getKeyObjectHandle,
  getKeyObjectType,
};

// One-shot operations for the PKCS#8 and SPKI keys handled by the host.
import { generatePrivateKey, keySign, keyVerify } from 'vela:node/crypto';
import { customPromisifyArgs } from 'node:internal/util';
import { validateFunction, validateInteger, validateObject, validateString } from 'node:internal/validators';
import Writable from 'node:internal/streams/writable';
import type { Writable as WritableStream, WritableOptions } from 'node:internal/streams/writable';

interface KeyEncoding { format?: string; type?: string; cipher?: string; passphrase?: string }
interface PairOptions {
  namedCurve?: string;
  modulusLength?: number;
  publicExponent?: number;
  publicKeyEncoding?: KeyEncoding;
  privateKeyEncoding?: KeyEncoding;
}
type PairCallback = (error: unknown, publicKey?: unknown, privateKey?: unknown) => void;

const kEcKeyCurves = ['P-256', 'prime256v1', 'P-384', 'secp384r1', 'P-521', 'secp521r1', 'secp256k1'];

function encodedKey(key: PublicKeyObject | PrivateKeyObject, encoding: KeyEncoding | undefined): unknown {
  if (encoding === undefined) return key;
  validateObject(encoding, 'encoding');
  if (encoding.cipher !== undefined || encoding.passphrase !== undefined) {
    throw new ERR_INVALID_ARG_VALUE('encoding', encoding);
  }
  return key.export({ format: encoding.format ?? 'pem', type: encoding.type });
}

export function generateKeyPairSync(type: string, options: PairOptions = {}) {
  validateString(type, 'type');
  validateObject(options, 'options');
  let privateKey: PrivateKeyObject;
  if (type === 'rsa' || type === 'rsa-pss') {
    validateInteger(options.modulusLength, 'options.modulusLength', 512, 16384);
    const exponent = options.publicExponent ?? 0x10001;
    validateInteger(exponent, 'options.publicExponent', 3, 0xffffffff);
    const bytes = hostGenerateRsaKey(options.modulusLength as number, exponent);
    if (!bytes) throw new Error('Key generation failed');
    privateKey = createPrivateKey(bytes);
  } else {
    let kind = type;
    if (type === 'ec') {
      validateString(options.namedCurve, 'options.namedCurve');
      const curve = options.namedCurve as string;
      if (!ArrayPrototypeIncludes(kEcKeyCurves, curve)) {
        const error = new TypeError('Invalid EC curve name') as TypeError & { code?: string };
        error.code = 'ERR_CRYPTO_INVALID_CURVE';
        throw error;
      }
      kind = curve;
    } else if (type !== 'ed25519' && type !== 'x25519') {
      throw new ERR_INVALID_ARG_VALUE('type', type, 'must be a supported key type');
    }
    const bytes = generatePrivateKey(kind);
    if (!bytes) throw new Error('Key generation failed');
    privateKey = createPrivateKey(bytes);
  }
  const publicKey = createPublicKey(privateKey);
  return {
    publicKey: encodedKey(publicKey, options.publicKeyEncoding),
    privateKey: encodedKey(privateKey, options.privateKeyEncoding),
  };
}

export function generateKeyPair(type: string, options: PairOptions | PairCallback, callback?: PairCallback): void {
  const cb = typeof options === 'function' ? options : callback;
  validateFunction(cb, 'callback');
  // Ed25519 and X25519 need no options. RSA, EC, and the other key types do.
  if (typeof options === 'function' && type !== 'ed25519' && type !== 'x25519') {
    throw new ERR_INVALID_ARG_TYPE('options', 'object', undefined);
  }
  const settings = typeof options === 'function' ? {} : options;
  process.nextTick(() => {
    let pair;
    try { pair = generateKeyPairSync(type, settings); } catch (error) { cb(error); return; }
    cb(null, pair.publicKey, pair.privateKey);
  });
}
primordials.ObjectDefineProperty(generateKeyPair, customPromisifyArgs, { value: ['publicKey', 'privateKey'] });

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
  return ArrayPrototypeIncludes(kEcDigests, digest) ? digest : undefined;
}

function opensslError(reason: string, library: string, message: string, code: string): Error {
  return primordials.ObjectAssign(new Error(message), { library, reason, code });
}

function signatureAlgorithm(algorithm: string | null, key: KeyObject): string {
  const type = key.asymmetricKeyType;
  if (type === 'ed25519') {
    if (algorithm == null) return 'ed25519';
    throw opensslError('invalid digest', 'Provider routines', 'error:1C80007A:Provider routines::invalid digest',
      'ERR_OSSL_INVALID_DIGEST');
  }
  if (type === 'x25519') {
    throw opensslError('operation not supported for this keytype', 'digital envelope routines',
      'error:03000096:digital envelope routines::operation not supported for this keytype',
      'ERR_OSSL_EVP_OPERATION_NOT_SUPPORTED_FOR_THIS_KEYTYPE');
  }
  // An EC key signs with SHA-256 unless told otherwise.
  if (type === 'ec' && algorithm == null) return 'sha256';
  if (typeof algorithm === 'string' && type === 'ec') {
    const digest = ecDigest(algorithm);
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

/** Whether an ECDSA signature is `r` and `s` side by side rather than DER. */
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
    throw new Error('Context parameter is unsupported');
  }
}

function opensslKeyError(message: string): Error {
  const error = new Error(message) as Error & { library?: string; opensslErrorStack?: string[] };
  // Node decorates OpenSSL failures with `library` (`error::Decorate`). Assigning it
  // is observable when `Object.prototype.library` is a setter.
  error.library = 'rsa routines';
  error.opensslErrorStack = [message];
  return error;
}

function keyOptions(key: unknown): KeyOptions {
  if (key && typeof key === 'object' && !(key instanceof KeyObject) && 'key' in (key as Record<string, unknown>)) {
    return key as KeyOptions;
  }
  return { key };
}

function rsaDigest(digest: string, options: KeyOptions, verifyMode: boolean): { hash: string; salt: number } {
  const padding = options.padding === undefined ? (verifyMode ? undefined : RSA_PKCS1_PADDING) : options.padding;
  if (padding !== undefined && padding !== RSA_PKCS1_PADDING && padding !== RSA_PKCS1_PSS_PADDING) {
    if (padding === 4) {
      const error = new Error('error:1C8000A5:Provider routines::illegal or unsupported padding mode') as Error & { code: string };
      error.code = 'ERR_OSSL_ILLEGAL_OR_UNSUPPORTED_PADDING_MODE';
      throw error;
    }
    throw new ERR_INVALID_ARG_VALUE('options.padding', padding);
  }
  if (options.saltLength !== undefined && (typeof options.saltLength !== 'number' || options.saltLength !== (options.saltLength >> 0))) {
    throw new ERR_INVALID_ARG_VALUE('options.saltLength', options.saltLength);
  }
  if (padding === RSA_PKCS1_PSS_PADDING) {
    const salt = options.saltLength ?? (verifyMode ? RSA_PSS_SALTLEN_AUTO : RSA_PSS_SALTLEN_MAX_SIGN);
    return { hash: `pss-${digest}`, salt };
  }
  return { hash: digest, salt: RSA_PSS_SALTLEN_DIGEST };
}

function byteView(data: Uint8Array): Uint8Array {
  if (data instanceof Uint8Array) return data;
  if (isArrayBufferView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  if (isAnyArrayBuffer(data)) return new Uint8Array(data);
  throw new ERR_INVALID_ARG_TYPE('data', ['Buffer', 'TypedArray', 'DataView', 'ArrayBuffer'], data);
}

export function sign(algorithm: string | null, data: Uint8Array, key: unknown, callback?: (err: unknown, sig?: Buffer) => void) {
  if (!key) throw new codes.ERR_CRYPTO_SIGN_KEY_REQUIRED();
  const options = keyOptions(key);
  rejectUnsupportedContext(options);
  // A `KeyObject` given with options is the key; anything else is read with them.
  const privateKey = createPrivateKey(options.key instanceof KeyObject ? options.key : key);
  const p1363 = isP1363(options);
  const digest = signatureAlgorithm(algorithm, privateKey);
  const bytes = byteView(data);
  return oneShot(() => {
    const rsa = privateKey.asymmetricKeyType === 'rsa' || privateKey.asymmetricKeyType === 'rsa-pss';
    const chosen = rsa ? rsaDigest(digest, options, false) : { hash: digest, salt: 0 };
    const signature = rsa
      ? hostRsaSign(chosen.hash, privateKey._keyData, bytes, chosen.salt)
      : keySign(digest, privateKey._keyData, bytes);
    if (!signature.length) throw new Error('Signing failed');
    if (p1363 && privateKey.asymmetricKeyType === 'ec') {
      return numsToBuf(signatureFromDer(signature, scalarSize(privateKey._spkiDer as Buffer)));
    }
    return numsToBuf(signature);
  }, callback);
}

export function verify(algorithm: string | null, data: Uint8Array, key: unknown, signature: Uint8Array, callback?: (err: unknown, ok?: boolean) => void) {
  const options = keyOptions(key);
  rejectUnsupportedContext(options);
  const publicKey = createPublicKey(options.key instanceof KeyObject ? options.key : key);
  const p1363 = isP1363(options);
  const digest = signatureAlgorithm(algorithm, publicKey);
  const bytes = byteView(data);
  const sig = byteView(signature);
  return oneShot(() => {
    const rsa = publicKey.asymmetricKeyType === 'rsa' || publicKey.asymmetricKeyType === 'rsa-pss';
    if (p1363 && publicKey.asymmetricKeyType === 'ec') {
      if (sig.length !== 2 * scalarSize(publicKey._keyData)) return false;
      return keyVerify(digest, publicKey._keyData, bytes, signatureToDer(sig));
    }
    if (!rsa) return keyVerify(digest, publicKey._keyData, bytes, sig);
    const chosen = rsaDigest(digest, options, true);
    return hostRsaVerify(chosen.hash, publicKey._keyData, bytes, sig, chosen.salt);
  }, callback);
}

interface CryptOptions {
  key: unknown;
  padding?: number;
  oaepHash?: unknown;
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

function crypt(input: unknown, buffer: Uint8Array, encrypt: boolean): Buffer {
  let key = input;
  let padding = 4;
  let oaepHash = 'sha1';
  let label: Uint8Array = new Uint8Array(0);
  if (input !== null && typeof input === 'object' && !(input instanceof KeyObject) && 'key' in (input as CryptOptions)) {
    const options = input as CryptOptions;
    key = options.key;
    if (options.padding !== undefined) padding = options.padding;
    if (options.oaepHash !== undefined) {
      validateString(options.oaepHash, 'key.oaepHash');
      oaepHash = options.oaepHash as string;
    }
    if (options.oaepLabel !== undefined) label = oaepLabelBytes(options.oaepLabel, options.encoding);
  }
  const oaep = padding !== 1;
  const material = encrypt ? createPublicKey(key) : createPrivateKey(key);
  const [ok, bytes] = hostRsaCrypt(material._keyData, buffer, encrypt, oaep, oaepHash, label);
  if (!ok) throw new Error(encrypt ? 'Encryption failed' : 'Decryption failed');
  return numsToBuf(bytes);
}

export function publicEncrypt(key: unknown, buffer: Uint8Array): Buffer {
  return crypt(key, buffer, true);
}

export function privateDecrypt(key: unknown, buffer: Uint8Array): Buffer {
  return crypt(key, buffer, false);
}

interface SignStream extends WritableStream {
  _algorithm: string;
  _chunks: Buffer[];
  update(data: string | Uint8Array, encoding?: string): this;
  sign(key: unknown, encoding?: string): Buffer | string;
}

interface VerifyStream extends WritableStream {
  _algorithm: string;
  _chunks: Buffer[];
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
  this._chunks = [];
  return this;
} as SignConstructor;

ObjectSetPrototypeOf(Sign.prototype, Writable.prototype);
ObjectSetPrototypeOf(Sign, Writable);

Sign.prototype._write = function _write(this: SignStream, chunk: unknown, encoding: string, callback: (err?: Error | null) => void): void {
  this.update(chunk as string | Uint8Array, encoding);
  callback();
};

Sign.prototype.update = function update(this: SignStream, data: string | Uint8Array, encoding?: string): SignStream {
  this._chunks.push(chunkOf(data, encoding));
  return this;
};

Sign.prototype.sign = function signChunk(this: SignStream, key: unknown, encoding?: string): Buffer | string {
  const signature = sign(this._algorithm, Buffer.concat(this._chunks), key) as Buffer;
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
  this._chunks = [];
  return this;
} as VerifyConstructor;

ObjectSetPrototypeOf(Verify.prototype, Writable.prototype);
ObjectSetPrototypeOf(Verify, Writable);

Verify.prototype._write = function _write(this: VerifyStream, chunk: unknown, encoding: string, callback: (err?: Error | null) => void): void {
  this.update(chunk as string | Uint8Array, encoding);
  callback();
};
Verify.prototype.update = function update(this: VerifyStream, data: string | Uint8Array, encoding?: string): VerifyStream {
  this._chunks.push(chunkOf(data, encoding));
  return this;
};

Verify.prototype.verify = function verifyChunk(
  this: VerifyStream,
  key: unknown,
  signature: string | Uint8Array,
  encoding?: string,
): boolean {
  const bytes = typeof signature === 'string' ? Buffer.from(signature, encoding || 'utf8') : chunkOf(signature);
  return verify(this._algorithm, Buffer.concat(this._chunks), key, bytes) as boolean;
};

export function createSign(algorithm: string, options?: WritableOptions): SignStream {
  return new Sign(algorithm, options);
}

export function createVerify(algorithm: string, options?: WritableOptions): VerifyStream {
  return new Verify(algorithm, options);
}
