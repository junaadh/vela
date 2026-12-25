// Ported from Node.js v26.12.1, lib/internal/vfs/providers/real.js (MIT: see crates/vela-node/LICENSE).

const {
  ArrayPrototypePush,
  MathMin,
  Promise,
  StringPrototypeStartsWith,
} = primordials;

import type { AbortSignal } from 'node:internal/abort_controller';
import type { StatsInstance as Stats, Dirent } from 'node:internal/fs/utils';
import type { CodedError } from 'node:internal/vfs/types';
import type { VfsOptions, VfsFunction } from 'node:internal/vfs/types';
import { Buffer } from 'node:buffer';
import fs from 'node:fs';
import path from 'node:path';
import { VirtualProvider } from 'node:internal/vfs/provider';
import { VirtualFileHandle } from 'node:internal/vfs/file_handle';
import { constants as fsUtilsConstants, getOptions, getValidatedPath } from 'node:internal/fs/utils';

const { kWriteFileMaxChunkSize } = fsUtilsConstants;
import { isIterable } from 'node:internal/streams/utils';
import { isArrayBufferView } from 'node:internal/util/types';
import { setOwnProperty } from 'node:internal/util';
import { parseFileMode, validateBoolean } from 'node:internal/validators';
import { codes, AbortError } from 'node:internal/errors';
import { createEACCES, createEBADF, createENOENT } from 'node:internal/vfs/errors';

const {
    ERR_METHOD_NOT_IMPLEMENTED,
  } = codes;

const kReadFileUnknownBufferLength = 8192;

function isCustomIterable(obj: unknown): obj is Iterable<unknown> | AsyncIterable<unknown> {
  return isIterable(obj) && !isArrayBufferView(obj) && typeof obj !== 'string';
}

function checkAborted(signal: AbortSignal | undefined) {
  if (signal?.aborted) {
    throw new AbortError(undefined, { cause: signal.reason });
  }
}

/**
 * A file handle that wraps a real file descriptor.
 */
// TODO(mcollina): reuse FileHandle from internal/fs/promises for the async
// methods instead of manually wrapping fs.read/write/fstat/ftruncate/close in
// Promises. Blocked on a way to wrap an existing numeric fd in a FileHandle so
// sync-opened handles can still share one underlying handle for async ops.
class RealFileHandle extends VirtualFileHandle {
  #fd: number;

