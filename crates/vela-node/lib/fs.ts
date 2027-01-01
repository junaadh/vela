// Copyright Joyent, Inc. and other Node contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.
// Ported from Node.js v26.12.1, lib/fs.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports, and
// Vela's `internalBinding('fs')` (vela/fs_binding.ts), whose sync calls throw
// Node's UVException themselves (so `writeSync` passes no `ctx`). Node 26's VFS hooks
// (`vfsState.handlers`) are null until something is mounted. The binding has no native recursive readdir, so a recursive
// readdir walks directory by directory, as Node's does under the permission model. Its
// `rmSync` gives back what failed (-1: a directory without `recursive`; else an errno),
// and `rmSync` here throws what Node's C++ RmSync does. fs/promises, streams, watchers,
// glob, cp, Dir and blobs are required when first used, as Node requires them.

const {
  ArrayFromAsync,
  ArrayPrototypePush,
  BigIntPrototypeToString,
  FunctionPrototypeCall,
  MathMax,
  Number,
  ObjectDefineProperties,
  ObjectDefineProperty,
  Promise,
  PromisePrototypeThen,
  PromiseResolve,
  ReflectApply,
  SafeMap,
  SafeSet,
  StringPrototypeCharCodeAt,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  SymbolDispose,
  BigInt,
  Error,
} = primordials;

import type { VfsOptions } from 'node:internal/vfs/types';
import binding from 'vela:node/fs_binding';
import pathModule from 'node:path';
import { isArrayBufferView } from 'node:internal/util/types';

import { Buffer } from 'node:buffer';
import {
  AbortError,
  aggregateTwoErrors,
  codes,
  UVException,
  uvErrmapGet,
} from 'node:internal/errors';

import { toPathIfFileURL } from 'node:internal/url';
import type { URL } from 'node:internal/url';
import {
  customPromisifyArgs as kCustomPromisifyArgsSymbol,
  getLazy,
  kEmptyObject,
  loadFor,
  promisify,
  SideEffectFreeRegExpPrototypeExec,
  defineLazyProperties,
  isWindows,
  isMacOS,
} from 'node:internal/util';
import {
  constants as fsUtilsConstants,
  vfsState,
  collectRecursiveReaddirResult,
  recursiveReaddirContext,
  copyObject,
  Dirent,
  getDirents,
  getOptions,
  getValidatedFd,
  getValidatedPath,
  preprocessSymlinkDestination,
  Stats,
  getReadFileBuffer,
  getReadFileBufferByteLengthName,
  getStatFsFromBinding,
  getStatsFromBinding,
  realpathCacheKey,
  stringToFlags,
  stringToSymlinkType,
  toUnixTimestamp,
  validateBufferArray,
  validateCpOptions,
  validateOffsetLengthRead,
  validateOffsetLengthWrite,
  validatePath,
  validatePosition,
  validateReadFileBufferOptions,
  validateRmOptions,
  validateRmOptionsSync,
  validateRmdirOptions,
  validateStringAfterArrayBufferView,
  warnOnNonPortableTemplate,
} from 'node:internal/fs/utils';
import type {
  BaseOptions,
  BigIntStatsInstance,
  CpOptions,
  DirentName,
  Encoding,
  ErrnoException,
  OpenMode,
  PathLike,
  ReadFileBufferOptions,
  ReaddirResult,
  RmOptions,
  StatFs,
  StatsInstance,
  TimeLike,
  ValidatedPath,
} from 'node:internal/fs/utils';
import {
  CHAR_FORWARD_SLASH,
  CHAR_BACKWARD_SLASH,
} from 'node:internal/constants';
import {
  isInt32,
  parseFileMode,
  validateAbortSignal,
  validateBoolean,
  validateBuffer,
  validateEncoding,
  validateFunction,
  validateInteger,
  validateObject,
  validateOneOf,
  validateString,
  kValidateObjectAllowNullable,
} from 'node:internal/validators';
import { errno as osErrno } from 'vela:node/os';
import permission from 'node:internal/process/permission';
import type { AbortSignal } from 'node:internal/abort_controller';
import type { ReadFileContext as ReadFileContextClass } from 'node:internal/fs/read/context';

const {
  ERR_ACCESS_DENIED,
  ERR_FS_EISDIR,
  ERR_FS_FILE_TOO_LARGE,
  ERR_INVALID_ARG_VALUE,
} = codes;
const { custom: kCustomPromisifiedSymbol } = promisify;

const { constants } = binding;
const {
  S_IFIFO,
  S_IFLNK,
  S_IFMT,
  S_IFREG,
  S_IFSOCK,
  F_OK,
  O_WRONLY,
  O_SYMLINK,
} = constants;

const { EISDIR: kEISDIR } = osErrno();
// libuv's UV_UNKNOWN, the errno Node's RmSync gives an error it has no name for.
const kUV_UNKNOWN = -4094;

const {
  FSReqCallback,
  ReadFileJob,
  WriteFileJob,
} = binding;
const {
  kIoMaxLength,
  kReadFileBufferLength,
  kMaxUserId,
} = fsUtilsConstants;

/** A Stats of either kind, as the `bigint` option picks. */
type AnyStats = StatsInstance | BigIntStatsInstance;
/** What the binding gives for a stat: Node's `statValues` or `bigintStatValues`. */
type StatValues = Float64Array | BigInt64Array;

/** A callback given only the error, if any. */
type NoParamCallback = (err: ErrnoException | null) => void;
/**
 * A callback whose error may be any value: one a step threw, or two errors aggregated
 * (`aggregateTwoErrors`), or an AbortError.
 */
type AnyErrorCallback = (err: unknown) => void;
/** A callback given the error, or `null` and the value. */
type ValueCallback<T> = (err: ErrnoException | null, value?: T) => void;
type StatsCallback = (err: ErrnoException | null, stats?: AnyStats) => void;
type ReadFileCallback = (err: unknown, data?: string | Buffer) => void;
type ReadCallback = (err: ErrnoException | null, bytesRead: number, buffer: ArrayBufferView) => void;
type WriteCallback = (err: ErrnoException | null, written: number, buffer: ArrayBufferView | string) => void;
type VectorCallback = (err: ErrnoException | null, bytes: number, buffers: ArrayBufferView[]) => void;
type ReaddirEntries = (DirentName | Dirent)[];
/**
 * readdir's callback. Vela: declared as a method, so that a callback for the entries the
 * given options make (Buffers, for the `'buffer'` encoding) is a readdir callback too.
 */
interface ReaddirCallbacks {
  readdir(err: ErrnoException | null, files?: ReaddirEntries): void;
}
type ReaddirCallback = ReaddirCallbacks['readdir'];

/** The options of the stat-like calls that take only `bigint`. */
interface BigIntOptions {
  __proto__?: null;
  bigint?: boolean;
}

/** A file mode as fs takes one: a number, or an octal string. */
type Mode = number | string;

interface ReadFileOptions extends BaseOptions, ReadFileBufferOptions {
  flag?: OpenMode;
}

interface WriteFileOptions extends BaseOptions {
  mode?: Mode;
  flag?: OpenMode;
  flush?: boolean;
}

interface RmdirOptions {
  /** No longer taken: given at all, it throws. */
  recursive?: unknown;
  maxRetries?: number;
  retryDelay?: number;
}

interface MkdirOptions {
  recursive?: boolean;
  mode?: Mode;
}

interface ReaddirOptions extends BaseOptions {
  withFileTypes?: boolean;
  recursive?: boolean;
}

interface StatOptions extends BaseOptions {
  __proto__?: null;
  bigint?: boolean;
  throwIfNoEntry?: boolean;
}

interface ReadOptions {
  buffer?: ArrayBufferView;
  offset?: number;
  length?: number;
  position?: number | bigint | null;
}

interface WriteOptions {
  offset?: number;
  length?: number;
  position?: number | null;
}

// Vela: Node destructures `kEmptyObject` where no options were given; this is it, typed as
// the options it stands in for.
const kNoOptions: ReadOptions & WriteOptions = kEmptyObject;

interface RealpathOptions extends BaseOptions {
  [realpathCacheKey]?: Map<string, string>;
}

interface WatchOptions extends BaseOptions {
  persistent?: boolean;
  recursive?: boolean;
  throwIfNoEntry?: boolean;
  ignore?: unknown;
}

interface WatchFileOptions {
  bigint?: boolean;
  persistent?: boolean;
  interval?: number;
}

interface OpenAsBlobOptions {
  type?: string;
}

// The modules node:fs requires lazily, typed by the part of each it uses.

/** Node's `require('internal/fs/streams')`. */
interface InternalFsStreams {
  ReadStream: new (path: PathLike, options?: unknown) => object;
  WriteStream: new (path: PathLike, options?: unknown) => object;
}

/** Node's `require('internal/fs/watchers')`. */
interface InternalFsWatchers {
  readonly kFSWatchStart: unique symbol;
  readonly kFSStatWatcherStart: unique symbol;
  readonly kFSStatWatcherAddOrCleanRef: unique symbol;
  FSWatcher: new () => FSWatcher;
  StatWatcher: new (bigint?: boolean) => StatWatcher;
}

/** What fs.watch gives: an EventEmitter of changes. */
interface FSWatcher {
  addListener(event: string, listener: (...args: unknown[]) => void): this;
  on(event: 'change', listener: (eventType: string, fileName: string | null) => void): this;
  removeAllListeners(event?: string): this;
  once(event: string, listener: (...args: unknown[]) => void): this;
  close(): void;
  [key: symbol]: (...args: unknown[]) => void;
}

/** What fs.watchFile gives: an EventEmitter of stats. */
interface StatWatcher {
  addListener(event: string, listener: (...args: unknown[]) => void): this;
  removeListener(event: string, listener: (...args: unknown[]) => void): this;
  removeAllListeners(event: string): this;
  listenerCount(event: string): number;
  stop(): void;
  [key: symbol]: (...args: unknown[]) => void;
}

/** Node's `require('internal/fs/recursive_watch')`. */
interface InternalFsRecursiveWatch {
  FSWatcher: new (options: WatchOptions) => FSWatcher;
}

/** Node's `require('internal/fs/cp/cp')` and `require('internal/fs/cp/cp-sync')`. */
type CpFn = (src: ValidatedPath, dest: ValidatedPath, options: CpOptions, callback: NoParamCallback) => void;
type CpSyncFn = (src: ValidatedPath, dest: ValidatedPath, options: CpOptions) => void;

/** Node's `require('internal/fs/glob').Glob`. */
/** fs.glob's callback: the glob's rejection is whatever it threw. */
type GlobCallback = (err: unknown, matches?: unknown[]) => void;

/** fs.glob's options (internal/fs/glob checks them). */
interface GlobOptions {
  cwd?: string | URL;
  exclude?: unknown;
  withFileTypes?: boolean;
}

type GlobConstructor = new (pattern: string | string[], options?: GlobOptions) => {
  glob(): AsyncIterable<unknown>;
  globSync(): unknown[];
};

/** Node's `require('internal/blob')`, the part fs uses. */
interface InternalBlob {
  createBlobFromFilePath(path: ValidatedPath, options: { type: string }): object;
}

let fs: typeof exported;

// Lazy loaded
let cpFn: CpFn | undefined;
let cpSyncFn: CpSyncFn | undefined;
let promises: unknown = null;
let ReadStream: InternalFsStreams['ReadStream'] | undefined;
let WriteStream: InternalFsStreams['WriteStream'] | undefined;
let rimraf: typeof import('node:internal/fs/rimraf').rimraf | undefined;
let kResistStopPropagation: typeof import('node:internal/event_target').kResistStopPropagation | undefined;
let ReadFileContext: typeof ReadFileContextClass | undefined;

// These have to be separate because of how graceful-fs happens to do it's
// monkeypatching.
let FileReadStream: InternalFsStreams['ReadStream'] | undefined;
let FileWriteStream: InternalFsStreams['WriteStream'] | undefined;
import { Utf8Stream } from 'node:internal/streams/fast-utf8-stream';

// Ensure that callbacks run in the global context. Only use this function
// for callbacks that are passed to the binding layer, callbacks that are
// invoked from JS already run in the proper scope.
function makeCallback<A extends unknown[]>(this: unknown, cb: ((...args: A) => unknown) | undefined):
  (...args: A) => void {
  validateFunction(cb, 'cb');

  return (...args: A) => ReflectApply(cb, this, args);
}

// Special case of `makeCallback()` that is specific to async `*stat()` calls as
// an optimization, since the data passed back to the callback needs to be
// transformed anyway.
function makeStatsCallback(cb: StatsCallback | undefined): (err: ErrnoException | null, stats?: StatValues) => void {
  validateFunction(cb, 'cb');

  return (err, stats) => {
    if (err) return cb(err);
    // Vela: Node's `stats === undefined && err === null`; `err` is null past the line above.
    if (stats === undefined) return cb(null, undefined);
    cb(err, getStatsFromBinding(stats));
  };
}

// Vela: Node's `isFd = isInt32`, as the type guard it is (an int32 is a number).
function isFd(path: unknown): path is number {
  return isInt32(path);
}

function isFileType(stats: StatValues, fileType: number): boolean {
  // Use stats array directly to avoid creating an fs.Stats instance just for
  // our internal use.
  let mode = stats[1];
  if (typeof mode === 'bigint')
    mode = Number(mode);
  return (mode & S_IFMT) === fileType;
}

/** Routes what a VFS handler promises to an error-first callback; false when it is not the VFS's. */
function vfsResult(promise: Promise<unknown> | undefined, callback: object | undefined): boolean {
  if (promise === undefined) return false;
  const done = callback as (err: unknown, result?: unknown) => void;
  PromisePrototypeThen(promise, (result: unknown) => done(null, result), done);
  return true;
}

function vfsVoid(promise: Promise<unknown> | undefined, callback: object | undefined): boolean {
  if (promise === undefined) return false;
  const done = callback as (err: unknown) => void;
  PromisePrototypeThen(promise, () => done(null), done);
  return true;
}

/**
 * Tests a user's permissions for the file or directory
 * specified by `path`.
 * @param {string | Buffer | URL} path
 * @param {number} [mode]
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function access(path: PathLike, mode: number | NoParamCallback | undefined, callback?: NoParamCallback): void {
  if (typeof mode === 'function') {
    callback = mode;
    mode = F_OK;
  }
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.access(path, mode), callback)) return;

  path = getValidatedPath(path);
  callback = makeCallback(callback);

  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.access(path, mode ?? F_OK, req);
}

/**
 * Synchronously tests a user's permissions for the file or
 * directory specified by `path`.
 * @param {string | Buffer | URL} path
 * @param {number} [mode]
 * @returns {void}
 */
function accessSync(path: PathLike, mode?: number): void {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.accessSync(path, mode);
    if (result !== undefined) return;
  }
  binding.access(getValidatedPath(path), mode ?? F_OK);
}

/**
 * Tests whether or not the given path exists.
 * @param {string | Buffer | URL} path
 * @param {(exists?: boolean) => any} callback
 * @returns {void}
 */
function exists(path: PathLike, callback: (exists: boolean) => void): void {
  validateFunction(callback, 'cb');
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.existsSync(path);
    if (result !== undefined) {
      process.nextTick(callback, result);
      return;
    }
  }

  function suppressedCallback(err: ErrnoException | null): void {
    callback(!err);
  }

  try {
    fs.access(path, F_OK, suppressedCallback);
  } catch {
    return callback(false);
  }
}

ObjectDefineProperty(exists, kCustomPromisifiedSymbol, {
  __proto__: null,
  value: function exists(path: PathLike): Promise<boolean> {
    return new Promise((resolve) => fs.exists(path, resolve));
  },
});

let showExistsDeprecation = true;
/**
 * Synchronously tests whether or not the given path exists.
 * @param {string | Buffer | URL} path
 * @returns {boolean}
 */
function existsSync(path: PathLike): boolean {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.existsSync(path);
    if (result !== undefined) return result;
  }
  try {
    path = getValidatedPath(path);
  } catch (err) {
    if (showExistsDeprecation && (err as ErrnoException | undefined)?.code === 'ERR_INVALID_ARG_TYPE') {
      process.emitWarning(
        'Passing invalid argument types to fs.existsSync is deprecated', 'DeprecationWarning', 'DEP0187',
      );
      showExistsDeprecation = false;
    }
    return false;
  }

  return binding.existsSync(path);
}

/** What readFile's steps run on: the request, or an object holding the context. */
interface WithReadFileContext {
  context: ReadFileContextClass;
}

function readFileAfterOpen(this: WithReadFileContext, err: ErrnoException | null, fd: number): void {
  const context = this.context;

  if (err) {
    context.callback(err);
    return;
  }

  context.fd = fd;

  const req = new FSReqCallback<StatValues, ReadFileContextClass>();
  req.oncomplete = readFileAfterStat;
  req.context = context;
  binding.fstat(fd, false, req);
}

