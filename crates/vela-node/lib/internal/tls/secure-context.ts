// Ported from Node.js v26.12.1, lib/internal/tls/secure-context.js (MIT: see crates/vela-node/LICENSE).

import { codes } from 'node:internal/errors';
import { kEmptyObject } from 'node:internal/util';
import { isArrayBufferView } from 'node:internal/util/types';
import { validateArray, validateBuffer, validateInt32, validateObject, validateString } from 'node:internal/validators';
import { Buffer } from 'node:buffer';
import { getOptionValue } from 'node:internal/options';
import { type NativeSecureContext, TLS1_2_VERSION, TLS1_3_VERSION } from 'node:internal/tls/native-context';

const {
  ArrayIsArray,
  ArrayPrototypeFilter,
  ArrayPrototypeForEach,
  ArrayPrototypeJoin,
  StringPrototypeSplit,
  StringPrototypeStartsWith,
} = primordials;

const {
  ERR_CRYPTO_CUSTOM_ENGINE_NOT_SUPPORTED,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
} = codes;

/** The options of a context, as given. */
type ContextOptions = Record<string, unknown>;

/** What `tls.DEFAULT_CIPHERS` and `tls.DEFAULT_ECDH_CURVE` hold now. */
interface Defaults {
  DEFAULT_CIPHERS: string;
  DEFAULT_ECDH_CURVE: string;
}

function toBuf(value: unknown): Buffer {
  return (typeof value === 'string' ? Buffer.from(value) : value) as Buffer;
}

function addCACerts(context: NativeSecureContext, certs: readonly unknown[], name: string): void {
  ArrayPrototypeForEach(certs, (cert: unknown) => {
    validateKeyOrCertOption(name, cert);
    context.addCACert(cert);
  });
}

function setCerts(context: NativeSecureContext, certs: readonly unknown[], name: string): void {
  ArrayPrototypeForEach(certs, (cert: unknown) => {
    validateKeyOrCertOption(name, cert);
    context.setCert(cert);
  });
}

function validateKeyOrCertOption(name: string, value: unknown): void {
  if (typeof value !== 'string' && !isArrayBufferView(value)) {
    throw new ERR_INVALID_ARG_TYPE(name, ['string', 'Buffer', 'TypedArray', 'DataView'], value);
  }
}

function setKey(context: NativeSecureContext, key: unknown, passphrase: unknown, name: string): void {
  validateKeyOrCertOption(`${name}.key`, key);
  if (passphrase !== undefined && passphrase !== null) {
    validateString(passphrase, `${name}.passphrase`);
  }
  context.setKey(key, passphrase as string | undefined);
}

function processCiphers(ciphers: string | undefined | null, name: string, defaults: Defaults) {
  const names = StringPrototypeSplit(ciphers || defaults.DEFAULT_CIPHERS, ':');
  const isSuite = (cipher: string) =>
    StringPrototypeStartsWith(cipher, 'TLS_') || StringPrototypeStartsWith(cipher, '!TLS_');
  const cipherList = ArrayPrototypeJoin(
    ArrayPrototypeFilter(names, (cipher: string) => cipher.length !== 0 && !isSuite(cipher)), ':');
  const cipherSuites = ArrayPrototypeJoin(
    ArrayPrototypeFilter(names, (cipher: string) => cipher.length !== 0 && isSuite(cipher)), ':');

  // Specifying empty cipher suites for both TLS1.2 and TLS1.3 is invalid, its
  // not possible to handshake with no suites.
  if (cipherSuites === '' && cipherList === '') {
    throw new ERR_INVALID_ARG_VALUE(name, names);
  }

  return { cipherList, cipherSuites };
}

