// Ported from Node.js v26.12.1, lib/internal/crypto/hkdf.js (MIT: see crates/vela-node/LICENSE).

import { Buffer, kMaxLength } from 'node:buffer';
import { hash as hostHash, hkdfSync as hostHkdfSync, hkdfAsync as hostHkdfAsync } from 'vela:node/crypto';
import { codes } from 'node:internal/errors';
import { secretBytes } from 'node:internal/crypto/hash';
import { bufferSourceBytes } from 'node:internal/crypto/util';
import { isKeyObject, prepareSecretKey } from 'node:internal/crypto/keys';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';
import { validateFunction, validateInteger, validateString } from 'node:internal/validators';

const {
  FunctionPrototypeCall,
  Uint8Array,
} = primordials;

const {
  ERR_CRYPTO_INVALID_DIGEST,
  ERR_CRYPTO_INVALID_KEYLEN,
  ERR_INVALID_ARG_TYPE,
  ERR_OUT_OF_RANGE,
} = codes;

function validateByteSource(value: unknown, name: string): Uint8Array {
  const source = typeof value === 'string' ? Buffer.from(value) : value;
  if (isAnyArrayBuffer(source)) return new Uint8Array(source);
  if (!isArrayBufferView(source)) {
    throw new ERR_INVALID_ARG_TYPE(name, ['string', 'ArrayBuffer', 'TypedArray', 'DataView', 'Buffer'], source);
  }
  return bufferSourceBytes(source);
}

function prepareKey(key: unknown): Uint8Array {
  if (isKeyObject(key)) return secretBytes(prepareSecretKey(key));
  if (isAnyArrayBuffer(key)) return new Uint8Array(key);
  const source = typeof key === 'string' ? Buffer.from(key) : key;
  if (!isArrayBufferView(source)) {
    throw new ERR_INVALID_ARG_TYPE(
      'ikm', ['string', 'SecretKeyObject', 'ArrayBuffer', 'TypedArray', 'DataView', 'Buffer'], source);
  }
  return bufferSourceBytes(source);
}

type Params = { hash: string; key: Uint8Array; salt: Uint8Array; info: Uint8Array; length: number };

function validateParameters(hash: unknown, key: unknown, salt: unknown, info: unknown, length: number): Params {
  validateString(hash, 'digest');
  const prepared = prepareKey(key);
  const saltBytes = validateByteSource(salt, 'salt');
  const infoBytes = validateByteSource(info, 'info');
  validateInteger(length, 'length', 0, kMaxLength);
  // Coerce -0 to +0.
  length += 0;
  if (infoBytes.byteLength > 1024) {
    throw new ERR_OUT_OF_RANGE('info', 'must not contain more than 1024 bytes', infoBytes.byteLength);
  }
  const name = hash as string;
  const { 0: known, 2: empty } = hostHash(name, new Uint8Array(0), -1);
  if (!known || /shake/i.test(name)) throw new ERR_CRYPTO_INVALID_DIGEST(name);
  if (length > 255 * empty.length) throw new ERR_CRYPTO_INVALID_KEYLEN();
  return { hash: name, key: prepared, salt: saltBytes, info: infoBytes, length };
}

export type HkdfCallback = (err: Error | null, derivedKey?: ArrayBuffer) => void;

function toArrayBuffer(out: Uint8Array): ArrayBuffer {
  return new Uint8Array(out).buffer;
}

export function hkdf(hash: unknown, key: unknown, salt: unknown, info: unknown, length: number,
  callback: HkdfCallback): void {
  const params = validateParameters(hash, key, salt, info, length);
  validateFunction(callback, 'callback');
  hostHkdfAsync(params.hash, params.key, params.salt, params.info, params.length).then(
    ({ 2: out }) => process.nextTick(() => FunctionPrototypeCall(callback, undefined, null, toArrayBuffer(out))),
    (error: Error) => process.nextTick(() => FunctionPrototypeCall(callback, undefined, error)));
}

export function hkdfSync(hash: unknown, key: unknown, salt: unknown, info: unknown, length: number): ArrayBuffer {
  const params = validateParameters(hash, key, salt, info, length);
  return toArrayBuffer(hostHkdfSync(params.hash, params.key, params.salt, params.info, params.length)[2]);
}
