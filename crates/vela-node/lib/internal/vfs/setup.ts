// Ported from Node.js v26.12.1, lib/internal/vfs/setup.js (MIT: see crates/vela-node/LICENSE).

const {
  ArrayPrototypeForEach,
  MapPrototypeForEach,
  ObjectKeys,
  PromiseResolve,
  SafeMap,
  String,
  StringPrototypeEndsWith,
  StringPrototypeStartsWith,
} = primordials;

import type { PathLike } from 'node:internal/fs/utils';
import type { CodedError } from 'node:internal/vfs/types';
import type { DebugImpl } from 'node:internal/util/debuglog';
import type { VfsOptions, VfsFunction, TimeArg } from 'node:internal/vfs/types';
import { UV_ENOENT } from 'node:internal/uv';
import { Buffer } from 'node:buffer';
import { isArrayBufferView } from 'node:internal/util/types';
import { dirname, join, sep } from 'node:path';
import { fileURLToPath, pathToFileURL, URL } from 'node:internal/url';
import { kEmptyObject } from 'node:internal/util';
import { validateObject } from 'node:internal/validators';
import { codes } from 'node:internal/errors';
import { createENOENT, createEROFS, createEXDEV } from 'node:internal/vfs/errors';
import { VirtualFileSystem, kLayerId, kReservedRoot, normalizeMountedPath } from 'node:internal/vfs/file_system';
import { getLayerIdFromPath, getNormalizedVfsRoot } from 'node:internal/vfs/router';
import { ReservedRootProvider } from 'node:internal/vfs/root';
import { getVirtualFd, closeVirtualFd, createVfsFileHandle } from 'node:internal/vfs/fd';
import { assertEncoding, setVfsHandlers } from 'node:internal/fs/utils';

const {
    ERR_INVALID_ARG_TYPE,
    ERR_INVALID_STATE,
    ERR_MODULE_NOT_FOUND,
  } = codes;
let debug: DebugImpl = (require('node:internal/util/debuglog') as typeof import('node:internal/util/debuglog')).debuglog('vfs', (fn) => {
  debug = fn;
});

function toPathStr(pathOrUrl: unknown): string | null {
  if (typeof pathOrUrl === 'string') return pathOrUrl;
  if (pathOrUrl instanceof URL) return fileURLToPath(pathOrUrl);
  if (Buffer.isBuffer(pathOrUrl)) return pathOrUrl.toString();
  return null;
}

function noopFdSync(fd: number) {
  if (getVirtualFd(fd)) return true;
  return undefined;
}

const noopFdPromise = PromiseResolve(true);
function noopFd(fd: number) {
  if (getVirtualFd(fd)) return noopFdPromise;
  return undefined;
}

function toWriteBuffer(data: string | Uint8Array, options?: VfsOptions) {
  if (Buffer.isBuffer(data)) return data;
  if (isArrayBufferView(data)) {
    return Buffer.from(data.buffer, data.byteOffset, data.byteLength);
  }
  const encoding = typeof options === 'string' ? options : options?.encoding;
  return Buffer.from(data, encoding || 'utf8');
}

function writeFileSyncFd(fd: number, data: string | Uint8Array, options?: VfsOptions) {
  const vfd = getVirtualFd(fd);
  if (vfd === undefined) return undefined;

  const buffer = toWriteBuffer(data, options);
  let offset = 0;
  let length = buffer.byteLength;
  while (length > 0) {
    const written = vfd.entry.writeSync(buffer, offset, length, null);
    offset += written;
    length -= written;
  }

  return true;
}

const activeVFSLayers = new SafeMap<number, VirtualFileSystem>();
// Serves the reserved root directory itself, while any layer is mounted.
let rootVFS: VirtualFileSystem | null = null;

let hooksInstalled = false;
let vfsHandlerObj: ReturnType<typeof createVfsHandlers> | undefined;
// Lazy: os.devNull may not be available at snapshot time.
let normalizedVfsRoot = '';
let normalizedVfsRootPrefix = '';

function registerVFS(vfs: VirtualFileSystem) {
  if (activeVFSLayers.has(vfs[kLayerId])) return;
  activeVFSLayers.set(vfs[kLayerId], vfs);
  debug('register layer=%d mount=%s active=%d',
        vfs[kLayerId], vfs.mountPoint, activeVFSLayers.size);
  if (!hooksInstalled) {
    installHooks();
  }
}

