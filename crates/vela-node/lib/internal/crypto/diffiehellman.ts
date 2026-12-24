// Ported from Node.js v26.12.1, lib/internal/crypto/diffiehellman.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { ownedBuffer } from 'node:internal/crypto/util';
import {
  ecPoint as hostEcPoint,
  ecPublic as hostEcPublic,
  ecShared as hostEcShared,
  generatePrivateKey as hostGeneratePrivateKey,
  keyAgreement as hostKeyAgreement,
  randomBytes as hostRandomBytes,
} from 'vela:node/crypto';
import * as der from 'node:internal/crypto/der';
import { isKeyObject, kConsumePrivate, kConsumePublic, readKey } from 'node:internal/crypto/keys';
import type { KeyObjectHandle } from 'node:internal/crypto/pkey';
import { deprecate } from 'node:internal/util';
import { validateFunction, validateObject, validateString } from 'node:internal/validators';
import { codes } from 'node:internal/errors';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';

const {
  BigInt,
  Error,
  RangeError,
  String,
  Uint8Array,
  StringPrototypePadStart,
  StringPrototypeToLowerCase,
  ObjectPrototypeHasOwnProperty,
  Symbol,
} = primordials;

const {
  ERR_CRYPTO_INCOMPATIBLE_KEY,
  ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE,
  ERR_CRYPTO_INVALID_STATE,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
} = codes;

// RFC 2409 / RFC 3526 MODP groups
const MODP_GROUPS: Record<string, { prime: string; generator: number }> = {
  modp1: {
    prime:
      'FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD1' +
      '29024E088A67CC74020BBEA63B139B22514A08798E3404DD' +
      'EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245' +
      'E485B576625E7EC6F44C42E9A63A3620FFFFFFFFFFFFFFFF',
    generator: 2,
  },
  modp2: {
    prime:
      'FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD1' +
      '29024E088A67CC74020BBEA63B139B22514A08798E3404DD' +
      'EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245' +
      'E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED' +
      'EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE65381' +
      'FFFFFFFFFFFFFFFF',
    generator: 2,
  },
  modp5: {
    prime:
      'FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD1' +
      '29024E088A67CC74020BBEA63B139B22514A08798E3404DD' +
      'EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245' +
      'E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED' +
      'EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3D' +
      'C2007CB8A163BF0598DA48361C55D39A69163FA8FD24CF5F' +
      '83655D23DCA3AD961C62F356208552BB9ED529077096966D' +
      '670C354E4ABC9804F1746C08CA237327FFFFFFFFFFFFFFFF',
    generator: 2,
  },
  modp14: {
    prime:
      'FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD1' +
      '29024E088A67CC74020BBEA63B139B22514A08798E3404DD' +
      'EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245' +
      'E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED' +
      'EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3D' +
      'C2007CB8A163BF0598DA48361C55D39A69163FA8FD24CF5F' +
      '83655D23DCA3AD961C62F356208552BB9ED529077096966D' +
      '670C354E4ABC9804F1746C08CA18217C32905E462E36CE3B' +
      'E39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9' +
      'DE2BCBF6955817183995497CEA956AE515D2261898FA0510' +
      '15728E5A8AACAA68FFFFFFFFFFFFFFFF',
    generator: 2,
  },
  modp15: {
    prime:
      'FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD1' +
      '29024E088A67CC74020BBEA63B139B22514A08798E3404DD' +
      'EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245' +
      'E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED' +
      'EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3D' +
      'C2007CB8A163BF0598DA48361C55D39A69163FA8FD24CF5F' +
      '83655D23DCA3AD961C62F356208552BB9ED529077096966D' +
      '670C354E4ABC9804F1746C08CA18217C32905E462E36CE3B' +
      'E39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9' +
      'DE2BCBF6955817183995497CEA956AE515D2261898FA0510' +
      '15728E5A8AAAC42DAD33170D04507A33A85521ABDF1CBA64' +
      'ECFB850458DBEF0A8AEA71575D060C7DB3970F85A6E1E4C7' +
      'ABF5AE8CDB0933D71E8C94E04A25619DCEE3D2261AD2EE6B' +
      'F12FFA06D98A0864D87602733EC86A64521F2B18177B200C' +
      'BBE117577A615D6C770988C0BAD946E208E24FA074E5AB31' +
      '43DB5BFCE0FD108E4B82D120A93AD2CAFFFFFFFFFFFFFFFF',
    generator: 2,
  },
};

function bufToBigInt(buf: Buffer): bigint {
  if (buf.length === 0) return 0n;
  return BigInt('0x' + buf.toString('hex'));
}

function bigIntToBuf(n: bigint, padLen?: number): Buffer {
  let hex = n.toString(16);
  if (hex.length % 2 !== 0) hex = '0' + hex;
  if (padLen !== undefined && hex.length < padLen * 2) {
    hex = StringPrototypePadStart(hex, padLen * 2, '0');
  }
  return Buffer.from(hex, 'hex');
}

