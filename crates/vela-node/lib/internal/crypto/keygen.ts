// Ported from Node.js v26.12.1, lib/internal/crypto/keygen.js (MIT: see
// crates/vela-node/LICENSE). Node's jobs are functions here.

import { Buffer } from 'node:buffer';
import { customPromisifyArgs } from 'node:internal/util';
import { codes } from 'node:internal/errors';
import {
  validateBuffer, validateFunction, validateInt32, validateInteger, validateObject, validateOneOf, validateString,
  validateUint32,
} from 'node:internal/validators';
import {
  generatePrivateKey as hostGeneratePrivateKey,
  generateRsaKey as hostGenerateRsaKey,
  randomBytes as hostRandomBytes,
} from 'vela:node/crypto';
import {
  parsePrivateKeyEncoding, parsePublicKeyEncoding, PrivateKeyObject, PublicKeyObject, SecretKeyObject,
} from 'node:internal/crypto/keys';
import type { KeyEncoding } from 'node:internal/crypto/keys';
import * as der from 'node:internal/crypto/der';
import { generate as generateDsa } from 'node:internal/crypto/dsa';
import {
  generateParameters, group, kMinModulusBits, modulusTooSmall, parameters, privateKey,
} from 'node:internal/crypto/dh';
import type { DhParameters } from 'node:internal/crypto/dh';
import { bytesOf } from 'node:internal/crypto/random';
import { bitLength, magnitude } from 'node:internal/crypto/der';
import {
  codedError, curveName, exportJwk, exportPrivate, exportPublic, exportRawPrivate, exportRawPublic, incompatible,
  invalidCurve, jwkCurve, KeyObjectHandle, parsePrivate, pssDigest,
} from 'node:internal/crypto/pkey';
import type { KeyEncodingType, PssParams } from 'node:internal/crypto/pkey';

const { Error, ObjectDefineProperty, TypeError } = primordials;
const { ERR_INCOMPATIBLE_OPTION_PAIR, ERR_INVALID_ARG_VALUE, ERR_MISSING_OPTION } = codes;

type Encoding = { publicKeyEncoding?: unknown; privateKeyEncoding?: unknown };
type Options = Encoding & {
  modulusLength?: unknown;
  publicExponent?: unknown;
  hashAlgorithm?: unknown;
  mgf1HashAlgorithm?: unknown;
  saltLength?: unknown;
  hash?: unknown;
  mgf1Hash?: unknown;
  namedCurve?: unknown;
  paramEncoding?: unknown;
  divisorLength?: unknown;
  group?: unknown;
  prime?: unknown;
  primeLength?: unknown;
  generator?: unknown;
};
type Pair = { publicKey: unknown; privateKey: unknown };
type Job = () => Pair;

type Encodings = { publicKey: KeyEncoding | undefined; privateKey: KeyEncoding | undefined };

function parseEncodings(kind: string, options: Encoding): Encodings {
  const { publicKeyEncoding, privateKeyEncoding } = options;
  const out: Encodings = { publicKey: undefined, privateKey: undefined };
  if (publicKeyEncoding != null) {
    if (typeof publicKeyEncoding !== 'object') {
      throw new ERR_INVALID_ARG_VALUE('options.publicKeyEncoding', publicKeyEncoding);
    }
    out.publicKey = parsePublicKeyEncoding(publicKeyEncoding, kind, 'options.publicKeyEncoding');
  }
  if (privateKeyEncoding != null) {
    if (typeof privateKeyEncoding !== 'object') {
      throw new ERR_INVALID_ARG_VALUE('options.privateKeyEncoding', privateKeyEncoding);
    }
    out.privateKey = parsePrivateKeyEncoding(privateKeyEncoding, kind, 'options.privateKeyEncoding');
  }
  return out;
}

function publicResult(handle: KeyObjectHandle, encoding: KeyEncoding | undefined): unknown {
  if (encoding === undefined) return new PublicKeyObject(handle);
  switch (encoding.format) {
    case 'jwk': return exportJwk(handle);
    case 'raw-public':
      return exportRawPublic(handle, handle.kind === 'ec' ? encoding.type as 'compressed' | 'uncompressed' : undefined);
    case 'pem':
    case 'der': return exportPublic(handle, encoding.format, encoding.type as KeyEncodingType);
    default: throw incompatible();
  }
}

function privateResult(handle: KeyObjectHandle, encoding: KeyEncoding | undefined): unknown {
  if (encoding === undefined) return new PrivateKeyObject(handle);
  switch (encoding.format) {
    case 'jwk': return exportJwk(handle);
    case 'raw-private': return exportRawPrivate(handle);
    case 'pem':
    case 'der':
      return exportPrivate(handle, encoding.format, encoding.type as KeyEncodingType,
        encoding.cipher as string | null | undefined, encoding.passphrase as Uint8Array | undefined);
    default: throw incompatible();
  }
}

