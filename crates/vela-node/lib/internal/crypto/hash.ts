// Ported from Node.js v26.12.1, lib/internal/crypto/hash.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import {
  hash as hostHash, hashCopy, hashDigest, hashDigestHex, hashFree, hashNew, hashUpdate, hashUpdateLatin1,
  hashUpdateUtf8, hmacNew,
} from 'vela:node/crypto';
import { codes } from 'node:internal/errors';
import { prepareSecretKey } from 'node:internal/crypto/keys';
import type { KeyObjectHandle } from 'node:internal/crypto/pkey';
import { kHandle } from 'node:internal/crypto/util';
import LazyTransform from 'node:internal/streams/lazy_transform';
import type { LazyTransform as LazyTransformInstance } from 'node:internal/streams/lazy_transform';
import type { TransformCallback, TransformOptions } from 'node:internal/streams/transform';
import { getDeprecationWarningEmitter, normalizeEncoding } from 'node:internal/util';
import { isAnyArrayBuffer, isArrayBufferView, isUint8Array } from 'node:internal/util/types';
import { validateEncoding, validateObject, validateString, validateUint32 } from 'node:internal/validators';

const {
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  Error,
  FunctionPrototypeCall,
  ObjectSetPrototypeOf,
  SafeFinalizationRegistry,
  StringPrototypeReplace,
  StringPrototypeToLowerCase,
  Uint8Array,
} = primordials;

const {
  ERR_CRYPTO_HASH_FINALIZED,
  ERR_CRYPTO_HASH_UPDATE_FAILED,
  ERR_CRYPTO_INVALID_DIGEST,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
} = codes;

const kState: typeof kStateKey = Symbol('kState') as typeof kStateKey;
declare const kStateKey: unique symbol;

export type Data = string | ArrayBufferView;
type CodedError = Error & { code?: string; library?: string; reason?: string };

/** What a secret key prepared by `prepareSecretKey` holds. */
export function secretBytes(key: unknown): Uint8Array {
  if (isArrayBufferView(key)) return new Uint8Array(key.buffer, key.byteOffset, key.byteLength);
  if (isAnyArrayBuffer(key)) return new Uint8Array(key);
  return (key as KeyObjectHandle).data;
}

function normalizeAlgorithm(name: string): string {
  return StringPrototypeReplace(StringPrototypeToLowerCase(name), '-', '') as string;
}

function isXof(algorithm: string): boolean {
  const normalized = normalizeAlgorithm(algorithm);
  return normalized === 'shake128' || normalized === 'shake256';
}

const maybeEmitDeprecationWarning = getDeprecationWarningEmitter(
  'DEP0198',
  'Creating SHAKE128/256 digests without an explicit options.outputLength is deprecated.',
  undefined,
  false,
  (algorithm: unknown) => isXof(algorithm as string),
);

function notXof(): CodedError {
  const error = new Error('error:030000B2:digital envelope routines::not XOF or invalid length') as CodedError;
  error.library = 'digital envelope routines';
  error.reason = 'not XOF or invalid length';
  error.code = 'ERR_OSSL_EVP_NOT_XOF_OR_INVALID_LENGTH';
  return error;
}

// Frees the host's context of a handle that was never digested.
const contexts = new SafeFinalizationRegistry<number>((id: number) => hashFree(id));

/** A host context, of a hash or an HMAC, which takes the message as it comes. */
export class HashHandle {
  id: number;
  /** The digest a flushed hash gave: its context is gone, and `digest()` still answers. */
  flushed: Buffer | undefined = undefined;

  constructor(id: number) {
    this.id = id;
    contexts.register(this, id, this);
  }

  update(data: Data, encoding?: unknown): boolean {
    if (this.flushed !== undefined) return false;
    if (typeof data === 'string') {
      const normalized = normalizeEncoding(encoding) ?? 'utf8';
      if (normalized === 'utf8') return hashUpdateUtf8(this.id, data);
      if (normalized === 'latin1') return hashUpdateLatin1(this.id, data);
      return hashUpdate(this.id, Buffer.from(data, normalized));
    }
    return hashUpdate(this.id,
      isUint8Array(data) ? data : new Uint8Array(data.buffer, data.byteOffset, data.byteLength));
  }

  copy(outputLength: number): HashHandle {
    const id = this.flushed === undefined ? hashCopy(this.id, outputLength) : 0;
    if (id < 0) throw notXof();
    if (id === 0) throw new ERR_CRYPTO_HASH_UPDATE_FAILED();
    return new HashHandle(id);
  }

