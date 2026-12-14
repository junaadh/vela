// Ported from Node.js v26.12.1, lib/internal/fs/dir.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { readdir, readdirSync } from 'node:fs';
import { codes } from 'node:internal/errors';
import { getOptions, getValidatedPath, type Dirent, type PathLike } from 'node:internal/fs/utils';
import { validateBoolean, validateFunction, validateUint32 } from 'node:internal/validators';

const {
  Promise,
  PromiseReject,
  PromiseResolve,
  SymbolAsyncDispose,
  SymbolAsyncIterator,
  SymbolDispose,
} = primordials;

const {
  ERR_DIR_CLOSED,
  ERR_DIR_CONCURRENT_OPERATION,
  ERR_INVALID_THIS,
  ERR_MISSING_ARGS,
} = codes;

export interface OpenDirOptions {
  encoding?: string | null;
  bufferSize?: number;
  recursive?: boolean;
}

type ReadCallback = (err: Error | null, dirent?: Dirent | null) => void;
type CloseCallback = (err?: Error | null) => void;

export class Dir {
  #path: string;
  #entries: Dirent[];
  #index = 0;
  #closed = false;
  #operationQueue: Array<() => void> | null = null;

  constructor(path: string, entries: Dirent[]) {
    this.#path = path;
    this.#entries = entries;
  }

  get path(): string {
    if (!(this instanceof Dir)) throw new ERR_INVALID_THIS('Dir');
    return this.#path;
  }

  read(callback?: ReadCallback): Promise<Dirent | null> | void {
    if (!(this instanceof Dir)) throw new ERR_INVALID_THIS('Dir');
    if (callback !== undefined) {
      validateFunction(callback, 'callback');
    }
    if (this.#closed) {
      const err = new ERR_DIR_CLOSED();
      if (callback) {
        process.nextTick(callback, err);
        return;
      }
      return PromiseReject(err);
    }
    const next = this.#index < this.#entries.length ? this.#entries[this.#index++] : null;
    if (callback) {
      process.nextTick(callback, null, next);
      return;
    }
    return PromiseResolve(next);
  }

  readSync(): Dirent | null {
    if (!(this instanceof Dir)) throw new ERR_INVALID_THIS('Dir');
    if (this.#closed) {
      throw new ERR_DIR_CLOSED();
    }
    if (this.#operationQueue !== null) {
      throw new ERR_DIR_CONCURRENT_OPERATION();
    }
    return this.#index < this.#entries.length ? this.#entries[this.#index++] : null;
  }

  close(callback?: CloseCallback): Promise<void> | void {
    if (!(this instanceof Dir)) throw new ERR_INVALID_THIS('Dir');
    if (callback !== undefined) {
      validateFunction(callback, 'callback');
    }
    if (this.#closed) {
      const err = new ERR_DIR_CLOSED();
      if (callback) {
        process.nextTick(callback, err);
        return;
      }
      return PromiseReject(err);
    }
    this.#closed = true;
    this.#entries = [];
    if (callback) {
      process.nextTick(callback, null);
      return;
    }
    return PromiseResolve(undefined);
  }

  closeSync(): void {
    if (!(this instanceof Dir)) throw new ERR_INVALID_THIS('Dir');
    if (this.#closed) {
      throw new ERR_DIR_CLOSED();
    }
    if (this.#operationQueue !== null) {
      throw new ERR_DIR_CONCURRENT_OPERATION();
    }
    this.#closed = true;
    this.#entries = [];
  }

  async *entries(): AsyncGenerator<Dirent, void, unknown> {
    try {
      while (true) {
        const result = await this.read();
        if (result === null || result === undefined) {
          break;
        }
        yield result;
      }
    } finally {
      if (!this.#closed) {
        await this.close();
      }
    }
  }

  [SymbolAsyncIterator](): AsyncGenerator<Dirent, void, unknown> {
    return this.entries();
  }

  [SymbolAsyncDispose](): Promise<void> {
    if (this.#closed) return PromiseResolve(undefined);
    return this.close() as Promise<void>;
  }

  [SymbolDispose](): void {
    if (!this.#closed) {
      this.closeSync();
    }
  }
}

function validateOpendirOptions(options?: OpenDirOptions | string | null): {
  encoding: string;
  bufferSize: number;
  recursive: boolean;
} {
  const opts = getOptions(options as Record<string, unknown> | string | null | undefined, {
    encoding: 'utf8',
    bufferSize: 32,
    recursive: false,
  }) as { encoding?: string; bufferSize?: number; recursive?: boolean };
  const bufferSize = opts.bufferSize ?? 32;
  validateUint32(bufferSize, 'options.bufferSize', true);
  const recursive = opts.recursive ?? false;
  validateBoolean(recursive, 'options.recursive');
  return {
    encoding: opts.encoding ?? 'utf8',
    bufferSize,
    recursive,
  };
}

export function opendir(
  path: PathLike,
  options?: OpenDirOptions | string | null | ((err: Error | null, dir?: Dir) => void),
  callback?: (err: Error | null, dir?: Dir) => void,
): void {
  if (typeof options === 'function') {
    callback = options;
    options = undefined;
  }
  if (callback === undefined) {
    throw new ERR_MISSING_ARGS('callback');
  }
  validateFunction(callback, 'callback');
  const validated = getValidatedPath(path);
  const opts = validateOpendirOptions(options);
  const pathStr = Buffer.isBuffer(validated) ? validated.toString() : String(validated);
  const cb = callback;
  readdir(
    validated,
    { encoding: opts.encoding, withFileTypes: true, recursive: opts.recursive },
    (err: Error | null, files?: unknown) => {
      if (err) {
        cb(err);
        return;
      }
      cb(null, new Dir(pathStr, (files as Dirent[]) ?? []));
    },
  );
}

export function opendirSync(
  path: PathLike,
  options?: OpenDirOptions | string | null,
): Dir {
  const validated = getValidatedPath(path);
  const opts = validateOpendirOptions(options);
  const pathStr = Buffer.isBuffer(validated) ? validated.toString() : String(validated);
  const files = readdirSync(validated, {
    encoding: opts.encoding,
    withFileTypes: true,
    recursive: opts.recursive,
  }) as Dirent[];
  return new Dir(pathStr, files);
}

const mod = { Dir, opendir, opendirSync };
export default mod;
export { mod as 'module.exports' };
