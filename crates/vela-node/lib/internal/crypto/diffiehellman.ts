// Ported from Node.js v26.12.1, lib/internal/crypto/diffiehellman.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { ownedBuffer } from 'node:internal/crypto/util';
import {
  ecPoint as hostEcPoint,
  ecPublic as hostEcPublic,
  ecShared as hostEcShared,
  generatePrivateKey as hostGeneratePrivateKey,
  keyAgreement as hostKeyAgreement,
} from 'vela:node/crypto';
import * as der from 'node:internal/crypto/der';
import { check, Dh, generateParameters, group, modPow, padded, parameters } from 'node:internal/crypto/dh';
import { bytesOf } from 'node:internal/crypto/random';
import { magnitude } from 'node:internal/crypto/der';
import { codedError, opensslError } from 'node:internal/crypto/pkey';
import { isKeyObject, kConsumePrivate, kConsumePublic, readKey } from 'node:internal/crypto/keys';
import type { KeyObjectHandle } from 'node:internal/crypto/pkey';
import { deprecate } from 'node:internal/util';
import { validateFunction, validateInt32, validateObject, validateString } from 'node:internal/validators';
import { codes } from 'node:internal/errors';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';

const {
  Error,
  ObjectDefineProperty,
  RangeError,
  ObjectPrototypeHasOwnProperty,
  Symbol,
  TypeError,
  Uint8Array,
} = primordials;

const {
  ERR_CRYPTO_INCOMPATIBLE_KEY,
  ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
} = codes;

const DH_GENERATOR = 2;

const kHandle = Symbol('kHandle');

type Bytes = ArrayBuffer | ArrayBufferView;

/** `value` as bytes, a string read in `encoding`. */
function toBuf(value: unknown, name: string, encoding?: string): Uint8Array {
  if (typeof value === 'string') {
    return Buffer.from(value, encoding === 'buffer' ? 'utf8' : encoding);
  }
  if (isArrayBufferView(value) || isAnyArrayBuffer(value)) return bytesOf(value as Bytes);
  throw new ERR_INVALID_ARG_TYPE(name, ['string', 'ArrayBuffer', 'Buffer', 'TypedArray', 'DataView'], value);
}

/** Bytes as they leave: a Buffer of their own, or a string. */
function encode(bytes: Uint8Array, encoding?: string): Buffer | string {
  const buffer = ownedBuffer(bytes);
  return encoding && encoding !== 'buffer' ? buffer.toString(encoding) : buffer;
}

interface DhObject {
  [kHandle]: Dh;
}

interface DiffieHellmanConstructor {
  new (sizeOrKey: unknown, keyEncoding?: unknown, generator?: unknown, genEncoding?: string): DhObject;
  (sizeOrKey: unknown, keyEncoding?: unknown, generator?: unknown, genEncoding?: string): DhObject;
  prototype: { [method: string]: unknown };
}

interface DiffieHellmanGroupConstructor {
  new (name: unknown): DhObject;
  (name: unknown): DhObject;
  prototype: { [method: string]: unknown };
}

function hold(object: DhObject, handle: Dh): void {
  object[kHandle] = handle;
  ObjectDefineProperty(object, 'verifyError', {
    __proto__: null,
    enumerable: true,
    value: handle.verifyError,
    writable: false,
  });
}

export const DiffieHellman = function (this: DhObject | undefined, sizeOrKey: unknown, keyEncoding?: unknown,
  generator?: unknown, genEncoding?: string): DhObject {
  if (!(this instanceof DiffieHellman)) {
    return new DiffieHellman(sizeOrKey, keyEncoding, generator, genEncoding);
  }

  if (typeof sizeOrKey !== 'number' && typeof sizeOrKey !== 'string' &&
      !isArrayBufferView(sizeOrKey) && !isAnyArrayBuffer(sizeOrKey)) {
    throw new ERR_INVALID_ARG_TYPE(
      'sizeOrKey', ['number', 'string', 'ArrayBuffer', 'Buffer', 'TypedArray', 'DataView'], sizeOrKey);
  }

  // Sizes < 0 don't make sense but they _are_ accepted, and subsequently rejected by OpenSSL.
  if (typeof sizeOrKey === 'number') validateInt32(sizeOrKey, 'sizeOrKey');

  if (keyEncoding && !(typeof keyEncoding === 'string' && Buffer.isEncoding(keyEncoding)) &&
      keyEncoding !== 'buffer') {
    genEncoding = generator as string | undefined;
    generator = keyEncoding;
    keyEncoding = false;
  }

  const key = typeof sizeOrKey === 'number' ? undefined
    : toBuf(sizeOrKey, 'sizeOrKey', (keyEncoding || undefined) as string | undefined);

  if (!generator) {
    generator = DH_GENERATOR;
  } else if (typeof generator === 'number') {
    validateInt32(generator, 'generator');
  } else if (typeof generator === 'string') {
    generator = toBuf(generator, 'generator', genEncoding);
  } else if (!isArrayBufferView(generator) && !isAnyArrayBuffer(generator)) {
    throw new ERR_INVALID_ARG_TYPE(
      'generator', ['number', 'string', 'ArrayBuffer', 'Buffer', 'TypedArray', 'DataView'], generator);
  }

  let given;
  if (key === undefined) {
    if (typeof generator !== 'number') {
      throw codedError(TypeError as ErrorConstructor, 'ERR_INVALID_ARG_TYPE', 'Second argument must be an int32');
    }
    given = generateParameters((sizeOrKey as number) + 0, generator);
  } else {
    given = parameters(key, typeof generator === 'number' ? generator : bytesOf(generator as Bytes));
  }
  hold(this, new Dh(given, check(given)));
  return this;
} as DiffieHellmanConstructor;

