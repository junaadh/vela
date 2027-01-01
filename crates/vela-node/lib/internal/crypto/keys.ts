// Ported from Node.js v26.12.1, lib/internal/crypto/keys.js, the `KeyObject` part (MIT: see
// crates/vela-node/LICENSE). The `CryptoKey` part is in cryptokey.ts, and what Node does in
// C++ with a key's bytes is in pkey.ts.

import { Buffer } from 'node:buffer';
import { codes } from 'node:internal/errors';
import { isAnyArrayBuffer, isArrayBufferView, setCryptoKeys } from 'node:internal/util/types';
import { getDeprecationWarningEmitter } from 'node:internal/util';
import { isURL } from 'node:internal/url';
import { addHostClass, addHostClone } from 'node:internal/uncloneable';
import { validateObject, validateOneOf, validateString } from 'node:internal/validators';
import { importKeyObject } from 'node:internal/crypto/webcrypto';
import {
  CryptoKey, isCryptoKey, keyAlgorithm, keyExtractable, kKeyUsages, keyType, keyUsages, rawKey,
} from 'node:internal/crypto/cryptokey';
import {
  exportJwk, exportPrivate, exportPublic, exportRawPrivate, exportRawPublic, fromJwk, fromRaw,
  incompatible, keyDetails, KeyObjectHandle, parsePrivate, parsePublic,
} from 'node:internal/crypto/pkey';
import type { Jwk, KeyEncodingType, KeyFormat, KeyType } from 'node:internal/crypto/pkey';
import type { KeyUsage } from 'node:internal/crypto/cryptokey';

const {
  ArrayPrototypeIncludes,
  ObjectDefineProperty,
  SymbolToStringTag,
  Uint8Array,
} = primordials;

const {
  ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS,
  ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_THIS,
} = codes;

const emitDEP0203 = getDeprecationWarningEmitter(
  'DEP0203',
  'Passing a CryptoKey to node:crypto functions is deprecated.',
  undefined,
);
const maybeEmitDEP0204 = getDeprecationWarningEmitter(
  'DEP0204',
  'Passing a non-extractable CryptoKey to KeyObject.from() is deprecated.',
  undefined,
  false,
  (key: unknown) => !keyExtractable(key as CryptoKey),
);

export const kConsumePublic = 0;
export const kConsumePrivate = 1;
export const kCreatePublic = 2;
export const kCreatePrivate = 3;
type Context = 0 | 1 | 2 | 3;

export let isKeyObject: (key: unknown) => key is KeyObject;
export let getKeyObjectHandle: (key: KeyObject) => KeyObjectHandle;

export class KeyObject {
  #handle: KeyObjectHandle;

  static {
    isKeyObject = (key): key is KeyObject => key !== null && typeof key === 'object' && #handle in key;
    getKeyObjectHandle = (key) => {
      if (!isKeyObject(key)) throw new ERR_INVALID_THIS('KeyObject');
      return key.#handle;
    };
  }

  constructor(type: KeyType, handle: KeyObjectHandle) {
    if (type !== 'secret' && type !== 'public' && type !== 'private') throw new ERR_INVALID_ARG_VALUE('type', type);
    if (typeof handle !== 'object' || !(handle instanceof KeyObjectHandle)) {
      throw new ERR_INVALID_ARG_TYPE('handle', 'object', handle);
    }
    this.#handle = handle;
  }

  get type(): KeyType {
    return getKeyObjectHandle(this).type;
  }

  toCryptoKey(algorithm: unknown, extractable: unknown, keyUsages: readonly KeyUsage[]): CryptoKey {
    const handle = getKeyObjectHandle(this);
    return importKeyObject(handle.type, handle.data, algorithm, extractable, keyUsages);
  }

  static from(key: unknown): KeyObject {
    if (!isCryptoKey(key)) throw new ERR_INVALID_ARG_TYPE('key', 'CryptoKey', key);
    maybeEmitDEP0204(key);
    const handle = cryptoKeyHandle(key);
    switch (handle.type) {
      case 'secret': return new SecretKeyObject(handle);
      case 'public': return new PublicKeyObject(handle);
      default: return new PrivateKeyObject(handle);
    }
  }

