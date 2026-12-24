// The DER that Web Crypto's keys and signatures are written in: what OpenSSL writes.

import { dataError, operationError, part } from 'node:internal/crypto/webcrypto_util';
export { part };

const { ArrayPrototypePush, ArrayPrototypeUnshift, TypedArrayPrototypeSet, Uint8Array } = primordials;

const kRsaEncryption = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
const kEcPublicKey = [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const kCurveOids: Record<string, number[]> = {
  'P-256': [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07],
  'P-384': [0x2b, 0x81, 0x04, 0x00, 0x22],
  'P-521': [0x2b, 0x81, 0x04, 0x00, 0x23],
  secp256k1: [0x2b, 0x81, 0x04, 0x00, 0x0a],
};

export type OkpName = 'Ed25519' | 'X25519';
const kOkpOids: Record<OkpName, number[]> = {
  Ed25519: [0x2b, 0x65, 0x70],
  X25519: [0x2b, 0x65, 0x6e],
};

/** The bytes of a field element and a scalar of the named curve. */
export function curveBytes(curve: string): number {
  return curve === 'P-256' || curve === 'secp256k1' ? 32 : curve === 'P-384' ? 48 : 66;
}

function length(n: number): number[] {
  if (n < 128) return [n];
  const bytes: number[] = [];
  let value = n;
  while (value > 0) {
    ArrayPrototypeUnshift(bytes, value & 0xff);
    value >>= 8;
  }
  ArrayPrototypeUnshift(bytes, 0x80 | bytes.length);
  return bytes;
}

export function concat(parts: readonly (Uint8Array | number[])[]): Uint8Array {
  let size = 0;
  for (let i = 0; i < parts.length; i++) size += parts[i].length;
  const out = new Uint8Array(size);
  let offset = 0;
  for (let i = 0; i < parts.length; i++) {
    TypedArrayPrototypeSet(out, parts[i], offset);
    offset += parts[i].length;
  }
  return out;
}

export function tlv(tag: number, ...parts: (Uint8Array | number[])[]): Uint8Array {
  const body = concat(parts);
  return concat([[tag], length(body.length), body]);
}

export function sequence(...parts: Uint8Array[]): Uint8Array {
  return tlv(0x30, ...parts);
}

/** A non-negative INTEGER. */
export function integer(bytes: Uint8Array): Uint8Array {
  const digits = unsigned(bytes);
  return digits[0] & 0x80 ? tlv(0x02, [0], digits) : tlv(0x02, digits);
}

export function bitString(bytes: Uint8Array): Uint8Array {
  return tlv(0x03, [0], bytes);
}

/** `bytes` without its leading zeros, one byte at least. */
export function unsigned(bytes: Uint8Array): Uint8Array {
  let start = 0;
  while (start < bytes.length - 1 && bytes[start] === 0) start++;
  return part(bytes, start);
}

/** `bytes` as a number of `size` bytes. */
export function padLeft(bytes: Uint8Array, size: number): Uint8Array {
  const digits = unsigned(bytes);
  if (digits.length > size) throw dataError();
  const out = new Uint8Array(size);
  TypedArrayPrototypeSet(out, digits, size - digits.length);
  return out;
}

export type Item = { tag: number; body: Uint8Array; next: number };

export function read(data: Uint8Array, offset = 0): Item {
  if (offset + 1 >= data.length) throw dataError();
  const tag = data[offset];
  let i = offset + 1;
  let size = data[i++];
  if (size & 0x80) {
    const count = size & 0x7f;
    if (count === 0 || count > 4 || i + count > data.length) throw dataError();
    size = 0;
    for (let n = 0; n < count; n++) size = size * 256 + data[i++];
  }
  if (i + size > data.length) throw dataError();
  return { tag, body: part(data, i, i + size), next: i + size };
}

export function children(body: Uint8Array): Item[] {
  const out: Item[] = [];
  let offset = 0;
  while (offset < body.length) {
    const item = read(body, offset);
    ArrayPrototypePush(out, item);
    offset = item.next;
  }
  return out;
}

/** Whether `data` is DER of an SPKI, not PEM or another structure. */
export const kDhOid = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x03, 0x01];
export const kDsaOid = [0x2a, 0x86, 0x48, 0xce, 0x38, 0x04, 0x01];

/**
 * The parameters and the number of a DH or DSA key: `y` of an SPKI, `x` of a PKCS#8. The
 * numbers of the parameters are `p, g` for DH and `p, q, g` for DSA.
 */
export function finiteFieldKey(data: Uint8Array, isPublic: boolean) {
  const fields = children(read(data).body);
  const algorithm = children(fields[isPublic ? 0 : 1].body);
  const items = children(algorithm[1].body);
  const numbers: Uint8Array[] = [];
  for (let i = 0; i < items.length; i++) ArrayPrototypePush(numbers, unsigned(items[i].body));
  return {
    parameters: tlv(0x30, algorithm[1].body),
    numbers,
    value: unsigned(read(isPublic ? spkiBits(data) : fields[2].body).body),
  };
}

export function finiteFieldSpki(oid: number[], parameters: Uint8Array, y: Uint8Array): Uint8Array {
  return sequence(sequence(tlv(0x06, oid), parameters), bitString(integer(y)));
}

