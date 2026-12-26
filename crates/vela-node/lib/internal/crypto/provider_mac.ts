// Ported from Node.js v26.12.1, lib/internal/crypto/provider_mac.js (MIT: see crates/vela-node/LICENSE).
// OpenSSL's MACs, which the handle there is, are here over the host's HMAC, KMAC, Poly1305,
// SipHash, BLAKE2 and AES.

import { Buffer } from 'node:buffer';
import { blake2Mac, hmacNew, kmac as hostKmac, poly1305, sipHash } from 'vela:node/crypto';
import { HashHandle } from 'node:internal/crypto/hash';
import { codes } from 'node:internal/errors';
import { validateEncoding, validateObject, validateString, validateUint32 } from 'node:internal/validators';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';
import { normalizeEncoding } from 'node:internal/util';
import LazyTransform from 'node:internal/streams/lazy_transform';
import type { LazyTransform as LazyTransformInstance } from 'node:internal/streams/lazy_transform';
import type { TransformCallback, TransformOptions } from 'node:internal/streams/transform';
import { getKeyObjectHandle, isKeyObject } from 'node:internal/crypto/keys';
import { codedError, opensslError } from 'node:internal/crypto/pkey';

const {
  ArrayPrototypeIncludes,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  FunctionPrototypeCall,
  ObjectSetPrototypeOf,
  SafeMap,
  StringPrototypeEndsWith,
  StringPrototypeIncludes,
  StringPrototypeStartsWith,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  Symbol,
  ArrayBufferIsView,
  Error,
  TypeError,
  Uint8Array,
} = primordials;

const { ERR_CRYPTO_INVALID_MAC, ERR_CRYPTO_MAC_FINALIZED, ERR_INVALID_ARG_TYPE, ERR_INVALID_ARG_VALUE } = codes;

type Kind = 'blake2bmac' | 'blake2smac' | 'hmac' | 'cmac' | 'gmac' | 'kmac128' | 'kmac256' | 'poly1305' | 'siphash';
type Option = 'digest' | 'cipher' | 'iv' | 'customization' | 'salt' | 'outputLength';

const kKinds = new SafeMap<string, Kind>([
  ['blake2bmac', 'blake2bmac'], ['blake2smac', 'blake2smac'], ['cmac', 'cmac'], ['gmac', 'gmac'], ['hmac', 'hmac'],
  ['kmac-128', 'kmac128'], ['kmac-256', 'kmac256'], ['kmac128', 'kmac128'], ['kmac256', 'kmac256'],
  ['poly1305', 'poly1305'], ['siphash', 'siphash'],
]);

export function getMacs(): string[] {
  return ['blake2bmac', 'blake2smac', 'cmac', 'gmac', 'hmac', 'kmac-128', 'kmac-256', 'kmac128', 'kmac256', 'poly1305', 'siphash'];
}

const kOptions: Record<Kind, readonly Option[]> = {
  blake2bmac: ['customization', 'salt', 'outputLength'],
  blake2smac: ['customization', 'salt', 'outputLength'],
  hmac: ['digest'],
  cmac: ['cipher'],
  gmac: ['cipher', 'iv'],
  kmac128: ['customization', 'outputLength'],
  kmac256: ['customization', 'outputLength'],
  poly1305: [],
  siphash: ['outputLength'],
};

type Options = {
  digest?: string;
  cipher?: string;
  iv?: Uint8Array;
  customization?: Uint8Array;
  salt?: Uint8Array;
  outputLength?: number;
};

/** What the MAC of the whole message is. */
type Compute = (data: Uint8Array) => Buffer;

type Cipher = {
  update(data: Uint8Array): Buffer;
  final(): Buffer;
  setAutoPadding(padding: boolean): void;
  setAAD(data: Uint8Array): void;
  getAuthTag(): Buffer;
};

function createCipheriv(name: string, key: Uint8Array, iv: Uint8Array): Cipher {
  const core = require('node:internal/crypto/core') as {
    createCipheriv(name: string, key: Uint8Array, iv: Uint8Array): Cipher;
  };
  return core.createCipheriv(name, key, iv);
}

const failedToInitialize = () => codedError(Error, 'ERR_CRYPTO_OPERATION_FAILED', 'Failed to initialize MAC');
const invalidKeyLength = () => opensslError('1C800069', 'Provider routines', 'invalid key length',
  'ERR_OSSL_INVALID_KEY_LENGTH');
const invalidCustomLength = () => opensslError('1C80006F', 'Provider routines', 'invalid custom length',
  'ERR_OSSL_INVALID_CUSTOM_LENGTH');
const unsupported = () => opensslError('0308010C', 'digital envelope routines', 'unsupported',
  'ERR_OSSL_EVP_UNSUPPORTED');

