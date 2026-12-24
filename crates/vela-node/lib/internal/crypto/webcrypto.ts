// Ported from Node.js v26.12.1, lib/internal/crypto/webcrypto.js (MIT: see crates/vela-node/LICENSE).

import { customInspectSymbol, defineToStringTag, makeEnumerable } from 'node:internal/util';
import { inspect } from 'node:util';
import { codes } from 'node:internal/errors';
import { messaging_copy_symbol } from 'node:internal/per_context/domexception';
import { createEnumConverter, createSequenceConverter } from 'node:internal/webidl';
import { Buffer } from 'node:buffer';
import {
  hash as hostHash,
  hmac as hostHmac,
  randomBytes as hostRandomBytes,
  timingSafeEqual as hostTimingSafeEqual,
  pbkdf2Sync as hostPbkdf2Sync,
  hkdfSync as hostHkdfSync,
  cipherCreate as hostCipherCreate,
  cipherUpdate as hostCipherUpdate,
  cipherFinal as hostCipherFinal,
  cipherSetAAD as hostCipherSetAAD,
  cipherSetAuthTag as hostCipherSetAuthTag,
  cipherGetAuthTag as hostCipherGetAuthTag,
  cipherSetAutoPadding as hostCipherSetAutoPadding,
  keyParsePrivate as hostKeyParsePrivate,
  keyParsePublic as hostKeyParsePublic,
  rsaCrypt as hostRsaCrypt,
  rsaDetails as hostRsaDetails,
  rsaEncode as hostRsaEncode,
  rsaSign as hostRsaSign,
  rsaVerify as hostRsaVerify,
  generateRsaKey as hostGenerateRsaKey,
  generatePrivateKey as hostGeneratePrivateKey,
  keySign as hostKeySign,
  keyVerify as hostKeyVerify,
  ecCurve as hostEcCurve,
  ecSec1 as hostEcSec1,
} from 'vela:node/crypto';

const {
  ArrayIsArray,
  ArrayPrototypeIncludes,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  JSONParse,
  JSONStringify,
  NumberIsFinite,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectFreeze,
  PromiseReject,
  PromiseResolve,
  String,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  Symbol,
  Uint8Array,
} = primordials;
const { ERR_ILLEGAL_CONSTRUCTOR, ERR_INVALID_THIS } = codes;

function domError(message: string, name: string): Error {
  return new DOMException(message, name);
}

function operationFailed(): Error {
  return domError('The operation failed for an operation-specific reason', 'OperationError');
}

function toBytes(data: unknown): Uint8Array {
  if (data instanceof ArrayBuffer || data instanceof SharedArrayBuffer) {
    return new Uint8Array(data);
  }
  if (ArrayBuffer.isView(data)) {
    return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  }
  throw new TypeError('Expected BufferSource');
}

function bytesToArrayBuffer(bytes: Uint8Array): ArrayBuffer {
  if (bytes.byteOffset === 0 && bytes.byteLength === bytes.buffer.byteLength) {
    return bytes.buffer as ArrayBuffer;
  }
  // A copy: `slice` of a Buffer is a view of its pool.
  return new Uint8Array(bytes).buffer as ArrayBuffer;
}

function concatToArrayBuffer(a: Uint8Array, b: Uint8Array): ArrayBuffer {
  const out = new Uint8Array(a.byteLength + b.byteLength);
  out.set(a, 0);
  out.set(b, a.byteLength);
  return out.buffer as ArrayBuffer;
}

function exponentBytes(exponent: string): Uint8Array {
  let value = BigInt(exponent);
  const bytes: number[] = [];
  while (value > 0n) {
    bytes.push(Number(value & 0xffn));
    value >>= 8n;
  }
  bytes.reverse();
  return new Uint8Array(bytes.length === 0 ? [0] : bytes);
}

function rsaOaepCrypt(key: CryptoKey, data: Uint8Array, encrypt: boolean): ArrayBuffer {
  if (StringPrototypeToUpperCase(String(keyAlgorithm(key).name)) !== 'RSA-OAEP') {
    throw domError('Key algorithm mismatch', 'InvalidAccessError');
  }
  if (encrypt && keyType(key) !== 'public') {
    throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
  }
  if (!encrypt && keyType(key) !== 'private') {
    throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
  }
  const hash = normalizeHashName(keyAlgorithm(key).hash);
  const [ok, bytes] = hostRsaCrypt(rawKey(key), data, encrypt, true, hash);
  if (!ok) throw operationFailed();
  return bytesToArrayBuffer(bytes);
}

function normalizeAlg(alg: unknown): { name: string; [k: string]: unknown } {
  if (typeof alg === 'string') {
    return { name: alg };
  }
  if (alg && typeof alg === 'object' && 'name' in alg) {
    return alg as { name: string; [k: string]: unknown };
  }
  throw new TypeError('Invalid algorithm');
}

function normalizeHashName(alg: unknown): string {
  const name = StringPrototypeToUpperCase(normalizeAlg(alg).name);
  switch (name) {
    case 'SHA-1': return 'sha1';
    case 'SHA-256': return 'sha256';
    case 'SHA-384': return 'sha384';
    case 'SHA-512': return 'sha512';
    default:
      throw domError(`Unrecognized algorithm name: ${name}`, 'NotSupportedError');
  }
}

const kConstruct: unique symbol = Symbol('kConstruct') as typeof kConstruct;

type KeyType = 'secret' | 'public' | 'private';
type KeyUsage =
  | 'encrypt' | 'decrypt' | 'sign' | 'verify' | 'deriveKey' | 'deriveBits' | 'wrapKey' | 'unwrapKey'
  | 'encapsulateBits' | 'decapsulateBits' | 'encapsulateKey' | 'decapsulateKey';
// In the order a key lists them.
const kKeyUsages: readonly KeyUsage[] = [
  'encrypt', 'decrypt', 'sign', 'verify', 'deriveKey', 'deriveBits', 'wrapKey', 'unwrapKey',
  'encapsulateBits', 'decapsulateBits', 'encapsulateKey', 'decapsulateKey',
];

// The key's bytes, for `node:crypto`'s `KeyObject.from`.
export let rawKey: (key: CryptoKey) => Uint8Array;
// What a key is and may do. The checks read these, not the properties, which a
// program can redefine or write into.
let keyType: (key: CryptoKey) => KeyType;
let keyExtractable: (key: CryptoKey) => boolean;
let keyAlgorithm: (key: CryptoKey) => Record<string, unknown>;
let keyUsages: (key: CryptoKey) => readonly string[];

function copyAlgorithm(source: Record<string, unknown>): Record<string, unknown> {
  const copy = { ...source } as { hash?: object; publicExponent?: Uint8Array };
  if (copy.hash !== undefined) copy.hash = { ...copy.hash };
  if (copy.publicExponent !== undefined) copy.publicExponent = new Uint8Array(copy.publicExponent);
  return copy as Record<string, unknown>;
}

export class CryptoKey {
  #type: KeyType;
  #extractable: boolean;
  #algorithm: Record<string, unknown>;
  #usages: string[];
  #raw: Uint8Array;
  // What the getters give: one copy, the same object each time.
  #publicAlgorithm: Record<string, unknown> | undefined;
  #publicUsages: string[] | undefined;

  static {
    rawKey = (key) => key.#raw;
    keyType = (key) => key.#type;
    keyExtractable = (key) => key.#extractable;
    keyAlgorithm = (key) => key.#algorithm;
    keyUsages = (key) => key.#usages;
  }

  // Made by `createKey`; a program's `createKey()` throws.
  constructor(...args: unknown[]) {
    if (args[0] !== kConstruct) throw new ERR_ILLEGAL_CONSTRUCTOR();
    this.#type = args[1] as KeyType;
    this.#extractable = Boolean(args[2]);
    this.#algorithm = copyAlgorithm(args[3] as Record<string, unknown>);
    // Each usage once, in the order of `kKeyUsages`.
    const usages = args[4] as readonly string[];
    const ordered: string[] = [];
    for (let i = 0; i < kKeyUsages.length; i++) {
      if (ArrayPrototypeIncludes(usages, kKeyUsages[i])) ArrayPrototypePush(ordered, kKeyUsages[i]);
    }
    this.#usages = ordered;
    this.#raw = args[5] as Uint8Array;
  }

  get type(): KeyType {
    return this.#type;
  }

  get extractable(): boolean {
    return this.#extractable;
  }

  get algorithm(): Record<string, unknown> {
    return this.#publicAlgorithm ??= copyAlgorithm(this.#algorithm);
  }

  get usages(): string[] {
    return this.#publicUsages ??= ArrayPrototypeSlice(this.#usages);
  }