function readFileAfterStat(this: WithReadFileContext, err: ErrnoException | null, stats: StatValues): void {
  const context = this.context;

  if (err)
    return context.close(err);

  // TODO(BridgeAR): Check if allocating a smaller chunk is better performance
  // wise, similar to the promise based version (less peak memory and chunked
  // stringify operations vs multiple C++/JS boundary crossings).
  const size = context.size = isFileType(stats, S_IFREG) ? Number(stats[8]) : 0;

  if (size > kIoMaxLength) {
    err = new ERR_FS_FILE_TOO_LARGE(size);
    return context.close(err);
  }

  try {
    context.prepare();
  } catch (err) {
    return context.close(err);
  }
  context.read();
}

function checkAborted(signal: AbortSignal | undefined, callback: (err: ErrnoException) => void): boolean {
  if (signal?.aborted) {
    callback(new AbortError(undefined, { cause: signal.reason }));
    return true;
  }
  return false;
}

function bindSignalToReq<T>(req: InstanceType<typeof FSReqCallback<T>>, signal: AbortSignal | undefined,
                            callback: (err: ErrnoException | null, result?: T) => void): void {
  if (!signal) {
    req.oncomplete = callback;
    return;
  }
  let aborted = false;
  const onAbort = () => {
    aborted = true;
    // Vela: a request on Vela's pool runs to its end; its result is dropped once aborted.
    callback(new AbortError(undefined, { cause: signal.reason }));
  };
  kResistStopPropagation ??= require('node:internal/event_target').kResistStopPropagation;
  signal.addEventListener('abort', onAbort, { __proto__: null, [kResistStopPropagation]: true });
  req.oncomplete = function(err, result) {
    signal.removeEventListener('abort', onAbort);
    if (aborted) return;
    callback(err, result);
  };
}

/**
 * Asynchronously reads the entire contents of a file.
 * @param {string | Buffer | URL | number} path
 * @param {{
 *   encoding?: string | null;
 *   flag?: string;
 *   signal?: AbortSignal;
 *   } | string} [options]
 * @param {(
 *   err?: Error,
 *   data?: string | Buffer
 *   ) => any} callback
 * @returns {void}
 */
function readFile(path: PathLike | number, options: ReadFileOptions | string | null | undefined | ReadFileCallback,
                  callback?: ReadFileCallback): void {
  callback ||= typeof options === 'function' ? options : undefined;
  validateFunction(callback, 'cb');
  const h = vfsState.handlers;
  if (h !== null) {
    const opts = typeof options === 'function' ? undefined : options;
    if (checkAborted((opts as { signal?: AbortSignal } | undefined)?.signal, callback)) return;
    if (vfsResult(h.readFile(path as PathLike, opts as VfsOptions), callback)) return;
  }


  options = getOptions<ReadFileOptions>(options, { flag: 'r' });
  validateReadFileBufferOptions(options);
  ReadFileContext ??= require('node:internal/fs/read/context').default;
  const context = new ReadFileContext(callback, options);
  context.isUserFd = isFd(path); // File descriptor ownership

  if (options.signal) {
    context.signal = options.signal;
  }
  if (typeof path === 'number' && context.isUserFd) {
    process.nextTick(function tick(context: ReadFileContextClass) {
      FunctionPrototypeCall(readFileAfterOpen, { context }, null, path);
    }, context);
    return;
  }

  if (checkAborted(options.signal, callback))
    return;

  const flagsNumber = stringToFlags(options.flag, 'options.flag');
  path = getValidatedPath(path);
  if (options.buffer === undefined) {
    // Open + fstat + read + close in one thread pool round trip for files of
    // up to one chunk; larger files come back as an open fd + size and take
    // the chunked reader below (readFileAfterOneShot). `true`: a handed-back
    // fd will be closed through fs.close(), so track it as unmanaged.
    const job = new ReadFileJob<ReadFileContextClass>(path, flagsNumber, kReadFileBufferLength, true);
    job.context = context;
    job.ondone = readFileAfterOneShot;
    const accessError = job.run(path);
    if (accessError !== undefined) {
      // Not scheduled: report it the way the request-based open() did.
      callback(accessError);
    }
    return;
  }
  const req = new FSReqCallback<number, ReadFileContextClass>();
  req.context = context;
  req.oncomplete = readFileAfterOpen;
  binding.open(path, flagsNumber, 0o666, req);
}

function readFileAfterOneShot(this: WithReadFileContext, err: ErrnoException | null, buffer: Buffer, fd: number,
                              size: number, closeErr?: ErrnoException): void {
  const context = this.context;
  if (err) {
    context.callback(err);
    return;
  }
  if (fd !== -1) {
    // (context.read() below performs the abort check for this case.)
    // Larger than one chunk: continue exactly like after open + fstat.
    context.fd = fd;
    context.size = size;
    if (size > kIoMaxLength) {
      return context.close(new ERR_FS_FILE_TOO_LARGE(size));
    }
    try {
      context.prepare();
    } catch (err) {
      return context.close(err);
    }
    context.read();
    return;
  }
  if (closeErr) {
    context.callback(closeErr);
    return;
  }
  if (context.signal?.aborted) {
    // An abort that arrived while the read was in flight wins, as it did when
    // it was noticed between the open/fstat/read steps.
    context.callback(new AbortError(undefined, { cause: context.signal.reason }));
    return;
  }
  let result: Buffer | string = buffer;
  if (context.encoding) {
    try {
      result = buffer.toString(context.encoding);
    } catch (err) {
      context.callback(err);
      return;
    }
  }
  context.callback(null, result);
}

function tryStatSync(fd: number, isUserFd: boolean): StatValues {
  const stats = binding.fstat(fd, false, undefined, true /* shouldNotThrow */);
  if (stats === undefined && !isUserFd) {
    fs.closeSync(fd);
  }
  return stats;
}

function tryCreateBuffer(size: number, fd: number, isUserFd: boolean): Buffer {
  let threw = true;
  let buffer;
  try {
    if (size > kIoMaxLength) {
      throw new ERR_FS_FILE_TOO_LARGE(size);
    }
    buffer = Buffer.allocUnsafe(size);
    threw = false;
  } finally {
    if (threw && !isUserFd) fs.closeSync(fd);
  }
  return buffer;
}

function tryGetReadFileBuffer(options: ReadFileBufferOptions, size: number, fd: number,
                              isUserFd: boolean): Buffer | undefined {
  let threw = true;
  let buffer;
  try {
    buffer = getReadFileBuffer(options, size);
    threw = false;
  } finally {
    if (threw && !isUserFd) fs.closeSync(fd);
  }
  return buffer;
}

function tryReadSync(fd: number, isUserFd: boolean, buffer: ArrayBufferView, pos: number, len: number): number {
  let threw = true;
  let bytesRead;
  try {
    bytesRead = fs.readSync(fd, buffer, pos, len);
    threw = false;
  } finally {
    if (threw && !isUserFd) fs.closeSync(fd);
  }
  return bytesRead;
}

function tryReadSyncWithUserBuffer(fd: number, isUserFd: boolean, buffer: Buffer, byteLengthName: string): number {
  let pos = 0;
  let bytesRead = 0;

  while (pos < buffer.byteLength) {
    bytesRead = tryReadSync(fd, isUserFd, buffer, pos, buffer.byteLength - pos);
    pos += bytesRead;

    if (bytesRead === 0) {
      return pos;
    }
  }

  const extraBuffer = tryCreateBuffer(1, fd, isUserFd);
  bytesRead = tryReadSync(fd, isUserFd, extraBuffer, 0, 1);

  if (bytesRead !== 0) {
    if (!isUserFd) {
      fs.closeSync(fd);
    }
    throw new ERR_INVALID_ARG_VALUE(
      byteLengthName,
      buffer.byteLength,
      'is too small to contain the entire file',
    );
  }

  return pos;
}

/**
 * Synchronously reads the entire contents of a file.
 * @param {string | Buffer | URL | number} path
 * @param {{
 *   encoding?: string | null;
 *   flag?: string;
 *   }} [options]
 * @returns {string | Buffer}
 */
function readFileSync(path: PathLike | number, options: 'utf8' | 'utf-8'): string;
function readFileSync(path: PathLike | number, options?: ReadFileOptions | string | null): string | Buffer;
function readFileSync(path: PathLike | number, options?: ReadFileOptions | string | null): string | Buffer {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.readFileSync(path as PathLike, options as VfsOptions);
    if (result !== undefined) return result as string | Buffer;
  }
  options = getOptions(options, { flag: 'r' });
  validateReadFileBufferOptions(options);
  const hasUserBuffer = options.buffer !== undefined;

  if ((options.encoding === 'utf8' || options.encoding === 'utf-8') &&
      !hasUserBuffer) {
    // Vela: `typeof` first, for the type checker; isInt32 is false for any non-number.
    if (typeof path === 'number' && isInt32(path)) {
      // V8 does not report -0 as an int32, so it would reach the binding as a
      // path instead of a file descriptor.
      path = Number(path) | 0;
    } else {
      path = getValidatedPath(path);
    }
    return binding.readFileUtf8(path, stringToFlags(options.flag));
  }

  const isUserFd = isFd(path); // File descriptor ownership
  // Vela: a path that is not a descriptor goes to openSync validated (as openSync would).
  const fd = typeof path === 'number' && isUserFd ? path : fs.openSync(getValidatedPath(path), options.flag, 0o666);

  const stats = tryStatSync(fd, isUserFd);
  const size = isFileType(stats, S_IFREG) ? Number(stats[8]) : 0;
  let pos = 0;
  let buffer: Buffer | undefined; // Single buffer with file data
  let buffers: Buffer[] = []; // List for when size is unknown

  if (hasUserBuffer) {
    buffer = tryGetReadFileBuffer(options, size, fd, isUserFd);
  } else if (size === 0) {
    buffers = [];
  } else {
    buffer = tryCreateBuffer(size, fd, isUserFd);
  }

  let bytesRead;

  if (hasUserBuffer && buffer !== undefined) {
    if (size !== 0) {
      do {
        bytesRead = tryReadSync(fd, isUserFd, buffer, pos, size - pos);
        pos += bytesRead;
      } while (bytesRead !== 0 && pos < size);
    } else {
      pos = tryReadSyncWithUserBuffer(
        fd,
        isUserFd,
        buffer,
        getReadFileBufferByteLengthName(options),
      );
    }
  } else if (size !== 0 && buffer !== undefined) {
    do {
      bytesRead = tryReadSync(fd, isUserFd, buffer, pos, size - pos);
      pos += bytesRead;
    } while (bytesRead !== 0 && pos < size);
  } else {
    do {
      // The kernel lies about many files.
      // Go ahead and try to read some bytes.
      buffer = Buffer.allocUnsafe(8192);
      bytesRead = tryReadSync(fd, isUserFd, buffer, 0, 8192);
      if (bytesRead !== 0) {
        ArrayPrototypePush(buffers, buffer.slice(0, bytesRead));
      }
      pos += bytesRead;
    } while (bytesRead !== 0);
  }

  if (!isUserFd)
    fs.closeSync(fd);

  let result: Buffer | string;
  if (hasUserBuffer && buffer !== undefined) {
    result = buffer.subarray(0, pos);
  } else if (size === 0 || buffer === undefined) {
    // Data was collected into the buffers list.
    result = Buffer.concat(buffers, pos);
  } else if (pos < size) {
    result = buffer.slice(0, pos);
  } else {
    result = buffer;
  }

  if (options.encoding) result = result.toString(options.encoding);
  return result;
}

function defaultCloseCallback(err: ErrnoException | null): void {
  if (err != null) throw err;
}

/**
 * Closes the file descriptor.
 * @param {number} fd
 * @param {(err?: Error) => any} [callback]
 * @returns {void}
 */
function close(fd: number, callback: NoParamCallback = defaultCloseCallback): void {
  if (callback !== defaultCloseCallback)
    callback = makeCallback(callback);
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.close(fd), callback)) return;


  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.close(fd, req);
}

/**
 * Synchronously closes the file descriptor.
 * @param {number} fd
 * @returns {void}
 */
function closeSync(fd: number): void {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.closeSync(fd);
    if (result !== undefined) return;
  }
  binding.close(fd);
}

/**
 * Asynchronously opens a file.
 * @param {string | Buffer | URL} path
 * @param {string | number} [flags]
 * @param {string | number} [mode]
 * @param {(
 *   err?: Error,
 *   fd?: number
 *   ) => any} callback
 * @returns {void}
 */
function open(path: PathLike, flags: OpenMode | ValueCallback<number>, mode?: Mode | null | ValueCallback<number>,
              callback?: ValueCallback<number>): void {
  if (arguments.length < 3) {
    callback = typeof flags === 'function' ? flags : undefined;
    flags = 'r';
    mode = 0o666;
  } else if (typeof mode === 'function') {
    callback = mode;
    mode = 0o666;
  } else {
    mode = parseFileMode(mode, 'mode', 0o666);
  }

  const flagsNumber = stringToFlags(flags);
  const h = vfsState.handlers;
  if (h !== null && vfsResult(h.open(path, flagsNumber, mode), callback)) return;


  path = getValidatedPath(path);
  callback = makeCallback(callback);

  const req = new FSReqCallback<number>();
  req.oncomplete = callback;

  binding.open(path, flagsNumber, mode, req);
}

/**
 * Synchronously opens a file.
 * @param {string | Buffer | URL} path
 * @param {string | number} [flags]
 * @param {string | number} [mode]
 * @returns {number}
 */
function openSync(path: PathLike, flags?: OpenMode, mode?: Mode | null): number {
  const numericFlags = stringToFlags(flags);
  const fileMode = parseFileMode(mode, 'mode', 0o666);
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.openSync(path, numericFlags, fileMode);
    if (result !== undefined) return result;
  }
  return binding.open(getValidatedPath(path), numericFlags, fileMode);
}

/**
 * @param {string | Buffer | URL } path
 * @param {{
 *   type?: string;
 *   }} [options]
 * @returns {Promise<Blob>}
 */
function openAsBlob(path: PathLike, options: OpenAsBlobOptions = kEmptyObject): Promise<object> {
  validateObject(options, 'options');
  const { type = '' } = options;
  validateString(type, 'options.type');
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.openAsBlob(path, options);
    if (result !== undefined) return PromiseResolve(result);
  }


  // The underlying implementation here returns the Blob synchronously for now.
  // To give ourselves flexibility to maybe return the Blob asynchronously,
  // this API returns a Promise.
  const validated = getValidatedPath(path);
  const { createBlobFromFilePath } = require('node:internal/blob') as InternalBlob;
  return PromiseResolve(createBlobFromFilePath(validated, { type }));
}

/**
 * @param {string | Buffer | URL} path
 * @param {{
 *   type?: string;
 *   }} [options]
 * @returns {Blob}
 */
function openAsBlobSync(path: PathLike, options: OpenAsBlobOptions = kEmptyObject): object {
  validateObject(options, 'options');
  const { type = '' } = options;
  validateString(type, 'options.type');
  const validated = getValidatedPath(path);
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.openAsBlobSync(validated, options);
    if (result !== undefined) return result as object;
  }


  const { createBlobFromFilePath } = require('node:internal/blob') as InternalBlob;
  return createBlobFromFilePath(validated, { type });
}

/**
 * Reads file from the specified `fd` (file descriptor).
 * @param {number} fd
 * @param {Buffer | TypedArray | DataView} buffer
 * @param {number | {
 *   offset?: number;
 *   length?: number;
 *   position?: number | bigint | null;
 *   }} [offsetOrOptions]
 * @param {number} length
 * @param {number | bigint | null} position
 * @param {(
 *   err?: Error,
 *   bytesRead?: number,
 *   buffer?: Buffer
 *   ) => any} callback
 * @returns {void}
 */
