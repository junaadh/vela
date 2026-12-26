// Ported from Node.js v26.12.1, lib/internal/tls/common.js (MIT: see crates/vela-node/LICENSE).
// In `translatePeerCertificate` issuer and subject strings are left as supplied.

import { codes } from 'node:internal/errors';
import { kEmptyObject } from 'node:internal/util';
import { validateInteger } from 'node:internal/validators';
import { NativeSecureContext, TLS1_VERSION, TLS1_1_VERSION, TLS1_2_VERSION, TLS1_3_VERSION } from 'node:internal/tls/native-context';
import { configSecureContext, type ContextOptions, type Defaults } from 'node:internal/tls/secure-context';

const {
  ObjectCreate,
  ObjectKeys,
  ReflectConstruct,
  StringPrototypeSlice,
  StringPrototypeSplit,
  Object,
} = primordials;

const {
  ERR_TLS_INVALID_PROTOCOL_VERSION,
  ERR_TLS_PROTOCOL_VERSION_CONFLICT,
} = codes;

const SSL_OP_CIPHER_SERVER_PREFERENCE = 0x00400000;

/** The `tls` module's exports, whose defaults a program may change. */
interface TlsDefaults extends Defaults {
  DEFAULT_MIN_VERSION: string;
  DEFAULT_MAX_VERSION: string;
}

let tls: TlsDefaults;

/** `node:tls` hands over its exports, which this module cannot import: it is one of them. */
function bindTls(exports: TlsDefaults): void {
  tls = exports;
}

function toV(which: string, v: unknown, def: string): number {
  v ??= def;
  if (v === 'TLSv1') return TLS1_VERSION;
  if (v === 'TLSv1.1') return TLS1_1_VERSION;
  if (v === 'TLSv1.2') return TLS1_2_VERSION;
  if (v === 'TLSv1.3') return TLS1_3_VERSION;
  throw new ERR_TLS_INVALID_PROTOCOL_VERSION(v, which);
}

class SecureContextClass {
  /** Nothing once the one connection it was for is gone. */
  context: NativeSecureContext | null;
  declare singleUse?: boolean;

  constructor(secureProtocol?: string, secureOptions?: number, minVersion?: unknown, maxVersion?: unknown) {
    if (secureProtocol) {
      if (minVersion != null) {
        throw new ERR_TLS_PROTOCOL_VERSION_CONFLICT(minVersion, secureProtocol);
      }
      if (maxVersion != null) {
        throw new ERR_TLS_PROTOCOL_VERSION_CONFLICT(maxVersion, secureProtocol);
      }
    }

    const minV = toV('minimum', minVersion, tls.DEFAULT_MIN_VERSION);
    const maxV = toV('maximum', maxVersion, tls.DEFAULT_MAX_VERSION);

    const context = this.context = new NativeSecureContext();
    context.init(secureProtocol, minV, maxV);

    if (secureOptions) {
      validateInteger(secureOptions, 'secureOptions');
      context.setOptions(secureOptions);
    }
  }
}

function SecureContext(this: unknown, ...args: ConstructorParameters<typeof SecureContextClass>): SecureContextClass {
  return ReflectConstruct(SecureContextClass, args, new.target ?? SecureContextClass) as SecureContextClass;
}
SecureContext.prototype = SecureContextClass.prototype;

function createSecureContext(given?: object): SecureContextClass {
  const options = (given || kEmptyObject) as ContextOptions;
  const {
    honorCipherOrder,
    minVersion,
    maxVersion,
    secureProtocol,
    singleUse,
  } = options;

  let secureOptions = options.secureOptions as number | undefined;

  if (honorCipherOrder) {
    secureOptions = (secureOptions as number) | SSL_OP_CIPHER_SERVER_PREFERENCE;
  }

  const c = new SecureContextClass(secureProtocol as string | undefined, secureOptions, minVersion, maxVersion);

  configSecureContext(c.context!, options, tls);

  // A single-use context belongs to exactly one connection.
  if (singleUse) {
    c.singleUse = true;
  }

  return c;
}

function parseInfoAccess(input: string): Record<string, string[]> {
  const out: Record<string, string[]> = ObjectCreate(null);
  const lines = StringPrototypeSplit(input, '\n');
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (line === '') continue;
    const colon = line.indexOf(':');
    if (colon < 0) continue;
    const key = StringPrototypeSlice(line, 0, colon);
    const value = StringPrototypeSlice(line, colon + 1);
    const existing = out[key];
    if (existing === undefined) {
      out[key] = [value];
    } else {
      existing.push(value);
    }
  }
  return out;
}

function translatePeerCertificate(c: unknown): unknown {
  if (!c) return null;
  if (typeof c !== 'object') return c;
  const input = c as Record<string, unknown>;
  const out: Record<string, unknown> = {};
  const keys = ObjectKeys(input);
  for (let i = 0; i < keys.length; i++) {
    out[keys[i]] = input[keys[i]];
  }
  if (Object.hasOwn(input, 'issuerCertificate')) {
    const issuer = input.issuerCertificate;
    if (issuer == null || issuer === '') {
      out.issuerCertificate = null;
    } else if (issuer === input) {
      out.issuerCertificate = input;
    } else {
      out.issuerCertificate = translatePeerCertificate(issuer);
    }
  }
  if (Object.hasOwn(input, 'infoAccess')) {
    const info = input.infoAccess;
    if (info == null) {
      out.infoAccess = null;
    } else if (info === '') {
      out.infoAccess = ObjectCreate(null);
    } else if (typeof info === 'string') {
      out.infoAccess = parseInfoAccess(info);
    }
  }
  return out;
}

const common = { SecureContext, createSecureContext, translatePeerCertificate };

export {
  SecureContext,
  SecureContextClass,
  bindTls,
  createSecureContext,
  translatePeerCertificate,
  common as 'module.exports',
};
export default common;