  equals(otherKeyObject: unknown): boolean {
    if (!isKeyObject(otherKeyObject)) {
      throw new ERR_INVALID_ARG_TYPE('otherKeyObject', 'KeyObject', otherKeyObject);
    }
    return getKeyObjectHandle(this).equals(getKeyObjectHandle(otherKeyObject));
  }
}

/** What a `KeyObjectHandle` holds, which a message to a worker has as a plain object. */
export type KeyParts = Pick<KeyObjectHandle, 'type' | 'data' | 'spki' | 'kind' | 'pss' | 'explicit'>;

/** A key with its own copy of `parts`. */
export function keyObjectOf({ type, data, spki, kind, pss, explicit }: KeyParts): KeyObject {
  const copy = new Uint8Array(data);
  const handle = new KeyObjectHandle(type, copy, type === 'public' ? copy : spki && new Uint8Array(spki), kind, pss, explicit);
  if (type === 'secret') return new SecretKeyObject(handle);
  return type === 'public' ? new PublicKeyObject(handle) : new PrivateKeyObject(handle);
}

ObjectDefineProperty(KeyObject.prototype, SymbolToStringTag, {
  __proto__: null,
  configurable: true,
  value: 'KeyObject',
});
// `v8.serialize` refuses one, rather than write it as a plain object.
addHostClass(KeyObject);
addHostClone((value) => isKeyObject(value) ? keyObjectOf(getKeyObjectHandle(value)) : undefined);

type ExportOptions = {
  format?: string;
  type?: string;
  cipher?: unknown;
  passphrase?: unknown;
  encoding?: string;
};

export class SecretKeyObject extends KeyObject {
  constructor(handle: KeyObjectHandle) {
    super('secret', handle);
  }

  get symmetricKeySize(): number {
    const handle = getKeyObjectHandle(this);
    if (handle.type !== 'secret') throw new ERR_INVALID_THIS('SecretKeyObject');
    return handle.data.length;
  }

  export(options?: ExportOptions): Buffer | Jwk {
    const handle = getKeyObjectHandle(this);
    if (options !== undefined) {
      validateObject(options, 'options');
      validateOneOf(options.format, 'options.format', [undefined, 'buffer', 'jwk']);
      if (options.format === 'jwk') return exportJwk(handle);
    }
    const out = Buffer.allocUnsafeSlow(handle.data.length);
    out.set(handle.data);
    return out;
  }
}

function asymmetricHandle(key: KeyObject): KeyObjectHandle {
  const handle = getKeyObjectHandle(key);
  if (handle.type === 'secret') throw new ERR_INVALID_THIS('AsymmetricKeyObject');
  return handle;
}

class AsymmetricKeyObject extends KeyObject {
  get asymmetricKeyType(): string | undefined {
    return asymmetricHandle(this).kind;
  }

  get asymmetricKeyDetails(): { [name: string]: unknown } {
    return keyDetails(asymmetricHandle(this));
  }
}

export class PublicKeyObject extends AsymmetricKeyObject {
  constructor(handle: KeyObjectHandle) {
    super('public', handle);
  }

  export(options?: ExportOptions): Buffer | string | Jwk {
    const handle = asymmetricHandle(this);
    switch (options?.format) {
      case 'jwk': return exportJwk(handle);
      case 'raw-public': {
        if (handle.kind !== 'ec') return exportRawPublic(handle);
        const { type = 'uncompressed' } = options;
        validateOneOf(type, 'options.type', ['compressed', 'uncompressed']);
        return exportRawPublic(handle, type as 'compressed' | 'uncompressed');
      }
      default: {
        const { format, type } = parsePublicKeyEncoding(options, handle.kind);
        if (format !== 'pem' && format !== 'der') throw incompatible();
        return exportPublic(handle, format, type as KeyEncodingType);
      }
    }
  }
}

export class PrivateKeyObject extends AsymmetricKeyObject {
  constructor(handle: KeyObjectHandle) {
    super('private', handle);
  }

  export(options?: ExportOptions): Buffer | string | Jwk {
    const handle = asymmetricHandle(this);
    if (options?.passphrase !== undefined && options.format !== 'pem' && options.format !== 'der') {
      throw new ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS(options.format, 'does not support encryption');
    }
    switch (options?.format) {
      case 'jwk': return exportJwk(handle);
      case 'raw-private': return exportRawPrivate(handle);
      case 'raw-seed': throw incompatible();
      default: {
        const { format, type, cipher, passphrase } = parsePrivateKeyEncoding(options, handle.kind);
        if (format !== 'pem' && format !== 'der') throw incompatible();
        return exportPrivate(handle, format, type as KeyEncodingType, cipher as string | null | undefined,
          passphrase as Uint8Array | undefined);
      }
    }
  }
}

