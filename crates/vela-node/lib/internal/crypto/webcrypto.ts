// Ported from Node.js v26.12.1, lib/internal/crypto/webcrypto.js (MIT: see crates/vela-node/LICENSE).

import { customInspectSymbol, defineToStringTag, makeEnumerable } from 'node:internal/util';
import { inspect } from 'node:util';
import { codes } from 'node:internal/errors';
import { messaging_copy_symbol } from 'node:internal/per_context/domexception';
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
  if (StringPrototypeToUpperCase(String(key.algorithm.name)) !== 'RSA-OAEP') {
    throw domError('Key algorithm mismatch', 'InvalidAccessError');
  }
  if (encrypt && key.type !== 'public') {
    throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
  }
  if (!encrypt && key.type !== 'private') {
    throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
  }
  const hash = normalizeHashName(key.algorithm.hash);
  const [ok, bytes] = hostRsaCrypt(rawKey(key), data, encrypt, true, hash);
  if (!ok) throw domError('The operation failed for an operation-specific reason', 'OperationError');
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
// The key's bytes, for `node:crypto`'s `KeyObject.from`.
export let rawKey: (key: CryptoKey) => Uint8Array;

export class CryptoKey {
  #type: 'secret' | 'public' | 'private';
  #extractable: boolean;
  #algorithm: Record<string, unknown>;
  #usages: string[];
  #raw: Uint8Array;

  static {
    rawKey = (key) => key.#raw;
  }

  // Made by `createKey`; a program's `createKey()` throws.
  constructor(...args: unknown[]) {
    if (args[0] !== kConstruct) throw new ERR_ILLEGAL_CONSTRUCTOR();
    this.#type = args[1] as 'secret' | 'public' | 'private';
    this.#extractable = Boolean(args[2]);
    this.#algorithm = ObjectFreeze({ ...(args[3] as object) }) as Record<string, unknown>;
    this.#usages = ObjectFreeze(ArrayPrototypeSlice(args[4] as string[])) as string[];
    this.#raw = args[5] as Uint8Array;
  }

  get type(): 'secret' | 'public' | 'private' {
    return this.#type;
  }

  get extractable(): boolean {
    return this.#extractable;
  }

  get algorithm(): Record<string, unknown> {
    return this.#algorithm;
  }

  get usages(): string[] {
    return this.#usages;
  }