  // The structured clone of a key: its own copy of all it holds.
  [messaging_copy_symbol](): CryptoKey | undefined {
    if (!(#raw in this)) return undefined;
    return createKey(this.#type, this.#extractable, this.#algorithm, this.#usages, this.#raw);
  }

  [customInspectSymbol](depth: number, options: { depth?: number | null }): unknown {
    if (depth < 0) return this;
    const inner = { ...options, depth: options.depth == null ? null : options.depth - 1 };
    return `CryptoKey ${inspect({
      type: this.#type,
      extractable: this.#extractable,
      algorithm: this.#algorithm,
      usages: this.#usages,
    }, inner)}`;
  }
}

function createKey(
  type: 'secret' | 'public' | 'private',
  extractable: boolean,
  algorithm: Record<string, unknown>,
  usages: readonly string[],
  raw: Uint8Array,
): CryptoKey {
  // The key has its own bytes, not a view of what it was made from.
  return new CryptoKey(kConstruct, type, extractable, algorithm, usages, new Uint8Array(raw));
}

// The key is one for the algorithm `upper` names, and may be used for `usage`.
function requireUse(key: CryptoKey, upper: string, usage: KeyUsage): void {
  if (algorithmName(key) !== upper) throw domError('Key algorithm mismatch', 'InvalidAccessError');
  if (!ArrayPrototypeIncludes(keyUsages(key), usage)) {
    throw domError(`Unable to use this key to ${usage}`, 'InvalidAccessError');
  }
}

// The same for a key that bits are derived from: Node asks in the other order.
function requireDerivation(key: CryptoKey, upper: string, usage: 'deriveKey' | 'deriveBits'): void {
  if (!ArrayPrototypeIncludes(keyUsages(key), usage)) {
    throw domError(`baseKey does not have ${usage} usage`, 'InvalidAccessError');
  }
  if (algorithmName(key) !== upper) throw domError('Key algorithm mismatch', 'InvalidAccessError');
}

const toKeyUsages = createSequenceConverter(createEnumConverter('KeyUsage', kKeyUsages));

function convertUsages(value: unknown, method: string, position: string): KeyUsage[] {
  return toKeyUsages(value, {
    prefix: `Failed to execute '${method}' on 'SubtleCrypto'`,
    context: `${position} argument`,
  });
}

// Web IDL's refusal of an argument, as Node words it.
function argumentError(method: string, message: string, code: string): TypeError {
  const error = new TypeError(`Failed to execute '${method}' on 'SubtleCrypto': ${message}`) as TypeError & { code: string };
  error.code = code;
  return error;
}

function requireCryptoKey(key: unknown, method: string, position: string): CryptoKey {
  if (!(key instanceof CryptoKey)) {
    throw argumentError(method, `${position} argument is not of type CryptoKey.`, 'ERR_INVALID_ARG_TYPE');
  }
  return key;
}

function requireKeyFormat(format: unknown, method: string): string {
  const value = String(format);
  if (value !== 'raw' && value !== 'pkcs8' && value !== 'spki' && value !== 'jwk') {
    throw argumentError(method, `1st argument '${value}' is not a valid enum value of type KeyFormat.`, 'ERR_INVALID_ARG_VALUE');
  }
  return value;
}

// The algorithms that wrap a key: the ones that encrypt.
function requireWrapping(alg: { name: string }, key: CryptoKey, usage: 'wrapKey' | 'unwrapKey'): void {
  const upper = StringPrototypeToUpperCase(alg.name);
  if (upper !== 'AES-GCM' && upper !== 'AES-CBC' && upper !== 'AES-CTR' && upper !== 'AES-KW' && upper !== 'RSA-OAEP') {
    throw domError('Unrecognized algorithm name', 'NotSupportedError');
  }
  requireUse(key, upper, usage);
}

function algorithmName(key: CryptoKey): string {
  return StringPrototypeToUpperCase(String(keyAlgorithm(key).name));
}

function utf8Bytes(text: string): Uint8Array {
  return new Uint8Array(Buffer.from(text, 'utf8'));
}

function bytesToUtf8(bytes: Uint8Array): string {
  return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength).toString('utf8');
}

function isRsa(name: string): boolean {
  return name === 'RSA-OAEP' || name === 'RSA-PSS' || name === 'RSASSA-PKCS1-V1_5';
}

function isAsymmetric(name: string): boolean {
  return isRsa(name) || name === 'ECDSA' || name === 'ED25519';
}

function b64url(bytes: Uint8Array): string {
  return Buffer.from(bytes).toString('base64url');
}

function fromB64url(value: unknown): Uint8Array {
  if (typeof value !== 'string') throw domError('Invalid JWK', 'DataError');
  return new Uint8Array(Buffer.from(value, 'base64url'));
}

function exportJwk(key: CryptoKey): Record<string, unknown> {
  const name = algorithmName(key);
  const base = { ext: keyExtractable(key), key_ops: ArrayPrototypeSlice(keyUsages(key)) };
  if (keyType(key) === 'secret') {
    return { kty: 'oct', k: b64url(rawKey(key)), ...base };
  }
  if (isRsa(name)) return { ...rsaJwk(key), ...base };
  if (name === 'ECDSA') return { ...ecJwk(key), ...base };
  if (name === 'ED25519') return { ...okpJwk(key), ...base };
  throw domError('Unsupported export format: jwk', 'NotSupportedError');
}

function exportKeyBytes(format: string, key: CryptoKey): Uint8Array {
  const algorithm = algorithmName(key);
  if (algorithm === 'HKDF' || algorithm === 'PBKDF2') {
    throw domError(`${algorithm} key export is not supported`, 'NotSupportedError');
  }
  if (!keyExtractable(key)) {
    throw domError('key is not extractable', 'InvalidAccessError');
  }
  const name = algorithm;
  if (format === 'raw') {
    if (keyType(key) === 'secret') return new Uint8Array(rawKey(key));
    if (name === 'ECDSA' || name === 'ED25519') {
      if (keyType(key) !== 'public') throw domError('Key must be a public key', 'InvalidAccessError');
      return publicRaw(key);
    }
    throw domError('Unsupported export format: raw', 'NotSupportedError');
  }
  if (format === 'jwk') {
    return utf8Bytes(JSONStringify(exportJwk(key)));
  }
  if (format === 'spki') {
    if (!isAsymmetric(name)) throw domError('Unsupported export format: spki', 'NotSupportedError');
    if (keyType(key) !== 'public') throw domError('Key must be a public key', 'InvalidAccessError');
    return new Uint8Array(rawKey(key));
  }
  if (format === 'pkcs8') {
    if (!isAsymmetric(name)) throw domError('Unsupported export format: pkcs8', 'NotSupportedError');
    if (keyType(key) !== 'private') throw domError('Key must be a private key', 'InvalidAccessError');
    return new Uint8Array(rawKey(key));
  }
  throw domError(`Unsupported key format: ${format}`, 'NotSupportedError');
}

function parseWrappedKey(format: string, bytes: Uint8Array): unknown {
  if (format !== 'jwk') return bytes;
  try {
    return JSONParse(bytesToUtf8(bytes));
  } catch {
    throw domError('Invalid JWK', 'DataError');
  }
}

type Algorithm = { name: string; [k: string]: unknown };

function isBytes(value: unknown, length?: number): boolean {
  if (!ArrayBuffer.isView(value) && !(value instanceof ArrayBuffer)) return false;
  return length === undefined || value.byteLength === length;
}

function isHash(value: unknown): boolean {
  if (value === undefined || value === null) return false;
  const name = StringPrototypeToUpperCase(String(typeof value === 'object' ? (value as Algorithm).name : value));
  return name === 'SHA-1' || name === 'SHA-256' || name === 'SHA-384' || name === 'SHA-512';
}

function isAes(name: string): boolean {
  return name === 'AES-GCM' || name === 'AES-CBC' || name === 'AES-CTR';
}

function canCrypt(alg: Algorithm, name: string): boolean {
  if (name === 'AES-GCM') return isBytes(alg.iv);
  if (name === 'AES-CBC') return isBytes(alg.iv, 16);
  if (name === 'AES-CTR') {
    return isBytes(alg.counter, 16) && typeof alg.length === 'number' && alg.length >= 1 && alg.length <= 128;
  }
  return name === 'RSA-OAEP';
}

function canImport(alg: Algorithm, name: string): boolean {
  if (name === 'HMAC' || isRsa(name)) return isHash(alg.hash);
  if (name === 'ECDSA') return alg.namedCurve === 'P-256' || alg.namedCurve === 'P-384';
  return isAes(name) || name === 'AES-KW' || name === 'PBKDF2' || name === 'HKDF' || name === 'ED25519';
}

function canSign(alg: Algorithm, name: string): boolean {
  if (name === 'HMAC') return true;
  if (name === 'RSA-PSS') return typeof alg.saltLength === 'number';
  if (name === 'RSASSA-PKCS1-V1_5') return true;
  if (name === 'ED25519') return true;
  if (name !== 'ECDSA' || !isHash(alg.hash)) return false;
  const hash = StringPrototypeToUpperCase(String(typeof alg.hash === 'object' && alg.hash !== null ? (alg.hash as Algorithm).name : alg.hash));
  return hash === 'SHA-256' || hash === 'SHA-384';
}

function canDerive(alg: Algorithm, name: string): boolean {
  if (!isHash(alg.hash) || !isBytes(alg.salt)) return false;
  if (name === 'HKDF') return isBytes(alg.info);
  return name === 'PBKDF2' && typeof alg.iterations === 'number' && alg.iterations > 0;
}

// `value` as an algorithm with its name in capitals, or null if it is none.
function namedAlgorithm(value: unknown): { alg: Algorithm; name: string } | null {
  if (typeof value !== 'string' && !(typeof value === 'object' && value !== null && 'name' in value)) return null;
  const alg = normalizeAlg(value);
  return { alg, name: StringPrototypeToUpperCase(String(alg.name)) };
}

// Whether the method named `operation` would take these parameters here.
function supportsOperation(operation: string, algorithm: unknown, extra: unknown): boolean {
  const named = namedAlgorithm(algorithm);
  if (named === null) return false;
  const { alg, name } = named;
  const other = extra === undefined || extra === null ? null : namedAlgorithm(extra);
  switch (operation) {
    case 'digest':
      return isHash(name);
    case 'encrypt':
    case 'decrypt':
      return canCrypt(alg, name);
    case 'sign':
    case 'verify':
      return canSign(alg, name);
    case 'generateKey':
      if (name === 'HMAC') return isHash(alg.hash);
      if (name === 'AES-KW') return alg.length === 128 || alg.length === 192 || alg.length === 256;
      if (isRsa(name)) return isHash(alg.hash) && typeof alg.modulusLength === 'number';
      if (name === 'ECDSA') return alg.namedCurve === 'P-256' || alg.namedCurve === 'P-384';
      return name === 'ED25519' || (isAes(name) && (alg.length === 128 || alg.length === 192 || alg.length === 256));
    case 'importKey':
      return canImport(alg, name);
    case 'exportKey':
      return isAes(name) || name === 'AES-KW' || name === 'HMAC' || isAsymmetric(name);
    case 'deriveBits':
      return canDerive(alg, name) && typeof extra === 'number' && extra % 8 === 0;
    case 'deriveKey':
      if (other === null || !canDerive(alg, name)) return false;
      if (other.name === 'HMAC') return isHash(other.alg.hash);
      return isAes(other.name) && (other.alg.length === 128 || other.alg.length === 192 || other.alg.length === 256);
    case 'wrapKey':
      if (name === 'AES-KW') {
        return extra === undefined || (other !== null && (isAes(other.name) || other.name === 'AES-KW' || other.name === 'HMAC' || isAsymmetric(other.name)));
      }
      if (!canCrypt(alg, name)) return false;
      return extra === undefined || (other !== null && (isAes(other.name) || other.name === 'AES-KW' || other.name === 'HMAC' || isAsymmetric(other.name)));
    case 'unwrapKey':
      if (name !== 'AES-KW' && !canCrypt(alg, name)) return false;
      return extra === undefined || (other !== null && canImport(other.alg, other.name));
    case 'getPublicKey':
      return isAsymmetric(name);
    default:
      // ML-KEM's encapsulation is not here.
      return false;
  }
}

function derLen(n: number): number[] {
  if (n < 128) return [n];
  const bytes: number[] = [];
  let value = n;
  while (value > 0) {
    bytes.unshift(value & 0xff);
    value >>= 8;
  }
  return [0x80 | bytes.length, ...bytes];
}

function derTlv(tag: number, body: Uint8Array | number[]): Uint8Array {
  const bytes = body instanceof Uint8Array ? body : new Uint8Array(body);
  const len = derLen(bytes.length);
  const out = new Uint8Array(1 + len.length + bytes.length);
  out[0] = tag;
  out.set(len, 1);
  out.set(bytes, 1 + len.length);
  return out;
}

function derConcat(parts: Uint8Array[]): Uint8Array {
  let size = 0;
  for (let i = 0; i < parts.length; i++) size += parts[i].length;
  const out = new Uint8Array(size);
  let offset = 0;
  for (let i = 0; i < parts.length; i++) {
    out.set(parts[i], offset);
    offset += parts[i].length;
  }
  return out;
}

function derInteger(bytes: Uint8Array): Uint8Array {
  let start = 0;
  while (start < bytes.length - 1 && bytes[start] === 0) start++;
  const body = bytes[start] & 0x80 ? derConcat([new Uint8Array([0]), bytes.subarray(start)]) : bytes.subarray(start);
  return derTlv(0x02, body);
}

interface DerItem { tag: number; body: Uint8Array; next: number }

function derRead(data: Uint8Array, offset: number): DerItem {
  if (offset >= data.length) throw domError('Invalid keyData', 'DataError');
  const tag = data[offset];
  let i = offset + 1;
  if (i >= data.length) throw domError('Invalid keyData', 'DataError');
  let len = data[i++];
  if (len & 0x80) {
    const count = len & 0x7f;
    if (count === 0 || i + count > data.length) throw domError('Invalid keyData', 'DataError');
    len = 0;
    for (let n = 0; n < count; n++) len = (len << 8) | data[i++];
  }
  if (i + len > data.length) throw domError('Invalid keyData', 'DataError');
  return { tag, body: data.subarray(i, i + len), next: i + len };
}

function derChildren(seq: Uint8Array): Uint8Array[] {
  const out: Uint8Array[] = [];
  let offset = 0;
  while (offset < seq.length) {
    const item = derRead(seq, offset);
    ArrayPrototypePush(out, item.body);
    offset = item.next;
  }
  return out;
}

function unsignedBytes(bytes: Uint8Array): Uint8Array {
  let start = 0;
  while (start < bytes.length - 1 && bytes[start] === 0) start++;
  return bytes.subarray(start);
}

function aesEcb(key: Uint8Array, block: Uint8Array, encrypt: boolean): Uint8Array {
  const [ok, , errMsg, id] = hostCipherCreate(aesName(key.length * 8, 'ecb'), key, new Uint8Array(0), encrypt, -1);
  if (!ok) throw operationFailed();
  const [padOk, padErr] = hostCipherSetAutoPadding(id, false);
  if (!padOk) throw domError(padErr, 'OperationError');
  const [uOk, uErr, out] = hostCipherUpdate(id, block);
  if (!uOk) throw operationFailed();
  const [fOk, fErr, fin] = hostCipherFinal(id);
  if (!fOk) throw operationFailed();
  const joined = new Uint8Array(out.length + fin.length);
  joined.set(out, 0);
  joined.set(fin, out.length);
  if (joined.length !== 16) throw operationFailed();
  return joined;
}

function xor64(block: Uint8Array, value: number): void {
  let n = value;
  for (let i = 7; i >= 0; i--) {
    block[i] ^= n & 0xff;
    n = Math.floor(n / 256);
  }
}

function aesKwWrap(kek: Uint8Array, plain: Uint8Array): Uint8Array {
  if (plain.length < 16 || plain.length % 8 !== 0) {
    throw operationFailed();
  }
  const n = plain.length / 8;
  const a = new Uint8Array([0xa6, 0xa6, 0xa6, 0xa6, 0xa6, 0xa6, 0xa6, 0xa6]);
  const r: Uint8Array[] = [];
  for (let i = 0; i < n; i++) ArrayPrototypePush(r, plain.slice(i * 8, i * 8 + 8));
  for (let j = 0; j < 6; j++) {
    for (let i = 0; i < n; i++) {
      const input = new Uint8Array(16);
      input.set(a, 0);
      input.set(r[i], 8);
      const b = aesEcb(kek, input, true);
      a.set(b.subarray(0, 8));
      xor64(a, n * j + i + 1);
      r[i] = b.slice(8, 16);
    }
  }
  const out = new Uint8Array(8 + plain.length);
  out.set(a, 0);
  for (let i = 0; i < n; i++) out.set(r[i], 8 + i * 8);
  return out;
}

function aesKwUnwrap(kek: Uint8Array, wrapped: Uint8Array): Uint8Array {
  if (wrapped.length < 24 || wrapped.length % 8 !== 0) {
    throw operationFailed();
  }
  const n = wrapped.length / 8 - 1;
  const a = wrapped.slice(0, 8);
  const r: Uint8Array[] = [];
  for (let i = 0; i < n; i++) ArrayPrototypePush(r, wrapped.slice(8 + i * 8, 16 + i * 8));
  for (let j = 5; j >= 0; j--) {
    for (let i = n - 1; i >= 0; i--) {
      xor64(a, n * j + i + 1);
      const input = new Uint8Array(16);
      input.set(a, 0);
      input.set(r[i], 8);
      const b = aesEcb(kek, input, false);
      a.set(b.subarray(0, 8));
      r[i] = b.slice(8, 16);
    }
  }
  for (let i = 0; i < 8; i++) {
    if (a[i] !== 0xa6) throw operationFailed();
  }
  const out = new Uint8Array(n * 8);
  for (let i = 0; i < n; i++) out.set(r[i], i * 8);
  return out;
}

function rsaPkcs1(key: CryptoKey): Uint8Array {
  const [ok, encoded] = hostRsaEncode(rawKey(key), keyType(key) === 'public', true);
  if (!ok) throw domError('Invalid keyData', 'DataError');
  return encoded;
}

function rsaJwk(key: CryptoKey): Record<string, unknown> {
  const seq = derRead(rsaPkcs1(key), 0);
  if (seq.tag !== 0x30) throw domError('Invalid keyData', 'DataError');
  const ints = derChildren(seq.body);
  if (keyType(key) === 'public') {
    if (ints.length < 2) throw domError('Invalid keyData', 'DataError');
    return { kty: 'RSA', n: b64url(unsignedBytes(ints[0])), e: b64url(unsignedBytes(ints[1])) };
  }
  if (ints.length < 9) throw domError('Invalid keyData', 'DataError');
  return {
    kty: 'RSA',
    n: b64url(unsignedBytes(ints[1])),
    e: b64url(unsignedBytes(ints[2])),
    d: b64url(unsignedBytes(ints[3])),
    p: b64url(unsignedBytes(ints[4])),
    q: b64url(unsignedBytes(ints[5])),
    dp: b64url(unsignedBytes(ints[6])),
    dq: b64url(unsignedBytes(ints[7])),
    qi: b64url(unsignedBytes(ints[8])),
  };
}

function rsaSpkiFromPkcs1(pkcs1: Uint8Array): Uint8Array {
  const alg = derTlv(0x30, derConcat([
    derTlv(0x06, [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01]),
    derTlv(0x05, []),
  ]));
  const bits = derTlv(0x03, derConcat([new Uint8Array([0]), pkcs1]));
  return derTlv(0x30, derConcat([alg, bits]));
}

function importRsaJwk(jwk: Record<string, unknown>, algName: string, hashName: string, extractable: boolean, usages: readonly string[]): CryptoKey {
  if (jwk.kty !== 'RSA') throw domError('Invalid JWK', 'DataError');
  const nBytes = fromB64url(jwk.n);
  const eBytes = fromB64url(jwk.e);
  const pubPkcs1 = derTlv(0x30, derConcat([derInteger(nBytes), derInteger(eBytes)]));
  if (jwk.d === undefined) {
    const [ok, , spki] = hostKeyParsePublic(rsaSpkiFromPkcs1(pubPkcs1));
    if (!ok) throw domError('Invalid keyData', 'DataError');
    return rsaKey('public', spki, algName, hashName, extractable, usages);
  }
  const dBytes = fromB64url(jwk.d);
  const crt = ['p', 'q', 'dp', 'dq', 'qi'];
  let present = 0;
  for (let i = 0; i < crt.length; i++) {
    if (jwk[crt[i]] !== undefined) present++;
  }
  if (present !== 5) throw domError('Invalid keyData', 'DataError');
  const pBytes = fromB64url(jwk.p);
  const qBytes = fromB64url(jwk.q);
  const dpBytes = fromB64url(jwk.dp);
  const dqBytes = fromB64url(jwk.dq);
  const qiBytes = fromB64url(jwk.qi);
  const parts = [
    derInteger(new Uint8Array([0])),
    derInteger(nBytes),
    derInteger(eBytes),
    derInteger(dBytes),
    derInteger(pBytes),
    derInteger(qBytes),
    derInteger(dpBytes),
    derInteger(dqBytes),
    derInteger(qiBytes),
  ];
  const [ok, , pkcs8] = hostKeyParsePrivate(derTlv(0x30, derConcat(parts)));
  if (!ok) throw domError('Invalid keyData', 'DataError');
  return rsaKey('private', pkcs8, algName, hashName, extractable, usages);
}

function rsaKey(
  type: 'public' | 'private',
  material: Uint8Array,
  algName: string,
  hashName: string,
  extractable: boolean,
  usages: readonly string[],
): CryptoKey {
  const spki = type === 'public' ? material : hostKeyParsePrivate(material)[3];
  const [detailsOk, modulusLength, exponent] = hostRsaDetails(spki);
  if (!detailsOk) throw domError('Invalid keyData', 'DataError');
  return createKey(type, extractable, {
    name: algName,
    modulusLength,
    publicExponent: exponentBytes(exponent),
    hash: { name: hashName },
  }, usages, material);
}

function hashLabel(alg: unknown): string {
  return StringPrototypeToUpperCase(normalizeAlg(alg).name);
}

function spkiPoint(spki: Uint8Array): Uint8Array {
  const seq = derRead(spki, 0);
  const kids = derChildren(seq.body);
  if (kids.length < 2) throw domError('Invalid keyData', 'DataError');
  const bits = kids[1];
  if (bits.length < 2 || bits[0] !== 0) throw domError('Invalid keyData', 'DataError');
  return bits.subarray(1);
}

function publicRaw(key: CryptoKey): Uint8Array {
  return spkiPoint(rawKey(key));
}

function curveBytes(curve: string): number {
  if (curve === 'P-256') return 32;
  if (curve === 'P-384') return 48;
  throw domError('Unrecognized algorithm name', 'NotSupportedError');
}

function ecSpki(curve: string, point: Uint8Array): Uint8Array {
  const curveOid = curve === 'P-256'
    ? [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07]
    : [0x2b, 0x81, 0x04, 0x00, 0x22];
  const alg = derTlv(0x30, derConcat([
    derTlv(0x06, [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01]),
    derTlv(0x06, curveOid),
  ]));
  return derTlv(0x30, derConcat([alg, derTlv(0x03, derConcat([new Uint8Array([0]), point]))]));
}

function ecJwk(key: CryptoKey): Record<string, unknown> {
  const curve = String(keyAlgorithm(key).namedCurve);
  const size = curveBytes(curve);
  const point = keyType(key) === 'public' ? publicRaw(key) : spkiPoint(hostKeyParsePrivate(rawKey(key))[3]);
  if (point.length !== 1 + size * 2 || point[0] !== 4) throw domError('Invalid keyData', 'DataError');
  const jwk: Record<string, unknown> = {
    kty: 'EC',
    crv: curve,
    x: b64url(point.subarray(1, 1 + size)),
    y: b64url(point.subarray(1 + size)),
  };
  if (keyType(key) === 'private') {
    const [ok, sec1] = hostEcSec1(rawKey(key));
    if (!ok) throw domError('Invalid keyData', 'DataError');
    const ints = derChildren(derRead(sec1, 0).body);
    if (ints.length < 2) throw domError('Invalid keyData', 'DataError');
    jwk.d = b64url(unsignedBytes(ints[1]).length === size ? unsignedBytes(ints[1]) : padLeft(unsignedBytes(ints[1]), size));
  }
  return jwk;
}

function padLeft(bytes: Uint8Array, size: number): Uint8Array {
  if (bytes.length >= size) return bytes;
  const out = new Uint8Array(size);
  out.set(bytes, size - bytes.length);
  return out;
}

function okpJwk(key: CryptoKey): Record<string, unknown> {
  const spki = keyType(key) === 'public' ? rawKey(key) : hostKeyParsePrivate(rawKey(key))[3];
  const jwk: Record<string, unknown> = { kty: 'OKP', crv: 'Ed25519', x: b64url(spkiPoint(spki)) };
  if (keyType(key) === 'private') {
    const parsed = derRead(rawKey(key), 0);
    const kids = derChildren(parsed.body);
    if (kids.length < 3) throw domError('Invalid keyData', 'DataError');
    const inner = derRead(kids[2], 0);
    jwk.d = b64url(inner.tag === 0x04 ? inner.body : kids[2]);
  }
  return jwk;
}

function edSpki(raw: Uint8Array): Uint8Array {
  const alg = derTlv(0x30, derTlv(0x06, [0x2b, 0x65, 0x70]));
  return derTlv(0x30, derConcat([alg, derTlv(0x03, derConcat([new Uint8Array([0]), raw]))]));
}

function edPkcs8(seed: Uint8Array): Uint8Array {
  const alg = derTlv(0x30, derTlv(0x06, [0x2b, 0x65, 0x70]));
  const inner = derTlv(0x04, seed);
  return derTlv(0x30, derConcat([derInteger(new Uint8Array([0])), alg, derTlv(0x04, inner)]));
}

function ecSec1(curve: string, d: Uint8Array, point: Uint8Array): Uint8Array {
  const curveOid = curve === 'P-256'
    ? [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07]
    : [0x2b, 0x81, 0x04, 0x00, 0x22];
  return derTlv(0x30, derConcat([
    derInteger(new Uint8Array([1])),
    derTlv(0x04, d),
    derTlv(0xa0, derTlv(0x06, curveOid)),
    derTlv(0xa1, derTlv(0x03, derConcat([new Uint8Array([0]), point]))),
  ]));
}

function derToP1363(der: Uint8Array, size: number): Uint8Array {
  const seq = derRead(der, 0);
  const ints = derChildren(seq.body);
  if (ints.length < 2) throw operationFailed();
  const r = unsignedBytes(ints[0]);
  const s = unsignedBytes(ints[1]);
  if (r.length > size || s.length > size) {
    throw operationFailed();
  }
  const out = new Uint8Array(size * 2);
  out.set(padLeft(r, size), 0);
  out.set(padLeft(s, size), size);
  return out;
}

function p1363ToDer(sig: Uint8Array, size: number): Uint8Array | null {
  if (sig.length !== size * 2) return null;
  return derTlv(0x30, derConcat([derInteger(sig.subarray(0, size)), derInteger(sig.subarray(size))]));
}

function ecdsaDigest(curve: string, hash: string, verify: boolean): string | null {
  if (curve === 'P-256' && hash === 'SHA-256') return 'sha256';
  if (curve === 'P-384' && hash === 'SHA-384') return 'sha384';
  if (verify && curve === 'P-256' && hash === 'SHA-384') return 'sha384';
  if (verify && curve === 'P-384' && hash === 'SHA-256') return 'sha256';
  return null;
}

function registeredName(upper: string): string {
  if (upper === 'RSASSA-PKCS1-V1_5') return 'RSASSA-PKCS1-v1_5';
  if (upper === 'ED25519') return 'Ed25519';
  return upper;
}

function requireHash(alg: Algorithm): string {
  if (alg.hash === undefined) throw new TypeError('Invalid algorithm');
  const name = hashLabel(alg.hash);
  if (name !== 'SHA-1' && name !== 'SHA-256' && name !== 'SHA-384' && name !== 'SHA-512') {
    throw domError('Unrecognized algorithm name', 'NotSupportedError');
  }
  return name;
}

function requireCurve(alg: Algorithm): string {
  const curve = String(alg.namedCurve);
  if (curve === 'P-256' || curve === 'P-384') return curve;
  throw domError('Unrecognized algorithm name', 'NotSupportedError');
}

const kCipherUsages: readonly KeyUsage[] = ['encrypt', 'decrypt', 'wrapKey', 'unwrapKey'];

// The usages a key of this algorithm and type may have. `name` is in capitals.
function allowedUsages(name: string, type: KeyType): readonly KeyUsage[] {
  switch (name) {
    case 'AES-GCM':
    case 'AES-CBC':
    case 'AES-CTR': return kCipherUsages;
    case 'AES-KW': return ['wrapKey', 'unwrapKey'];
    case 'HMAC': return ['sign', 'verify'];
    case 'HKDF':
    case 'PBKDF2': return ['deriveKey', 'deriveBits'];
    case 'RSA-OAEP': return type === 'private' ? ['decrypt', 'unwrapKey'] : ['encrypt', 'wrapKey'];
    case 'RSA-PSS':
    case 'RSASSA-PKCS1-V1_5':
    case 'ECDSA':
    case 'ED25519': return type === 'private' ? ['sign'] : ['verify'];
    default: return [];
  }
}

function verifyUsages(name: string, type: KeyType, usages: readonly string[]): void {
  const allowed: readonly string[] = allowedUsages(name, type);
  for (let i = 0; i < usages.length; i++) {
    if (!ArrayPrototypeIncludes(allowed, usages[i])) {
      throw domError(`Unsupported key usage for ${registeredName(name)} key`, 'SyntaxError');
    }
  }
}

// A new secret or private key has to be of some use.
function requireSomeUsage(usages: readonly string[]): void {
  if (usages.length === 0) {
    throw domError('Usages cannot be empty when creating a key.', 'SyntaxError');
  }
}

function splitUsages(name: string, usages: readonly string[], type: 'public' | 'private'): string[] {
  const allowed: readonly string[] = allowedUsages(name, type);
  const out: string[] = [];
  for (let i = 0; i < usages.length; i++) {
    if (ArrayPrototypeIncludes(allowed, usages[i])) ArrayPrototypePush(out, usages[i]);
  }
  return out;
}

// Refuses a usage that neither key of a pair could have.
function checkPairUsages(name: string, usages: readonly string[]): void {
  for (let i = 0; i < usages.length; i++) {
    const one = [usages[i]];
    if (splitUsages(name, one, 'public').length === 0) verifyUsages(name, 'private', one);
  }
}

function exponentNumber(value: unknown): number {
  const bytes = toBytes(value);
  let n = 0;
  for (let i = 0; i < bytes.length; i++) n = n * 256 + bytes[i];
  return n;
}

function asJwk(keyData: unknown): Record<string, unknown> {
  if (!keyData || typeof keyData !== 'object') throw domError('Invalid JWK', 'DataError');
  return keyData as Record<string, unknown>;
}

// Node's `validateJwk`: the key is of this type, and allows what is asked of it.
function validateJwk(
  jwk: Record<string, unknown>,
  kty: 'RSA' | 'EC' | 'OKP' | 'oct',
  extractable: boolean,
  usages: readonly string[],
  expectedUse: 'enc' | 'sig',
): void {
  if (typeof jwk.kty !== 'string') throw domError('Invalid keyData', 'DataError');
  if (jwk.kty !== kty) throw domError('Invalid JWK "kty" Parameter', 'DataError');
  const strings = (name: string): boolean => typeof jwk[name] === 'string';
  const privateIsOdd = jwk.d !== undefined && !strings('d');
  let complete: boolean;
  switch (kty) {
    case 'RSA':
      complete = strings('n') && strings('e') && !privateIsOdd &&
        (jwk.d === undefined || (strings('p') && strings('q') && strings('dp') && strings('dq') && strings('qi')));
      break;
    case 'EC':
      complete = strings('crv') && strings('x') && strings('y') && !privateIsOdd;
      break;
    case 'OKP':
      complete = strings('crv') && strings('x') && !privateIsOdd;
      break;
    case 'oct':
      complete = strings('k');
      break;
  }
  if (!complete) throw domError('Invalid keyData', 'DataError');
  if (usages.length > 0 && jwk.use !== undefined && jwk.use !== expectedUse) {
    throw domError('Invalid JWK "use" Parameter', 'DataError');
  }
  validateKeyOps(jwk.key_ops, usages);
  if (jwk.ext === false && extractable) {
    throw domError('JWK "ext" Parameter and extractable mismatch', 'DataError');
  }
}

function validateKeyOps(keyOps: unknown, usages: readonly string[]): void {
  if (keyOps === undefined) return;
  if (!ArrayIsArray(keyOps)) {
    const error = new TypeError('The "keyData.key_ops" argument must be an instance of Array') as TypeError & { code: string };
    error.code = 'ERR_INVALID_ARG_TYPE';
    throw error;
  }
  const seen: unknown[] = [];
  for (let i = 0; i < keyOps.length; i++) {
    if (ArrayPrototypeIncludes(seen, keyOps[i])) throw domError('Duplicate key operation', 'DataError');
    ArrayPrototypePush(seen, keyOps[i]);
  }
  for (let i = 0; i < usages.length; i++) {
    if (!ArrayPrototypeIncludes(seen, usages[i])) throw domError('Key operations and usage mismatch', 'DataError');
  }
}

function fixedCoord(bytes: Uint8Array, size: number): Uint8Array {
  const raw = unsignedBytes(bytes);
  if (raw.length > size) throw domError('Invalid keyData', 'DataError');
  return padLeft(raw, size);
}

function hostCurve(spki: Uint8Array): string {
  const name = hostEcCurve(spki);
  if (name === 'prime256v1') return 'P-256';
  if (name === 'secp384r1') return 'P-384';
  return '';
}

function importRsa(
  format: string,
  keyData: unknown,
  alg: Algorithm,
  extractable: boolean,
  usages: readonly string[],
): CryptoKey {
  const upper = StringPrototypeToUpperCase(alg.name);
  const hashName = requireHash(alg);
  if (format === 'jwk') {
    const jwk = asJwk(keyData);
    const type = jwk.d === undefined ? 'public' : 'private';
    verifyUsages(upper, type, usages);
    validateJwk(jwk, 'RSA', extractable, usages, upper === 'RSA-OAEP' ? 'enc' : 'sig');
    return importRsaJwk(jwk, registeredName(upper), hashName, extractable, usages);
  }
  if (format !== 'spki' && format !== 'pkcs8') throw unsupportedImport(registeredName(upper), format);
  const der = toBytes(keyData);
  if (format === 'spki') {
    const [ok, , spki] = hostKeyParsePublic(der);
    if (!ok) throw domError('Invalid keyData', 'DataError');
    verifyUsages(upper, 'public', usages);
    return rsaKey('public', spki, registeredName(upper), hashName, extractable, usages);
  }
  const [ok, , pkcs8, spki] = hostKeyParsePrivate(der);
  if (!ok) throw domError('Invalid keyData', 'DataError');
  const [detailsOk] = hostRsaDetails(spki);
  if (!detailsOk) throw domError('Invalid keyData', 'DataError');
  verifyUsages(upper, 'private', usages);
  return rsaKey('private', pkcs8, registeredName(upper), hashName, extractable, usages);
}

function importEc(
  format: string,
  keyData: unknown,
  alg: Algorithm,
  extractable: boolean,
  usages: readonly string[],
): CryptoKey {
  const curve = requireCurve(alg);
  const size = curveBytes(curve);
  if (format === 'jwk') {
    const jwk = asJwk(keyData);
    verifyUsages('ECDSA', jwk.d === undefined ? 'public' : 'private', usages);
    validateJwk(jwk, 'EC', extractable, usages, 'sig');
    if (jwk.crv !== curve) throw domError('JWK "crv" does not match the requested algorithm', 'DataError');
    const x = fixedCoord(fromB64url(jwk.x), size);
    const y = fixedCoord(fromB64url(jwk.y), size);
    const point = new Uint8Array(1 + size * 2);
    point[0] = 4;
    point.set(x, 1);
    point.set(y, 1 + size);
    if (jwk.d === undefined) {
      return importEcSpki(ecSpki(curve, point), curve, extractable, usages);
    }
    const d = fixedCoord(fromB64url(jwk.d), size);
    const [ok, , pkcs8, spki] = hostKeyParsePrivate(ecSec1(curve, d, point));
    if (!ok || hostCurve(spki) !== curve) throw domError('Invalid keyData', 'DataError');
    return createKey('private', extractable, { name: 'ECDSA', namedCurve: curve }, usages, pkcs8);
  }
  if (format === 'raw') {
    const point = toBytes(keyData);
    if (point.length !== 1 + size * 2 || point[0] !== 4) throw domError('Invalid keyData', 'DataError');
    verifyUsages('ECDSA', 'public', usages);
    return importEcSpki(ecSpki(curve, point), curve, extractable, usages);
  }
  if (format === 'spki') {
    verifyUsages('ECDSA', 'public', usages);
    return importEcSpki(toBytes(keyData), curve, extractable, usages);
  }
  if (format === 'pkcs8') {
    const [ok, , pkcs8, spki] = hostKeyParsePrivate(toBytes(keyData));
    if (!ok || hostCurve(spki) !== curve) throw domError('Invalid keyData', 'DataError');
    verifyUsages('ECDSA', 'private', usages);
    return createKey('private', extractable, { name: 'ECDSA', namedCurve: curve }, usages, pkcs8);
  }
  throw unsupportedImport('ECDSA', format);
}

function importEcSpki(der: Uint8Array, curve: string, extractable: boolean, usages: readonly string[]): CryptoKey {
  const [ok, , spki] = hostKeyParsePublic(der);
  if (!ok || hostCurve(spki) !== curve) throw domError('Invalid keyData', 'DataError');
  return createKey('public', extractable, { name: 'ECDSA', namedCurve: curve }, usages, spki);
}

function importEd(
  format: string,
  keyData: unknown,
  extractable: boolean,
  usages: readonly string[],
): CryptoKey {
  if (format === 'jwk') {
    const jwk = asJwk(keyData);
    verifyUsages('ED25519', jwk.d === undefined ? 'public' : 'private', usages);
    validateJwk(jwk, 'OKP', extractable, usages, 'sig');
    if (jwk.crv !== 'Ed25519') throw domError('JWK "crv" Parameter and algorithm name mismatch', 'DataError');
    const x = fromB64url(jwk.x);
    if (x.length !== 32) throw domError('Invalid keyData', 'DataError');
    if (jwk.d === undefined) {
      return importEdSpki(edSpki(x), extractable, usages);
    }
    const d = fromB64url(jwk.d);
    if (d.length !== 32) throw domError('Invalid keyData', 'DataError');
    const [ok, , pkcs8] = hostKeyParsePrivate(edPkcs8(d));
    if (!ok) throw domError('Invalid keyData', 'DataError');
    return createKey('private', extractable, { name: 'Ed25519' }, usages, pkcs8);
  }
  if (format === 'raw') {
    const raw = toBytes(keyData);
    if (raw.length !== 32) throw domError('Invalid keyData', 'DataError');
    verifyUsages('ED25519', 'public', usages);
    return importEdSpki(edSpki(raw), extractable, usages);
  }
  if (format === 'spki') {
    verifyUsages('ED25519', 'public', usages);
    return importEdSpki(toBytes(keyData), extractable, usages);
  }
  if (format === 'pkcs8') {
    const [ok, , pkcs8, spki] = hostKeyParsePrivate(toBytes(keyData));
    if (!ok || spkiPoint(spki).length !== 32) throw domError('Invalid keyData', 'DataError');
    verifyUsages('ED25519', 'private', usages);
    return createKey('private', extractable, { name: 'Ed25519' }, usages, pkcs8);
  }
  throw unsupportedImport('Ed25519', format);
}

function importEdSpki(der: Uint8Array, extractable: boolean, usages: readonly string[]): CryptoKey {
  const [ok, , spki] = hostKeyParsePublic(der);
  if (!ok || spkiPoint(spki).length !== 32) throw domError('Invalid keyData', 'DataError');
  return createKey('public', extractable, { name: 'Ed25519' }, usages, spki);
}

function missingSaltLength(): TypeError {
  return new TypeError("Failed to normalize algorithm: passed algorithm cannot be converted to 'RsaPssParams' because 'saltLength' is required in 'RsaPssParams'.");
}

function unsupportedImport(name: string, format: string): Error {
  return domError(`Unable to import ${name} using ${format} format`, 'NotSupportedError');
}

function signBytes(alg: Algorithm, key: CryptoKey, data: Uint8Array): Uint8Array {
  const upper = StringPrototypeToUpperCase(alg.name);
  if (upper === 'RSA-PSS' || upper === 'RSASSA-PKCS1-V1_5') {
    if (keyType(key) !== 'private') {
      throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
    }
    const hash = normalizeHashName(keyAlgorithm(key).hash);
    let salt = -1;
    let digest = hash;
    if (upper === 'RSA-PSS') {
      if (typeof alg.saltLength !== 'number') throw missingSaltLength();
      salt = alg.saltLength;
      digest = `pss-${hash}`;
    }
    const sig = hostRsaSign(digest, rawKey(key), data, salt);
    if (sig.length === 0) throw operationFailed();
    return sig;
  }
  if (upper === 'ECDSA') {
    if (keyType(key) !== 'private') {
      throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
    }
    const curve = String(keyAlgorithm(key).namedCurve);
    const hash = hashLabel(alg.hash);
    const digest = ecdsaDigest(curve, hash, false);
    if (digest === null) throw domError('Unrecognized algorithm name', 'NotSupportedError');
    const der = hostKeySign(digest, rawKey(key), data);
    if (der.length === 0) throw operationFailed();
    return derToP1363(der, curveBytes(curve));
  }
  if (upper === 'ED25519') {
    if (keyType(key) !== 'private') {
      throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
    }
    const sig = hostKeySign('ed25519', rawKey(key), data);
    if (sig.length === 0) throw operationFailed();
    return sig;
  }
  throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
}

function verifyBytes(alg: Algorithm, key: CryptoKey, signature: Uint8Array, data: Uint8Array): boolean {
  const upper = StringPrototypeToUpperCase(alg.name);
  if (upper === 'RSA-PSS' || upper === 'RSASSA-PKCS1-V1_5') {
    if (keyType(key) !== 'public') {
      throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
    }
    const hash = normalizeHashName(keyAlgorithm(key).hash);
    let salt = -1;
    let digest = hash;
    if (upper === 'RSA-PSS') {
      if (typeof alg.saltLength !== 'number') throw missingSaltLength();
      salt = alg.saltLength;
      digest = `pss-${hash}`;
    }
    return hostRsaVerify(digest, rawKey(key), data, signature, salt);
  }
  if (upper === 'ECDSA') {
    if (keyType(key) !== 'public') {
      throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
    }
    const curve = String(keyAlgorithm(key).namedCurve);
    const hash = hashLabel(alg.hash);
    const digest = ecdsaDigest(curve, hash, true);
    if (digest === null) throw domError('Unrecognized algorithm name', 'NotSupportedError');
    const der = p1363ToDer(signature, curveBytes(curve));
    if (der === null) return false;
    return hostKeyVerify(digest, rawKey(key), data, der);
  }
  if (upper === 'ED25519') {
    if (keyType(key) !== 'public') {
      throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
    }
    return hostKeyVerify('ed25519', rawKey(key), data, signature);
  }
  throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
}

function generatePair(
  upper: string,
  alg: Algorithm,
  extractable: boolean,
  usages: readonly string[],
): { publicKey: CryptoKey; privateKey: CryptoKey } {
  checkPairUsages(upper, usages);
  if (isRsa(upper)) {
    const hashName = requireHash(alg);
    if (typeof alg.modulusLength !== 'number') throw new TypeError('Invalid algorithm');
    const exponent = exponentNumber(alg.publicExponent);
    requireSomeUsage(splitUsages(upper, usages, 'private'));
    const pkcs8 = hostGenerateRsaKey(alg.modulusLength, exponent);
    if (!pkcs8) throw operationFailed();
    const [ok, , material, spki] = hostKeyParsePrivate(pkcs8);
    if (!ok) throw operationFailed();
    const name = registeredName(upper);
    return {
      publicKey: rsaKey('public', spki, name, hashName, true, splitUsages(upper, usages, 'public')),
      privateKey: rsaKey('private', material, name, hashName, extractable, splitUsages(upper, usages, 'private')),
    };
  }
  if (upper === 'ECDSA') {
    const curve = requireCurve(alg);
    requireSomeUsage(splitUsages(upper, usages, 'private'));
    const pkcs8 = hostGeneratePrivateKey(curve);
    if (!pkcs8) throw operationFailed();
    const [ok, , material, spki] = hostKeyParsePrivate(pkcs8);
    if (!ok) throw operationFailed();
    const algorithm = { name: 'ECDSA', namedCurve: curve };
    return {
      publicKey: createKey('public', true, algorithm, splitUsages(upper, usages, 'public'), spki),
      privateKey: createKey('private', extractable, algorithm, splitUsages(upper, usages, 'private'), material),
    };
  }
  requireSomeUsage(splitUsages(upper, usages, 'private'));
  const pkcs8 = hostGeneratePrivateKey('ed25519');
  if (!pkcs8) throw operationFailed();
  const [ok, , material, spki] = hostKeyParsePrivate(pkcs8);
  if (!ok) throw operationFailed();
  const algorithm = { name: 'Ed25519' };
  return {
    publicKey: createKey('public', true, algorithm, splitUsages(upper, usages, 'public'), spki),
    privateKey: createKey('private', extractable, algorithm, splitUsages(upper, usages, 'private'), material),
  };
}

function aesName(bits: number, mode: string): string {
  if (bits !== 128 && bits !== 192 && bits !== 256) {
    throw domError(`Invalid AES key length: ${bits}`, 'OperationError');
  }
  return `aes-${bits}-${mode}`;
}

function derivationName(alg: Algorithm): 'PBKDF2' | 'HKDF' {
  const upper = StringPrototypeToUpperCase(alg.name);
  if (upper === 'PBKDF2' || upper === 'HKDF') return upper;
  throw domError('Unrecognized algorithm name', 'NotSupportedError');
}

function isSigning(name: string): boolean {
  return name === 'HMAC' || name === 'RSA-PSS' || name === 'RSASSA-PKCS1-V1_5' || name === 'ECDSA' || name === 'ED25519';
}

// What `SubtleCrypto`'s methods do.
class Operations {
  async digest(algorithm: unknown, data: BufferSource): Promise<ArrayBuffer> {
    const hashAlg = normalizeHashName(algorithm);
    const [ok, errMsg, out] = hostHash(hashAlg, toBytes(data), -1);
    if (!ok) {
      throw operationFailed();
    }
    return bytesToArrayBuffer(out);
  }

  async importKey(
    format: string,
    keyData: unknown,
    algorithm: unknown,
    extractable: boolean,
    keyUsages: unknown,
  ): Promise<CryptoKey> {
    const usages = convertUsages(keyUsages, 'importKey', '5th');
    const key = this.importAs(format, keyData, algorithm, extractable, usages);
    const type = keyType(key);
    if (type !== 'public' && usages.length === 0) {
      throw domError(`Usages cannot be empty when importing a ${type} key.`, 'SyntaxError');
    }
    return key;
  }

  importAs(
    format: string,
    keyData: unknown,
    algorithm: unknown,
    extractable: boolean,
    usages: readonly string[],
  ): CryptoKey {
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    if (isRsa(upper)) return importRsa(format, keyData, alg, extractable, usages);
    if (upper === 'ECDSA') return importEc(format, keyData, alg, extractable, usages);
    if (upper === 'ED25519') return importEd(format, keyData, extractable, usages);
    const hmac = upper === 'HMAC';
    const derivation = upper === 'PBKDF2' || upper === 'HKDF';
    if (!hmac && !derivation && upper !== 'AES-GCM' && upper !== 'AES-CBC' && upper !== 'AES-CTR' && upper !== 'AES-KW') {
      throw domError('Unrecognized algorithm name', 'NotSupportedError');
    }
    if (derivation) {
      if (extractable) throw domError(`${upper} keys are not extractable`, 'SyntaxError');
      if (usages.length > 0 && splitUsages(upper, usages, 'private').length !== usages.length) {
        throw domError(`Unsupported key usage for a ${upper} key`, 'SyntaxError');
      }
      if (format !== 'raw') throw unsupportedImport(upper, format);
    } else {
      verifyUsages(upper, 'secret', usages);
    }

    let raw: Uint8Array;
    if (format === 'raw') {
      raw = toBytes(keyData);
    } else if (format === 'jwk') {
      const jwk = asJwk(keyData);
      validateJwk(jwk, 'oct', extractable, usages, hmac ? 'sig' : 'enc');
      raw = Buffer.from(String(jwk.k), 'base64url');
    } else {
      throw unsupportedImport(upper, format);
    }

    if (hmac) {
      if (raw.length === 0) throw domError('HMAC key cannot be empty', 'DataError');
      const hashName = StringPrototypeToUpperCase(normalizeAlg(alg.hash).name);
      const length = typeof alg.length === 'number' ? alg.length : raw.length * 8;
      return createKey('secret', extractable, { name: 'HMAC', length, hash: { name: hashName } }, usages, raw);
    }
    if (derivation) return createKey('secret', false, { name: upper }, usages, raw);
    const bits = raw.length * 8;
    if (bits !== 128 && bits !== 192 && bits !== 256) {
      throw domError('Invalid key length', 'DataError');
    }
    return createKey('secret', extractable, { name: upper, length: bits }, usages, raw);
  }

  async exportKey(format: string, key: CryptoKey): Promise<ArrayBuffer | Record<string, unknown>> {
    if (!(key instanceof CryptoKey)) {
      throw new TypeError('Invalid CryptoKey');
    }
    const bytes = exportKeyBytes(format, key);
    if (format === 'jwk') return JSONParse(bytesToUtf8(bytes)) as Record<string, unknown>;
    return bytesToArrayBuffer(bytes);
  }

  async generateKey(
    algorithm: unknown,
    extractable: boolean,
    keyUsages: unknown,
  ): Promise<CryptoKey | { publicKey: CryptoKey; privateKey: CryptoKey }> {
    const usages = convertUsages(keyUsages, 'generateKey', '3rd');
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    if (upper === 'AES-GCM' || upper === 'AES-CBC' || upper === 'AES-CTR' || upper === 'AES-KW') {
      verifyUsages(upper, 'secret', usages);
      const length = Number(alg.length);
      if (length !== 128 && length !== 192 && length !== 256) {
        throw domError('Invalid AES key length', 'OperationError');
      }
      requireSomeUsage(usages);
      const [ok, errMsg, bytes] = hostRandomBytes(length / 8);
      if (!ok) throw operationFailed();
      return createKey('secret', extractable, { name: upper, length }, usages, bytes);
    }
    if (upper === 'HMAC') {
      verifyUsages(upper, 'secret', usages);
      const hashName = StringPrototypeToUpperCase(normalizeAlg(alg.hash).name);
      const defaultLen = hashName === 'SHA-1' || hashName === 'SHA-256' ? 512 : 1024;
      const length = typeof alg.length === 'number' ? alg.length : defaultLen;
      if (length <= 0 || length % 8 !== 0) {
        throw domError('Invalid HMAC key length', 'OperationError');
      }
      requireSomeUsage(usages);
      const [ok, errMsg, bytes] = hostRandomBytes(length / 8);
      if (!ok) throw operationFailed();
      return createKey('secret', extractable, { name: 'HMAC', length, hash: { name: hashName } }, usages, bytes);
    }
    if (isRsa(upper) || upper === 'ECDSA' || upper === 'ED25519') {
      return generatePair(upper, alg, extractable, usages);
    }
    throw domError('Unrecognized algorithm name', 'NotSupportedError');
  }

  async sign(algorithm: unknown, key: CryptoKey, data: BufferSource): Promise<ArrayBuffer> {
    if (!(key instanceof CryptoKey)) throw new TypeError('Invalid CryptoKey');
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    if (!isSigning(upper)) throw domError('Unrecognized algorithm name', 'NotSupportedError');
    requireUse(key, upper, 'sign');
    if (upper === 'HMAC') {
      const hashAlg = normalizeHashName(keyAlgorithm(key).hash);
      const [ok, errMsg, out] = hostHmac(hashAlg, rawKey(key), toBytes(data));
      if (!ok) throw operationFailed();
      return bytesToArrayBuffer(out);
    }
    if (upper === 'RSA-PSS' || upper === 'RSASSA-PKCS1-V1_5' || upper === 'ECDSA' || upper === 'ED25519') {
      return bytesToArrayBuffer(signBytes(alg, key, toBytes(data)));
    }
    throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
  }

  async verify(
    algorithm: unknown,
    key: CryptoKey,
    signature: BufferSource,
    data: BufferSource,
  ): Promise<boolean> {
    if (!(key instanceof CryptoKey)) throw new TypeError('Invalid CryptoKey');
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    if (!isSigning(upper)) throw domError('Unrecognized algorithm name', 'NotSupportedError');
    requireUse(key, upper, 'verify');
    if (upper === 'HMAC') {
      const hashAlg = normalizeHashName(keyAlgorithm(key).hash);
      const [ok, errMsg, out] = hostHmac(hashAlg, rawKey(key), toBytes(data));
      if (!ok) throw operationFailed();
      const sigBytes = toBytes(signature);
      if (sigBytes.length !== out.length) return false;
      return hostTimingSafeEqual(out, sigBytes);
    }
    if (upper === 'RSA-PSS' || upper === 'RSASSA-PKCS1-V1_5' || upper === 'ECDSA' || upper === 'ED25519') {
      return verifyBytes(alg, key, toBytes(signature), toBytes(data));
    }
    throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
  }

  async encrypt(algorithm: unknown, key: CryptoKey, data: BufferSource): Promise<ArrayBuffer> {
    if (!(key instanceof CryptoKey)) throw new TypeError('Invalid CryptoKey');
    const upper = StringPrototypeToUpperCase(normalizeAlg(algorithm).name);
    if (upper !== 'AES-GCM' && upper !== 'AES-CBC' && upper !== 'AES-CTR' && upper !== 'RSA-OAEP') {
      throw domError('Unrecognized algorithm name', 'NotSupportedError');
    }
    requireUse(key, upper, 'encrypt');
    return this.encryptBytes(algorithm, key, toBytes(data));
  }

  encryptBytes(algorithm: unknown, key: CryptoKey, plain: Uint8Array): ArrayBuffer {
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    const bits = rawKey(key).length * 8;

    if (upper === 'AES-GCM') {
      const iv = toBytes(alg.iv);
      const tagBits = alg.tagLength !== undefined ? Number(alg.tagLength) : 128;
      if (!ArrayPrototypeIncludes([32, 64, 96, 104, 112, 120, 128], tagBits)) {
        throw domError('Invalid tagLength', 'OperationError');
      }
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'gcm'), rawKey(key), iv, true, tagBits / 8);
      if (!ok) throw operationFailed();
      if (alg.additionalData !== undefined) {
        const [aOk, aErr] = hostCipherSetAAD(id, toBytes(alg.additionalData));
        if (!aOk) throw operationFailed();
      }
      const [uOk, uErr, ct] = hostCipherUpdate(id, plain);
      if (!uOk) throw operationFailed();
      const [fOk, fErr] = hostCipherFinal(id);
      if (!fOk) throw operationFailed();
      const [tOk, tErr, tag] = hostCipherGetAuthTag(id);
      if (!tOk) throw operationFailed();
      return concatToArrayBuffer(ct, tag);
    }
    if (upper === 'AES-CBC') {
      const iv = toBytes(alg.iv);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'cbc'), rawKey(key), iv, true, -1);
      if (!ok) throw operationFailed();
      const [uOk, uErr, ct1] = hostCipherUpdate(id, plain);
      if (!uOk) throw operationFailed();
      const [fOk, fErr, ct2] = hostCipherFinal(id);
      if (!fOk) throw operationFailed();
      return concatToArrayBuffer(ct1, ct2);
    }
    if (upper === 'AES-CTR') {
      const counter = toBytes(alg.counter);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'ctr'), rawKey(key), counter, true, -1);
      if (!ok) throw operationFailed();
      const [uOk, uErr, ct] = hostCipherUpdate(id, plain);
      if (!uOk) throw operationFailed();
      hostCipherFinal(id);
      return bytesToArrayBuffer(ct);
    }
    if (upper === 'RSA-OAEP') {
      return rsaOaepCrypt(key, plain, true);
    }
    throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
  }

  async decrypt(algorithm: unknown, key: CryptoKey, data: BufferSource): Promise<ArrayBuffer> {
    if (!(key instanceof CryptoKey)) throw new TypeError('Invalid CryptoKey');
    const upper = StringPrototypeToUpperCase(normalizeAlg(algorithm).name);
    if (upper !== 'AES-GCM' && upper !== 'AES-CBC' && upper !== 'AES-CTR' && upper !== 'RSA-OAEP') {
      throw domError('Unrecognized algorithm name', 'NotSupportedError');
    }
    requireUse(key, upper, 'decrypt');
    return this.decryptBytes(algorithm, key, toBytes(data));
  }

  decryptBytes(algorithm: unknown, key: CryptoKey, input: Uint8Array): ArrayBuffer {
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    const bits = rawKey(key).length * 8;

    if (upper === 'AES-GCM') {
      const iv = toBytes(alg.iv);
      const tagBits = alg.tagLength !== undefined ? Number(alg.tagLength) : 128;
      const tagBytes = tagBits / 8;
      if (input.length < tagBytes) {
        throw operationFailed();
      }
      const ct = input.subarray(0, input.length - tagBytes);
      const tag = input.subarray(input.length - tagBytes);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'gcm'), rawKey(key), iv, false, tagBytes);
      if (!ok) throw operationFailed();
      if (alg.additionalData !== undefined) {
        const [aOk, aErr] = hostCipherSetAAD(id, toBytes(alg.additionalData));
        if (!aOk) throw operationFailed();
      }
      const [tOk, , tErr] = hostCipherSetAuthTag(id, tag);
      if (!tOk) throw operationFailed();
      const [uOk, uErr, pt] = hostCipherUpdate(id, ct);
      if (!uOk) throw operationFailed();
      const [fOk, fErr] = hostCipherFinal(id);
      if (!fOk) throw operationFailed();
      return bytesToArrayBuffer(pt);
    }
    if (upper === 'AES-CBC') {
      const iv = toBytes(alg.iv);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'cbc'), rawKey(key), iv, false, -1);
      if (!ok) throw operationFailed();
      const [uOk, uErr, pt1] = hostCipherUpdate(id, input);
      if (!uOk) throw operationFailed();
      const [fOk, fErr, pt2] = hostCipherFinal(id);
      if (!fOk) throw operationFailed();
      return concatToArrayBuffer(pt1, pt2);
    }
    if (upper === 'AES-CTR') {
      const counter = toBytes(alg.counter);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'ctr'), rawKey(key), counter, false, -1);
      if (!ok) throw operationFailed();
      const [uOk, uErr, pt] = hostCipherUpdate(id, input);
      if (!uOk) throw operationFailed();
      hostCipherFinal(id);
      return bytesToArrayBuffer(pt);
    }
    if (upper === 'RSA-OAEP') {
      return rsaOaepCrypt(key, input, false);
    }
    throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
  }

  async deriveBits(algorithm: unknown, baseKey: CryptoKey, length: number): Promise<ArrayBuffer> {
    if (!(baseKey instanceof CryptoKey)) throw new TypeError('Invalid CryptoKey');
    const alg = normalizeAlg(algorithm);
    const upper = derivationName(alg);
    requireDerivation(baseKey, upper, 'deriveBits');
    return this.derive(alg, baseKey, length);
  }

  // The bits themselves, once the key is known to allow it.
  derive(alg: Algorithm, baseKey: CryptoKey, length: number): ArrayBuffer {
    if (typeof length !== 'number' || length < 0 || length % 8 !== 0) {
      throw domError('Invalid length', 'OperationError');
    }
    if (length === 0) return new ArrayBuffer(0);
    const upper = derivationName(alg);
    const hashAlg = normalizeHashName(alg.hash);

    if (upper === 'PBKDF2') {
      const salt = toBytes(alg.salt);
      const iterations = Number(alg.iterations);
      if (!Number.isFinite(iterations) || iterations < 1) {
        throw domError('Invalid iterations', 'OperationError');
      }
      const [ok, errMsg, out] = hostPbkdf2Sync(rawKey(baseKey), salt, iterations, length / 8, hashAlg);
      if (!ok) throw operationFailed();
      return bytesToArrayBuffer(out);
    }
    if (upper === 'HKDF') {
      const salt = toBytes(alg.salt);
      const info = toBytes(alg.info);
      const [ok, errMsg, out] = hostHkdfSync(hashAlg, rawKey(baseKey), salt, info, length / 8);
      if (!ok) throw operationFailed();
      return bytesToArrayBuffer(out);
    }
    throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
  }

  async deriveKey(
    algorithm: unknown,
    baseKey: CryptoKey,
    derivedKeyType: unknown,
    extractable: boolean,
    keyUsages: unknown,
  ): Promise<CryptoKey> {
    if (!(baseKey instanceof CryptoKey)) throw new TypeError('Invalid CryptoKey');
    const usages = convertUsages(keyUsages, 'deriveKey', '5th');
    const alg = normalizeAlg(algorithm);
    requireDerivation(baseKey, derivationName(alg), 'deriveKey');
    const derivedAlg = normalizeAlg(derivedKeyType);
    const upper = StringPrototypeToUpperCase(derivedAlg.name);
    let bits: number;
    if (upper === 'AES-GCM' || upper === 'AES-CBC' || upper === 'AES-CTR') {
      bits = Number(derivedAlg.length);
    } else if (upper === 'AES-KW') {
      bits = Number(derivedAlg.length);
    } else if (upper === 'HMAC') {
      const h = StringPrototypeToUpperCase(normalizeAlg(derivedAlg.hash).name);
      bits = typeof derivedAlg.length === 'number' ? derivedAlg.length : (h === 'SHA-1' || h === 'SHA-256' ? 512 : 1024);
    } else {
      throw domError(`Unsupported derived key type: ${derivedAlg.name}`, 'NotSupportedError');
    }
    const rawBits = this.derive(alg, baseKey, bits);
    return this.importKey('raw', rawBits, derivedAlg, extractable, usages);
  }

  async wrapKey(
    format: unknown,
    key: unknown,
    wrappingKey: unknown,
    wrapAlgorithm: unknown,
  ): Promise<ArrayBuffer> {
    const keyFormat = requireKeyFormat(format, 'wrapKey');
    const toWrap = requireCryptoKey(key, 'wrapKey', '2nd');
    const wrapper = requireCryptoKey(wrappingKey, 'wrapKey', '3rd');
    const alg = normalizeAlg(wrapAlgorithm);
    requireWrapping(alg, wrapper, 'wrapKey');
    let exported = exportKeyBytes(keyFormat, toWrap);
    if (StringPrototypeToUpperCase(alg.name) === 'AES-KW') {
      // AES-KW takes whole 8-byte blocks: Node pads a JWK with spaces.
      if (keyFormat === 'jwk' && exported.length % 8 !== 0) {
        const padded = new Uint8Array(exported.length + 8 - (exported.length % 8));
        padded.fill(0x20);
        padded.set(exported);
        exported = padded;
      }
      return bytesToArrayBuffer(aesKwWrap(rawKey(wrapper), exported));
    }
    return this.encryptBytes(alg, wrapper, exported);
  }

  async unwrapKey(
    format: unknown,
    wrappedKey: unknown,
    unwrappingKey: unknown,
    unwrapAlgorithm: unknown,
    unwrappedKeyAlgorithm: unknown,
    extractable: boolean,
    keyUsages: unknown,
  ): Promise<CryptoKey> {
    const keyFormat = requireKeyFormat(format, 'unwrapKey');
    const wrapped = toBytes(wrappedKey);
    const unwrapper = requireCryptoKey(unwrappingKey, 'unwrapKey', '3rd');
    const alg = normalizeAlg(unwrapAlgorithm);
    normalizeAlg(unwrappedKeyAlgorithm);
    const usages = convertUsages(keyUsages, 'unwrapKey', '7th');
    requireWrapping(alg, unwrapper, 'unwrapKey');
    const plain = StringPrototypeToUpperCase(alg.name) === 'AES-KW'
      ? aesKwUnwrap(rawKey(unwrapper), wrapped)
      : new Uint8Array(this.decryptBytes(alg, unwrapper, wrapped));
    return this.importKey(keyFormat, parseWrappedKey(keyFormat, plain), unwrappedKeyAlgorithm, extractable, usages);
  }

  async getPublicKey(key: unknown, keyUsages: unknown): Promise<CryptoKey> {
    const privateKey = requireCryptoKey(key, 'getPublicKey', '1st');
    const usages = convertUsages(keyUsages, 'getPublicKey', '2nd');
    if (keyType(privateKey) !== 'private') {
      throw domError('key must be a private key', keyType(privateKey) === 'secret' ? 'NotSupportedError' : 'InvalidAccessError');
    }
    const name = algorithmName(privateKey);
    if (!isAsymmetric(name)) throw domError('key must be a private key', 'NotSupportedError');
    verifyUsages(name, 'public', usages);
    const [ok, , , spki] = hostKeyParsePrivate(rawKey(privateKey));
    if (!ok) throw domError('Invalid keyData', 'DataError');
    return createKey('public', true, keyAlgorithm(privateKey), usages, spki);
  }

  // ML-KEM is not here, so no algorithm encapsulates: each rejects as Node does
  // for one it does not know, after the checks of its arguments.
  async encapsulateBits(_algorithm: unknown, key: unknown): Promise<never> {
    requireCryptoKey(key, 'encapsulateBits', '2nd');
    throw domError('Unrecognized algorithm name', 'NotSupportedError');
  }

  async encapsulateKey(
    _algorithm: unknown, key: unknown, sharedKeyAlgorithm: unknown, extractable: boolean, keyUsages: unknown,
  ): Promise<never> {
    requireCryptoKey(key, 'encapsulateKey', '2nd');
    convertUsages(keyUsages, 'encapsulateKey', '5th');
    throw domError('Unrecognized algorithm name', 'NotSupportedError');
  }

  async decapsulateBits(_algorithm: unknown, key: unknown, ciphertext: unknown): Promise<never> {
    requireCryptoKey(key, 'decapsulateBits', '2nd');
    if (!isBytes(ciphertext)) {
      throw argumentError('decapsulateBits',
        '3rd argument is not instance of ArrayBuffer, Buffer, TypedArray, or DataView.', 'ERR_INVALID_ARG_TYPE');
    }
    throw domError('Unrecognized algorithm name', 'NotSupportedError');
  }

  async decapsulateKey(
    _algorithm: unknown, key: unknown, ciphertext: unknown, sharedKeyAlgorithm: unknown,
    extractable: boolean, keyUsages: unknown,
  ): Promise<never> {
    requireCryptoKey(key, 'decapsulateKey', '2nd');
    convertUsages(keyUsages, 'decapsulateKey', '6th');
    throw domError('Unrecognized algorithm name', 'NotSupportedError');
  }
}