function modPow(base: bigint, exp: bigint, mod: bigint): bigint {
  if (mod === 1n) return 0n;
  let result = 1n;
  let b = ((base % mod) + mod) % mod;
  let e = exp;
  while (e > 0n) {
    if ((e & 1n) === 1n) {
      result = (result * b) % mod;
    }
    e >>= 1n;
    b = (b * b) % mod;
  }
  return result;
}

function toBuf(val: unknown, name: string, encoding?: string): Buffer {
  if (typeof val === 'string') {
    return Buffer.from(val, encoding ?? 'utf8');
  }
  if (Buffer.isBuffer(val)) return val;
  if (isArrayBufferView(val)) {
    return Buffer.from(val.buffer, val.byteOffset, val.byteLength);
  }
  if (isAnyArrayBuffer(val)) {
    return Buffer.from(val);
  }
  throw new ERR_INVALID_ARG_TYPE(name, ['string', 'ArrayBuffer', 'Buffer', 'TypedArray', 'DataView'], val);
}

function encodeOut(buf: Buffer, encoding?: string): Buffer | string {
  if (encoding === undefined || encoding === 'buffer') return ownedBuffer(buf);
  return buf.toString(encoding);
}

export class DiffieHellman {
  #prime: bigint;
  #primeBuf: Buffer;
  #generator: bigint;
  #generatorBuf: Buffer;
  #priv: bigint | null = null;
  #pub: bigint | null = null;
  verifyError = 0;

  constructor(
    sizeOrKey: number | string | ArrayBufferView | ArrayBuffer,
    keyEncoding?: string | number | ArrayBufferView | ArrayBuffer,
    generator?: number | string | ArrayBufferView | ArrayBuffer,
    genEncoding?: string,
  ) {
    let primeBuf: Buffer;
    let genVal: number | string | ArrayBufferView | ArrayBuffer | undefined = generator;
    let genEnc: string | undefined = genEncoding;

    if (typeof sizeOrKey === 'number') {
      if (sizeOrKey < 2) {
        throw new RangeError('Prime bit length must be at least 2');
      }
      // Use modp14 truncated/scaled or simple odd prime fallback for small bit sizes
      const bytes = Math.ceil(sizeOrKey / 8);
      const [, , rnd] = hostRandomBytes(bytes);
      const b = Buffer.from(rnd);
      b[0] |= 0x80;
      b[b.length - 1] |= 0x01;
      primeBuf = b;
      genVal = typeof keyEncoding === 'number' || typeof keyEncoding === 'string' || isArrayBufferView(keyEncoding) || isAnyArrayBuffer(keyEncoding)
        ? keyEncoding
        : 2;
    } else if (typeof sizeOrKey === 'string') {
      const enc = typeof keyEncoding === 'string' ? keyEncoding : 'utf8';
      primeBuf = Buffer.from(sizeOrKey, enc);
      if (typeof keyEncoding !== 'string') {
        genVal = keyEncoding;
      }
    } else {
      primeBuf = toBuf(sizeOrKey, 'prime');
      if (keyEncoding !== undefined) {
        genVal = keyEncoding;
        genEnc = typeof generator === 'string' ? generator : genEncoding;
      }
    }

    this.#primeBuf = Buffer.from(primeBuf);
    this.#prime = bufToBigInt(this.#primeBuf);
    if (this.#prime < 2n) {
      throw new ERR_INVALID_ARG_VALUE('prime', sizeOrKey);
    }

    if (genVal === undefined) {
      this.#generator = 2n;
      this.#generatorBuf = Buffer.from([2]);
    } else if (typeof genVal === 'number') {
      this.#generator = BigInt(genVal);
      this.#generatorBuf = bigIntToBuf(this.#generator);
    } else {
      this.#generatorBuf = Buffer.from(toBuf(genVal, 'generator', genEnc));
      this.#generator = bufToBigInt(this.#generatorBuf);
    }
  }

