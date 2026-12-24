// Ported from Node.js v26.12.1, lib/internal/crypto/webcrypto_util.js, hashnames.js and
// the Web Crypto helpers of util.js (MIT: see crates/vela-node/LICENSE).

import { codes } from 'node:internal/errors';
import { lazyDOMException } from 'node:internal/util';
import type { KeyUsage } from 'node:internal/crypto/cryptokey';

const {
  ArrayIsArray,
  ArrayPrototypeIncludes,
  ArrayPrototypePush,
  MathFloor,
  TypedArrayPrototypeGetBuffer,
  TypedArrayPrototypeGetByteOffset,
  TypedArrayPrototypeGetLength,
  Uint8Array,
} = primordials;
const { ERR_INVALID_ARG_TYPE } = codes;

export function dataError(message = 'Invalid keyData'): Error {
  return lazyDOMException(message, 'DataError');
}

export function operationError(message = 'The operation failed for an operation-specific reason'): Error {
  return lazyDOMException(message, 'OperationError');
}

export function notSupported(message = 'Unrecognized algorithm name'): Error {
  return lazyDOMException(message, 'NotSupportedError');
}

export function syntaxError(message: string): Error {
  return lazyDOMException(message, 'SyntaxError');
}

export function invalidAccess(message: string): Error {
  return lazyDOMException(message, 'InvalidAccessError');
}

/** The bytes a host call made, or Node's error for a job that failed. */
export function hostBytes(result: [boolean, string, Uint8Array]): Uint8Array {
  const { 0: ok, 2: bytes } = result;
  if (!ok) throw operationError();
  return bytes;
}

/** The bytes from `start` to `end`, not copied. `subarray` asks `Symbol.species`, which a
 * program can set, what to make. */
export function part(bytes: Uint8Array, start: number, end = TypedArrayPrototypeGetLength(bytes)): Uint8Array {
  return new Uint8Array(TypedArrayPrototypeGetBuffer(bytes), TypedArrayPrototypeGetByteOffset(bytes) + start, end - start);
}

export function toArrayBuffer(bytes: Uint8Array): ArrayBuffer {
  // A copy: the host's bytes, or a view of a part of them, are not the caller's.
  return new Uint8Array(bytes).buffer as ArrayBuffer;
}

export function numBitsToBytes(length: number): number {
  return MathFloor(length / 8) + MathFloor((7 + (length % 8)) / 8);
}

/** `bytes` cut to the bytes `length` bits need, the unused low bits of the last one zero. */
export function truncateToBitLength(length: number, bytes: Uint8Array): Uint8Array {
  const count = numBitsToBytes(length);
  const result = new Uint8Array(part(bytes, 0, count));
  const remainder = length % 8;
  if (remainder !== 0) result[count - 1] &= (0xff << (8 - remainder)) & 0xff;
  return result;
}

export function verifyUsages(subject: string, usages: readonly KeyUsage[], allowed: readonly KeyUsage[]): void {
  for (let i = 0; i < usages.length; i++) {
    if (!ArrayPrototypeIncludes(allowed, usages[i])) {
      throw syntaxError(`Unsupported key usage for ${subject} key`);
    }
  }
}

export function usagesNotEmpty(usages: readonly KeyUsage[]): void {
  if (usages.length === 0) throw syntaxError('Usages cannot be empty when creating a key.');
}

export function usagesIn(usages: readonly KeyUsage[], allowed: readonly KeyUsage[]): KeyUsage[] {
  const out: KeyUsage[] = [];
  for (let i = 0; i < usages.length; i++) {
    if (ArrayPrototypeIncludes(allowed, usages[i])) ArrayPrototypePush(out, usages[i]);
  }
  return out;
}

/** A JSON Web Key after its Web IDL conversion. */
export type JsonWebKey = {
  kty?: string;
  use?: string;
  key_ops?: string[];
  alg?: string;
  ext?: boolean;
  crv?: string;
  x?: string;
  y?: string;
  d?: string;
  n?: string;
  e?: string;
  p?: string;
  q?: string;
  dp?: string;
  dq?: string;
  qi?: string;
  k?: string;
};