export const DiffieHellmanGroup = function (this: DhObject | undefined, name: unknown): DhObject {
  if (!(this instanceof DiffieHellmanGroup)) return new DiffieHellmanGroup(name);
  if (typeof name !== 'string') {
    throw codedError(TypeError as ErrorConstructor, 'ERR_INVALID_ARG_TYPE', 'Group name must be a string');
  }
  hold(this, new Dh(group(name), 0));
  return this;
} as DiffieHellmanGroupConstructor;

const dhMethods = {
  generateKeys(this: DhObject, encoding?: string): Buffer | string {
    return encode(this[kHandle].generateKeys(), encoding);
  },
  computeSecret(this: DhObject, key: unknown, inEnc?: string, outEnc?: string): Buffer | string {
    return encode(this[kHandle].computeSecret(toBuf(key, 'key', inEnc)), outEnc);
  },
  getPrime(this: DhObject, encoding?: string): Buffer | string {
    return encode(this[kHandle].parameters.prime, encoding);
  },
  getGenerator(this: DhObject, encoding?: string): Buffer | string {
    return encode(this[kHandle].parameters.generator, encoding);
  },
  getPublicKey(this: DhObject, encoding?: string): Buffer | string {
    return encode(this[kHandle].getPublicKey(), encoding);
  },
  getPrivateKey(this: DhObject, encoding?: string): Buffer | string {
    return encode(this[kHandle].getPrivateKey(), encoding);
  },
};

DiffieHellmanGroup.prototype.generateKeys = DiffieHellman.prototype.generateKeys = dhMethods.generateKeys;
DiffieHellmanGroup.prototype.computeSecret = DiffieHellman.prototype.computeSecret = dhMethods.computeSecret;
DiffieHellmanGroup.prototype.getPrime = DiffieHellman.prototype.getPrime = dhMethods.getPrime;
DiffieHellmanGroup.prototype.getGenerator = DiffieHellman.prototype.getGenerator = dhMethods.getGenerator;
DiffieHellmanGroup.prototype.getPublicKey = DiffieHellman.prototype.getPublicKey = dhMethods.getPublicKey;
DiffieHellmanGroup.prototype.getPrivateKey = DiffieHellman.prototype.getPrivateKey = dhMethods.getPrivateKey;

DiffieHellman.prototype.setPublicKey = function setPublicKey(this: DhObject, key: unknown, encoding?: string) {
  this[kHandle].publicKey = new Uint8Array(magnitude(toBuf(key, 'key', encoding)));
  return this;
};

DiffieHellman.prototype.setPrivateKey = function setPrivateKey(this: DhObject, key: unknown, encoding?: string) {
  this[kHandle].privateKey = new Uint8Array(magnitude(toBuf(key, 'key', encoding)));
  return this;
};

export function createDiffieHellman(sizeOrKey: unknown, keyEncoding?: unknown, generator?: unknown,
  genEncoding?: string): DhObject {
  return new DiffieHellman(sizeOrKey, keyEncoding, generator, genEncoding);
}

export function createDiffieHellmanGroup(name: unknown): DhObject {
  return new DiffieHellmanGroup(name);
}

export function getDiffieHellman(name: unknown): DhObject {
  return new DiffieHellmanGroup(name);
}

// ---------------------------------------------------------------------------
// ECDH and diffieHellman()
// ---------------------------------------------------------------------------

// OpenSSL's names of the curves here; it does not take "P-256".
const kCurveSizes: Record<string, number> = {
  prime256v1: 32,
  secp256k1: 32,
  secp384r1: 48,
  secp521r1: 66,
};

export const kCurveNames = ['prime256v1', 'secp256k1', 'secp384r1', 'secp521r1'];

