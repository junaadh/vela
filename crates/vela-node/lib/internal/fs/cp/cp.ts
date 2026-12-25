// Ported from Node.js v26.12.1, lib/internal/fs/cp/cp.js (MIT: see crates/vela-node/LICENSE).

import fsBinding from 'vela:node/fs_binding';
import { codes } from 'node:internal/errors';
import permission from 'node:internal/process/permission';
import os from 'node:os';
import {
  chmod,
  copyFile,
  lstat,
  mkdir,
  readdir,
  readlink,
  stat,
  symlink,
  unlink,
  utimes,
} from 'node:fs/promises';
import type { BigIntStats } from 'node:internal/fs/utils';
import {
  dirname,
  isAbsolute,
  join,
  parse,
  resolve,
  sep,
} from 'node:path';

const {
  ArrayPrototypeEvery,
  ArrayPrototypeFilter,
  Boolean,
  ErrorCaptureStackTrace,
  Promise,
  PromisePrototypeThen,
  PromiseReject,
  SafePromiseAll,
  StringPrototypeSplit,
} = primordials;

const {
  ERR_FS_CP_DIR_TO_NON_DIR,
  ERR_FS_CP_EEXIST,
  ERR_FS_CP_EINVAL,
  ERR_FS_CP_FIFO_PIPE,
  ERR_FS_CP_NON_DIR_TO_DIR,
  ERR_FS_CP_SOCKET,
  ERR_FS_CP_SYMLINK_TO_SUBDIRECTORY,
  ERR_FS_CP_UNKNOWN,
  ERR_FS_EISDIR,
} = codes;

const { EEXIST, EISDIR, EINVAL, ENOTDIR } = os.constants.errno;

export interface CpOptions {
  dereference?: boolean;
  errorOnExist?: boolean;
  filter?: (source: string, destination: string) => boolean | Promise<boolean>;
  force?: boolean;
  mode?: number;
  preserveTimestamps?: boolean;
  recursive?: boolean;
  verbatimSymlinks?: boolean;
}

interface CodedError extends Error {
  code?: string;
}

export interface FileStats {
  ino: number | bigint;
  dev: number | bigint;
  mode: number;
  atime: Date;
  mtime: Date;
  isDirectory(): boolean;
  isFile(): boolean;
  isCharacterDevice(): boolean;
  isBlockDevice(): boolean;
  isSymbolicLink(): boolean;
  isSocket(): boolean;
  isFIFO(): boolean;
}

export async function cpFn(src: string, dest: string, opts: CpOptions): Promise<void> {
  if (opts.preserveTimestamps && process.arch === 'ia32') {
    const warning = 'Using the preserveTimestamps option in 32-bit ' +
      'node is not recommended';
    process.emitWarning(warning, 'TimestampPrecisionWarning');
  }
  const stats = await checkPaths(src, dest, opts);
  const { srcStat, destStat, skipped } = stats;
  if (skipped || srcStat === undefined) return;
  await checkParentPaths(src, srcStat, dest);
  return checkParentDir(destStat ?? null, src, dest, opts);
}

interface CheckPathsResult {
  srcStat?: BigIntStats;
  destStat?: BigIntStats | null;
  skipped: boolean;
}

async function checkPaths(src: string, dest: string, opts: CpOptions): Promise<CheckPathsResult> {
  if (opts.filter && !(await opts.filter(src, dest))) {
    return { __proto__: null, skipped: true } as CheckPathsResult;
  }
  const [srcStat, destStat] = await getStats(src, dest, opts);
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
  return { __proto__: null, srcStat, destStat, skipped: false } as CheckPathsResult;
}

export function areIdentical(srcStat: BigIntStats | FileStats, destStat: BigIntStats | FileStats): boolean {
  return Boolean(
    destStat.ino && destStat.dev && destStat.ino === srcStat.ino &&
    destStat.dev === srcStat.dev,
  );
}

function getStats(src: string, dest: string, opts: CpOptions): Promise<[BigIntStats, BigIntStats | null]> {
  const statFunc = opts.dereference
    ? (file: string): Promise<BigIntStats> => stat(file, { bigint: true }) as Promise<BigIntStats>
    : (file: string): Promise<BigIntStats> => lstat(file, { bigint: true }) as Promise<BigIntStats>;
  return SafePromiseAll([
    statFunc(src),
    PromisePrototypeThen(statFunc(dest), undefined, (err: unknown) => {
      if ((err as CodedError).code === 'ENOENT') return null;
      throw err;
    }),
  ]) as Promise<[BigIntStats, BigIntStats | null]>;
}

