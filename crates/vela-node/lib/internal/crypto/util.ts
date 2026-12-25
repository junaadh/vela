// Ported from Node.js v26.12.1, lib/internal/crypto/util.js (MIT: see crates/vela-node/LICENSE).
// Shared symbols and the pure helpers the crypto tests require. The host binding
// stays in the modules that perform the operation.

import { Buffer } from 'node:buffer';
import { codes } from 'node:internal/errors';
import { isAnyArrayBuffer, isArrayBufferView, isDataView } from 'node:internal/util/types';
import { validateString } from 'node:internal/validators';

const {
  ArrayIsArray,
  DataViewPrototypeGetBuffer,
  DataViewPrototypeGetByteLength,
  DataViewPrototypeGetByteOffset,
  ObjectCreate,
  ObjectKeys,
  String,
  TypedArrayPrototypeGetBuffer,
  TypedArrayPrototypeGetByteLength,
  TypedArrayPrototypeGetByteOffset,
  TypedArrayPrototypeSet,
  Uint8Array,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
} = codes;

/** The bytes of a buffer source, in place, whatever its own properties say. */
function bufferSourceBytes(source: ArrayBufferLike | ArrayBufferView): Uint8Array {
  if (!isArrayBufferView(source)) return new Uint8Array(source);
  if (isDataView(source)) {
    return new Uint8Array(DataViewPrototypeGetBuffer(source), DataViewPrototypeGetByteOffset(source),
      DataViewPrototypeGetByteLength(source));
  }
  const typed = source as Uint8Array;
  return new Uint8Array(TypedArrayPrototypeGetBuffer(typed), TypedArrayPrototypeGetByteOffset(typed),
    TypedArrayPrototypeGetByteLength(typed));
}

/** Node's `getArrayBufferOrView`, the bytes of what it gives. */
function getBytes(value: unknown, name: string, encoding?: string): Uint8Array {
  if (isAnyArrayBuffer(value)) return new Uint8Array(value);
  const source = typeof value === 'string' ? Buffer.from(value, encoding === 'buffer' ? 'utf8' : encoding) : value;
  if (!isArrayBufferView(source)) {
    throw new ERR_INVALID_ARG_TYPE(name, ['string', 'ArrayBuffer', 'Buffer', 'TypedArray', 'DataView'], source);
  }
  return bufferSourceBytes(source);
}

function getStringOption(options: object | null | undefined, key: string): string | undefined {
  let value: unknown;
  if (options && (value = (options as { [name: string]: unknown })[key]) != null)
    validateString(value, `options.${key}`);
  return value as string | undefined;
}

const kHandle: unique symbol = Symbol('kHandle') as typeof kHandle;

/**
 * `bytes` in a Buffer whose `.buffer` holds nothing else, as Node's native code
 * returns: `Buffer.from` would put a small one in the shared pool.
 */
function ownedBuffer(bytes: Uint8Array): Buffer {
  const out = Buffer.allocUnsafeSlow(bytes.length);
  TypedArrayPrototypeSet(out, bytes);
  return out;
}

const DIGESTS = ['SHA-1', 'SHA-256', 'SHA-384', 'SHA-512'];
const AES = ['AES-CBC', 'AES-CTR', 'AES-GCM', 'AES-KW'];
const HMAC = ['HMAC'];
const RSA = ['RSASSA-PKCS1-v1_5', 'RSA-PSS', 'RSA-OAEP'];
const EC = ['ECDSA', 'ECDH'];
const HKDF = ['HKDF'];
const PBKDF2 = ['PBKDF2'];

function bucket(names: readonly string[]): Record<string, true> {
  const out: Record<string, true> = ObjectCreate(null);
  for (let i = 0; i < names.length; i++) {
    out[names[i]] = true;
  }
  return out;
}

const kSupportedAlgorithms: Record<string, Record<string, true>> = ObjectCreate(null);
kSupportedAlgorithms.digest = bucket(DIGESTS);
kSupportedAlgorithms.generateKey = bucket([...HMAC, ...AES, ...RSA, ...EC, ...HKDF, ...PBKDF2]);
kSupportedAlgorithms.importKey = kSupportedAlgorithms.generateKey;
kSupportedAlgorithms.exportKey = kSupportedAlgorithms.generateKey;
kSupportedAlgorithms.sign = bucket([...HMAC, 'RSASSA-PKCS1-v1_5', 'RSA-PSS', 'ECDSA']);
kSupportedAlgorithms.verify = kSupportedAlgorithms.sign;
kSupportedAlgorithms.encrypt = bucket([...AES, 'RSA-OAEP']);
kSupportedAlgorithms.decrypt = kSupportedAlgorithms.encrypt;
kSupportedAlgorithms.deriveBits = bucket([...EC, ...HKDF, ...PBKDF2]);
kSupportedAlgorithms.deriveKey = kSupportedAlgorithms.deriveBits;
kSupportedAlgorithms.wrapKey = kSupportedAlgorithms.encrypt;
kSupportedAlgorithms.unwrapKey = kSupportedAlgorithms.encrypt;

function getOpenSSLSecLevel(): number {
  return 1;
}

function getMacCache(): Record<string, unknown> {
  return ObjectCreate(null);
}

function bigIntArrayToUnsignedInt(input: Uint8Array): number {
  let start = 0;
  while (start < input.length && input[start] === 0) {
    start++;
  }
  if (input.length - start > 4) {
    const err = new Error('algorithm.publicExponent must fit in an unsigned 32-bit integer');
    err.name = 'OperationError';
    throw err;
  }
  let value = 0;
  for (let i = start; i < input.length; i++) {
    value = value * 256 + input[i];
  }
  return value;
}

function normalizeAlgorithm(algorithm: unknown, _op: string): { name: string } & Record<string, unknown> {
  if (algorithm === null || typeof algorithm !== 'object') {
    throw new TypeError('The "algorithm" argument must be of type object');
  }
  const record = algorithm as Record<string, unknown>;
  const nameValue = record.name;
  const name = String(nameValue);
  const out: { name: string } & Record<string, unknown> = { name };
  const keys = ObjectKeys(record);
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    if (key !== 'name') {
      out[key] = record[key];
    }
  }
  return out;
}

function validateKeyOps(keyOps: unknown): void {
  if (keyOps == null) return;
  if (!ArrayIsArray(keyOps)) {
    throw new TypeError('keyUsages must be an array');
  }
  for (let i = 0; i < keyOps.length; i++) {
    if (typeof keyOps[i] !== 'string') {
      throw new TypeError('keyUsages must contain only strings');
    }
  }
}

const util = {
  kHandle,
  kSupportedAlgorithms,
  getOpenSSLSecLevel,
  getMacCache,
  bigIntArrayToUnsignedInt,
  normalizeAlgorithm,
  validateKeyOps,
};

export {
  bufferSourceBytes,
  getBytes,
  getStringOption,
  ownedBuffer,
  kHandle,
  kSupportedAlgorithms,
  getOpenSSLSecLevel,
  getMacCache,
  bigIntArrayToUnsignedInt,
  normalizeAlgorithm,
  validateKeyOps,
  util as 'module.exports',
};
export default util;
