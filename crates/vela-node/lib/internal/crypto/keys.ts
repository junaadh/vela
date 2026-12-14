// Ported from Node.js v26.12.1, lib/internal/crypto/keys.js (MIT: see crates/vela-node/LICENSE).

import { KeyObject } from 'node:crypto';
import { CryptoKey } from 'node:internal/crypto/webcrypto';

export function isKeyObject(obj: unknown): obj is KeyObject {
  return obj instanceof KeyObject;
}

export function isCryptoKey(obj: unknown): obj is CryptoKey {
  return obj instanceof CryptoKey;
}

export default {
  isKeyObject,
  isCryptoKey,
};