  // The structured clone of a key: its own copy of all it holds.
  [messaging_copy_symbol](): CryptoKey | undefined {
    if (!(#raw in this)) return undefined;
    const algorithm = { ...this.#algorithm } as { hash?: object; publicExponent?: Uint8Array };
    if (algorithm.hash !== undefined) algorithm.hash = { ...algorithm.hash };
    if (algorithm.publicExponent !== undefined) algorithm.publicExponent = new Uint8Array(algorithm.publicExponent);
    return createKey(this.#type, this.#extractable, algorithm, this.#usages, this.#raw);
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
  usages: string[],
  raw: Uint8Array,
): CryptoKey {
  // The key has its own bytes, not a view of what it was made from.
  return new CryptoKey(kConstruct, type, extractable, algorithm, usages, new Uint8Array(raw));
}

function checkUsage(key: CryptoKey, usage: string): void {
  if (!ArrayPrototypeIncludes(key.usages, usage)) {
    throw domError(`Unable to use this key to ${usage}`, 'InvalidAccessError');
  }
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

function requireUsages(keyUsages: unknown, method: string, position: string): string[] {
  if (!ArrayIsArray(keyUsages)) {
    throw argumentError(method, `${position} argument cannot be converted to sequence.`, 'ERR_INVALID_ARG_TYPE');
  }
  const out: string[] = [];
  for (let i = 0; i < keyUsages.length; i++) ArrayPrototypePush(out, String(keyUsages[i]));
  return out;
}

// The algorithms that wrap a key: the ones that encrypt.
function requireWrapping(alg: { name: string }, key: CryptoKey, usage: string): void {
  const upper = StringPrototypeToUpperCase(alg.name);
  if (upper !== 'AES-GCM' && upper !== 'AES-CBC' && upper !== 'AES-CTR' && upper !== 'AES-KW' && upper !== 'RSA-OAEP') {
    throw domError('Unrecognized algorithm name', 'NotSupportedError');
  }
  if (algorithmName(key) !== upper) throw domError('Key algorithm mismatch', 'InvalidAccessError');
  if (!ArrayPrototypeIncludes(key.usages, usage)) {
    throw domError(`Unable to use this key to ${usage}`, 'InvalidAccessError');
  }
}

function algorithmName(key: CryptoKey): string {
  return StringPrototypeToUpperCase(String(key.algorithm.name));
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
  const base = { ext: key.extractable, key_ops: ArrayPrototypeSlice(key.usages) };
  if (key.type === 'secret') {
    return { kty: 'oct', k: b64url(rawKey(key)), ...base };
  }
  if (isRsa(name)) return { ...rsaJwk(key), ...base };
  if (name === 'ECDSA') return { ...ecJwk(key), ...base };
  if (name === 'ED25519') return { ...okpJwk(key), ...base };
  throw domError('Unsupported export format: jwk', 'NotSupportedError');
}

function exportKeyBytes(format: string, key: CryptoKey): Uint8Array {
  if (!key.extractable) {
    throw domError('key is not extractable', 'InvalidAccessError');
  }
  const name = algorithmName(key);
  if (format === 'raw') {
    if (key.type === 'secret') return new Uint8Array(rawKey(key));
    if (name === 'ECDSA' || name === 'ED25519') {
      if (key.type !== 'public') throw domError('Key must be a public key', 'InvalidAccessError');
      return publicRaw(key);
    }
    throw domError('Unsupported export format: raw', 'NotSupportedError');
  }
  if (format === 'jwk') {
    return utf8Bytes(JSONStringify(exportJwk(key)));
  }
  if (format === 'spki') {
    if (!isAsymmetric(name)) throw domError('Unsupported export format: spki', 'NotSupportedError');
    if (key.type !== 'public') throw domError('Key must be a public key', 'InvalidAccessError');
    return new Uint8Array(rawKey(key));
  }
  if (format === 'pkcs8') {
    if (!isAsymmetric(name)) throw domError('Unsupported export format: pkcs8', 'NotSupportedError');
    if (key.type !== 'private') throw domError('Key must be a private key', 'InvalidAccessError');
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
  if (!ok) throw domError(errMsg, 'OperationError');
  const [padOk, padErr] = hostCipherSetAutoPadding(id, false);
  if (!padOk) throw domError(padErr, 'OperationError');
  const [uOk, uErr, out] = hostCipherUpdate(id, block);
  if (!uOk) throw domError(uErr, 'OperationError');
  const [fOk, fErr, fin] = hostCipherFinal(id);
  if (!fOk) throw domError(fErr, 'OperationError');
  const joined = new Uint8Array(out.length + fin.length);
  joined.set(out, 0);
  joined.set(fin, out.length);
  if (joined.length !== 16) throw domError('The operation failed for an operation-specific reason', 'OperationError');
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
    throw domError('The operation failed for an operation-specific reason', 'OperationError');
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
    throw domError('The operation failed for an operation-specific reason', 'OperationError');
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
    if (a[i] !== 0xa6) throw domError('The operation failed for an operation-specific reason', 'OperationError');
  }
  const out = new Uint8Array(n * 8);
  for (let i = 0; i < n; i++) out.set(r[i], i * 8);
  return out;
}

function rsaPkcs1(key: CryptoKey): Uint8Array {
  const [ok, encoded] = hostRsaEncode(rawKey(key), key.type === 'public', true);
  if (!ok) throw domError('Invalid keyData', 'DataError');
  return encoded;
}

function rsaJwk(key: CryptoKey): Record<string, unknown> {
  const seq = derRead(rsaPkcs1(key), 0);
  if (seq.tag !== 0x30) throw domError('Invalid keyData', 'DataError');
  const ints = derChildren(seq.body);
  if (key.type === 'public') {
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

function importRsaJwk(jwk: Record<string, unknown>, algName: string, hashName: string, extractable: boolean, usages: string[]): CryptoKey {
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
  usages: string[],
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
  const curve = String(key.algorithm.namedCurve);
  const size = curveBytes(curve);
  const point = key.type === 'public' ? publicRaw(key) : spkiPoint(hostKeyParsePrivate(rawKey(key))[3]);
  if (point.length !== 1 + size * 2 || point[0] !== 4) throw domError('Invalid keyData', 'DataError');
  const jwk: Record<string, unknown> = {
    kty: 'EC',
    crv: curve,
    x: b64url(point.subarray(1, 1 + size)),
    y: b64url(point.subarray(1 + size)),
  };
  if (key.type === 'private') {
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
  const spki = key.type === 'public' ? rawKey(key) : hostKeyParsePrivate(rawKey(key))[3];
  const jwk: Record<string, unknown> = { kty: 'OKP', crv: 'Ed25519', x: b64url(spkiPoint(spki)) };
  if (key.type === 'private') {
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
  if (ints.length < 2) throw domError('The operation failed for an operation-specific reason', 'OperationError');
  const r = unsignedBytes(ints[0]);
  const s = unsignedBytes(ints[1]);
  if (r.length > size || s.length > size) {
    throw domError('The operation failed for an operation-specific reason', 'OperationError');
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

function allowedUsages(name: string, type: 'secret' | 'public' | 'private'): string[] {
  if (name === 'AES-KW') return ['wrapKey', 'unwrapKey'];
  if (name === 'RSA-OAEP') {
    return type === 'private' ? ['decrypt', 'unwrapKey'] : ['encrypt', 'wrapKey'];
  }
  if (name === 'RSA-PSS' || name === 'RSASSA-PKCS1-V1_5' || name === 'ECDSA' || name === 'ED25519') {
    return type === 'private' ? ['sign'] : ['verify'];
  }
  return [];
}

function checkUsages(name: string, type: 'secret' | 'public' | 'private', usages: string[], creating: boolean): void {
  if (usages.length === 0) {
    throw domError(
      creating ? 'Usages cannot be empty when creating a key.' : 'Usages cannot be empty when importing a key.',
      'SyntaxError',
    );
  }
  const allowed = allowedUsages(name, type);
  for (let i = 0; i < usages.length; i++) {
    if (!ArrayPrototypeIncludes(allowed, usages[i])) {
      throw domError(`Unsupported key usage for ${registeredName(name)} key`, 'SyntaxError');
    }
  }
}

function splitUsages(name: string, usages: string[], type: 'public' | 'private'): string[] {
  const allowed = allowedUsages(name, type);
  const out: string[] = [];
  for (let i = 0; i < usages.length; i++) {
    if (ArrayPrototypeIncludes(allowed, usages[i])) ArrayPrototypePush(out, usages[i]);
  }
  return out;
}

function checkGenerateUsages(name: string, usages: string[]): void {
  if (usages.length === 0) {
    throw domError('Usages cannot be empty when creating a key.', 'SyntaxError');
  }
  const pub = allowedUsages(name, isRsa(name) || name === 'ECDSA' || name === 'ED25519' ? 'public' : 'secret');
  const priv = allowedUsages(name, isRsa(name) || name === 'ECDSA' || name === 'ED25519' ? 'private' : 'secret');
  for (let i = 0; i < usages.length; i++) {
    if (!ArrayPrototypeIncludes(pub, usages[i]) && !ArrayPrototypeIncludes(priv, usages[i])) {
      throw domError(`Unsupported key usage for ${registeredName(name)} key`, 'SyntaxError');
    }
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

function checkJwkUse(jwk: Record<string, unknown>, extractable: boolean, usages: string[]): void {
  if (jwk.ext === false && extractable) throw domError('Invalid JWK', 'DataError');
  if (!ArrayIsArray(jwk.key_ops)) return;
  const ops = jwk.key_ops as unknown[];
  for (let i = 0; i < usages.length; i++) {
    let found = false;
    for (let j = 0; j < ops.length; j++) {
      if (String(ops[j]) === usages[i]) found = true;
    }
    if (!found) throw domError('Invalid JWK', 'DataError');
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
  usages: string[],
): CryptoKey {
  const upper = StringPrototypeToUpperCase(alg.name);
  const hashName = requireHash(alg);
  if (format === 'jwk') {
    const jwk = asJwk(keyData);
    checkJwkUse(jwk, extractable, usages);
    const type = jwk.d === undefined ? 'public' : 'private';
    checkUsages(upper, type, usages, false);
    return importRsaJwk(jwk, registeredName(upper), hashName, extractable, usages);
  }
  if (format !== 'spki' && format !== 'pkcs8') throw unsupportedImport(registeredName(upper), format);
  const der = toBytes(keyData);
  if (format === 'spki') {
    const [ok, , spki] = hostKeyParsePublic(der);
    if (!ok) throw domError('Invalid keyData', 'DataError');
    checkUsages(upper, 'public', usages, false);
    return rsaKey('public', spki, registeredName(upper), hashName, extractable, usages);
  }
  const [ok, , pkcs8, spki] = hostKeyParsePrivate(der);
  if (!ok) throw domError('Invalid keyData', 'DataError');
  const [detailsOk] = hostRsaDetails(spki);
  if (!detailsOk) throw domError('Invalid keyData', 'DataError');
  checkUsages(upper, 'private', usages, false);
  return rsaKey('private', pkcs8, registeredName(upper), hashName, extractable, usages);
}

function importEc(
  format: string,
  keyData: unknown,
  alg: Algorithm,
  extractable: boolean,
  usages: string[],
): CryptoKey {
  const curve = requireCurve(alg);
  const size = curveBytes(curve);
  if (format === 'jwk') {
    const jwk = asJwk(keyData);
    checkJwkUse(jwk, extractable, usages);
    if (jwk.kty !== 'EC' || jwk.crv !== curve) throw domError('Invalid JWK', 'DataError');
    const x = fixedCoord(fromB64url(jwk.x), size);
    const y = fixedCoord(fromB64url(jwk.y), size);
    const point = new Uint8Array(1 + size * 2);
    point[0] = 4;
    point.set(x, 1);
    point.set(y, 1 + size);
    if (jwk.d === undefined) {
      checkUsages('ECDSA', 'public', usages, false);
      return importEcSpki(ecSpki(curve, point), curve, extractable, usages);
    }
    const d = fixedCoord(fromB64url(jwk.d), size);
    checkUsages('ECDSA', 'private', usages, false);
    const [ok, , pkcs8, spki] = hostKeyParsePrivate(ecSec1(curve, d, point));
    if (!ok || hostCurve(spki) !== curve) throw domError('Invalid keyData', 'DataError');
    return createKey('private', extractable, { name: 'ECDSA', namedCurve: curve }, usages, pkcs8);
  }
  if (format === 'raw') {
    const point = toBytes(keyData);
    if (point.length !== 1 + size * 2 || point[0] !== 4) throw domError('Invalid keyData', 'DataError');
    checkUsages('ECDSA', 'public', usages, false);
    return importEcSpki(ecSpki(curve, point), curve, extractable, usages);
  }
  if (format === 'spki') {
    checkUsages('ECDSA', 'public', usages, false);
    return importEcSpki(toBytes(keyData), curve, extractable, usages);
  }
  if (format === 'pkcs8') {
    const [ok, , pkcs8, spki] = hostKeyParsePrivate(toBytes(keyData));
    if (!ok || hostCurve(spki) !== curve) throw domError('Invalid keyData', 'DataError');
    checkUsages('ECDSA', 'private', usages, false);
    return createKey('private', extractable, { name: 'ECDSA', namedCurve: curve }, usages, pkcs8);
  }
  throw unsupportedImport('ECDSA', format);
}

function importEcSpki(der: Uint8Array, curve: string, extractable: boolean, usages: string[]): CryptoKey {
  const [ok, , spki] = hostKeyParsePublic(der);
  if (!ok || hostCurve(spki) !== curve) throw domError('Invalid keyData', 'DataError');
  return createKey('public', extractable, { name: 'ECDSA', namedCurve: curve }, usages, spki);
}

function importEd(
  format: string,
  keyData: unknown,
  extractable: boolean,
  usages: string[],
): CryptoKey {
  if (format === 'jwk') {
    const jwk = asJwk(keyData);
    checkJwkUse(jwk, extractable, usages);
    if (jwk.kty !== 'OKP' || jwk.crv !== 'Ed25519') throw domError('Invalid JWK', 'DataError');
    const x = fromB64url(jwk.x);
    if (x.length !== 32) throw domError('Invalid keyData', 'DataError');
    if (jwk.d === undefined) {
      checkUsages('ED25519', 'public', usages, false);
      return importEdSpki(edSpki(x), extractable, usages);
    }
    const d = fromB64url(jwk.d);
    if (d.length !== 32) throw domError('Invalid keyData', 'DataError');
    checkUsages('ED25519', 'private', usages, false);
    const [ok, , pkcs8] = hostKeyParsePrivate(edPkcs8(d));
    if (!ok) throw domError('Invalid keyData', 'DataError');
    return createKey('private', extractable, { name: 'Ed25519' }, usages, pkcs8);
  }
  if (format === 'raw') {
    const raw = toBytes(keyData);
    if (raw.length !== 32) throw domError('Invalid keyData', 'DataError');
    checkUsages('ED25519', 'public', usages, false);
    return importEdSpki(edSpki(raw), extractable, usages);
  }
  if (format === 'spki') {
    checkUsages('ED25519', 'public', usages, false);
    return importEdSpki(toBytes(keyData), extractable, usages);
  }
  if (format === 'pkcs8') {
    const [ok, , pkcs8, spki] = hostKeyParsePrivate(toBytes(keyData));
    if (!ok || spkiPoint(spki).length !== 32) throw domError('Invalid keyData', 'DataError');
    checkUsages('ED25519', 'private', usages, false);
    return createKey('private', extractable, { name: 'Ed25519' }, usages, pkcs8);
  }
  throw unsupportedImport('Ed25519', format);
}

function importEdSpki(der: Uint8Array, extractable: boolean, usages: string[]): CryptoKey {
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

function requireMatch(key: CryptoKey, upper: string): void {
  if (algorithmName(key) !== upper) throw domError('Key algorithm mismatch', 'InvalidAccessError');
}

function signBytes(alg: Algorithm, key: CryptoKey, data: Uint8Array): Uint8Array {
  const upper = StringPrototypeToUpperCase(alg.name);
  requireMatch(key, upper);
  if (upper === 'RSA-PSS' || upper === 'RSASSA-PKCS1-V1_5') {
    if (key.type !== 'private') {
      throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
    }
    const hash = normalizeHashName(key.algorithm.hash);
    let salt = -1;
    let digest = hash;
    if (upper === 'RSA-PSS') {
      if (typeof alg.saltLength !== 'number') throw missingSaltLength();
      salt = alg.saltLength;
      digest = `pss-${hash}`;
    }
    const sig = hostRsaSign(digest, rawKey(key), data, salt);
    if (sig.length === 0) throw domError('The operation failed for an operation-specific reason', 'OperationError');
    return sig;
  }
  if (upper === 'ECDSA') {
    if (key.type !== 'private') {
      throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
    }
    const curve = String(key.algorithm.namedCurve);
    const hash = hashLabel(alg.hash);
    const digest = ecdsaDigest(curve, hash, false);
    if (digest === null) throw domError('Unrecognized algorithm name', 'NotSupportedError');
    const der = hostKeySign(digest, rawKey(key), data);
    if (der.length === 0) throw domError('The operation failed for an operation-specific reason', 'OperationError');
    return derToP1363(der, curveBytes(curve));
  }
  if (upper === 'ED25519') {
    if (key.type !== 'private') {
      throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
    }
    const sig = hostKeySign('ed25519', rawKey(key), data);
    if (sig.length === 0) throw domError('The operation failed for an operation-specific reason', 'OperationError');
    return sig;
  }
  throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
}

function verifyBytes(alg: Algorithm, key: CryptoKey, signature: Uint8Array, data: Uint8Array): boolean {
  const upper = StringPrototypeToUpperCase(alg.name);
  requireMatch(key, upper);
  if (upper === 'RSA-PSS' || upper === 'RSASSA-PKCS1-V1_5') {
    if (key.type !== 'public') {
      throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
    }
    const hash = normalizeHashName(key.algorithm.hash);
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
    if (key.type !== 'public') {
      throw domError('The requested operation is not valid for the provided key', 'InvalidAccessError');
    }
    const curve = String(key.algorithm.namedCurve);
    const hash = hashLabel(alg.hash);
    const digest = ecdsaDigest(curve, hash, true);
    if (digest === null) throw domError('Unrecognized algorithm name', 'NotSupportedError');
    const der = p1363ToDer(signature, curveBytes(curve));
    if (der === null) return false;
    return hostKeyVerify(digest, rawKey(key), data, der);
  }
  if (upper === 'ED25519') {
    if (key.type !== 'public') {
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
  usages: string[],
): { publicKey: CryptoKey; privateKey: CryptoKey } {
  checkGenerateUsages(upper, usages);
  if (isRsa(upper)) {
    const hashName = requireHash(alg);
    if (typeof alg.modulusLength !== 'number') throw new TypeError('Invalid algorithm');
    const exponent = exponentNumber(alg.publicExponent);
    const pkcs8 = hostGenerateRsaKey(alg.modulusLength, exponent);
    if (!pkcs8) throw domError('The operation failed for an operation-specific reason', 'OperationError');
    const [ok, , material, spki] = hostKeyParsePrivate(pkcs8);
    if (!ok) throw domError('The operation failed for an operation-specific reason', 'OperationError');
    const name = registeredName(upper);
    return {
      publicKey: rsaKey('public', spki, name, hashName, true, splitUsages(upper, usages, 'public')),
      privateKey: rsaKey('private', material, name, hashName, extractable, splitUsages(upper, usages, 'private')),
    };
  }
  if (upper === 'ECDSA') {
    const curve = requireCurve(alg);
    const pkcs8 = hostGeneratePrivateKey(curve);
    if (!pkcs8) throw domError('The operation failed for an operation-specific reason', 'OperationError');
    const [ok, , material, spki] = hostKeyParsePrivate(pkcs8);
    if (!ok) throw domError('The operation failed for an operation-specific reason', 'OperationError');
    const algorithm = { name: 'ECDSA', namedCurve: curve };
    return {
      publicKey: createKey('public', true, algorithm, splitUsages(upper, usages, 'public'), spki),
      privateKey: createKey('private', extractable, algorithm, splitUsages(upper, usages, 'private'), material),
    };
  }
  const pkcs8 = hostGeneratePrivateKey('ed25519');
  if (!pkcs8) throw domError('The operation failed for an operation-specific reason', 'OperationError');
  const [ok, , material, spki] = hostKeyParsePrivate(pkcs8);
  if (!ok) throw domError('The operation failed for an operation-specific reason', 'OperationError');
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

// What `SubtleCrypto`'s methods do.
class Operations {
  async digest(algorithm: unknown, data: BufferSource): Promise<ArrayBuffer> {
    const hashAlg = normalizeHashName(algorithm);
    const [ok, errMsg, out] = hostHash(hashAlg, toBytes(data), -1);
    if (!ok) {
      throw domError(errMsg, 'OperationError');
    }
    return bytesToArrayBuffer(out);
  }

  async importKey(
    format: string,
    keyData: unknown,
    algorithm: unknown,
    extractable: boolean,
    keyUsages: string[],
  ): Promise<CryptoKey> {
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    if (isRsa(upper)) return importRsa(format, keyData, alg, extractable, keyUsages);
    if (upper === 'ECDSA') return importEc(format, keyData, alg, extractable, keyUsages);
    if (upper === 'ED25519') return importEd(format, keyData, extractable, keyUsages);
    let raw: Uint8Array;

    if (format === 'raw') {
      raw = toBytes(keyData);
    } else if (format === 'jwk') {
      if (!keyData || typeof keyData !== 'object') {
        throw domError('Invalid JWK', 'DataError');
      }
      const jwk = keyData as Record<string, unknown>;
      if (jwk.kty !== 'oct' || typeof jwk.k !== 'string') {
        throw domError('Unsupported JWK key type', 'DataError');
      }
      raw = Buffer.from(jwk.k, 'base64url');
    } else {
      throw domError(`Unsupported key format: ${format}`, 'NotSupportedError');
    }

    if (upper === 'HMAC') {
      if (raw.length === 0) throw domError('HMAC key cannot be empty', 'DataError');
      const hashName = StringPrototypeToUpperCase(normalizeAlg(alg.hash).name);
      const length = typeof alg.length === 'number' ? alg.length : raw.length * 8;
      return createKey('secret', extractable, { name: 'HMAC', length, hash: { name: hashName } }, keyUsages, raw);
    }
    if (upper === 'AES-GCM' || upper === 'AES-CBC' || upper === 'AES-CTR' || upper === 'AES-KW') {
      const bits = raw.length * 8;
      if (bits !== 128 && bits !== 192 && bits !== 256) {
        throw domError('Invalid key length', 'DataError');
      }
      if (upper === 'AES-KW') checkUsages(upper, 'secret', keyUsages, false);
      return createKey('secret', extractable, { name: upper, length: bits }, keyUsages, raw);
    }
    if (upper === 'PBKDF2' || upper === 'HKDF') {
      if (extractable) {
        throw domError(`${upper} keys must not be extractable`, 'SyntaxError');
      }
      return createKey('secret', false, { name: upper }, keyUsages, raw);
    }
    throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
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
    keyUsages: string[],
  ): Promise<CryptoKey | { publicKey: CryptoKey; privateKey: CryptoKey }> {
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    if (upper === 'AES-GCM' || upper === 'AES-CBC' || upper === 'AES-CTR' || upper === 'AES-KW') {
      const length = Number(alg.length);
      if (length !== 128 && length !== 192 && length !== 256) {
        throw domError('Invalid AES key length', 'OperationError');
      }
      if (upper === 'AES-KW') checkGenerateUsages(upper, keyUsages);
      const [ok, errMsg, bytes] = hostRandomBytes(length / 8);
      if (!ok) throw domError(errMsg, 'OperationError');
      return createKey('secret', extractable, { name: upper, length }, keyUsages, bytes);
    }
    if (upper === 'HMAC') {
      const hashName = StringPrototypeToUpperCase(normalizeAlg(alg.hash).name);
      const defaultLen = hashName === 'SHA-1' || hashName === 'SHA-256' ? 512 : 1024;
      const length = typeof alg.length === 'number' ? alg.length : defaultLen;
      if (length <= 0 || length % 8 !== 0) {
        throw domError('Invalid HMAC key length', 'OperationError');
      }
      const [ok, errMsg, bytes] = hostRandomBytes(length / 8);
      if (!ok) throw domError(errMsg, 'OperationError');
      return createKey('secret', extractable, { name: 'HMAC', length, hash: { name: hashName } }, keyUsages, bytes);
    }
    if (isRsa(upper) || upper === 'ECDSA' || upper === 'ED25519') {
      return generatePair(upper, alg, extractable, keyUsages);
    }
    throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
  }

  async sign(algorithm: unknown, key: CryptoKey, data: BufferSource): Promise<ArrayBuffer> {
    if (!(key instanceof CryptoKey)) throw new TypeError('Invalid CryptoKey');
    checkUsage(key, 'sign');
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    if (upper === 'HMAC') {
      const hashAlg = normalizeHashName(key.algorithm.hash);
      const [ok, errMsg, out] = hostHmac(hashAlg, rawKey(key), toBytes(data));
      if (!ok) throw domError(errMsg, 'OperationError');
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
    checkUsage(key, 'verify');
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    if (upper === 'HMAC') {
      const hashAlg = normalizeHashName(key.algorithm.hash);
      const [ok, errMsg, out] = hostHmac(hashAlg, rawKey(key), toBytes(data));
      if (!ok) throw domError(errMsg, 'OperationError');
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
    checkUsage(key, 'encrypt');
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
      if (!ok) throw domError(errMsg, 'OperationError');
      if (alg.additionalData !== undefined) {
        const [aOk, aErr] = hostCipherSetAAD(id, toBytes(alg.additionalData));
        if (!aOk) throw domError(aErr, 'OperationError');
      }
      const [uOk, uErr, ct] = hostCipherUpdate(id, plain);
      if (!uOk) throw domError(uErr, 'OperationError');
      const [fOk, fErr] = hostCipherFinal(id);
      if (!fOk) throw domError(fErr, 'OperationError');
      const [tOk, tErr, tag] = hostCipherGetAuthTag(id);
      if (!tOk) throw domError(tErr, 'OperationError');
      return concatToArrayBuffer(ct, tag);
    }
    if (upper === 'AES-CBC') {
      const iv = toBytes(alg.iv);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'cbc'), rawKey(key), iv, true, -1);
      if (!ok) throw domError(errMsg, 'OperationError');
      const [uOk, uErr, ct1] = hostCipherUpdate(id, plain);
      if (!uOk) throw domError(uErr, 'OperationError');
      const [fOk, fErr, ct2] = hostCipherFinal(id);
      if (!fOk) throw domError(fErr, 'OperationError');
      return concatToArrayBuffer(ct1, ct2);
    }
    if (upper === 'AES-CTR') {
      const counter = toBytes(alg.counter);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'ctr'), rawKey(key), counter, true, -1);
      if (!ok) throw domError(errMsg, 'OperationError');
      const [uOk, uErr, ct] = hostCipherUpdate(id, plain);
      if (!uOk) throw domError(uErr, 'OperationError');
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
    checkUsage(key, 'decrypt');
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
        throw domError('The operation failed for an operation-specific reason', 'OperationError');
      }
      const ct = input.subarray(0, input.length - tagBytes);
      const tag = input.subarray(input.length - tagBytes);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'gcm'), rawKey(key), iv, false, tagBytes);
      if (!ok) throw domError(errMsg, 'OperationError');
      if (alg.additionalData !== undefined) {
        const [aOk, aErr] = hostCipherSetAAD(id, toBytes(alg.additionalData));
        if (!aOk) throw domError(aErr, 'OperationError');
      }
      const [tOk, , tErr] = hostCipherSetAuthTag(id, tag);
      if (!tOk) throw domError(tErr, 'OperationError');
      const [uOk, uErr, pt] = hostCipherUpdate(id, ct);
      if (!uOk) throw domError(uErr, 'OperationError');
      const [fOk, fErr] = hostCipherFinal(id);
      if (!fOk) throw domError(fErr, 'OperationError');
      return bytesToArrayBuffer(pt);
    }
    if (upper === 'AES-CBC') {
      const iv = toBytes(alg.iv);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'cbc'), rawKey(key), iv, false, -1);
      if (!ok) throw domError(errMsg, 'OperationError');
      const [uOk, uErr, pt1] = hostCipherUpdate(id, input);
      if (!uOk) throw domError(uErr, 'OperationError');
      const [fOk, fErr, pt2] = hostCipherFinal(id);
      if (!fOk) throw domError(fErr, 'OperationError');
      return concatToArrayBuffer(pt1, pt2);
    }
    if (upper === 'AES-CTR') {
      const counter = toBytes(alg.counter);
      const [ok, , errMsg, id] = hostCipherCreate(aesName(bits, 'ctr'), rawKey(key), counter, false, -1);
      if (!ok) throw domError(errMsg, 'OperationError');
      const [uOk, uErr, pt] = hostCipherUpdate(id, input);
      if (!uOk) throw domError(uErr, 'OperationError');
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
    checkUsage(baseKey, 'deriveBits');
    if (typeof length !== 'number' || length < 0 || length % 8 !== 0) {
      throw domError('Invalid length', 'OperationError');
    }
    if (length === 0) return new ArrayBuffer(0);
    const alg = normalizeAlg(algorithm);
    const upper = StringPrototypeToUpperCase(alg.name);
    const hashAlg = normalizeHashName(alg.hash);

    if (upper === 'PBKDF2') {
      const salt = toBytes(alg.salt);
      const iterations = Number(alg.iterations);
      if (!Number.isFinite(iterations) || iterations < 1) {
        throw domError('Invalid iterations', 'OperationError');
      }
      const [ok, errMsg, out] = hostPbkdf2Sync(rawKey(baseKey), salt, iterations, length / 8, hashAlg);
      if (!ok) throw domError(errMsg, 'OperationError');
      return bytesToArrayBuffer(out);
    }
    if (upper === 'HKDF') {
      const salt = toBytes(alg.salt);
      const info = toBytes(alg.info);
      const [ok, errMsg, out] = hostHkdfSync(hashAlg, rawKey(baseKey), salt, info, length / 8);
      if (!ok) throw domError(errMsg, 'OperationError');
      return bytesToArrayBuffer(out);
    }
    throw domError(`Unsupported algorithm: ${alg.name}`, 'NotSupportedError');
  }

  async deriveKey(
    algorithm: unknown,
    baseKey: CryptoKey,
    derivedKeyType: unknown,
    extractable: boolean,
    keyUsages: string[],
  ): Promise<CryptoKey> {
    if (!(baseKey instanceof CryptoKey)) throw new TypeError('Invalid CryptoKey');
    checkUsage(baseKey, 'deriveKey');
    const derivedAlg = normalizeAlg(derivedKeyType);
    const upper = StringPrototypeToUpperCase(derivedAlg.name);
    let bits: number;
    if (upper === 'AES-GCM' || upper === 'AES-CBC' || upper === 'AES-CTR') {
      bits = Number(derivedAlg.length);
    } else if (upper === 'HMAC') {
      const h = StringPrototypeToUpperCase(normalizeAlg(derivedAlg.hash).name);
      bits = typeof derivedAlg.length === 'number' ? derivedAlg.length : (h === 'SHA-1' || h === 'SHA-256' ? 512 : 1024);
    } else {
      throw domError(`Unsupported derived key type: ${derivedAlg.name}`, 'NotSupportedError');
    }
    // Temporarily allow deriveBits internally
    const rawBits = await this.deriveBits(algorithm, createKey(baseKey.type, false, baseKey.algorithm, ['deriveBits'], rawKey(baseKey)), bits);
    return this.importKey('raw', rawBits, derivedAlg, extractable, keyUsages);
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
    const usages = requireUsages(keyUsages, 'unwrapKey', '7th');
    requireWrapping(alg, unwrapper, 'unwrapKey');
    const plain = StringPrototypeToUpperCase(alg.name) === 'AES-KW'
      ? aesKwUnwrap(rawKey(unwrapper), wrapped)
      : new Uint8Array(this.decryptBytes(alg, unwrapper, wrapped));
    return this.importKey(keyFormat, parseWrappedKey(keyFormat, plain), unwrappedKeyAlgorithm, extractable, usages);
  }

  async getPublicKey(key: unknown, keyUsages: unknown): Promise<CryptoKey> {
    const privateKey = requireCryptoKey(key, 'getPublicKey', '1st');
    const usages = requireUsages(keyUsages, 'getPublicKey', '2nd');
    if (privateKey.type !== 'private') {
      throw domError('key must be a private key', privateKey.type === 'secret' ? 'NotSupportedError' : 'InvalidAccessError');
    }
    const name = algorithmName(privateKey);
    if (!isAsymmetric(name)) throw domError('key must be a private key', 'NotSupportedError');
    const allowed = allowedUsages(name, 'public');
    for (let i = 0; i < usages.length; i++) {
      if (!ArrayPrototypeIncludes(allowed, usages[i])) {
        throw domError(`Unsupported key usage for ${registeredName(name)} key`, 'SyntaxError');
      }
    }
    const [ok, , , spki] = hostKeyParsePrivate(rawKey(privateKey));
    if (!ok) throw domError('Invalid keyData', 'DataError');
    return createKey('public', true, privateKey.algorithm, usages, spki);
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
    requireUsages(keyUsages, 'encapsulateKey', '5th');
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
    requireUsages(keyUsages, 'decapsulateKey', '6th');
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
  function generateKey(this: unknown, algorithm: unknown, extractable: boolean, keyUsages: string[]) {
    requireSubtle(this);
    return operations.generateKey(algorithm, extractable, keyUsages);
  },
  function deriveKey(
    this: unknown, algorithm: unknown, baseKey: CryptoKey, derivedKeyType: unknown,
    extractable: boolean, keyUsages: string[],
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
    extractable: boolean, keyUsages: string[],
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
