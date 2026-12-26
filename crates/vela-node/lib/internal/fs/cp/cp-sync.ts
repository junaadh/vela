// Ported from Node.js v26.12.1, lib/internal/fs/cp/cp-sync.js (MIT: see crates/vela-node/LICENSE).

const { Boolean } = primordials;

import fsBinding from 'vela:node/fs_binding';
import assert from 'node:internal/assert';
import { isSrcSubdir, type CpOptions, type FileStats } from 'node:internal/fs/cp/cp';
import { codes } from 'node:internal/errors';
import os from 'node:os';
import {
  chmodSync,
  copyFileSync,
  lstatSync,
  mkdirSync,
  readlinkSync,
  statSync,
  symlinkSync,
  unlinkSync,
  utimesSync,
} from 'node:fs';
import type { BigIntStats } from 'node:internal/fs/utils';
import {
  dirname,
  isAbsolute,
  join,
  resolve,
} from 'node:path';
import { opendirSync } from 'node:internal/fs/dir';
import { isPromise } from 'node:util/types';

const {
  ERR_FS_CP_EEXIST,
  ERR_FS_CP_EINVAL,
  ERR_FS_CP_SYMLINK_TO_SUBDIRECTORY,
  ERR_INVALID_RETURN_VALUE,
} = codes;

const { EEXIST, EINVAL } = os.constants.errno;

interface CodedError extends Error {
  code?: string;
}

export function cpSyncFn(src: string, dest: string, opts: CpOptions): void {
  if (opts.preserveTimestamps && process.arch === 'ia32') {
    const warning = 'Using the preserveTimestamps option in 32-bit ' +
      'node is not recommended';
    process.emitWarning(warning, 'TimestampPrecisionWarning');
  }
  if (opts.filter) {
    const shouldCopy = opts.filter(src, dest);
    if (isPromise(shouldCopy)) {
      throw new ERR_INVALID_RETURN_VALUE('boolean', 'filter', shouldCopy);
    }
    if (!shouldCopy) return;
  }

  fsBinding.cpSyncCheckPaths(src, dest, opts.dereference, opts.recursive);

  return getStats(src, dest, opts);
}

function getStats(src: string, dest: string, opts: CpOptions): void {
  const statSyncFn = opts.dereference ? statSync : lstatSync;
  const srcStat = statSyncFn(src) as FileStats;
  const destStat = statSyncFn(dest, { bigint: true, throwIfNoEntry: false }) as BigIntStats | undefined;

  if (srcStat.isDirectory() && opts.recursive) {
    return onDir(srcStat, destStat, src, dest, opts);
  } else if (
    srcStat.isFile() ||
    srcStat.isCharacterDevice() ||
    srcStat.isBlockDevice()
  ) {
    return onFile(srcStat, destStat, src, dest, opts);
  } else if (srcStat.isSymbolicLink()) {
    return onLink(destStat, src, dest, Boolean(opts.verbatimSymlinks));
  }

  // It is not possible to get here because all possible cases are handled above.
  assert.fail('Unreachable code');
}

function onFile(srcStat: FileStats, destStat: BigIntStats | undefined, src: string, dest: string, opts: CpOptions): void {
  if (!destStat) return copyFile(srcStat, src, dest, opts);

  if (opts.force) {
    return fsBinding.cpSyncOverrideFile(src, dest, opts.mode, opts.preserveTimestamps);
  }

  if (opts.errorOnExist) {
    throw new ERR_FS_CP_EEXIST({
      message: `${dest} already exists`,
      path: dest,
      syscall: 'cp',
      errno: EEXIST,
      code: 'EEXIST',
    });
  }
}

function copyFile(srcStat: FileStats, src: string, dest: string, opts: CpOptions): void {
  copyFileSync(src, dest, opts.mode);
  if (opts.preserveTimestamps) handleTimestamps(srcStat.mode, src, dest);
  setDestMode(dest, srcStat.mode);
}

function handleTimestamps(srcMode: number, src: string, dest: string): void {
  if (fileIsNotWritable(srcMode)) makeFileWritable(dest, srcMode);
  setDestTimestamps(src, dest);
}

function fileIsNotWritable(srcMode: number): boolean {
  return (srcMode & 0o200) === 0;
}

function makeFileWritable(dest: string, srcMode: number): void {
  setDestMode(dest, srcMode | 0o200);
}

