// The part of `SecureContext` that Node has in C++ (src/crypto/crypto_context.cc),
// for rustls: it checks what it is given as OpenSSL would, and keeps it as the PEM
// text the handshake takes.

import { Buffer } from 'node:buffer';
import { codes } from 'node:internal/errors';
import { X509Certificate } from 'node:internal/crypto/x509';
import { createPrivateKey } from 'node:internal/crypto/keys';
import { EMPTY_CA_STORE, cacheDefaultCACertificates, defaultCaPem, pemCertificates } from 'node:internal/tls/ca';
import { isRevocationList, parsePfx as hostParsePfx } from 'vela:node/tls';
import { getOptionValue } from 'node:internal/options';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';

const {
  ArrayPrototypeJoin,
  ArrayPrototypePush,
  ArrayPrototypeSome,
  Error,
  RegExpPrototypeExec,
  String,
  StringPrototypeReplace,
  StringPrototypeSplit,
} = primordials;

const {
  ERR_CRYPTO_OPERATION_FAILED,
  ERR_CRYPTO_UNSUPPORTED_OPERATION,
  ERR_INVALID_ARG_TYPE,
  ERR_OUT_OF_RANGE,
  ERR_TLS_INVALID_PROTOCOL_METHOD,
} = codes;

const TLS1_VERSION = 0x0301;
const TLS1_1_VERSION = 0x0302;
const TLS1_2_VERSION = 0x0303;
const TLS1_3_VERSION = 0x0304;

const TLS13_SUITES = [
  'TLS_AES_256_GCM_SHA384',
  'TLS_CHACHA20_POLY1305_SHA256',
  'TLS_AES_128_GCM_SHA256',
  'TLS_AES_128_CCM_SHA256',
  'TLS_AES_128_CCM_8_SHA256',
];

/** The names an OpenSSL cipher string may hold: aliases, and the start of a suite. */
const CIPHER_NAME = /^(?:ALL|COMPLEMENTOF\w+|DEFAULT|HIGH|MEDIUM|LOW|EXPORT|FIPS|SUITEB\w+|[akce]?(?:RSA|DHE?|ECDHE?|ECDSA|DSS|PSK|NULL|DES|3DES|RC4|MD5|SHA1?|SHA256|SHA384|AES\d*|AESGCM|AESCCM8?|CHACHA20|CAMELLIA\d*|ARIA\d*|SEED|IDEA|GOST\w*|SRP|EDH|EECDH|ADH|AECDH|TLSv1(?:\.[0-3])?|SSLv3|CBC))(?:[-+]|$)/;
const CURVE_NAME = /^(?:auto|prime256v1|secp256r1|secp256k1|secp384r1|secp521r1|P-256|P-384|P-521|X25519|X448|brainpool\w+|X25519MLKEM768)$/i;

interface Identity {
  cert: string;
  key: string;
}

function opensslError(library: string, reason: string, code: string, number: string): Error {
  const error = new Error(`error:${number}:${library}::${reason}`) as Error &
    { library: string; reason: string; code: string };
  error.library = library;
  error.reason = reason;
  error.code = code;
  return error;
}

const noCipherMatch = () =>
  opensslError('SSL routines', 'no cipher match', 'ERR_SSL_NO_CIPHER_MATCH', '0A0000B9');

/** SHA-256 of public keys that no chain may hold, on top of the host's list. */
let blockedSPKIs: string[] = [];

function addBlockedSPKIForTesting(hash: unknown): void {
  if (!isArrayBufferView(hash) && !isAnyArrayBuffer(hash)) {
    throw new ERR_INVALID_ARG_TYPE('SPKI hash', ['ArrayBuffer', 'Buffer', 'TypedArray', 'DataView'], hash);
  }
  const bytes = isArrayBufferView(hash) ? Buffer.from(hash.buffer, hash.byteOffset, hash.byteLength) : Buffer.from(hash);
  if (bytes.length !== 32) throw new ERR_OUT_OF_RANGE('SPKI hash', '32 bytes', bytes.length);
  ArrayPrototypePush(blockedSPKIs, bytes.toString('hex'));
}

function clearBlockedSPKIsForTesting(): void {
  blockedSPKIs = [];
}

function text(value: unknown): string {
  if (typeof value === 'string') return value;
  const view = value as ArrayBufferView;
  return Buffer.from(view.buffer, view.byteOffset, view.byteLength).toString('latin1');
}

