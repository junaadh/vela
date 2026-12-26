// Ported from Node.js v26.12.1, lib/internal/modules/helpers.js (MIT: see crates/vela-node/LICENSE):
// the compile cache. The cache itself is in Rust, vela-front's `lint/repl/cache/directory.rs`.

import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { nativeError } from 'vela:node/buffer_binding';
import {
  compileCacheDirectory,
  enableCompileCache as _enableCompileCache,
  flushCompileCache as _flushCompileCache,
} from 'vela:eval';

const {
  ObjectFreeze,
  TypeError,
} = primordials;

interface CompileCacheOptions {
  directory?: string;
  portable?: boolean;
  readOnly?: boolean;
}

interface CompileCacheResult {
  status: number;
  message?: string;
  directory?: string;
}

/**
 * Enable on-disk compiled cache for all user modules being compiled in the current Node.js instance
 * after this method is called.
 * This method accepts either:
 * - A string: path to the cache directory.
 * - An options object `{directory?: string, portable?: boolean, readOnly?: boolean}`:
 *   - `directory`: A string path to the cache directory.
 *   - `portable`: If `portable` is true, the cache directory will be considered relative.
 *     Defaults to `NODE_COMPILE_CACHE_PORTABLE === '1'`.
 *   - `readOnly`: If `readOnly` is true, existing cache entries are used but nothing is
 *     written, and the cache directory is not created. Defaults to
 *     `NODE_COMPILE_CACHE_READONLY === '1'`.
 * If cache directory is undefined, it defaults to the `NODE_COMPILE_CACHE` environment variable.
 * If `NODE_COMPILE_CACHE` isn't set, it defaults to `path.join(os.tmpdir(), 'node-compile-cache')`.
 */
export function enableCompileCache(options?: string | CompileCacheOptions): CompileCacheResult {
  let portable: boolean | undefined;
  let readOnly: boolean | undefined;
  let directory: string | undefined;

  if (typeof options === 'object' && options !== null) {
    ({ directory, portable, readOnly } = options);
  } else {
    directory = options;
  }
  if (directory === undefined) {
    directory = process.env.NODE_COMPILE_CACHE || join(tmpdir(), 'node-compile-cache');
  }
  if (portable === undefined) {
    portable = process.env.NODE_COMPILE_CACHE_PORTABLE === '1';
  }
  if (readOnly === undefined) {
    readOnly = process.env.NODE_COMPILE_CACHE_READONLY === '1';
  }
  if (typeof directory !== 'string') {
    throw nativeError(TypeError, 'ERR_INVALID_ARG_TYPE', 'cacheDir should be a string');
  }
  const disabled = process.env.NODE_DISABLE_COMPILE_CACHE !== undefined;
  const nativeResult = _enableCompileCache(directory, portable === true, readOnly === true, disabled);
  const result: CompileCacheResult = { status: nativeResult[0] };
  if (nativeResult[1]) {
    result.message = nativeResult[1];
  }
  if (nativeResult[2]) {
    result.directory = nativeResult[2];
  }
  return result;
}

const compileCacheStatus = ObjectFreeze({
  __proto__: null,
  FAILED: 0,
  ENABLED: 1,
  ALREADY_ENABLED: 2,
  DISABLED: 3,
});
export const constants = ObjectFreeze({ __proto__: null, compileCacheStatus });

/**
 * Get the compile cache directory if on-disk compile cache is enabled.
 * @returns Path to the module compile cache directory if it is enabled, or undefined otherwise.
 */
export function getCompileCacheDir(): string | undefined {
  return compileCacheDirectory() || undefined;
}

/** Node's binding function: writes what was compiled since the start or the last call. */
export function flushCompileCache(keepDeserializedCache?: boolean): void;
export function flushCompileCache(...args: unknown[]): void {
  if (typeof args[0] !== 'boolean' && args[0] !== undefined) {
    throw nativeError(TypeError, 'ERR_INVALID_ARG_TYPE', 'keepDeserializedCache should be a boolean');
  }
  _flushCompileCache();
}