function cryptoError<T extends Error>(error: T, code: string): T {
  return Object.assign(error, { code });
}

function operationFailed(message: string): Error {
  return cryptoError(new Error(message), 'ERR_CRYPTO_OPERATION_FAILED');
}

function invalidCurve(): Error {
  return cryptoError(new TypeError('Invalid EC curve name'), 'ERR_CRYPTO_INVALID_CURVE');
}

function checkCurve(curve: string): void {
  validateString(curve, 'curve');
  if (!ObjectPrototypeHasOwnProperty(kCurveSizes, curve)) throw invalidCurve();
}

/** The leading byte of the SEC1 form a `format` names. */
function pointForm(format: unknown): number {
  if (format) {
    if (format === 'compressed') return 2;
    if (format === 'hybrid') return 6;
    if (format !== 'uncompressed') {
      throw cryptoError(new TypeError(`Invalid ECDH format: ${format}`), 'ERR_CRYPTO_ECDH_INVALID_FORMAT');
    }
  }
  return 4;
}

function inPointForm(curve: string, point: Uint8Array, form: number): Uint8Array {
  const out = hostEcPoint(curve, point, form);
  if (!out) throw operationFailed('Failed to convert Buffer to EC_POINT');
  return out;
}

interface ECDHKeys {
  curve: string;
  /** Without leading zeros, as OpenSSL gives it. */
  scalar: Uint8Array | null;
  /** Uncompressed. */
  point: Uint8Array | null;
}

const kKeys = Symbol('kKeys');

interface ECDHObject {
  [kKeys]: ECDHKeys;
  computeSecret(key: unknown, inEnc?: string, outEnc?: string): Buffer | string;
  setPrivateKey(key: unknown, encoding?: string): ECDHObject;
  setPublicKey(key: unknown, encoding?: string): ECDHObject;
  getPrivateKey(encoding?: string): Buffer | string;
  generateKeys(encoding?: string, format?: string): Buffer | string;
  getPublicKey(encoding?: string, format?: string): Buffer | string;
}

interface ECDHConstructor {
  new (curve: string): ECDHObject;
  (curve: string): ECDHObject;
  readonly prototype: ECDHObject;
  convertKey(key: unknown, curve: string, inEnc?: string, outEnc?: string, format?: string): Buffer | string;
}

export const ECDH = function (this: ECDHObject | undefined, curve: string): ECDHObject {
  if (!(this instanceof ECDH)) return new ECDH(curve);
  checkCurve(curve);
  this[kKeys] = { curve, scalar: null, point: null };
  return this;
} as ECDHConstructor;

const methods = {
  computeSecret(this: ECDHObject, key: unknown, inEnc?: string, outEnc?: string): Buffer | string {
    const { curve, scalar, point } = this[kKeys];
    const other = toBuf(key, 'key', inEnc);
    if (scalar !== null && point !== null) {
      const derived = hostEcPublic(curve, scalar, 4);
      if (!derived || Buffer.compare(derived, point) !== 0) {
        throw cryptoError(new RangeError('Invalid key pair'), 'ERR_CRYPTO_INVALID_KEYPAIR');
      }
    }
    const theirs = hostEcPoint(curve, other, 4);
    if (!theirs) {
      throw cryptoError(new Error('Public key is not valid for specified curve'), 'ERR_CRYPTO_ECDH_INVALID_PUBLIC_KEY');
    }
    const secret = scalar === null ? undefined : hostEcShared(curve, scalar, theirs);
    if (!secret) throw operationFailed('Failed to compute ECDH key');
    return encode(secret, outEnc);
  },
  setPrivateKey(this: ECDHObject, key: unknown, encoding?: string): ECDHObject {
    const keys = this[kKeys];
    const bytes = toBuf(key, 'key', encoding);
    // No curve here has a scalar of no digits, or of the order and more.
    const point = hostEcPublic(keys.curve, bytes, 4);
    if (!point) {
      throw cryptoError(new RangeError('Private key is not valid for specified curve.'), 'ERR_CRYPTO_INVALID_KEYTYPE');
    }
    keys.scalar = new Uint8Array(der.unsigned(bytes));
    keys.point = point;
    return this;
  },
  setPublicKey(this: ECDHObject, key: unknown, encoding?: string): ECDHObject {
    const keys = this[kKeys];
    keys.point = inPointForm(keys.curve, toBuf(key, 'key', encoding), 4);
    return this;
  },
  getPrivateKey(this: ECDHObject, encoding?: string): Buffer | string {
    const { scalar } = this[kKeys];
    if (scalar === null) throw operationFailed('Failed to get ECDH private key');
    return encode(scalar, encoding);
  },
  generateKeys(this: ECDHObject, encoding?: string, format?: string): Buffer | string {
    const keys = this[kKeys];
    const pkcs8 = hostGeneratePrivateKey(keys.curve);
    if (!pkcs8) throw operationFailed('Failed to generate ECDH key');
    keys.scalar = new Uint8Array(der.unsigned(der.ecScalar(pkcs8)));
    keys.point = hostEcPublic(keys.curve, keys.scalar, 4) as Uint8Array;
    return this.getPublicKey(encoding, format);
  },
  getPublicKey(this: ECDHObject, encoding?: string, format?: string): Buffer | string {
    const form = pointForm(format);
    const { curve, point } = this[kKeys];
    if (point === null) throw operationFailed('Failed to get ECDH public key');
    return encode(inPointForm(curve, point, form), encoding);
  },
};

