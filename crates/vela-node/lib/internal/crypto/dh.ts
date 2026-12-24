// Finite field Diffie-Hellman as OpenSSL does it: what Node's `_DiffieHellman` binding answers.
// Numbers are big-endian bytes without leading zeros.

import { Buffer } from 'node:buffer';
import {
  bnModPow, generatePrime as hostGeneratePrime, isPrime, randomBytes as hostRandomBytes,
} from 'vela:node/crypto';
import { bitLength, greater, magnitude } from 'node:internal/crypto/der';
import { kGroups } from 'node:internal/crypto/dh_groups';
import { codedError, opensslError } from 'node:internal/crypto/pkey';

const {
  Error, RangeError, StringPrototypeToLowerCase, TypeError, TypedArrayPrototypeSet, Uint8Array,
} = primordials;

const kCheckPNotPrime = 1;
const kCheckPNotSafePrime = 2;
const kNotSuitableGenerator = 8;
const kModulusTooSmall = 128;
const kModulusTooLarge = 256;
export interface DhParameters {
  readonly prime: Uint8Array;
  readonly generator: Uint8Array;
}

const badGenerator = () => opensslError('02800065', 'Diffie-Hellman routines', 'bad generator',
  'ERR_OSSL_DH_BAD_GENERATOR');
const invalidState = (message: string) => codedError(Error, 'ERR_CRYPTO_INVALID_STATE', message);
const operationFailed = (message: string) => codedError(Error, 'ERR_CRYPTO_OPERATION_FAILED', message);
const keyLength = (message: string) => codedError(RangeError as ErrorConstructor, 'ERR_CRYPTO_INVALID_KEYLEN',
  message);

function small(value: number): Uint8Array {
  const bytes = new Uint8Array(4);
  for (let i = 3; i >= 0; i--, value >>>= 8) bytes[i] = value;
  return magnitude(bytes);
}

/** `base ^ exponent mod prime`. */
export function modPow(base: Uint8Array, exponent: Uint8Array, prime: Uint8Array): Uint8Array {
  const out = bnModPow(base, exponent, prime);
  if (out === undefined) throw operationFailed('Failed to compute shared secret');
  return magnitude(out);
}

/** `bytes` in front-padded form, as long as the prime: how a shared secret leaves. */
export function padded(bytes: Uint8Array, prime: Uint8Array): Uint8Array {
  const out = new Uint8Array(prime.length);
  TypedArrayPrototypeSet(out, bytes, prime.length - bytes.length);
  return out;
}

/** The prime of a group, or undefined for a name that is none. */
function groupPrime(name: string): Uint8Array | undefined {
  const hex = kGroups[StringPrototypeToLowerCase(name)];
  return typeof hex === 'string' ? Buffer.from(hex, 'hex') : undefined;
}

export function group(name: string): DhParameters {
  const prime = groupPrime(name);
  if (prime === undefined) throw codedError(Error, 'ERR_CRYPTO_UNKNOWN_DH_GROUP', 'Unknown DH group');
  return { prime, generator: small(2) };
}

/** Whether `prime` is that of one of the groups, which needs no test. */
function isGroupPrime(prime: Uint8Array): boolean {
  const bits = bitLength(prime);
  if (bits !== 768 && bits !== 1024 && bits !== 1536 && bits !== 2048 && bits !== 3072 && bits !== 4096 &&
      bits !== 6144 && bits !== 8192) {
    return false;
  }
  const names = ['modp1', 'modp2', 'modp5', 'modp14', 'modp15', 'modp16', 'modp17', 'modp18'];
  for (let i = 0; i < names.length; i++) {
    const known = groupPrime(names[i]) as Uint8Array;
    if (known.length === prime.length && !greater(known, prime) && !greater(prime, known)) return true;
  }
  return false;
}

export const kMinModulusBits = 512;

export const modulusTooSmall = () => opensslError('0280007E', 'Diffie-Hellman routines', 'modulus too small',
  'ERR_OSSL_DH_MODULUS_TOO_SMALL');

/** New parameters with a safe prime of `bits` bits that suits `generator`. */
export function generateParameters(bits: number, generator: number): DhParameters {
  if (bits < 2) throw modulusTooSmall();
  if (generator < 2) throw badGenerator();
  if (bits < kMinModulusBits) {
    throw codedError(TypeError as ErrorConstructor, 'ERR_INVALID_ARG_VALUE', 'Invalid DH parameters');
  }
  // OpenSSL's choice of remainder for each generator.
  const add = generator === 2 ? 24 : generator === 5 ? 60 : 12;
  const rem = generator === 2 ? 23 : generator === 5 ? 59 : 11;
  return { prime: magnitude(hostGeneratePrime(bits, true, small(add), small(rem))), generator: small(generator) };
}

