// Ported from Node.js v26.12.1, lib/internal/crypto/webidl.js and the algorithm
// registry of util.js (MIT: see crates/vela-node/LICENSE).
//
// Not here, so unrecognized: X448, Ed448, ML-KEM, ML-DSA and the hybrid KEMs.

import { converters as webidl, createDictionaryConverter, createEnumConverter, createInterfaceConverter,
  createSequenceConverter } from 'node:internal/webidl';
import type { ConversionOptions, Converter, DictionaryMember, IDLDictionary } from 'node:internal/webidl';
import { emitExperimentalWarning, lazyDOMException } from 'node:internal/util';
import { isCryptoKey, keyAlgorithm, keyType, kKeyUsages } from 'node:internal/crypto/cryptokey';
import type { CryptoKey } from 'node:internal/crypto/cryptokey';
import { bufferSourceBytes } from 'node:internal/crypto/util';
import { isArrayBuffer, isArrayBufferView, isDataView } from 'node:internal/util/types';
import { notSupported, operationError, invalidAccess } from 'node:internal/crypto/webcrypto_util';
import type { HashName } from 'node:internal/crypto/webcrypto_util';

const {
  ArrayBufferPrototypeGetDetached,
  ArrayPrototypeIncludes,
  ArrayPrototypePush,
  ArrayPrototypeToSorted,
  DataViewPrototypeGetBuffer,
  ObjectKeys,
  ObjectPrototypeHasOwnProperty,
  ObjectSetPrototypeOf,
  SafeArrayIterator,
  SafeMap,
  StringPrototypeCharCodeAt,
  StringPrototypeStartsWith,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  TypedArrayPrototypeGetBuffer,
  TypedArrayPrototypeGetByteLength,
  TypedArrayPrototypeIncludes,
  Uint8Array,
} = primordials;

export type AlgorithmName =
  | HashName
  | 'AES-CBC' | 'AES-CTR' | 'AES-GCM' | 'AES-KW' | 'AES-OCB' | 'ChaCha20-Poly1305'
  | 'Argon2d' | 'Argon2i' | 'Argon2id' | 'HKDF' | 'PBKDF2'
  | 'cSHAKE128' | 'cSHAKE256' | 'KT128' | 'KT256' | 'TurboSHAKE128' | 'TurboSHAKE256'
  | 'HMAC' | 'KMAC128' | 'KMAC256'
  | 'RSA-OAEP' | 'RSA-PSS' | 'RSASSA-PKCS1-v1_5'
  | 'ECDH' | 'ECDSA' | 'Ed25519' | 'X25519';

export type Operation =
  | 'generateKey' | 'exportKey' | 'importKey' | 'encrypt' | 'decrypt' | 'sign' | 'verify'
  | 'digest' | 'deriveBits' | 'wrapKey' | 'unwrapKey' | 'get key length'
  | 'encapsulate' | 'decapsulate' | 'get shared key length';

/** An algorithm after `normalizeAlgorithm`: the members of its dictionary. */
export type Algorithm = {
  name: AlgorithmName;
  hash?: { name: HashName };
  length?: number;
  namedCurve?: string;
  modulusLength?: number;
  publicExponent?: Uint8Array;
  saltLength?: number;
  label?: Uint8Array;
  iv?: Uint8Array;
  counter?: Uint8Array;
  additionalData?: Uint8Array;
  tagLength?: number;
  salt?: Uint8Array;
  info?: Uint8Array;
  iterations?: number;
  public?: CryptoKey;
  outputLength?: number;
  functionName?: Uint8Array;
  customization?: Uint8Array;
  domainSeparation?: number;
  nonce?: Uint8Array;
  parallelism?: number;
  memory?: number;
  passes?: number;
  version?: number;
  secretValue?: Uint8Array;
  associatedData?: Uint8Array;
};

function bufferOf(source: ArrayBuffer | ArrayBufferView): ArrayBufferLike {
  if (!isArrayBufferView(source)) return source;
  return isDataView(source) ? DataViewPrototypeGetBuffer(source) : TypedArrayPrototypeGetBuffer(source as Uint8Array);
}

