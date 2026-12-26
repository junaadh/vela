// Ported from Node.js v26.12.1, lib/sea.js (MIT: see crates/vela-node/LICENSE).
// Vela makes no single executable applications, so there is no `sea` binding: `isSea()` is
// false, and what reads an asset throws as Node's does outside one.

import { codes } from 'node:internal/errors';
import { validateString } from 'node:internal/validators';
import type { Blob, BlobOptions } from 'node:internal/blob';

const { ERR_NOT_IN_SINGLE_EXECUTABLE_APPLICATION } = codes;

function isSea(): boolean {
  return false;
}

/** The asset of `key` in the application: there is none. */
function getRawAsset(key: string): ArrayBuffer {
  validateString(key, 'key');
  throw new ERR_NOT_IN_SINGLE_EXECUTABLE_APPLICATION();
}

function getAsset(key: string, encoding?: string): string | ArrayBuffer {
  if (encoding !== undefined) {
    validateString(encoding, 'encoding');
  }
  return getRawAsset(key);
}

function getAssetAsBlob(key: string, _options?: BlobOptions): Blob {
  getRawAsset(key);
  throw new ERR_NOT_IN_SINGLE_EXECUTABLE_APPLICATION();
}

function getAssetKeys(): string[] {
  throw new ERR_NOT_IN_SINGLE_EXECUTABLE_APPLICATION();
}

const sea = { isSea, getAsset, getRawAsset, getAssetAsBlob, getAssetKeys };

export { isSea, getAsset, getRawAsset, getAssetAsBlob, getAssetKeys };
export { sea as 'module.exports' };
export default sea;
