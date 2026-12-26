// Node's lib/internal/vfs/providers/sea.js (v26.12.1, MIT: see crates/vela-node/LICENSE), over the
// tree of files that Vela's loader reads. That one has links, which Node's has not.

import type { VfsOptions } from 'node:internal/vfs/types';
import type { StatsInstance as Stats } from 'node:internal/fs/utils';
import type { VirtualFileHandle } from 'node:internal/vfs/file_handle';
import fsBinding from 'vela:node/fs_binding';
import { link, list, read, realPath, stat } from 'vela:node/sea';
import { Buffer } from 'node:buffer';
import { posix as pathPosix } from 'node:path';
import { VirtualProvider } from 'node:internal/vfs/provider';
import { MemoryFileHandle, decodeOpenFlags } from 'node:internal/vfs/file_handle';
import { createENOENT, createENOTDIR, createEISDIR, createEINVAL, createEROFS } from 'node:internal/vfs/errors';
import { createFileStats, createDirectoryStats, createSymlinkStats } from 'node:internal/vfs/stats';
import { Dirent } from 'node:internal/fs/utils';

const { ArrayPrototypePop, ArrayPrototypePush } = primordials;

const { UV_DIRENT_FILE, UV_DIRENT_DIR, UV_DIRENT_LINK } = fsBinding.constants;

// What `stat` gives of what is no file.
const FOLDER = -1;
const LINK = -2;
const NOTHING = -3;

interface Listed {
  path: string;
  relative: string;
  children: string[];
  index: number;
}

/** The read-only files of a single executable application. */
class SEAProvider extends VirtualProvider {
  get readonly() {
    return true;
  }

  get supportsSymlinks() {
    return true;
  }

  openSync(path: string, flags: string | number, _mode?: number): VirtualFileHandle {
    const { writable, create } = decodeOpenFlags(flags ?? 'r');
    if (writable || create) {
      throw createEROFS('open', path);
    }
    if (stat(path, true) === FOLDER) {
      throw createEISDIR('open', path);
    }
    const bytes = read(path);
    if (bytes === undefined) {
      throw createENOENT('open', path);
    }
    const content = Buffer.from(bytes);
    const getStats = () => createFileStats(content.length, { mode: 0o444 });
    return new MemoryFileHandle(path, 'r', 0o444, content, null, getStats);
  }

  async open(path: string, flags: string | number, mode?: number): Promise<VirtualFileHandle> {
    return this.openSync(path, flags, mode);
  }

  #stat(path: string, follow: boolean, options?: VfsOptions): Stats {
    const size = stat(path, follow);
    const bigint = options?.bigint;
    if (size >= 0) return createFileStats(size, { mode: 0o444, bigint });
    if (size === FOLDER) return createDirectoryStats({ mode: 0o555, bigint });
    if (size === LINK) return createSymlinkStats(link(path)!.length, { bigint });
    throw createENOENT(follow ? 'stat' : 'lstat', path);
  }

  statSync(path: string, options?: VfsOptions): Stats {
    return this.#stat(path, true, options);
  }

  async stat(path: string, options?: VfsOptions): Promise<Stats> {
    return this.statSync(path, options);
  }

  lstatSync(path: string, options?: VfsOptions): Stats {
    return this.#stat(path, false, options);
  }

  async lstat(path: string, options?: VfsOptions): Promise<Stats> {
    return this.lstatSync(path, options);
  }

  readlinkSync(path: string, _options?: VfsOptions): string {
    const to = link(path);
    if (to !== undefined) {
      const real = realPath(pathPosix.dirname(path)) ?? '';
      return pathPosix.relative(`/${real}`, `/${to}`);
    }
    throw stat(path, false) === NOTHING ? createENOENT('readlink', path) : createEINVAL('readlink', path);
  }

  async readlink(path: string, options?: VfsOptions): Promise<string> {
    return this.readlinkSync(path, options);
  }

  realpathSync(path: string, _options?: VfsOptions): string {
    const real = realPath(path);
    if (real === undefined) {
      throw createENOENT('realpath', path);
    }
    return `/${real}`;
  }

  async realpath(path: string, options?: VfsOptions): Promise<string> {
    return this.realpathSync(path, options);
  }

  #names(path: string): string[] {
    const names = list(path);
    if (names !== undefined) return names;
    throw stat(path, true) === NOTHING ? createENOENT('scandir', path) : createENOTDIR('scandir', path);
  }

  readdirSync(path: string, options?: VfsOptions): string[] | Dirent[] {
    const withFileTypes = options?.withFileTypes === true;
    const recursive = options?.recursive === true;
    const names: string[] = [];
    const dirents: Dirent[] = [];
    // Depth first with a stack of its own, as Node's: no tree is too deep for it.
    const stack: Listed[] = [{ path, relative: '', children: this.#names(path), index: 0 }];
    while (stack.length > 0) {
      const frame = stack[stack.length - 1];
      if (frame.index >= frame.children.length) {
        ArrayPrototypePop(stack);
        continue;
      }
      const name = frame.children[frame.index++];
      const childPath = pathPosix.join(frame.path, name);
      const childRelative = frame.relative ? `${frame.relative}/${name}` : name;
      const kind = stat(childPath, false);
      if (withFileTypes) {
        const type = kind === FOLDER ? UV_DIRENT_DIR : kind === LINK ? UV_DIRENT_LINK : UV_DIRENT_FILE;
        ArrayPrototypePush(dirents, new Dirent(childRelative, type, path));
      } else {
        ArrayPrototypePush(names, childRelative);
      }
      if (recursive && kind === FOLDER) {
        ArrayPrototypePush(stack, { path: childPath, relative: childRelative, children: this.#names(childPath), index: 0 });
      }
    }
    return withFileTypes ? dirents : names;
  }

  async readdir(path: string, options?: VfsOptions): Promise<string[] | Dirent[]> {
    return this.readdirSync(path, options);
  }
}

export { SEAProvider };
