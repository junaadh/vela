// Ported from Node.js v26.12.1, lib/internal/fs/cp/cp-sync.js (MIT: see crates/vela-node/LICENSE).

import { areIdentical, errorForSpecialFile, isSrcSubdir, type CpOptions, type FileStats } from 'node:internal/fs/cp/cp';
import { codes } from 'node:internal/errors';
import os from 'node:os';
import {
  chmodSync,
  copyFileSync,
  lstatSync,
  mkdirSync,
  readdirSync,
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
  parse,
  resolve,
} from 'node:path';
import { isPromise } from 'node:util/types';

const {
  ERR_FS_CP_DIR_TO_NON_DIR,
  ERR_FS_CP_EEXIST,
  ERR_FS_CP_EINVAL,
  ERR_FS_CP_NON_DIR_TO_DIR,
  ERR_FS_CP_SYMLINK_TO_SUBDIRECTORY,
  ERR_FS_EISDIR,
  ERR_INVALID_RETURN_VALUE,
} = codes;

const { EEXIST, EISDIR, EINVAL, ENOTDIR } = os.constants.errno;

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

  checkPathsSync(src, dest, opts);
  return getStats(src, dest, opts);
}

function checkPathsSync(src: string, dest: string, opts: CpOptions): void {
  const statSyncFn = opts.dereference ? statSync : lstatSync;
  const srcStat = statSyncFn(src, { bigint: true }) as BigIntStats;
  const destStat = statSyncFn(dest, { bigint: true, throwIfNoEntry: false }) as BigIntStats | undefined;

  if (destStat) {
    if (areIdentical(srcStat, destStat)) {
      throw new ERR_FS_CP_EINVAL({
        message: 'src and dest cannot be the same',
        path: dest,
        syscall: 'cp',
        errno: EINVAL,
        code: 'EINVAL',
      });
    }
    if (srcStat.isDirectory() && !destStat.isDirectory()) {
      throw new ERR_FS_CP_DIR_TO_NON_DIR({
        message: `cannot overwrite non-directory ${dest} ` +
          `with directory ${src}`,
        path: dest,
        syscall: 'cp',
        errno: EISDIR,
        code: 'EISDIR',
      });
    }
    if (!srcStat.isDirectory() && destStat.isDirectory()) {
      throw new ERR_FS_CP_NON_DIR_TO_DIR({
        message: `cannot overwrite directory ${dest} ` +
          `with non-directory ${src}`,
        path: dest,
        syscall: 'cp',
        errno: ENOTDIR,
        code: 'ENOTDIR',
      });
    }
  }

  if (srcStat.isDirectory() && isSrcSubdir(src, dest)) {
    throw new ERR_FS_CP_EINVAL({
      message: `cannot copy ${src} to a subdirectory of self ${dest}`,
      path: dest,
      syscall: 'cp',
      errno: EINVAL,
      code: 'EINVAL',
    });
  }

  if (srcStat.isDirectory() && !opts.recursive) {
    throw new ERR_FS_EISDIR({
      message: `${src} is a directory (not copied)`,
      path: src,
      syscall: 'cp',
      errno: EISDIR,
      code: 'EISDIR',
    });
  }

  checkParentPathsSync(src, srcStat, dest);

  const destParent = dirname(dest);
  if (!statSync(destParent, { throwIfNoEntry: false })) {
    mkdirSync(destParent, { recursive: true });
  }
}

function checkParentPathsSync(src: string, srcStat: BigIntStats, dest: string): void {
  const srcParent = resolve(dirname(src));
  const destParent = resolve(dirname(dest));
  if (destParent === srcParent || destParent === parse(destParent).root) {
    return;
  }
  const destStat = statSync(destParent, { bigint: true, throwIfNoEntry: false }) as BigIntStats | undefined;
  if (!destStat) return;
  if (areIdentical(srcStat, destStat)) {
    throw new ERR_FS_CP_EINVAL({
      message: `cannot copy ${src} to a subdirectory of self ${dest}`,
      path: dest,
      syscall: 'cp',
      errno: EINVAL,
      code: 'EINVAL',
    });
  }
  checkParentPathsSync(src, srcStat, destParent);
}

function getStats(src: string, dest: string, opts: CpOptions): void {
  const statSyncFn = opts.dereference ? statSync : lstatSync;
  const srcStat = statSyncFn(src) as FileStats;
  const destStat = statSyncFn(dest, { bigint: true, throwIfNoEntry: false }) as BigIntStats | undefined;

  if (srcStat.isDirectory() && opts.recursive) {
    return onDir(srcStat, destStat, src, dest, opts);
  } else if (srcStat.isDirectory()) {
    throw new ERR_FS_EISDIR({
      message: `${src} is a directory (not copied)`,
      path: src,
      syscall: 'cp',
      errno: EISDIR,
      code: 'EISDIR',
    });
  } else if (
    srcStat.isFile() ||
    srcStat.isCharacterDevice() ||
    srcStat.isBlockDevice()
  ) {
    return onFile(srcStat, destStat, src, dest, opts);
  } else if (srcStat.isSymbolicLink()) {
    return onLink(destStat, src, dest, Boolean(opts.verbatimSymlinks));
  }

  throw errorForSpecialFile(srcStat.isSocket() ? 'socket' : srcStat.isFIFO() ? 'fifo' : 'unknown', dest);
}

function onFile(srcStat: FileStats, destStat: BigIntStats | undefined, src: string, dest: string, opts: CpOptions): void {
  if (!destStat) return copyFile(srcStat, src, dest, opts);

  if (opts.force) {
    unlinkSync(dest);
    return copyFile(srcStat, src, dest, opts);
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
  if (mkDir) {
    mkdirSync(dest);
  }

  const names = readdirSync(src) as string[];
  try {
    for (let i = 0; i < names.length; i++) {
      const name = names[i];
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
        checkPathsSync(srcItem, destItem, opts);
        getStats(srcItem, destItem, opts);
      }
    }
  } finally {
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
  const srcTargetStat = statSync(src, { throwIfNoEntry: false }) as FileStats | undefined;
  const srcIsDir = Boolean(srcTargetStat && srcTargetStat.isDirectory());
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