function configSecureContext(
  context: NativeSecureContext,
  options: ContextOptions = kEmptyObject as ContextOptions,
  defaults: Defaults,
  name = 'options',
): void {
  validateObject(options, name);

  const {
    allowPartialTrustChain,
    ca,
    cert,
    certificateCompression,
    ciphers = getOptionValue('--tls-cipher-list'),
    clientCertEngine,
    crl,
    dhparam,
    ecdhCurve = defaults.DEFAULT_ECDH_CURVE || 'auto',
    key,
    passphrase,
    pfx,
    privateKeyIdentifier,
    privateKeyEngine,
    sessionIdContext,
    sessionTimeout,
    sigalgs,
    ticketKeys,
  } = options;

  // Set the cipher list and cipher suite before anything else because
  // @SECLEVEL=<n> changes the security level and that affects subsequent
  // operations.
  if (ciphers !== undefined && ciphers !== null) {
    validateString(ciphers, `${name}.ciphers`);
  }

  // Ciphers the program did not choose are left to the handshake's defaults.
  const chosen = options.ciphers !== undefined || defaults.DEFAULT_CIPHERS !== getOptionValue('--tls-cipher-list');
  const { cipherList, cipherSuites } =
    processCiphers(ciphers as string | undefined, `${name}.ciphers`, defaults);

  if (chosen) {
    if (cipherSuites !== '') context.setCipherSuites(cipherSuites);
    context.setCiphers(cipherList);
  }

  if (cipherList === '' &&
      context.getMinProto() < TLS1_3_VERSION &&
      context.getMaxProto() > TLS1_2_VERSION) {
    context.setMinProto(TLS1_3_VERSION);
  }

  // Add CA before the cert to be able to load cert's issuer in C++ code.
  // NOTE(@jasnell): ca, cert, and key are permitted to be falsy, so do not
  // change the checks to !== undefined checks.
  if (ca) {
    addCACerts(context, ArrayIsArray(ca) ? ca as unknown[] : [ca], `${name}.ca`);
  } else {
    context.addRootCerts();
  }

  if (allowPartialTrustChain) {
    context.setAllowPartialTrustChain();
  }

  if (cert) {
    setCerts(context, ArrayIsArray(cert) ? cert as unknown[] : [cert], `${name}.cert`);
  }

  // Set the key after the cert.
  if (key) {
    if (ArrayIsArray(key)) {
      const keys = key as unknown[];
      for (let i = 0; i < keys.length; ++i) {
        const val = keys[i] as { pem?: unknown; passphrase?: unknown };
        const pem = (val?.pem !== undefined ? val.pem : val);
        const pass = (val?.passphrase !== undefined ? val.passphrase : passphrase);
        setKey(context, pem, pass, name);
      }
    } else {
      setKey(context, key, passphrase, name);
    }
  }

  if (certificateCompression != null) {
    validateArray(certificateCompression, `${name}.certificateCompression`);
    const algorithms = certificateCompression as unknown[];
    if (algorithms.length > 0) {
      if (algorithms.length > 3) {
        throw new ERR_INVALID_ARG_VALUE(
          `${name}.certificateCompression`, algorithms, 'can specify at most 3 algorithms');
      }
      let packed = algorithms.length;
      for (let i = 0; i < algorithms.length; i++) {
        const algoName = algorithms[i];
        let id;
        if (algoName === 'zlib') id = 1;
        else if (algoName === 'brotli') id = 2;
        else if (algoName === 'zstd') id = 3;
        else {
          throw new ERR_INVALID_ARG_VALUE(
            `${name}.certificateCompression[${i}]`, algoName, "must be 'zlib', 'brotli', or 'zstd'");
        }
        packed |= id << (8 * (i + 1));
      }
      context.setCertificateCompression(packed);
    }
  }

  if (sigalgs !== undefined && sigalgs !== null) {
    validateString(sigalgs, `${name}.sigalgs`);

    if (sigalgs === '') {
      throw new ERR_INVALID_ARG_VALUE(`${name}.sigalgs`, sigalgs);
    }

    context.setSigalgs(sigalgs as string);
  }

  if (privateKeyIdentifier !== undefined && privateKeyIdentifier !== null) {
    if (privateKeyEngine === undefined || privateKeyEngine === null) {
      // Engine is required when privateKeyIdentifier is present
      throw new ERR_INVALID_ARG_VALUE(`${name}.privateKeyEngine`, privateKeyEngine);
    }
    if (key) {
      // Both data key and engine key can't be set at the same time
      throw new ERR_INVALID_ARG_VALUE(`${name}.privateKeyIdentifier`, privateKeyIdentifier);
    }

    if (typeof privateKeyIdentifier === 'string' && typeof privateKeyEngine === 'string') {
      throw new ERR_CRYPTO_CUSTOM_ENGINE_NOT_SUPPORTED();
    } else if (typeof privateKeyIdentifier !== 'string') {
      throw new ERR_INVALID_ARG_TYPE(
        `${name}.privateKeyIdentifier`, ['string', 'null', 'undefined'], privateKeyIdentifier);
    } else {
      throw new ERR_INVALID_ARG_TYPE(
        `${name}.privateKeyEngine`, ['string', 'null', 'undefined'], privateKeyEngine);
    }
  }

  validateString(ecdhCurve, `${name}.ecdhCurve`);
  context.setECDHCurve(ecdhCurve as string);

  if (dhparam !== undefined && dhparam !== null) {
    validateKeyOrCertOption(`${name}.dhparam`, dhparam);
    const warning = context.setDHParam(dhparam === 'auto' || dhparam);
    if (warning) {
      process.emitWarning(warning, 'SecurityWarning');
    }
  }

  if (crl !== undefined && crl !== null) {
    if (ArrayIsArray(crl)) {
      for (const val of crl as unknown[]) {
        validateKeyOrCertOption(`${name}.crl`, val);
        context.addCRL(val);
      }
    } else {
      validateKeyOrCertOption(`${name}.crl`, crl);
      context.addCRL(crl);
    }
  }

  if (sessionIdContext !== undefined && sessionIdContext !== null) {
    validateString(sessionIdContext, `${name}.sessionIdContext`);
    context.setSessionIdContext(sessionIdContext as string);
  }

  if (pfx !== undefined && pfx !== null) {
    if (ArrayIsArray(pfx)) {
      ArrayPrototypeForEach(pfx as unknown[], (val: unknown) => {
        const entry = val as { buf?: unknown; passphrase?: unknown };
        const raw = entry.buf || val;
        const pass = entry.passphrase || passphrase;
        if (pass !== undefined && pass !== null) {
          context.loadPKCS12(toBuf(raw), toBuf(pass));
        } else {
          context.loadPKCS12(toBuf(raw));
        }
      });
    } else if (passphrase) {
      context.loadPKCS12(toBuf(pfx), toBuf(passphrase));
    } else {
      context.loadPKCS12(toBuf(pfx));
    }
  }

  if (typeof clientCertEngine === 'string') {
    throw new ERR_CRYPTO_CUSTOM_ENGINE_NOT_SUPPORTED();
  } else if (clientCertEngine !== undefined && clientCertEngine !== null) {
    throw new ERR_INVALID_ARG_TYPE(`${name}.clientCertEngine`, ['string', 'null', 'undefined'], clientCertEngine);
  }

  if (ticketKeys !== undefined && ticketKeys !== null) {
    validateBuffer(ticketKeys, `${name}.ticketKeys`);
    const keys = ticketKeys as ArrayBufferView;
    if (keys.byteLength !== 48) {
      throw new ERR_INVALID_ARG_VALUE(`${name}.ticketKeys`, keys.byteLength, 'must be exactly 48 bytes');
    }
    context.setTicketKeys(keys);
  }

  if (sessionTimeout !== undefined && sessionTimeout !== null) {
    validateInt32(sessionTimeout, `${name}.sessionTimeout`, 0);
    context.setSessionTimeout(sessionTimeout as number);
  }
}

export { configSecureContext, type ContextOptions, type Defaults };