/** The bytes of a BufferSource; none for a detached one. */
export function bufferBytes(source: ArrayBuffer | ArrayBufferView): Uint8Array {
  const buffer = bufferOf(source);
  if (isArrayBuffer(buffer) && ArrayBufferPrototypeGetDetached(buffer)) return new Uint8Array(0);
  return bufferSourceBytes(source);
}

const kMaxBufferLength = 2147483647;

export function validateMaxBufferLength(data: Uint8Array | ArrayBuffer | ArrayBufferView, name: string,
  max = kMaxBufferLength): void {
  if (TypedArrayPrototypeGetByteLength(bufferBytes(data)) > max) throw operationError(`${name} must be at most ${max} bytes`);
}

export const toBoolean = webidl.boolean;
export const toDOMString = webidl.DOMString;
const toUnsignedLong = webidl['unsigned long'];
const toUnsignedShort = webidl['unsigned short'];
const toOctet = webidl.octet;

function enforceRange(converter: Converter<number>): Converter<number> {
  return (V, options) => converter(V, {
    prefix: options?.prefix,
    context: options?.context,
    enforceRange: true,
  });
}

export function toEnforcedUnsignedLong(V: unknown, options: ConversionOptions): number {
  return toUnsignedLong(V, { ...options, enforceRange: true });
}

export const toObject = webidl.object;

export const toAlgorithmIdentifier: Converter<object | string> = (V, options) => {
  if (V !== null && (typeof V === 'object' || typeof V === 'function')) return webidl.object(V, options);
  return webidl.DOMString(V, options);
};

export const toBufferSource: Converter<ArrayBuffer | ArrayBufferView> = (V, options) => webidl.BufferSource(V, {
  prefix: options?.prefix,
  context: options?.context,
  allowResizable: options?.allowResizable ?? true,
});

const toBigInteger: Converter<Uint8Array> = (V, options) => webidl.Uint8Array(V, {
  prefix: options?.prefix,
  context: options?.context,
  allowResizable: true,
  allowShared: false,
});

export const toKeyFormat = createEnumConverter('KeyFormat', [
  'raw', 'raw-public', 'raw-seed', 'raw-secret', 'raw-private', 'pkcs8', 'spki', 'jwk',
] as const);
const toKeyUsage = createEnumConverter('KeyUsage', kKeyUsages);
export const toKeyUsages = createSequenceConverter(toKeyUsage);
export const toCryptoKey = createInterfaceConverter('CryptoKey', isCryptoKey);

const toOtherPrimes = createSequenceConverter(createDictionaryConverter('RsaOtherPrimesInfo', [
  { key: 'r', converter: webidl.DOMString },
  { key: 'd', converter: webidl.DOMString },
  { key: 't', converter: webidl.DOMString },
]));
const text = (key: string): DictionaryMember => ({ key, converter: webidl.DOMString });
export const toJsonWebKey = createDictionaryConverter('JsonWebKey', [
  text('kty'),
  text('use'),
  { key: 'key_ops', converter: webidl['sequence<DOMString>'] },
  text('alg'),
  { key: 'ext', converter: webidl.boolean },
  text('crv'), text('x'), text('y'), text('d'), text('n'), text('e'), text('p'), text('q'),
  text('dp'), text('dq'), text('qi'),
  { key: 'oth', converter: toOtherPrimes },
  text('k'), text('pub'), text('priv'),
]);

const dictAlgorithm: DictionaryMember[] = [{ key: 'name', converter: webidl.DOMString, required: true }];
const toAlgorithm = createDictionaryConverter('Algorithm', dictAlgorithm);

// What a member is beyond its Web IDL type: bytes to copy, or a hash to normalize.
type Simple = 'BufferSource' | 'HashAlgorithmIdentifier';

type Member = DictionaryMember & {
  simple?: Simple;
  // Run by `validateAlgorithm`, later than the conversion.
  check?: (value: unknown, algorithm: Algorithm) => void;
};

// `convertMembers` leaves out the name, which `normalizeAlgorithm` has read already.
type Dictionary = { convert: Converter<IDLDictionary>; convertMembers: Converter<IDLDictionary>; members: Member[] };

