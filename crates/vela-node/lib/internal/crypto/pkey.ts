// What a KeyObject holds, and every way it is written and read: what Node has in C++
// (crypto_keys.cc) over OpenSSL. A public key is kept as its SPKI and a private one as its
// PKCS#8; an RSA-PSS key is kept as a plain RSA one with its parameters beside it.

import { Buffer } from 'node:buffer';
import {
  ecCurve as hostEcCurve,
  ecPoint as hostEcPoint,
  ecPublic as hostEcPublic,
  ecSec1 as hostEcSec1,
  keyParsePrivate as hostKeyParsePrivate,
  keyParsePublic as hostKeyParsePublic,
  randomBytes as hostRandomBytes,
  timingSafeEqual as hostTimingSafeEqual,
  bnModPow,
} from 'vela:node/crypto';
import { bitLength } from 'node:internal/crypto/der';
import * as der from 'node:internal/crypto/der';
import { toExplicit, toNamed } from 'node:internal/crypto/ec_params';
import type { OkpName } from 'node:internal/crypto/der';
import { ecJwk, okpJwk, rsaJwk } from 'node:internal/crypto/asymmetric';

const {
  ArrayPrototypeIncludes,
  ArrayPrototypeJoin,
  ArrayPrototypePush,
  BigInt,
  Error,
  NumberParseInt,
  NumberPrototypeToString,
  ObjectAssign,
  RegExpPrototypeExec,
  StringPrototypePadStart,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeStartsWith,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  StringPrototypeTrim,
  TypeError,
  Uint8Array,
} = primordials;

export type KeyType = 'secret' | 'public' | 'private';
export type KeyFormat = 'pem' | 'der' | 'jwk' | 'raw-public' | 'raw-private' | 'raw-seed';
export type KeyEncodingType = 'pkcs1' | 'pkcs8' | 'spki' | 'sec1';
export type PssParams = { hashAlgorithm: string; mgf1HashAlgorithm: string; saltLength: number };
export type Jwk = { [member: string]: unknown };

export class KeyObjectHandle {
  declare readonly type: KeyType;
  /** The bytes of a secret, the SPKI of a public key, the PKCS#8 of a private one. */
  declare readonly data: Uint8Array;
  declare readonly spki: Uint8Array | null;
  declare readonly kind: string | undefined;
  declare readonly pss: PssParams | undefined;
  /** An EC key that is written with the numbers of its curve, not its name. */
  declare readonly explicit: boolean;

  constructor(type: KeyType, data: Uint8Array, spki: Uint8Array | null, kind?: string, pss?: PssParams,
    explicit = false) {
    this.type = type;
    this.data = data;
    this.spki = spki;
    this.kind = kind;
    this.pss = pss;
    this.explicit = explicit;
  }

  /** The public half of a key. */
  publicHandle(): KeyObjectHandle {
    if (this.type === 'public') return this;
    const spki = this.spki as Uint8Array;
    return new KeyObjectHandle('public', spki, spki, this.kind, this.pss, this.explicit);
  }

  equals(other: KeyObjectHandle): boolean {
    return this.type === other.type && this.kind === other.kind && this.data.length === other.data.length &&
      hostTimingSafeEqual(this.data, other.data);
  }
}

// ---------------------------------------------------------------------------
// Errors, as Node's C++ makes them
// ---------------------------------------------------------------------------

export function codedError(Ctor: ErrorConstructor, code: string, message: string): Error {
  return ObjectAssign(new Ctor(message), { code });
}

export function opensslError(number: string, library: string, reason: string, code: string): Error {
  const message = `error:${number}:${library}::${reason}`;
  return ObjectAssign(new Error(message), { opensslErrorStack: [message], library, reason, code });
}

const unsupported = () => opensslError('1E08010C', 'DECODER routines', 'unsupported', 'ERR_OSSL_UNSUPPORTED');
const badDecrypt = () => opensslError('1C800064', 'Provider routines', 'bad decrypt', 'ERR_OSSL_BAD_DECRYPT');
export const incompatible = () => codedError(Error, 'ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS',
  'The selected key encoding is incompatible with the key type');
const invalidJwk = (message: string) => codedError(TypeError as ErrorConstructor, 'ERR_CRYPTO_INVALID_JWK', message);
export const invalidCurve = () => codedError(TypeError as ErrorConstructor, 'ERR_CRYPTO_INVALID_CURVE',
  'Invalid EC curve name');
const invalidKeyData = () => codedError(TypeError as ErrorConstructor, 'ERR_INVALID_ARG_VALUE', 'Invalid key data');

// ---------------------------------------------------------------------------
// Curves and algorithm identifiers
// ---------------------------------------------------------------------------

/** OpenSSL's name of a curve by either of its names; undefined for one that is not here. */
export function curveName(name: string): string | undefined {
  switch (name) {
    case 'P-256':
    case 'prime256v1': return 'prime256v1';
    case 'P-384':
    case 'secp384r1': return 'secp384r1';
    case 'P-521':
    case 'secp521r1': return 'secp521r1';
    case 'secp256k1': return 'secp256k1';
  }
}