class NativeSecureContext {
  #min = 0;
  #max = 0;
  #options = 0;
  #suites = '';
  #ciphers = '';
  #rootCerts = false;
  #addedCA: string[] = [];
  #crls: string[] = [];
  #partialChain = false;
  /** A certificate chain, with the key that signs for it once one is given. */
  #certs: Identity[] = [];
  /** Keys that have no certificate. */
  #keys: string[] = [];
  #ticketKeys: Buffer | undefined;

  init(secureProtocol: string | undefined, minVersion: number, maxVersion: number): void {
    let min = minVersion;
    let max = maxVersion || TLS1_3_VERSION;
    if (typeof secureProtocol === 'string') {
      const method = RegExpPrototypeExec(/^(SSLv2|SSLv3|SSLv23|TLS|TLSv1|TLSv1_1|TLSv1_2)(?:_server|_client)?_method$/,
        secureProtocol);
      const family = method === null ? '' : method[1];
      if (family === 'SSLv2') throw new ERR_TLS_INVALID_PROTOCOL_METHOD('SSLv2 methods disabled');
      if (family === 'SSLv3') throw new ERR_TLS_INVALID_PROTOCOL_METHOD('SSLv3 methods disabled');
      if (family === 'SSLv23') {
        max = TLS1_2_VERSION;
      } else if (family === 'TLS') {
        min = 0;
        max = TLS1_3_VERSION;
      } else if (family === 'TLSv1') {
        min = max = TLS1_VERSION;
      } else if (family === 'TLSv1_1') {
        min = max = TLS1_1_VERSION;
      } else if (family === 'TLSv1_2') {
        min = max = TLS1_2_VERSION;
      } else {
        throw new ERR_TLS_INVALID_PROTOCOL_METHOD(`Unknown method: ${secureProtocol}`);
      }
    }
    this.#min = min;
    this.#max = max;
  }

  setOptions(options: number): void {
    this.#options = options;
  }

  getMinProto(): number {
    return this.#min;
  }

  getMaxProto(): number {
    return this.#max;
  }

  setMinProto(version: number): void {
    this.#min = version;
  }

  setCipherSuites(suites: string): void {
    const names = StringPrototypeSplit(suites, ':');
    if (!ArrayPrototypeSome(names, (name: string) => TLS13_SUITES.includes(name))) throw noCipherMatch();
    this.#suites = suites;
  }

  setCiphers(ciphers: string): void {
    const names = StringPrototypeSplit(ciphers, /[:,; ]/);
    const known = (name: string) => RegExpPrototypeExec(/^[-!+]/, name) === null &&
      RegExpPrototypeExec(CIPHER_NAME, StringPrototypeReplace(name, /@.*$/, '')) !== null;
    if (ciphers !== '' && !ArrayPrototypeSome(names, known)) throw noCipherMatch();
    this.#ciphers = ciphers;
  }

  addRootCerts(): void {
    this.#rootCerts = true;
  }