function dictionary(name: string, ...groups: Member[][]): Dictionary {
  const all: DictionaryMember[][] = [];
  const members: Member[] = [];
  for (let i = 0; i < groups.length; i++) {
    const sorted = ArrayPrototypeToSorted(groups[i], (a: Member, b: Member) => (a.key < b.key ? -1 : 1));
    const plain: DictionaryMember[] = [];
    for (let j = 0; j < sorted.length; j++) {
      const { key, converter, required } = sorted[j];
      ArrayPrototypePush(plain, { key, converter, required });
      ArrayPrototypePush(members, sorted[j]);
    }
    ArrayPrototypePush(all, plain);
  }
  return {
    convert: createDictionaryConverter(name, [dictAlgorithm, ...new SafeArrayIterator(all)]),
    convertMembers: createDictionaryConverter(name, all),
    members,
  };
}

const unsignedLong = (key: string, required: boolean, check?: (value: number, algorithm: Algorithm) => void): Member => ({
  key, required, converter: enforceRange(toUnsignedLong), check: check as Member['check'],
});
const octet = (key: string, required: boolean, check?: (value: number, algorithm: Algorithm) => void): Member => ({
  key, required, converter: enforceRange(toOctet), check: check as Member['check'],
});
const bytes = (key: string, required: boolean, check?: (value: Uint8Array, algorithm: Algorithm) => void): Member => ({
  key, required, converter: toBufferSource, simple: 'BufferSource', check: check as Member['check'],
});
const hash: Member = { key: 'hash', required: true, converter: toAlgorithmIdentifier, simple: 'HashAlgorithmIdentifier' };

function exactly(name: string, length: number): (value: Uint8Array) => void {
  return (value) => {
    if (TypedArrayPrototypeGetByteLength(value) !== length) throw operationError(`${name} must contain exactly ${length} bytes`);
  };
}

function aesLength(value: number): void {
  if (value !== 128 && value !== 192 && value !== 256) {
    throw operationError('AES key length must be 128, 192, or 256 bits');
  }
}

export const kNamedCurves: Record<string, string> = {
  'P-256': 'prime256v1',
  'P-384': 'secp384r1',
  'P-521': 'secp521r1',
};

function namedCurve(value: string): void {
  if (!ObjectPrototypeHasOwnProperty(kNamedCurves, value)) throw notSupported('Unrecognized namedCurve');
}

export function validateKmacKeyLength(length: number): void {
  if (length < 32 || length % 8 !== 0) throw notSupported('Invalid key length');
}

function hmacLength(dictionaryName: string, zeroError: string): (value: number) => void {
  return (value) => {
    if (value === 0) throw lazyDOMException(`${dictionaryName}.length cannot be 0`, zeroError);
  };
}

// "KMAC", "TupleHash" and "ParallelHash", which cSHAKE's function name may be.
const kCShakeFunctionNames = ['KMAC', 'TupleHash', 'ParallelHash'];

function cShakeFunctionName(value: Uint8Array): void {
  if (TypedArrayPrototypeGetByteLength(value) === 0) return;
  for (let i = 0; i < kCShakeFunctionNames.length; i++) {
    const known = kCShakeFunctionNames[i];
    if (TypedArrayPrototypeGetByteLength(value) !== known.length) continue;
    let j = 0;
    while (j < known.length && value[j] === StringPrototypeCharCodeAt(known, j)) j++;
    if (j === known.length) return;
  }
  throw notSupported('Unsupported CShakeParams functionName');
}

function cShakeCustomization(value: Uint8Array): void {
  if (TypedArrayPrototypeGetByteLength(value) === 0) return;
  validateMaxBufferLength(value, 'CShakeParams.customization', 512);
  if (TypedArrayPrototypeIncludes(value, 0)) throw notSupported('Unsupported CShakeParams customization');
}

function aeadIv(value: Uint8Array, algorithm: Algorithm): void {
  switch (algorithm.name) {
    case 'ChaCha20-Poly1305':
      exactly('algorithm.iv', 12)(value);
      break;
    case 'AES-GCM':
      validateMaxBufferLength(value, 'algorithm.iv');
      break;
    case 'AES-OCB':
      if (TypedArrayPrototypeGetByteLength(value) > 15) throw operationError('AES-OCB algorithm.iv must be no more than 15 bytes');
      break;
  }
}

