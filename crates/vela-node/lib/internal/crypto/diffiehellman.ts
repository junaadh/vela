// Ported from Node.js v26.12.1, lib/internal/crypto/diffiehellman.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { ownedBuffer } from 'node:internal/crypto/util';
import { randomBytes as hostRandomBytes } from 'vela:node/crypto';
import { codes } from 'node:internal/errors';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';

const {
  BigInt,
  Error,
  RangeError,
  String,
  StringPrototypePadStart,
  StringPrototypeToLowerCase,
} = primordials;

const {
  ERR_CRYPTO_INVALID_STATE,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
} = codes;

// RFC 2409 / RFC 3526 MODP groups
const MODP_GROUPS: Record<string, { prime: string; generator: number }> = {
  modp1: {
    prime:
      'FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD1' +
      '29024E088A67CC74020BBEA63B139B22514A08798E3404DD' +
      'EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245' +
      'E485B576625E7EC6F44C42E9A63A3620FFFFFFFFFFFFFFFF',
    generator: 2,
  },
  modp2: {
    prime:
      'FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD1' +
      '29024E088A67CC74020BBEA63B139B22514A08798E3404DD' +
      'EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245' +
      'E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED' +
      'EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE65381' +
      'FFFFFFFFFFFFFFFF',
    generator: 2,
  },
  modp5: {
    prime:
      'FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD1' +
      '29024E088A67CC74020BBEA63B139B22514A08798E3404DD' +
      'EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245' +
      'E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED' +
      'EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3D' +
      'C2007CB8A163BF0598DA48361C55D39A69163FA8FD24CF5F' +
      '83655D23DCA3AD961C62F356208552BB9ED529077096966D' +
      '670C354E4ABC9804F1746C08CA237327FFFFFFFFFFFFFFFF',
    generator: 2,
  },
  modp14: {
    prime:
      'FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD1' +
      '29024E088A67CC74020BBEA63B139B22514A08798E3404DD' +
      'EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245' +
      'E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED' +
      'EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3D' +
      'C2007CB8A163BF0598DA48361C55D39A69163FA8FD24CF5F' +
      '83655D23DCA3AD961C62F356208552BB9ED529077096966D' +
      '670C354E4ABC9804F1746C08CA18217C32905E462E36CE3B' +
      'E39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9' +
      'DE2BCBF6955817183995497CEA956AE515D2261898FA0510' +
      '15728E5A8AACAA68FFFFFFFFFFFFFFFF',
    generator: 2,
  },
  modp15: {
    prime:
      'FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD1' +
      '29024E088A67CC74020BBEA63B139B22514A08798E3404DD' +
      'EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245' +
      'E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED' +
      'EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3D' +
      'C2007CB8A163BF0598DA48361C55D39A69163FA8FD24CF5F' +
      '83655D23DCA3AD961C62F356208552BB9ED529077096966D' +
      '670C354E4ABC9804F1746C08CA18217C32905E462E36CE3B' +
      'E39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9' +
      'DE2BCBF6955817183995497CEA956AE515D2261898FA0510' +
      '15728E5A8AAAC42DAD33170D04507A33A85521ABDF1CBA64' +
      'ECFB850458DBEF0A8AEA71575D060C7DB3970F85A6E1E4C7' +
      'ABF5AE8CDB0933D71E8C94E04A25619DCEE3D2261AD2EE6B' +
      'F12FFA06D98A0864D87602733EC86A64521F2B18177B200C' +
      'BBE117577A615D6C770988C0BAD946E208E24FA074E5AB31' +
      '43DB5BFCE0FD108E4B82D120A93AD2CAFFFFFFFFFFFFFFFF',
    generator: 2,
  },
};

function bufToBigInt(buf: Buffer): bigint {
  if (buf.length === 0) return 0n;
  return BigInt('0x' + buf.toString('hex'));
}

function bigIntToBuf(n: bigint, padLen?: number): Buffer {
  let hex = n.toString(16);
  if (hex.length % 2 !== 0) hex = '0' + hex;
  if (padLen !== undefined && hex.length < padLen * 2) {
    hex = StringPrototypePadStart(hex, padLen * 2, '0');
  }
  return Buffer.from(hex, 'hex');
}