// Vela: what each argument holds depends on how many there are, so each is `unknown`
// until the validators below have checked it.
function read(fd: number, buffer?: unknown, offsetOrOptions?: unknown, length?: unknown, position?: unknown,
              callback?: unknown): void {
  fd = getValidatedFd(fd);
  let offset: unknown = offsetOrOptions;
  let params: ReadOptions | null | undefined = null;
  if (arguments.length <= 4) {
    if (arguments.length === 4) {
      // This is fs.read(fd, buffer, options, callback)
      validateObject(offsetOrOptions, 'options', kValidateObjectAllowNullable);
      callback = length;
      params = offsetOrOptions;
    } else if (arguments.length === 3) {
      // This is fs.read(fd, bufferOrParams, callback)
      if (!isArrayBufferView(buffer)) {
        // This is fs.read(fd, params, callback)
        // Vela: Node destructures `params` whatever it is; an object is what has `buffer`.
        params = typeof buffer === 'object' ? buffer : undefined;
        ({ buffer = Buffer.alloc(16384) } = params ?? kNoOptions);
      }
      callback = offsetOrOptions;
    } else {
      // This is fs.read(fd, callback)
      callback = buffer;
      buffer = Buffer.alloc(16384);
    }

    if (params !== undefined) {
      validateObject(params, 'options', kValidateObjectAllowNullable);
    }
    const view: ArrayBufferView | undefined = isArrayBufferView(buffer) ? buffer : undefined;
    ({
      offset = 0,
      length = (view?.byteLength ?? NaN) - Number(offset),
      position = null,
    } = params ?? kNoOptions);
  }

  validateBuffer(buffer);
  validateFunction(callback, 'cb');

  // Vela: the checked offset, in a variable of the type it now has.
  let off: number;
  if (offset == null) {
    off = 0;
  } else {
    validateInteger(offset, 'offset', 0);
    off = offset;
  }

  // Vela: Node's `length |= 0`, into a binding typed as the number it is.
  const len = Number(length) | 0;

  let pos: number | bigint;
  if (position == null) {
    pos = -1;
  } else {
    validatePosition(position, 'position', len);
    pos = position;
  }

  const view = buffer;
  const done = callback;
  if (len === 0) {
    return process.nextTick(function tick() {
      FunctionPrototypeCall(done, undefined, null, 0, view);
    });
  }

  if (buffer.byteLength === 0) {
    throw new ERR_INVALID_ARG_VALUE('buffer', buffer,
                                    'is empty and cannot be written');
  }

  validateOffsetLengthRead(off, len, buffer.byteLength);
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.read(fd, buffer as Buffer, off as number, len as number, pos as number | null);
    if (promise !== undefined) {
      const settle = callback as (err: unknown, count?: number, data?: unknown) => void;
      PromisePrototypeThen(promise, (count: number) => settle(null, count, buffer), settle);
      return;
    }
  }


  function wrapper(err: ErrnoException | null, bytesRead: number): void {
    // Retain a reference to buffer so that it can't be GC'ed too soon.
    FunctionPrototypeCall(done, undefined, err, bytesRead || 0, view);
  }

  const req = new FSReqCallback<number>();
  req.oncomplete = wrapper;

  binding.read(fd, buffer, off, len, pos, req);
}

ObjectDefineProperty(read, kCustomPromisifyArgsSymbol,
                     { __proto__: null, value: ['bytesRead', 'buffer'], enumerable: false });

/**
 * Synchronously reads the file from the
 * specified `fd` (file descriptor).
 * @param {number} fd
 * @param {Buffer | TypedArray | DataView} buffer
 * @param {number | {
 *   offset?: number;
 *   length?: number;
 *   position?: number | bigint | null;
 *   }} [offsetOrOptions]
 * @param {number} [length]
 * @param {number} [position]
 * @returns {number}
 */
function readSync(fd: number, buffer: ArrayBufferView, offsetOrOptions?: number | ReadOptions | null,
                  length?: number, position?: number | bigint | null): number {
  validateBuffer(buffer);

  let offset: unknown = offsetOrOptions;
  if (arguments.length <= 3 || typeof offsetOrOptions === 'object') {
    if (offsetOrOptions !== undefined) {
      validateObject(offsetOrOptions, 'options', kValidateObjectAllowNullable);
    }

    ({
      offset = 0,
      length = buffer.byteLength - Number(offset),
      position = null,
    } = typeof offsetOrOptions === 'object' && offsetOrOptions !== null ? offsetOrOptions : kNoOptions);
  }

  // Vela: the checked offset, in a variable of the type it now has.
  let off: number;
  if (offset === undefined) {
    off = 0;
  } else {
    validateInteger(offset, 'offset', 0);
    off = offset;
  }

  // Vela: Node's `length |= 0`.
  const len = Number(length) | 0;

  let pos: number | bigint;
  if (position == null) {
    pos = -1;
  } else {
    validatePosition(position, 'position', len);
    pos = position;
  }

  if (len === 0) {
    return 0;
  }

  if (buffer.byteLength === 0) {
    throw new ERR_INVALID_ARG_VALUE('buffer', buffer,
                                    'is empty and cannot be written');
  }

  validateOffsetLengthRead(off, len, buffer.byteLength);
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.readSync(fd, buffer as Buffer, off as number, len as number, pos as number | null);
    if (result !== undefined) return result;
  }


  return binding.read(fd, buffer, off, len, pos);
}

/**
 * Reads file from the specified `fd` (file descriptor)
 * and writes to an array of `ArrayBufferView`s.
 * @param {number} fd
 * @param {ArrayBufferView[]} buffers
 * @param {number | null} [position]
 * @param {(
 *   err?: Error,
 *   bytesRead?: number,
 *   buffers?: ArrayBufferView[]
 * ) => any} callback
 * @returns {void}
 */
function readv(fd: number, buffers: ArrayBufferView[], position: number | null | VectorCallback,
               callback?: VectorCallback): void {
  function wrapper(err: ErrnoException | null, read: number): void {
    done(err, read || 0, buffers);
  }

  fd = getValidatedFd(fd);
  validateBufferArray(buffers);
  callback ||= typeof position === 'function' ? position : undefined;
  validateFunction(callback, 'cb');
  const done = callback;

  if (typeof position !== 'number')
    position = null;
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.readv(fd, buffers as Uint8Array[], position as number | null);
    if (promise !== undefined) {
      const settle = callback as (err: unknown, count?: number, data?: unknown) => void;
      PromisePrototypeThen(promise, (count: number) => settle(null, count, buffers), settle);
      return;
    }
  }


  const req = new FSReqCallback<number>();
  req.oncomplete = wrapper;

  binding.readBuffers(fd, buffers, position, req);
}

ObjectDefineProperty(readv, kCustomPromisifyArgsSymbol,
                     { __proto__: null, value: ['bytesRead', 'buffers'], enumerable: false });

/**
 * Synchronously reads file from the
 * specified `fd` (file descriptor) and writes to an array
 * of `ArrayBufferView`s.
 * @param {number} fd
 * @param {ArrayBufferView[]} buffers
 * @param {number | null} [position]
 * @returns {number}
 */
function readvSync(fd: number, buffers: ArrayBufferView[], position?: number | null): number {
  validateBufferArray(buffers);

  if (typeof position !== 'number')
    position = null;
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.readvSync(fd, buffers as Uint8Array[], position as number | null);
    if (result !== undefined) return result;
  }


  return binding.readBuffers(fd, buffers, position);
}

/**
 * Writes `buffer` to the specified `fd` (file descriptor).
 * @param {number} fd
 * @param {Buffer | TypedArray | DataView | string} buffer
 * @param {number | object} [offsetOrOptions]
 * @param {number} [length]
 * @param {number | null} [position]
 * @param {(
 *   err?: Error,
 *   bytesWritten?: number,
 *   buffer?: Buffer | TypedArray | DataView
 * ) => any} callback
 * @returns {void}
 */
// Vela: as for `read`, each argument is `unknown` until it is known what it holds.
function write(fd: number, buffer: unknown, offsetOrOptions?: unknown, length?: unknown, position?: unknown,
               callback?: unknown): void {
  function wrapper(err: ErrnoException | null, written: number): void {
    // Retain a reference to buffer so that it can't be GC'ed too soon.
    FunctionPrototypeCall(done, undefined, err, written || 0, buffer);
  }
  let done: (...args: never[]) => unknown;

  fd = getValidatedFd(fd);
  let offset: unknown = offsetOrOptions;
  if (isArrayBufferView(buffer)) {
    callback ||= position || length || offset;
    validateFunction(callback, 'cb');
    done = callback;

    if (typeof offset === 'object') {
      // Vela: Node destructures `offsetOrOptions` (null too, as `kEmptyObject`); typed here.
      const options: WriteOptions = offset ?? kNoOptions;
      ({
        offset = 0,
        length = buffer.byteLength - Number(offset),
        position = null,
      } = options);
    }

    // Vela: the checked offset, length and position, in variables of the types they now have.
    let off: number;
    if (offset == null || typeof offset === 'function') {
      off = 0;
    } else {
      validateInteger(offset, 'offset', 0);
      off = offset;
    }
    const len = typeof length !== 'number' ? buffer.byteLength - off : length;
    const pos = typeof position !== 'number' ? null : position;
    validateOffsetLengthWrite(off, len, buffer.byteLength);
    const h = vfsState.handlers;
    if (h !== null) {
      const promise = h.write(fd, buffer as Buffer, off as number, len as number, pos as number | null);
      if (promise !== undefined) {
        PromisePrototypeThen(promise,
                             (count: number) => (done as (err: unknown, count: number, data: unknown) => void)(null, count, buffer), done as (err: unknown) => void);
        return;
      }
    }


    const req = new FSReqCallback<number>();
    req.oncomplete = wrapper;
    binding.writeBuffer(fd, buffer, off, len, pos, req);
    return;
  }

  validateStringAfterArrayBufferView(buffer, 'buffer');

  if (typeof position !== 'function') {
    if (typeof offset === 'function') {
      position = offset;
      offset = null;
    } else {
      position = length;
    }
    length = 'utf8';
  }

  const str = buffer;
  validateEncoding(str, length);
  callback = position;
  validateFunction(callback, 'cb');
  done = callback;

  const h = vfsState.handlers;
  if (h !== null) {
    const bufAsBuffer = Buffer.from(str, length as string);
    const promise = h.write(fd, bufAsBuffer as Buffer, 0 as number, bufAsBuffer.length, offset as number | null);
    if (promise !== undefined) {
      const settle = done as (err: unknown, count?: number, data?: unknown) => void;
      PromisePrototypeThen(promise, (count: number) => settle(null, count, buffer), settle);
      return;
    }
  }


  const req = new FSReqCallback<number>();
  req.oncomplete = wrapper;
  // Vela: what Node's C++ WriteString makes of them: a position only if a number, an
  // encoding only if a string (else UTF-8).
  binding.writeString(fd, str, typeof offset === 'number' ? offset : null,
                      typeof length === 'string' ? length : undefined, req);
}

ObjectDefineProperty(write, kCustomPromisifyArgsSymbol,
                     { __proto__: null, value: ['bytesWritten', 'buffer'], enumerable: false });

/**
 * Synchronously writes `buffer` to the
 * specified `fd` (file descriptor).
 * @param {number} fd
 * @param {Buffer | TypedArray | DataView | string} buffer
 * @param {{
 *   offset?: number;
 *   length?: number;
 *   position?: number | null;
 *   }} [offsetOrOptions]
 * @param {number} [length]
 * @param {number} [position]
 * @returns {number}
 */
function writeSync(fd: number, buffer: ArrayBufferView | string, offsetOrOptions?: number | WriteOptions | null,
                   length?: number | Encoding, position?: number | null): number {
  let result;

  let offset: unknown = offsetOrOptions;
  if (isArrayBufferView(buffer)) {
    if (typeof offset === 'object') {
      ({
        offset = 0,
        length = buffer.byteLength - Number(offset),
        position = null,
      } = typeof offsetOrOptions === 'object' && offsetOrOptions !== null ? offsetOrOptions : kNoOptions);
    }
    if (position === undefined)
      position = null;
    // Vela: the checked offset and length, in variables of the types they now have.
    let off: number;
    if (offset == null) {
      off = 0;
    } else {
      validateInteger(offset, 'offset', 0);
      off = offset;
    }
    const len = typeof length !== 'number' ? buffer.byteLength - off : length;
    validateOffsetLengthWrite(off, len, buffer.byteLength);
    const h = vfsState.handlers;
    if (h !== null) {
      const vfsResult = h.writeSync(fd, buffer as Buffer, off as number, len as number, position as number | null);
      if (vfsResult !== undefined) return vfsResult;
    }


    // Vela: the binding throws Node's UVException itself; there is no `ctx` to read.
    result = binding.writeBuffer(fd, buffer, off, len, position);
  } else {
    validateStringAfterArrayBufferView(buffer, 'buffer');
    validateEncoding(buffer, length);

    if (offset === undefined)
      offset = null;
    const h = vfsState.handlers;
    if (h !== null) {
      const bufAsBuffer = Buffer.from(buffer as string, length as string);
      const vfsResult = h.writeSync(fd, bufAsBuffer as Buffer, 0 as number, bufAsBuffer.length, offset as number | null);
      if (vfsResult !== undefined) return vfsResult;
    }


    // Vela: a position only if a number (as Node's C++ WriteString takes it).
    result = binding.writeString(fd, buffer, typeof offset === 'number' ? offset : null,
                                 typeof length === 'number' ? undefined : length);
  }
  return result;
}

/**
 * Writes an array of `ArrayBufferView`s to the
 * specified `fd` (file descriptor).
 * @param {number} fd
 * @param {ArrayBufferView[]} buffers
 * @param {number | null} [position]
 * @param {(
 *   err?: Error,
 *   bytesWritten?: number,
 *   buffers?: ArrayBufferView[]
 *   ) => any} callback
 * @returns {void}
 */
function writev(fd: number, buffers: ArrayBufferView[], position: number | null | VectorCallback,
                callback?: VectorCallback): void {
  function wrapper(err: ErrnoException | null, written: number): void {
    done(err, written || 0, buffers);
  }

  fd = getValidatedFd(fd);
  validateBufferArray(buffers);
  callback ||= typeof position === 'function' ? position : undefined;
  validateFunction(callback, 'cb');
  const done = callback;

  if (buffers.length === 0) {
    process.nextTick(callback, null, 0, buffers);
    return;
  }

  if (typeof position !== 'number')
    position = null;
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.writev(fd, buffers as Uint8Array[], position as number | null);
    if (promise !== undefined) {
      const settle = callback as (err: unknown, count?: number, data?: unknown) => void;
      PromisePrototypeThen(promise, (count: number) => settle(null, count, buffers), settle);
      return;
    }
  }


  const req = new FSReqCallback<number>();
  req.oncomplete = wrapper;

  binding.writeBuffers(fd, buffers, position, req);
}

ObjectDefineProperty(writev, kCustomPromisifyArgsSymbol, {
  __proto__: null,
  value: ['bytesWritten', 'buffer'],
  enumerable: false,
});

/**
 * Synchronously writes an array of `ArrayBufferView`s
 * to the specified `fd` (file descriptor).
 * @param {number} fd
 * @param {ArrayBufferView[]} buffers
 * @param {number | null} [position]
 * @returns {number}
 */
function writevSync(fd: number, buffers: ArrayBufferView[], position?: number | null): number {
  validateBufferArray(buffers);

  if (buffers.length === 0) {
    return 0;
  }

  if (typeof position !== 'number')
    position = null;
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.writevSync(fd, buffers as Uint8Array[], position as number | null);
    if (result !== undefined) return result;
  }


  return binding.writeBuffers(fd, buffers, position);
}

/**
 * Asynchronously renames file at `oldPath` to
 * the pathname provided as `newPath`.
 * @param {string | Buffer | URL} oldPath
 * @param {string | Buffer | URL} newPath
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function rename(oldPath: PathLike, newPath: PathLike, callback: NoParamCallback): void {
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.rename(oldPath, newPath), callback)) return;

  callback = makeCallback(callback);
  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.rename(
    getValidatedPath(oldPath, 'oldPath'),
    getValidatedPath(newPath, 'newPath'),
    req,
  );
}


/**
 * Synchronously renames file at `oldPath` to
 * the pathname provided as `newPath`.
 * @param {string | Buffer | URL} oldPath
 * @param {string | Buffer | URL} newPath
 * @returns {void}
 */
function renameSync(oldPath: PathLike, newPath: PathLike): void {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.renameSync(oldPath, newPath);
    if (result !== undefined) return;
  }
  binding.rename(
    getValidatedPath(oldPath, 'oldPath'),
    getValidatedPath(newPath, 'newPath'),
  );
}

/**
 * Truncates the file.
 * @param {string | Buffer | URL} path
 * @param {number} [len]
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function truncate(path: PathLike, len?: number | AnyErrorCallback, callback?: AnyErrorCallback): void {
  if (typeof len === 'function') {
    callback = len;
    len = 0;
  } else if (len === undefined) {
    len = 0;
  }

  validateInteger(len, 'len');
  len = MathMax(0, len);
  validateFunction(callback, 'cb');
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.truncate(path, len), callback)) return;
  const done = callback;
  const length = len;


  fs.open(path, 'r+', (er, fd) => {
    if (er || fd === undefined) return done(er);
    const req = new FSReqCallback<void>();
    req.oncomplete = function oncomplete(er) {
      fs.close(fd, (er2) => {
        done(aggregateTwoErrors(er2, er));
      });
    };
    binding.ftruncate(fd, length, req);
  });
}

/**
 * Synchronously truncates the file.
 * @param {string | Buffer | URL} path
 * @param {number} [len]
 * @returns {void}
 */
