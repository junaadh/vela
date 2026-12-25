// Ported from Node.js v26.12.1, lib/internal/vfs/root.js (MIT: see crates/vela-node/LICENSE).

const {
  ArrayPrototypePush,
  ArrayPrototypeSort,
  String,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
} = primordials;

import type { VirtualFileSystem } from 'node:internal/vfs/file_system';
import type { VfsOptions, TimeArg } from 'node:internal/vfs/types';
import fsBinding from 'vela:node/fs_binding';
import { Dirent } from 'node:internal/fs/utils';
import { VirtualProvider } from 'node:internal/vfs/provider';
import { decodeOpenFlags } from 'node:internal/vfs/file_handle';
import { createEEXIST, createEINVAL, createEISDIR, createENOENT, createEROFS } from 'node:internal/vfs/errors';
import { createDirectoryStats } from 'node:internal/vfs/stats';
import { isLayerId } from 'node:internal/vfs/router';

const {
    UV_DIRENT_DIR,
  } = fsBinding.constants;

const kRoot = 0;
const kLayer = 1;

/**
 * Serves the reserved VFS root directory: a read-only directory holding the
 * mount point of every active layer, named by its layer id.
 *
 * Only paths that no layer serves reach this provider. The dispatcher in
 * internal/vfs/setup.js hands a path inside a layer to that layer.
 */
class ReservedRootProvider extends VirtualProvider {
  #layers: Map<number, VirtualFileSystem>;

  /**
   * @param {Map<number, VirtualFileSystem>} layers The active layers
   */
  constructor(layers: Map<number, VirtualFileSystem>) {
    super();
    this.#layers = layers;
  }

  get readonly() { return true; }

  /**
   * @param {string} path A provider-relative path
   * @param {string} syscall
   * @returns {{ kind: number, layerId?: number }}
   */
  #lookup(path: string, syscall: string): { __proto__?: null; kind: number; layerId?: number } {
    if (path === '/') return { __proto__: null, kind: kRoot };
    if (StringPrototypeIndexOf(path, '/', 1) === -1) {
      const segment = StringPrototypeSlice(path, 1);
      if (isLayerId(segment)) {
        const layerId = +segment;
        if (this.#layers.has(layerId)) {
          return { __proto__: null, kind: kLayer, layerId };
        }
      }
    }
    throw createENOENT(syscall, path);
  }

  #directoryStats(options?: VfsOptions) {
    return createDirectoryStats({ __proto__: null, mode: 0o555, bigint: options?.bigint });
  }

  openSync(path: string, flags: string | number, mode?: number): never {
    const { writable, create } = decodeOpenFlags(flags ?? 'r');
    if (writable || create) throw createEROFS('open', path);
    this.#lookup(path, 'open');
    // Everything here is a directory.
    throw createEISDIR('open', path);
  }

  async open(path: string, flags: string | number, mode?: number): Promise<never> {
    return this.openSync(path, flags, mode);
  }

  statSync(path: string, options?: VfsOptions) {
    this.#lookup(path, 'stat');
    return this.#directoryStats(options);
  }

  async stat(path: string, options?: VfsOptions) {
    return this.statSync(path, options);
  }

  readdirSync(path: string, options?: VfsOptions): string[] | Dirent[] {
    const entry = this.#lookup(path, 'scandir');
    if (entry.kind !== kRoot) {
      // A layer's own mount point is served by the layer.
      throw createENOENT('scandir', path);
    }
    const withFileTypes = options?.withFileTypes === true;
    const recursive = options?.recursive === true;

    const layerIds: number[] = [];
    for (const layerId of this.#layers.keys()) {
      ArrayPrototypePush(layerIds, layerId);
    }
    ArrayPrototypeSort(layerIds, (a, b) => a - b);

    const result: (string | Dirent)[] = [];
    for (let i = 0; i < layerIds.length; i++) {
      const name = String(layerIds[i]);
      ArrayPrototypePush(result, withFileTypes ?
        new Dirent(name, UV_DIRENT_DIR, '/') : name);
    }

    // A recursive listing descends into each layer.
    if (recursive) {
      const layerOptions = { __proto__: null, withFileTypes, recursive: true };
      for (let i = 0; i < layerIds.length; i++) {
        const prefix = `${layerIds[i]}/`;
        const provider = (this.#layers.get(layerIds[i])!.provider as VirtualProvider);
        const entries = provider.readdirSync('/', layerOptions);
        for (let j = 0; j < entries.length; j++) {
          if (withFileTypes) {
            (entries[j] as Dirent).name = prefix + (entries[j] as Dirent).name;
            ArrayPrototypePush(result, entries[j]);
          } else {
            ArrayPrototypePush(result, prefix + entries[j]);
          }
        }
      }
    }
    return result as string[] | Dirent[];
  }

  async readdir(path: string, options?: VfsOptions): Promise<string[] | Dirent[]> {
    return this.readdirSync(path, options);
  }

  readlinkSync(path: string, options?: VfsOptions): never {
    this.#lookup(path, 'readlink');
    // Nothing here is a symbolic link.
    throw createEINVAL('readlink', path);
  }

  async readlink(path: string, options?: VfsOptions): Promise<never> {
    return this.readlinkSync(path, options);
  }

  realpathSync(path: string, options?: VfsOptions) {
    this.#lookup(path, 'realpath');
    return path;
  }

  async realpath(path: string, options?: VfsOptions) {
    return this.realpathSync(path, options);
  }

  mkdirSync(path: string, options?: VfsOptions) {
    // Like mkdir(2) on a read-only file system, an existing entry is
    // reported as such, which `recursive` accepts.
    try {
      this.#lookup(path, 'mkdir');
    } catch {
      throw createEROFS('mkdir', path);
    }
    if (options?.recursive === true) return undefined;
    throw createEEXIST('mkdir', path);
  }

  async mkdir(path: string, options?: VfsOptions) {
    return this.mkdirSync(path, options);
  }

  rmdirSync(path: string) {
    this.#lookup(path, 'rmdir');
    throw createEROFS('rmdir', path);
  }

  unlinkSync(path: string) {
    this.#lookup(path, 'unlink');
    throw createEROFS('unlink', path);
  }

  chmodSync(path: string, mode: number) {
    this.#lookup(path, 'chmod');
    throw createEROFS('chmod', path);
  }

  lchmodSync(path: string, mode: number) {
    this.chmodSync(path, mode);
  }

  chownSync(path: string, uid: number, gid: number) {
    this.#lookup(path, 'chown');
    throw createEROFS('chown', path);
  }

  utimesSync(path: string, atime: TimeArg, mtime: TimeArg) {
    this.#lookup(path, 'utime');
    throw createEROFS('utime', path);
  }

  lutimesSync(path: string, atime: TimeArg, mtime: TimeArg) {
    this.utimesSync(path, atime, mtime);
  }
}

export {
  ReservedRootProvider,
};