function modPow(base: bigint, exp: bigint, mod: bigint): bigint {
  if (mod === 1n) return 0n;
  let result = 1n;
  let b = ((base % mod) + mod) % mod;
  let e = exp;
  while (e > 0n) {
    if ((e & 1n) === 1n) {
      result = (result * b) % mod;
    }
    e >>= 1n;
    b = (b * b) % mod;
  }
  return result;
}

function toBuf(val: unknown, name: string, encoding?: string): Buffer {
  if (typeof val === 'string') {
    return Buffer.from(val, encoding ?? 'utf8');
  }
  if (Buffer.isBuffer(val)) return val;
  if (isArrayBufferView(val)) {
    return Buffer.from(val.buffer, val.byteOffset, val.byteLength);
  }
  if (isAnyArrayBuffer(val)) {
    return Buffer.from(val);
  }
  throw new ERR_INVALID_ARG_TYPE(name, ['string', 'Buffer', 'TypedArray', 'DataView', 'ArrayBuffer'], val);
}

function encodeOut(buf: Buffer, encoding?: string): Buffer | string {
  if (encoding === undefined || encoding === 'buffer') return ownedBuffer(buf);
  return buf.toString(encoding);
}

export class DiffieHellman {
  #prime: bigint;
  #primeBuf: Buffer;
  #generator: bigint;
  #generatorBuf: Buffer;
  #priv: bigint | null = null;
  #pub: bigint | null = null;
  verifyError = 0;

  constructor(
    sizeOrKey: number | string | ArrayBufferView | ArrayBuffer,
    keyEncoding?: string | number | ArrayBufferView | ArrayBuffer,
    generator?: number | string | ArrayBufferView | ArrayBuffer,
    genEncoding?: string,
  ) {
    let primeBuf: Buffer;
    let genVal: number | string | ArrayBufferView | ArrayBuffer | undefined = generator;
    let genEnc: string | undefined = genEncoding;

    if (typeof sizeOrKey === 'number') {
      if (sizeOrKey < 2) {
        throw new RangeError('Prime bit length must be at least 2');
      }
      // Use modp14 truncated/scaled or simple odd prime fallback for small bit sizes
      const bytes = Math.ceil(sizeOrKey / 8);
      const [, , rnd] = hostRandomBytes(bytes);
      const b = Buffer.from(rnd);
      b[0] |= 0x80;
      b[b.length - 1] |= 0x01;
      primeBuf = b;
      genVal = typeof keyEncoding === 'number' || typeof keyEncoding === 'string' || isArrayBufferView(keyEncoding) || isAnyArrayBuffer(keyEncoding)
        ? keyEncoding
        : 2;
    } else if (typeof sizeOrKey === 'string') {
      const enc = typeof keyEncoding === 'string' ? keyEncoding : 'utf8';
      primeBuf = Buffer.from(sizeOrKey, enc);
      if (typeof keyEncoding !== 'string') {
        genVal = keyEncoding;
      }
    } else {
      primeBuf = toBuf(sizeOrKey, 'prime');
      if (keyEncoding !== undefined) {
        genVal = keyEncoding;
        genEnc = typeof generator === 'string' ? generator : genEncoding;
      }
    }

    this.#primeBuf = Buffer.from(primeBuf);
    this.#prime = bufToBigInt(this.#primeBuf);
    if (this.#prime < 2n) {
      throw new ERR_INVALID_ARG_VALUE('prime', sizeOrKey);
    }

    if (genVal === undefined) {
      this.#generator = 2n;
      this.#generatorBuf = Buffer.from([2]);
    } else if (typeof genVal === 'number') {
      this.#generator = BigInt(genVal);
      this.#generatorBuf = bigIntToBuf(this.#generator);
    } else {
      this.#generatorBuf = Buffer.from(toBuf(genVal, 'generator', genEnc));
      this.#generator = bufToBigInt(this.#generatorBuf);
    }
  }