function option(name: string, prefix: string | undefined): string {
  return prefix === undefined ? `options.${name}` : `${prefix}.${name}`;
}

function parseKeyFormat(format: unknown, defaultFormat: KeyFormat | undefined, objName?: string): KeyFormat {
  if (format === undefined && defaultFormat !== undefined) return defaultFormat;
  switch (format) {
    case 'pem':
    case 'der':
    case 'jwk':
    case 'raw-public':
    case 'raw-private':
    case 'raw-seed': return format;
    default: throw new ERR_INVALID_ARG_VALUE(option('format', objName), format);
  }
}

function parseKeyType(type: unknown, required: boolean, keyKind: string | undefined, isPublic: boolean | undefined,
  objName?: string): KeyEncodingType | undefined {
  if (type === undefined && !required) return undefined;
  if (type === 'pkcs1') {
    if (keyKind !== undefined && keyKind !== 'rsa') {
      throw new ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS(type, 'can only be used for RSA keys');
    }
    return type;
  }
  if (type === 'spki' && isPublic !== false) return type;
  if (type === 'pkcs8' && isPublic !== true) return type;
  if (type === 'sec1' && isPublic !== true) {
    if (keyKind !== undefined && keyKind !== 'ec') {
      throw new ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS(type, 'can only be used for EC keys');
    }
    return type;
  }
  throw new ERR_INVALID_ARG_VALUE(option('type', objName), type);
}

export type KeyEncoding = {
  format: KeyFormat;
  /** The structure, or for "raw-public" the form of the point. */
  type?: KeyEncodingType | 'compressed' | 'uncompressed';
  cipher?: unknown;
  passphrase?: unknown;
};

function parseKeyFormatAndType(enc: ExportOptions, keyKind: string | undefined, isPublic: boolean | undefined,
  objName?: string): KeyEncoding {
  const { format: formatStr, type: typeStr } = enc;
  const isInput = keyKind === undefined;
  const format = parseKeyFormat(formatStr, isInput ? 'pem' : undefined, objName);
  if (format === 'raw-public') {
    if (isPublic === false) throw new ERR_INVALID_ARG_VALUE(option('format', objName), 'raw-public');
    if (typeStr !== undefined && typeStr !== 'uncompressed' && typeStr !== 'compressed') {
      throw new ERR_INVALID_ARG_VALUE(option('type', objName), typeStr);
    }
    return { format, type: typeStr ?? 'uncompressed' };
  }
  if (format === 'raw-private' || format === 'raw-seed') {
    if (isPublic === true) throw new ERR_INVALID_ARG_VALUE(option('format', objName), format);
    if (typeStr !== undefined) throw new ERR_INVALID_ARG_VALUE(option('type', objName), typeStr);
    return { format };
  }
  const isRequired = (!isInput || format === 'der') && format !== 'jwk';
  return { format, type: parseKeyType(typeStr, isRequired, keyKind, isPublic, objName) };
}

function isStringOrBuffer(value: unknown): boolean {
  return typeof value === 'string' || isArrayBufferView(value) || isAnyArrayBuffer(value);
}

function bytesOf(value: unknown, encoding?: string): Uint8Array {
  if (typeof value === 'string') return Buffer.from(value, encoding === 'buffer' ? 'utf8' : encoding);
  if (isArrayBufferView(value)) return new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
  return new Uint8Array(value as ArrayBuffer);
}