function deregisterVFS(vfs: VirtualFileSystem) {
  if (!activeVFSLayers.delete(vfs[kLayerId])) return;
  debug('deregister layer=%d active=%d', vfs[kLayerId], activeVFSLayers.size);
  purgeLoaderCachesForVFS(vfs);
  if (activeVFSLayers.size === 0) {
    uninstallHooks();
  }
}

/**
 * Resolves a path string to the reserved VFS root, or null for a path
 * other than the root itself and those under it. Ownership is decidable
 * from the path alone: all mount points live under the reserved
 * `${os.devNull}/vfs/<id>` namespace, so a single prefix comparison
 * rejects every real-file-system path and a map lookup finds the owning
 * layer. The normalized path is returned
 * alongside the layer so downstream helpers can skip renormalization.
 *
 * The root itself, and a path under it that no active layer owns, come
 * back with `vfs: null` rather than as `null`, because the two cases must not be
 * treated alike by the module loader. The loader manufactures such
 * paths itself: resolving a mount point as a directory first probes the
 * sibling names `<mount>.js`, `<mount>.json`, ..., and a package.json
 * walk-up passes the parents of the mount point. They cannot name
 * anything real, but on Windows the root sits under `\\.\nul`, and
 * `\\.\nul\<anything>` opens the NUL device, which stats as a character
 * device and reads as empty. Handed to the native loader, such a probe
 * "finds" a file and the walk-up above it rejects the empty device as an
 * invalid package.json, so the loader must answer for the whole root.
 * @param {string} inputPath
 * @returns {{ vfs: object|null, normalized: string }|null}
 */
function findVFSOrRoot(inputPath: string): { vfs: VirtualFileSystem | null; normalized: string } | null {
  const normalized = normalizeMountedPath(inputPath);
  if (normalized !== normalizedVfsRoot &&
      !StringPrototypeStartsWith(normalized, normalizedVfsRootPrefix)) {
    return null;
  }
  const layerId = getLayerIdFromPath(normalized);
  const vfs = layerId === -1 ? undefined : activeVFSLayers.get(layerId);
  if (vfs === undefined || !vfs.shouldHandleNormalized(normalized)) {
    return { vfs: null, normalized };
  }
  return { vfs, normalized };
}

/**
 * Resolves a path string to the VFS that serves it for the fs functions,
 * or null for a path outside the reserved VFS root. Unlike the loader, the
 * fs functions see the root as a directory, so a path under the root that
 * no layer serves is the root file system's to answer.
 * @param {string} inputPath
 * @returns {{ vfs: object, normalized: string }|null}
 */
function findVFS(inputPath: string): { vfs: VirtualFileSystem; normalized: string } | null {
  const r = findVFSOrRoot(inputPath);
  if (r === null) return null;
  return { vfs: r.vfs ?? rootVFS!, normalized: r.normalized };
}

// Drops what `require` keeps of the files under the mount point of `vfs`. Vela's loader does
// not read a mounted file system, so there is nothing else to purge.
function purgeLoaderCachesForVFS(vfs: VirtualFileSystem) {
  const { Module } = require('node:internal/modules/cjs/loader') as typeof import('node:internal/modules/cjs/loader');
  const prefix = vfs.mountPoint + sep;
  const keys = ObjectKeys(Module._cache);
  for (let i = 0; i < keys.length; i++) {
    if (StringPrototypeStartsWith(keys[i], prefix)) delete Module._cache[keys[i]];
  }
}

/**
 * Returns the stat result code for a VFS path.
 * @param {object} vfs The VFS instance
 * @param {string} filePath The path to check
 * @returns {number} 0 for file, 1 for directory, -2 for not found
 */
function vfsStat(vfs: VirtualFileSystem, filePath: string): number {
  try {
    const stats = vfs.statSync(filePath);
    if (stats.isDirectory()) return 1;
    return 0;
  } catch (caught) {
      const err = caught as CodedError;
    if (typeof err?.errno === 'number') return err.errno;
    throw err;
  }
}




function findVFSForExists(filename: string) {
  const r = findVFS(filename);
  if (r === null) return null;
  return { vfs: r.vfs, exists: r.vfs.existsSync(filename) };
}

function findVFSForPath(filename: string) {
  const r = findVFS(filename);
  if (r === null) return null;
  return { vfs: r.vfs, path: filename };
}

/** What is done with the file system that serves a path. */
type VfsOp<T> = (vfs: VirtualFileSystem, n: string) => T;