function invalidOption(message: string): Error {
  return codedError(TypeError as ErrorConstructor, 'ERR_INVALID_ARG_VALUE', message);
}

/** The AES key bytes of the cipher that CMAC (`cbc`) or GMAC (`gcm`) was given. */
function aesCipher(name: string, mode: '-cbc' | '-gcm', key: Uint8Array): string {
  const lower = StringPrototypeToLowerCase(name);
  if (!StringPrototypeStartsWith(lower, 'aes-')) throw unsupported();
  if (!StringPrototypeEndsWith(lower, mode)) {
    throw opensslError('1C80007D', 'Provider routines', 'invalid mode', 'ERR_OSSL_INVALID_MODE');
  }
  const size = lower === `aes-128${mode}` ? 16 : lower === `aes-192${mode}` ? 24 : lower === `aes-256${mode}` ? 32 : 0;
  if (size === 0) throw unsupported();
  if (key.length !== size) {
    throw mode === '-gcm' ? invalidKeyLength()
      : opensslError('03000082', 'digital envelope routines', 'invalid key length', 'ERR_OSSL_EVP_INVALID_KEY_LENGTH');
  }
  return lower;
}

/** A subkey of CMAC: `block` doubled in GF(2^128). */
function double(block: Uint8Array): Buffer {
  const out = Buffer.alloc(16);
  for (let i = 0; i < 16; i++) out[i] = (block[i] << 1) | (i < 15 ? block[i + 1] >> 7 : 0);
  if (block[0] & 0x80) out[15] ^= 0x87;
  return out;
}

// SP 800-38B: CBC-MAC with the last block mixed with a subkey.
function cmac(name: string, key: Uint8Array, data: Uint8Array): Buffer {
  const encrypt = (input: Uint8Array) => {
    const cipher = createCipheriv(name, key, Buffer.alloc(16));
    cipher.setAutoPadding(false);
    return Buffer.concat([cipher.update(input), cipher.final()]);
  };
  const complete = data.length > 0 && data.length % 16 === 0;
  const length = complete ? data.length : data.length - (data.length % 16) + 16;
  const message = Buffer.alloc(length);
  message.set(data);
  let subkey = double(encrypt(Buffer.alloc(16)));
  if (!complete) {
    message[data.length] = 0x80;
    subkey = double(subkey);
  }
  for (let i = 0; i < 16; i++) message[length - 16 + i] ^= subkey[i];
  return Buffer.from(encrypt(message).subarray(length - 16));
}

/** Checks the options of the MAC and its key, and gives what computes it. */
function prepare(algorithm: string, kind: Kind, key: Uint8Array, options: Options): Compute | HashHandle {
  const { digest, cipher, iv, customization, salt, outputLength } = options;
  const upper = StringPrototypeToUpperCase(algorithm);
  if (kind === 'hmac' && digest === undefined) {
    throw invalidOption("The property 'options.digest' is required for HMAC");
  }
  if ((kind === 'cmac' || kind === 'gmac') && cipher === undefined) {
    throw invalidOption(`The property 'options.cipher' is required for ${upper}`);
  }
  if (kind === 'gmac' && (iv === undefined || iv.byteLength === 0)) {
    throw invalidOption("The property 'options.iv' must be non-empty for GMAC");
  }
  const names: Option[] = ['digest', 'cipher', 'iv', 'customization', 'salt', 'outputLength'];
  for (let i = 0; i < names.length; i++) {
    if (options[names[i]] !== undefined && !ArrayPrototypeIncludes(kOptions[kind], names[i])) {
      throw invalidOption(`The property 'options.${names[i]}' is not supported by MAC ${algorithm}`);
    }
  }
  switch (kind) {
    case 'blake2bmac':
    case 'blake2smac': {
      // Bytes of the key and the tag, and of the salt and the customization.
      const wide = kind === 'blake2bmac';
      const limit = wide ? 64 : 32;
      if (key.length === 0 || key.length > limit) throw invalidKeyLength();
      const salted = salt === undefined ? new Uint8Array(0) : bytes(salt);
      if (salted.length > limit / 4) {
        throw opensslError('1C800070', 'Provider routines', 'invalid salt length', 'ERR_OSSL_INVALID_SALT_LENGTH');
      }
      const custom = customization === undefined ? new Uint8Array(0) : bytes(customization);
      if (custom.length > limit / 4) throw invalidCustomLength();
      const size = outputLength ?? limit;
      if (size === 0 || size > limit) {
        throw opensslError('1C800071', 'Provider routines', 'not xof or invalid length',
          'ERR_OSSL_NOT_XOF_OR_INVALID_LENGTH');
      }
      return (data) => Buffer.from(blake2Mac(wide, key, data, salted, custom, size));
    }
    case 'hmac': {
      const name = digest as string;
      if (StringPrototypeIncludes(StringPrototypeToLowerCase(name), 'shake')) throw failedToInitialize();
      const id = hmacNew(name, key);
      if (id === 0) throw unsupported();
      return new HashHandle(id);
    }
    case 'cmac': {
      const name = aesCipher(cipher as string, '-cbc', key);
      return (data) => cmac(name, key, data);
    }
    case 'gmac': {
      const name = aesCipher(cipher as string, '-gcm', key);
      const nonce = bytes(iv as Uint8Array);
      return (data) => {
        const gcm = createCipheriv(name, key, nonce);
        gcm.setAAD(data);
        gcm.final();
        return gcm.getAuthTag();
      };
    }
    case 'kmac128':
    case 'kmac256': {
      if (key.length < 4 || key.length > 512) throw invalidKeyLength();
      const custom = customization === undefined ? new Uint8Array(0) : bytes(customization);
      if (custom.length > 512) throw invalidCustomLength();
      const size = outputLength ?? (kind === 'kmac128' ? 32 : 64);
      if (size > 0xffffff / 8) {
        throw opensslError('1C8000D9', 'Provider routines', 'invalid output length', 'ERR_OSSL_INVALID_OUTPUT_LENGTH');
      }
      const strength = kind === 'kmac128' ? 128 : 256;
      return (data) => Buffer.from(hostKmac(strength, key, data, custom, size * 8));
    }
    case 'poly1305':
      if (key.length !== 32) throw invalidKeyLength();
      return (data) => Buffer.from(poly1305(key, data));
    case 'siphash': {
      const size = outputLength || 16;
      if (key.length !== 16 || (size !== 8 && size !== 16)) throw failedToInitialize();
      return (data) => Buffer.from(sipHash(key, data, size));
    }
  }
}