function truncateSync(path: PathLike, len?: number): void {
  if (len === undefined) {
    len = 0;
  }
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.truncateSync(path, len);
    if (result !== undefined) return;
  }


  // Allow error to be thrown, but still close fd.
  const fd = fs.openSync(path, 'r+');
  try {
    fs.ftruncateSync(fd, len);
  } finally {
    fs.closeSync(fd);
  }
}

/**
 * Truncates the file descriptor.
 * @param {number} fd
 * @param {number} [len]
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function ftruncate(fd: number, len: number | NoParamCallback = 0, callback?: NoParamCallback): void {
  if (typeof len === 'function') {
    callback = len;
    len = 0;
  }
  validateInteger(len, 'len');
  len = MathMax(0, len);
  callback = makeCallback(callback);
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.ftruncate(fd, len), callback)) return;


  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.ftruncate(fd, len, req);
}

/**
 * Synchronously truncates the file descriptor.
 * @param {number} fd
 * @param {number} [len]
 * @returns {void}
 */
function ftruncateSync(fd: number, len = 0): void {
  validateInteger(len, 'len');
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.ftruncateSync(fd, len < 0 ? 0 : len);
    if (result !== undefined) return;
  }


  binding.ftruncate(fd, len < 0 ? 0 : len);
}

const loadCp = loadFor(['cp', 'cpSync'], () => {
  const cp = require('node:internal/fs/cp/cp') as { cpFn: (...args: unknown[]) => Promise<void> };
  const { callbackify } = require('node:util');
  cpFn = callbackify(cp.cpFn);
  ({ cpSyncFn } = require('node:internal/fs/cp/cp-sync') as { cpSyncFn: CpSyncFn });
});
function lazyLoadCp(): void {
  if (cpFn === undefined) loadCp();
}

function lazyLoadRimraf(): void {
  if (rimraf === undefined)
    ({ rimraf } = require('node:internal/fs/rimraf'));
}

/**
 * Asynchronously removes a directory.
 * @param {string | Buffer | URL} path
 * @param {object} [options]
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function rmdir(path: PathLike, options: RmdirOptions | undefined | NoParamCallback, callback?: NoParamCallback): void {
  if (typeof options === 'function') {
    callback = options;
    options = undefined;
  }
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.rmdir(path), callback)) return;


  if (options?.recursive !== undefined) {
    // This API previously accepted a `recursive` option that was deprecated
    // and removed. However, in order to make the change more visible, we
    // opted to throw an error if recursive is specified rather than removing it
    // entirely.
    throw new ERR_INVALID_ARG_VALUE(
      'options.recursive',
      options.recursive,
      'is no longer supported',
    );
  }

  callback = makeCallback(callback);
  path = getValidatedPath(path);

  validateRmdirOptions(options);
  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.rmdir(path, req);
}

/**
 * Synchronously removes a directory.
 * @param {string | Buffer | URL} path
 * @param {object} [options]
 * @returns {void}
 */
function rmdirSync(path: PathLike, options?: RmdirOptions): void {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.rmdirSync(path);
    if (result !== undefined) return;
  }
  path = getValidatedPath(path);

  if (options?.recursive !== undefined) {
    throw new ERR_INVALID_ARG_VALUE(
      'options.recursive',
      options.recursive,
      'is no longer supported',
    );
  }

  validateRmdirOptions(options);
  binding.rmdir(path);
}

/**
 * Asynchronously removes files and
 * directories (modeled on the standard POSIX `rm` utility).
 * @param {string | Buffer | URL} path
 * @param {{
 *   force?: boolean;
 *   maxRetries?: number;
 *   recursive?: boolean;
 *   retryDelay?: number;
 *   }} [options]
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function rm(path: PathLike, options: Partial<RmOptions> | undefined | NoParamCallback, callback?: NoParamCallback): void {
  if (typeof options === 'function') {
    callback = options;
    options = undefined;
  }
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.rm(path, options), callback)) return;


  const validated = getValidatedPath(path);
  const done = callback;

  validateRmOptions(validated, options, false, (err, options) => {
    if (err || options === undefined) {
      return done?.(err || null);
    }
    lazyLoadRimraf();
    return rimraf?.(validated, options, (err) => done?.(err));
  });
}

/**
 * Synchronously removes files and
 * directories (modeled on the standard POSIX `rm` utility).
 * @param {string | Buffer | URL} path
 * @param {{
 *   force?: boolean;
 *   maxRetries?: number;
 *   recursive?: boolean;
 *   retryDelay?: number;
 *   }} [options]
 * @returns {void}
 */
function rmSync(path: PathLike, options?: Partial<RmOptions>): void {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.rmSync(path, options);
    if (result !== undefined) return;
  }
  const opts = validateRmOptionsSync(getValidatedPath(path), options, false);
  if (opts === false) return;
  removeSync(getValidatedPath(path), opts.maxRetries, opts.recursive, opts.retryDelay);
}

/** Vela: Node's C++ RmSync throws; the binding gives back what failed, thrown here as RmSync throws it. */
function removeSync(validated: string | Uint8Array, maxRetries: number, recursive: boolean, retryDelay: number): void {
  const result = binding.rmSync(validated, maxRetries, recursive, retryDelay);
  if (result === 0) return;
  const pathString = typeof validated === 'string' ? validated : Buffer.from(validated).toString();
  if (result === -1) {
    throw new ERR_FS_EISDIR({
      code: 'EISDIR',
      message: 'is a directory',
      path: pathString,
      syscall: 'rm',
      errno: kEISDIR,
    });
  }
  throw rmSyncError(result, pathString);
}

/** Node's C++ ErrnoException (src/api/exceptions.cc), as its RmSync throws one. */
function rmSyncError(errno: number, path: string): ErrnoException {
  let code: string;
  let message: string;
  let number = errno;
  const name = uvErrmapGet(-errno);
  switch (name?.[0]) {
    case 'EPERM': message = 'Operation not permitted:'; break;
    case 'ENOTEMPTY': message = 'Directory not empty:'; break;
    case 'ENOTDIR': message = 'Not a directory:'; break;
    case 'EACCES': message = 'Permission denied:'; break;
    default:
      message = `Unknown error: ${name?.[1] ?? 'unknown error'}`;
      number = kUV_UNKNOWN;
  }
  code = number === kUV_UNKNOWN ? 'UNKNOWN' : (name?.[0] ?? 'UNKNOWN');
  // eslint-disable-next-line no-restricted-syntax
  const err: ErrnoException = new Error(`${code}, ${message} '${path}'`);
  err.errno = number;
  err.code = code;
  err.path = path;
  err.syscall = 'rm';
  return err;
}

/**
 * Forces all currently queued I/O operations associated
 * with the file to the operating system's synchronized
 * I/O completion state.
 * @param {number} fd
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function fdatasync(fd: number, callback: NoParamCallback): void {
  callback = makeCallback(callback);
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.fdatasync(fd), callback)) return;

  if (permission.isEnabled()) {
    callback(new ERR_ACCESS_DENIED('fdatasync API is disabled when Permission Model is enabled.'));
    return;
  }

  const req = new FSReqCallback<void>();
  req.oncomplete = callback;

  binding.fdatasync(fd, req);
}

/**
 * Synchronously forces all currently queued I/O operations
 * associated with the file to the operating
 * system's synchronized I/O completion state.
 * @param {number} fd
 * @returns {void}
 */
function fdatasyncSync(fd: number): void {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.fdatasyncSync(fd);
    if (result !== undefined) return;
  }

  if (permission.isEnabled()) {
    throw new ERR_ACCESS_DENIED('fdatasync API is disabled when Permission Model is enabled.');
  }
  binding.fdatasync(fd);
}

/**
 * Requests for all data for the open file descriptor
 * to be flushed to the storage device.
 * @param {number} fd
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function fsync(fd: number, callback: NoParamCallback): void {
  callback = makeCallback(callback);
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.fsync(fd), callback)) return;

  if (permission.isEnabled()) {
    callback(new ERR_ACCESS_DENIED('fsync API is disabled when Permission Model is enabled.'));
    return;
  }

  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.fsync(fd, req);
}

/**
 * Synchronously requests for all data for the open
 * file descriptor to be flushed to the storage device.
 * @param {number} fd
 * @returns {void}
 */
function fsyncSync(fd: number): void {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.fsyncSync(fd);
    if (result !== undefined) return;
  }

  if (permission.isEnabled()) {
    throw new ERR_ACCESS_DENIED('fsync API is disabled when Permission Model is enabled.');
  }
  binding.fsync(fd);
}

/**
 * Asynchronously creates a directory.
 * @param {string | Buffer | URL} path
 * @param {{
 *   recursive?: boolean;
 *   mode?: string | number;
 *   } | number} [options]
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function mkdir(path: PathLike, options: MkdirOptions | Mode | null | undefined | ValueCallback<string | undefined>,
               callback?: ValueCallback<string | undefined>): void {
  if (typeof options === 'function') {
    callback = options;
    options = undefined;
  }
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.mkdir(path, options as VfsOptions);
    if (promise !== undefined) {
      PromisePrototypeThen(promise, (r: { result: unknown }) => (callback as (err: unknown, result?: unknown) => void)(null, r.result), callback as (err: unknown) => void);
      return;
    }
  }


  let mode = 0o777;
  let recursive = false;
  if (typeof options === 'number' || typeof options === 'string') {
    mode = parseFileMode(options, 'mode');
  } else if (options) {
    if (options.recursive !== undefined) {
      recursive = options.recursive;
      validateBoolean(recursive, 'options.recursive');
    }
    if (options.mode !== undefined) {
      mode = parseFileMode(options.mode, 'options.mode');
    }
  }
  callback = makeCallback(callback);

  const req = new FSReqCallback<string | undefined>();
  req.oncomplete = callback;
  binding.mkdir(
    getValidatedPath(path),
    mode,
    recursive,
    req,
  );
}

/**
 * Synchronously creates a directory.
 * @param {string | Buffer | URL} path
 * @param {{
 *   recursive?: boolean;
 *   mode?: string | number;
 *   } | number} [options]
 * @returns {string | void}
 */
function mkdirSync(path: PathLike, options?: MkdirOptions | Mode | null): string | undefined {
  const h = vfsState.handlers;
  if (h !== null) {
    const vfsResult = h.mkdirSync(path, options as VfsOptions);
    if (vfsResult !== undefined) return vfsResult.result;
  }
  let mode = 0o777;
  let recursive = false;
  if (typeof options === 'number' || typeof options === 'string') {
    mode = parseFileMode(options, 'mode');
  } else if (options) {
    if (options.recursive !== undefined) {
      recursive = options.recursive;
      validateBoolean(recursive, 'options.recursive');
    }
    if (options.mode !== undefined) {
      mode = parseFileMode(options.mode, 'options.mode');
    }
  }

  const result = binding.mkdir(
    getValidatedPath(path),
    mode,
    recursive,
  );

  if (recursive) {
    return result;
  }
}

/**
 * Reads the entire contents of the `basePath` directory. This function does
 * not validate `basePath` as a directory. It is passed directly to
 * `binding.readdirRecursive`, or to `binding.readdir` for each directory when
 * the permission model is enabled, since that checks every directory on the
 * main thread where the native walk can not.
 * @param {string | Buffer} basePath
 * @param {{ encoding: string, withFileTypes: boolean }} options
 * @param {(
 *   err?: Error,
 *   files?: string[] | Buffer[] | Dirent[]
 * ) => any} callback
 * @returns {void}
 */
// Vela: the binding has no `readdirRecursive`; this is the walk Node runs under the
// permission model (its readdirRecursiveWithPermissionModel), directory by directory.
function readdirRecursive(basePath: ValidatedPath, options: ReaddirOptions, callback: ReaddirCallback): void {
  const context = recursiveReaddirContext(basePath, !!options.withFileTypes, options.encoding);

  let i = 0;

  /**
   * Reads one directory from `context.dirs` and then moves on to the next
   * one, or calls back once none are left.
   * @param {string} path
   * @param {string} prefix path of this directory relative to `basePath`
   */
  function read(path: ValidatedPath, prefix: string): void {
    const req = new FSReqCallback<ReaddirResult>();
    req.oncomplete = (err, result) => {
      if (err) {
        callback(err);
        return;
      }

      try {
        collectRecursiveReaddirResult(path, prefix, result, context);
      } catch (err) {
        callback(err as ErrnoException);
        return;
      }

      if (i < context.dirs.length) {
        read(context.dirs[i], context.prefixes[i++]);
      } else {
        callback(null, context.results);
      }
    };

    binding.readdir(path, 'utf8', true, req);
  }

  read(context.dirs[i], context.prefixes[i++]);
}

/**
 * Synchronously reads the entire contents of the `basePath` directory, see
 * `readdirRecursive`.
 * @param {string | Buffer} basePath
 * @param {{ encoding: string, withFileTypes: boolean }} options
 * @returns {string[] | Buffer[] | Dirent[]}
 */
function readdirSyncRecursive(basePath: ValidatedPath, options: ReaddirOptions): ReaddirEntries {
  const context = recursiveReaddirContext(basePath, !!options.withFileTypes, options.encoding);
  for (let i = 0; i < context.dirs.length; i++) {
    const dir = context.dirs[i];
    const result = binding.readdir(dir, 'utf8', true);
    collectRecursiveReaddirResult(dir, context.prefixes[i], result, context);
  }
  return context.results;
}

/**
 * Reads the contents of a directory.
 * @param {string | Buffer | URL} path
 * @param {string | {
 *   encoding?: string;
 *   withFileTypes?: boolean;
 *   recursive?: boolean;
 *   }} [options]
 * @param {(
 *   err?: Error,
 *   files?: string[] | Buffer[] | Dirent[]
 * ) => any} callback
 * @returns {void}
 */
function readdir(path: PathLike, options: ReaddirOptions | string | null | undefined | ReaddirCallback,
                 callback?: ReaddirCallback): void {
  if (typeof options === 'function') {
    callback = options;
    options = undefined;
  }
  callback = makeCallback(callback);
  options = getOptions(options);
  path = getValidatedPath(path);
  if (options.recursive != null) {
    validateBoolean(options.recursive, 'options.recursive');
  }

  const h = vfsState.handlers;
  if (h !== null && vfsResult(h.readdir(path, options as VfsOptions), callback)) return;

  if (options.recursive) {
    readdirRecursive(path, options, callback);
    return;
  }

  const done = callback;
  const dir = path;
  // Vela: a request for each kind of result (names, or names and types), each typed.
  if (!options.withFileTypes) {
    const req = new FSReqCallback<DirentName[]>();
    req.oncomplete = callback;
    binding.readdir(
      path,
      options.encoding,
      false,
      req,
    );
  } else {
    const req = new FSReqCallback<ReaddirResult>();
    req.oncomplete = (err, result) => {
      if (err) {
        done(err);
        return;
      }
      getDirents(dir, result, done);
    };
    binding.readdir(
      path,
      options.encoding,
      true,
      req,
    );
  }
}

/**
 * Synchronously reads the contents of a directory.
 * @param {string | Buffer | URL} path
 * @param {string | {
 *   encoding?: string;
 *   withFileTypes?: boolean;
 *   recursive?: boolean;
 *   }} [options]
 * @returns {string | Buffer[] | Dirent[]}
 */
function readdirSync(path: PathLike, options: ReaddirOptions & {
  withFileTypes: true;
  encoding?: 'utf8' | 'utf-8';
}): Array<Dirent & { name: string }>;
function readdirSync(path: PathLike, options?: ReaddirOptions | string | null): ReaddirEntries;
function readdirSync(path: PathLike, options?: ReaddirOptions | string | null): ReaddirEntries {
  options = getOptions(options);
  path = getValidatedPath(path);
  if (options.recursive != null) {
    validateBoolean(options.recursive, 'options.recursive');
  }
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.readdirSync(path, options);
    if (result !== undefined) return result as ReaddirEntries;
  }


  if (options.recursive) {
    return readdirSyncRecursive(path, options);
  }

  if (options.withFileTypes) {
    return getDirents(path, binding.readdir(path, options.encoding, true));
  }
  return binding.readdir(path, options.encoding, false);
}

/**
 * Invokes the callback with the `fs.Stats`
 * for the file descriptor.
 * @param {number} fd
 * @param {{ bigint?: boolean, signal?: AbortSignal }} [options]
 * @param {(
 *   err?: Error,
 *   stats?: Stats
 *   ) => any} [callback]
 * @returns {void}
 */
