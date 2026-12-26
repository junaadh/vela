// Ported from Node.js v26.12.1, lib/internal/crypto/x509.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { ownedBuffer } from 'node:internal/crypto/util';
import { codes } from 'node:internal/errors';
import { customInspectSymbol as kInspect, kEmptyObject } from 'node:internal/util';
import { inspect } from 'node:internal/util/inspect';
import { isArrayBufferView } from 'node:internal/util/types';
import { addHostClass, addHostClone, isMarkedUncloneable, setUntagged } from 'node:internal/uncloneable';
import { validateBoolean, validateObject, validateString } from 'node:internal/validators';
import {
  KeyObject,
  PublicKeyObject,
  getKeyObjectHandle,
  getKeyObjectType,
  isKeyObject,
} from 'node:internal/crypto/keys';
import { parsePublic } from 'node:internal/crypto/pkey';
import {
  x509CheckEmail as hostX509CheckEmail,
  x509CheckHost as hostX509CheckHost,
  x509CheckIP as hostX509CheckIP,
  x509CheckIssued as hostX509CheckIssued,
  x509CheckPrivateKey as hostX509CheckPrivateKey,
  x509Inspect as hostX509Inspect,
  x509ToLegacy as hostX509ToLegacy,
  x509Verify as hostX509Verify,
} from 'vela:node/crypto';

const {
  Date,
  Error,
  JSONParse,
  NumberNaN,
  ObjectAssign,
  ObjectKeys,
  ObjectSetPrototypeOf,
  Uint8Array,
} = primordials;

const {
  ERR_CRYPTO_OPERATION_FAILED,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_THIS,
} = codes;

const X509_CHECK_FLAG_ALWAYS_CHECK_SUBJECT = 1 << 0;
const X509_CHECK_FLAG_NO_WILDCARDS = 1 << 1;
const X509_CHECK_FLAG_NO_PARTIAL_WILDCARDS = 1 << 2;
const X509_CHECK_FLAG_MULTI_LABEL_WILDCARDS = 1 << 3;
const X509_CHECK_FLAG_SINGLE_LABEL_SUBDOMAINS = 1 << 4;
const X509_CHECK_FLAG_NEVER_CHECK_SUBJECT = 1 << 5;

interface X509Meta {
  subject: string;
  issuer: string;
  subjectAltName: string | null;
  sanError: boolean;
  infoAccess: string | null;
  validFrom: string;
  validTo: string;
  validFromMs: number | null;
  validToMs: number | null;
  fingerprint: string;
  fingerprint256: string;
  fingerprint512: string;
  keyUsage: string[] | null;
  serialNumber: string;
  signatureAlgorithm: string | null;
  signatureAlgorithmOid: string;
  pem: string;
  ca: boolean;
  spkiBase64: string;
  spkiValid: boolean;
}

interface X509State {
  der: Buffer;
  derNums: Uint8Array;
  meta: X509Meta;
  issuerCertificate?: X509Certificate;
  publicKey?: PublicKeyObject;
}

let getState: (cert: unknown) => X509State;
export let isX509Certificate: (value: unknown) => value is X509Certificate;

function bufToNums(buf: Uint8Array): Uint8Array {
  return buf;
}

function numsToBuf(nums: Uint8Array): Buffer {
  return Buffer.from(nums.buffer, nums.byteOffset, nums.byteLength);
}

interface X509CheckOptions {
  subject?: string;
  wildcards?: boolean;
  partialWildcards?: boolean;
  multiLabelWildcards?: boolean;
  singleLabelSubdomains?: boolean;
}