function aeadTagLength(value: number, algorithm: Algorithm): void {
  switch (algorithm.name) {
    case 'ChaCha20-Poly1305':
      if (value !== 128) throw operationError(`${value} is not a valid ChaCha20-Poly1305 tag length`);
      break;
    case 'AES-GCM':
      if (!ArrayPrototypeIncludes([32, 64, 96, 104, 112, 120, 128], value)) {
        throw operationError(`${value} is not a valid AES-GCM tag length`);
      }
      break;
    case 'AES-OCB':
      if (!ArrayPrototypeIncludes([64, 96, 128], value)) {
        throw operationError(`${value} is not a valid AES-OCB tag length`);
      }
      break;
  }
}

function outputBits(dictionaryName: string): (value: number) => void {
  return (value) => {
    if (value === 0 || value % 8 !== 0) throw operationError(`Invalid ${dictionaryName} outputLength`);
  };
}

const rsaKeyGen: Member[] = [
  unsignedLong('modulusLength', true, (value) => {
    if (value < 512) throw operationError('algorithm.modulusLength must be at least 512');
  }),
  {
    key: 'publicExponent',
    required: true,
    converter: toBigInteger,
    simple: 'BufferSource',
    check: (value) => {
      const exponent = unsignedInt(value as Uint8Array);
      if (exponent < 3) throw operationError('algorithm.publicExponent must be at least 3');
      if (exponent % 2 === 0) throw operationError('algorithm.publicExponent must be odd');
    },
  },
];

export function unsignedInt(input: Uint8Array): number {
  let result = 0;
  const length = input.length;
  for (let n = 0; n < length; ++n) {
    const reversed = length - n - 1;
    if (reversed >= 4 && input[n]) {
      throw operationError('algorithm.publicExponent must fit in an unsigned 32-bit integer');
    }
    result |= input[n] << 8 * reversed;
  }
  return result >>> 0;
}

const eC: Member[] = [{ key: 'namedCurve', required: true, converter: webidl.DOMString, check: namedCurve as Member['check'] }];

const aesDerived: Member[] = [{
  key: 'length', required: true, converter: enforceRange(toUnsignedShort), check: aesLength as Member['check'],
}];