function fstat(fd: number, options: StatOptions | null | StatsCallback = { __proto__: null, bigint: false },
               callback?: StatsCallback): void {
  if (typeof options === 'function') {
    callback = options;
    options = kEmptyObject;
  } else if (options === null || typeof options !== 'object') {
    options = kEmptyObject;
  }
  const h = vfsState.handlers;
  if (h !== null && vfsResult(h.fstat(fd, options), callback)) return;


  const done = makeStatsCallback(callback);

  if (options.signal !== undefined) validateAbortSignal(options.signal, 'options.signal');
  if (checkAborted(options.signal, done)) return;

  const req = new FSReqCallback<StatValues>(options.bigint);
  bindSignalToReq(req, options.signal, done);
  binding.fstat(fd, !!options.bigint, req);
}

/**
 * Retrieves the `fs.Stats` for the symbolic link
 * referred to by the `path`.
 * @param {string | Buffer | URL} path
 * @param {{ bigint?: boolean, signal?: AbortSignal }} [options]
 * @param {(
 *   err?: Error,
 *   stats?: Stats
 *   ) => any} callback
 * @returns {void}
 */
function lstat(path: PathLike, options: StatOptions | null | StatsCallback = { __proto__: null, bigint: false },
               callback?: StatsCallback): void {
  if (typeof options === 'function') {
    callback = options;
    options = kEmptyObject;
  } else if (options === null || typeof options !== 'object') {
    options = kEmptyObject;
  } else {
    options = getOptions(options, { bigint: false });
  }
  const h = vfsState.handlers;
  if (h !== null && vfsResult(h.lstat(path, options), callback)) return;


  const done = makeStatsCallback(callback);
  path = getValidatedPath(path);
  if (permission.isEnabled() && !permission.has('fs.read', path) &&
      !permission.isAuditMode()) {
    const resource = typeof path === 'string' ? path : Buffer.from(path).toString();
    done(new ERR_ACCESS_DENIED('Access to this API has been restricted', 'FileSystemRead', resource));
    return;
  }

  if (options.signal !== undefined) validateAbortSignal(options.signal, 'options.signal');
  if (checkAborted(options.signal, done)) return;

  const req = new FSReqCallback<StatValues>(options.bigint);
  bindSignalToReq(req, options.signal, done);
  binding.lstat(path, !!options.bigint, req);
}

/**
 * Asynchronously gets the stats of a file.
 * @param {string | Buffer | URL} path
 * @param {{ bigint?: boolean, signal?: AbortSignal }} [options]
 * @param {(
 *   err?: Error,
 *   stats?: Stats
 *   ) => any} callback
 * @returns {void}
 */
function stat(path: PathLike, options: StatOptions | null | StatsCallback = { __proto__: null, bigint: false, throwIfNoEntry: true },
              callback?: StatsCallback): void {
  if (typeof options === 'function') {
    callback = options;
    options = kEmptyObject;
  } else if (options === null || typeof options !== 'object') {
    options = kEmptyObject;
  } else {
    options = getOptions(options, { bigint: false });
  }
  const h = vfsState.handlers;
  if (h !== null && vfsResult(h.stat(path, options), callback)) return;


  const done = makeStatsCallback(callback);
  path = getValidatedPath(path);

  if (options.signal !== undefined) validateAbortSignal(options.signal, 'options.signal');
  if (checkAborted(options.signal, done)) return;

  const req = new FSReqCallback<StatValues>(options.bigint);
  bindSignalToReq(req, options.signal, done);
  binding.stat(path, !!options.bigint, req, options.throwIfNoEntry);
}

function statfs(path: PathLike, options: BigIntOptions | ValueCallback<StatFs> = { __proto__: null, bigint: false },
                callback?: ValueCallback<StatFs>): void {
  if (typeof options === 'function') {
    callback = options;
    options = kEmptyObject;
  }
  validateFunction(callback, 'cb');
  const h = vfsState.handlers;
  if (h !== null) {
    let result;
    try {
      result = h.statfsSync(path, options);
    } catch (err) {
      process.nextTick(callback, err);
      return;
    }
    if (result !== undefined) {
      process.nextTick(callback, null, result);
      return;
    }
  }
  const done = callback;


  path = getValidatedPath(path);
  const req = new FSReqCallback<StatValues>(options.bigint);
  req.oncomplete = (err, stats) => {
    if (err) {
      return done(err);
    }

    done(err, getStatFsFromBinding(stats));
  };
  binding.statfs(path, !!options.bigint, req);
}

/**
 * Synchronously retrieves the `fs.Stats` for
 * the file descriptor.
 * @param {number} fd
 * @param {{ bigint?: boolean; }} [options]
 * @returns {Stats | undefined}
 */
function fstatSync(fd: number, options: BigIntOptions = { __proto__: null, bigint: false }): AnyStats | undefined {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.fstatSync(fd);
    if (result !== undefined) return result;
  }
  const stats = binding.fstat(fd, !!options.bigint, undefined, false);
  if (stats === undefined) {
    return;
  }
  return getStatsFromBinding(stats);
}

/**
 * Synchronously retrieves the `fs.Stats` for
 * the symbolic link referred to by the `path`.
 * @param {string | Buffer | URL} path
 * @param {{
 *   bigint?: boolean;
 *   throwIfNoEntry?: boolean;
 *   }} [options]
 * @returns {Stats | undefined}
 */
function lstatSync(path: PathLike, options?: { bigint?: false; throwIfNoEntry?: true }): StatsInstance;
function lstatSync(path: PathLike, options: { bigint: true; throwIfNoEntry?: true }): BigIntStatsInstance;
function lstatSync(path: PathLike, options?: StatOptions): AnyStats | undefined;
function lstatSync(path: PathLike,
                   options: StatOptions = { __proto__: null, bigint: false, throwIfNoEntry: true }): AnyStats | undefined {
  const h = vfsState.handlers;
  if (h !== null) {
    try {
      const result = h.lstatSync(path, options);
      if (result !== undefined) return result;
    } catch (err) {
      if ((err as ErrnoException | undefined)?.code === 'ENOENT' && options?.throwIfNoEntry === false) return;
      throw err;
    }
  }
  path = getValidatedPath(path);
  if (permission.isEnabled() && !permission.has('fs.read', path) &&
      !permission.isAuditMode()) {
    const resource = typeof path === 'string' ? path : Buffer.from(path).toString();
    throw new ERR_ACCESS_DENIED('Access to this API has been restricted', 'FileSystemRead', resource);
  }
  const stats = binding.lstat(
    path,
    options.bigint,
    undefined,
    options.throwIfNoEntry,
  );

  if (stats === undefined) {
    return;
  }
  return getStatsFromBinding(stats);
}

/**
 * Synchronously retrieves the `fs.Stats`
 * for the `path`.
 * @param {string | Buffer | URL} path
 * @param {{
 *   bigint?: boolean;
 *   throwIfNoEntry?: boolean;
 *   }} [options]
 * @returns {Stats}
 */
function statSync(path: PathLike, options?: { bigint?: false; throwIfNoEntry?: true }): StatsInstance;
function statSync(path: PathLike, options: { bigint: true; throwIfNoEntry?: true }): BigIntStatsInstance;
function statSync(path: PathLike, options?: StatOptions): AnyStats | undefined;
function statSync(path: PathLike,
                  options: StatOptions = { __proto__: null, bigint: false, throwIfNoEntry: true }): AnyStats | undefined {
  const h = vfsState.handlers;
  if (h !== null) {
    try {
      const result = h.statSync(path, options);
      if (result !== undefined) return result as AnyStats | undefined;
    } catch (err) {
      if ((err as ErrnoException | undefined)?.code === 'ENOENT' && options?.throwIfNoEntry === false) return undefined;
      throw err;
    }
  }
  const stats = binding.stat(
    getValidatedPath(path),
    options.bigint,
    undefined,
    options.throwIfNoEntry,
  );
  if (stats === undefined) {
    return undefined;
  }
  return getStatsFromBinding(stats);
}

function statfsSync(path: PathLike, options: BigIntOptions = { __proto__: null, bigint: false }): StatFs {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.statfsSync(path, options);
    if (result !== undefined) return result as object as StatFs;
  }

  const stats = binding.statfs(getValidatedPath(path), !!options.bigint);
  return getStatFsFromBinding(stats);
}

/**
 * Reads the contents of a symbolic link
 * referred to by `path`.
 * @param {string | Buffer | URL} path
 * @param {{ encoding?: string; } | string} [options]
 * @param {(
 *   err?: Error,
 *   linkString?: string | Buffer
 *   ) => any} callback
 * @returns {void}
 */
function readlink(path: PathLike, options: BaseOptions | string | null | undefined | ValueCallback<string | Buffer>,
                  callback?: ValueCallback<string | Buffer>): void {
  if (typeof options === 'function') {
    callback = options;
    options = undefined;
  }
  const h = vfsState.handlers;
  if (h !== null && vfsResult(h.readlink(path, options as VfsOptions), callback)) return;


  callback = makeCallback(callback);
  options = getOptions(options);
  const req = new FSReqCallback<string | Buffer>();
  req.oncomplete = callback;
  binding.readlink(getValidatedPath(path), options.encoding, req);
}

/**
 * Synchronously reads the contents of a symbolic link
 * referred to by `path`.
 * @param {string | Buffer | URL} path
 * @param {{ encoding?: string; } | string} [options]
 * @returns {string | Buffer}
 */
function readlinkSync(path: PathLike, options?: BaseOptions | string | null): string | Buffer {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.readlinkSync(path, options as VfsOptions);
    if (result !== undefined) return result;
  }
  options = getOptions(options);
  return binding.readlink(getValidatedPath(path), options.encoding);
}

/** A symlink's type, as Windows needs it: `'dir'`, `'file'` or `'junction'`. */
type SymlinkType = 'dir' | 'file' | 'junction' | null | undefined;

/**
 * Creates the link called `path` pointing to `target`.
 * @param {string | Buffer | URL} target
 * @param {string | Buffer | URL} path
 * @param {string | null} [type]
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function symlink(target: PathLike, path: PathLike, type: SymlinkType | NoParamCallback,
                 callback?: NoParamCallback): void {
  if (callback === undefined) {
    callback = makeCallback(typeof type === 'function' ? type : undefined);
    type = undefined;
  } else {
    validateOneOf(type, 'type', ['dir', 'file', 'junction', null, undefined]);
  }
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.symlink(target, path, type as string), callback)) return;
  const done = callback;
  const linkType = typeof type === 'function' ? undefined : type;

  // Due to the nature of Node.js runtime, symlinks has different edge cases that can bypass
  // the permission model security guarantees. Thus, this API is disabled unless fs.read
  // and fs.write permission has been given.
  if (permission.isEnabled() && !permission.has('fs') &&
      !permission.isAuditMode()) {
    done(new ERR_ACCESS_DENIED('fs.symlink API requires full fs.read and fs.write permissions.'));
    return;
  }

  target = getValidatedPath(target, 'target');
  path = getValidatedPath(path);

  if (isWindows && linkType == null) {
    let absoluteTarget;
    try {
      // Symlinks targets can be relative to the newly created path.
      // Calculate absolute file name of the symlink target, and check
      // if it is a directory. Ignore resolve error to keep symlink
      // errors consistent between platforms if invalid path is
      // provided.
      absoluteTarget = pathModule.resolve(`${path}`, '..', `${target}`);
    } catch {
      // Continue regardless of error.
    }
    if (absoluteTarget !== undefined) {
      const linkTarget = target;
      const linkPath = path;
      stat(absoluteTarget, (err, stat) => {
        const resolvedType = !err && stat?.isDirectory() ? 'dir' : 'file';
        const resolvedFlags = stringToSymlinkType(resolvedType);
        const destination = preprocessSymlinkDestination(linkTarget,
                                                         resolvedType,
                                                         linkPath);

        const req = new FSReqCallback<void>();
        req.oncomplete = done;
        binding.symlink(
          destination,
          linkPath,
          resolvedFlags ?? 0,
          req,
        );
      });
      return;
    }
  }

  const destination = preprocessSymlinkDestination(target, linkType, path);

  const flags = stringToSymlinkType(linkType);
  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.symlink(destination, path, flags ?? 0, req);
}

/**
 * Synchronously creates the link called `path`
 * pointing to `target`.
 * @param {string | Buffer | URL} target
 * @param {string | Buffer | URL} path
 * @param {string | null} [type]
 * @returns {void}
 */
function symlinkSync(target: PathLike, path: PathLike, type?: SymlinkType): void {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.symlinkSync(target, path, type as string | number);
    if (result !== undefined) return;
  }
  validateOneOf(type, 'type', ['dir', 'file', 'junction', null, undefined]);
  if (isWindows && type == null) {
    const absoluteTarget = pathModule.resolve(`${path}`, '..', `${target}`);
    if (statSync(absoluteTarget, { throwIfNoEntry: false })?.isDirectory()) {
      type = 'dir';
    }
  }

  // Due to the nature of Node.js runtime, symlinks has different edge cases that can bypass
  // the permission model security guarantees. Thus, this API is disabled unless fs.read
  // and fs.write permission has been given.
  if (permission.isEnabled() && !permission.has('fs') &&
      !permission.isAuditMode()) {
    throw new ERR_ACCESS_DENIED('fs.symlink API requires full fs.read and fs.write permissions.');
  }

  target = getValidatedPath(target, 'target');
  path = getValidatedPath(path);

  binding.symlink(
    preprocessSymlinkDestination(target, type, path),
    path,
    stringToSymlinkType(type) ?? 0,
  );
}

/**
 * Creates a new link from the `existingPath`
 * to the `newPath`.
 * @param {string | Buffer | URL} existingPath
 * @param {string | Buffer | URL} newPath
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function link(existingPath: PathLike, newPath: PathLike, callback: NoParamCallback): void {
  callback = makeCallback(callback);
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.link(existingPath, newPath), callback)) return;


  existingPath = getValidatedPath(existingPath, 'existingPath');
  newPath = getValidatedPath(newPath, 'newPath');

  const req = new FSReqCallback<void>();
  req.oncomplete = callback;

  binding.link(existingPath, newPath, req);
}

/**
 * Synchronously creates a new link from the `existingPath`
 * to the `newPath`.
 * @param {string | Buffer | URL} existingPath
 * @param {string | Buffer | URL} newPath
 * @returns {void}
 */
function linkSync(existingPath: PathLike, newPath: PathLike): void {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.linkSync(existingPath, newPath);
    if (result !== undefined) return;
  }

  existingPath = getValidatedPath(existingPath, 'existingPath');
  newPath = getValidatedPath(newPath, 'newPath');

  binding.link(
    existingPath,
    newPath,
  );
}

/**
 * Asynchronously removes a file or symbolic link.
 * @param {string | Buffer | URL} path
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function unlink(path: PathLike, callback: NoParamCallback): void {
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.unlink(path), callback)) return;

  callback = makeCallback(callback);
  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.unlink(getValidatedPath(path), req);
}

/**
 * Synchronously removes a file or symbolic link.
 * @param {string | Buffer | URL} path
 * @returns {void}
 */
function unlinkSync(path: PathLike): void {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.unlinkSync(path);
    if (result !== undefined) return;
  }
  binding.unlink(getValidatedPath(path));
}

/**
 * Sets the permissions on the file.
 * @param {number} fd
 * @param {string | number} mode
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function fchmod(fd: number, mode: Mode, callback: NoParamCallback): void {
  mode = parseFileMode(mode, 'mode');
  callback = makeCallback(callback);
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.fchmod(fd, mode), callback)) return;

  if (permission.isEnabled()) {
    callback(new ERR_ACCESS_DENIED('fchmod API is disabled when Permission Model is enabled.'));
    return;
  }

  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.fchmod(fd, mode, req);
}

/**
 * Synchronously sets the permissions on the file.
 * @param {number} fd
 * @param {string | number} mode
 * @returns {void}
 */
function fchmodSync(fd: number, mode: Mode): void {
  mode = parseFileMode(mode, 'mode');
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.fchmodSync(fd, mode);
    if (result !== undefined) return;
  }

  if (permission.isEnabled()) {
    throw new ERR_ACCESS_DENIED('fchmod API is disabled when Permission Model is enabled.');
  }
  binding.fchmod(fd, mode);
}

