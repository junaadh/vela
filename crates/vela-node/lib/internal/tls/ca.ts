// The CA certificates of `node:tls`: Node's `getCACertificates` and
// `setDefaultCACertificates` (lib/tls.js, MIT: see crates/vela-node/LICENSE),
// with the store of `crypto_context.cc`.

import { Buffer } from 'node:buffer';
import { readFileSync } from 'node:fs';
import { codes } from 'node:internal/errors';
import { getOptionValue } from 'node:internal/options';
import { getSystemErrorMessage } from 'node:internal/util';
import { validateArray, validateString } from 'node:internal/validators';
import { isArrayBufferView } from 'node:internal/util/types';
import { X509Certificate } from 'node:internal/crypto/x509';
import { rootCertificates as hostRootCertificates } from 'vela:node/tls';

const {
  ArrayPrototypeJoin,
  ArrayPrototypePush,
  Error,
  NumberPrototypeToString,
  ObjectFreeze,
  RegExpPrototypeExec,
  SafeSet,
  StringPrototypeSplit,
  StringPrototypePadStart,
  StringPrototypeSlice,
  StringPrototypeToUpperCase,
  StringPrototypeTrimEnd,
} = primordials;

const {
  ERR_CRYPTO_OPERATION_FAILED,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
} = codes;

const rootCertificates: readonly string[] = ObjectFreeze(hostRootCertificates());

// Passed to the TLS host when setDefaultCACertificates([]) replaced the roots.
// An empty ca string still means "use the built-in roots".
const EMPTY_CA_STORE = 'vela-empty-ca-store';
// The first line when others are trusted on top of the built-in roots.
const BUNDLED_CA_STORE = 'vela-bundled-ca-store';

const PEM_BEGIN = /^-----BEGIN (X509 |TRUSTED )?CERTIFICATE-----$/;
const PEM_END = /^-----END (?:X509 |TRUSTED )?CERTIFICATE-----$/;

/**
 * Whether nothing follows the certificate. OpenSSL writes there what a trusted one is good for,
 * which the host does not read: such a one is left out, rather than trusted for everything.
 */
function isOnlyCertificate(base64: string): boolean {
  const der = Buffer.from(base64, 'base64');
  if (der.length < 4) return false;
  if (der[1] < 0x80) return der.length === 2 + der[1];
  const width = der[1] & 0x7f;
  return width > 0 && width <= 4 && der.length === 2 + width + der.readUIntBE(2, width);
}

/** The certificates in `text` under each of OpenSSL's names for one, all under the usual name. */
function pemCertificates(text: string): string[] {
  const certs: string[] = [];
  let body = '';
  let inside = false;
  let trusted = false;
  const lines = StringPrototypeSplit(text, '\n');
  for (let i = 0; i < lines.length; i++) {
    const line = StringPrototypeTrimEnd(lines[i]);
    const begin = RegExpPrototypeExec(PEM_BEGIN, line);
    if (begin !== null) {
      inside = true;
      trusted = begin[1] === 'TRUSTED ';
      body = '';
    } else if (inside && RegExpPrototypeExec(PEM_END, line) !== null) {
      inside = false;
      if (trusted && !isOnlyCertificate(body)) continue;
      ArrayPrototypePush(certs, `-----BEGIN CERTIFICATE-----\n${body}-----END CERTIFICATE-----\n`);
    } else if (inside) {
      body += `${line}\n`;
    }
  }
  return certs;
}

let bundledCACertificates: readonly string[] | undefined;
function cacheBundledCACertificates(): readonly string[] {
  bundledCACertificates ??= rootCertificates;
  return bundledCACertificates;
}

let systemCACertificates: readonly string[] | undefined;
function cacheSystemCACertificates(): readonly string[] {
  systemCACertificates ??= ObjectFreeze(hostRootCertificates());
  return systemCACertificates;
}

let extraCACertificates: readonly string[] | undefined;
function cacheExtraCACertificates(): readonly string[] {
  if (extraCACertificates !== undefined) {
    return extraCACertificates;
  }
  const path = process.env.NODE_EXTRA_CA_CERTS;
  if (path === undefined || path === '') {
    extraCACertificates = ObjectFreeze([]);
    return extraCACertificates;
  }
  let text = '';
  try {
    text = readFileSync(path, 'utf8');
  } catch (error) {
    const { errno, code } = error as { errno?: number; code?: string };
    const number = `80${StringPrototypePadStart(NumberPrototypeToString(-(errno ?? 0), 16), 6, '0')}`;
    const reason = getSystemErrorMessage(errno ?? 0) ?? String(code);
    process._rawDebug(`Warning: Ignoring extra certs from \`${path}\`, load failed: ` +
      `error:${number}:system library::${StringPrototypeToUpperCase(reason[0])}${StringPrototypeSlice(reason, 1)}`);
  }
  extraCACertificates = ObjectFreeze(pemCertificates(text));
  return extraCACertificates;
}