function bytes(value: ArrayBuffer | ArrayBufferView): Uint8Array {
  return ArrayBufferIsView(value) ? new Uint8Array(value.buffer, value.byteOffset, value.byteLength)
    : new Uint8Array(value);
}

declare const kStateKey: unique symbol;
const kState: typeof kStateKey = Symbol('kState') as typeof kStateKey;

// An HMAC takes its message as it comes; the other MACs are computed over all of it.
type State = { compute: Compute | HashHandle; chunks: Uint8Array[]; finalized: boolean };

export interface MacInstance extends LazyTransformInstance {
  [kState]: State;
  update(data: string | ArrayBufferView, inputEncoding?: string): this;
  final(outputEncoding?: string): Buffer | string;
}

interface MacConstructor {
  new (algorithm: unknown, key: unknown, options?: TransformOptions): MacInstance;
  (this: MacInstance | void, algorithm: unknown, key: unknown, options?: TransformOptions): MacInstance;
  prototype: MacInstance;
}

function validateName(value: unknown, name: string): string {
  validateString(value, name);
  const text = value as string;
  if (text.length === 0 || StringPrototypeIncludes(text, '\0')) {
    throw new ERR_INVALID_ARG_VALUE(name, text, 'must be non-empty and contain no NUL bytes');
  }
  return text;
}

function normalizeBytes(value: unknown, name: string): Uint8Array {
  if (!isArrayBufferView(value) && !isAnyArrayBuffer(value)) {
    throw new ERR_INVALID_ARG_TYPE(name, ['ArrayBuffer', 'Buffer', 'TypedArray', 'DataView'], value);
  }
  return bytes(value as ArrayBuffer | ArrayBufferView);
}

/** A copy of the key's bytes, as the handle keeps its own. */
function normalizeKey(key: unknown): Uint8Array {
  const expected = ['ArrayBuffer', 'Buffer', 'TypedArray', 'DataView', 'KeyObject'];
  if (isKeyObject(key)) {
    const handle = getKeyObjectHandle(key);
    if (handle.type !== 'secret') throw new ERR_INVALID_ARG_TYPE('key', expected, key);
    return handle.data;
  }
  if (!isArrayBufferView(key) && !isAnyArrayBuffer(key)) throw new ERR_INVALID_ARG_TYPE('key', expected, key);
  return Buffer.from(bytes(key as ArrayBuffer | ArrayBufferView));
}

function createHandle(algorithm: unknown, key: unknown, options: unknown): State {
  const name = validateName(algorithm, 'algorithm');
  const read: Options = { __proto__: null } as Options;
  if (options !== undefined) {
    validateObject(options, 'options');
    const given = options as Record<Option, unknown>;
    const digest = given.digest;
    if (digest !== undefined) read.digest = validateName(digest, 'options.digest');
    const cipher = given.cipher;
    if (cipher !== undefined) read.cipher = validateName(cipher, 'options.cipher');
    const iv = given.iv;
    if (iv !== undefined) read.iv = normalizeBytes(iv, 'options.iv');
    const customization = given.customization;
    if (customization !== undefined) read.customization = normalizeBytes(customization, 'options.customization');
    const salt = given.salt;
    if (salt !== undefined) read.salt = normalizeBytes(salt, 'options.salt');
    const outputLength = given.outputLength;
    if (outputLength !== undefined) {
      validateUint32(outputLength, 'options.outputLength');
      read.outputLength = (outputLength as number) + 0;
    }
  }
  const material = normalizeKey(key);
  const kind = kKinds.get(StringPrototypeToLowerCase(name));
  if (kind === undefined) throw new ERR_CRYPTO_INVALID_MAC(name);
  return { compute: prepare(name, kind, material, read), chunks: [], finalized: false };
}