/**
 * Changes the permissions on a symbolic link.
 * @param {string | Buffer | URL} path
 * @param {number} mode
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function lchmod(path: PathLike, mode: Mode, callback: AnyErrorCallback): void {
  validateFunction(callback, 'cb');
  const fileMode = parseFileMode(mode, 'mode');
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.lchmod(path, fileMode), callback)) return;


  fs.open(path, O_WRONLY | O_SYMLINK, (err, fd) => {
    if (err || fd === undefined) {
      callback(err);
      return;
    }
    // Prefer to return the chmod error, if one occurs,
    // but still try to close, and report closing errors if they occur.
    fs.fchmod(fd, fileMode, (err) => {
      fs.close(fd, (err2) => {
        callback(aggregateTwoErrors(err2, err));
      });
    });
  });
}

/**
 * Synchronously changes the permissions on a symbolic link.
 * @param {string | Buffer | URL} path
 * @param {number} mode
 * @returns {void}
 */
function lchmodSync(path: PathLike, mode: Mode): void {
  const fd = fs.openSync(path, O_WRONLY | O_SYMLINK);

  // Prefer to return the chmod error, if one occurs,
  // but still try to close, and report closing errors if they occur.
  try {
    fs.fchmodSync(fd, mode);
  } finally {
    fs.closeSync(fd);
  }
}

/**
 * Asynchronously changes the permissions of a file.
 * @param {string | Buffer | URL} path
 * @param {string | number} mode
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function chmod(path: PathLike, mode: Mode, callback: NoParamCallback): void {
  path = getValidatedPath(path);
  mode = parseFileMode(mode, 'mode');
  callback = makeCallback(callback);
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.chmod(path, mode), callback)) return;


  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.chmod(path, mode, req);
}

/**
 * Synchronously changes the permissions of a file.
 * @param {string | Buffer | URL} path
 * @param {string | number} mode
 * @returns {void}
 */
function chmodSync(path: PathLike, mode: Mode): void {
  path = getValidatedPath(path);
  mode = parseFileMode(mode, 'mode');
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.chmodSync(path, mode);
    if (result !== undefined) return;
  }


  binding.chmod(path, mode);
}

/**
 * Sets the owner of the symbolic link.
 * @param {string | Buffer | URL} path
 * @param {number} uid
 * @param {number} gid
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function lchown(path: PathLike, uid: number, gid: number, callback: NoParamCallback): void {
  callback = makeCallback(callback);
  path = getValidatedPath(path);
  validateInteger(uid, 'uid', -1, kMaxUserId);
  validateInteger(gid, 'gid', -1, kMaxUserId);
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.lchown(path, uid, gid), callback)) return;


  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.lchown(path, uid, gid, req);
}

/**
 * Synchronously sets the owner of the symbolic link.
 * @param {string | Buffer | URL} path
 * @param {number} uid
 * @param {number} gid
 * @returns {void}
 */
function lchownSync(path: PathLike, uid: number, gid: number): void {
  path = getValidatedPath(path);
  validateInteger(uid, 'uid', -1, kMaxUserId);
  validateInteger(gid, 'gid', -1, kMaxUserId);
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.lchownSync(path, uid, gid);
    if (result !== undefined) return;
  }


  binding.lchown(path, uid, gid);
}

/**
 * Sets the owner of the file.
 * @param {number} fd
 * @param {number} uid
 * @param {number} gid
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function fchown(fd: number, uid: number, gid: number, callback: NoParamCallback): void {
  validateInteger(uid, 'uid', -1, kMaxUserId);
  validateInteger(gid, 'gid', -1, kMaxUserId);
  callback = makeCallback(callback);
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.fchown(fd), callback)) return;

  if (permission.isEnabled()) {
    callback(new ERR_ACCESS_DENIED('fchown API is disabled when Permission Model is enabled.'));
    return;
  }

  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.fchown(fd, uid, gid, req);
}

/**
 * Synchronously sets the owner of the file.
 * @param {number} fd
 * @param {number} uid
 * @param {number} gid
 * @returns {void}
 */
function fchownSync(fd: number, uid: number, gid: number): void {
  validateInteger(uid, 'uid', -1, kMaxUserId);
  validateInteger(gid, 'gid', -1, kMaxUserId);
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.fchownSync(fd);
    if (result !== undefined) return;
  }

  if (permission.isEnabled()) {
    throw new ERR_ACCESS_DENIED('fchown API is disabled when Permission Model is enabled.');
  }
  binding.fchown(fd, uid, gid);
}

/**
 * Asynchronously changes the owner and group
 * of a file.
 * @param {string | Buffer | URL} path
 * @param {number} uid
 * @param {number} gid
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function chown(path: PathLike, uid: number, gid: number, callback: NoParamCallback): void {
  callback = makeCallback(callback);
  path = getValidatedPath(path);
  validateInteger(uid, 'uid', -1, kMaxUserId);
  validateInteger(gid, 'gid', -1, kMaxUserId);
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.chown(path, uid, gid), callback)) return;


  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.chown(path, uid, gid, req);
}

/**
 * Synchronously changes the owner and group
 * of a file.
 * @param {string | Buffer | URL} path
 * @param {number} uid
 * @param {number} gid
 * @returns {void}
 */
function chownSync(path: PathLike, uid: number, gid: number): void {
  path = getValidatedPath(path);
  validateInteger(uid, 'uid', -1, kMaxUserId);
  validateInteger(gid, 'gid', -1, kMaxUserId);
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.chownSync(path, uid, gid);
    if (result !== undefined) return;
  }


  binding.chown(path, uid, gid);
}

/**
 * Changes the file system timestamps of the object
 * referenced by `path`.
 * @param {string | Buffer | URL} path
 * @param {number | string | Date} atime
 * @param {number | string | Date} mtime
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function utimes(path: PathLike, atime: TimeLike, mtime: TimeLike, callback: NoParamCallback): void {
  callback = makeCallback(callback);
  path = getValidatedPath(path);
  atime = toUnixTimestamp(atime);
  mtime = toUnixTimestamp(mtime);
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.utimes(path, atime, mtime), callback)) return;


  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.utimes(path, atime, mtime, req);
}

/**
 * Synchronously changes the file system timestamps
 * of the object referenced by `path`.
 * @param {string | Buffer | URL} path
 * @param {number | string | Date} atime
 * @param {number | string | Date} mtime
 * @returns {void}
 */
function utimesSync(path: PathLike, atime: TimeLike, mtime: TimeLike): void {
  path = getValidatedPath(path);
  atime = toUnixTimestamp(atime);
  mtime = toUnixTimestamp(mtime);
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.utimesSync(path, atime, mtime);
    if (result !== undefined) return;
  }


  binding.utimes(path, atime, mtime);
}

/**
 * Changes the file system timestamps of the object
 * referenced by the supplied `fd` (file descriptor).
 * @param {number} fd
 * @param {number | string | Date} atime
 * @param {number | string | Date} mtime
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function futimes(fd: number, atime: TimeLike, mtime: TimeLike, callback: NoParamCallback): void {
  atime = toUnixTimestamp(atime, 'atime');
  mtime = toUnixTimestamp(mtime, 'mtime');
  callback = makeCallback(callback);
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.futimes(fd, atime, mtime), callback)) return;

  if (permission.isEnabled()) {
    callback(new ERR_ACCESS_DENIED('futimes API is disabled when Permission Model is enabled.'));
    return;
  }

  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.futimes(fd, atime, mtime, req);
}

/**
 * Synchronously changes the file system timestamps
 * of the object referenced by the
 * supplied `fd` (file descriptor).
 * @param {number} fd
 * @param {number | string | Date} atime
 * @param {number | string | Date} mtime
 * @returns {void}
 */
function futimesSync(fd: number, atime: TimeLike, mtime: TimeLike): void {
  atime = toUnixTimestamp(atime, 'atime');
  mtime = toUnixTimestamp(mtime, 'mtime');
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.futimesSync(fd, atime, mtime);
    if (result !== undefined) return;
  }

  if (permission.isEnabled()) {
    throw new ERR_ACCESS_DENIED('futimes API is disabled when Permission Model is enabled.');
  }
  binding.futimes(fd, atime, mtime);
}

/**
 * Changes the access and modification times of
 * a file in the same way as `fs.utimes()`.
 * @param {string | Buffer | URL} path
 * @param {number | string | Date} atime
 * @param {number | string | Date} mtime
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function lutimes(path: PathLike, atime: TimeLike, mtime: TimeLike, callback: NoParamCallback): void {
  callback = makeCallback(callback);
  path = getValidatedPath(path);
  atime = toUnixTimestamp(atime);
  mtime = toUnixTimestamp(mtime);
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.lutimes(path, atime, mtime), callback)) return;


  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.lutimes(path, atime, mtime, req);
}

/**
 * Synchronously changes the access and modification
 * times of a file in the same way as `fs.utimesSync()`.
 * @param {string | Buffer | URL} path
 * @param {number | string | Date} atime
 * @param {number | string | Date} mtime
 * @returns {void}
 */
function lutimesSync(path: PathLike, atime: TimeLike, mtime: TimeLike): void {
  path = getValidatedPath(path);
  atime = toUnixTimestamp(atime);
  mtime = toUnixTimestamp(mtime);
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.lutimesSync(path, atime, mtime);
    if (result !== undefined) return;
  }


  binding.lutimes(path, atime, mtime);
}

function writeAll(fd: number, isUserFd: boolean, buffer: ArrayBufferView, offset: number, length: number,
                  signal: AbortSignal | undefined, flush: boolean, callback: AnyErrorCallback): void {
  if (signal?.aborted) {
    const abortError = new AbortError(undefined, { cause: signal.reason });
    if (isUserFd) {
      callback(abortError);
    } else {
      fs.close(fd, (err) => {
        callback(aggregateTwoErrors(err, abortError));
      });
    }
    return;
  }
  // write(fd, buffer, offset, length, position, callback)
  fs.write(fd, buffer, offset, length, null, (writeErr: ErrnoException | null, written: number) => {
    if (writeErr) {
      if (isUserFd) {
        callback(writeErr);
      } else {
        fs.close(fd, (err) => {
          callback(aggregateTwoErrors(err, writeErr));
        });
      }
    } else if (written === length) {
      if (!flush) {
        if (isUserFd) {
          callback(null);
        } else {
          fs.close(fd, callback);
        }
      } else {
        fs.fsync(fd, (syncErr) => {
          if (syncErr) {
            if (isUserFd) {
              callback(syncErr);
            } else {
              fs.close(fd, (err) => {
                callback(aggregateTwoErrors(err, syncErr));
              });
            }
          } else if (isUserFd) {
            callback(null);
          } else {
            fs.close(fd, callback);
          }
        });
      }
    } else {
      offset += written;
      length -= written;
      writeAll(fd, isUserFd, buffer, offset, length, signal, flush, callback);
    }
  });
}

/**
 * Asynchronously writes data to the file.
 * @param {string | Buffer | URL | number} path
 * @param {string | Buffer | TypedArray | DataView} data
 * @param {{
 *   encoding?: string | null;
 *   mode?: number;
 *   flag?: string;
 *   signal?: AbortSignal;
 *   flush?: boolean;
 *   } | string} [options]
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function writeFile(path: PathLike | number, data: string | ArrayBufferView,
                   options: WriteFileOptions | string | null | undefined | AnyErrorCallback,
                   callback?: AnyErrorCallback): void {
  callback ||= typeof options === 'function' ? options : undefined;
  validateFunction(callback, 'cb');
  const done = callback;

  options = getOptions(typeof options === 'function' ? null : options, {
    encoding: 'utf8',
    mode: 0o666,
    flag: 'w',
    flush: false,
  });
  const flush = options.flush ?? false;
  validateBoolean(flush, 'options.flush');
  parseFileMode(options.mode, 'mode', 0o666);
  const h = vfsState.handlers;
  if (h !== null) {
    if (checkAborted(options.signal, callback)) return;
    if (vfsVoid(h.writeFile(path as PathLike, data as string | Uint8Array, options as VfsOptions), callback)) return;
  }


  const flag = options.flag || 'w';

  if (!isArrayBufferView(data)) {
    validateStringAfterArrayBufferView(data, 'data');
    data = Buffer.from(data, options.encoding || 'utf8');
  }

  if (isFd(path)) {
    const isUserFd = true;
    const signal = options.signal;
    writeAll(path, isUserFd, data, 0, data.byteLength, signal, flush, callback);
    return;
  }

  if (checkAborted(options.signal, callback))
    return;

  if (!flush) {
    // Open + write + close in one thread pool round trip.
    const signal = options.signal;
    path = getValidatedPath(path);
    const job = new WriteFileJob(path, stringToFlags(flag, 'options.flag'),
                                 parseFileMode(options.mode, 'mode', 0o666), data);
    job.ondone = signal == null ? callback : (err) => {
      // An abort that arrived while the write was in flight still wins.
      done(signal.aborted && !err ? new AbortError(undefined, { cause: signal.reason }) : err);
    };
    const accessError = job.run(path);
    if (accessError !== undefined) {
      callback(accessError);
    }
    return;
  }

  const bytes = data;
  const signal = options.signal;
  fs.open(path, flag, options.mode, (openErr, fd) => {
    if (openErr || fd === undefined) {
      done(openErr);
    } else {
      const isUserFd = false;
      writeAll(fd, isUserFd, bytes, 0, bytes.byteLength, signal, flush, done);
    }
  });
}

/**
 * Synchronously writes data to the file.
 * @param {string | Buffer | URL | number} path
 * @param {string | Buffer | TypedArray | DataView} data
 * @param {{
 *   encoding?: string | null;
 *   mode?: number;
 *   flag?: string;
 *   flush?: boolean;
 *   } | string} [options]
 * @returns {void}
 */
function writeFileSync(path: PathLike | number, data: string | ArrayBufferView,
                       options?: WriteFileOptions | string | null): void {
  options = getOptions(options, {
    encoding: 'utf8',
    mode: 0o666,
    flag: 'w',
    flush: false,
  });
  const flush = options.flush ?? false;
  validateBoolean(flush, 'options.flush');
  parseFileMode(options.mode, 'mode', 0o666);
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.writeFileSync(path as PathLike, data as string | Uint8Array, options as VfsOptions);
    if (result !== undefined) return;
  }


  const flag = options.flag || 'w';

  // C++ fast path for string data and UTF8 encoding
  if (typeof data === 'string' && (options.encoding === 'utf8' || options.encoding === 'utf-8')) {
    // Vela: `typeof` first, for the type checker; isInt32 is false for any non-number.
    if (typeof path === 'number' && isInt32(path)) {
      // V8 does not report -0 as an int32, so it would reach the binding as a
      // path instead of a file descriptor.
      path |= 0;
    } else {
      path = getValidatedPath(path);
    }

    return binding.writeFileUtf8(
      path,
      data,
      stringToFlags(flag),
      parseFileMode(options.mode, 'mode', 0o666),
    );
  }

  if (!isArrayBufferView(data)) {
    validateStringAfterArrayBufferView(data, 'data');
    data = Buffer.from(data, options.encoding || 'utf8');
  }

  const isUserFd = isFd(path); // File descriptor ownership
  // Vela: a path that is not a descriptor goes to openSync validated (as openSync would).
  const fd = typeof path === 'number' && isUserFd ? path : fs.openSync(getValidatedPath(path), flag, options.mode);

  let offset = 0;
  let length = data.byteLength;
  try {
    while (length > 0) {
      const written = fs.writeSync(fd, data, offset, length);
      offset += written;
      length -= written;
    }

    if (flush) {
      fs.fsyncSync(fd);
    }
  } finally {
    if (!isUserFd) fs.closeSync(fd);
  }
}

/**
 * Asynchronously appends data to a file.
 * @param {string | Buffer | URL | number} path
 * @param {string | Buffer} data
 * @param {{
 *   encoding?: string | null;
 *   mode?: number;
 *   flag?: string;
 *   flush?: boolean;
 *   } | string} [options]
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function appendFile(path: PathLike | number, data: string | ArrayBufferView,
                    options: WriteFileOptions | string | null | undefined | AnyErrorCallback,
                    callback?: AnyErrorCallback): void {
  callback ||= typeof options === 'function' ? options : undefined;
  validateFunction(callback, 'cb');

  options = getOptions(typeof options === 'function' ? null : options, {
    encoding: 'utf8', mode: 0o666, flag: 'a',
  });
  parseFileMode(options.mode, 'mode', 0o666);
  const h = vfsState.handlers;
  if (h !== null) {
    if (checkAborted(options.signal, callback)) return;
    if (vfsVoid(h.appendFile(path as PathLike, data as string | Uint8Array, options as VfsOptions), callback)) return;
  }


  // Don't make changes directly on options object
  options = copyObject(options);

  // Force append behavior when using a supplied file descriptor
  if (!options.flag || isFd(path))
    options.flag = 'a';

  fs.writeFile(path, data, options, callback);
}

/**
 * Synchronously appends data to a file.
 * @param {string | Buffer | URL | number} path
 * @param {string | Buffer} data
 * @param {{
 *   encoding?: string | null;
 *   mode?: number;
 *   flag?: string;
 *   } | string} [options]
 * @returns {void}
 */