  /** The digest, which ends the context. */
  digest(): Buffer {
    if (this.flushed !== undefined) return this.flushed;
    contexts.unregister(this);
    const out = hashDigest(this.id);
    return Buffer.from(out.buffer, out.byteOffset, out.byteLength);
  }

  digestAs(outputEncoding: unknown): Buffer | string {
    const normalized = outputEncoding ? normalizeEncoding(`${outputEncoding}`) : undefined;
    if (normalized === 'hex' && this.flushed === undefined) {
      contexts.unregister(this);
      return hashDigestHex(this.id);
    }
    const out = this.digest();
    return normalized === undefined ? out : out.toString(normalized);
  }
}

export function createHashHandle(algorithm: string, outputLength: number): HashHandle {
  const id = hashNew(algorithm, outputLength);
  if (id === 0) throw new Error('Digest method not supported');
  if (id < 0) throw notXof();
  return new HashHandle(id);
}

interface State {
  finalized: boolean;
}

export interface HashOptions extends TransformOptions {
  outputLength?: number;
}

export interface HashInstance extends LazyTransformInstance {
  [kState]: State;
  [kHandle]: HashHandle;
  copy(options?: HashOptions): HashInstance;
  update(data: Data, encoding?: string): this;
  digest(): Buffer;
  digest(encoding: string): string;
}

export interface HashConstructor {
  new (algorithm: string | HashHandle, options?: HashOptions): HashInstance;
  (algorithm: string | HashHandle, options?: HashOptions): HashInstance;
  readonly prototype: HashInstance;
}

export const Hash = function(this: HashInstance | void, algorithm: string | HashHandle,
  options?: HashOptions) {
  if (!new.target) return new Hash(algorithm, options);
  const self = this as HashInstance;
  const isCopy = algorithm instanceof HashHandle;
  if (!isCopy) validateString(algorithm, 'algorithm');
  let xofLen = typeof options === 'object' && options !== null ? options.outputLength : undefined;
  if (xofLen !== undefined) {
    validateUint32(xofLen, 'options.outputLength');
    // Coerce -0 to +0.
    xofLen += 0;
  }
  self[kHandle] = algorithm instanceof HashHandle
    ? algorithm.copy(xofLen ?? -1)
    : createHashHandle(algorithm, xofLen ?? -1);
  self[kState] = { finalized: false };
  if (!isCopy && xofLen === undefined) maybeEmitDeprecationWarning(algorithm);
  FunctionPrototypeCall(LazyTransform, self, options);
} as HashConstructor;

ObjectSetPrototypeOf(Hash.prototype, LazyTransform.prototype);
ObjectSetPrototypeOf(Hash, LazyTransform);

Hash.prototype.copy = function copy(this: HashInstance, options?: HashOptions): HashInstance {
  if (this[kState].finalized) throw new ERR_CRYPTO_HASH_FINALIZED();
  return new Hash(this[kHandle], options);
};

Hash.prototype._transform = function _transform(this: HashInstance, chunk: unknown, encoding: string,
  callback: TransformCallback): void {
  if (!this[kHandle].update(chunk as Data, encoding)) {
    callback(new ERR_CRYPTO_HASH_UPDATE_FAILED());
    return;
  }
  callback();
};

// A hash stays usable after a flush, as in Node.
Hash.prototype._flush = function _flush(this: HashInstance, callback: TransformCallback): void {
  const handle = this[kHandle];
  handle.flushed = handle.digest();
  this.push(handle.flushed);
  callback();
};

function update<T extends HashInstance | HmacInstance>(this: T, data: Data, encoding?: string): T {
  if (this[kState].finalized) throw new ERR_CRYPTO_HASH_FINALIZED();
  if (typeof data === 'string') {
    validateEncoding(data, encoding);
  } else if (!isArrayBufferView(data)) {
    throw new ERR_INVALID_ARG_TYPE('data', ['string', 'Buffer', 'TypedArray', 'DataView'], data);
  }
  if (!this[kHandle].update(data, encoding)) {
    throw new ERR_CRYPTO_HASH_UPDATE_FAILED();
  }
  return this;
}

Hash.prototype.update = update<HashInstance>;

Hash.prototype.digest = function digest(this: HashInstance, outputEncoding?: string): Buffer | string {
  const state = this[kState];
  if (state.finalized) throw new ERR_CRYPTO_HASH_FINALIZED();
  const result = this[kHandle].digestAs(outputEncoding);
  state.finalized = true;
  return result;
} as HashInstance['digest'];