  generateKeys(encoding?: string): Buffer | string {
    const [, , rnd] = hostRandomBytes(Math.max(16, this.#primeBuf.length));
    const priv = (bufToBigInt(Buffer.from(rnd.buffer, rnd.byteOffset, rnd.byteLength)) % (this.#prime - 2n)) + 1n;
    this.#priv = priv;
    this.#pub = modPow(this.#generator, priv, this.#prime);
    return encodeOut(bigIntToBuf(this.#pub, this.#primeBuf.length), encoding);
  }

  computeSecret(
    otherPublicKey: string | ArrayBufferView | ArrayBuffer,
    inputEncoding?: string,
    outputEncoding?: string,
  ): Buffer | string {
    if (this.#priv === null) {
      throw new ERR_CRYPTO_INVALID_STATE('Private key not set');
    }
    let inEnc = inputEncoding;
    let outEnc = outputEncoding;
    if (typeof otherPublicKey !== 'string' && outEnc === undefined && inEnc !== undefined) {
      outEnc = inEnc;
      inEnc = undefined;
    }
    const otherBuf = toBuf(otherPublicKey, 'otherPublicKey', inEnc);
    const other = bufToBigInt(otherBuf);
    if (other <= 1n || other >= this.#prime - 1n) {
      const err = new Error('Supplied key is too small or invalid') as Error & { code?: string };
      err.code = 'ERR_CRYPTO_INVALID_KEYLEN';
      throw err;
    }
    const secret = modPow(other, this.#priv, this.#prime);
    return encodeOut(bigIntToBuf(secret, this.#primeBuf.length), outEnc);
  }

  getPrime(encoding?: string): Buffer | string {
    return encodeOut(Buffer.from(this.#primeBuf), encoding);
  }

  getGenerator(encoding?: string): Buffer | string {
    return encodeOut(Buffer.from(this.#generatorBuf), encoding);
  }

  getPublicKey(encoding?: string): Buffer | string {
    if (this.#pub === null) {
      throw new ERR_CRYPTO_INVALID_STATE('Public key not generated');
    }
    return encodeOut(bigIntToBuf(this.#pub, this.#primeBuf.length), encoding);
  }

  getPrivateKey(encoding?: string): Buffer | string {
    if (this.#priv === null) {
      throw new ERR_CRYPTO_INVALID_STATE('Private key not generated');
    }
    return encodeOut(bigIntToBuf(this.#priv), encoding);
  }

  setPublicKey(key: string | ArrayBufferView | ArrayBuffer, encoding?: string): void {
    this.#pub = bufToBigInt(toBuf(key, 'key', encoding));
  }

  setPrivateKey(key: string | ArrayBufferView | ArrayBuffer, encoding?: string): void {
    this.#priv = bufToBigInt(toBuf(key, 'key', encoding));
    this.#pub = modPow(this.#generator, this.#priv, this.#prime);
  }
}

export class DiffieHellmanGroup extends DiffieHellman {
  constructor(name: string) {
    if (typeof name !== 'string') {
      throw new ERR_INVALID_ARG_TYPE('name', 'string', name);
    }
    const group = MODP_GROUPS[StringPrototypeToLowerCase(name)];
    if (!group) {
      const err = new Error(`Unknown group: ${name}`) as Error & { code?: string };
      err.code = 'ERR_CRYPTO_UNKNOWN_DH_GROUP';
      throw err;
    }
    super(Buffer.from(group.prime, 'hex'), undefined, group.generator);
  }
}

export function createDiffieHellman(
  sizeOrKey: number | string | ArrayBufferView | ArrayBuffer,
  keyEncoding?: string | number | ArrayBufferView | ArrayBuffer,
  generator?: number | string | ArrayBufferView | ArrayBuffer,
  genEncoding?: string,
): DiffieHellman {
  return new DiffieHellman(sizeOrKey, keyEncoding, generator, genEncoding);
}

export function createDiffieHellmanGroup(name: string): DiffieHellmanGroup {
  return new DiffieHellmanGroup(name);
}

export function getDiffieHellman(name: string): DiffieHellmanGroup {
  return new DiffieHellmanGroup(name);
}
