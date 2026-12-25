// Ported from Node.js v26.12.1, lib/internal/fs/dir.js (MIT: see crates/vela-node/LICENSE).

import * as pathModule from 'node:path';
import { codes } from 'node:internal/errors';
import { getDirent, getOptions, getValidatedPath, vfsState, type Dirent, type PathLike } from 'node:internal/fs/utils';
import type { VfsOptions } from 'node:internal/vfs/types';
import { kEmptyObject, promisify } from 'node:internal/util';
import { validateFunction, validateUint32 } from 'node:internal/validators';
import binding from 'vela:node/fs_binding';
import { FSReqCallback, type DirBatch, type DirHandle } from 'vela:node/fs_binding';

const {
  ArrayPrototypePush,
  ArrayPrototypeShift,
  FunctionPrototypeBind,
  ObjectDefineProperties,
  PromiseReject,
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
type OpenCallback = (err: Error | null, dir?: Dir) => void;

interface DirOptions {
  encoding?: string;
  bufferSize: number;
  recursive?: boolean;
}

interface Pending {
  handle: DirHandle;
  path: string;
}

class Dir {
  #handle: DirHandle;
  #path: string;
  #bufferedEntries: Dirent[] = [];
  #closed = false;
  #options: DirOptions;
  #readPromisified: () => Promise<Dirent | null>;
  #closePromisified: () => Promise<void>;
  #operationQueue: Array<() => void> | null = null;
  #handlerQueue: Pending[] = [];

  constructor(handle?: DirHandle, path?: string, options?: OpenDirOptions | string | null) {
    if (handle == null) throw new ERR_MISSING_ARGS('handle');
    this.#handle = handle;
    this.#path = path as string;
    this.#options = {
      bufferSize: 32,
      ...getOptions(options as Record<string, unknown> | string | null | undefined, {
        encoding: 'utf8',
      }),
    } as DirOptions;

    try {
      validateUint32(this.#options.bufferSize, 'options.bufferSize', true);
    } catch (validationError) {
      // Userland won't be able to close handle if we throw, so we close it first
      this.#handle.close();
      throw validationError;
    }

    this.#readPromisified = FunctionPrototypeBind(
      promisify(this.#readImpl), this, false) as () => Promise<Dirent | null>;
    this.#closePromisified = FunctionPrototypeBind(
      promisify(this.close), this) as () => Promise<void>;
  }

  get path(): string {
    if (!(this instanceof Dir))
      throw new ERR_INVALID_THIS('Dir');
    return this.#path;
  }

  #processHandlerQueue(): boolean {
    while (this.#handlerQueue.length > 0) {
      const handler = ArrayPrototypeShift(this.#handlerQueue) as Pending;
      const { handle, path } = handler;

      const result = handle.read(
        this.#options.encoding,
        this.#options.bufferSize,
      );

      if (result !== null) {
        this.#processReadResult(path, result);
        if (result.length > 0) {
          ArrayPrototypePush(this.#handlerQueue, handler);
        }
      } else {
        handle.close();
      }

      if (this.#bufferedEntries.length > 0) {
        break;
      }
    }

    return this.#bufferedEntries.length > 0;
  }

  read(callback?: ReadCallback): Promise<Dirent | null> | void {
    return arguments.length === 0 ? this.#readPromisified() : this.#readImpl(true, callback);
  }

  #readImpl(maybeSync: boolean, callback?: ReadCallback): Promise<Dirent | null> | void {
    if (this.#closed === true) {
      throw new ERR_DIR_CLOSED();
    }

    if (callback === undefined) {
      return this.#readPromisified();
    }

    validateFunction(callback, 'callback');

    if (this.#operationQueue !== null) {
      ArrayPrototypePush(this.#operationQueue, () => {
        this.#readImpl(maybeSync, callback);
      });
      return;
    }

    if (this.#processHandlerQueue()) {
      try {
        const dirent = ArrayPrototypeShift(this.#bufferedEntries) as Dirent;

        if (this.#options.recursive && dirent.isDirectory()) {
          this.#readSyncRecursive(dirent);
        }

        if (maybeSync)
          process.nextTick(callback, null, dirent);
        else
          callback(null, dirent);
        return;
      } catch (error) {
        return callback(error as Error);
      }
    }

    const req = new FSReqCallback<DirBatch>();
    req.oncomplete = (err: Error | null, result?: DirBatch) => {
      process.nextTick(() => {
        const queue = this.#operationQueue as Array<() => void>;
        this.#operationQueue = null;
        for (let i = 0; i < queue.length; i++) queue[i]();
      });

      if (err || result === null) {
        return callback(err, result as null | undefined);
      }

      try {
        this.#processReadResult(this.#path, result as (string | Buffer | number)[]);
        const dirent = ArrayPrototypeShift(this.#bufferedEntries) as Dirent;
        if (this.#options.recursive && dirent.isDirectory()) {
          this.#readSyncRecursive(dirent);
        }
        callback(null, dirent);
      } catch (error) {
        callback(error as Error);
      }
    };

    this.#operationQueue = [];
    this.#handle.read(
      this.#options.encoding,
      this.#options.bufferSize,
      req,
    );
  }

  #processReadResult(path: string, result: (string | Buffer | number)[]): void {
    for (let i = 0; i < result.length; i += 2) {
      ArrayPrototypePush(
        this.#bufferedEntries,
        getDirent(
          path,
          result[i] as string,
          result[i + 1] as number,
        ),
      );
    }
  }

  #readSyncRecursive(dirent: Dirent): void {
    const path = pathModule.join(dirent.parentPath as string, dirent.name as string);
    const handle = binding.opendir(path);

    if (handle === undefined) {
      return;
    }

    ArrayPrototypePush(this.#handlerQueue, { handle, path });
  }

  readSync(): Dirent | null {
    if (this.#closed === true) {
      throw new ERR_DIR_CLOSED();
    }

    if (this.#operationQueue !== null) {
      throw new ERR_DIR_CONCURRENT_OPERATION();
    }

    if (this.#processHandlerQueue()) {
      const dirent = ArrayPrototypeShift(this.#bufferedEntries) as Dirent;
      if (this.#options.recursive && dirent.isDirectory()) {
        this.#readSyncRecursive(dirent);
      }
      return dirent;
    }

    const result = this.#handle.read(
      this.#options.encoding,
      this.#options.bufferSize,
    );

    if (result === null) {
      return result;
    }

    this.#processReadResult(this.#path, result);

    const dirent = ArrayPrototypeShift(this.#bufferedEntries) as Dirent;
    if (this.#options.recursive && dirent.isDirectory()) {
      this.#readSyncRecursive(dirent);
    }
    return dirent;
  }

  close(callback?: CloseCallback): Promise<void> | void {
    if (callback === undefined) {
      if (this.#closed === true) {
        return PromiseReject(new ERR_DIR_CLOSED());
      }
      return this.#closePromisified();
    }

    validateFunction(callback, 'callback');

    if (this.#closed === true) {
      process.nextTick(callback, new ERR_DIR_CLOSED());
      return;
    }

    if (this.#operationQueue !== null) {
      ArrayPrototypePush(this.#operationQueue, () => {
        this.close(callback);
      });
      return;
    }

    while (this.#handlerQueue.length > 0) {
      const handler = ArrayPrototypeShift(this.#handlerQueue) as Pending;
      handler.handle.close();
    }

    this.#closed = true;
    const req = new FSReqCallback<void>();
    req.oncomplete = callback;
    this.#handle.close(req);
  }

  closeSync(): void {
    if (this.#closed === true) {
      throw new ERR_DIR_CLOSED();
    }

    if (this.#operationQueue !== null) {
      throw new ERR_DIR_CONCURRENT_OPERATION();
    }

    while (this.#handlerQueue.length > 0) {
      const handler = ArrayPrototypeShift(this.#handlerQueue) as Pending;
      handler.handle.close();
    }

    this.#closed = true;
    this.#handle.close();
  }

  async *entries(): AsyncGenerator<Dirent, void, unknown> {
    try {
      while (true) {
        const result = await this.#readPromisified();
        if (result === null) {
          break;
        }
        yield result;
      }
    } finally {
      await this.#closePromisified();
    }
  }

  declare [SymbolAsyncIterator]: () => AsyncGenerator<Dirent, void, unknown>;

  [SymbolDispose](): void {
    if (this.#closed) return;
    this.closeSync();
  }

  async [SymbolAsyncDispose](): Promise<void> {
    if (this.#closed) return;
    await this.#closePromisified();
  }
}

ObjectDefineProperties(Dir.prototype, {
  [SymbolAsyncIterator]: {
    __proto__: null,
    enumerable: false,
    writable: true,
    configurable: true,
    value: Dir.prototype.entries,
  },
});

function opendir(path: PathLike, options?: OpenDirOptions | string | null | OpenCallback, callback?: OpenCallback): void {
  const h = vfsState.handlers;
  if (h !== null) {
    const done = (typeof options === 'function' ? options : callback) as (err: unknown, dir?: unknown) => void;
    validateFunction(done, 'callback');
    try {
      const result = h.opendirSync(path, options as VfsOptions);
      if (result !== undefined) {
        process.nextTick(done, null, result);
        return;
      }
    } catch (err) {
      process.nextTick(done, err);
      return;
    }
  }
  callback = typeof options === 'function' ? options : callback;
  validateFunction(callback, 'callback');
  const done = callback as OpenCallback;

  const validated = getValidatedPath(path);
  const opts = getOptions(options as Record<string, unknown> | string | null | undefined, {
    encoding: 'utf8',
  });

  function opendirCallback(error: Error | null, handle?: DirHandle): void {
    if (error) {
      done(error);
    } else {
      done(null, new Dir(handle, validated as string, opts as OpenDirOptions));
    }
  }

  const req = new FSReqCallback<DirHandle>();
  req.oncomplete = opendirCallback;

  binding.opendir(validated, req);
}

function opendirSync(path: PathLike, options?: OpenDirOptions | string | null): Dir {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.opendirSync(path, options as VfsOptions);
    if (result !== undefined) return result as object as Dir;
  }
  const validated = getValidatedPath(path);
  const opts = getOptions((options ?? kEmptyObject) as Record<string, unknown> | string, { encoding: 'utf8' });

  const handle = binding.opendir(validated);

  return new Dir(handle, validated as string, opts as OpenDirOptions);
}

const mod = { Dir, opendir, opendirSync };
export { Dir, opendir, opendirSync };
export default mod;
export { mod as 'module.exports' };