/** Parameters as given, refusing what OpenSSL refuses. */
export function parameters(prime: Uint8Array, generator: number | Uint8Array): DhParameters {
  const p = magnitude(prime);
  if (typeof generator === 'number') {
    if (generator < 2) throw badGenerator();
    return { prime: p, generator: small(generator) };
  }
  const g = magnitude(generator);
  if (bitLength(g) < 2 || (bitLength(p) >= kMinModulusBits && !greater(p, g))) throw badGenerator();
  return { prime: p, generator: g };
}

/** `p - 1`, for `p` above zero. */
function less(p: Uint8Array): Uint8Array {
  const out = new Uint8Array(p);
  let i = out.length - 1;
  while (i >= 0 && out[i] === 0) out[i--] = 0xff;
  if (i >= 0) out[i]--;
  return magnitude(out);
}

/** The flags of OpenSSL's `DH_check`. */
export function check({ prime, generator }: DhParameters): number {
  const bits = bitLength(prime);
  const known = isGroupPrime(prime);
  const odd = bits > 0 && (prime[prime.length - 1] & 1) === 1;
  let flags = 0;
  if (!odd) flags |= kCheckPNotPrime;
  if (bits === 0 || !greater(less(prime), generator)) flags |= kNotSuitableGenerator;
  if (bits < kMinModulusBits) flags |= kModulusTooSmall;
  if (bits > 10000) return flags | kModulusTooLarge;
  if (known) return flags;
  if (!isPrime(prime, 0)) return flags | kCheckPNotPrime;
  // (p - 1) / 2
  const half = new Uint8Array(prime.length);
  for (let i = 0; i < prime.length; i++) half[i] = (prime[i] >> 1) | (i > 0 ? (prime[i - 1] & 1) << 7 : 0);
  return isPrime(half, 0) ? flags : flags | kCheckPNotSafePrime;
}

/** A new private key. */
export function privateKey({ prime, generator }: DhParameters): Uint8Array {
  const bits = bitLength(prime);
  if (bits < kMinModulusBits) throw operationFailed('Key generation failed');
  let length = bits - 1;
  // A group's key is twice as long as the group is strong.
  if (generator.length === 1 && generator[0] === 2 && bits >= 1536 && isGroupPrime(prime)) {
    length = bits === 1536 ? 200 : bits === 2048 ? 225 : bits === 3072 ? 275 : bits === 4096 ? 325
      : bits === 6144 ? 375 : 400;
  }
  const bytes = new Uint8Array(hostRandomBytes((length + 7) >> 3)[2]);
  const top = (length - 1) & 7;
  bytes[0] &= (2 << top) - 1;
  bytes[0] |= 1 << top;
  return bytes;
}

export class Dh {
  declare readonly parameters: DhParameters;
  declare readonly verifyError: number;
  declare publicKey: Uint8Array | null;
  declare privateKey: Uint8Array | null;

  constructor(given: DhParameters, verifyError: number) {
    this.parameters = given;
    this.verifyError = verifyError;
    this.publicKey = null;
    this.privateKey = null;
  }

  /** Makes a private key if there is none, and the public key that goes with it. */
  generateKeys(): Uint8Array {
    const { prime, generator } = this.parameters;
    if (bitLength(prime) < kMinModulusBits) throw operationFailed('Key generation failed');
    this.privateKey ??= privateKey(this.parameters);
    this.publicKey = modPow(generator, this.privateKey, prime);
    return this.publicKey;
  }

  computeSecret(other: Uint8Array): Uint8Array {
    const { prime } = this.parameters;
    const theirs = magnitude(other);
    if (bitLength(theirs) < 2) throw keyLength('Supplied key is too small');
    if (prime.length === 0 || !greater(less(prime), theirs)) throw keyLength('Supplied key is too large');
    if (this.privateKey === null) throw operationFailed('Failed to compute shared secret');
    return padded(modPow(theirs, this.privateKey, prime), prime);
  }

  getPublicKey(): Uint8Array {
    if (this.publicKey === null) throw invalidState('No public key - did you forget to generate one?');
    return this.publicKey;
  }

  getPrivateKey(): Uint8Array {
    if (this.privateKey === null) throw invalidState('No private key - did you forget to generate one?');
    return this.privateKey;
  }
}
