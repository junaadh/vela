// Ported from Node.js v26.12.1, lib/internal/crypto/random.js (MIT: see crates/vela-node/LICENSE):
// `generatePrime` and `checkPrime`. The rest of that file is in core.ts.

import { Buffer } from 'node:buffer';
import { isPrime, generatePrime as hostGeneratePrime } from 'vela:node/crypto';
import { codes } from 'node:internal/errors';
import { validateBoolean, validateFunction, validateInt32, validateObject } from 'node:internal/validators';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';
import { codedError, opensslError } from 'node:internal/crypto/pkey';

const {
  BigInt,
  BigIntPrototypeToString,
  DataViewPrototypeGetBuffer,
  DataViewPrototypeGetByteLength,
  DataViewPrototypeGetByteOffset,
  StringPrototypePadStart,
  TypedArrayPrototypeGetBuffer,
  TypedArrayPrototypeGetByteLength,
  TypedArrayPrototypeGetByteOffset,
  TypedArrayPrototypeGetSymbolToStringTag,
  Uint8Array,
} = primordials;

const { ERR_INVALID_ARG_TYPE, ERR_OUT_OF_RANGE } = codes;

// OpenSSL reads no number of more words than this.
const kMaxBignumBytes = 67108856;

export interface PrimeOptions {
  safe?: boolean;
  bigint?: boolean;
  add?: bigint | ArrayBuffer | ArrayBufferView;
  rem?: bigint | ArrayBuffer | ArrayBufferView;
}

type Callback<T> = (err: Error | undefined | null, value?: T) => void;

function bytesOf(value: ArrayBuffer | ArrayBufferView): Uint8Array {
  if (!isArrayBufferView(value)) return new Uint8Array(value);
  if (TypedArrayPrototypeGetSymbolToStringTag(value) === undefined) {
    const view = value as DataView;
    return new Uint8Array(DataViewPrototypeGetBuffer(view), DataViewPrototypeGetByteOffset(view),
      DataViewPrototypeGetByteLength(view));
  }
  const view = value as Uint8Array;
  return new Uint8Array(TypedArrayPrototypeGetBuffer(view), TypedArrayPrototypeGetByteOffset(view),
    TypedArrayPrototypeGetByteLength(view));
}

/** `bytes` without its leading zeros. */
function magnitude(bytes: Uint8Array): Uint8Array {
  let start = 0;
  while (start < bytes.length && bytes[start] === 0) start++;
  return new Uint8Array(TypedArrayPrototypeGetBuffer(bytes), TypedArrayPrototypeGetByteOffset(bytes) + start,
    TypedArrayPrototypeGetByteLength(bytes) - start);
}

function bitLength(bytes: Uint8Array): number {
  if (bytes.length === 0) return 0;
  let bits = (bytes.length - 1) * 8;
  for (let top = bytes[0]; top !== 0; top >>= 1) bits++;
  return bits;
}

/** Whether `a > b`, for numbers without leading zeros. */
function greater(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return a.length > b.length;
  for (let i = 0; i < a.length; i++) {
    if (a[i] !== b[i]) return a[i] > b[i];
  }
  return false;
}

function unsignedBigIntToBuffer(bigint: bigint, name: string): Buffer {
  if (bigint < 0) {
    throw new ERR_OUT_OF_RANGE(name, '>= 0', bigint);
  }

  const hex = BigIntPrototypeToString(bigint, 16);
  const padded = StringPrototypePadStart(hex, hex.length + (hex.length % 2), '0');
  return Buffer.from(padded, 'hex');
}

export function arrayBufferToUnsignedBigInt(buf: ArrayBuffer): bigint {
  return BigInt(`0x${Buffer.from(buf).toString('hex') || '0'}`);
}

function primeOption(value: unknown, name: string): Uint8Array {
  if (value === undefined) return new Uint8Array(0);
  if (typeof value === 'bigint') return magnitude(unsignedBigIntToBuffer(value, name));
  if (!isAnyArrayBuffer(value) && !isArrayBufferView(value)) {
    throw new ERR_INVALID_ARG_TYPE(name, ['ArrayBuffer', 'TypedArray', 'Buffer', 'DataView', 'bigint'], value);
  }
  return magnitude(bytesOf(value as ArrayBuffer | ArrayBufferView));
}