/** The name DER and JWK code here have for a curve, by OpenSSL's. */
export function jwkCurve(curve: string): string {
  switch (curve) {
    case 'prime256v1': return 'P-256';
    case 'secp384r1': return 'P-384';
    case 'secp521r1': return 'P-521';
    default: return curve;
  }
}

const kRsaOid = '2a864886f70d010101';
const kPssOid = '2a864886f70d01010a';
const kMgf1Oid = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x08];
const kEcOid = '2a8648ce3d0201';

function hex(bytes: Uint8Array | number[]): string {
  let out = '';
  for (let i = 0; i < bytes.length; i++) out += StringPrototypePadStart(NumberPrototypeToString(bytes[i], 16), 2, '0');
  return out;
}

function fromHex(text: string): number[] {
  const out: number[] = [];
  for (let i = 0; i < text.length; i += 2) {
    ArrayPrototypePush(out, NumberParseInt(StringPrototypeSlice(text, i, i + 2), 16));
  }
  return out;
}

function kindOfOid(oid: string): string | undefined {
  switch (oid) {
    case kRsaOid: return 'rsa';
    case kPssOid: return 'rsa-pss';
    case kEcOid: return 'ec';
    case '2a864886f70d010301': return 'dh';
    case '2a8648ce380401': return 'dsa';
    case '2b6570': return 'ed25519';
    case '2b6571': return 'ed448';
    case '2b656e': return 'x25519';
    case '2b656f': return 'x448';
  }
}

const kDigestOids: Record<string, string> = {
  '2b0e03021a': 'sha1',
  '608648016503040204': 'sha224',
  '608648016503040201': 'sha256',
  '608648016503040202': 'sha384',
  '608648016503040203': 'sha512',
  '608648016503040205': 'sha512-224',
  '608648016503040206': 'sha512-256',
};

/** The name in the parameters of an RSA-PSS key of a hash, or undefined. */
export function pssDigest(name: string): string | undefined {
  let digest = StringPrototypeToLowerCase(name);
  if (StringPrototypeStartsWith(digest, 'sha-')) digest = `sha${StringPrototypeSlice(digest, 4)}`;
  if (digest === 'sha512/224') return 'sha512-224';
  if (digest === 'sha512/256') return 'sha512-256';
  if (ArrayPrototypeIncludes(['sha1', 'sha224', 'sha256', 'sha384', 'sha512', 'sha512-224', 'sha512-256'], digest)) {
    return digest;
  }
}

function digestIdentifier(name: string): Uint8Array {
  const oids = StringPrototypeSplit(
    'sha1 2b0e03021a sha224 608648016503040204 sha256 608648016503040201 sha384 608648016503040202 ' +
    'sha512 608648016503040203 sha512-224 608648016503040205 sha512-256 608648016503040206', ' ');
  for (let i = 0; i < oids.length; i += 2) {
    if (oids[i] === name) return der.sequence(der.tlv(0x06, fromHex(oids[i + 1])), der.tlv(0x05));
  }
  throw unsupported();
}

// Undefined for parameters that restrict nothing that can be: a negative salt length.
function parsePss(params: der.Item): PssParams | undefined {
  const out = { hashAlgorithm: 'sha1', mgf1HashAlgorithm: 'sha1', saltLength: 20 };
  const fields = der.children(params.body);
  for (let i = 0; i < fields.length; i++) {
    const inner = der.read(fields[i].body);
    if (fields[i].tag === 0xa0) {
      out.hashAlgorithm = kDigestOids[hex(der.read(inner.body).body)];
    } else if (fields[i].tag === 0xa1) {
      out.mgf1HashAlgorithm = kDigestOids[hex(der.read(der.children(inner.body)[1].body).body)];
    } else if (fields[i].tag === 0xa2) {
      if (inner.body[0] & 0x80) return;
      let value = 0;
      for (let n = 0; n < inner.body.length; n++) value = value * 256 + inner.body[n];
      out.saltLength = value;
    }
  }
  return out;
}

function pssIdentifier(pss: PssParams | undefined): Uint8Array {
  const oid = der.tlv(0x06, fromHex(kPssOid));
  if (pss === undefined) return der.sequence(oid);
  const fields: Uint8Array[] = [];
  if (pss.hashAlgorithm !== 'sha1') ArrayPrototypePush(fields, der.tlv(0xa0, digestIdentifier(pss.hashAlgorithm)));
  if (pss.mgf1HashAlgorithm !== 'sha1') {
    const mgf = der.sequence(der.tlv(0x06, kMgf1Oid), digestIdentifier(pss.mgf1HashAlgorithm));
    ArrayPrototypePush(fields, der.tlv(0xa1, mgf));
  }
  if (pss.saltLength !== 20) {
    ArrayPrototypePush(fields, der.tlv(0xa2, der.integer(bigEndian(pss.saltLength))));
  }
  return der.sequence(oid, der.sequence(...fields));
}

function bigEndian(value: number): Uint8Array {
  return new Uint8Array([value >>> 24, (value >>> 16) & 0xff, (value >>> 8) & 0xff, value & 0xff]);
}