function validateKeyOps(keyOps: unknown, usages: readonly KeyUsage[]): void {
  if (keyOps === undefined) return;
  if (!ArrayIsArray(keyOps)) throw new ERR_INVALID_ARG_TYPE('keyData.key_ops', 'Array', keyOps);
  const seen: unknown[] = [];
  for (let i = 0; i < keyOps.length; i++) {
    if (ArrayPrototypeIncludes(seen, keyOps[i])) throw dataError('Duplicate key operation');
    ArrayPrototypePush(seen, keyOps[i]);
  }
  for (let i = 0; i < usages.length; i++) {
    if (!ArrayPrototypeIncludes(seen, usages[i])) throw dataError('Key operations and usage mismatch');
  }
}

/** Node's `validateJwk`: the key is of this type, and allows what is asked of it. */
export function validateJwk(
  jwk: JsonWebKey,
  kty: 'RSA' | 'EC' | 'OKP' | 'oct',
  extractable: boolean,
  usages: readonly KeyUsage[],
  expectedUse: 'enc' | 'sig',
): void {
  if (typeof jwk.kty !== 'string') throw dataError();
  if (jwk.kty !== kty) throw dataError('Invalid JWK "kty" Parameter');
  const privateIsOdd = jwk.d !== undefined && typeof jwk.d !== 'string';
  let complete: boolean;
  switch (kty) {
    case 'RSA':
      complete = typeof jwk.n === 'string' && typeof jwk.e === 'string' && !privateIsOdd &&
        (jwk.d === undefined || (typeof jwk.p === 'string' && typeof jwk.q === 'string' &&
          typeof jwk.dp === 'string' && typeof jwk.dq === 'string' && typeof jwk.qi === 'string'));
      break;
    case 'EC':
      complete = typeof jwk.crv === 'string' && typeof jwk.x === 'string' && typeof jwk.y === 'string' && !privateIsOdd;
      break;
    case 'OKP':
      complete = typeof jwk.crv === 'string' && typeof jwk.x === 'string' && !privateIsOdd;
      break;
    case 'oct':
      complete = typeof jwk.k === 'string';
      break;
  }
  if (!complete) throw dataError();
  if (usages.length > 0 && jwk.use !== undefined && jwk.use !== expectedUse) {
    throw dataError('Invalid JWK "use" Parameter');
  }
  validateKeyOps(jwk.key_ops, usages);
  if (jwk.ext === false && extractable) {
    throw dataError('JWK "ext" Parameter and extractable mismatch');
  }
}

export type HashName = 'SHA-1' | 'SHA-256' | 'SHA-384' | 'SHA-512' | 'SHA3-256' | 'SHA3-384' | 'SHA3-512';

type HashNames = { node: string; jwkRsa?: string; jwkRsaPss?: string; jwkRsaOaep?: string; jwkHmac?: string };

export const kHashNames: Record<HashName, HashNames> = {
  'SHA-1': { node: 'sha1', jwkRsa: 'RS1', jwkRsaPss: 'PS1', jwkRsaOaep: 'RSA-OAEP', jwkHmac: 'HS1' },
  'SHA-256': { node: 'sha256', jwkRsa: 'RS256', jwkRsaPss: 'PS256', jwkRsaOaep: 'RSA-OAEP-256', jwkHmac: 'HS256' },
  'SHA-384': { node: 'sha384', jwkRsa: 'RS384', jwkRsaPss: 'PS384', jwkRsaOaep: 'RSA-OAEP-384', jwkHmac: 'HS384' },
  'SHA-512': { node: 'sha512', jwkRsa: 'RS512', jwkRsaPss: 'PS512', jwkRsaOaep: 'RSA-OAEP-512', jwkHmac: 'HS512' },
  'SHA3-256': { node: 'sha3-256' },
  'SHA3-384': { node: 'sha3-384' },
  'SHA3-512': { node: 'sha3-512' },
};
