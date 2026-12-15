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

function bufToNums(buf: Uint8Array): number[] {
  const out: number[] = [];
  for (let i = 0; i < buf.length; i++) {
    out.push(buf[i]);
  }
  return out;
}

function numsToBuf(nums: number[]): Buffer {
  const buf = Buffer.allocUnsafe(nums.length);
  for (let i = 0; i < nums.length; i++) {
    buf[i] = nums[i];
  }
  return buf;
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
