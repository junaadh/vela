// Ported from Node.js v26.12.1, lib/internal/crypto/keys.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { codes } from 'node:internal/errors';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';
import { CryptoKey } from 'node:internal/crypto/webcrypto';
import {
  keyExportPem as hostKeyExportPem,
  keyParsePrivate as hostKeyParsePrivate,
  keyParsePublic as hostKeyParsePublic,
  timingSafeEqual as hostTimingSafeEqual,
} from 'vela:node/crypto';

const {
  Error,
  JSONParse,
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

export class KeyObject {
  _keyData: Buffer;
  _spkiDer: Buffer | null;
  type: 'secret' | 'public' | 'private';
  asymmetricKeyType?: string;

  constructor(
    type: 'secret' | 'public' | 'private',
    keyData: Buffer,
    spkiDer: Buffer | null = null,
    asymmetricKeyType?: string,
  ) {
    this.type = type;
    this._keyData = keyData;
    this._spkiDer = spkiDer;
    if (asymmetricKeyType !== undefined) {
      this.asymmetricKeyType = asymmetricKeyType;
    }
  }

  get symmetricKeySize(): number | undefined {
    return this.type === 'secret' ? this._keyData.length : undefined;
  }

  export(options?: { format?: string; type?: string }): Buffer | string | { kty: string; k: string } {
    if (this.type === 'secret') {
      if (options?.format === 'jwk') {
        return { kty: 'oct', k: this._keyData.toString('base64url') };
      }
      return Buffer.from(this._keyData);
    }
    const format = options?.format ?? 'pem';
    if (format === 'der') {
      return Buffer.from(this._keyData);
    }
    if (format === 'pem') {
      const label = this.type === 'public' ? 'PUBLIC KEY' : 'PRIVATE KEY';
      return hostKeyExportPem(bufToNums(this._keyData), label);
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
}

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
  const bytes = inputToBytes(key, 'key');
  const [ok, errMsg, spkiNums, metaJson] = hostKeyParsePublic(bufToNums(bytes));
  if (!ok) {
    throw new Error(errMsg || 'Invalid public key');
  }
  let keyType: string | undefined;
  try {
    const meta = JSONParse(metaJson) as { asymmetricKeyType?: string };
    keyType = meta.asymmetricKeyType;
  } catch {
    // ignore
  }
  return new PublicKeyObject(numsToBuf(spkiNums), keyType);
}

export function createPrivateKey(key: unknown): PrivateKeyObject {
  if (key instanceof PrivateKeyObject) {
    return key;
  }
  const bytes = inputToBytes(key, 'key');
  const [ok, errMsg, pkcs8Nums, spkiNums, metaJson] = hostKeyParsePrivate(bufToNums(bytes));
  if (!ok) {
    throw new Error(errMsg || 'Invalid private key');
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
import { validateFunction, validateObject, validateString } from 'node:internal/validators';

interface PairOptions { namedCurve?: string; publicKeyEncoding?: unknown; privateKeyEncoding?: unknown }
type PairCallback = (error: unknown, publicKey?: PublicKeyObject, privateKey?: PrivateKeyObject) => void;

export function generateKeyPairSync(type: string, options: PairOptions = {}) {
  validateString(type, 'type');
  validateObject(options, 'options');
  if (options.publicKeyEncoding !== undefined || options.privateKeyEncoding !== undefined) {
    throw new ERR_INVALID_ARG_VALUE('options', options);
  }
  let kind = type;
  if (type === 'ec') {
    validateString(options.namedCurve, 'options.namedCurve');
    const curve = options.namedCurve;
    if (curve === 'P-256' || curve === 'prime256v1') kind = 'P-256';
    else if (curve === 'P-384' || curve === 'secp384r1') kind = 'P-384';
    else throw new ERR_INVALID_ARG_VALUE('options.namedCurve', curve);
  } else if (type !== 'ed25519') {
    throw new ERR_INVALID_ARG_VALUE('type', type);
  }
  const bytes = generatePrivateKey(kind);
  if (!bytes) throw new Error('Key generation failed');
  const privateKey = createPrivateKey(bytes);
  return { publicKey: createPublicKey(privateKey), privateKey };
}

export function generateKeyPair(type: string, options: PairOptions | PairCallback, callback?: PairCallback): void {
  const cb = typeof options === 'function' ? options : callback;
  validateFunction(cb, 'callback');
  const settings = typeof options === 'function' ? {} : options;
  process.nextTick(() => {
    let pair;
    try { pair = generateKeyPairSync(type, settings); } catch (error) { cb(error); return; }
    cb(null, pair.publicKey, pair.privateKey);
  });
}
primordials.ObjectDefineProperty(generateKeyPair, customPromisifyArgs, { value: ['publicKey', 'privateKey'] });

function signatureAlgorithm(algorithm: string | null, key: KeyObject): string {
  if (algorithm == null && key.asymmetricKeyType === 'ed25519') return 'ed25519';
  if (typeof algorithm === 'string' && key.asymmetricKeyType === 'ec') {
    const digest = primordials.StringPrototypeToLowerCase(algorithm);
    if (digest === 'sha256' || digest === 'sha384') return digest;
  }
  throw new ERR_INVALID_ARG_VALUE('algorithm', algorithm);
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

export function sign(algorithm: string | null, data: Uint8Array, key: unknown, callback?: (err: unknown, sig?: Buffer) => void) {
  const privateKey = createPrivateKey(key);
  const digest = signatureAlgorithm(algorithm, privateKey);
  return oneShot(() => {
    const signature = keySign(digest, privateKey._keyData, data);
    if (!signature.length) throw new Error('Signing failed');
    return numsToBuf(signature);
  }, callback);
}

export function verify(algorithm: string | null, data: Uint8Array, key: unknown, signature: Uint8Array, callback?: (err: unknown, ok?: boolean) => void) {
  const publicKey = createPublicKey(key);
  const digest = signatureAlgorithm(algorithm, publicKey);
  return oneShot(() => keyVerify(digest, publicKey._keyData, data, signature), callback);
}