  #checkClosed(syscall: string) {
    if (this.closed) {
      throw createEBADF(syscall);
    }
  }

  #readFileResult(buffer: Buffer, bytesRead: number, options?: VfsOptions) {
    let result: Buffer | string = buffer.subarray(0, bytesRead);
    const encoding = typeof options === 'string' ? options : options?.encoding;
    if (encoding && encoding !== 'buffer') {
      result = result.toString(encoding);
    }
    return result;
  }

  #readFileUnknownSizeResult(buffers: Uint8Array[], totalRead: number, options?: VfsOptions) {
    return this.#readFileResult(
      Buffer.concat(buffers, totalRead), totalRead, options);
  }

  /**
   * @param {string} path The VFS path
   * @param {string} flags The open flags
   * @param {number} mode The file mode
   * @param {number} fd The real file descriptor
   */
  constructor(path: string, flags: string | number, mode: number | undefined, fd: number) {
    super(path, flags, mode);
    this.#fd = fd;
  }

  readSync(buffer: Buffer, offset: number, length: number, position: number | null) {
    this.#checkClosed('read');
    return fs.readSync(this.#fd, buffer, offset, length, position);
  }

  async read(buffer: Buffer, offset: number, length: number, position: number | null): Promise<{ __proto__?: null; bytesRead: number; buffer: Buffer }> {
    this.#checkClosed('read');
    return new Promise<{ __proto__?: null; bytesRead: number; buffer: Buffer }>((resolve, reject) => {
      fs.read(this.#fd, buffer, offset, length, position, (err: Error, bytesRead: number) => {
        if (err) reject(err);
        else resolve({ __proto__: null, bytesRead, buffer });
      });
    });
  }

  writeSync(buffer: Buffer, offset: number, length: number, position: number | null) {
    this.#checkClosed('write');
    return fs.writeSync(this.#fd, buffer, offset, length, position);
  }

  async write(buffer: Buffer, offset: number, length: number, position: number | null): Promise<{ __proto__?: null; bytesWritten: number; buffer: Buffer }> {
    this.#checkClosed('write');
    return new Promise<{ __proto__?: null; bytesWritten: number; buffer: Buffer }>((resolve, reject) => {
      fs.write(this.#fd, buffer, offset, length, position, (err: Error, bytesWritten: number) => {
        if (err) reject(err);
        else resolve({ __proto__: null, bytesWritten, buffer });
      });
    });
  }

  readFileSync(options?: VfsOptions) {
    this.#checkClosed('read');
    const size = fs.fstatSync(this.#fd)!.size as number;
    if (size === 0) {
      const buffers: Uint8Array[] = [];
      let totalRead = 0;

      while (true) {
        const buffer = Buffer.allocUnsafe(kReadFileUnknownBufferLength);
        const read = fs.readSync(
          this.#fd, buffer, 0, buffer.byteLength, totalRead);
        if (read === 0) break;
        ArrayPrototypePush(buffers, buffer.subarray(0, read));
        totalRead += read;
      }

      return this.#readFileUnknownSizeResult(buffers, totalRead, options);
    }

    const buffer = Buffer.allocUnsafe(size);
    let bytesRead = 0;
    while (bytesRead < buffer.byteLength) {
      const read = fs.readSync(
        this.#fd,
        buffer,
        bytesRead,
        buffer.byteLength - bytesRead,
        bytesRead,
      );
      if (read === 0) break;
      bytesRead += read;
    }

    return this.#readFileResult(buffer, bytesRead, options);
  }

  async readFile(options?: VfsOptions) {
    this.#checkClosed('read');
    const size = (await this.stat()).size as number;
    if (size === 0) {
      const buffers: Uint8Array[] = [];
      let totalRead = 0;

      while (true) {
        const buffer = Buffer.allocUnsafe(kReadFileUnknownBufferLength);
        const { bytesRead: read } = await this.read(
          buffer,
          0,
          buffer.byteLength,
          totalRead,
        );
        if (read === 0) break;
        ArrayPrototypePush(buffers, buffer.subarray(0, read));
        totalRead += read;
      }

      return this.#readFileUnknownSizeResult(buffers, totalRead, options);
    }

    const buffer = Buffer.allocUnsafe(size);
    let bytesRead = 0;
    while (bytesRead < buffer.byteLength) {
      const { bytesRead: read } = await this.read(
        buffer,
        bytesRead,
        buffer.byteLength - bytesRead,
        bytesRead,
      );
      if (read === 0) break;
      bytesRead += read;
    }

    return this.#readFileResult(buffer, bytesRead, options);
  }

  writeFileSync(data: string | Uint8Array, options?: VfsOptions) {
    this.#checkClosed('write');
    fs.writeFileSync(this.#fd, data, options);
  }

  // Writes the whole buffer at the descriptor's current position, at most
  // kWriteFileMaxChunkSize per call, the way writeFileHandle() does.
  async #writeAll(buffer: Buffer, signal: AbortSignal | undefined) {
    let written = 0;
    while (written < buffer.byteLength) {
      checkAborted(signal);
      const { bytesWritten } = await this.write(
        buffer,
        written,
        MathMin(kWriteFileMaxChunkSize, buffer.byteLength - written),
        null);
      written += bytesWritten;
    }
  }

  #fsync() {
    this.#checkClosed('fsync');
    return new Promise<void>((resolve, reject) => {
      fs.fsync(this.#fd, (err) => {
        if (err) reject(err);
        else resolve();
      });
    });
  }

  async writeFile(data: string | Uint8Array, options?: VfsOptions) {
    this.#checkClosed('write');
    if (!isCustomIterable(data)) {
      return new Promise<void>((resolve, reject) => {
        fs.writeFile(this.#fd, data, options, (err) => {
          if (err) reject(err);
          else resolve();
        });
      });
    }

    // The chunks are written one at a time through the descriptor, the way
    // writeFileHandle() does.
    // `flush` is not part of that: `filehandle.writeFile()` ignores it, but
    // reopening the path used to fsync once at the end, so that is kept here
    // instead of being multiplied by the number of chunks.
    const opts = getOptions(options, {
      encoding: 'utf8',
      mode: 0o666,
      flush: false,
    });
    const flush = opts.flush ?? false;
    validateBoolean(flush, 'options.flush');
    parseFileMode(opts.mode, 'mode', 0o666);
    // An already aborted signal must not end up waiting on a source that
    // never yields, so it is read before the first next().
    checkAborted(opts.signal);

    const encoding = opts.encoding || 'utf8';
    for await (const chunk of data as Iterable<Buffer | string>) {
      await this.#writeAll(
        isArrayBufferView(chunk) ? chunk as Buffer : Buffer.from(chunk as string, encoding),
        opts.signal);
      // An abort that arrived while the write was in flight must surface
      // before the source is asked for another chunk.
      checkAborted(opts.signal);
    }
    if (flush) await this.#fsync();
  }

  statSync(options?: VfsOptions): Stats {
    this.#checkClosed('fstat');
    return fs.fstatSync(this.#fd, options) as Stats;
  }

  async stat(options?: VfsOptions): Promise<Stats> {
    this.#checkClosed('fstat');
    return new Promise<Stats>((resolve, reject) => {
      fs.fstat(this.#fd, options, (err, stats) => {
        if (err) reject(err);
        else resolve(stats as Stats);
      });
    });
  }

  truncateSync(len = 0) {
    this.#checkClosed('ftruncate');
    fs.ftruncateSync(this.#fd, len);
  }

  async truncate(len = 0) {
    this.#checkClosed('ftruncate');
    return new Promise<void>((resolve, reject) => {
      fs.ftruncate(this.#fd, len, (err) => {
        if (err) reject(err);
        else resolve();
      });
    });
  }

  closeSync() {
    if (!this.closed) {
      fs.closeSync(this.#fd);
      super.closeSync();
    }
  }

  async close() {
    if (!this.closed) {
      return new Promise<void>((resolve, reject) => {
        fs.close(this.#fd, (err) => {
          if (err) reject(err);
          else {
            super.closeSync();
            resolve();
          }
        });
      });
    }
  }
}