function appendFileSync(path: PathLike | number, data: string | ArrayBufferView,
                        options?: WriteFileOptions | string | null): void {
  options = getOptions(options, { encoding: 'utf8', mode: 0o666, flag: 'a' });
  parseFileMode(options.mode, 'mode', 0o666);
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.appendFileSync(path as PathLike, data as string | Uint8Array, options as VfsOptions);
    if (result !== undefined) return;
  }


  // Don't make changes directly on options object
  options = copyObject(options);

  // Force append behavior when using a supplied file descriptor
  if (!options.flag || isFd(path))
    options.flag = 'a';

  fs.writeFileSync(path, data, options);
}

/**
 * Watches for the changes on `filename`.
 * @param {string | Buffer | URL} filename
 * @param {string | {
 *   persistent?: boolean;
 *   recursive?: boolean;
 *   encoding?: string;
 *   signal?: AbortSignal;
 *   throwIfNoEntry?: boolean;
 *   }} [options]
 * @param {(
 *   eventType?: string,
 *   filename?: string | Buffer
 *   ) => any} [listener]
 * @returns {watchers.FSWatcher}
 */
function watch(filename: PathLike, options?: WatchOptions | string | null | ((...args: unknown[]) => void),
               listener?: (...args: unknown[]) => void): FSWatcher {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.watch(filename, options as VfsOptions, listener);
    if (result !== undefined) return result as object as FSWatcher;
  }
  if (typeof options === 'function') {
    listener = options;
  }
  options = getOptions(options);

  // Don't make changes directly on options object
  options = copyObject(options);

  if (options.persistent === undefined) options.persistent = true;
  if (options.recursive === undefined) options.recursive = false;
  if (options.throwIfNoEntry === undefined) options.throwIfNoEntry = true;

  let watcher: FSWatcher;
  const watchers = require('node:internal/fs/watchers') as InternalFsWatchers;
  const path = getValidatedPath(filename);
  // TODO(anonrig): Remove non-native watcher when/if libuv supports recursive.
  // As of November 2022, libuv does not support recursive file watch on all platforms,
  // e.g. Linux due to the limitations of inotify.
  if (options.recursive && !isMacOS && !isWindows) {
    const nonNativeWatcher = require('node:internal/fs/recursive_watch') as InternalFsRecursiveWatch;
    watcher = new nonNativeWatcher.FSWatcher(options);
    watcher[watchers.kFSWatchStart](path);
  } else {
    watcher = new watchers.FSWatcher();
    watcher[watchers.kFSWatchStart](path,
                                    options.persistent,
                                    options.recursive,
                                    options.encoding,
                                    options.ignore,
                                    options.throwIfNoEntry);
  }

  if (listener) {
    watcher.addListener('change', listener);
  }
  const { signal } = options;
  if (signal) {
    if (signal.aborted) {
      process.nextTick(() => watcher.close());
    } else {
      const listener = () => watcher.close();
      kResistStopPropagation ??= require('node:internal/event_target').kResistStopPropagation;
      signal.addEventListener('abort', listener, { __proto__: null, [kResistStopPropagation]: true });
      watcher.once('close', () => {
        signal.removeEventListener('abort', listener);
      });
    }
  }

  return watcher;
}


const statWatchers: Map<string, StatWatcher> = new SafeMap();

/**
 * Watches for changes on `filename`.
 * @param {string | Buffer | URL} filename
 * @param {{
 *   bigint?: boolean;
 *   persistent?: boolean;
 *   interval?: number;
 *   }} [options]
 * @param {(
 *   current?: Stats,
 *   previous?: Stats
 *   ) => any} listener
 * @returns {watchers.StatWatcher}
 */
function watchFile(filename: PathLike, options: WatchFileOptions | null | ((...args: unknown[]) => void),
                   listener?: (...args: unknown[]) => void): StatWatcher {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.watchFile(filename, options as VfsOptions, listener);
    if (result !== undefined) return result as object as StatWatcher;
  }
  // Vela: `resolve` takes strings, as Node's does a path that came as one.
  const resolved = pathModule.resolve(getValidatedPath(filename) as string);
  let stat;

  if (options === null || typeof options !== 'object') {
    listener = options as typeof listener;
    options = null;
  }

  const filled = {
    // Poll interval in milliseconds. 5007 is what libev used to use. It's
    // a little on the slow side but let's stick with it for now to keep
    // behavioral changes to a minimum.
    interval: 5007,
    persistent: true,
    ...options,
  };

  validateFunction(listener, 'listener');

  stat = statWatchers.get(resolved);
  const watchers = require('node:internal/fs/watchers') as InternalFsWatchers;
  if (stat === undefined) {
    stat = new watchers.StatWatcher(filled.bigint);
    stat[watchers.kFSStatWatcherStart](resolved,
                                       filled.persistent, filled.interval);
    statWatchers.set(resolved, stat);
  } else {
    stat[watchers.kFSStatWatcherAddOrCleanRef]('add');
  }

  stat.addListener('change', listener);
  return stat;
}

/**
 * Stops watching for changes on `filename`.
 * @param {string | Buffer | URL} filename
 * @param {() => any} [listener]
 * @returns {void}
 */
function unwatchFile(filename: PathLike, listener?: (...args: unknown[]) => void): void {
  const h = vfsState.handlers;
  if (h !== null) {
    if (h.unwatchFile(filename, listener)) return;
  }
  const resolved = pathModule.resolve(`${getValidatedPath(filename)}`);
  const stat = statWatchers.get(resolved);

  if (stat === undefined) return;
  const watchers = require('node:internal/fs/watchers') as InternalFsWatchers;
  if (typeof listener === 'function') {
    const beforeListenerCount = stat.listenerCount('change');
    stat.removeListener('change', listener);
    if (stat.listenerCount('change') < beforeListenerCount)
      stat[watchers.kFSStatWatcherAddOrCleanRef]('clean');
  } else {
    stat.removeAllListeners('change');
    stat[watchers.kFSStatWatcherAddOrCleanRef]('cleanAll');
  }

  if (stat.listenerCount('change') === 0) {
    stat.stop();
    statWatchers.delete(resolved);
  }
}


let splitRoot: (str: string) => string;
let getRealpathRootLstatPath: (path: string) => string = (path) => path;
if (isWindows) {
  // Regex to find the device root on Windows (e.g. 'c:\\'), including trailing
  // slash.
  const splitRootRe = /^(?:[a-zA-Z]:|[\\/]{2}[^\\/]+[\\/][^\\/]+)?[\\/]*/;
  const namespacedDriveRootRe = /^\\\\\?\\([a-zA-Z]:\\)$/;
  splitRoot = function splitRoot(str) {
    return SideEffectFreeRegExpPrototypeExec(splitRootRe, str)?.[0] ?? '';
  };

  // The root probe is the only use of this path. Passing a namespaced drive
  // root to the binding would lose its trailing separator during resolution.
  getRealpathRootLstatPath = function getRealpathRootLstatPath(path) {
    const match = SideEffectFreeRegExpPrototypeExec(namespacedDriveRootRe, path);
    return match === null ? path : match[1];
  };
} else {
  splitRoot = function splitRoot(str) {
    for (let i = 0; i < str.length; ++i) {
      if (StringPrototypeCharCodeAt(str, i) !== CHAR_FORWARD_SLASH)
        return StringPrototypeSlice(str, 0, i);
    }
    return str;
  };

}

function encodeRealpathResult(result: string, options: BaseOptions | undefined): string | Buffer {
  if (!options || !options.encoding || options.encoding === 'utf8')
    return result;
  const asBuffer = Buffer.from(result);
  if (options.encoding === 'buffer') {
    return asBuffer;
  }
  return asBuffer.toString(options.encoding);
}

// Finds the next portion of a (partial) path, up to the next path delimiter
let nextPart: (p: string, i: number) => number;
if (isWindows) {
  nextPart = function nextPart(p, i) {
    for (; i < p.length; ++i) {
      const ch = StringPrototypeCharCodeAt(p, i);

      // Check for a separator character
      if (ch === CHAR_BACKWARD_SLASH || ch === CHAR_FORWARD_SLASH)
        return i;
    }
    return -1;
  };
} else {
  nextPart = function nextPart(p, i) {
    return StringPrototypeIndexOf(p, '/', i);
  };
}

/**
 * Returns the resolved pathname.
 * @param {string | Buffer | URL} p
 * @param {string | { encoding?: string | null; }} [options]
 * @returns {string | Buffer}
 */
function realpathSync(p: PathLike, options?: RealpathOptions | string | null): string | Buffer | undefined {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.realpathSync(p, options as VfsOptions);
    if (result !== undefined) return result as string | Buffer | undefined;
  }
  options = getOptions(options);
  p = toPathIfFileURL(p);
  if (typeof p !== 'string') {
    p = p + '';
  }
  validatePath(p);
  p = pathModule.resolve(p);

  // Check the resolved input path up front so that the lstat walk below cannot
  // be used to probe the existence of paths outside the granted set.
  if (permission.isEnabled() && !permission.has('fs.read', p) &&
      !permission.isAuditMode()) {
    throw new ERR_ACCESS_DENIED(
      'Access to this API has been restricted. Use --allow-fs-read to manage permissions.',
      'FileSystemRead',
      p,
    );
  }

  const cache = options[realpathCacheKey];
  const maybeCachedResult = cache?.get(p);
  if (maybeCachedResult) {
    return maybeCachedResult;
  }

  const seenLinks: Map<string, string> = new SafeMap();
  const knownHard: Set<string> = new SafeSet();
  const original = p;
  // Whether the symlink this walk resolved last pointed at a pipe or a
  // socket, which is where the walk stops. It cannot be read back from the
  // shared stat buffer, which holds the last stat made anywhere in the
  // process rather than the last one made here.
  let reachedPipeOrSocket = false;

  // Current character position in p
  let pos;
  // The partial path so far, including a trailing slash if any
  let current;
  // The partial path without a trailing slash (except when pointing at a root)
  let base;
  // The partial path scanned in the previous round, with slash
  let previous;

  // Skip over roots
  current = base = splitRoot(p);
  pos = current.length;

  // On windows, check that the root exists. On unix there is no need.
  if (isWindows) {
    const out = binding.lstat(
      getRealpathRootLstatPath(base), false, undefined, true /* throwIfNoEntry */);
    if (out === undefined) {
      return;
    }
    knownHard.add(base);
  }

  // Walk down the path, swapping out linked path parts for their real
  // values
  // NB: p.length changes.
  while (pos < p.length) {
    // find the next part
    const result = nextPart(p, pos);
    previous = current;
    if (result === -1) {
      const last = StringPrototypeSlice(p, pos);
      current += last;
      base = previous + last;
      pos = p.length;
    } else {
      current += StringPrototypeSlice(p, pos, result + 1);
      base = previous + StringPrototypeSlice(p, pos, result);
      pos = result + 1;
    }

    // Continue if not a symlink, break if a pipe/socket
    if (knownHard.has(base) || cache?.get(base) === base) {
      if (reachedPipeOrSocket) {
        break;
      }
      continue;
    }

    let resolvedLink;
    const maybeCachedResolved = cache?.get(base);
    if (maybeCachedResolved) {
      resolvedLink = maybeCachedResolved;
    } else {
      // Use stats array directly to avoid creating an fs.Stats instance just
      // for our internal use.

      const stats = binding.lstat(base, true, undefined, true /* throwIfNoEntry */);
      if (stats === undefined) {
        return;
      }

      if (!isFileType(stats, S_IFLNK)) {
        knownHard.add(base);
        cache?.set(base, base);
        continue;
      }

      // Read the link if it wasn't read before
      // dev/ino always return 0 on windows, so skip the check.
      let linkTarget = null;
      let id = '';
      if (!isWindows) {
        const dev = BigIntPrototypeToString(stats[0], 32);
        const ino = BigIntPrototypeToString(stats[7], 32);
        id = `${dev}:${ino}`;
        if (seenLinks.has(id)) {
          linkTarget = seenLinks.get(id) ?? null;
        }
      }
      if (linkTarget === null) {
        const targetStats = binding.stat(base, false, undefined, true);
        reachedPipeOrSocket = targetStats !== undefined && (isFileType(targetStats, S_IFIFO) ||
          isFileType(targetStats, S_IFSOCK));
        linkTarget = `${binding.readlink(base, undefined)}`;
      }
      resolvedLink = pathModule.resolve(previous, linkTarget);

      cache?.set(base, resolvedLink);
      if (!isWindows) seenLinks.set(id, linkTarget);
    }

    // Resolve the link, then start over
    p = pathModule.resolve(resolvedLink, StringPrototypeSlice(p, pos));

    // Skip over roots
    current = base = splitRoot(p);
    pos = current.length;

    // On windows, check that the root exists. On unix there is no need.
    if (isWindows && !knownHard.has(base)) {
      const out = binding.lstat(
        getRealpathRootLstatPath(base), false, undefined, true /* throwIfNoEntry */);
      if (out === undefined) {
        return;
      }
      knownHard.add(base);
    }
  }

  cache?.set(original, p);
  return encodeRealpathResult(p, options);
}

/**
 * Returns the resolved pathname.
 * @param {string | Buffer | URL} path
 * @param {string | { encoding?: string; }} [options]
 * @returns {string | Buffer}
 */
realpathSync.native = (path: PathLike, options?: BaseOptions | string | null): string | Buffer => {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.realpathSync(path, options as VfsOptions);
    if (result !== undefined) return result as string | Buffer;
  }
  options = getOptions(options);
  return binding.realpath(
    getValidatedPath(path),
    options.encoding,
  );
};

/**
 * Asynchronously computes the canonical pathname by
 * resolving `.`, `..` and symbolic links.
 * @param {string | Buffer | URL} p
 * @param {string | { encoding?: string; }} [options]
 * @param {(
 *   err?: Error,
 *   resolvedPath?: string | Buffer
 *   ) => any} callback
 * @returns {void}
 */
function realpath(p: PathLike, options: BaseOptions | string | null | undefined | ValueCallback<string | Buffer>,
                  callback?: ValueCallback<string | Buffer>): void {
  if (typeof options === 'function') {
    callback = options;
    options = undefined;
  } else {
    validateFunction(callback, 'cb');
  }
  const h = vfsState.handlers;
  if (h !== null && vfsResult(h.realpath(p, options as VfsOptions), callback)) return;
  validateFunction(callback, 'cb');
  const done = callback;


  const opts = getOptions(options);
  p = toPathIfFileURL(p);

  if (typeof p !== 'string') {
    p = p + '';
  }
  validatePath(p);
  let path = pathModule.resolve(p);

  const seenLinks: Map<string, string | Buffer | undefined> = new SafeMap();
  const knownHard: Set<string> = new SafeSet();
  // Whether the symlink this walk resolved last pointed at a pipe or a
  // socket, which is where the walk stops. It cannot be read back from the
  // shared stat buffer, which holds the last stat made anywhere in the
  // process rather than the last one made here.
  let reachedPipeOrSocket = false;

  // Current character position in p
  let pos: number;
  // The partial path so far, including a trailing slash if any
  let current: string;
  // The partial path without a trailing slash (except when pointing at a root)
  let base: string;
  // The partial path scanned in the previous round, with slash
  let previous: string;

  current = base = splitRoot(path);
  pos = current.length;

  // On windows, check that the root exists. On unix there is no need.
  if (isWindows && !knownHard.has(base)) {
    fs.lstat(getRealpathRootLstatPath(base), (err) => {
      if (err) return done(err);
      knownHard.add(base);
      LOOP();
    });
  } else {
    process.nextTick(LOOP);
  }

  // Walk down the path, swapping out linked path parts for their real
  // values
  function LOOP(): void {
    // Stop if scanned past end of path
    if (pos >= path.length) {
      return done(null, encodeRealpathResult(path, opts));
    }

    // find the next part
    const result = nextPart(path, pos);
    previous = current;
    if (result === -1) {
      const last = StringPrototypeSlice(path, pos);
      current += last;
      base = previous + last;
      pos = path.length;
    } else {
      current += StringPrototypeSlice(path, pos, result + 1);
      base = previous + StringPrototypeSlice(path, pos, result);
      pos = result + 1;
    }

    // Continue if not a symlink, break if a pipe/socket
    if (knownHard.has(base)) {
      if (reachedPipeOrSocket) {
        return done(null, encodeRealpathResult(path, opts));
      }
      return process.nextTick(LOOP);
    }

    return fs.lstat(base, { bigint: true }, gotStat);
  }

  function gotStat(err: ErrnoException | null, stats?: AnyStats): void {
    if (err || stats === undefined) return done(err);

    // If not a symlink, skip to the next path part
    if (!stats.isSymbolicLink()) {
      knownHard.add(base);
      return process.nextTick(LOOP);
    }

    // Stat & read the link if not read before.
    // Call `gotTarget()` as soon as the link target is known.
    // `dev`/`ino` always return 0 on windows, so skip the check.
    let id = '';
    if (!isWindows) {
      const dev = BigIntPrototypeToString(BigInt(stats.dev), 32);
      const ino = BigIntPrototypeToString(BigInt(stats.ino), 32);
      id = `${dev}:${ino}`;
      if (seenLinks.has(id)) {
        return gotTarget(null, seenLinks.get(id));
      }
    }
    fs.stat(base, (err, targetStats) => {
      if (err || targetStats === undefined) return done(err);

      reachedPipeOrSocket = targetStats.isFIFO() || targetStats.isSocket();

      fs.readlink(base, (err, target) => {
        if (!isWindows) seenLinks.set(id, target);
        gotTarget(err, target);
      });
    });
  }

  function gotTarget(err: ErrnoException | null, target?: string | Buffer): void {
    if (err) return done(err);

    gotResolvedLink(pathModule.resolve(previous, `${target}`));
  }

  function gotResolvedLink(resolvedLink: string): void {
    // Resolve the link, then start over
    path = pathModule.resolve(resolvedLink, StringPrototypeSlice(path, pos));
    current = base = splitRoot(path);
    pos = current.length;

    // On windows, check that the root exists. On unix there is no need.
    if (isWindows && !knownHard.has(base)) {
      fs.lstat(getRealpathRootLstatPath(base), (err) => {
        if (err) return done(err);
        knownHard.add(base);
        LOOP();
      });
    } else {
      process.nextTick(LOOP);
    }
  }
}

