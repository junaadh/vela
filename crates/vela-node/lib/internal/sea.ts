// Ported from Node.js v26.12.1, lib/sea.js (MIT: see crates/vela-node/LICENSE).
// What `node:sea` and `vela:sea` share.

import { isSea, getAsset as getAssetInternal, getAssetKeys as getAssetKeysInternal } from 'vela:node/sea';
import { codes } from 'node:internal/errors';
import { validateString } from 'node:internal/validators';
import type { Blob, BlobOptions } from 'node:internal/blob';

const { ERR_NOT_IN_SINGLE_EXECUTABLE_APPLICATION, ERR_SINGLE_EXECUTABLE_APPLICATION_ASSET_NOT_FOUND } = codes;

/**
 * The asset of `key`; an error if there is none. Node's is the application's own memory, which must
 * not be written to. This is a copy.
 */
function getRawAsset(key: string): ArrayBuffer {
  validateString(key, 'key');

  if (!isSea()) {
    throw new ERR_NOT_IN_SINGLE_EXECUTABLE_APPLICATION();
  }

  const asset = getAssetInternal(key);
  if (asset === undefined) {
    throw new ERR_SINGLE_EXECUTABLE_APPLICATION_ASSET_NOT_FOUND(key);
  }
  return asset;
}

/** The asset of `key`: its text with an `encoding`, else a copy of its bytes. */
function getAsset(key: string): ArrayBuffer;
function getAsset(key: string, encoding: string | undefined): string | ArrayBuffer;
function getAsset(key: string, encoding?: string): string | ArrayBuffer {
  if (encoding !== undefined) {
    validateString(encoding, 'encoding');
  }
  const asset = getRawAsset(key);
  if (encoding === undefined) {
    return asset;
  }
  const { TextDecoder } = require('node:internal/encoding') as typeof import('node:internal/encoding');
  const decoder = new TextDecoder(encoding);
  return decoder.decode(asset);
}

/** The asset of `key` in a `Blob`. */
function getAssetAsBlob(key: string, options?: BlobOptions): Blob {
  const asset = getRawAsset(key);
  const { Blob } = require('node:internal/blob') as typeof import('node:internal/blob');
  return new Blob([asset], options);
}

/** The keys of all assets. */
function getAssetKeys(): string[] {
  if (!isSea()) {
    throw new ERR_NOT_IN_SINGLE_EXECUTABLE_APPLICATION();
  }

  return getAssetKeysInternal();
}

export { isSea, getAsset, getRawAsset, getAssetAsBlob, getAssetKeys };