/**
 * A provider that wraps a real filesystem directory.
 * Allows mounting a real directory at a different VFS path.
 */
class RealFSProvider extends VirtualProvider {
  #rootPath: string;

  /**
   * @param {string} rootPath The real filesystem path to use as root
   */
  constructor(rootPath: string) {
    super();
    // Resolve to absolute path and normalize
    this.#rootPath = path.resolve(getValidatedPath(rootPath, 'rootPath') as string);
    setOwnProperty(this, 'readonly', false);
    setOwnProperty(this, 'supportsSymlinks', true);
  }

  /**
   * Gets the root path of this provider.
   * @returns {string}
   */
  get rootPath() {
    return this.#rootPath;
  }

  /**
   * Resolves a VFS path to a real filesystem path.
   * Ensures the path doesn't escape the root directory.
   * @param {string} vfsPath The VFS path (relative to provider root)
   * @returns {string} The real filesystem path
   * @private
   */
  #resolvePath(vfsPath: string, followSymlinks = true): string {
    // Normalize the VFS path (remove leading slash, handle . and ..)
    let normalized = vfsPath;
    if (normalized.startsWith('/')) {
      normalized = normalized.slice(1);
    }

    // Join with root and resolve
    const realPath = path.resolve(this.#rootPath, normalized);

    // Security check: ensure the resolved path is within rootPath
    const rootWithSep = this.#rootPath.endsWith(path.sep) ?
      this.#rootPath :
      this.#rootPath + path.sep;

    if (realPath !== this.#rootPath && !StringPrototypeStartsWith(realPath, rootWithSep)) {
      throw createENOENT('open', vfsPath);
    }

    // Resolve symlinks to prevent escape via symbolic links
    if (followSymlinks) {
      try {
        const resolved = fs.realpathSync(realPath);
        if (resolved !== this.#rootPath &&
            !StringPrototypeStartsWith(resolved, rootWithSep)) {
          throw createENOENT('open', vfsPath);
        }
        return resolved as string;
      } catch (caught) {
      const err = caught as CodedError;
        if (err?.code !== 'ENOENT') throw err;
        // Path doesn't exist yet - verify deepest existing ancestor
        this.#verifyAncestorInRoot(realPath, rootWithSep, vfsPath);
        return realPath;
      }
    }

    // For lstat/readlink (no final symlink follow), check parent only
    this.#verifyAncestorInRoot(realPath, rootWithSep, vfsPath);
    return realPath;
  }