// ---------------------------------------------------------------------------
// Keys from their DER
// ---------------------------------------------------------------------------

export function rsaPublic(n: Uint8Array, e: Uint8Array, kind = 'rsa', pss?: PssParams): KeyObjectHandle {
  const spki = der.rsaSpki(n, e);
  return new KeyObjectHandle('public', spki, spki, kind, pss);
}

function rsaPrivate(pkcs1: Uint8Array, kind = 'rsa', pss?: PssParams): KeyObjectHandle {
  const numbers = der.integers(pkcs1);
  if (numbers.length < 9) throw unsupported();
  const pkcs8 = der.sequence(der.integer(new Uint8Array([0])), der.rsaIdentifier(), der.tlv(0x04, pkcs1));
  return new KeyObjectHandle('private', pkcs8, der.rsaSpki(numbers[1], numbers[2]), kind, pss);
}

function fromSpki(given: Uint8Array): KeyObjectHandle {
  const named = toNamed(given);
  const spki = named ?? given;
  const fields = der.children(der.read(spki).body);
  if (fields.length !== 2 || fields[0].tag !== 0x30 || fields[1].tag !== 0x03) throw unsupported();
  const algorithm = der.children(fields[0].body);
  const kind = kindOfOid(hex(algorithm[0].body));
  if (kind === undefined) throw unsupported();
  if (kind === 'rsa' || kind === 'rsa-pss') {
    const numbers = der.integers(der.spkiBits(spki));
    const pss = kind === 'rsa-pss' && algorithm.length > 1 ? parsePss(algorithm[1]) : undefined;
    return rsaPublic(numbers[0], numbers[1], kind, pss);
  }
  if (kind === 'dh' || kind === 'dsa') {
    der.finiteFieldKey(spki, true);
    return new KeyObjectHandle('public', spki, spki, kind);
  }
  const { 0: ok } = hostKeyParsePublic(spki);
  if (!ok) throw unsupported();
  return new KeyObjectHandle('public', spki, spki, kind, undefined, named !== undefined);
}

/** A private key of OpenSSL's own DSA structure: the version, `p, q, g, y` and `x`. */
function dsaPrivate(data: Uint8Array): KeyObjectHandle {
  const { 1: p, 2: q, 3: g, 5: x, length } = der.integers(data);
  if (length !== 6) throw unsupported();
  const parameters = der.sequence(der.integer(p), der.integer(q), der.integer(g));
  return fromPkcs8(der.finiteFieldPkcs8(der.kDsaOid, parameters, x));
}

/** A private key of a PKCS#8 or a SEC1 structure. */
function fromPkcs8(given: Uint8Array): KeyObjectHandle {
  const named = toNamed(given);
  const pkcs8 = named ?? given;
  const fields = der.children(der.read(pkcs8).body);
  if (fields.length >= 3 && fields[1].tag === 0x30 && fields[2].tag === 0x04) {
    const algorithm = der.children(fields[1].body);
    const kind = kindOfOid(hex(algorithm[0].body));
    if (kind === 'rsa') return rsaPrivate(fields[2].body);
    if (kind === 'dh' || kind === 'dsa') {
      const { parameters, numbers, value } = der.finiteFieldKey(pkcs8, false);
      const y = bnModPow(numbers[kind === 'dh' ? 1 : 2], value, numbers[0]);
      if (y === undefined) throw unsupported();
      const spki = der.finiteFieldSpki(kind === 'dh' ? der.kDhOid : der.kDsaOid, parameters, y);
      return new KeyObjectHandle('private', pkcs8, spki, kind);
    }
    if (kind === 'rsa-pss') {
      return rsaPrivate(fields[2].body, kind, algorithm.length > 1 ? parsePss(algorithm[1]) : undefined);
    }
  }
  const { 0: ok, 2: full, 3: spki, 4: meta } = hostKeyParsePrivate(pkcs8);
  if (!ok) throw unsupported();
  const parsed = primordials.JSONParse(meta) as { asymmetricKeyType: string };
  const kind = parsed.asymmetricKeyType;
  // Version 2 of an Edwards or Montgomery key carries the public key too; OpenSSL writes version 1.
  const data = kind === 'ed25519' ? der.okpPkcs8('Ed25519', der.okpScalar(full))
    : kind === 'x25519' ? der.okpPkcs8('X25519', der.okpScalar(full)) : full;
  return new KeyObjectHandle('private', data, spki, kind, undefined, named !== undefined);
}

// A structure that does not fit the bytes it is in, told as OpenSSL tells it.
function checkLength(data: Uint8Array, isPublic: boolean): void {
  if (data.length >= 2 && data[0] === 0x30 && data[1] < 0x80 && data[1] + 2 <= data.length) return;
  if (data.length >= 4 && data[0] === 0x30 && data[1] >= 0x80) return;
  if (isPublic) {
    throw ObjectAssign(new Error('Failed to read asymmetric key'), {
      opensslErrorStack: ['error:0680009B:asn1 encoding routines::too long'],
      library: 'asn1 encoding routines', reason: 'too long', code: 'ERR_OSSL_ASN1_TOO_LONG',
    });
  }
  throw opensslError('0680008E', 'asn1 encoding routines', 'not enough data', 'ERR_OSSL_ASN1_NOT_ENOUGH_DATA');
}