/**
 * Asynchronously computes the canonical pathname by
 * resolving `.`, `..` and symbolic links.
 * @param {string | Buffer | URL} path
 * @param {string | { encoding?: string; }} [options]
 * @param {(
 *   err?: Error,
 *   resolvedPath?: string | Buffer
 *   ) => any} callback
 * @returns {void}
 */
realpath.native = (path: PathLike, options: BaseOptions | string | null | undefined | ValueCallback<string | Buffer>,
                   callback?: ValueCallback<string | Buffer>): void => {
  callback = makeCallback(callback || (typeof options === 'function' ? options : undefined));
  const h = vfsState.handlers;
  if (h !== null && vfsResult(h.realpath(path, options as VfsOptions), callback)) return;
  options = getOptions(options);
  const validated = getValidatedPath(path);
  const req = new FSReqCallback<string | Buffer>();
  req.oncomplete = callback;
  binding.realpath(validated, options.encoding, req);
};

/**
 * Creates a unique temporary directory.
 * @param {string | Buffer | URL} prefix
 * @param {string | { encoding?: string; }} [options]
 * @param {(
 *   err?: Error,
 *   directory?: string
 *   ) => any} callback
 * @returns {void}
 */
function mkdtemp(prefix: PathLike, options: BaseOptions | string | null | undefined | ValueCallback<string | Buffer>,
                 callback?: ValueCallback<string | Buffer>): void {
  callback = makeCallback(typeof options === 'function' ? options : callback);
  const h = vfsState.handlers;
  if (h !== null && vfsResult(h.mkdtemp(prefix, (typeof options === 'function' ? undefined : options) as VfsOptions), callback)) return;


  options = getOptions(options);

  prefix = getValidatedPath(prefix, 'prefix');
  warnOnNonPortableTemplate(prefix);

  const req = new FSReqCallback<string | Buffer>();
  req.oncomplete = callback;
  binding.mkdtemp(prefix, options.encoding, req);
}

/**
 * Synchronously creates a unique temporary directory.
 * @param {string | Buffer | URL} prefix
 * @param {string | { encoding?: string; }} [options]
 * @returns {string}
 */
function mkdtempSync(prefix: PathLike, options?: BaseOptions | string | null): string | Buffer {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.mkdtempSync(prefix, options as VfsOptions);
    if (result !== undefined) return result;
  }

  options = getOptions(options);

  prefix = getValidatedPath(prefix, 'prefix');
  warnOnNonPortableTemplate(prefix);
  return binding.mkdtemp(prefix, options.encoding);
}

/** What mkdtempDisposableSync gives: the directory, and how to remove it. */
interface DisposableTempDir {
  path: string | Buffer;
  remove(): void;
  [SymbolDispose](): void;
}

/**
 * Synchronously creates a unique temporary directory.
 * The returned value is a disposable object which removes the
 * directory and its contents when disposed.
 * @param {string | Buffer | URL} prefix
 * @param {string | { encoding?: string; }} [options]
 * @returns {object} A disposable object with a "path" property.
 */
function mkdtempDisposableSync(prefix: PathLike, options?: BaseOptions | string | null): DisposableTempDir {
  options = getOptions(options);

  prefix = getValidatedPath(prefix, 'prefix');
  warnOnNonPortableTemplate(prefix);

  const path = binding.mkdtemp(prefix, options.encoding);
  // Stash the full path in case of process.chdir()
  const fullPath = pathModule.resolve(process.cwd(), `${path}`);

  const remove = () => {
    removeSync(fullPath, 0 /* maxRetries */, true /* recursive */, 100 /* retryDelay */);
  };
  return {
    path,
    remove,
    [SymbolDispose]() {
      remove();
    },
  };
}

/**
 * Asynchronously copies `src` to `dest`. By
 * default, `dest` is overwritten if it already exists.
 * @param {string | Buffer | URL} src
 * @param {string | Buffer | URL} dest
 * @param {number} [mode]
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function copyFile(src: PathLike, dest: PathLike, mode: number | NoParamCallback, callback?: NoParamCallback): void {
  if (typeof mode === 'function') {
    callback = mode;
    mode = 0;
  }
  const h = vfsState.handlers;
  if (h !== null && vfsVoid(h.copyFile(src, dest, mode), callback)) return;


  src = getValidatedPath(src, 'src');
  dest = getValidatedPath(dest, 'dest');
  callback = makeCallback(callback);

  const req = new FSReqCallback<void>();
  req.oncomplete = callback;
  binding.copyFile(src, dest, mode, req);
}

/**
 * Synchronously copies `src` to `dest`. By
 * default, `dest` is overwritten if it already exists.
 * @param {string | Buffer | URL} src
 * @param {string | Buffer | URL} dest
 * @param {number} [mode]
 * @returns {void}
 */
function copyFileSync(src: PathLike, dest: PathLike, mode?: number): void {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.copyFileSync(src, dest, mode);
    if (result !== undefined) return;
  }
  binding.copyFile(
    getValidatedPath(src, 'src'),
    getValidatedPath(dest, 'dest'),
    mode ?? 0,
  );
}

/**
 * Asynchronously copies `src` to `dest`. `src` can be a file, directory, or
 * symlink. The contents of directories will be copied recursively.
 * @param {string | URL} src
 * @param {string | URL} dest
 * @param {object} [options]
 * @param {(err?: Error) => any} callback
 * @returns {void}
 */
function cp(src: PathLike, dest: PathLike, options: Partial<CpOptions> | undefined | NoParamCallback,
            callback?: NoParamCallback): void {
  if (typeof options === 'function') {
    callback = options;
    options = undefined;
  }
  callback = makeCallback(callback);
  const opts = validateCpOptions(options);
  src = getValidatedPath(src, 'src');
  dest = getValidatedPath(dest, 'dest');
  lazyLoadCp();
  cpFn?.(src, dest, opts, callback);
}

/**
 * Synchronously copies `src` to `dest`. `src` can be a file, directory, or
 * symlink. The contents of directories will be copied recursively.
 * @param {string | URL} src
 * @param {string | URL} dest
 * @param {object} [options]
 * @returns {void}
 */
function cpSync(src: PathLike, dest: PathLike, options?: Partial<CpOptions>): void {
  const opts = validateCpOptions(options);
  src = getValidatedPath(src, 'src');
  dest = getValidatedPath(dest, 'dest');
  lazyLoadCp();
  cpSyncFn?.(src, dest, opts);
}

function lazyLoadStreams(): void {
  if (!ReadStream) {
    ({ ReadStream, WriteStream } = require('node:internal/fs/streams') as InternalFsStreams);
    FileReadStream = ReadStream;
    FileWriteStream = WriteStream;
  }
}

/**
 * Creates a readable stream with a default `highWaterMark`
 * of 64 KiB.
 * @param {string | Buffer | URL} path
 * @param {string | {
 *   flags?: string;
 *   encoding?: string;
 *   fd?: number | FileHandle;
 *   mode?: number;
 *   autoClose?: boolean;
 *   emitClose?: boolean;
 *   start: number;
 *   end?: number;
 *   highWaterMark?: number;
 *   fs?: object | null;
 *   signal?: AbortSignal | null;
 *   }} [options]
 * @returns {ReadStream}
 */
function createReadStream(path: PathLike, options?: unknown): object {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.createReadStream(path, options as VfsOptions);
    if (result !== undefined) return result;
  }
  lazyLoadStreams();
  const Stream = ReadStream as InternalFsStreams['ReadStream'];
  return new Stream(path, options);
}

/**
 * Creates a write stream.
 * @param {string | Buffer | URL} path
 * @param {string | {
 *   flags?: string;
 *   encoding?: string;
 *   fd?: number | FileHandle;
 *   mode?: number;
 *   autoClose?: boolean;
 *   emitClose?: boolean;
 *   start: number;
 *   fs?: object | null;
 *   signal?: AbortSignal | null;
 *   highWaterMark?: number;
 *   flush?: boolean;
 *   }} [options]
 * @returns {WriteStream}
 */
function createWriteStream(path: PathLike, options?: unknown): object {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.createWriteStream(path, options as VfsOptions);
    if (result !== undefined) return result;
  }
  lazyLoadStreams();
  const Stream = WriteStream as InternalFsStreams['WriteStream'];
  return new Stream(path, options);
}

// What builds a program finds its files by it, and the test and benchmark runners theirs.
const lazyGlob = getLazy(loadFor(
  ['glob', 'globSync', 'vela:build', 'vela:build_run', 'vela:build_workspace', 'node:test', 'node:bench'],
  () => (require('node:internal/fs/glob') as { Glob: GlobConstructor }).Glob,
));

function glob(pattern: string | string[], options: GlobOptions | GlobCallback | undefined,
              callback?: GlobCallback): void {
  if (typeof options === 'function') {
    callback = options;
    options = undefined;
  }
  const done = makeCallback(callback);

  const Glob = lazyGlob();
  const collect = async (): Promise<unknown[]> => {
    const out: unknown[] = [];
    for await (const entry of new Glob(pattern, options).glob()) {
      ArrayPrototypePush(out, entry);
    }
    return out;
  };
  PromisePrototypeThen<unknown[], void, void>(
    collect(),
    (res): void => { done(null, res); },
    done,
  );
}

function globSync(pattern: string | string[], options?: GlobOptions): unknown[] {
  const Glob = lazyGlob();
  return new Glob(pattern, options).globSync();
}

const fsModule = {
  appendFile,
  appendFileSync,
  access,
  accessSync,
  chown,
  chownSync,
  chmod,
  chmodSync,
  close,
  closeSync,
  copyFile,
  copyFileSync,
  cp,
  cpSync,
  createReadStream,
  createWriteStream,
  exists,
  existsSync,
  fchown,
  fchownSync,
  fchmod,
  fchmodSync,
  fdatasync,
  fdatasyncSync,
  fstat,
  fstatSync,
  fsync,
  fsyncSync,
  ftruncate,
  ftruncateSync,
  futimes,
  futimesSync,
  glob,
  globSync,
  lchown,
  lchownSync,
  lchmod: constants.O_SYMLINK !== undefined ? lchmod : undefined,
  lchmodSync: constants.O_SYMLINK !== undefined ? lchmodSync : undefined,
  link,
  linkSync,
  lstat,
  lstatSync,
  lutimes,
  lutimesSync,
  mkdir,
  mkdirSync,
  mkdtemp,
  mkdtempSync,
  mkdtempDisposableSync,
  open,
  openSync,
  openAsBlob,
  openAsBlobSync,
  readdir,
  readdirSync,
  read,
  readSync,
  readv,
  readvSync,
  readFile,
  readFileSync,
  readlink,
  readlinkSync,
  realpath,
  realpathSync,
  rename,
  renameSync,
  rm,
  rmSync,
  rmdir,
  rmdirSync,
  stat,
  statfs,
  statSync,
  statfsSync,
  symlink,
  symlinkSync,
  truncate,
  truncateSync,
  unwatchFile,
  unlink,
  unlinkSync,
  utimes,
  utimesSync,
  watch,
  watchFile,
  writeFile,
  writeFileSync,
  write,
  writeSync,
  writev,
  writevSync,
  Dirent,
  Stats,

  get ReadStream() {
    lazyLoadStreams();
    return ReadStream;
  },

  set ReadStream(val) {
    ReadStream = val;
  },

  get WriteStream() {
    lazyLoadStreams();
    return WriteStream;
  },

  set WriteStream(val) {
    WriteStream = val;
  },

  // Legacy names... these have to be separate because of how graceful-fs
  // (and possibly other) modules monkey patch the values.
  get FileReadStream() {
    lazyLoadStreams();
    return FileReadStream;
  },

  set FileReadStream(val) {
    FileReadStream = val;
  },

  get FileWriteStream() {
    lazyLoadStreams();
    return FileWriteStream;
  },

  set FileWriteStream(val) {
    FileWriteStream = val;
  },

  get Utf8Stream() {
    return Utf8Stream;
  },

  // For tests
  _toUnixTimestamp: toUnixTimestamp,
};

type FsPromisesExports = typeof import('node:internal/fs/promises').exports;

/** node:fs's `module.exports`: its functions, with `constants`, `promises` and Dir's members. */
type FsModule = typeof fsModule & {
  readonly constants: typeof constants;
  readonly promises: FsPromisesExports;
  Dir: unknown;
  opendir: unknown;
  opendirSync: unknown;
};

const exported: FsModule = fs = fsModule as FsModule;

defineLazyProperties(
  fs,
  () => require('node:internal/fs/dir') as object,
  ['Dir', 'opendir', 'opendirSync'],
);

ObjectDefineProperties(fs, {
  constants: {
    __proto__: null,
    configurable: false,
    enumerable: true,
    value: constants,
  },
  promises: {
    __proto__: null,
    configurable: true,
    enumerable: true,
    get() {
      promises ??= (require('node:internal/fs/promises') as typeof import('node:internal/fs/promises')).exports;
      return promises;
    },
  },
});

// Vela: Node's ES module facade for a built-in, written out: `module.exports` as the
// default and `"module.exports"` export, and each of its properties by name.
export default exported;
export { exported as 'module.exports' };
export {
  appendFile,
  appendFileSync,
  access,
  accessSync,
  chown,
  chownSync,
  chmod,
  chmodSync,
  close,
  closeSync,
  copyFile,
  copyFileSync,
  cp,
  cpSync,
  createReadStream,
  createWriteStream,
  exists,
  existsSync,
  fchown,
  fchownSync,
  fchmod,
  fchmodSync,
  fdatasync,
  fdatasyncSync,
  fstat,
  fstatSync,
  fsync,
  fsyncSync,
  ftruncate,
  ftruncateSync,
  futimes,
  futimesSync,
  glob,
  globSync,
  lchown,
  lchownSync,
  link,
  linkSync,
  lstat,
  lstatSync,
  lutimes,
  lutimesSync,
  mkdir,
  mkdirSync,
  mkdtemp,
  mkdtempSync,
  mkdtempDisposableSync,
  open,
  openSync,
  openAsBlob,
  openAsBlobSync,
  readdir,
  readdirSync,
  read,
  readSync,
  readv,
  readvSync,
  readFile,
  readFileSync,
  readlink,
  readlinkSync,
  realpath,
  realpathSync,
  rename,
  renameSync,
  rm,
  rmSync,
  rmdir,
  rmdirSync,
  stat,
  statfs,
  statSync,
  statfsSync,
  symlink,
  symlinkSync,
  truncate,
  truncateSync,
  unwatchFile,
  unlink,
  unlinkSync,
  utimes,
  utimesSync,
  watch,
  watchFile,
  writeFile,
  writeFileSync,
  write,
  writeSync,
  writev,
  writevSync,
  Dirent,
  Stats,
  constants,
};
// `lchmod`, `lchmodSync` and `promises` as module.exports has them.
const lchmodExport = exported.lchmod;
const lchmodSyncExport = exported.lchmodSync;
const promisesExport: FsPromisesExports = exported.promises;
export { Utf8Stream, lchmodExport as lchmod, lchmodSyncExport as lchmodSync, promisesExport as promises };