async function checkParentDir(destStat: BigIntStats | null, src: string, dest: string, opts: CpOptions): Promise<void> {
  const destParent = dirname(dest);
  const dirExists = await pathExists(destParent);
  if (dirExists) return getStatsForCopy(destStat, src, dest, opts);
  await mkdir(destParent, { recursive: true });
  return getStatsForCopy(destStat, src, dest, opts);
}

function pathExists(dest: string): Promise<boolean> {
  return PromisePrototypeThen(
    stat(dest),
    () => true,
    (err: unknown) => ((err as CodedError).code === 'ENOENT' ? false : PromiseReject(err)),
  );
}

async function checkParentPaths(src: string, srcStat: BigIntStats, dest: string): Promise<void> {
  const srcParent = resolve(dirname(src));
  const destParent = resolve(dirname(dest));
  if (destParent === srcParent || destParent === parse(destParent).root) {
    return;
  }
  let destStat: BigIntStats;
  try {
    destStat = await stat(destParent, { bigint: true }) as BigIntStats;
  } catch (err) {
    if ((err as CodedError).code === 'ENOENT') return;
    throw err;
  }
  if (areIdentical(srcStat, destStat)) {
    throw new ERR_FS_CP_EINVAL({
      message: `cannot copy ${src} to a subdirectory of self ${dest}`,
      path: dest,
      syscall: 'cp',
      errno: EINVAL,
      code: 'EINVAL',
    });
  }
  return checkParentPaths(src, srcStat, destParent);
}

const normalizePathToArray = (path: string): string[] =>
  ArrayPrototypeFilter(StringPrototypeSplit(resolve(path), sep), Boolean);

export function isSrcSubdir(src: string, dest: string): boolean {
  const srcArr = normalizePathToArray(src);
  const destArr = normalizePathToArray(dest);
  return ArrayPrototypeEvery(srcArr, (cur, i) => destArr[i] === cur);
}

async function getStatsForCopy(destStat: BigIntStats | null, src: string, dest: string, opts: CpOptions): Promise<void> {
  const statFn = opts.dereference ? stat : lstat;
  const srcStat = await statFn(src) as FileStats;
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
    return onLink(destStat, src, dest, opts);
  }
  throw errorForSpecialFile(srcStat.isSocket() ? 'socket' : srcStat.isFIFO() ? 'fifo' : 'unknown', dest);
}

export function errorForSpecialFile(kind: 'socket' | 'fifo' | 'unknown', dest: string): Error {
  const info = { path: dest, syscall: 'cp', errno: EINVAL, code: 'EINVAL' };
  if (kind === 'socket') {
    return new ERR_FS_CP_SOCKET({ message: `cannot copy a socket file: ${dest}`, ...info });
  }
  if (kind === 'fifo') {
    return new ERR_FS_CP_FIFO_PIPE({ message: `cannot copy a FIFO pipe: ${dest}`, ...info });
  }
  return new ERR_FS_CP_UNKNOWN({ message: `cannot copy an unknown file type: ${dest}`, ...info });
}

function onFile(srcStat: FileStats, destStat: BigIntStats | null, src: string, dest: string, opts: CpOptions): Promise<void> {
  if (!destStat) return _copyFile(srcStat, src, dest, opts);
  return mayCopyFile(srcStat, src, dest, opts);
}

async function mayCopyFile(srcStat: FileStats, src: string, dest: string, opts: CpOptions): Promise<void> {
  if (opts.force) {
    await unlink(dest);
    return _copyFile(srcStat, src, dest, opts);
  } else if (opts.errorOnExist) {
    throw new ERR_FS_CP_EEXIST({
      message: `${dest} already exists`,
      path: dest,
      syscall: 'cp',
      errno: EEXIST,
      code: 'EEXIST',
    });
  }
}

async function _copyFile(srcStat: FileStats, src: string, dest: string, opts: CpOptions): Promise<void> {
  await copyFile(src, dest, opts.mode);
  if (opts.preserveTimestamps) {
    return handleTimestampsAndMode(srcStat.mode, src, dest);
  }
  return setDestMode(dest, srcStat.mode);
}

async function handleTimestampsAndMode(srcMode: number, src: string, dest: string): Promise<void> {
  if (fileIsNotWritable(srcMode)) {
    await makeFileWritable(dest, srcMode);
  }
  return setDestTimestampsAndMode(srcMode, src, dest);
}

function fileIsNotWritable(srcMode: number): boolean {
  return (srcMode & 0o200) === 0;
}

function makeFileWritable(dest: string, srcMode: number): Promise<void> {
  return setDestMode(dest, srcMode | 0o200);
}