  /**
   * Verifies that the deepest existing ancestor of a path is within rootPath.
   * @param {string} realPath The real filesystem path
   * @param {string} rootWithSep The rootPath with trailing separator
   * @param {string} vfsPath The original VFS path (for error messages)
   */
  #verifyAncestorInRoot(realPath: string, rootWithSep: string, vfsPath: string) {
    let current = path.dirname(realPath);
    while (current.length >= this.#rootPath.length) {
      try {
        const resolved = fs.realpathSync(current);
        if (resolved !== this.#rootPath &&
            !StringPrototypeStartsWith(resolved, rootWithSep)) {
          throw createENOENT('open', vfsPath);
        }
        return;
      } catch (caught) {
      const err = caught as CodedError;
        if (err?.code !== 'ENOENT') throw err;
        current = path.dirname(current);
      }
    }
  }

  openSync(vfsPath: string, flags: string | number, mode?: number): VirtualFileHandle {
    const realPath = this.#resolvePath(vfsPath);
    const fd = fs.openSync(realPath, flags, mode);
    return new RealFileHandle(vfsPath, flags, mode ?? 0o644, fd);
  }

  async open(vfsPath: string, flags: string | number, mode?: number): Promise<VirtualFileHandle> {
    const realPath = this.#resolvePath(vfsPath);
    return new Promise((resolve, reject) => {
      fs.open(realPath, flags, mode, (err, fd) => {
        if (err) reject(err);
        else resolve(new RealFileHandle(vfsPath, flags, mode ?? 0o644, fd!));
      });
    });
  }

  statSync(vfsPath: string, options?: VfsOptions): Stats {
    const realPath = this.#resolvePath(vfsPath);
    return fs.statSync(realPath, options) as Stats;
  }

  async stat(vfsPath: string, options?: VfsOptions) {
    const realPath = this.#resolvePath(vfsPath);
    return fs.promises.stat(realPath, options) as Promise<Stats>;
  }

  lstatSync(vfsPath: string, options?: VfsOptions): Stats {
    const realPath = this.#resolvePath(vfsPath, false);
    return fs.lstatSync(realPath, options) as Stats;
  }

  async lstat(vfsPath: string, options?: VfsOptions) {
    const realPath = this.#resolvePath(vfsPath, false);
    return fs.promises.lstat(realPath, options) as Promise<Stats>;
  }

  readdirSync(vfsPath: string, options?: VfsOptions): string[] | Dirent[] {
    const realPath = this.#resolvePath(vfsPath);
    return fs.readdirSync(realPath, options) as string[] | Dirent[];
  }

  async readdir(vfsPath: string, options?: VfsOptions) {
    const realPath = this.#resolvePath(vfsPath);
    return fs.promises.readdir(realPath, options) as Promise<string[] | Dirent[]>;
  }

  mkdirSync(vfsPath: string, options?: VfsOptions) {
    const realPath = this.#resolvePath(vfsPath);
    return fs.mkdirSync(realPath, options);
  }

  async mkdir(vfsPath: string, options?: VfsOptions) {
    const realPath = this.#resolvePath(vfsPath);
    return fs.promises.mkdir(realPath, options);
  }

  rmdirSync(vfsPath: string) {
    const realPath = this.#resolvePath(vfsPath);
    fs.rmdirSync(realPath);
  }

  async rmdir(vfsPath: string) {
    const realPath = this.#resolvePath(vfsPath);
    return fs.promises.rmdir(realPath);
  }

  unlinkSync(vfsPath: string) {
    const realPath = this.#resolvePath(vfsPath);
    fs.unlinkSync(realPath);
  }

  async unlink(vfsPath: string) {
    const realPath = this.#resolvePath(vfsPath);
    return fs.promises.unlink(realPath);
  }

  renameSync(oldVfsPath: string, newVfsPath: string) {
    const oldRealPath = this.#resolvePath(oldVfsPath);
    const newRealPath = this.#resolvePath(newVfsPath);
    fs.renameSync(oldRealPath, newRealPath);
  }

  async rename(oldVfsPath: string, newVfsPath: string) {
    const oldRealPath = this.#resolvePath(oldVfsPath);
    const newRealPath = this.#resolvePath(newVfsPath);
    return fs.promises.rename(oldRealPath, newRealPath);
  }

  readlinkSync(vfsPath: string, options?: VfsOptions) {
    const realPath = this.#resolvePath(vfsPath, false);
    const target = fs.readlinkSync(realPath, options) as string;
    // Translate absolute targets within rootPath to VFS-relative
    if (path.isAbsolute(target)) {
      const rootWithSep = this.#rootPath + path.sep;
      if (target === this.#rootPath) {
        return '/';
      }
      if (StringPrototypeStartsWith(target, rootWithSep)) {
        return '/' + target.slice(rootWithSep.length).replace(/\\/g, '/');
      }
    }
    return target;
  }

  async readlink(vfsPath: string, options?: VfsOptions) {
    const realPath = this.#resolvePath(vfsPath, false);
    const target = await fs.promises.readlink(realPath, options) as string;
    // Translate absolute targets within rootPath to VFS-relative
    if (path.isAbsolute(target)) {
      const rootWithSep = this.#rootPath + path.sep;
      if (target === this.#rootPath) {
        return '/';
      }
      if (StringPrototypeStartsWith(target, rootWithSep)) {
        return '/' + target.slice(rootWithSep.length).replace(/\\/g, '/');
      }
    }
    return target;
  }

  symlinkSync(target: string, vfsPath: string, type?: string | number) {
    // Validate target resolves within rootPath
    if (path.isAbsolute(target)) {
      throw createEACCES('symlink', vfsPath);
    }
    const realPath = this.#resolvePath(vfsPath);
    const resolvedTarget = path.resolve(path.dirname(realPath), target);
    const rootWithSep = this.#rootPath.endsWith(path.sep) ?
      this.#rootPath : this.#rootPath + path.sep;
    if (resolvedTarget !== this.#rootPath &&
        !StringPrototypeStartsWith(resolvedTarget, rootWithSep)) {
      throw createEACCES('symlink', vfsPath);
    }
    fs.symlinkSync(target, realPath, type as undefined);
  }

  async symlink(target: string, vfsPath: string, type?: string | number) {
    // Validate target resolves within rootPath
    if (path.isAbsolute(target)) {
      throw createEACCES('symlink', vfsPath);
    }
    const realPath = this.#resolvePath(vfsPath);
    const resolvedTarget = path.resolve(path.dirname(realPath), target);
    const rootWithSep = this.#rootPath.endsWith(path.sep) ?
      this.#rootPath : this.#rootPath + path.sep;
    if (resolvedTarget !== this.#rootPath &&
        !StringPrototypeStartsWith(resolvedTarget, rootWithSep)) {
      throw createEACCES('symlink', vfsPath);
    }
    return fs.promises.symlink(target, realPath, type as undefined);
  }

  // path.relative handles case-insensitivity on Windows, which matters here
  // because fs.realpathSync (a JS impl) preserves case but fs.promises.realpath
  // (native) canonicalizes the drive letter and other components.
  #resolvedToVfsPath(resolved: string, vfsPath: string, syscall: string) {
    const rel = path.relative(this.#rootPath, resolved);
    if (rel === '') return '/';
    if (rel === '..' ||
        StringPrototypeStartsWith(rel, '..' + path.sep) ||
        path.isAbsolute(rel)) {
      throw createEACCES(syscall, vfsPath);
    }
    return '/' + rel.replace(/\\/g, '/');
  }

  realpathSync(vfsPath: string, options?: VfsOptions) {
    const realPath = this.#resolvePath(vfsPath);
    const resolved = fs.realpathSync(realPath, options) as string;
    return this.#resolvedToVfsPath(resolved, vfsPath, 'realpath');
  }

  async realpath(vfsPath: string, options?: VfsOptions) {
    const realPath = this.#resolvePath(vfsPath);
    const resolved = await fs.promises.realpath(realPath, options) as string;
    return this.#resolvedToVfsPath(resolved, vfsPath, 'realpath');
  }

  accessSync(vfsPath: string, mode?: number) {
    const realPath = this.#resolvePath(vfsPath);
    fs.accessSync(realPath, mode);
  }

  async access(vfsPath: string, mode?: number) {
    const realPath = this.#resolvePath(vfsPath);
    return fs.promises.access(realPath, mode);
  }

  lchmodSync(vfsPath: string, mode?: number) {
    if (fs.lchmodSync === undefined) {
      throw new ERR_METHOD_NOT_IMPLEMENTED('lchmodSync');
    }
    const realPath = this.#resolvePath(vfsPath, false);
    fs.lchmodSync(realPath, mode!);
  }

  copyFileSync(srcVfsPath: string, destVfsPath: string, mode?: number) {
    const srcRealPath = this.#resolvePath(srcVfsPath);
    const destRealPath = this.#resolvePath(destVfsPath);
    fs.copyFileSync(srcRealPath, destRealPath, mode);
  }

  async copyFile(srcVfsPath: string, destVfsPath: string, mode?: number) {
    const srcRealPath = this.#resolvePath(srcVfsPath);
    const destRealPath = this.#resolvePath(destVfsPath);
    return fs.promises.copyFile(srcRealPath, destRealPath, mode);
  }

  get supportsWatch() {
    return true;
  }

  watch(vfsPath: string, options?: VfsOptions) {
    const realPath = this.#resolvePath(vfsPath);
    return fs.watch(realPath, options as Parameters<typeof fs.watch>[1]);
  }

  watchAsync(vfsPath: string, options?: VfsOptions) {
    const realPath = this.#resolvePath(vfsPath);
    return fs.promises.watch(realPath, options as Parameters<typeof fs.promises.watch>[1]);
  }

  watchFile(vfsPath: string, options?: VfsOptions) {
    const realPath = this.#resolvePath(vfsPath);
    return fs.watchFile(realPath, options as Parameters<typeof fs.watchFile>[1], () => {});
  }

  unwatchFile(vfsPath: string, listener?: VfsFunction) {
    const realPath = this.#resolvePath(vfsPath);
    fs.unwatchFile(realPath, listener as ((...args: unknown[]) => void) | undefined);
  }
}

export {
  RealFSProvider,
  RealFileHandle,
};