export function parseKeyEncoding(enc: unknown, keyKind: string | undefined, isPublic: boolean | undefined,
  objName?: string): KeyEncoding {
  validateObject(enc, 'options');
  const options = enc as ExportOptions;
  const isInput = keyKind === undefined;
  const { format, type } = parseKeyFormatAndType(options, keyKind, isPublic, objName);
  let cipher: unknown;
  let passphrase: unknown;
  let encoding: string | undefined;
  if (isPublic !== true) {
    ({ cipher, passphrase, encoding } = options);
    if (format === 'raw-private' || format === 'raw-seed') {
      if (cipher != null || passphrase !== undefined) {
        throw new ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS('raw format', 'does not support encryption');
      }
      return { format, type };
    }
    if (!isInput) {
      if (cipher != null) {
        if (typeof cipher !== 'string') throw new ERR_INVALID_ARG_VALUE(option('cipher', objName), cipher);
        if (format === 'der' && (type === 'pkcs1' || type === 'sec1')) {
          throw new ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS(type, 'does not support encryption');
        }
      } else if (passphrase !== undefined) {
        throw new ERR_INVALID_ARG_VALUE(option('cipher', objName), cipher, 'is required when a passphrase is specified');
      }
    }
    if ((isInput && passphrase !== undefined && !isStringOrBuffer(passphrase)) ||
        (!isInput && cipher != null && !isStringOrBuffer(passphrase))) {
      throw new ERR_INVALID_ARG_VALUE(option('passphrase', objName), passphrase);
    }
  }
  if (passphrase !== undefined && passphrase !== null) passphrase = bytesOf(passphrase, encoding);
  return { format, type, cipher, passphrase };
}

export function parsePublicKeyEncoding(enc: unknown, keyKind: string | undefined, objName?: string): KeyEncoding {
  return parseKeyEncoding(enc, keyKind, keyKind ? true : undefined, objName);
}

export function parsePrivateKeyEncoding(enc: unknown, keyKind: string | undefined, objName?: string): KeyEncoding {
  return parseKeyEncoding(enc, keyKind, false, objName);
}

function validateAsymmetricKeyType(type: KeyType, ctx: Context, key: unknown): void {
  if (ctx === kCreatePrivate) {
    throw new ERR_INVALID_ARG_TYPE('key', getKeyTypes(false, true), key);
  }
  if (type !== 'private') {
    if (ctx === kConsumePrivate || ctx === kCreatePublic) {
      throw new ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE(type, 'private');
    }
    if (type !== 'public') throw new ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE(type, 'private or public');
  }
}

const kKeyTypesBufferOnly = ['ArrayBuffer', 'Buffer', 'TypedArray', 'DataView'];

function getKeyTypes(allowKeyObject: boolean, allowURL = false): string[] {
  const types = ['ArrayBuffer', 'Buffer', 'TypedArray', 'DataView', 'string'];
  if (allowKeyObject) types.push('KeyObject', 'CryptoKey');
  if (allowURL) types.push('URL');
  return types;
}

function cryptoKeyHandle(key: CryptoKey): KeyObjectHandle {
  const raw = new Uint8Array(rawKey(key));
  switch (keyType(key)) {
    case 'secret': return new KeyObjectHandle('secret', raw, null);
    case 'public': return parsePublic({ data: raw, format: 'der', type: 'spki' });
    default: return parsePrivate({ data: raw, format: 'der', type: 'pkcs8' });
  }
}

export type PreparedKey = {
  data: unknown;
  format?: KeyFormat;
  type?: string;
  cipher?: unknown;
  passphrase?: unknown;
  namedCurve?: string | null;
};

type KeyOptions = {
  key?: unknown;
  format?: string;
  type?: string;
  passphrase?: unknown;
  encoding?: string;
  asymmetricKeyType?: unknown;
  namedCurve?: unknown;
  properties?: unknown;
};

// A `file:` URL names a private key, which OpenSSL's store reads; no other store is here.
function prepareFileKey(url: URL, passphrase?: unknown, encoding?: string): PreparedKey {
  if (passphrase !== undefined && !isStringOrBuffer(passphrase)) {
    throw new ERR_INVALID_ARG_VALUE('key.passphrase', passphrase);
  }
  const fs = require('node:fs') as { readFileSync(path: URL): Uint8Array };
  return {
    format: 'pem',
    data: fs.readFileSync(url),
    passphrase: passphrase === undefined ? undefined : bytesOf(passphrase, encoding),
  };
}

