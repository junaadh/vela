// The CA certificates of `node:tls`: Node's `getCACertificates` and
// `setDefaultCACertificates` (lib/tls.js, MIT: see crates/vela-node/LICENSE),
// with the store of `crypto_context.cc`.

import { Buffer } from 'node:buffer';
import { readFileSync } from 'node:fs';
import { codes } from 'node:internal/errors';
import { getOptionValue } from 'node:internal/options';
import { validateArray, validateString } from 'node:internal/validators';
import { isArrayBufferView } from 'node:internal/util/types';
import { X509Certificate } from 'node:internal/crypto/x509';
import { rootCertificates as hostRootCertificates } from 'vela:node/tls';

const {
  ArrayPrototypePush,
  Error,
  ObjectFreeze,
  SafeSet,
  StringPrototypeSplit,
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

function pemCertificates(text: string): string[] {
  const certs: string[] = [];
  let current = '';
  let inside = false;
  const lines = StringPrototypeSplit(text, '\n');
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (line === '-----BEGIN CERTIFICATE-----') {
      inside = true;
      current = `${line}\n`;
    } else if (inside) {
      current += `${line}\n`;
      if (line === '-----END CERTIFICATE-----') {
        certs.push(current);
        current = '';
        inside = false;
      }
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
  extraCACertificates = ObjectFreeze(pemCertificates(readFileSync(path, 'utf8')));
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
  if (!hasResetDefaultCACertificates) return '';
  const certs = cacheDefaultCACertificates();
  if (certs.length === 0) return EMPTY_CA_STORE;
  return certs.join('\n');
}

export { EMPTY_CA_STORE, cacheDefaultCACertificates, defaultCaPem, getCACertificates, pemCertificates, rootCertificates, setDefaultCACertificates };