// The DER readers refuse what they cannot read with Web Crypto's errors; OpenSSL has one of
// its own for all of them.
function decoded(read: () => KeyObjectHandle): KeyObjectHandle {
  try {
    return read();
  } catch {
    throw unsupported();
  }
}

// ---------------------------------------------------------------------------
// PEM, and the two ways a private key is encrypted
// ---------------------------------------------------------------------------

type Block = { label: string; cipher: string | null; iv: string; data: Uint8Array };

const kPem = /-----BEGIN ([A-Z0-9 ]+)-----\r?\n([\s\S]*?)-----END \1-----/;

function pemBlock(text: string): Block | null {
  // `openssl ecparam` writes a block that only names the curve before the key's own.
  let found = RegExpPrototypeExec(kPem, text);
  while (found !== null && found[1] === 'EC PARAMETERS') {
    text = StringPrototypeSlice(text, found.index + found[0].length);
    found = RegExpPrototypeExec(kPem, text);
  }
  if (found === null) return null;
  const lines = StringPrototypeSplit(found[2], '\n');
  const body: string[] = [];
  let cipher: string | null = null;
  let iv = '';
  for (let i = 0; i < lines.length; i++) {
    const line = StringPrototypeTrim(lines[i]);
    if (StringPrototypeStartsWith(line, 'DEK-Info:')) {
      const info = StringPrototypeSplit(StringPrototypeTrim(StringPrototypeSlice(line, 9)), ',');
      cipher = info[0];
      iv = info[1];
    } else if (!StringPrototypeStartsWith(line, 'Proc-Type:')) {
      ArrayPrototypePush(body, line);
    }
  }
  return { label: found[1], cipher, iv, data: Buffer.from(ArrayPrototypeJoin(body, ''), 'base64') };
}

function pem(label: string, data: Uint8Array, headers = ''): string {
  const base64 = Buffer.from(data).toString('base64');
  let out = `-----BEGIN ${label}-----\n${headers}`;
  for (let i = 0; i < base64.length; i += 64) out += `${StringPrototypeSlice(base64, i, i + 64)}\n`;
  return `${out}-----END ${label}-----\n`;
}

type CipherInstance = { update(data: Uint8Array): Buffer; final(): Buffer };
type Ciphers = {
  createCipheriv(name: string, key: Uint8Array, iv: Uint8Array): CipherInstance;
  createDecipheriv(name: string, key: Uint8Array, iv: Uint8Array): CipherInstance;
  createHash(name: string): { update(data: Uint8Array): unknown; digest(): Buffer };
  pbkdf2Sync(password: Uint8Array, salt: Uint8Array, iterations: number, length: number, digest: string): Buffer;
};

function ciphers(): Ciphers {
  return require('node:internal/crypto/core') as Ciphers;
}

function run(cipher: CipherInstance, data: Uint8Array): Uint8Array {
  return der.concat([cipher.update(data), cipher.final()]);
}

type CbcCipher = { name: string; size: number; oid: string };

function cbcCipher(name: string): CbcCipher | undefined {
  switch (StringPrototypeToLowerCase(name)) {
    case 'aes128':
    case 'aes-128-cbc': return { name: 'aes-128-cbc', size: 16, oid: '608648016503040102' };
    case 'aes192':
    case 'aes-192-cbc': return { name: 'aes-192-cbc', size: 24, oid: '608648016503040116' };
    case 'aes256':
    case 'aes-256-cbc': return { name: 'aes-256-cbc', size: 32, oid: '60864801650304012a' };
  }
}

// OpenSSL's `EVP_BytesToKey` with MD5 and one round, as traditional PEM has it.
function legacyKey(passphrase: Uint8Array, salt: Uint8Array, size: number): Uint8Array {
  let digest: Uint8Array = new Uint8Array(0);
  let key: Uint8Array = new Uint8Array(0);
  while (key.length < size) {
    const hash = ciphers().createHash('md5');
    hash.update(der.concat([digest, passphrase, salt]));
    digest = hash.digest();
    key = der.concat([key, digest]);
  }
  return der.part(key, 0, size);
}

const kPbes2 = '2a864886f70d01050d';
const kPbkdf2 = '2a864886f70d01050c';

function hmacOfOid(oid: string): string {
  switch (oid) {
    case '2a864886f70d0207': return 'sha1';
    case '2a864886f70d0208': return 'sha224';
    case '2a864886f70d0209': return 'sha256';
    case '2a864886f70d020a': return 'sha384';
    case '2a864886f70d020b': return 'sha512';
    default: throw unsupported();
  }
}

/** Whether `data` is an `EncryptedPrivateKeyInfo`: an identifier and the bytes. */
function isEncryptedPkcs8(data: Uint8Array): boolean {
  if (data[0] !== 0x30) return false;
  const fields = der.children(der.read(data).body);
  return fields.length === 2 && fields[0].tag === 0x30 && fields[1].tag === 0x04;
}

