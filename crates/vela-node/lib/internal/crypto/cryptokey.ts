// Ported from Node.js v26.12.1, lib/internal/crypto/keys.js, the `CryptoKey` part
// (MIT: see crates/vela-node/LICENSE).

import { customInspectSymbol, defineToStringTag, makeEnumerable } from 'node:internal/util';
import { inspect } from 'node:util';
import { codes } from 'node:internal/errors';
import { addHostClass, addHostClone } from 'node:internal/uncloneable';

const {
  ArrayPrototypeIncludes,
  ArrayPrototypePush,
  ObjectPrototypeHasOwnProperty,
  Symbol,
  Uint8Array,
} = primordials;
const { ERR_ILLEGAL_CONSTRUCTOR, ERR_INVALID_THIS } = codes;

export type KeyType = 'secret' | 'public' | 'private';

export type KeyUsage =
  | 'encrypt' | 'decrypt' | 'sign' | 'verify' | 'deriveKey' | 'deriveBits' | 'wrapKey' | 'unwrapKey'
  | 'encapsulateBits' | 'decapsulateBits' | 'encapsulateKey' | 'decapsulateKey';

/** Every usage, in the order a key lists them. */
export const kKeyUsages: readonly KeyUsage[] = [
  'encrypt', 'decrypt', 'sign', 'verify', 'deriveKey', 'deriveBits', 'wrapKey', 'unwrapKey',
  'encapsulateBits', 'decapsulateBits', 'encapsulateKey', 'decapsulateKey',
];

/** What a key's `algorithm` holds, by algorithm. */
export type KeyAlgorithm = {
  name: string;
  length?: number;
  hash?: { name: string };
  namedCurve?: string;
  modulusLength?: number;
  publicExponent?: Uint8Array;
};

const kConstruct: unique symbol = Symbol('kConstruct') as typeof kConstruct;

let hasSlots: (value: unknown) => value is CryptoKey;

/** The key's bytes: a secret key's own, or a PKCS#8 or SPKI structure. */
export let rawKey: (key: CryptoKey) => Uint8Array;
// What a key is and may do. The checks read these, not the properties, which a
// program can redefine or write into.
export let keyType: (key: CryptoKey) => KeyType;
export let keyExtractable: (key: CryptoKey) => boolean;
export let keyAlgorithm: (key: CryptoKey) => KeyAlgorithm;
export let keyUsages: (key: CryptoKey) => readonly KeyUsage[];

function copyAlgorithm(source: KeyAlgorithm): KeyAlgorithm {
  const copy: KeyAlgorithm = { ...source };
  // Its own only: a program can put these names on `Object.prototype`.
  if (ObjectPrototypeHasOwnProperty(source, 'hash')) copy.hash = { ...source.hash as { name: string } };
  if (ObjectPrototypeHasOwnProperty(source, 'publicExponent')) copy.publicExponent = new Uint8Array(source.publicExponent as Uint8Array);
  return copy;
}

/** A copy that asks nothing of `Array.prototype.constructor`. */
export function copyUsages(usages: readonly KeyUsage[]): KeyUsage[] {
  const copy: KeyUsage[] = [];
  for (let i = 0; i < usages.length; i++) ArrayPrototypePush(copy, usages[i]);
  return copy;
}

export class CryptoKey {
  #type: KeyType;
  #extractable: boolean;
  #algorithm: KeyAlgorithm;
  #usages: KeyUsage[];
  #raw: Uint8Array;
  // What the getters give: one copy, the same object each time.
  #publicAlgorithm: KeyAlgorithm | undefined;
  #publicUsages: KeyUsage[] | undefined;

  static {
    hasSlots = (value): value is CryptoKey => value !== null && typeof value === 'object' && #raw in value;
    rawKey = (key) => key.#raw;
    keyType = (key) => key.#type;
    keyExtractable = (key) => key.#extractable;
    keyAlgorithm = (key) => key.#algorithm;
    keyUsages = (key) => key.#usages;
  }

  // Made by `createKey`; a program's `new CryptoKey()` throws.
  constructor(...args: unknown[]) {
    if (args[0] !== kConstruct) throw new ERR_ILLEGAL_CONSTRUCTOR();
    this.#type = args[1] as KeyType;
    this.#extractable = args[2] as boolean;
    this.#algorithm = copyAlgorithm(args[3] as KeyAlgorithm);
    // Each usage once, in the order of `kKeyUsages`.
    const usages = args[4] as readonly KeyUsage[];
    const ordered: KeyUsage[] = [];
    for (let i = 0; i < kKeyUsages.length; i++) {
      if (ArrayPrototypeIncludes(usages, kKeyUsages[i])) ArrayPrototypePush(ordered, kKeyUsages[i]);
    }
    this.#usages = ordered;
    this.#raw = args[5] as Uint8Array;
  }

  get type(): KeyType {
    if (!isCryptoKey(this)) throw new ERR_INVALID_THIS('CryptoKey');
    return this.#type;
  }

  get extractable(): boolean {
    if (!isCryptoKey(this)) throw new ERR_INVALID_THIS('CryptoKey');
    return this.#extractable;
  }

  get algorithm(): KeyAlgorithm {
    if (!isCryptoKey(this)) throw new ERR_INVALID_THIS('CryptoKey');
    return this.#publicAlgorithm ??= copyAlgorithm(this.#algorithm);
  }

  get usages(): KeyUsage[] {
    if (!isCryptoKey(this)) throw new ERR_INVALID_THIS('CryptoKey');
    return this.#publicUsages ??= copyUsages(this.#usages);
  }

  [customInspectSymbol](depth: number, options: { depth?: number | null }): unknown {
    if (depth < 0) return this;
    if (!isCryptoKey(this)) throw new ERR_INVALID_THIS('CryptoKey');
    const inner = { ...options, depth: options.depth == null ? null : options.depth - 1 };
    return `CryptoKey ${inspect({
      type: this.#type,
      extractable: this.#extractable,
      algorithm: this.#algorithm,
      usages: this.#usages,
    }, inner)}`;
  }
}

/** What `createKey` takes to make a key again. */
export type CryptoKeyParts = Parameters<typeof createKey>;

export function cryptoKeyParts(key: CryptoKey): CryptoKeyParts {
  return [keyType(key), keyExtractable(key), copyAlgorithm(keyAlgorithm(key)), keyUsages(key), new Uint8Array(rawKey(key))];
}

export function createKey(
  type: KeyType,
  extractable: boolean,
  algorithm: KeyAlgorithm,
  usages: readonly KeyUsage[],
  raw: Uint8Array,
): CryptoKey {
  // The key has its own bytes, not a view of what it was made from.
  return new CryptoKey(kConstruct, type, extractable, algorithm, usages, new Uint8Array(raw));
}

export function isCryptoKey(value: unknown): value is CryptoKey {
  return hasSlots(value);
}

defineToStringTag(CryptoKey, 'CryptoKey');
// `v8.serialize` refuses one, rather than write it as a plain object.
addHostClass(CryptoKey);
addHostClone((value) => isCryptoKey(value) ? createKey(...cryptoKeyParts(value)) : undefined);
makeEnumerable(CryptoKey.prototype, ['type', 'extractable', 'algorithm', 'usages']);