function findVFSWith<T>(filename: string, syscall: string, fn?: VfsOp<T>): T | true | undefined {
  const r = findVFS(filename);
  if (r === null) return undefined;
  if (r.vfs.existsSync(filename)) {
    if (fn === undefined) return true;
    return fn(r.vfs, filename);
  }
  throw createENOENT(syscall, filename);
}

function vfsRead<T>(path: unknown, syscall: string, fn: VfsOp<T>): T | true | undefined {
  const pathStr = toPathStr(path);
  if (pathStr === null) return undefined;
  return findVFSWith(pathStr, syscall, fn);
}

function vfsOp<T>(path: unknown, fn: VfsOp<T>): T | undefined {
  const pathStr = toPathStr(path);
  if (pathStr !== null) {
    const r = findVFSForPath(pathStr);
    if (r !== null) return fn(r.vfs, r.path);
  }
  return undefined;
}

function vfsOpVoid(path: unknown, fn: VfsOp<unknown>) {
  const pathStr = toPathStr(path);
  if (pathStr !== null) {
    const r = findVFSForPath(pathStr);
    if (r !== null) { fn(r.vfs, r.path); return true; }
  }
  return undefined;
}

function checkSameVFS(srcPath: string, destPath: string, syscall: string, srcVfs: VirtualFileSystem) {
  if (findVFS(destPath)?.vfs !== srcVfs) {
    throw createEXDEV(syscall, srcPath);
  }
}

// Nothing in the root directory can be removed, and a recursive removal of
// it would walk into the layers' mount points, which only the layers serve,
// so it is refused before it starts.
function rmRootSync(path: string, options?: VfsOptions) {
  try {
    rootVFS!.lstatSync(path);
  } catch (caught) {
      const err = caught as CodedError;
    if (options?.force === true && err?.code === 'ENOENT') return;
    throw err;
  }
  throw createEROFS('rm', path);
}

export type VfsHandlers = ReturnType<typeof createVfsHandlers>;