export function finiteFieldPkcs8(oid: number[], parameters: Uint8Array, x: Uint8Array): Uint8Array {
  return sequence(integer(new Uint8Array([0])), sequence(tlv(0x06, oid), parameters), tlv(0x04, integer(x)));
}

/** `bytes` without its leading zeros. */
export function magnitude(bytes: Uint8Array): Uint8Array {
  let start = 0;
  while (start < bytes.length && bytes[start] === 0) start++;
  return part(bytes, start);
}

export function bitLength(bytes: Uint8Array): number {
  if (bytes.length === 0) return 0;
  let bits = (bytes.length - 1) * 8;
  for (let top = bytes[0]; top !== 0; top >>= 1) bits++;
  return bits;
}

/** Whether `a > b`, for numbers without leading zeros. */
export function greater(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return a.length > b.length;
  for (let i = 0; i < a.length; i++) {
    if (a[i] !== b[i]) return a[i] > b[i];
  }
  return false;
}

export function isSpki(data: Uint8Array): boolean {
  if (data[0] !== 0x30) return false;
  const kids = children(read(data).body);
  return kids.length === 2 && kids[0].tag === 0x30 && kids[1].tag === 0x03;
}

/** The same for PKCS#8. */
export function isPkcs8(data: Uint8Array): boolean {
  if (data[0] !== 0x30) return false;
  const kids = children(read(data).body);
  return kids.length >= 3 && kids[0].tag === 0x02 && kids[1].tag === 0x30 && kids[2].tag === 0x04;
}

/** The public key's bytes of an SPKI. */
export function spkiBits(spki: Uint8Array): Uint8Array {
  const kids = children(read(spki).body);
  if (kids.length < 2 || kids[1].body.length < 2) throw dataError();
  return part(kids[1].body, 1);
}

export function ecSpki(curve: string, point: Uint8Array): Uint8Array {
  return sequence(sequence(tlv(0x06, kEcPublicKey), tlv(0x06, kCurveOids[curve])), bitString(point));
}

export function ecPkcs8(curve: string, scalar: Uint8Array, point: Uint8Array): Uint8Array {
  const key = sequence(integer(new Uint8Array([1])), tlv(0x04, scalar), tlv(0xa1, bitString(point)));
  return sequence(
    integer(new Uint8Array([0])),
    sequence(tlv(0x06, kEcPublicKey), tlv(0x06, kCurveOids[curve])),
    tlv(0x04, key),
  );
}

/** The private scalar of an EC PKCS#8 key. */
export function ecScalar(pkcs8: Uint8Array): Uint8Array {
  const octets = children(read(pkcs8).body)[2].body;
  const kids = children(read(octets).body);
  if (kids.length < 2 || kids[1].tag !== 0x04) throw dataError();
  return kids[1].body;
}

export function okpSpki(name: OkpName, key: Uint8Array): Uint8Array {
  return sequence(sequence(tlv(0x06, kOkpOids[name])), bitString(key));
}

export function okpPkcs8(name: OkpName, scalar: Uint8Array): Uint8Array {
  return sequence(integer(new Uint8Array([0])), sequence(tlv(0x06, kOkpOids[name])), tlv(0x04, tlv(0x04, scalar)));
}

/** The 32 private bytes of an Ed25519 or X25519 PKCS#8 key. */
export function okpScalar(pkcs8: Uint8Array): Uint8Array {
  const octets = children(read(pkcs8).body)[2].body;
  return read(octets).body;
}

/** The `AlgorithmIdentifier` of an RSA key. */
export function rsaIdentifier(): Uint8Array {
  return sequence(tlv(0x06, kRsaEncryption), tlv(0x05));
}

export function rsaSpki(n: Uint8Array, e: Uint8Array): Uint8Array {
  return sequence(rsaIdentifier(), bitString(sequence(integer(n), integer(e))));
}

/** PKCS#1 `RSAPrivateKey` of n, e, d, p, q, dp, dq and qi. */
export function rsaPkcs1(numbers: readonly Uint8Array[]): Uint8Array {
  const parts = [integer(new Uint8Array([0]))];
  for (let i = 0; i < numbers.length; i++) ArrayPrototypePush(parts, integer(numbers[i]));
  return sequence(...parts);
}

/** The integers of a PKCS#1 RSA key. */
export function integers(pkcs1: Uint8Array): Uint8Array[] {
  const kids = children(read(pkcs1).body);
  const out: Uint8Array[] = [];
  for (let i = 0; i < kids.length; i++) {
    if (kids[i].tag !== 0x02) {
      // A key of more than two primes ends with a SEQUENCE of the others.
      if (i >= 9) break;
      throw dataError();
    }
    ArrayPrototypePush(out, unsigned(kids[i].body));
  }
  return out;
}

/** An ECDSA signature as Web Crypto has it, `r` and `s` side by side, from its DER. */
export function signatureFromDer(der: Uint8Array, size: number): Uint8Array {
  const kids = children(read(der).body);
  if (kids.length !== 2) throw operationError();
  return concat([padLeft(kids[0].body, size), padLeft(kids[1].body, size)]);
}

export function signatureToDer(signature: Uint8Array): Uint8Array {
  const half = signature.length / 2;
  return sequence(integer(part(signature, 0, half)), integer(part(signature, half)));
}