function decryptPkcs8(data: Uint8Array, passphrase: Uint8Array): Uint8Array {
  const fields = der.children(der.read(data).body);
  const algorithm = der.children(fields[0].body);
  if (hex(algorithm[0].body) !== kPbes2) throw unsupported();
  const params = der.children(algorithm[1].body);
  const derivation = der.children(params[0].body);
  if (hex(derivation[0].body) !== kPbkdf2) throw unsupported();
  const inputs = der.children(derivation[1].body);
  let iterations = 0;
  for (let i = 0; i < inputs[1].body.length; i++) iterations = iterations * 256 + inputs[1].body[i];
  let digest = 'sha1';
  const last = inputs[inputs.length - 1];
  if (inputs.length > 2 && last.tag === 0x30) digest = hmacOfOid(hex(der.children(last.body)[0].body));
  const scheme = der.children(params[1].body);
  const oid = hex(scheme[0].body);
  const names = ['aes-128-cbc', 'aes-192-cbc', 'aes-256-cbc'];
  for (let i = 0; i < names.length; i++) {
    const cipher = cbcCipher(names[i]) as CbcCipher;
    if (cipher.oid !== oid) continue;
    const key = ciphers().pbkdf2Sync(passphrase, inputs[0].body, iterations, cipher.size, digest);
    try {
      const plain = run(ciphers().createDecipheriv(cipher.name, key, scheme[1].body), fields[1].body);
      // A wrong passphrase can leave good padding behind.
      if (plain[0] === 0x30) return plain;
    } catch {
      throw badDecrypt();
    }
    throw badDecrypt();
  }
  throw unsupported();
}