export function prepareAsymmetricKey(key: unknown, ctx: Context, name = 'key'): PreparedKey {
  if (typeof key === 'string') return { format: 'pem', data: Buffer.from(key) };
  if (isArrayBufferView(key)) return { format: 'pem', data: key };
  const isPrivateKeyInput = ctx === kConsumePrivate || ctx === kCreatePrivate;
  if (isKeyObject(key)) {
    const handle = getKeyObjectHandle(key);
    validateAsymmetricKeyType(handle.type, ctx, key);
    return { data: handle };
  }
  if (isCryptoKey(key)) {
    emitDEP0203();
    validateAsymmetricKeyType(keyType(key), ctx, key);
    return { data: cryptoKeyHandle(key) };
  }
  if (isPrivateKeyInput && isURL(key)) return prepareFileKey(key as URL);
  if (isAnyArrayBuffer(key)) return { format: 'pem', data: key };
  if (key !== null && typeof key === 'object') {
    return prepareAsymmetricKeyOptions(key as KeyOptions, ctx, name, isPrivateKeyInput);
  }
  throw new ERR_INVALID_ARG_TYPE(name, getKeyTypes(ctx !== kCreatePrivate, isPrivateKeyInput), key);
}

function prepareAsymmetricKeyOptions(key: KeyOptions, ctx: Context, name: string,
  isPrivateKeyInput: boolean): PreparedKey {
  const { key: data, encoding, format, properties } = key;
  let isData = typeof data === 'string' || isArrayBufferView(data);
  if (!isData && isKeyObject(data)) {
    const handle = getKeyObjectHandle(data);
    validateAsymmetricKeyType(handle.type, ctx, data);
    return { data: handle };
  }
  if (!isData && isCryptoKey(data)) {
    emitDEP0203();
    validateAsymmetricKeyType(keyType(data), ctx, data);
    return { data: cryptoKeyHandle(data) };
  }
  isData ||= isAnyArrayBuffer(data);
  if (properties !== undefined) validateString(properties, `${name}.properties`);
  if (!isData && isPrivateKeyInput && isURL(data)) return prepareFileKey(data as URL, key.passphrase, encoding);
  if (format === 'jwk') {
    validateObject(data, `${name}.key`);
    return { data, format };
  }
  if (format === 'raw-public' || format === 'raw-private' || format === 'raw-seed') {
    if (isPrivateKeyInput && format === 'raw-public') {
      throw new ERR_INVALID_ARG_VALUE(`${name}.format`, format);
    }
    if (!isData || typeof data === 'string') {
      throw new ERR_INVALID_ARG_TYPE(`${name}.key`, kKeyTypesBufferOnly, data);
    }
    validateString(key.asymmetricKeyType, `${name}.asymmetricKeyType`);
    if (key.asymmetricKeyType === 'ec') validateString(key.namedCurve, `${name}.namedCurve`);
    return {
      data,
      format,
      type: key.asymmetricKeyType as string,
      namedCurve: (key.namedCurve ?? null) as string | null,
    };
  }
  if (!isData) {
    throw new ERR_INVALID_ARG_TYPE(`${name}.key`, getKeyTypes(ctx !== kCreatePrivate, isPrivateKeyInput), data);
  }
  const keyData = typeof data === 'string' ? bytesOf(data, encoding) : data;
  const parsed = parseKeyEncoding(key, undefined, isPrivateKeyInput ? false : undefined, name);
  return {
    data: keyData,
    format: parsed.format,
    type: parsed.type,
    cipher: parsed.cipher,
    passphrase: parsed.passphrase,
  };
}

/** The key that `key`, in any of the forms `node:crypto` takes, stands for in `ctx`. */
export function readKey(key: unknown, ctx: Context, name?: string): KeyObjectHandle {
  const prepared = prepareAsymmetricKey(key, ctx, name);
  const wantsPrivate = ctx === kConsumePrivate || ctx === kCreatePrivate;
  const { data, format } = prepared;
  if (data instanceof KeyObjectHandle) return wantsPrivate ? data : data.publicHandle();
  if (format === 'jwk') return fromJwk(data as Jwk, wantsPrivate ? 'private' : 'public');
  if (format === 'raw-public' || format === 'raw-private' || format === 'raw-seed') {
    const handle = fromRaw(format, bytesOf(data), prepared.type as string, prepared.namedCurve ?? null);
    return wantsPrivate ? handle : handle.publicHandle();
  }
  const input = {
    data: bytesOf(data),
    format: format as 'pem' | 'der',
    type: prepared.type as KeyEncodingType | undefined,
    passphrase: prepared.passphrase as Uint8Array | undefined,
  };
  return wantsPrivate ? parsePrivate(input) : parsePublic(input);
}

export function preparePrivateKey(key: unknown, name?: string): PreparedKey {
  return prepareAsymmetricKey(key, kConsumePrivate, name);
}