function pairOf(handle: KeyObjectHandle, encodings: Encodings): Pair {
  return {
    publicKey: publicResult(handle.publicHandle(), encodings.publicKey),
    privateKey: privateResult(handle, encodings.privateKey),
  };
}

function generationFailed(): Error {
  return codedError(Error, 'ERR_CRYPTO_OPERATION_FAILED', 'Key generation job failed');
}

function read(pkcs8: Uint8Array | undefined): KeyObjectHandle {
  if (!pkcs8) throw generationFailed();
  return parsePrivate({ data: pkcs8, format: 'der', type: 'pkcs8' });
}

function dhKey(given: DhParameters): KeyObjectHandle {
  const { prime, generator } = given;
  const sequence = der.sequence(der.integer(prime), der.integer(generator));
  const data = der.finiteFieldPkcs8(der.kDhOid, sequence, privateKey(given));
  return parsePrivate({ data, format: 'der', type: 'pkcs8' });
}

function digestSize(name: string): number {
  switch (name) {
    case 'sha1': return 20;
    case 'sha224':
    case 'sha512-224': return 28;
    case 'sha384': return 48;
    case 'sha512': return 64;
    default: return 32;
  }
}

function pssParams(options: Options): PssParams | undefined {
  const { hashAlgorithm, mgf1HashAlgorithm } = options;
  let { saltLength } = options;
  if (saltLength !== undefined) validateInt32(saltLength, 'options.saltLength', 0);
  if (hashAlgorithm !== undefined) validateString(hashAlgorithm, 'options.hashAlgorithm');
  if (mgf1HashAlgorithm !== undefined) validateString(mgf1HashAlgorithm, 'options.mgf1HashAlgorithm');
  if (options.hash !== undefined) {
    throw new ERR_INVALID_ARG_VALUE('options.hash', options.hash, 'is no longer supported');
  }
  if (options.mgf1Hash !== undefined) {
    throw new ERR_INVALID_ARG_VALUE('options.mgf1Hash', options.mgf1Hash, 'is no longer supported');
  }
  if (hashAlgorithm === undefined && mgf1HashAlgorithm === undefined && saltLength === undefined) return undefined;
  const digest = (name: unknown, what: string) => {
    const found = pssDigest(name as string);
    if (found === undefined) {
      throw codedError(TypeError as ErrorConstructor, 'ERR_CRYPTO_INVALID_DIGEST', `Invalid ${what}: ${name}`);
    }
    return found;
  };
  const hash = hashAlgorithm === undefined ? 'sha1' : digest(hashAlgorithm, 'digest');
  saltLength ??= hashAlgorithm === undefined ? 20 : digestSize(hash);
  return {
    hashAlgorithm: hash,
    mgf1HashAlgorithm: mgf1HashAlgorithm === undefined ? hash : digest(mgf1HashAlgorithm, 'MGF1 digest'),
    saltLength: saltLength as number,
  };
}