async function setDestTimestampsAndMode(srcMode: number, src: string, dest: string): Promise<void> {
  await setDestTimestamps(src, dest);
  return setDestMode(dest, srcMode);
}

function setDestMode(dest: string, srcMode: number): Promise<void> {
  return chmod(dest, srcMode);
}

async function setDestTimestamps(src: string, dest: string): Promise<void> {
  const updatedSrcStat = await stat(src) as FileStats;
  return utimes(dest, updatedSrcStat.atime, updatedSrcStat.mtime);
}

async function onDir(srcStat: FileStats, destStat: BigIntStats | null, src: string, dest: string, opts: CpOptions): Promise<void> {
  if (!destStat) return mkDirAndCopy(srcStat.mode, src, dest, opts);
  if (opts.errorOnExist && !opts.force) {
    throw new ERR_FS_CP_EEXIST({
      message: `${dest} already exists`,
      path: dest,
      syscall: 'cp',
      errno: EEXIST,
      code: 'EEXIST',
    });
  }
  await copyDir(src, dest, opts);
  if (opts.preserveTimestamps) {
    await setDestTimestamps(src, dest);
  }
}

async function mkDirAndCopy(srcMode: number, src: string, dest: string, opts: CpOptions): Promise<void> {
  // A destination directory that does not exist yet is filled in one thread
  // pool request by the walk fs.cpSync() uses, unless a filter has to run per
  // entry, links inside the tree must be dereferenced, or the permission model
  // has to check each path. Copying into an existing tree keeps the per-entry
  // walk below and its rules for what may already be there.
  if (!opts.filter && !opts.dereference && !permission.isEnabled()) {
    // Creates dest itself, with the mode of src.
    return copyDirNative(src, dest, opts);
  }
  await mkdir(dest);
  await copyDir(src, dest, opts);
  if (opts.preserveTimestamps) {
    await setDestTimestamps(src, dest);
  }
  return setDestMode(dest, srcMode);
}

function copyDirNative(src: string, dest: string, opts: CpOptions): Promise<void> {
  return new Promise((resolve, reject) => {
    const job = new fsBinding.CpDirJob(src, dest, opts.force, opts.dereference, opts.errorOnExist,
                                       opts.verbatimSymlinks, opts.preserveTimestamps, opts.mode);
    // Sockets, FIFOs and unknown entries come back as (kind, path) so that
    // they reject with the same errors as the walk above.
    job.ondone = (err, specialFile, specialFilePath) => {
      if (specialFile !== undefined && specialFilePath !== undefined) {
        err = errorForSpecialFile(specialFile, specialFilePath);
      }
      if (err != null) {
        ErrorCaptureStackTrace(err, copyDirNative);
        reject(err);
      } else {
        resolve();
      }
    };
    job.run();
  });
}

async function copyDir(src: string, dest: string, opts: CpOptions): Promise<void> {
  const names = await readdir(src) as string[];
  for (let i = 0; i < names.length; i++) {
    const name = names[i];
    const srcItem = join(src, name);
    const destItem = join(dest, name);
    const { destStat, skipped } = await checkPaths(srcItem, destItem, opts);
    if (!skipped) await getStatsForCopy(destStat ?? null, srcItem, destItem, opts);
  }
}

async function onLink(destStat: BigIntStats | null, src: string, dest: string, opts: CpOptions): Promise<void> {
  let resolvedSrc = await readlink(src) as string;
  if (!opts.verbatimSymlinks && !isAbsolute(resolvedSrc)) {
    resolvedSrc = resolve(dirname(src), resolvedSrc);
  }
  let srcIsDir = false;
  try {
    srcIsDir = (await stat(src) as FileStats).isDirectory();
  } catch {
    srcIsDir = false;
  }
  const symlinkType: 'dir' | 'file' = srcIsDir ? 'dir' : 'file';
  if (!destStat) {
    return symlink(resolvedSrc, dest, symlinkType);
  }
  let resolvedDest: string;
  try {
    resolvedDest = await readlink(dest) as string;
  } catch (err) {
    const code = (err as CodedError).code;
    if (code === 'EINVAL' || code === 'UNKNOWN') {
      return symlink(resolvedSrc, dest, symlinkType);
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
  const srcStat = await stat(src) as FileStats;
  if (srcStat.isDirectory() && isSrcSubdir(resolvedDest, resolvedSrc)) {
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

async function copyLink(resolvedSrc: string, dest: string, symlinkType: 'dir' | 'file'): Promise<void> {
  await unlink(dest);
  return symlink(resolvedSrc, dest, symlinkType);
}

const mod = { areIdentical, cpFn, isSrcSubdir, errorForSpecialFile };
export default mod;
export { mod as 'module.exports' };