function setDestMode(dest: string, srcMode: number): void {
  chmodSync(dest, srcMode);
}

function setDestTimestamps(src: string, dest: string): void {
  const updatedSrcStat = statSync(src) as FileStats;
  utimesSync(dest, updatedSrcStat.atime, updatedSrcStat.mtime);
}

function onDir(srcStat: FileStats, destStat: BigIntStats | undefined, src: string, dest: string, opts: CpOptions): void {
  if (!destStat) return copyDir(src, dest, opts, true, srcStat.mode);
  if (opts.errorOnExist && !opts.force) {
    throw new ERR_FS_CP_EEXIST({
      message: `${dest} already exists`,
      path: dest,
      syscall: 'cp',
      errno: EEXIST,
      code: 'EEXIST',
    });
  }
  return copyDir(src, dest, opts, false, undefined);
}

function copyDir(src: string, dest: string, opts: CpOptions, mkDir: boolean, srcMode: number | undefined): void {
  if (!opts.filter) {
    // The caller didn't provide a js filter function, in this case
    // we can run the whole function faster in the host.
    return fsBinding.cpSyncCopyDir(src, dest, opts.force, opts.dereference, opts.errorOnExist, opts.verbatimSymlinks,
                                   opts.preserveTimestamps);
  }

  if (mkDir) {
    mkdirSync(dest);
  }

  const dir = opendirSync(src);

  try {
    let dirent;

    while ((dirent = dir.readSync()) !== null) {
      const name = dirent.name as string;
      const srcItem = join(src, name);
      const destItem = join(dest, name);
      let shouldCopy = true;

      if (opts.filter) {
        const res = opts.filter(srcItem, destItem);
        if (isPromise(res)) {
          throw new ERR_INVALID_RETURN_VALUE('boolean', 'filter', res);
        }
        shouldCopy = Boolean(res);
      }

      if (shouldCopy) {
        getStats(srcItem, destItem, opts);
      }
    }
  } finally {
    dir.closeSync();

    if (opts.preserveTimestamps) {
      setDestTimestamps(src, dest);
    }
    if (srcMode !== undefined) {
      setDestMode(dest, srcMode);
    }
  }
}

function onLink(destStat: BigIntStats | undefined, src: string, dest: string, verbatimSymlinks: boolean): void {
  let resolvedSrc = readlinkSync(src) as string;
  if (!verbatimSymlinks && !isAbsolute(resolvedSrc)) {
    resolvedSrc = resolve(dirname(src), resolvedSrc);
  }
  const srcIsDir = fsBinding.internalModuleStat(src) === 1;
  const symlinkType: 'dir' | 'file' = srcIsDir ? 'dir' : 'file';
  if (!destStat) {
    return symlinkSync(resolvedSrc, dest, symlinkType);
  }
  let resolvedDest: string;
  try {
    resolvedDest = readlinkSync(dest) as string;
  } catch (err) {
    const code = (err as CodedError).code;
    if (code === 'EINVAL' || code === 'UNKNOWN') {
      return symlinkSync(resolvedSrc, dest, symlinkType);
    }
    throw err;
  }
  if (!isAbsolute(resolvedDest)) {
    resolvedDest = resolve(dirname(dest), resolvedDest);
  }

  if (srcIsDir && isSrcSubdir(resolvedSrc, resolvedDest)) {
    throw new ERR_FS_CP_EINVAL({
      message: `cannot copy ${resolvedSrc} to a subdirectory of self ` +
        `${resolvedDest}`,
      path: dest,
      syscall: 'cp',
      errno: EINVAL,
      code: 'EINVAL',
    });
  }
  if ((statSync(dest) as FileStats).isDirectory() && isSrcSubdir(resolvedDest, resolvedSrc)) {
    throw new ERR_FS_CP_SYMLINK_TO_SUBDIRECTORY({
      message: `cannot overwrite ${resolvedDest} with ${resolvedSrc}`,
      path: dest,
      syscall: 'cp',
      errno: EINVAL,
      code: 'EINVAL',
    });
  }
  return copyLink(resolvedSrc, dest, symlinkType);
}

function copyLink(resolvedSrc: string, dest: string, symlinkType: 'dir' | 'file'): void {
  unlinkSync(dest);
  return symlinkSync(resolvedSrc, dest, symlinkType);
}

const mod = { cpSyncFn };
export default mod;
export { mod as 'module.exports' };