const dictionaries = {
  RsaHashedKeyGenParams: dictionary('RsaHashedKeyGenParams', rsaKeyGen, [hash]),
  RsaHashedImportParams: dictionary('RsaHashedImportParams', [hash]),
  RsaPssParams: dictionary('RsaPssParams', [unsignedLong('saltLength', true)]),
  RsaOaepParams: dictionary('RsaOaepParams', [bytes('label', false)]),
  EcKeyImportParams: dictionary('EcKeyImportParams', eC),
  EcKeyGenParams: dictionary('EcKeyGenParams', eC),
  EcdsaParams: dictionary('EcdsaParams', [hash]),
  EcdhKeyDeriveParams: dictionary('EcdhKeyDeriveParams', [{
    key: 'public',
    required: true,
    converter: toCryptoKey,
    check: (value, algorithm) => {
      const key = value as CryptoKey;
      if (keyType(key) !== 'public') throw invalidAccess('algorithm.public must be a public key');
      if (StringPrototypeToLowerCase(keyAlgorithm(key).name) !== StringPrototypeToLowerCase(algorithm.name)) {
        throw invalidAccess('key algorithm mismatch');
      }
    },
  }]),
  AesKeyGenParams: dictionary('AesKeyGenParams', aesDerived),
  AesDerivedKeyParams: dictionary('AesDerivedKeyParams', aesDerived),
  AesCbcParams: dictionary('AesCbcParams', [bytes('iv', true, exactly('algorithm.iv', 16))]),
  AesCtrParams: dictionary('AesCtrParams', [
    bytes('counter', true, exactly('algorithm.counter', 16)),
    octet('length', true, (value) => {
      if (value === 0 || value > 128) throw operationError('AES-CTR algorithm.length must be between 1 and 128');
    }),
  ]),
  AeadParams: dictionary('AeadParams', [
    bytes('iv', true, aeadIv),
    bytes('additionalData', false, (value) => validateMaxBufferLength(value, 'algorithm.additionalData')),
    octet('tagLength', false, aeadTagLength),
  ]),
  HmacKeyGenParams: dictionary('HmacKeyGenParams', [
    hash, unsignedLong('length', false, hmacLength('HmacKeyGenParams', 'OperationError')),
  ]),
  HmacImportParams: dictionary('HmacImportParams', [
    hash, unsignedLong('length', false, hmacLength('HmacImportParams', 'DataError')),
  ]),
  KmacKeyGenParams: dictionary('KmacKeyGenParams', [unsignedLong('length', false, validateKmacKeyLength)]),
  KmacImportParams: dictionary('KmacImportParams', [unsignedLong('length', false, validateKmacKeyLength)]),
  KmacParams: dictionary('KmacParams', [
    unsignedLong('outputLength', true, (value) => {
      if (value % 8 !== 0) throw notSupported('Invalid KmacParams outputLength');
    }),
    bytes('customization', false),
  ]),
  HkdfParams: dictionary('HkdfParams', [
    hash,
    bytes('salt', true),
    bytes('info', true, (value) => validateMaxBufferLength(value, 'algorithm.info', 1024)),
  ]),
  Pbkdf2Params: dictionary('Pbkdf2Params', [bytes('salt', true), unsignedLong('iterations', true), hash]),
  CShakeParams: dictionary('CShakeParams', [
    unsignedLong('outputLength', true, (value) => {
      if (value % 8 !== 0) throw notSupported('Invalid CShakeParams outputLength');
    }),
    bytes('functionName', false, cShakeFunctionName),
    bytes('customization', false, cShakeCustomization),
  ]),
  KangarooTwelveParams: dictionary('KangarooTwelveParams', [
    unsignedLong('outputLength', true, outputBits('KangarooTwelveParams')),
    bytes('customization', false, (value) => validateMaxBufferLength(value, 'KangarooTwelveParams.customization', 512)),
  ]),
  TurboShakeParams: dictionary('TurboShakeParams', [
    unsignedLong('outputLength', true, outputBits('TurboShakeParams')),
    octet('domainSeparation', false, (value) => {
      if (value < 0x01 || value > 0x7f) {
        throw operationError('TurboShakeParams.domainSeparation must be in range 0x01-0x7f');
      }
    }),
  ]),
  Argon2Params: dictionary('Argon2Params', [
    bytes('nonce', true, (value) => {
      if (TypedArrayPrototypeGetByteLength(value) < 8) throw operationError('nonce must be at least 8 bytes');
    }),
    unsignedLong('parallelism', true, (value) => {
      if (value === 0 || value > 16777215) throw operationError('parallelism must be > 0 and <= 16777215');
    }),
    unsignedLong('memory', true, (value, algorithm) => {
      if (value < 8 * (algorithm.parallelism as number)) {
        throw operationError('memory must be at least 8 times the degree of parallelism');
      }
    }),
    unsignedLong('passes', true, (value) => {
      if (value === 0) throw operationError('passes must be > 0');
    }),
    octet('version', false, (value) => {
      if (value !== 0x13) throw operationError(`${value} is not a valid Argon2 version`);
    }),
    bytes('secretValue', false),
    bytes('associatedData', false),
  ]),
};

type DictionaryName = keyof typeof dictionaries;
type Registration = { [O in Operation]?: DictionaryName | null };

const aes = (parameters: DictionaryName): Registration => ({
  generateKey: 'AesKeyGenParams', exportKey: null, importKey: null,
  encrypt: parameters, decrypt: parameters, 'get key length': 'AesDerivedKeyParams',
});
const argon2: Registration = { deriveBits: 'Argon2Params', 'get key length': null, importKey: null };
const rsa = (operations: Registration): Registration => ({
  generateKey: 'RsaHashedKeyGenParams', exportKey: null, importKey: 'RsaHashedImportParams', ...operations,
});
const kmac: Registration = {
  generateKey: 'KmacKeyGenParams', exportKey: null, importKey: 'KmacImportParams',
  sign: 'KmacParams', verify: 'KmacParams', 'get key length': 'KmacImportParams',
};