/** Checks the arguments at once, and returns what makes the prime. */
function primeJob(size: number, options: PrimeOptions): () => ArrayBuffer | bigint {
  validateObject(options, 'options');

  const { safe = false, bigint = false, add, rem } = options;

  validateBoolean(safe, 'options.safe');
  validateBoolean(bigint, 'options.bigint');

  const addBytes = primeOption(add, 'options.add');
  const remBytes = primeOption(rem, 'options.rem');
  if (add !== undefined) {
    if (bitLength(addBytes) > size) throw codedError(RangeError, 'ERR_OUT_OF_RANGE', 'invalid options.add');
    if (rem !== undefined && !greater(addBytes, remBytes)) {
      throw codedError(RangeError, 'ERR_OUT_OF_RANGE', 'invalid options.rem');
    }
  }

  return () => {
    // As `BN_generate_prime_ex` refuses them: no safe prime has 2, 4 or 5 bits.
    if (size < 2 || (safe && add === undefined && size < 6 && size !== 3)) {
      throw opensslError('01800076', 'bignum routines', 'bits too small', 'ERR_OSSL_BN_BITS_TOO_SMALL');
    }
    const found = hostGeneratePrime(size, safe, addBytes, remBytes);
    const out = new ArrayBuffer(found.length);
    new Uint8Array(out).set(found);
    return bigint ? arrayBufferToUnsignedBigInt(out) : out;
  };
}

export function generatePrime(size: number, callback: Callback<ArrayBuffer | bigint>): void;
export function generatePrime(size: number, options: PrimeOptions, callback: Callback<ArrayBuffer | bigint>): void;
export function generatePrime(
  size: number,
  options: PrimeOptions | Callback<ArrayBuffer | bigint>,
  callback?: Callback<ArrayBuffer | bigint>,
): void {
  validateInt32(size, 'size', 1);
  if (typeof options === 'function') {
    callback = options;
    options = {};
  }
  validateFunction(callback, 'callback');
  const done = callback as Callback<ArrayBuffer | bigint>;

  const job = primeJob(size, options);
  process.nextTick(() => {
    let prime: ArrayBuffer | bigint;
    try {
      prime = job();
    } catch (error) {
      done(error as Error);
      return;
    }
    done(undefined, prime);
  });
}

export function generatePrimeSync(size: number, options: PrimeOptions = {}): ArrayBuffer | bigint {
  validateInt32(size, 'size', 1);
  return primeJob(size, options)();
}

/** Checks the arguments at once, and returns what tests the number. */
function checkJob(candidate: Uint8Array, options: { checks?: number }): () => boolean {
  validateObject(options, 'options');
  const { checks = 0 } = options;

  // The checks option is unsigned but must fit into a signed C int for OpenSSL.
  validateInt32(checks, 'options.checks', 0);

  const digits = magnitude(candidate);
  if (digits.length > kMaxBignumBytes) {
    throw opensslError('01800072', 'bignum routines', 'bignum too long', 'ERR_OSSL_BN_BIGNUM_TOO_LONG');
  }
  return () => isPrime(digits, checks + 0);
}

function candidateBytes(candidate: unknown): Uint8Array {
  if (typeof candidate === 'bigint') return unsignedBigIntToBuffer(candidate, 'candidate');
  if (!isAnyArrayBuffer(candidate) && !isArrayBufferView(candidate)) {
    throw new ERR_INVALID_ARG_TYPE('candidate', ['ArrayBuffer', 'TypedArray', 'Buffer', 'DataView', 'bigint'],
      candidate);
  }
  return bytesOf(candidate as ArrayBuffer | ArrayBufferView);
}

export function checkPrime(candidate: unknown, callback: Callback<boolean>): void;
export function checkPrime(candidate: unknown, options: { checks?: number }, callback: Callback<boolean>): void;
export function checkPrime(
  candidate: unknown,
  options: { checks?: number } | Callback<boolean> = {},
  callback?: Callback<boolean>,
): void {
  const bytes = candidateBytes(candidate);
  if (typeof options === 'function') {
    callback = options;
    options = {};
  }
  validateFunction(callback, 'callback');
  const done = callback as Callback<boolean>;

  const job = checkJob(bytes, options);
  process.nextTick(() => done(undefined, job()));
}

export function checkPrimeSync(candidate: unknown, options: { checks?: number } = {}): boolean {
  return checkJob(candidateBytes(candidate), options)();
}