function encryptPkcs8(data: Uint8Array, cipher: CbcCipher, passphrase: Uint8Array): Uint8Array {
  const { 2: salt } = hostRandomBytes(16);
  const { 2: iv } = hostRandomBytes(16);
  const key = ciphers().pbkdf2Sync(passphrase, salt, 2048, cipher.size, 'sha256');
  const hmac = der.sequence(der.tlv(0x06, fromHex('2a864886f70d0209')), der.tlv(0x05));
  const derivation = der.sequence(
    der.tlv(0x06, fromHex(kPbkdf2)),
    der.sequence(der.tlv(0x04, salt), der.integer(new Uint8Array([8, 0])), hmac));
  const scheme = der.sequence(der.tlv(0x06, fromHex(cipher.oid)), der.tlv(0x04, iv));
  return der.sequence(
    der.sequence(der.tlv(0x06, fromHex(kPbes2)), der.sequence(derivation, scheme)),
    der.tlv(0x04, run(ciphers().createCipheriv(cipher.name, key, iv), data)));
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

export type KeyInput = {
  data: Uint8Array;
  format: 'pem' | 'der';
  type?: KeyEncodingType;
  passphrase?: Uint8Array | null;
};

export function parsePrivate(input: KeyInput): KeyObjectHandle {
  const { data, passphrase } = input;
  if (input.format === 'der') {
    checkLength(data, false);
    if (input.type === 'pkcs1') return decoded(() => rsaPrivate(data));
    if (input.type === 'pkcs8' && isEncrypted(data)) {
      if (passphrase == null) {
        throw codedError(TypeError as ErrorConstructor, 'ERR_MISSING_PASSPHRASE',
          'Passphrase required for encrypted key');
      }
      const plain = decryptPkcs8(data, passphrase);
      return decoded(() => fromPkcs8(plain));
    }
    return decoded(() => fromPkcs8(data));
  }
  const block = pemBlock(Buffer.from(data).toString('latin1'));
  if (block === null) throw unsupported();
  const encrypted = block.label === 'ENCRYPTED PRIVATE KEY' || block.cipher !== null;
  if (encrypted && passphrase == null) {
    throw opensslError('07880109', 'common libcrypto routines', 'interrupted or cancelled',
      'ERR_OSSL_CRYPTO_INTERRUPTED_OR_CANCELLED');
  }
  let bytes = block.data;
  if (block.label === 'ENCRYPTED PRIVATE KEY') {
    bytes = decryptPkcs8(bytes, passphrase as Uint8Array);
  } else if (block.cipher !== null) {
    const cipher = cbcCipher(block.cipher);
    if (cipher === undefined) throw unsupported();
    const iv = new Uint8Array(fromHex(block.iv));
    const key = legacyKey(passphrase as Uint8Array, der.part(iv, 0, 8), cipher.size);
    try {
      bytes = run(ciphers().createDecipheriv(cipher.name, key, iv), bytes);
    } catch {
      throw badDecrypt();
    }
    if (bytes[0] !== 0x30) throw badDecrypt();
  }
  switch (block.label) {
    // OpenSSL reads what is there, whatever the label says.
    case 'RSA PRIVATE KEY': return decoded(() => der.isPkcs8(bytes) ? fromPkcs8(bytes) : rsaPrivate(bytes));
    case 'DSA PRIVATE KEY': return decoded(() => dsaPrivate(bytes));
    case 'PRIVATE KEY':
    case 'ENCRYPTED PRIVATE KEY':
    case 'EC PRIVATE KEY': return decoded(() => fromPkcs8(bytes));
    default: throw unsupported();
  }
}

function isEncrypted(data: Uint8Array): boolean {
  try {
    return isEncryptedPkcs8(data);
  } catch {
    return false;
  }
}

// OpenSSL's old RSA reader takes a BER `SEQUENCE` of no stated length, ended by two zeros.
function definite(data: Uint8Array): Uint8Array {
  if (data[0] !== 0x30 || data[1] !== 0x80) return data;
  const items: Uint8Array[] = [];
  let rest = der.part(data, 2);
  while (rest[0] !== 0 || rest[1] !== 0) {
    const item = der.read(rest);
    ArrayPrototypePush(items, der.part(rest, 0, item.next));
    rest = der.part(rest, item.next);
  }
  return der.sequence(...items);
}

/** The public key of `input`, which may be a private key or a certificate. */
export function parsePublic(input: KeyInput): KeyObjectHandle {
  const { data } = input;
  if (input.format === 'der') {
    // For PKCS#1 OpenSSL says the same of all it cannot read.
    if (input.type !== 'pkcs1') checkLength(data, true);
    if (input.type === 'spki') return decoded(() => fromSpki(data));
    if (input.type === 'pkcs1') {
      let numbers: Uint8Array[];
      try {
        numbers = der.integers(definite(data));
      } catch {
        throw unsupported();
      }
      // Node takes a PKCS#1 private key for a public one here too.
      // An INTEGER of no bytes is taken, as by the OpenSSL 3 that `process.versions` names.
      if (numbers.length !== 2 && numbers.length < 9) throw unsupported();
      return decoded(() => numbers.length >= 9 ? rsaPrivate(data).publicHandle() : rsaPublic(numbers[0], numbers[1]));
    }
    return parsePrivate(input).publicHandle();
  }
  const block = pemBlock(Buffer.from(data).toString('latin1'));
  if (block === null) throw unsupported();
  switch (block.label) {
    case 'PUBLIC KEY': return decoded(() => fromSpki(block.data));
    case 'RSA PUBLIC KEY': return decoded(() => {
      const numbers = der.integers(block.data);
      return rsaPublic(numbers[0], numbers[1]);
    });
    case 'CERTIFICATE':
    case 'X509 CERTIFICATE':
    case 'TRUSTED CERTIFICATE': {
      const { 0: ok, 2: spki } = hostKeyParsePublic(data);
      if (!ok) throw unsupported();
      return decoded(() => fromSpki(spki));
    }
    default: return parsePrivate(input).publicHandle();
  }
}

function jwkText(jwk: Jwk, name: string, message: string): Uint8Array {
  const value = jwk[name];
  if (typeof value !== 'string') throw invalidJwk(message);
  return Buffer.from(value, 'base64');
}

export function integerOf(bytes: Uint8Array): bigint {
  let value = BigInt(0);
  for (let i = 0; i < bytes.length; i++) value = (value << BigInt(8)) | BigInt(bytes[i]);
  return value;
}

export function fromJwk(jwk: Jwk, type: 'public' | 'private'): KeyObjectHandle {
  const secret = type === 'private';
  const { kty, crv } = jwk;
  if (typeof kty !== 'string') throw invalidJwk('Invalid JWK format');
  if (kty === 'RSA') {
    const read = (name: string) => jwkText(jwk, name, 'Invalid JWK RSA key');
    if (!secret) return rsaPublic(read('n'), read('e'));
    const numbers = [read('n'), read('e'), read('d'), read('p'), read('q'), read('dp'), read('dq'), read('qi')];
    if (integerOf(numbers[0]) !== integerOf(numbers[3]) * integerOf(numbers[4])) throw invalidJwk('Invalid JWK RSA key');
    return rsaPrivate(der.rsaPkcs1(numbers));
  }
  if (kty === 'EC') {
    const curve = typeof crv === 'string' ? curveName(crv) : undefined;
    if (curve === undefined) throw invalidCurve();
    const name = jwkCurve(curve);
    const size = der.curveBytes(name);
    const read = (member: string) => jwkText(jwk, member, 'Invalid JWK EC key');
    const x = read('x');
    const y = read('y');
    if (der.unsigned(x).length > size || der.unsigned(y).length > size) throw invalidJwk('Invalid JWK EC key');
    const point = der.concat([[4], der.padLeft(x, size), der.padLeft(y, size)]);
    if (!hostEcPoint(curve, point, 4)) throw invalidJwk('Invalid JWK EC key');
    const spki = der.ecSpki(name, point);
    if (!secret) return new KeyObjectHandle('public', spki, spki, 'ec');
    const d = read('d');
    if (der.unsigned(d).length > size) throw invalidJwk('Invalid JWK EC key');
    const scalar = der.padLeft(d, size);
    // The private scalar has to be the one of the point.
    const derived = hostEcPublic(curve, scalar, 4);
    if (!derived || Buffer.compare(derived, point) !== 0) throw invalidJwk('Invalid JWK EC key');
    const pkcs8 = der.ecPkcs8(name, scalar, point);
    return new KeyObjectHandle('private', pkcs8, spki, 'ec');
  }
  if (kty === 'OKP') {
    if (crv !== 'Ed25519' && crv !== 'X25519') throw invalidJwk('Invalid JWK OKP key');
    const read = (member: string) => {
      const bytes = jwkText(jwk, member, 'Invalid JWK OKP key');
      if (bytes.length !== 32) throw invalidJwk('Invalid JWK OKP key');
      return bytes;
    };
    const x = read('x');
    return secret ? okpPrivate(crv, read('d')) : okpPublic(crv, x);
  }
  throw invalidJwk(`${kty} is not a supported JWK key type`);
}

function okpPublic(name: OkpName, key: Uint8Array): KeyObjectHandle {
  const spki = der.okpSpki(name, key);
  return new KeyObjectHandle('public', spki, spki, StringPrototypeToLowerCase(name));
}

function okpPrivate(name: OkpName, scalar: Uint8Array): KeyObjectHandle {
  return fromPkcs8(der.okpPkcs8(name, scalar));
}

function knownAsymmetricType(type: string): boolean {
  return ArrayPrototypeIncludes(['rsa', 'rsa-pss', 'dsa', 'dh', 'ec', 'ed25519', 'ed448', 'x25519', 'x448',
    'ml-dsa-44', 'ml-dsa-65', 'ml-dsa-87', 'ml-kem-512', 'ml-kem-768', 'ml-kem-1024'], type) ||
    StringPrototypeStartsWith(type, 'slh-dsa-');
}

/** A key from the bytes of its own, without a structure around them. */
export function fromRaw(
  format: 'raw-public' | 'raw-private' | 'raw-seed',
  data: Uint8Array,
  asymmetricKeyType: string,
  namedCurve: string | null,
): KeyObjectHandle {
  if (!knownAsymmetricType(asymmetricKeyType)) {
    throw codedError(TypeError as ErrorConstructor, 'ERR_INVALID_ARG_VALUE',
      `Invalid asymmetricKeyType: ${StringPrototypeSplit(asymmetricKeyType, '\0')[0]}`);
  }
  if (format === 'raw-seed') throw incompatible();
  if (asymmetricKeyType === 'ed25519' || asymmetricKeyType === 'x25519') {
    const name = asymmetricKeyType === 'ed25519' ? 'Ed25519' : 'X25519';
    if (data.length !== 32) throw invalidKeyData();
    return format === 'raw-public' ? okpPublic(name, data) : okpPrivate(name, data);
  }
  if (asymmetricKeyType !== 'ec') throw incompatible();
  const curve = curveName(namedCurve as string);
  if (curve === undefined) throw invalidCurve();
  const name = jwkCurve(curve);
  if (format === 'raw-public') {
    const point = hostEcPoint(curve, data, 4);
    if (!point) throw invalidKeyData();
    const spki = der.ecSpki(name, point);
    return new KeyObjectHandle('public', spki, spki, 'ec');
  }
  if (data.length !== der.curveBytes(name)) throw invalidKeyData();
  const point = hostEcPublic(curve, data, 4);
  if (!point) throw invalidKeyData();
  return new KeyObjectHandle('private', der.ecPkcs8(name, data, point), der.ecSpki(name, point), 'ec');
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

function isOkp(handle: KeyObjectHandle): boolean {
  return ArrayPrototypeIncludes(['ed25519', 'ed448', 'x25519', 'x448'], handle.kind as string);
}

function isRsa(handle: KeyObjectHandle): boolean {
  return handle.kind === 'rsa' || handle.kind === 'rsa-pss';
}

// A structure of an explicit key as it leaves.
function written(handle: KeyObjectHandle, data: Uint8Array): Uint8Array {
  return handle.explicit ? toExplicit(data, hostEcCurve(handle.spki as Uint8Array)) : data;
}

/** The private key in PKCS#8 as it leaves, which for RSA-PSS names what it is for. */
function outerPkcs8(handle: KeyObjectHandle): Uint8Array {
  if (handle.explicit) return written(handle, handle.data);
  if (handle.kind !== 'rsa-pss') return handle.data;
  const fields = der.children(der.read(handle.data).body);
  return der.sequence(der.integer(new Uint8Array([0])), pssIdentifier(handle.pss), der.tlv(0x04, fields[2].body));
}

function outerSpki(handle: KeyObjectHandle): Uint8Array {
  const spki = handle.spki as Uint8Array;
  if (handle.kind !== 'rsa-pss') return spki;
  return der.sequence(pssIdentifier(handle.pss), der.bitString(der.spkiBits(spki)));
}

export function exportPublic(handle: KeyObjectHandle, format: 'pem' | 'der', type: KeyEncodingType): Buffer | string {
  if (type === 'pkcs1') {
    if (handle.kind !== 'rsa') throw incompatible();
    const bytes = der.spkiBits(handle.spki as Uint8Array);
    return format === 'pem' ? pem('RSA PUBLIC KEY', bytes) : Buffer.from(bytes);
  }
  const bytes = written(handle, outerSpki(handle));
  return format === 'pem' ? pem('PUBLIC KEY', bytes) : Buffer.from(bytes);
}

export function exportPrivate(
  handle: KeyObjectHandle,
  format: 'pem' | 'der',
  type: KeyEncodingType,
  cipherName?: string | null,
  passphrase?: Uint8Array | null,
): Buffer | string {
  let cipher: CbcCipher | undefined;
  if (cipherName != null) {
    cipher = cbcCipher(cipherName);
    if (cipher === undefined) throw codedError(Error, 'ERR_CRYPTO_UNKNOWN_CIPHER', 'Unknown cipher');
  }
  let bytes: Uint8Array;
  let label: string;
  if (type === 'pkcs1') {
    if (handle.kind !== 'rsa') throw incompatible();
    bytes = der.children(der.read(handle.data).body)[2].body;
    label = 'RSA PRIVATE KEY';
  } else if (type === 'sec1') {
    if (handle.kind !== 'ec') throw incompatible();
    const { 0: ok, 1: sec1 } = hostEcSec1(handle.data);
    if (!ok) throw unsupported();
    bytes = written(handle, sec1);
    label = 'EC PRIVATE KEY';
  } else {
    bytes = outerPkcs8(handle);
    label = 'PRIVATE KEY';
    if (cipher !== undefined) {
      bytes = encryptPkcs8(bytes, cipher, passphrase as Uint8Array);
      label = 'ENCRYPTED PRIVATE KEY';
      cipher = undefined;
    }
  }
  let headers = '';
  if (cipher !== undefined) {
    const { 2: iv } = hostRandomBytes(16);
    const key = legacyKey(passphrase as Uint8Array, der.part(iv, 0, 8), cipher.size);
    bytes = run(ciphers().createCipheriv(cipher.name, key, iv), bytes);
    headers = `Proc-Type: 4,ENCRYPTED\nDEK-Info: ${StringPrototypeToUpperCase(cipher.name)},` +
      `${StringPrototypeToUpperCase(hex(iv))}\n\n`;
  }
  return format === 'pem' ? pem(label, bytes, headers) : Buffer.from(bytes);
}

export function exportJwk(handle: KeyObjectHandle): Jwk {
  if (handle.type === 'secret') return { kty: 'oct', k: Buffer.from(handle.data).toString('base64url') };
  const secret = handle.type === 'private';
  const spki = handle.spki as Uint8Array;
  switch (handle.kind) {
    case 'rsa': return rsaJwk(handle.data, secret) as Jwk;
    case 'ec': {
      const curve = hostEcCurve(spki);
      if (curveName(curve) === undefined) {
        throw codedError(Error, 'ERR_CRYPTO_JWK_UNSUPPORTED_CURVE', `Unsupported JWK EC curve: ${curve}.`);
      }
      return ecJwk(jwkCurve(curve), handle.data, spki, secret) as Jwk;
    }
    case 'ed25519': return okpJwk('Ed25519', handle.data, spki, secret) as Jwk;
    case 'x25519': return okpJwk('X25519', handle.data, spki, secret) as Jwk;
    case 'ed448': return okpJwk('Ed448' as OkpName, handle.data, spki, secret) as Jwk;
    case 'x448': return okpJwk('X448' as OkpName, handle.data, spki, secret) as Jwk;
    default:
      throw codedError(Error, 'ERR_CRYPTO_JWK_UNSUPPORTED_KEY_TYPE', 'Unsupported JWK Key Type.');
  }
}

export function exportRawPublic(handle: KeyObjectHandle, form: 'compressed' | 'uncompressed' = 'uncompressed'): Buffer {
  const spki = handle.spki as Uint8Array;
  if (isOkp(handle)) return Buffer.from(der.spkiBits(spki));
  if (handle.kind !== 'ec') throw incompatible();
  const point = hostEcPoint(hostEcCurve(spki), der.spkiBits(spki), form === 'compressed' ? 2 : 4);
  if (!point) throw unsupported();
  return Buffer.from(point);
}

export function exportRawPrivate(handle: KeyObjectHandle): Buffer {
  if (isOkp(handle)) return Buffer.from(der.okpScalar(handle.data));
  if (handle.kind !== 'ec') throw incompatible();
  const size = der.curveBytes(jwkCurve(hostEcCurve(handle.spki as Uint8Array)));
  return Buffer.from(der.padLeft(der.ecScalar(handle.data), size));
}

export function keyDetails(handle: KeyObjectHandle): { [name: string]: unknown } {
  if (isRsa(handle)) {
    const numbers = der.integers(der.spkiBits(handle.spki as Uint8Array));
    const bytes = numbers[0];
    let bits = bytes.length * 8;
    for (let top = bytes[0]; top < 128 && bits > 0; top <<= 1) bits--;
    return { modulusLength: bits, publicExponent: integerOf(numbers[1]), ...handle.pss };
  }
  if (handle.kind === 'ec') return { namedCurve: hostEcCurve(handle.spki as Uint8Array) };
  if (handle.kind === 'dsa') {
    const { numbers } = der.finiteFieldKey(handle.spki as Uint8Array, true);
    return { modulusLength: bitLength(numbers[0]), divisorLength: bitLength(numbers[1]) };
  }
  return {};
}