let defaultCACertificates: readonly string[] | undefined;
let hasResetDefaultCACertificates = false;
let userRootCertificates: readonly string[] = ObjectFreeze([]);

function certText(value: string | ArrayBufferView): string {
  if (typeof value === 'string') return value;
  return Buffer.from(value.buffer, value.byteOffset, value.byteLength).toString('latin1');
}

function parseUserCACertificates(certs: readonly unknown[]): string[] {
  const out: string[] = [];
  const seen = new SafeSet<string>();
  for (let i = 0; i < certs.length; i++) {
    const text = certText(certs[i] as string | ArrayBufferView);
    if (text.indexOf('-----BEGIN CERTIFICATE-----') === -1) {
      continue;
    }
    let parsed: X509Certificate;
    try {
      parsed = new X509Certificate(text);
    } catch {
      const err = new Error('Failed to parse certificate') as Error & { code: string };
      err.code = 'ERR_OSSL_PEM_ASN1_LIB';
      throw err;
    }
    if (seen.has(parsed.fingerprint256)) continue;
    seen.add(parsed.fingerprint256);
    ArrayPrototypePush(out, parsed.toString());
  }
  if (certs.length > 0 && out.length === 0) {
    const err = new ERR_CRYPTO_OPERATION_FAILED() as Error & { message: string };
    err.message = 'No valid certificates found in the provided array';
    throw err;
  }
  return out;
}

function cacheDefaultCACertificates(): readonly string[] {
  if (defaultCACertificates !== undefined) {
    return defaultCACertificates;
  }
  if (hasResetDefaultCACertificates) {
    defaultCACertificates = ObjectFreeze(userRootCertificates.slice());
    return defaultCACertificates;
  }
  const certs: string[] = [];
  if (!getOptionValue('--use-openssl-ca')) {
    const bundled = cacheBundledCACertificates();
    for (let i = 0; i < bundled.length; i++) {
      ArrayPrototypePush(certs, bundled[i]);
    }
  }
  if (getOptionValue('--use-system-ca')) {
    const system = cacheSystemCACertificates();
    for (let i = 0; i < system.length; i++) {
      ArrayPrototypePush(certs, system[i]);
    }
  }
  const extra = cacheExtraCACertificates();
  for (let i = 0; i < extra.length; i++) {
    ArrayPrototypePush(certs, extra[i]);
  }
  defaultCACertificates = ObjectFreeze(certs);
  return defaultCACertificates;
}

function getCACertificates(type: string = 'default'): readonly string[] {
  validateString(type, 'type');
  switch (type) {
    case 'default':
      return cacheDefaultCACertificates();
    case 'bundled':
      return cacheBundledCACertificates();
    case 'system':
      return cacheSystemCACertificates();
    case 'extra':
      return cacheExtraCACertificates();
    default:
      throw new ERR_INVALID_ARG_VALUE('type', type);
  }
}

function setDefaultCACertificates(certs: unknown): void {
  validateArray(certs, 'certs');
  const list = certs as readonly unknown[];
  for (let i = 0; i < list.length; i++) {
    const cert = list[i];
    if (typeof cert !== 'string' && !isArrayBufferView(cert)) {
      throw new ERR_INVALID_ARG_TYPE(`certs[${i}]`, ['string', 'ArrayBufferView'], cert);
    }
  }
  userRootCertificates = ObjectFreeze(parseUserCACertificates(list));
  defaultCACertificates = undefined;
  hasResetDefaultCACertificates = true;
}

function defaultCaPem(): string {
  if (!hasResetDefaultCACertificates) {
    const extra = cacheExtraCACertificates();
    return extra.length === 0 ? '' : `${BUNDLED_CA_STORE}\n${ArrayPrototypeJoin(extra, '\n')}`;
  }
  const certs = cacheDefaultCACertificates();
  if (certs.length === 0) return EMPTY_CA_STORE;
  return certs.join('\n');
}

export { BUNDLED_CA_STORE, EMPTY_CA_STORE, cacheDefaultCACertificates, defaultCaPem, getCACertificates, pemCertificates, rootCertificates, setDefaultCACertificates };