function getFlags(options: X509CheckOptions = kEmptyObject): number {
  validateObject(options, 'options');
  const subject = options.subject === undefined ? 'default' : options.subject;
  const wildcards = options.wildcards === undefined ? true : options.wildcards;
  const partialWildcards = options.partialWildcards === undefined ? true : options.partialWildcards;
  const multiLabelWildcards =
    options.multiLabelWildcards === undefined ? false : options.multiLabelWildcards;
  const singleLabelSubdomains =
    options.singleLabelSubdomains === undefined ? false : options.singleLabelSubdomains;

  validateString(subject, 'options.subject');
  validateBoolean(wildcards, 'options.wildcards');
  validateBoolean(partialWildcards, 'options.partialWildcards');
  validateBoolean(multiLabelWildcards, 'options.multiLabelWildcards');
  validateBoolean(singleLabelSubdomains, 'options.singleLabelSubdomains');

  let flags = 0;
  switch (subject) {
    case 'default':
      break;
    case 'always':
      flags |= X509_CHECK_FLAG_ALWAYS_CHECK_SUBJECT;
      break;
    case 'never':
      flags |= X509_CHECK_FLAG_NEVER_CHECK_SUBJECT;
      break;
    default:
      throw new ERR_INVALID_ARG_VALUE('options.subject', subject);
  }
  if (!wildcards) flags |= X509_CHECK_FLAG_NO_WILDCARDS;
  if (!partialWildcards) flags |= X509_CHECK_FLAG_NO_PARTIAL_WILDCARDS;
  if (multiLabelWildcards) flags |= X509_CHECK_FLAG_MULTI_LABEL_WILDCARDS;
  if (singleLabelSubdomains) flags |= X509_CHECK_FLAG_SINGLE_LABEL_SUBDOMAINS;
  return flags;
}

function toNullProtoObject(obj: Record<string, unknown>): Record<string, unknown> {
  const out = ObjectAssign({ __proto__: null }, obj);
  ObjectSetPrototypeOf(out, null);
  return out;
}

export function normalizeLegacyCert(rawObj: Record<string, unknown>): Record<string, unknown> {
  const cert = ObjectAssign({}, rawObj);
  if (cert.subject && typeof cert.subject === 'object') {
    cert.subject = toNullProtoObject(cert.subject as Record<string, unknown>);
  }
  if (cert.issuer && typeof cert.issuer === 'object') {
    cert.issuer = toNullProtoObject(cert.issuer as Record<string, unknown>);
  }
  if (cert.infoAccess && typeof cert.infoAccess === 'object') {
    cert.infoAccess = toNullProtoObject(cert.infoAccess as Record<string, unknown>);
  }
  if (typeof cert.rawBase64 === 'string') {
    cert.raw = ownedBuffer(Buffer.from(cert.rawBase64, 'base64'));
    delete cert.rawBase64;
  }
  if (typeof cert.pubkeyBase64 === 'string') {
    cert.pubkey = ownedBuffer(Buffer.from(cert.pubkeyBase64, 'base64'));
    delete cert.pubkeyBase64;
  }
  return cert;
}

export class X509Certificate {
  readonly #state: X509State;

  static {
    isX509Certificate = (value): value is X509Certificate =>
      value !== null && typeof value === 'object' && #state in value;
    getState = (cert) => {
      if (!isX509Certificate(cert)) throw new ERR_INVALID_THIS('X509Certificate');
      return cert.#state;
    };
  }