const operations = new Operations();

export class SubtleCrypto {
  constructor() {
    throw new ERR_ILLEGAL_CONSTRUCTOR();
  }
}

function requireSubtle(value: unknown): void {
  if (value !== subtle) throw new ERR_INVALID_THIS('SubtleCrypto');
}

// Plain functions, each with a `prototype` and the `length` Node's has.
const subtleMethods = [
  function encrypt(this: unknown, algorithm: unknown, key: CryptoKey, data: BufferSource) {
    requireSubtle(this);
    return operations.encrypt(algorithm, key, data);
  },
  function decrypt(this: unknown, algorithm: unknown, key: CryptoKey, data: BufferSource) {
    requireSubtle(this);
    return operations.decrypt(algorithm, key, data);
  },
  function sign(this: unknown, algorithm: unknown, key: CryptoKey, data: BufferSource) {
    requireSubtle(this);
    return operations.sign(algorithm, key, data);
  },
  function verify(this: unknown, algorithm: unknown, key: CryptoKey, signature: BufferSource, data: BufferSource) {
    requireSubtle(this);
    return operations.verify(algorithm, key, signature, data);
  },
  function digest(this: unknown, algorithm: unknown, data: BufferSource) {
    requireSubtle(this);
    return operations.digest(algorithm, data);
  },
  function generateKey(this: unknown, algorithm: unknown, extractable: boolean, keyUsages: unknown) {
    requireSubtle(this);
    return operations.generateKey(algorithm, extractable, keyUsages);
  },
  function deriveKey(
    this: unknown, algorithm: unknown, baseKey: CryptoKey, derivedKeyType: unknown,
    extractable: boolean, keyUsages: unknown,
  ) {
    requireSubtle(this);
    return operations.deriveKey(algorithm, baseKey, derivedKeyType, extractable, keyUsages);
  },
  function deriveBits(this: unknown, algorithm: unknown, baseKey: CryptoKey, ...rest: [number]) {
    requireSubtle(this);
    return operations.deriveBits(algorithm, baseKey, rest[0]);
  },
  function importKey(
    this: unknown, format: string, keyData: unknown, algorithm: unknown,
    extractable: boolean, keyUsages: unknown,
  ) {
    requireSubtle(this);
    return operations.importKey(format, keyData, algorithm, extractable, keyUsages);
  },
  function exportKey(this: unknown, format: string, key: CryptoKey) {
    requireSubtle(this);
    return operations.exportKey(format, key);
  },
  function wrapKey(this: unknown, format: unknown, key: unknown, wrappingKey: unknown, wrapAlgorithm: unknown) {
    requireSubtle(this);
    return operations.wrapKey(format, key, wrappingKey, wrapAlgorithm);
  },
  function unwrapKey(
    this: unknown, format: unknown, wrappedKey: unknown, unwrappingKey: unknown,
    unwrapAlgorithm: unknown, unwrappedKeyAlgorithm: unknown, extractable: boolean, keyUsages: unknown,
  ) {
    requireSubtle(this);
    return operations.unwrapKey(
      format, wrappedKey, unwrappingKey, unwrapAlgorithm, unwrappedKeyAlgorithm, extractable, keyUsages,
    );
  },
  function getPublicKey(this: unknown, key: unknown, keyUsages: unknown) {
    requireSubtle(this);
    return operations.getPublicKey(key, keyUsages);
  },
  function encapsulateBits(this: unknown, algorithm: unknown, key: unknown) {
    requireSubtle(this);
    return operations.encapsulateBits(algorithm, key);
  },
  function encapsulateKey(
    this: unknown, algorithm: unknown, key: unknown, sharedKeyAlgorithm: unknown,
    extractable: boolean, keyUsages: unknown,
  ) {
    requireSubtle(this);
    return operations.encapsulateKey(algorithm, key, sharedKeyAlgorithm, extractable, keyUsages);
  },
  function decapsulateBits(this: unknown, algorithm: unknown, key: unknown, ciphertext: unknown) {
    requireSubtle(this);
    return operations.decapsulateBits(algorithm, key, ciphertext);
  },
  function decapsulateKey(
    this: unknown, algorithm: unknown, key: unknown, ciphertext: unknown,
    sharedKeyAlgorithm: unknown, extractable: boolean, keyUsages: unknown,
  ) {
    requireSubtle(this);
    return operations.decapsulateKey(algorithm, key, ciphertext, sharedKeyAlgorithm, extractable, keyUsages);
  },
];
for (let i = 0; i < subtleMethods.length; i++) {
  ObjectDefineProperty(SubtleCrypto.prototype, subtleMethods[i].name, {
    __proto__: null, value: subtleMethods[i], writable: true, enumerable: true, configurable: true,
  });
}