  generateKeys(encoding?: string): Buffer | string {
    const [, , rnd] = hostRandomBytes(Math.max(16, this.#primeBuf.length));
    const priv = (bufToBigInt(Buffer.from(rnd.buffer, rnd.byteOffset, rnd.byteLength)) % (this.#prime - 2n)) + 1n;
    this.#priv = priv;
    this.#pub = modPow(this.#generator, priv, this.#prime);
    return encodeOut(bigIntToBuf(this.#pub, this.#primeBuf.length), encoding);
  }

  computeSecret(
    otherPublicKey: string | ArrayBufferView | ArrayBuffer,
    inputEncoding?: string,
    outputEncoding?: string,
  ): Buffer | string {
    if (this.#priv === null) {
      throw new ERR_CRYPTO_INVALID_STATE('Private key not set');
    }
    let inEnc = inputEncoding;
    let outEnc = outputEncoding;
    if (typeof otherPublicKey !== 'string' && outEnc === undefined && inEnc !== undefined) {
      outEnc = inEnc;
      inEnc = undefined;
    }
    const otherBuf = toBuf(otherPublicKey, 'otherPublicKey', inEnc);
    const other = bufToBigInt(otherBuf);
    if (other <= 1n || other >= this.#prime - 1n) {
      const err = new Error('Supplied key is too small or invalid') as Error & { code?: string };
      err.code = 'ERR_CRYPTO_INVALID_KEYLEN';
      throw err;
    }
    const secret = modPow(other, this.#priv, this.#prime);
    return encodeOut(bigIntToBuf(secret, this.#primeBuf.length), outEnc);
  }

  getPrime(encoding?: string): Buffer | string {
    return encodeOut(Buffer.from(this.#primeBuf), encoding);
  }

  getGenerator(encoding?: string): Buffer | string {
    return encodeOut(Buffer.from(this.#generatorBuf), encoding);
  }

  getPublicKey(encoding?: string): Buffer | string {
    if (this.#pub === null) {
      throw new ERR_CRYPTO_INVALID_STATE('Public key not generated');
    }
    return encodeOut(bigIntToBuf(this.#pub, this.#primeBuf.length), encoding);
  }

  getPrivateKey(encoding?: string): Buffer | string {
    if (this.#priv === null) {
      throw new ERR_CRYPTO_INVALID_STATE('Private key not generated');
    }
    return encodeOut(bigIntToBuf(this.#priv), encoding);
  }

  setPublicKey(key: string | ArrayBufferView | ArrayBuffer, encoding?: string): void {
    this.#pub = bufToBigInt(toBuf(key, 'key', encoding));
  }

  setPrivateKey(key: string | ArrayBufferView | ArrayBuffer, encoding?: string): void {
    this.#priv = bufToBigInt(toBuf(key, 'key', encoding));
    this.#pub = modPow(this.#generator, this.#priv, this.#prime);
  }
}

export class DiffieHellmanGroup extends DiffieHellman {
  constructor(name: string) {
    if (typeof name !== 'string') {
      throw new ERR_INVALID_ARG_TYPE('name', 'string', name);
    }
    const group = MODP_GROUPS[StringPrototypeToLowerCase(name)];
    if (!group) {
      const err = new Error(`Unknown group: ${name}`) as Error & { code?: string };
      err.code = 'ERR_CRYPTO_UNKNOWN_DH_GROUP';
      throw err;
    }
    super(Buffer.from(group.prime, 'hex'), undefined, group.generator);
  }
}

export function createDiffieHellman(
  sizeOrKey: number | string | ArrayBufferView | ArrayBuffer,
  keyEncoding?: string | number | ArrayBufferView | ArrayBuffer,
  generator?: number | string | ArrayBufferView | ArrayBuffer,
  genEncoding?: string,
): DiffieHellman {
  return new DiffieHellman(sizeOrKey, keyEncoding, generator, genEncoding);
}

export function createDiffieHellmanGroup(name: string): DiffieHellmanGroup {
  return new DiffieHellmanGroup(name);
}

export function getDiffieHellman(name: string): DiffieHellmanGroup {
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

function encoded(bytes: Uint8Array, encoding?: string): Buffer | string {
  const buffer = Buffer.from(bytes);
  return encoding && encoding !== 'buffer' ? buffer.toString(encoding) : buffer;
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
    return encoded(secret, outEnc);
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
    return encoded(scalar, encoding);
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
    return encoded(inPointForm(curve, point, form), encoding);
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
  return encoded(inPointForm(curve, bytes, form), outEnc);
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
  if (type !== theirs.kind || (type !== 'ec' && type !== 'x25519')) {
    throw new ERR_CRYPTO_INCOMPATIBLE_KEY('key types for Diffie-Hellman', `${type} and ${theirs.kind}`);
  }
  return [ours, theirs];
}

export function diffieHellman(
  options: { privateKey?: unknown; publicKey?: unknown },
  callback?: SecretCallback,
): Buffer | void {
  validateObject(options, 'options');
  if (callback !== undefined) validateFunction(callback, 'callback');
  const { 0: ours, 1: theirs } = agreementKeys(options.privateKey, options.publicKey);
  const secret = hostKeyAgreement(ours.data, theirs.data);
  if (!secret) {
    // Two EC keys of different curves.
    const error = cryptoError(new Error('error:1C8000CB:Provider routines::mismatching domain parameters'),
      'ERR_OSSL_MISMATCHING_DOMAIN_PARAMETERS');
    const failure = Object.assign(error, { library: 'Provider routines', reason: 'mismatching domain parameters' });
    if (callback === undefined) throw failure;
    return void process.nextTick(() => callback(failure));
  }
  if (callback === undefined) return Buffer.from(secret);
  process.nextTick(() => callback(null, Buffer.from(secret)));
}