// The work of generating a pair, its options checked already.
function createJob(type: unknown, options: unknown): Job {
  validateString(type, 'type');
  if (options !== undefined) validateObject(options, 'options');
  const kind = type as string;
  const given = (options ?? {}) as Options;
  const encodings = parseEncodings(kind, given);
  switch (kind) {
    case 'rsa':
    case 'rsa-pss': {
      validateObject(options, 'options');
      validateUint32(given.modulusLength, 'options.modulusLength');
      const modulusLength = given.modulusLength as number;
      let { publicExponent } = given;
      if (publicExponent == null) publicExponent = 0x10001;
      else validateUint32(publicExponent, 'options.publicExponent');
      const pss = kind === 'rsa-pss' ? pssParams(given) : undefined;
      return () => {
        let handle = read(hostGenerateRsaKey(modulusLength, publicExponent as number));
        if (kind === 'rsa-pss') handle = new KeyObjectHandle('private', handle.data, handle.spki, kind, pss);
        return pairOf(handle, encodings);
      };
    }
    case 'ec': {
      validateObject(options, 'options');
      const { namedCurve, paramEncoding } = given;
      validateString(namedCurve, 'options.namedCurve');
      if (paramEncoding != null && paramEncoding !== 'named' && paramEncoding !== 'explicit') {
        throw new ERR_INVALID_ARG_VALUE('options.paramEncoding', paramEncoding);
      }
      const explicit = paramEncoding === 'explicit';
      const curve = curveName(namedCurve as string);
      if (curve === undefined) throw invalidCurve();
      return () => {
        const { type, data, spki, kind: of } = read(hostGeneratePrivateKey(jwkCurve(curve)));
        return pairOf(new KeyObjectHandle(type, data, spki, of, undefined, explicit), encodings);
      };
    }
    case 'dh': {
      validateObject(options, 'options');
      const { group: name, prime } = given;
      let { primeLength, generator } = given;
      if (name != null) {
        if (prime != null) throw new ERR_INCOMPATIBLE_OPTION_PAIR('group', 'prime');
        if (primeLength != null) throw new ERR_INCOMPATIBLE_OPTION_PAIR('group', 'primeLength');
        if (generator != null) throw new ERR_INCOMPATIBLE_OPTION_PAIR('group', 'generator');
        validateString(name, 'options.group');
        const known = group(name as string);
        return () => pairOf(dhKey(known), encodings);
      }
      if (prime != null) {
        if (primeLength != null) throw new ERR_INCOMPATIBLE_OPTION_PAIR('prime', 'primeLength');
        validateBuffer(prime, 'options.prime');
      } else if (primeLength != null) {
        validateInt32(primeLength, 'options.primeLength', 0);
      } else {
        throw new ERR_MISSING_OPTION('At least one of the group, prime, or primeLength options');
      }
      if (generator != null) validateInt32(generator, 'options.generator', 0);
      const g = generator == null ? 2 : (generator as number) + 0;
      const bytes = prime == null ? undefined : bytesOf(prime as ArrayBufferView);
      const bits = bytes === undefined ? (primeLength as number) + 0 : bitLength(magnitude(bytes));
      return () => {
        if (bits < kMinModulusBits) throw modulusTooSmall();
        return pairOf(dhKey(bytes === undefined ? generateParameters(bits, g) : parameters(bytes, g)), encodings);
      };
    }
    case 'dsa': {
      validateObject(options, 'options');
      validateUint32(given.modulusLength, 'options.modulusLength');
      const modulusLength = given.modulusLength as number;
      let { divisorLength } = given;
      if (divisorLength == null) divisorLength = undefined;
      else validateInt32(divisorLength, 'options.divisorLength', 0);
      return () => {
        const { parameters: sequence, x } = generateDsa(modulusLength, divisorLength as number | undefined);
        const data = der.finiteFieldPkcs8(der.kDsaOid, sequence, x);
        return pairOf(parsePrivate({ data, format: 'der', type: 'pkcs8' }), encodings);
      };
    }
    case 'ed25519':
    case 'x25519': return () => pairOf(read(hostGeneratePrivateKey(kind)), encodings);
    default: throw new ERR_INVALID_ARG_VALUE('type', kind, 'must be a supported key type');
  }
}

export function generateKeyPairSync(type: unknown, options?: unknown): Pair {
  return createJob(type, options)();
}

type PairCallback = (error: unknown, publicKey?: unknown, privateKey?: unknown) => void;

export function generateKeyPair(type: unknown, options: unknown, callback?: PairCallback): void {
  if (typeof options === 'function') {
    callback = options as PairCallback;
    options = undefined;
  }
  validateFunction(callback, 'callback');
  const job = createJob(type, options);
  process.nextTick(() => {
    let pair: Pair;
    try {
      pair = job();
    } catch (error) {
      (callback as PairCallback)(error);
      return;
    }
    (callback as PairCallback)(null, pair.publicKey, pair.privateKey);
  });
}

ObjectDefineProperty(generateKeyPair, customPromisifyArgs, {
  __proto__: null,
  value: ['publicKey', 'privateKey'],
  enumerable: false,
});

function secretJob(type: unknown, options: unknown): () => InstanceType<typeof SecretKeyObject> {
  validateString(type, 'type');
  validateObject(options, 'options');
  const { length } = options as { length?: unknown };
  switch (type) {
    case 'hmac': validateInteger(length, 'options.length', 8, 2 ** 31 - 1); break;
    case 'aes': validateOneOf(length, 'options.length', [128, 192, 256]); break;
    default: throw new ERR_INVALID_ARG_VALUE('type', type, 'must be a supported key type');
  }
  const bytes = primordials.MathFloor((length as number) / 8);
  return () => new SecretKeyObject(new KeyObjectHandle('secret', Buffer.from(hostRandomBytes(bytes)[2]), null));
}

export function generateKeySync(type: unknown, options: unknown) {
  return secretJob(type, options)();
}

export function generateKey(type: unknown, options: unknown,
  callback: (error: unknown, key?: unknown) => void): void {
  if (typeof options === 'function') {
    callback = options as typeof callback;
    options = undefined;
  }
  validateFunction(callback, 'callback');
  const job = secretJob(type, options);
  process.nextTick(() => callback(null, job()));
}