const supports = {
  supports(operation: unknown, algorithm: unknown, extra: unknown = undefined): boolean {
    if (arguments.length < 2) {
      throw argumentError('supports', `2 arguments required, but only ${arguments.length} present.`, 'ERR_MISSING_ARGS');
    }
    if (typeof extra === 'number' && !NumberIsFinite(extra)) {
      throw argumentError('supports', '3rd argument is not a finite number.', 'ERR_INVALID_ARG_TYPE');
    }
    return supportsOperation(String(operation), algorithm, extra);
  },
}.supports;

ObjectDefineProperty(SubtleCrypto, 'supports', {
  __proto__: null, value: supports, writable: true, enumerable: true, configurable: true,
});

export const subtle = ObjectCreate(SubtleCrypto.prototype) as SubtleCrypto;

export class Crypto {
  constructor() {
    throw new ERR_ILLEGAL_CONSTRUCTOR();
  }

  get subtle(): SubtleCrypto {
    return subtle;
  }
}

defineToStringTag(Crypto, 'Crypto');
defineToStringTag(CryptoKey, 'CryptoKey');
defineToStringTag(SubtleCrypto, 'SubtleCrypto');
makeEnumerable(Crypto.prototype, ['subtle']);
makeEnumerable(CryptoKey.prototype, ['type', 'extractable', 'algorithm', 'usages']);

export default {
  Crypto,
  CryptoKey,
  SubtleCrypto,
  subtle,
};