ECDH.prototype.computeSecret = methods.computeSecret;
ECDH.prototype.setPrivateKey = methods.setPrivateKey;
ECDH.prototype.setPublicKey = deprecate(methods.setPublicKey, 'ecdh.setPublicKey() is deprecated.', 'DEP0031');
ECDH.prototype.getPrivateKey = methods.getPrivateKey;
ECDH.prototype.generateKeys = methods.generateKeys;
ECDH.prototype.getPublicKey = methods.getPublicKey;

ECDH.convertKey = function convertKey(
  key: unknown, curve: string, inEnc?: string, outEnc?: string, format?: string,
): Buffer | string {
  validateString(curve, 'curve');
  const bytes = toBuf(key, 'key', inEnc);
  const form = pointForm(format);
  checkCurve(curve);
  if (bytes.length === 0) return '';
  return encode(inPointForm(curve, bytes, form), outEnc);
};

export function createECDH(curve: string): ECDHObject {
  return new ECDH(curve);
}

type SecretCallback = (error: unknown, secret?: Buffer) => void;

function agreementKeys(privateKey: unknown, publicKey: unknown): [KeyObjectHandle, KeyObjectHandle] {
  if (privateKey == null) throw new ERR_INVALID_ARG_VALUE('options.privateKey', privateKey);
  if (publicKey == null) throw new ERR_INVALID_ARG_VALUE('options.publicKey', publicKey);
  if (isKeyObject(privateKey) && privateKey.type !== 'private') {
    throw new ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE(privateKey.type, 'private');
  }
  if (isKeyObject(publicKey) && publicKey.type !== 'public' && publicKey.type !== 'private') {
    throw new ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE(publicKey.type, 'private or public');
  }
  const theirs = readKey(publicKey, kConsumePublic, 'options.publicKey');
  const ours = readKey(privateKey, kConsumePrivate, 'options.privateKey');
  const type = ours.kind;
  if (type !== theirs.kind || (type !== 'dh' && type !== 'ec' && type !== 'x25519')) {
    throw new ERR_CRYPTO_INCOMPATIBLE_KEY('key types for Diffie-Hellman', `${type} and ${theirs.kind}`);
  }
  return [ours, theirs];
}

/** The secret of two DH keys, or nothing for keys of different groups. */
function dhAgreement(ours: KeyObjectHandle, theirs: KeyObjectHandle): Uint8Array | undefined {
  const mine = der.finiteFieldKey(ours.data, false);
  const other = der.finiteFieldKey(theirs.publicHandle().data, true);
  const { 0: prime, 1: generator } = mine.numbers;
  if (Buffer.compare(prime, other.numbers[0]) !== 0 || Buffer.compare(generator, other.numbers[1]) !== 0) return;
  return padded(modPow(other.value, mine.value, prime), prime);
}

export function diffieHellman(
  options: { privateKey?: unknown; publicKey?: unknown },
  callback?: SecretCallback,
): Buffer | void {
  validateObject(options, 'options');
  if (callback !== undefined) validateFunction(callback, 'callback');
  const { 0: ours, 1: theirs } = agreementKeys(options.privateKey, options.publicKey);
  const secret = ours.kind === 'dh' ? dhAgreement(ours, theirs) : hostKeyAgreement(ours.data, theirs.data);
  if (!secret) {
    // An X25519 key of small order, or two keys of different groups or curves.
    const failure = ours.kind === 'x25519'
      ? opensslError('1C8000E9', 'Provider routines', 'failed during derivation', 'ERR_OSSL_FAILED_DURING_DERIVATION')
      : opensslError('1C8000CB', 'Provider routines', 'mismatching domain parameters',
        'ERR_OSSL_MISMATCHING_DOMAIN_PARAMETERS');
    if (callback === undefined) throw failure;
    return void process.nextTick(() => callback(failure));
  }
  if (callback === undefined) return Buffer.from(secret);
  process.nextTick(() => callback(null, Buffer.from(secret)));
}