const kAlgorithmDefinitions: Record<AlgorithmName, Registration> = {
  'AES-CBC': aes('AesCbcParams'),
  'AES-CTR': aes('AesCtrParams'),
  'AES-GCM': aes('AeadParams'),
  'AES-KW': {
    generateKey: 'AesKeyGenParams', exportKey: null, importKey: null,
    'get key length': 'AesDerivedKeyParams', wrapKey: null, unwrapKey: null,
  },
  'AES-OCB': aes('AeadParams'),
  Argon2d: argon2,
  Argon2i: argon2,
  Argon2id: argon2,
  'ChaCha20-Poly1305': {
    generateKey: null, exportKey: null, importKey: null,
    encrypt: 'AeadParams', decrypt: 'AeadParams', 'get key length': null,
  },
  cSHAKE128: { digest: 'CShakeParams' },
  cSHAKE256: { digest: 'CShakeParams' },
  KT128: { digest: 'KangarooTwelveParams' },
  KT256: { digest: 'KangarooTwelveParams' },
  TurboSHAKE128: { digest: 'TurboShakeParams' },
  TurboSHAKE256: { digest: 'TurboShakeParams' },
  ECDH: { generateKey: 'EcKeyGenParams', exportKey: null, importKey: 'EcKeyImportParams', deriveBits: 'EcdhKeyDeriveParams' },
  ECDSA: { generateKey: 'EcKeyGenParams', exportKey: null, importKey: 'EcKeyImportParams', sign: 'EcdsaParams', verify: 'EcdsaParams' },
  Ed25519: { generateKey: null, exportKey: null, importKey: null, sign: null, verify: null },
  HKDF: { importKey: null, deriveBits: 'HkdfParams', 'get key length': null },
  HMAC: {
    generateKey: 'HmacKeyGenParams', exportKey: null, importKey: 'HmacImportParams',
    sign: null, verify: null, 'get key length': 'HmacImportParams',
  },
  KMAC128: kmac,
  KMAC256: kmac,
  PBKDF2: { importKey: null, deriveBits: 'Pbkdf2Params', 'get key length': null },
  'RSA-OAEP': rsa({ encrypt: 'RsaOaepParams', decrypt: 'RsaOaepParams' }),
  'RSA-PSS': rsa({ sign: 'RsaPssParams', verify: 'RsaPssParams' }),
  'RSASSA-PKCS1-v1_5': rsa({ sign: null, verify: null }),
  'SHA-1': { digest: null },
  'SHA-256': { digest: null },
  'SHA-384': { digest: null },
  'SHA-512': { digest: null },
  'SHA3-256': { digest: null },
  'SHA3-384': { digest: null },
  'SHA3-512': { digest: null },
  X25519: { generateKey: null, exportKey: null, importKey: null, deriveBits: 'EcdhKeyDeriveParams' },
};

const kExperimental: readonly AlgorithmName[] = [
  'AES-OCB', 'Argon2d', 'Argon2i', 'Argon2id', 'cSHAKE128', 'cSHAKE256', 'KMAC128', 'KMAC256',
  'SHA3-256', 'SHA3-384', 'SHA3-512', 'TurboSHAKE128', 'TurboSHAKE256', 'KT128', 'KT256',
];

// Each algorithm's name by its name in capitals.
const names = new SafeMap<string, AlgorithmName>();
{
  const all = ObjectKeys(kAlgorithmDefinitions) as AlgorithmName[];
  for (let i = 0; i < all.length; i++) names.set(StringPrototypeToUpperCase(all[i]), all[i]);
}

/** Node's table: the names of each operation, with the dictionary of its parameters. */
export const kSupportedAlgorithms: Record<string, Record<string, DictionaryName | null>> = ObjectSetPrototypeOf({}, null);
{
  const all = ObjectKeys(kAlgorithmDefinitions) as AlgorithmName[];
  for (let i = 0; i < all.length; i++) {
    const operations = kAlgorithmDefinitions[all[i]];
    const own = ObjectKeys(operations) as Operation[];
    for (let j = 0; j < own.length; j++) {
      kSupportedAlgorithms[own[j]] ??= ObjectSetPrototypeOf({}, null);
      kSupportedAlgorithms[own[j]][all[i]] = operations[own[j]] ?? null;
    }
  }
}