function normalizeOutputEncoding(outputEncoding: unknown): string {
  validateString(outputEncoding, 'outputEncoding');
  if (StringPrototypeToLowerCase(outputEncoding as string) === 'buffer') return 'buffer';
  const normalized = normalizeEncoding(outputEncoding);
  if (normalized === undefined) throw new ERR_INVALID_ARG_VALUE('outputEncoding', outputEncoding);
  return normalized;
}

function updateHandle(mac: MacInstance, data: string | ArrayBufferView, encoding?: string): void {
  const { compute } = mac[kState];
  if (compute instanceof HashHandle) {
    compute.update(data, encoding === 'buffer' ? undefined : encoding);
    return;
  }
  // A string is decoded and bytes are copied: the sender may change them.
  const chunk = typeof data === 'string'
    ? Buffer.from(data, encoding === 'buffer' ? undefined : encoding)
    : Buffer.from(bytes(data));
  ArrayPrototypePush(mac[kState].chunks, chunk);
}

function finalizeHandle(mac: MacInstance, outputEncoding?: string): Buffer | string {
  const state = mac[kState];
  state.finalized = true;
  const chunks = ArrayPrototypeSlice(state.chunks);
  state.chunks = [];
  const out = state.compute instanceof HashHandle
    ? state.compute.digest()
    : state.compute(Buffer.concat(chunks));
  return outputEncoding === undefined ? out : out.toString(outputEncoding);
}

const Mac = function MacImpl(this: MacInstance | void, algorithm: unknown, key: unknown, options?: TransformOptions) {
  if (!new.target) return new Mac(algorithm, key, options);
  const self = this as MacInstance;
  self[kState] = createHandle(algorithm, key, options);
  FunctionPrototypeCall(LazyTransform, self, options);
} as MacConstructor;

ObjectSetPrototypeOf(Mac.prototype, LazyTransform.prototype);
ObjectSetPrototypeOf(Mac, LazyTransform);

Mac.prototype._transform = function _transform(this: MacInstance, chunk: unknown, encoding: string,
  callback: TransformCallback): void {
  if (this[kState].finalized) {
    callback(new ERR_CRYPTO_MAC_FINALIZED());
    return;
  }
  try {
    updateHandle(this, chunk as string | ArrayBufferView, encoding);
  } catch (error) {
    callback(error as Error);
    return;
  }
  callback();
};

Mac.prototype._flush = function _flush(this: MacInstance, callback: TransformCallback): void {
  if (this[kState].finalized) {
    callback(new ERR_CRYPTO_MAC_FINALIZED());
    return;
  }
  try {
    const result = finalizeHandle(this);
    if (result.length !== 0) this.push(result);
  } catch (error) {
    callback(error as Error);
    return;
  }
  callback();
};

Mac.prototype.update = function update(this: MacInstance, data: string | ArrayBufferView, encoding?: string) {
  if (this[kState].finalized) throw new ERR_CRYPTO_MAC_FINALIZED();
  if (typeof data === 'string') {
    if (encoding !== undefined) {
      validateString(encoding, 'inputEncoding');
      const normalized = normalizeEncoding(encoding);
      if (normalized === undefined) throw new ERR_INVALID_ARG_VALUE('inputEncoding', encoding);
      validateEncoding(data, normalized);
      encoding = normalized;
    }
  } else if (!isArrayBufferView(data)) {
    throw new ERR_INVALID_ARG_TYPE('data', ['string', 'Buffer', 'TypedArray', 'DataView'], data);
  } else {
    encoding = undefined;
  }
  updateHandle(this, data, encoding);
  return this;
};

Mac.prototype.final = function final(this: MacInstance, outputEncoding?: unknown) {
  if (this[kState].finalized) throw new ERR_CRYPTO_MAC_FINALIZED();
  if (outputEncoding === undefined) return finalizeHandle(this);
  const encoding = normalizeOutputEncoding(outputEncoding);
  return finalizeHandle(this, encoding === 'buffer' ? undefined : encoding);
};

export function createMac(algorithm: unknown, key: unknown, options?: TransformOptions): MacInstance {
  return new Mac(algorithm, key, options);
}
