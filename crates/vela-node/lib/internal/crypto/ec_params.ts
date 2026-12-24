// `paramEncoding: 'explicit'`: an EC key with the numbers of its curve written out in place of
// the curve's name. Keys are held by name; these rewrite the structures on the way in and out.

import * as der from 'node:internal/crypto/der';

const { ArrayPrototypePush, NumberParseInt, ObjectKeys, StringPrototypeSlice, Uint8Array } = primordials;

// The `ECParameters` OpenSSL writes for each curve.
const kParameters: { [curve: string]: string } = {
  prime256v1: '3081f7020101302c06072a8648ce3d0101022100ffffffff00000001000000000000000000000000ffffffffffffffff' +
    'ffffffff305b0420ffffffff00000001000000000000000000000000fffffffffffffffffffffffc04205ac635d8aa3a' +
    '93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604b031500c49d360886e704936a6678e1139d26b7819f7e' +
    '900441046b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c2964fe342e2fe1a7f9b8ee7eb4a' +
    '7c0f9e162bce33576b315ececbb6406837bf51f5022100ffffffff00000000ffffffffffffffffbce6faada7179e84f3' +
    'b9cac2fc632551020101',
  secp256k1: '3081e0020101302c06072a8648ce3d0101022100fffffffffffffffffffffffffffffffffffffffffffffffffffffffe' +
    'fffffc2f3044042000000000000000000000000000000000000000000000000000000000000000000420000000000000' +
    '000000000000000000000000000000000000000000000000000704410479be667ef9dcbbac55a06295ce870b07029bfc' +
    'db2dce28d959f2815b16f81798483ada7726a3c4655da4fbfc0e1108a8fd17b448a68554199c47d08ffb10d4b8022100' +
    'fffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141020101',
  secp384r1: '30820157020101303c06072a8648ce3d0101023100ffffffffffffffffffffffffffffffffffffffffffffffffffffff' +
    'fffffffffeffffffff0000000000000000ffffffff307b0430ffffffffffffffffffffffffffffffffffffffffffffff' +
    'fffffffffffffffffeffffffff0000000000000000fffffffc0430b3312fa7e23ee7e4988e056be3f82d19181d9c6efe' +
    '8141120314088f5013875ac656398d8a2ed19d2a85c8edd3ec2aef031500a335926aa319a27a1d00896a6773a4827acd' +
    'ac73046104aa87ca22be8b05378eb1c71ef320ad746e1d3b628ba79b9859f741e082542a385502f25dbf55296c3a545e' +
    '3872760ab73617de4a96262c6f5d9e98bf9292dc29f8f41dbd289a147ce9da3113b5f0b8c00a60b1ce1d7e819d7a431d' +
    '7c90ea0e5f023100ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77a' +
    'ecec196accc52973020101',
  secp521r1: '308201c3020101304d06072a8648ce3d0101024201ffffffffffffffffffffffffffffffffffffffffffffffffffffff' +
    'ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff30819f044201ffffffff' +
    'ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff' +
    'fffffffffffffffffffffffffc04420051953eb9618e1c9a1f929a21a0b68540eea2da725b99b315f3b8b489918ef109' +
    'e156193951ec7e937b1652c0bd3bb1bf073573df883d2c34f1ef451fd46b503f00031500d09e8800291cb85396cc6717' +
    '393284aaa0da64ba0481850400c6858e06b70404e9cd9e3ecb662395b4429c648139053fb521f828af606b4d3dbaa14b' +
    '5e77efe75928fe1dc127a2ffa8de3348b3c1856a429bf97e7e31c2e5bd66011839296a789a3bc0045c8a5fb42c7d1bd9' +
    '98f54449579b446817afbd17273e662c97ee72995ef42640c550b9013fad0761353c7086a272c24088be94769fd16650' +
    '024201fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffa51868783bf2f966b7fcc0148' +
    'f709a5d03bb5c9b8899c47aebb6fb71e91386409020101',
};

const kNames: { [curve: string]: string } = {
  prime256v1: '2a8648ce3d030107',
  secp256k1: '2b8104000a',
  secp384r1: '2b81040022',
  secp521r1: '2b81040023',
};

function bytes(hex: string): Uint8Array {
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = NumberParseInt(StringPrototypeSlice(hex, 2 * i, 2 * i + 2), 16);
  return out;
}