function registration(name: AlgorithmName, operation: Operation): DictionaryName | null | undefined {
  const operations = kAlgorithmDefinitions[name];
  return ObjectPrototypeHasOwnProperty(operations, operation) ? operations[operation] : undefined;
}

const kNormalizeOptions = { prefix: 'Failed to normalize algorithm', context: 'passed algorithm' };

export function normalizeAlgorithm(algorithm: unknown, operation: Operation): Algorithm {
  if (typeof algorithm === 'string') return normalizeAlgorithm({ name: algorithm }, operation);
  const initial = toAlgorithm(algorithm, kNormalizeOptions).name as string;
  const name = names.get(StringPrototypeToUpperCase(initial));
  const desired = name === undefined ? undefined : registration(name, operation);
  if (name === undefined || desired === undefined) throw notSupported();
  if (initial !== name) {
    for (let i = 0; i < initial.length; i++) {
      if (StringPrototypeCharCodeAt(initial, i) > 0x7f) throw notSupported();
    }
  }
  if (ArrayPrototypeIncludes(kExperimental, name)) {
    emitExperimentalWarning(`The ${name} Web Crypto API algorithm`);
  }
  if (desired === null) return { name };
  const { convertMembers, members } = dictionaries[desired];
  const converted = convertMembers(algorithm, kNormalizeOptions);
  converted.name = name;
  for (let i = 0; i < members.length; i++) {
    const { key, simple } = members[i];
    const value = converted[key];
    if (simple === 'BufferSource' && value) {
      converted[key] = new Uint8Array(bufferBytes(value as ArrayBuffer | ArrayBufferView));
    } else if (simple === 'HashAlgorithmIdentifier') {
      const normalized = normalizeAlgorithm(value, 'digest');
      if (!StringPrototypeStartsWith(normalized.name, 'SHA')) {
        throw notSupported(`Only SHA hashes are supported in ${desired}`);
      }
      converted[key] = normalized;
    }
  }
  return converted as Algorithm;
}

/** The checks on a normalized algorithm's members that come after its conversion. */
export function validateAlgorithm(algorithm: Algorithm, operation: Operation): void {
  if (operation === 'get key length' && algorithm.name === 'HMAC') return;
  const desired = registration(algorithm.name, operation);
  if (!desired) return;
  checkMembers(dictionaries[desired].members, algorithm);
}

function checkMembers(members: Member[], algorithm: Algorithm): void {
  for (let i = 0; i < members.length; i++) {
    const { key, check } = members[i];
    if (check === undefined) continue;
    const value = algorithm[key as keyof Algorithm];
    if (value !== undefined) check(value, algorithm);
  }
}

// What `internal/crypto/webidl` names: every converter and check of this file by its IDL name.
export const converters: Record<string, unknown> = {
  __proto__: null,
  ...webidl,
  AlgorithmIdentifier: toAlgorithmIdentifier,
  HashAlgorithmIdentifier: toAlgorithmIdentifier,
  BigInteger: toBigInteger,
  BufferSource: toBufferSource,
  CryptoKey: toCryptoKey,
  KeyFormat: toKeyFormat,
  'sequence<KeyUsage>': toKeyUsages,
  KeyUsage: toKeyUsage,
  JsonWebKey: toJsonWebKey,
  Algorithm: toAlgorithm,
  RsaKeyGenParams: dictionary('RsaKeyGenParams', rsaKeyGen).convert,
  ContextParams: dictionary('ContextParams', [bytes('context', false)]).convert,
};
export const validators: Record<string, (algorithm: Algorithm) => void> = ObjectSetPrototypeOf({}, null);
{
  const all = ObjectKeys(dictionaries) as DictionaryName[];
  for (let i = 0; i < all.length; i++) {
    const { convert, members } = dictionaries[all[i]];
    converters[all[i]] = convert;
    validators[all[i]] = (algorithm) => checkMembers(members, algorithm);
  }
}
