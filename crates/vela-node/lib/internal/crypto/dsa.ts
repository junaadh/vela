// DSA as OpenSSL does it: parameters, signatures and their checking. Numbers are big-endian
// bytes without leading zeros.

import { Buffer } from 'node:buffer';
import {
  bnModPow, generatePrime as hostGeneratePrime, hash as hostHash, randomBytes as hostRandomBytes,
} from 'vela:node/crypto';
import * as der from 'node:internal/crypto/der';
import { bitLength, magnitude } from 'node:internal/crypto/der';
import { opensslError } from 'node:internal/crypto/pkey';

const {
  BigInt, BigIntPrototypeToString, MathCeil, MathMax, StringPrototypePadStart, Uint8Array,
} = primordials;

function toNumber(bytes: Uint8Array): bigint {
  return BigInt(`0x${Buffer.from(bytes).toString('hex') || '0'}`);
}

function toBytes(number: bigint): Uint8Array {
  const hex = BigIntPrototypeToString(number, 16);
  return magnitude(Buffer.from(StringPrototypePadStart(hex, hex.length + (hex.length % 2), '0'), 'hex'));
}

function power(base: bigint, exponent: bigint, modulus: bigint): bigint {
  const out = bnModPow(toBytes(base), toBytes(exponent), toBytes(modulus));
  return toNumber(out as Uint8Array);
}

/** A number from 1 to `q - 1`. */
function secretBelow(q: bigint): bigint {
  // More bytes than `q` has, so that no number is much likelier than another.
  const bytes = hostRandomBytes(toBytes(q).length + 8)[2];
  return toNumber(bytes) % (q - 1n) + 1n;
}

export interface DsaKey {
  /** The DER `SEQUENCE` of `p, q, g`. */
  readonly parameters: Uint8Array;
  readonly x: Uint8Array;
}

const badParameters = () => opensslError('05000072', 'dsa routines', 'bad ffc parameters',
  'ERR_OSSL_DSA_BAD_FFC_PARAMETERS');
const badSizes = () => opensslError('030000E9', 'digital envelope routines', 'provider keymgmt failure',
  'ERR_OSSL_EVP_PROVIDER_KEYMGMT_FAILURE');

/** New parameters and a private key, of the sizes OpenSSL allows. */
export function generate(modulusLength: number, divisorLength: number | undefined): DsaKey {
  // OpenSSL makes short moduli a multiple of 64 bits.
  const bits = modulusLength < 2048 ? MathCeil(modulusLength / 64) * 64 : modulusLength;
  const size = divisorLength === undefined ? 224 : divisorLength || (bits < 2048 ? 160 : 256);
  if (modulusLength < 512 || modulusLength > 10000 || (size !== 160 && size !== 224 && size !== 256)) {
    throw badSizes();
  }
  if (bits < 1024) throw badParameters();
  const empty = new Uint8Array(0);
  const q = toNumber(hostGeneratePrime(size, false, empty, empty));
  const p = toNumber(hostGeneratePrime(bits, false, toBytes(2n * q), toBytes(1n)));
  let g = 1n;
  for (let h = 2n; g === 1n; h++) g = power(h, (p - 1n) / q, p);
  const parameters = der.sequence(der.integer(toBytes(p)), der.integer(toBytes(q)), der.integer(toBytes(g)));
  return { parameters, x: toBytes(secretBelow(q)) };
}

/** The leftmost bits of the digest of `data`, as many as `q` has. */
function digestNumber(algorithm: string, data: Uint8Array, q: Uint8Array, prehashed: boolean): bigint {
  const { 0: ok, 2: digest } = prehashed ? [true, '', data] as const : hostHash(algorithm, data, -1);
  if (!ok) throw opensslError('1C8000AE', 'Provider routines', 'digest not allowed', 'ERR_OSSL_DIGEST_NOT_ALLOWED');
  const excess = MathMax(digest.length * 8 - bitLength(q), 0);
  return toNumber(digest) >> BigInt(excess);
}

/** `r` and `s` of a signature of `data` by the private key in `pkcs8`, each as long as `q`. */
export function sign(algorithm: string, pkcs8: Uint8Array, data: Uint8Array, prehashed: boolean): Uint8Array {
  const { numbers, value } = der.finiteFieldKey(pkcs8, false);
  const p = toNumber(numbers[0]);
  const q = toNumber(numbers[1]);
  const g = toNumber(numbers[2]);
  const x = toNumber(value);
  const z = digestNumber(algorithm, data, numbers[1], prehashed);
  let r = 0n;
  let s = 0n;
  while (r === 0n || s === 0n) {
    const k = secretBelow(q);
    r = power(g, k, p) % q;
    // `q` is prime, so `k ^ (q - 2)` is the inverse of `k`.
    s = (power(k, q - 2n, q) * ((z + x * r) % q)) % q;
  }
  const size = numbers[1].length;
  const out = new Uint8Array(size * 2);
  out.set(toBytes(r), size - toBytes(r).length);
  out.set(toBytes(s), size * 2 - toBytes(s).length);
  return out;
}

/** The size of `r`, and of `s`, for the key in `spki`. */
export function scalarSize(spki: Uint8Array): number {
  return der.finiteFieldKey(spki, true).numbers[1].length;
}

/** Whether `r` and `s` sign `data` for the public key in `spki`. */
export function verify(algorithm: string, spki: Uint8Array, data: Uint8Array, first: Uint8Array,
  second: Uint8Array, prehashed: boolean): boolean {
  const { numbers, value } = der.finiteFieldKey(spki, true);
  const p = toNumber(numbers[0]);
  const q = toNumber(numbers[1]);
  const g = toNumber(numbers[2]);
  const z = digestNumber(algorithm, data, numbers[1], prehashed);
  const r = toNumber(first);
  const s = toNumber(second);
  if (r <= 0n || r >= q || s <= 0n || s >= q) return false;
  const inverse = power(s, q - 2n, q);
  const u = (z * inverse) % q;
  const v = (r * inverse) % q;
  return (power(g, u, p) * power(toNumber(value), v, p)) % p % q === r;
}