export function createHmacHandle(algorithm: string, key: Uint8Array): HashHandle {
  const id = hmacNew(algorithm, key);
  if (id === 0) throw new ERR_CRYPTO_INVALID_DIGEST(algorithm);
  return new HashHandle(id);
}

export interface HmacInstance extends LazyTransformInstance {
  [kState]: State;
  [kHandle]: HashHandle;
  update(data: Data, encoding?: string): this;
  digest(): Buffer;
  digest(encoding: string): string;
}

export interface HmacConstructor {
  new (algorithm: string, key: unknown, options?: TransformOptions & { encoding?: string }): HmacInstance;
  (algorithm: string, key: unknown, options?: TransformOptions & { encoding?: string }): HmacInstance;
  readonly prototype: HmacInstance;
}

export function getStringOption(options: object | null | undefined, key: 'encoding'): string | undefined {
  if (!options) return undefined;
  const value = (options as { encoding?: unknown })[key];
  if (value !== undefined && value !== null) validateString(value, `options.${key}`);
  return value as string | undefined;
}

export const Hmac = function(this: HmacInstance | void, hmac: string, key: unknown,
  options?: TransformOptions & { encoding?: string }) {
  if (!new.target) return new Hmac(hmac, key, options);
  const self = this as HmacInstance;
  validateString(hmac, 'hmac');
  const encoding = getStringOption(options, 'encoding');
  const prepared = prepareSecretKey(key, encoding);
  self[kHandle] = createHmacHandle(hmac, secretBytes(prepared));
  self[kState] = { finalized: false };
  FunctionPrototypeCall(LazyTransform, self, options);
} as HmacConstructor;

ObjectSetPrototypeOf(Hmac.prototype, LazyTransform.prototype);
ObjectSetPrototypeOf(Hmac, LazyTransform);

Hmac.prototype.update = update<HmacInstance>;

Hmac.prototype.digest = function digest(this: HmacInstance, outputEncoding?: string): Buffer | string {
  // The context gives its digest once, and nothing after that.
  const result = this[kHandle].digestAs(outputEncoding);
  this[kState].finalized = true;
  return result;
} as HmacInstance['digest'];

// Unlike a hash, an HMAC is finalized by a flush (DEP0206).
Hmac.prototype._flush = function _flush(this: HmacInstance, callback: TransformCallback): void {
  this.push(this[kHandle].digest());
  this[kState].finalized = true;
  callback();
};

Hmac.prototype._transform = Hash.prototype._transform as HmacInstance['_transform'];

export interface OneShotOptions {
  outputEncoding?: string;
  outputLength?: number;
}

export function hash(algorithm: string, input: Data, options?: string | OneShotOptions): Buffer | string {
  validateString(algorithm, 'algorithm');
  if (typeof input !== 'string' && !isArrayBufferView(input)) {
    throw new ERR_INVALID_ARG_TYPE('input', ['Buffer', 'TypedArray', 'DataView', 'string'], input);
  }
  let outputEncoding: unknown;
  let outputLength: number | undefined;
  if (typeof options === 'string') {
    outputEncoding = options;
  } else if (options !== undefined) {
    validateObject(options, 'options');
    outputLength = options.outputLength;
    outputEncoding = options.outputEncoding;
  }
  outputEncoding ??= 'hex';

  let normalized: unknown = outputEncoding;
  if (normalized !== 'hex') {
    validateString(outputEncoding, 'outputEncoding');
    normalized = normalizeEncoding(outputEncoding);
    if (normalized === undefined) {
      // normalizeEncoding() does not know 'buffer'.
      if (StringPrototypeToLowerCase(outputEncoding as string) === 'buffer') {
        normalized = 'buffer';
      } else {
        throw new ERR_INVALID_ARG_VALUE('outputEncoding', outputEncoding);
      }
    }
  }

  if (outputLength !== undefined) {
    validateUint32(outputLength, 'outputLength');
    // Coerce -0 to +0.
    outputLength += 0;
  } else {
    maybeEmitDeprecationWarning(algorithm);
  }

  const data = typeof input === 'string'
    ? Buffer.from(input)
    : new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
  const { 0: ok, 2: bytes } = hostHash(algorithm, data, outputLength ?? -1);
  if (!ok) throw new Error(`Digest method ${algorithm} is not supported`);
  // The host gives a hash that is not an XOF its own length, whatever was asked.
  if (outputLength !== undefined && !isXof(algorithm) && outputLength !== bytes.length) {
    throw new Error(`Output length ${outputLength} is invalid for ${algorithm}, which does not support XOF`);
  }
  const out = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  return normalized === 'buffer' ? out : out.toString(normalized as string);
}