export function preparePublicOrPrivateKey(key: unknown, name?: string): PreparedKey {
  return prepareAsymmetricKey(key, kConsumePublic, name);
}

export function prepareSecretKey(key: unknown, encoding?: string, bufferOnly = false): unknown {
  if (!bufferOnly) {
    if (isKeyObject(key)) {
      const handle = getKeyObjectHandle(key);
      if (handle.type !== 'secret') throw new ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE(handle.type, 'secret');
      return handle;
    }
    if (isCryptoKey(key)) {
      emitDEP0203();
      if (keyType(key) !== 'secret') throw new ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE(keyType(key), 'secret');
      return cryptoKeyHandle(key);
    }
  }
  if (typeof key !== 'string' && !isArrayBufferView(key) && !isAnyArrayBuffer(key)) {
    throw new ERR_INVALID_ARG_TYPE('key', bufferOnly ? kKeyTypesBufferOnly : getKeyTypes(true), key);
  }
  return typeof key === 'string' ? Buffer.from(key, encoding) : key;
}

export function createSecretKey(key: unknown, encoding?: string): SecretKeyObject {
  const data = prepareSecretKey(key, encoding, true);
  return new SecretKeyObject(new KeyObjectHandle('secret', new Uint8Array(bytesOf(data)), null));
}

export function createPublicKey(key: unknown): PublicKeyObject {
  return new PublicKeyObject(readKey(key, kCreatePublic));
}

export function createPrivateKey(key: unknown): PrivateKeyObject {
  return new PrivateKeyObject(readKey(key, kCreatePrivate));
}

export function getKeyObjectType(key: KeyObject): KeyType {
  return getKeyObjectHandle(key).type;
}

// What `util.isDeepStrictEqual` reads of a `CryptoKey`.
export const getCryptoKeyHandle = (key: CryptoKey): KeyObjectHandle => cryptoKeyHandle(key);
export const getCryptoKeyType = (key: CryptoKey): KeyType => keyType(key);
export const getCryptoKeyExtractable = (key: CryptoKey): boolean => keyExtractable(key);
export const getCryptoKeyAlgorithm = (key: CryptoKey): unknown => keyAlgorithm(key);
export function getCryptoKeyUsagesMask(key: CryptoKey): number {
  const usages = keyUsages(key);
  let mask = 0;
  for (let i = 0; i < kKeyUsages.length; i++) {
    if (ArrayPrototypeIncludes(usages, kKeyUsages[i])) mask |= 1 << i;
  }
  return mask;
}
// Only a hybrid KEM's key has these, and there are none here.
export const getCryptoKeySecondaryHandle = (_key: CryptoKey): KeyObjectHandle | undefined => undefined;
export const getCryptoKeySeedData = (_key: CryptoKey): Uint8Array | undefined => undefined;

export { CryptoKey, isCryptoKey };

/** What tells keys from other values, and compares them: `internal/util/types` and `comparisons` ask it. */
setCryptoKeys({
  isKeyObject,
  isCryptoKey,
  getKeyObjectHandle,
  getKeyObjectType,
  getCryptoKeyHandle,
  getCryptoKeyType,
  getCryptoKeyExtractable,
  getCryptoKeyAlgorithm,
  getCryptoKeyUsagesMask,
  getCryptoKeySecondaryHandle,
  getCryptoKeySeedData,
});

export default {
  KeyObject,
  SecretKeyObject,
  PublicKeyObject,
  PrivateKeyObject,
  CryptoKey,
  createSecretKey,
  createPublicKey,
  createPrivateKey,
  parseKeyEncoding,
  parsePublicKeyEncoding,
  parsePrivateKeyEncoding,
  prepareAsymmetricKey,
  preparePrivateKey,
  preparePublicOrPrivateKey,
  prepareSecretKey,
  kConsumePublic,
  kConsumePrivate,
  kCreatePublic,
  kCreatePrivate,
  isKeyObject,
  isCryptoKey,
  getKeyObjectHandle,
  getKeyObjectType,
  getCryptoKeyHandle,
  getCryptoKeyType,
  getCryptoKeyExtractable,
  getCryptoKeyAlgorithm,
  getCryptoKeyUsagesMask,
  getCryptoKeySecondaryHandle,
  getCryptoKeySeedData,
};