  constructor(buffer: string | ArrayBufferView, issuerCertificate?: X509Certificate) {
    let buf: Uint8Array;
    if (typeof buffer === 'string') {
      buf = Buffer.from(buffer);
    } else if (isArrayBufferView(buffer)) {
      buf = Buffer.isBuffer(buffer)
        ? buffer
        : Buffer.from(buffer.buffer, buffer.byteOffset, buffer.byteLength);
    } else {
      throw new ERR_INVALID_ARG_TYPE(
        'buffer',
        ['string', 'Buffer', 'TypedArray', 'DataView'],
        buffer,
      );
    }

    const [ok, errMsg, derNums, metaJson] = hostX509Inspect(bufToNums(buf));
    if (!ok) {
      throw new Error(errMsg || 'Failed to parse X509Certificate');
    }
    const meta = JSONParse(metaJson) as X509Meta;
    const der = numsToBuf(derNums);
    this.#state = {
      der,
      derNums,
      meta,
      issuerCertificate,
    };
  }

  [kInspect](depth: number, options: Record<string, unknown>): unknown {
    const { meta } = getState(this);
    if (depth < 0) return this;
    const opts = ObjectAssign({}, options, {
      depth: options.depth == null ? null : (options.depth as number) - 1,
    });
    return `X509Certificate ${inspect(
      {
        subject: meta.subject,
        subjectAltName: meta.sanError ? undefined : (meta.subjectAltName ?? undefined),
        issuer: meta.issuer,
        infoAccess: meta.infoAccess ?? undefined,
        validFrom: meta.validFrom,
        validTo: meta.validTo,
        validFromDate: meta.validFromMs === null ? new Date(NumberNaN) : new Date(meta.validFromMs),
        validToDate: meta.validToMs === null ? new Date(NumberNaN) : new Date(meta.validToMs),
        fingerprint: meta.fingerprint,
        fingerprint256: meta.fingerprint256,
        fingerprint512: meta.fingerprint512,
        keyUsage: meta.keyUsage ? meta.keyUsage.slice() : undefined,
        serialNumber: meta.serialNumber,
        signatureAlgorithm: meta.signatureAlgorithm ?? undefined,
        signatureAlgorithmOid: meta.signatureAlgorithmOid,
      },
      opts,
    )}`;
  }

  get subject(): string {
    return getState(this).meta.subject;
  }

  get subjectAltName(): string | undefined {
    const { meta } = getState(this);
    if (meta.sanError) {
      throw new ERR_CRYPTO_OPERATION_FAILED();
    }
    return meta.subjectAltName ?? undefined;
  }

  get issuer(): string {
    return getState(this).meta.issuer;
  }

  get issuerCertificate(): X509Certificate | undefined {
    return getState(this).issuerCertificate;
  }

  get infoAccess(): string | undefined {
    return getState(this).meta.infoAccess ?? undefined;
  }

  get validFrom(): string {
    return getState(this).meta.validFrom;
  }

  get validTo(): string {
    return getState(this).meta.validTo;
  }

  get validFromDate(): Date {
    const ms = getState(this).meta.validFromMs;
    return ms === null ? new Date(NumberNaN) : new Date(ms);
  }

  get validToDate(): Date {
    const ms = getState(this).meta.validToMs;
    return ms === null ? new Date(NumberNaN) : new Date(ms);
  }

  get fingerprint(): string {
    return getState(this).meta.fingerprint;
  }

  get fingerprint256(): string {
    return getState(this).meta.fingerprint256;
  }

  get fingerprint512(): string {
    return getState(this).meta.fingerprint512;
  }

  get keyUsage(): string[] | undefined {
    const ku = getState(this).meta.keyUsage;
    return ku ? ku.slice() : undefined;
  }

  get serialNumber(): string {
    return getState(this).meta.serialNumber;
  }

  get signatureAlgorithm(): string | undefined {
    return getState(this).meta.signatureAlgorithm ?? undefined;
  }

  get signatureAlgorithmOid(): string {
    return getState(this).meta.signatureAlgorithmOid;
  }

  get raw(): Buffer {
    return ownedBuffer(getState(this).der);
  }

  get publicKey(): PublicKeyObject {
    const state = getState(this);
    if (state.publicKey !== undefined) {
      return state.publicKey;
    }
    if (!state.meta.spkiValid) {
      throw new Error('decode error');
    }
    const spkiBuf = Buffer.from(state.meta.spkiBase64, 'base64');
    state.publicKey = new PublicKeyObject(parsePublic({ data: spkiBuf, format: 'der', type: 'spki' }));
    return state.publicKey;
  }

  get ca(): boolean {
    return getState(this).meta.ca;
  }

  toString(): string {
    return getState(this).meta.pem;
  }

  toJSON(): string {
    return getState(this).meta.pem;
  }

  checkHost(name: string, options?: Record<string, unknown>): string | undefined {
    const state = getState(this);
    validateString(name, 'name');
    const flags = getFlags(options);
    const [ok, errCode, matched] = hostX509CheckHost(state.derNums, name, flags);
    if (!ok) {
      if (errCode === 'ERR_INVALID_ARG_VALUE') {
        throw new ERR_INVALID_ARG_VALUE('name', name);
      }
      throw new Error(errCode || 'checkHost failed');
    }
    return matched || undefined;
  }

  checkEmail(email: string, options?: Record<string, unknown>): string | undefined {
    const state = getState(this);
    validateString(email, 'email');
    const flags = getFlags(options);
    const [ok, errCode, matched] = hostX509CheckEmail(state.derNums, email, flags);
    if (!ok) {
      if (errCode === 'ERR_INVALID_ARG_VALUE') {
        throw new ERR_INVALID_ARG_VALUE('email', email);
      }
      throw new Error(errCode || 'checkEmail failed');
    }
    return matched || undefined;
  }

  checkIP(ip: string, options?: Record<string, unknown>): string | undefined {
    const state = getState(this);
    validateString(ip, 'ip');
    getFlags(options);
    const [ok, errCode, matched] = hostX509CheckIP(state.derNums, ip);
    if (!ok) {
      if (errCode === 'ERR_INVALID_ARG_VALUE') {
        throw new ERR_INVALID_ARG_VALUE('ip', ip);
      }
      throw new Error(errCode || 'checkIP failed');
    }
    return matched || undefined;
  }

  checkIssued(otherCert: unknown): boolean {
    const state = getState(this);
    if (!isX509Certificate(otherCert)) {
      throw new ERR_INVALID_ARG_TYPE('otherCert', 'X509Certificate', otherCert);
    }
    const otherState = getState(otherCert);
    return hostX509CheckIssued(state.derNums, otherState.derNums);
  }

  checkPrivateKey(pkey: unknown): boolean {
    const state = getState(this);
    if (!isKeyObject(pkey)) {
      throw new ERR_INVALID_ARG_TYPE('pkey', 'KeyObject', pkey);
    }
    if (getKeyObjectType(pkey) !== 'private') {
      throw new ERR_INVALID_ARG_VALUE('pkey', pkey);
    }
    const spki = getKeyObjectHandle(pkey as KeyObject).spki;
    if (!spki) return false;
    return hostX509CheckPrivateKey(state.derNums, bufToNums(spki));
  }

  verify(pkey: unknown): boolean {
    const state = getState(this);
    if (!isKeyObject(pkey)) {
      throw new ERR_INVALID_ARG_TYPE('pkey', 'KeyObject', pkey);
    }
    if (getKeyObjectType(pkey) !== 'public') {
      throw new ERR_INVALID_ARG_VALUE('pkey', pkey);
    }
    const spki = getKeyObjectHandle(pkey as KeyObject).spki;
    if (!spki) return false;
    return hostX509Verify(state.derNums, bufToNums(spki));
  }

  toLegacyObject(): Record<string, unknown> {
    const state = getState(this);
    const [ok, errMsg, json] = hostX509ToLegacy(state.derNums);
    if (!ok) {
      throw new Error(errMsg || 'Failed to convert certificate');
    }
    const rawObj = JSONParse(json) as Record<string, unknown>;
    const legacy = normalizeLegacyCert(rawObj);
    if (state.issuerCertificate) {
      legacy.issuerCertificate = state.issuerCertificate.toLegacyObject();
    }
    // Keep property keys deterministic
    void ObjectKeys(legacy);
    return legacy;
  }
}

addHostClass(X509Certificate);
setUntagged(X509Certificate.prototype);
// One that is marked is refused, unlike a key.
addHostClone((value) => isX509Certificate(value) && !isMarkedUncloneable(value) ? cloneX509Certificate(value) : undefined);

/** The certificate and those of its issuers that it holds, each in bytes of its own. */
export function certificateChain(cert: X509Certificate): Uint8Array[] {
  const chain: Uint8Array[] = [];
  for (let at: X509Certificate | undefined = cert; at !== undefined; at = getState(at).issuerCertificate) {
    chain[chain.length] = new Uint8Array(getState(at).der);
  }
  return chain;
}

export function certificateOf(chain: Uint8Array[]): X509Certificate {
  let cert = new X509Certificate(chain[chain.length - 1]);
  for (let i = chain.length - 2; i >= 0; i--) cert = new X509Certificate(chain[i], cert);
  return cert;
}

export function cloneX509Certificate(cert: X509Certificate): X509Certificate {
  return certificateOf(certificateChain(cert));
}

export default {
  X509Certificate,
  isX509Certificate,
  cloneX509Certificate,
  normalizeLegacyCert,
};