function createVfsHandlers() {
  return {
    __proto__: null,

    existsSync(path: PathLike) {
      const pathStr = toPathStr(path);
      if (pathStr === null) return undefined;
      const r = findVFSForExists(pathStr);
      return r !== null ? r.exists : undefined;
    },
    readFileSync(path: PathLike, options?: VfsOptions) {
      if (typeof path === 'number') {
        const vfd = getVirtualFd(path);
        if (vfd) {
          const enc = typeof options === 'string' ? options : options?.encoding;
          if (enc && enc !== 'buffer') assertEncoding(enc);
          return vfd.entry.readFileSync(options);
        }
        return undefined;
      }
      const pathStr = toPathStr(path);
      if (pathStr === null) return undefined;
      const enc = typeof options === 'string' ? options : options?.encoding;
      if (enc && enc !== 'buffer') assertEncoding(enc);
      return findVFSWith(pathStr, 'open', (vfs: VirtualFileSystem, n: string) => vfs.readFileSync(n, options));
    },
    readdirSync(path: PathLike, options?: VfsOptions) {
      const result = vfsRead(path, 'scandir', (vfs: VirtualFileSystem, n: string) => vfs.readdirSync(n, options));
      if (result !== undefined && result !== true && options?.encoding === 'buffer' && !options?.withFileTypes) {
        for (let i = 0; i < result.length; i++) {
          if (typeof result[i] === 'string') (result as (string | Buffer)[])[i] = Buffer.from(result[i] as string);
        }
      }
      return result;
    },
    lstatSync(path: PathLike, options?: VfsOptions) {
      const pathStr = toPathStr(path);
      if (pathStr === null) return undefined;
      const r = findVFS(pathStr);
      if (r === null) return undefined;
      return r.vfs.lstatSync(pathStr, options);
    },
    statSync(path: PathLike, options?: VfsOptions) {
      return vfsRead(path, 'stat', (vfs: VirtualFileSystem, n: string) => vfs.statSync(n, options));
    },
    realpathSync(path: PathLike, options?: VfsOptions) {
      const result = vfsRead(path, 'realpath', (vfs: VirtualFileSystem, n: string) => vfs.realpathSync(n));
      if (result !== undefined && options?.encoding === 'buffer') {
        return Buffer.from(result);
      }
      return result;
    },
    accessSync(path: PathLike, mode?: number) {
      const pathStr = toPathStr(path);
      if (pathStr !== null) {
        const r = findVFSForPath(pathStr);
        if (r !== null) {
          if (mode != null && typeof mode !== 'number') {
            throw new ERR_INVALID_ARG_TYPE('mode', 'integer', mode);
          }
          r.vfs.accessSync(r.path, mode);
          return true;
        }
      }
      return undefined;
    },
    readlinkSync(path: PathLike, options?: VfsOptions) {
      const pathStr = toPathStr(path);
      if (pathStr === null) return undefined;
      const r = findVFS(pathStr);
      if (r === null) return undefined;
      const result = r.vfs.readlinkSync(pathStr, options);
      if (options?.encoding === 'buffer') return Buffer.from(result);
      return result;
    },
    statfsSync(path: PathLike, options?: VfsOptions) {
      const pathStr = toPathStr(path);
      if (pathStr !== null && findVFSWith(pathStr, 'statfs')) {
        if (options?.bigint) {
          return {
            type: 0n, bsize: 4096n, blocks: 0n,
            bfree: 0n, bavail: 0n, files: 0n, ffree: 0n,
          };
        }
        return { type: 0, bsize: 4096, blocks: 0, bfree: 0, bavail: 0, files: 0, ffree: 0 };
      }
      return undefined;
    },

    writeFileSync(path: PathLike, data: string | Uint8Array, options?: VfsOptions) {
      if (typeof path === 'number') return writeFileSyncFd(path, data, options);
      return vfsOpVoid(path, (vfs: VirtualFileSystem, n: string) => vfs.writeFileSync(n, data, options));
    },
    appendFileSync(path: PathLike, data: string | Uint8Array, options?: VfsOptions) {
      if (typeof path === 'number') return writeFileSyncFd(path, data, options);
      return vfsOpVoid(path, (vfs: VirtualFileSystem, n: string) => vfs.appendFileSync(n, data, options));
    },
    mkdirSync: (path: PathLike, options: VfsOptions) =>
      vfsOp(path, (vfs: VirtualFileSystem, n: string) => ({ result: vfs.mkdirSync(n, options) })),
    rmdirSync: (path: PathLike) => vfsOpVoid(path, (vfs: VirtualFileSystem, n: string) => vfs.rmdirSync(n)),
    rmSync(path: PathLike, options?: VfsOptions) {
      return vfsOpVoid(path, (vfs: VirtualFileSystem, n: string) => {
        if (vfs === rootVFS) rmRootSync(n, options);
        else vfs.rmSync(n, options);
      });
    },
    unlinkSync: (path: PathLike) => vfsOpVoid(path, (vfs: VirtualFileSystem, n: string) => vfs.unlinkSync(n)),
    renameSync(oldPath: PathLike, newPath: PathLike) {
      return vfsOpVoid(oldPath, (vfs: VirtualFileSystem, n: string) => {
        const destStr = toPathStr(newPath);
        checkSameVFS(n, destStr!, 'rename', vfs);
        vfs.renameSync(n, destStr!);
      });
    },
    copyFileSync(src: PathLike, dest: PathLike, mode?: number) {
      return vfsOpVoid(src, (vfs: VirtualFileSystem, n: string) => {
        const destStr = toPathStr(dest);
        checkSameVFS(n, destStr!, 'copyfile', vfs);
        vfs.copyFileSync(n, destStr!, mode);
      });
    },
    symlinkSync: (target: PathLike, path: PathLike, type: string | number) =>
      vfsOpVoid(path, (vfs: VirtualFileSystem, n: string) => vfs.symlinkSync(target as string, n, type)),
    chmodSync: (path: PathLike, mode: number) => vfsOpVoid(path, (vfs: VirtualFileSystem, n: string) => vfs.chmodSync(n, mode)),
    chownSync: (path: PathLike, uid: number, gid: number) => vfsOpVoid(path, (vfs: VirtualFileSystem, n: string) => vfs.chownSync(n, uid, gid)),
    lchownSync: (path: PathLike, uid: number, gid: number) => vfsOpVoid(path, (vfs: VirtualFileSystem, n: string) => vfs.lchownSync(n, uid, gid)),
    utimesSync: (path: PathLike, atime: TimeArg, mtime: TimeArg) =>
      vfsOpVoid(path, (vfs: VirtualFileSystem, n: string) => vfs.utimesSync(n, atime, mtime)),
    lutimesSync: (path: PathLike, atime: TimeArg, mtime: TimeArg) =>
      vfsOpVoid(path, (vfs: VirtualFileSystem, n: string) => vfs.lutimesSync(n, atime, mtime)),
    truncateSync: (path: PathLike, len: number) => vfsOpVoid(path, (vfs: VirtualFileSystem, n: string) => vfs.truncateSync(n, len)),
    linkSync(existingPath: PathLike, newPath: PathLike) {
      return vfsOpVoid(existingPath, (vfs: VirtualFileSystem, n: string) => {
        const destStr = toPathStr(newPath);
        checkSameVFS(n, destStr!, 'link', vfs);
        vfs.linkSync(n, destStr!);
      });
    },
    mkdtempSync(prefix: PathLike, options?: VfsOptions) {
      const result = vfsOp(prefix, (vfs: VirtualFileSystem, n: string) => vfs.mkdtempSync(n));
      if (result !== undefined && options?.encoding === 'buffer') {
        return Buffer.from(result);
      }
      return result;
    },
    opendirSync: (path: PathLike, options: VfsOptions) => vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.opendirSync(n, options)),
    openAsBlob(path: PathLike, options?: VfsOptions) {
      const pathStr = toPathStr(path);
      if (pathStr !== null) {
        const r = findVFS(pathStr);
        if (r !== null && r.vfs.existsSync(pathStr)) {
          return r.vfs.openAsBlob(pathStr, options);
        }
      }
      return undefined;
    },
    openAsBlobSync: (path: PathLike, options: VfsOptions) =>
      vfsRead(path, 'stat', (vfs: VirtualFileSystem, n: string) => vfs.openAsBlob(n, options)),

    openSync: (path: PathLike, flags: string | number, mode: number) => vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.openSync(n, flags, mode)),
    closeSync(fd: number) {
      const vfd = getVirtualFd(fd);
      if (vfd) { vfd.entry.closeSync(); closeVirtualFd(fd); return true; }
      return undefined;
    },
    readSync(fd: number, buffer: Buffer, offset: number, length: number, position: number | null) {
      const vfd = getVirtualFd(fd);
      if (vfd) return vfd.entry.readSync(buffer, offset, length, position);
      return undefined;
    },
    writeSync(fd: number, buffer: Buffer, offset: number, length: number, position: number | null) {
      const vfd = getVirtualFd(fd);
      if (vfd) return vfd.entry.writeSync(buffer, offset, length, position);
      return undefined;
    },
    fstatSync(fd: number, options?: VfsOptions) {
      const vfd = getVirtualFd(fd);
      if (vfd) return vfd.entry.statSync(options);
      return undefined;
    },
    ftruncateSync(fd: number, len: number) {
      const vfd = getVirtualFd(fd);
      if (vfd) { vfd.entry.truncateSync(len); return true; }
      return undefined;
    },
    fchmodSync(fd: number, mode: number) {
      const vfd = getVirtualFd(fd);
      if (vfd) { vfd.entry.chmodSync(mode); return true; }
      return undefined;
    },
    fchownSync: noopFdSync,
    futimesSync(fd: number, atime: TimeArg, mtime: TimeArg) {
      const vfd = getVirtualFd(fd);
      if (vfd) { vfd.entry.utimesSync(atime, mtime); return true; }
      return undefined;
    },
    fdatasyncSync: noopFdSync,
    fsyncSync: noopFdSync,
    readv(fd: number, buffers: Uint8Array[], position: number | null) {
      // Node has no handler here, and `fs.readv` throws while anything is mounted.
      const vfd = getVirtualFd(fd);
      if (!vfd) return undefined;
      return vfd.entry.readv(buffers as Buffer[], position).then(({ bytesRead }) => bytesRead);
    },
    writev(fd: number, buffers: Uint8Array[], position: number | null) {
      const vfd = getVirtualFd(fd);
      if (!vfd) return undefined;
      return vfd.entry.writev(buffers as Buffer[], position).then(({ bytesWritten }) => bytesWritten);
    },
    readvSync(fd: number, buffers: Uint8Array[], position: number | null) {
      const vfd = getVirtualFd(fd);
      if (!vfd) return undefined;
      let totalRead = 0;
      for (let i = 0; i < buffers.length; i++) {
        const buf = buffers[i];
        const pos = position != null ? position + totalRead : position;
        const bytesRead = vfd.entry.readSync(buf as Buffer, 0, buf.byteLength, pos);
        totalRead += bytesRead;
        if (bytesRead < buf.byteLength) break;
      }
      return totalRead;
    },
    writevSync(fd: number, buffers: Uint8Array[], position: number | null) {
      const vfd = getVirtualFd(fd);
      if (!vfd) return undefined;
      let totalWritten = 0;
      for (let i = 0; i < buffers.length; i++) {
        const buf = buffers[i];
        const pos = position != null ? position + totalWritten : position;
        const bytesWritten = vfd.entry.writeSync(buf as Buffer, 0, buf.byteLength, pos);
        totalWritten += bytesWritten;
        if (bytesWritten < buf.byteLength) break;
      }
      return totalWritten;
    },

    close(fd: number) {
      const vfd = getVirtualFd(fd);
      if (!vfd) return undefined;
      return vfd.entry.close().then(() => { closeVirtualFd(fd); return true; });
    },
    read(fd: number, buffer: Buffer, offset: number, length: number, position: number | null) {
      const vfd = getVirtualFd(fd);
      if (!vfd) return undefined;
      return vfd.entry.read(buffer, offset, length, position)
        .then(({ bytesRead }) => bytesRead);
    },
    write(fd: number, buffer: Buffer, offset: number, length: number, position: number | null) {
      const vfd = getVirtualFd(fd);
      if (!vfd) return undefined;
      return vfd.entry.write(buffer, offset, length, position)
        .then(({ bytesWritten }) => bytesWritten);
    },
    fstat(fd: number, options?: VfsOptions) {
      const vfd = getVirtualFd(fd);
      if (!vfd) return undefined;
      return vfd.entry.stat(options);
    },
    ftruncate(fd: number, len: number) {
      const vfd = getVirtualFd(fd);
      if (!vfd) return undefined;
      return vfd.entry.truncate(len).then(() => true);
    },
    fchmod(fd: number, mode: number) {
      const vfd = getVirtualFd(fd);
      if (!vfd) return undefined;
      return vfd.entry.chmod(mode).then(() => true);
    },
    fchown: noopFd,
    futimes(fd: number, atime: TimeArg, mtime: TimeArg) {
      const vfd = getVirtualFd(fd);
      if (!vfd) return undefined;
      return vfd.entry.utimes(atime, mtime).then(() => true);
    },
    fdatasync: noopFd,
    fsync: noopFd,

    createReadStream(path: PathLike, options?: VfsOptions) {
      const pathStr = toPathStr(path);
      if (pathStr !== null) {
        const r = findVFSForPath(pathStr);
        if (r !== null) return r.vfs.createReadStream(r.path, options);
      }
      return undefined;
    },
    createWriteStream(path: PathLike, options?: VfsOptions) {
      const pathStr = toPathStr(path);
      if (pathStr !== null) {
        const r = findVFSForPath(pathStr);
        if (r !== null) return r.vfs.createWriteStream(r.path, options);
      }
      return undefined;
    },

    watch(filename: PathLike, options?: VfsOptions, listener?: VfsFunction) {
      if (typeof options === 'function') {
        listener = options;
        options = kEmptyObject;
      } else if (options != null) {
        validateObject(options, 'options');
      } else {
        options = kEmptyObject;
      }
      const pathStr = toPathStr(filename);
      if (pathStr !== null) {
        const r = findVFSForPath(pathStr);
        if (r !== null) {
          if (!r.vfs.existsSync(pathStr)) throw createENOENT('watch', pathStr);
          return r.vfs.watch(pathStr, options, listener);
        }
      }
      return undefined;
    },
    watchFile(filename: PathLike, options?: VfsOptions, listener?: VfsFunction) {
      const pathStr = toPathStr(filename);
      if (pathStr === null) return undefined;
      const r = findVFSForPath(pathStr);
      if (r === null) return undefined;
      if (options === null || typeof options !== 'object') {
        listener = options;
        options = kEmptyObject;
      }
      return r.vfs.watchFile(pathStr, options, listener);
    },
    unwatchFile(filename: PathLike, listener?: VfsFunction) {
      const pathStr = toPathStr(filename);
      if (pathStr === null) return undefined;
      const r = findVFSForPath(pathStr);
      if (r === null) return undefined;
      r.vfs.unwatchFile(pathStr, listener);
      return true;
    },
    promisesWatch(filename: PathLike, options?: VfsOptions) {
      const pathStr = toPathStr(filename);
      if (pathStr === null) return undefined;
      const r = findVFSForPath(pathStr);
      if (r === null) return undefined;
      if (!r.vfs.existsSync(pathStr)) throw createENOENT('watch', pathStr);
      return r.vfs.promises.watch(pathStr, options);
    },

    readdir(path: PathLike, options?: VfsOptions) {
      const promise = vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.readdir(n, options));
      if (promise !== undefined && options?.encoding === 'buffer' && !options?.withFileTypes) {
        return promise.then((result) => {
          for (let i = 0; i < result.length; i++) {
            if (typeof result[i] === 'string') (result as (string | Buffer)[])[i] = Buffer.from(result[i] as string);
          }
          return result;
        });
      }
      return promise;
    },
    lstat(path: PathLike, options?: VfsOptions) {
      const pathStr = toPathStr(path);
      if (pathStr === null) return undefined;
      const r = findVFS(pathStr);
      if (r === null) return undefined;
      return r.vfs.promises.lstat(pathStr, options);
    },
    stat(path: PathLike, options?: VfsOptions) {
      const promise = vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.stat(n, options));
      if (promise !== undefined && options?.throwIfNoEntry === false) {
        return promise.catch((err: CodedError) => {
          if (err?.code === 'ENOENT') return undefined;
          throw err;
        });
      }
      return promise;
    },
    readFile(path: PathLike, options?: VfsOptions) {
      if (typeof path === 'number') {
        const vfd = getVirtualFd(path);
        if (vfd) {
          const enc = typeof options === 'string' ? options : options?.encoding;
          if (enc && enc !== 'buffer') assertEncoding(enc);
          return vfd.entry.readFile(options);
        }
        return undefined;
      }
      const enc = typeof options === 'string' ? options : options?.encoding;
      if (enc && enc !== 'buffer') assertEncoding(enc);
      return vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.readFile(n, options));
    },
    realpath(path: PathLike, options?: VfsOptions) {
      const promise = vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.realpath(n, options));
      if (promise !== undefined && options?.encoding === 'buffer') {
        return promise.then((result: string) => Buffer.from(result));
      }
      return promise;
    },
    access(path: PathLike, mode?: number) {
      return vfsOp(path, (vfs: VirtualFileSystem, n: string) => {
        if (mode != null && typeof mode !== 'number') {
          throw new ERR_INVALID_ARG_TYPE('mode', 'integer', mode);
        }
        return vfs.promises.access(n, mode).then(() => true);
      });
    },
    readlink(path: PathLike, options?: VfsOptions) {
      const pathStr = toPathStr(path);
      if (pathStr === null) return undefined;
      const r = findVFS(pathStr);
      if (r === null) return undefined;
      const promise = r.vfs.promises.readlink(pathStr, options);
      if (options?.encoding === 'buffer') {
        return promise.then((result: string) => Buffer.from(result));
      }
      return promise;
    },
    chown: (path: PathLike, uid: number, gid: number) =>
      vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.chown(n, uid, gid).then(() => true)),
    lchown: (path: PathLike, uid: number, gid: number) =>
      vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.lchown(n, uid, gid).then(() => true)),
    lutimes: (path: PathLike, atime: TimeArg, mtime: TimeArg) =>
      vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.lutimes(n, atime, mtime).then(() => true)),
    statfs(path: PathLike, options?: VfsOptions) {
      const pathStr = toPathStr(path);
      if (pathStr !== null && findVFSWith(pathStr, 'statfs')) {
        if (options?.bigint) {
          return {
            __proto__: null,
            type: 0n, bsize: 4096n, blocks: 0n,
            bfree: 0n, bavail: 0n, files: 0n, ffree: 0n,
          };
        }
        return {
          __proto__: null,
          type: 0, bsize: 4096, blocks: 0,
          bfree: 0, bavail: 0, files: 0, ffree: 0,
        };
      }
      return undefined;
    },
    writeFile(path: PathLike, data: string | Uint8Array, options?: VfsOptions) {
      return vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.writeFile(n, data, options).then(() => true));
    },
    appendFile(path: PathLike, data: string | Uint8Array, options?: VfsOptions) {
      return vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.appendFile(n, data, options).then(() => true));
    },
    mkdir(path: PathLike, options?: VfsOptions) {
      return vfsOp(path, (vfs: VirtualFileSystem, n: string) =>
        vfs.promises.mkdir(n, options).then((result) => ({ __proto__: null, result })));
    },
    rmdir: (path: PathLike) => vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.rmdir(n).then(() => true)),
    rm(path: PathLike, options?: VfsOptions) {
      return vfsOp(path, async (vfs: VirtualFileSystem, n: string) => {
        if (vfs === rootVFS) rmRootSync(n, options);
        else await vfs.promises.rm(n, options);
        return true;
      });
    },
    unlink: (path: PathLike) => vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.unlink(n).then(() => true)),
    rename(oldPath: PathLike, newPath: PathLike) {
      return vfsOp(oldPath, (vfs: VirtualFileSystem, n: string) => {
        const destStr = toPathStr(newPath);
        checkSameVFS(n, destStr!, 'rename', vfs);
        return vfs.promises.rename(n, destStr!).then(() => true);
      });
    },
    copyFile(src: PathLike, dest: PathLike, mode?: number) {
      return vfsOp(src, (vfs: VirtualFileSystem, n: string) => {
        const destStr = toPathStr(dest);
        checkSameVFS(n, destStr!, 'copyfile', vfs);
        return vfs.promises.copyFile(n, destStr!, mode).then(() => true);
      });
    },
    symlink(target: PathLike, path: PathLike, type?: string | number) {
      return vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.symlink(target as string, n, type).then(() => true));
    },
    truncate: (path: PathLike, len: number) =>
      vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.truncate(n, len).then(() => true)),
    link(existingPath: PathLike, newPath: PathLike) {
      return vfsOp(existingPath, (vfs: VirtualFileSystem, n: string) => {
        const destStr = toPathStr(newPath);
        checkSameVFS(n, destStr!, 'link', vfs);
        return vfs.promises.link(n, destStr!).then(() => true);
      });
    },
    mkdtemp(prefix: PathLike, options?: VfsOptions) {
      const promise = vfsOp(prefix, (vfs: VirtualFileSystem, n: string) => vfs.promises.mkdtemp(n));
      if (promise !== undefined && options?.encoding === 'buffer') {
        return promise.then((result: string) => Buffer.from(result));
      }
      return promise;
    },
    chmod: (path: PathLike, mode: number) =>
      vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.chmod(n, mode).then(() => true)),
    utimes: (path: PathLike, atime: TimeArg, mtime: TimeArg) =>
      vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.utimes(n, atime, mtime).then(() => true)),
    open(path: PathLike, flags: string | number, mode?: number) {
      // Wrap openSync in an async fn so provider throws become rejections
      // instead of escaping past fs.open's callback.
      return vfsOp(path, async (vfs: VirtualFileSystem, n: string) => vfs.openSync(n, flags, mode));
    },
    promisesOpen(path: PathLike, flags: string | number, mode?: number) {
      const pathStr = toPathStr(path);
      if (pathStr !== null) {
        const r = findVFSForPath(pathStr);
        if (r !== null) {
          const fd = r.vfs.openSync(r.path, flags, mode);
          return PromiseResolve(createVfsFileHandle(getVirtualFd(fd)!));
        }
      }
      return undefined;
    },
    lchmod: (path: PathLike, mode: number) =>
      vfsOp(path, (vfs: VirtualFileSystem, n: string) => vfs.promises.lchmod(n, mode).then(() => true)),
  };
}

/**
 * Install all VFS hooks: module loader overrides and fs handlers.
 */
function installHooks() {
  if (hooksInstalled) return;
  debug('install hooks');
  normalizedVfsRoot = getNormalizedVfsRoot();
  normalizedVfsRootPrefix = normalizedVfsRoot + sep;
  rootVFS ??= new VirtualFileSystem(
    new ReservedRootProvider(activeVFSLayers),
    { __proto__: null, emitExperimentalWarning: false, [kReservedRoot]: true });
  vfsHandlerObj = createVfsHandlers();
  setVfsHandlers(vfsHandlerObj);
  hooksInstalled = true;
}

/**
 * Tear down all VFS hooks when the last instance is deregistered. The
 * fast path in the loader wrappers is restored so subsequent require/
 * import calls pay zero overhead until another VFS is mounted.
 */
function uninstallHooks() {
  if (!hooksInstalled) return;
  debug('uninstall hooks');
  setVfsHandlers(null);
  vfsHandlerObj = undefined;
  hooksInstalled = false;
}

export {
  registerVFS,
  deregisterVFS,
};