  addCACert(cert: unknown): void {
    const found = pemCertificates(text(cert));
    for (let i = 0; i < found.length; i++) ArrayPrototypePush(this.#addedCA, found[i]);
  }

  setAllowPartialTrustChain(): void {
    this.#partialChain = true;
  }

  setCert(cert: unknown): void {
    const chain = text(cert);
    const found = pemCertificates(chain);
    if (found.length === 0) {
      throw opensslError('PEM routines', 'no start line', 'ERR_OSSL_PEM_NO_START_LINE', '0480006C');
    }
    const type = new X509Certificate(found[0]).publicKey.asymmetricKeyType;
    // A second certificate of one type replaces the first, as in OpenSSL.
    const at = this.#certs.findIndex((one) => new X509Certificate(one.cert).publicKey.asymmetricKeyType === type);
    const identity = { cert: ArrayPrototypeJoin(found, ''), key: '' };
    if (at === -1) ArrayPrototypePush(this.#certs, identity);
    else this.#certs[at] = identity;
  }

  setKey(key: unknown, passphrase?: string): void {
    const parsed = createPrivateKey({
      key: key as string,
      format: 'pem',
      passphrase: passphrase ?? undefined,
    });
    const pem = String(parsed.export({ type: 'pkcs8', format: 'pem' }));
    for (let i = 0; i < this.#certs.length; i++) {
      const cert = new X509Certificate(this.#certs[i].cert);
      if (cert.publicKey.asymmetricKeyType !== parsed.asymmetricKeyType) continue;
      if (!cert.checkPrivateKey(parsed)) {
        throw opensslError('x509 certificate routines', 'key values mismatch',
          'ERR_OSSL_X509_KEY_VALUES_MISMATCH', '05800074');
      }
      this.#certs[i].key = pem;
      return;
    }
    ArrayPrototypePush(this.#keys, pem);
  }

  loadPKCS12(pfx: Buffer, passphrase?: Buffer): void {
    const [ok, code, message, cert, key, ca] = hostParsePfx(pfx, passphrase === undefined ? '' : String(passphrase));
    if (!ok) {
      if (code === 'ERR_CRYPTO_UNSUPPORTED_OPERATION') {
        const error = new ERR_CRYPTO_UNSUPPORTED_OPERATION();
        if (message) error.message = message;
        throw error;
      }
      const error = new Error(message || 'Unable to parse PFX data') as Error & { code?: string };
      if (code) error.code = code;
      throw error;
    }
    if (cert) this.setCert(cert);
    if (key) this.setKey(key);
    if (ca) this.addCACert(ca);
  }

  setSigalgs(_sigalgs: string): void {}

  setECDHCurve(curves: string): void {
    const names = StringPrototypeSplit(curves, ':');
    for (let i = 0; i < names.length; i++) {
      if (RegExpPrototypeExec(CURVE_NAME, names[i]) === null) {
        const error = new ERR_CRYPTO_OPERATION_FAILED();
        error.message = 'Failed to set ECDH curve';
        throw error;
      }
    }
  }

  setDHParam(_dhparam: unknown): string | undefined {
    return undefined;
  }

  addCRL(crl: unknown): void {
    const pem = text(crl);
    if (!isRevocationList(pem)) {
      const error = new ERR_CRYPTO_OPERATION_FAILED();
      error.message = 'Failed to parse CRL';
      throw error;
    }
    ArrayPrototypePush(this.#crls, pem);
  }

  setSessionIdContext(_context: string): void {}

  setTicketKeys(keys: ArrayBufferView): void {
    this.#ticketKeys = Buffer.from(keys.buffer, keys.byteOffset, keys.byteLength);
  }

  setSessionTimeout(_seconds: number): void {}

  setCertificateCompression(_packed: number): void {}

  /** The trusted certificates as the handshake takes them; empty for the built-in roots. */
  caPem(): string {
    const added = this.#addedCA;
    if (this.#rootCerts) {
      if (added.length === 0 && this.#crls.length === 0) return defaultCaPem();
      return ArrayPrototypeJoin([...cacheDefaultCACertificates(), ...added], '\n');
    }
    return added.length === 0 ? EMPTY_CA_STORE : ArrayPrototypeJoin(added, '\n');
  }

  /** How a chain is checked, beyond the trusted certificates. */
  verification(): [crls: string, partialChain: string, systemCA: string, blockedSPKIs: string] {
    return [
      ArrayPrototypeJoin(this.#crls, '\n'),
      this.#partialChain ? '1' : '0',
      getOptionValue('--use-system-ca') ? '1' : '0',
      ArrayPrototypeJoin(blockedSPKIs, ','),
    ];
  }

  /** The certificate chains and their keys, one identity after another. */
  credentials(): { certPem: string; keyPem: string } {
    const certs: string[] = [];
    const keys: string[] = [];
    const unmatched = this.#keys.slice();
    for (const paired of [true, false]) {
      for (const identity of this.#certs) {
        if ((identity.key !== '') !== paired) continue;
        ArrayPrototypePush(certs, identity.cert);
        if (paired) ArrayPrototypePush(keys, identity.key);
      }
    }
    for (const key of unmatched) ArrayPrototypePush(keys, key);
    return {
      certPem: ArrayPrototypeJoin(certs, '\x1e'),
      keyPem: ArrayPrototypeJoin(keys, '\x1e'),
    };
  }

  /** The suites of TLS 1.3 and, on a second line, the cipher string; empty for the defaults. */
  cipherNames(): string {
    if (this.#ciphers === '' && this.#suites === '') return '';
    return `${this.#suites || ArrayPrototypeJoin(TLS13_SUITES, ':')}\n${this.#ciphers}`;
  }

  /** The protocol versions as the handshake names them. */
  versions(): [min: string, max: string] {
    const names: Record<number, string> = {
      [TLS1_VERSION]: 'TLSv1',
      [TLS1_1_VERSION]: 'TLSv1.1',
      [TLS1_2_VERSION]: 'TLSv1.2',
      [TLS1_3_VERSION]: 'TLSv1.3',
    };
    return [names[this.#min] ?? '', names[this.#max] ?? ''];
  }
}

export { NativeSecureContext, addBlockedSPKIForTesting, clearBlockedSPKIsForTesting, TLS1_VERSION, TLS1_1_VERSION, TLS1_2_VERSION, TLS1_3_VERSION };