function same(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

type Numbers = { p: Uint8Array; a: Uint8Array; b: Uint8Array; g: Uint8Array; n: Uint8Array };

// SEQUENCE { version, SEQUENCE { prime-field, p }, SEQUENCE { a, b, seed? }, G, n, h? }
function numbers(body: Uint8Array): Numbers {
  const fields = der.children(body);
  const curve = der.children(fields[2].body);
  return {
    p: der.unsigned(der.children(fields[1].body)[1].body),
    a: der.unsigned(curve[0].body),
    b: der.unsigned(curve[1].body),
    g: fields[3].body,
    n: der.unsigned(fields[4].body),
  };
}

// The generator may be written whole, or as its x and the parity of its y.
function sameGenerator(given: Uint8Array, whole: Uint8Array): boolean {
  if (given[0] !== 2 && given[0] !== 3) return same(given, whole);
  const size = (whole.length - 1) / 2;
  return same(der.part(given, 1), der.part(whole, 1, 1 + size)) && (given[0] & 1) === (whole[whole.length - 1] & 1);
}

function curveOf(body: Uint8Array): string | undefined {
  const given = numbers(body);
  const curves = ObjectKeys(kParameters);
  for (let i = 0; i < curves.length; i++) {
    const known = numbers(der.read(bytes(kParameters[curves[i]])).body);
    if (same(given.p, known.p) && same(given.a, known.a) && same(given.b, known.b) && same(given.n, known.n) &&
        sameGenerator(given.g, known.g)) {
      return curves[i];
    }
  }
}

type Swap = (parameters: der.Item) => Uint8Array | undefined;

const encode = (item: der.Item): Uint8Array => der.tlv(item.tag, item.body);

function encodeAll(items: der.Item[]): Uint8Array[] {
  const out: Uint8Array[] = [];
  for (let i = 0; i < items.length; i++) ArrayPrototypePush(out, encode(items[i]));
  return out;
}

const kEcPublicKey = bytes('2a8648ce3d0201');

// The parts with the parameters of an `AlgorithmIdentifier` or a SEC1 `[0]` swapped;
// undefined when nothing was.
function inAlgorithm(item: der.Item, swap: Swap): Uint8Array | undefined {
  const fields = der.children(item.body);
  if (fields.length < 2 || !same(fields[0].body, kEcPublicKey)) return;
  const parameters = swap(fields[1]);
  if (parameters !== undefined) return der.sequence(encode(fields[0]), parameters);
}

function inSec1(data: Uint8Array, swap: Swap): Uint8Array | undefined {
  const fields = der.children(der.read(data).body);
  const out = encodeAll(fields);
  let changed = false;
  for (let i = 2; i < fields.length; i++) {
    if (fields[i].tag !== 0xa0) continue;
    const parameters = swap(der.read(fields[i].body));
    if (parameters === undefined) continue;
    out[i] = der.tlv(0xa0, parameters);
    changed = true;
  }
  if (changed) return der.sequence(...out);
}

// An SPKI, a PKCS#8 or a SEC1 structure with its parameters swapped.
function rewrite(data: Uint8Array, swap: Swap): Uint8Array | undefined {
  const fields = der.children(der.read(data).body);
  if (fields.length < 2) return;
  const out = encodeAll(fields);
  if (fields[0].tag === 0x30 && fields[1].tag === 0x03) {
    const algorithm = inAlgorithm(fields[0], swap);
    if (algorithm === undefined) return;
    out[0] = algorithm;
  } else if (fields[0].tag === 0x02 && fields[1].tag === 0x30 && fields.length > 2 && fields[2].tag === 0x04) {
    const algorithm = inAlgorithm(fields[1], swap);
    if (algorithm === undefined) return;
    out[1] = algorithm;
    const inner = inSec1(fields[2].body, swap);
    if (inner !== undefined) out[2] = der.tlv(0x04, inner);
  } else {
    return inSec1(data, swap);
  }
  return der.sequence(...out);
}

/**
 * The structure with its curve named, when it had the numbers of a curve here instead;
 * undefined for any other, a structure that does not read included.
 */
export function toNamed(data: Uint8Array): Uint8Array | undefined {
  try {
    return rewrite(data, (parameters) => {
      if (parameters.tag !== 0x30) return;
      const curve = curveOf(parameters.body);
      if (curve !== undefined) return der.tlv(0x06, bytes(kNames[curve]));
    });
  } catch {
    return;
  }
}

/** The structure with the numbers of `curve`, by OpenSSL's name, in place of its name. */
export function toExplicit(data: Uint8Array, curve: string): Uint8Array {
  return rewrite(data, (parameters) => parameters.tag === 0x06 ? bytes(kParameters[curve]) : undefined) ?? data;
}
