// Ported from Node.js v26.12.1, lib/internal/crypto/pbkdf2.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { hash as hostHash, pbkdf2Sync as hostPbkdf2Sync, pbkdf2Async as hostPbkdf2Async } from 'vela:node/crypto';
import { codes } from 'node:internal/errors';
import { getBytes } from 'node:internal/crypto/util';
import { validateFunction, validateInt32, validateString } from 'node:internal/validators';

const {
  FunctionPrototypeCall,
  Uint8Array,
} = primordials;

const {
  ERR_CRYPTO_INVALID_DIGEST,
} = codes;

function toBuffer(out: Uint8Array): Buffer {
  return Buffer.from(out.buffer, out.byteOffset, out.byteLength);
}

type Checked = { password: Uint8Array; salt: Uint8Array; iterations: number; keylen: number; digest: string };

function check(password: unknown, salt: unknown, iterations: number, keylen: number, digest: unknown): Checked {
  validateString(digest, 'digest');
  const passwordBytes = getBytes(password, 'password');
  const saltBytes = getBytes(salt, 'salt');
  // OpenSSL takes these as signed ints.
  validateInt32(iterations, 'iterations', 1);
  validateInt32(keylen, 'keylen', 0);
  // Coerce -0 to +0.
  keylen += 0;
  const name = digest as string;
  // A MAC needs a hash of a fixed length.
  const { 0: known } = hostHash(name, new Uint8Array(0), -1);
  if (!known || /shake/i.test(name)) throw new ERR_CRYPTO_INVALID_DIGEST(name);
  return { password: passwordBytes, salt: saltBytes, iterations, keylen, digest: name };
}

export type PbkdfCallback = (err: Error | null, derivedKey?: Buffer) => void;

export function pbkdf2(password: unknown, salt: unknown, iterations: number, keylen: number,
  digest: unknown, callback?: PbkdfCallback): void {
  if (typeof digest === 'function') {
    callback = digest as PbkdfCallback;
    digest = undefined;
  }
  const params = check(password, salt, iterations, keylen, digest);
  validateFunction(callback, 'callback');
  const done = callback as PbkdfCallback;
  hostPbkdf2Async(params.password, params.salt, params.iterations, params.keylen, params.digest).then(
    ({ 2: out }) => process.nextTick(() => FunctionPrototypeCall(done, undefined, null, toBuffer(out))),
    (error: Error) => process.nextTick(() => FunctionPrototypeCall(done, undefined, error)));
}

export function pbkdf2Sync(password: unknown, salt: unknown, iterations: number, keylen: number,
  digest: unknown): Buffer {
  const params = check(password, salt, iterations, keylen, digest);
  const { 2: out } = hostPbkdf2Sync(params.password, params.salt, params.iterations, params.keylen, params.digest);
  return toBuffer(out);
}
