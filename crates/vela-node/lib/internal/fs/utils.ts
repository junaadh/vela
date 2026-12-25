// Ported from Node.js v26.12.1, lib/internal/fs/utils.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and Vela's `internalBinding('fs')` (fs_binding.ts),
// whose calls throw Node's UVException themselves. Node 26's VFS hooks (`vfsState`,
// `setVfsHandlers`, for `--experimental-vfs`) are left out: Vela has no flags, so no
// handlers are ever set. Node's `getRecursiveDirents` (for the native recursive readdir,
// which Vela's binding does not have) is left out too.

import { Buffer } from 'node:buffer';
import {
  UVException,
  codes,
  hideStackFrames,
} from 'node:internal/errors';
import {
  isArrayBufferView,
  isBigInt64Array,
  isDate,
  isUint8Array,
} from 'node:internal/util/types';
import {
  deprecate,
  isWindows,
  kEmptyObject,
  once,
  setOwnProperty,
} from 'node:internal/util';
import { toPathIfFileURL } from 'node:internal/url';
import type { URL } from 'node:internal/url';
import {
  validateAbortSignal,
  validateBoolean,
  validateBuffer,
  validateFunction,
  validateInt32,
  validateInteger,
  validateObject,
  validateUint32,
} from 'node:internal/validators';
import pathModule from 'node:path';
import binding from 'vela:node/fs_binding';
import { errno as errnoConstants } from 'vela:node/os';
import type { AbortSignal } from 'node:internal/abort_controller';

const {
  ArrayIsArray,
  ArrayPrototypePush,
  BigInt,
  Date,
  DateNow,
  DatePrototypeGetTime,
  ErrorCaptureStackTrace,
  FunctionPrototypeCall,
  MathFloor,
  MathMin,
  MathRound,
  Number,
  NumberIsFinite,
  ObjectDefineProperties,
  ObjectIs,
  ObjectSetPrototypeOf,
  ReflectGet,
  ReflectOwnKeys,
  RegExpPrototypeSymbolReplace,
  StringPrototypeEndsWith,
  StringPrototypeIncludes,
  Symbol,
  TypedArrayPrototypeAt,
  TypedArrayPrototypeIncludes,
  globalThis,
} = primordials;

import type { VfsHandlers } from 'node:internal/vfs/setup';

const { isBuffer: BufferIsBuffer } = Buffer;
const {
  ERR_FS_EISDIR,
  ERR_INCOMPATIBLE_OPTION_PAIR,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_NO_TEMPORAL,
  ERR_OUT_OF_RANGE,
} = codes;
// A unique symbol keeps its type only in a binding that declares it.
const kType: unique symbol = Symbol('type') as typeof kType;
const kStats: unique symbol = Symbol('stats') as typeof kStats;
const kPartialAtimeNs: unique symbol = Symbol('partialAtimeNs') as typeof kPartialAtimeNs;
const kPartialMtimeNs: unique symbol = Symbol('partialMtimeNs') as typeof kPartialMtimeNs;
const kPartialCtimeNs: unique symbol = Symbol('partialCtimeNs') as typeof kPartialCtimeNs;
const kPartialBirthtimeNs: unique symbol = Symbol('kPartialBirthtimeNs') as typeof kPartialBirthtimeNs;
import assert from 'node:internal/assert';

const {
  F_OK = 0,
  W_OK = 0,
  R_OK = 0,
  X_OK = 0,
  COPYFILE_EXCL,
  COPYFILE_FICLONE,
  COPYFILE_FICLONE_FORCE,
  O_APPEND,
  O_CREAT,
  O_EXCL,
  O_RDONLY,
  O_RDWR,
  O_SYNC,
  O_TRUNC,
  O_WRONLY,
  S_IFBLK,
  S_IFCHR,
  S_IFDIR,
  S_IFIFO,
  S_IFLNK,
  S_IFMT,
  S_IFREG,
  S_IFSOCK,
  UV_FS_SYMLINK_DIR,
  UV_FS_SYMLINK_JUNCTION,
  UV_DIRENT_UNKNOWN,
  UV_DIRENT_FILE,
  UV_DIRENT_DIR,
  UV_DIRENT_LINK,
  UV_DIRENT_FIFO,
  UV_DIRENT_SOCKET,
  UV_DIRENT_CHAR,
  UV_DIRENT_BLOCK,
} = binding.constants;
const {
  EISDIR,
} = errnoConstants();

/** A path as fs's functions take it: a string, a Buffer (any Uint8Array) or a `file:` URL. */
export type PathLike = string | Uint8Array | URL;
/** A path once validated: what the binding takes. */
export type ValidatedPath = string | Uint8Array;
/** A name as the binding gives it: a string, or a Buffer for the `'buffer'` encoding. */
export type DirentName = string | Buffer;
/** An encoding as fs's options take it: node:buffer's, or `'buffer'` for Buffers. */
export type Encoding = string | null | undefined;

/** The options every fs function's `options` may carry, as `getOptions` reads them. */
export interface BaseOptions {
  encoding?: Encoding;
  signal?: AbortSignal;
}

/** A user's buffer for readFile: one, or a function that gives one for a file's size. */
export type ReadFileBufferOption = ArrayBufferView | ((size: number) => ArrayBufferView);

/** What `options.buffer` readers look at. */
export interface ReadFileBufferOptions {
  buffer?: ReadFileBufferOption;
}

/** fs.rm's options, once `validateRmOptions` has filled them in. */
export interface RmOptions {
  recursive: boolean;
  force: boolean;
  retryDelay: number;
  maxRetries: number;
}

/** fs.cp's options, once `validateCpOptions` has filled them in. */
export interface CpOptions {
  dereference: boolean;
  errorOnExist: boolean;
  filter: ((src: string, dest: string) => boolean | Promise<boolean>) | undefined;
  force: boolean;
  preserveTimestamps: boolean;
  recursive: boolean;
  verbatimSymlinks: boolean;
  mode?: number;
}

// The access modes can be any of F_OK, R_OK, W_OK or X_OK. Some might not be
// available on specific systems. They can be used in combination as well
// (F_OK | R_OK | W_OK | X_OK).
const kMinimumAccessMode = MathMin(F_OK, W_OK, R_OK, X_OK);
const kMaximumAccessMode = F_OK | W_OK | R_OK | X_OK;

const kDefaultCopyMode = 0;
// The copy modes can be any of COPYFILE_EXCL, COPYFILE_FICLONE or
// COPYFILE_FICLONE_FORCE. They can be used in combination as well
// (COPYFILE_EXCL | COPYFILE_FICLONE | COPYFILE_FICLONE_FORCE).
const kMinimumCopyMode = MathMin(
  kDefaultCopyMode,
  COPYFILE_EXCL,
  COPYFILE_FICLONE,
  COPYFILE_FICLONE_FORCE,
);
const kMaximumCopyMode = COPYFILE_EXCL |
                         COPYFILE_FICLONE |
                         COPYFILE_FICLONE_FORCE;

// Most platforms don't allow reads or writes >= 2 GiB.
// See https://github.com/libuv/libuv/pull/1501.
const kIoMaxLength = 2 ** 31 - 1;

// Use 64kb in case the file type is not a regular file and thus do not know the
// actual file size. Increasing the value further results in more frequent over
// allocation for small files and consumes CPU time and memory that should be
// used else wise.
// Use up to 512kb per read otherwise to partition reading big files to prevent
// blocking other threads in case the available threads are all in use.
const kReadFileUnknownBufferLength = 64 * 1024;
const kReadFileBufferLength = 512 * 1024;

const kWriteFileMaxChunkSize = 512 * 1024;

const kMaxUserId = 2 ** 32 - 1;

let fs: typeof import('node:fs') | undefined;
function lazyLoadFs(): typeof import('node:fs') {
  return fs ??= require('node:fs');
}

function assertEncoding(encoding: unknown): void {
  if (encoding && !Buffer.isEncoding(encoding)) {
    const reason = 'is invalid encoding';
    throw new ERR_INVALID_ARG_VALUE('encoding', encoding, reason);
  }
}

class Dirent {
  name: DirentName;
  parentPath: ValidatedPath;
  [kType]: number | null;

  constructor(name: DirentName, type: number | null, path: ValidatedPath) {
    this.name = name;
    this.parentPath = path;
    this[kType] = type;
  }

  isDirectory(): boolean {
    return this[kType] === UV_DIRENT_DIR;
  }

  isFile(): boolean {
    return this[kType] === UV_DIRENT_FILE;
  }

  isBlockDevice(): boolean {
    return this[kType] === UV_DIRENT_BLOCK;
  }

  isCharacterDevice(): boolean {
    return this[kType] === UV_DIRENT_CHAR;
  }

  isSymbolicLink(): boolean {
    return this[kType] === UV_DIRENT_LINK;
  }

  isFIFO(): boolean {
    return this[kType] === UV_DIRENT_FIFO;
  }

  isSocket(): boolean {
    return this[kType] === UV_DIRENT_SOCKET;
  }
}

/** Dirent's type tests, as Stats has them too. */
type DirentTest = 'isDirectory' | 'isFile' | 'isBlockDevice' | 'isCharacterDevice' | 'isSymbolicLink' |
  'isFIFO' | 'isSocket';

class DirentFromStats extends Dirent {
  [kStats]: Stats | BigIntStats;

  constructor(name: DirentName, stats: Stats | BigIntStats, path: ValidatedPath) {
    super(name, null, path);
    this[kStats] = stats;
  }
}

function isDirentTest(key: string | symbol): key is DirentTest {
  return key !== 'constructor';
}

for (const name of ReflectOwnKeys(Dirent.prototype)) {
  if (!isDirentTest(name)) {
    continue;
  }
  DirentFromStats.prototype[name] = function(this: DirentFromStats): boolean {
    return this[kStats][name]();
  };
}

function copyObject<T extends object>(source: T): T {
  const target: Partial<T> = {};
  for (const key in source)
    target[key] = source[key];
  return target as T;
}

const bufferSep = Buffer.from(pathModule.sep);

function join(path: ValidatedPath, name: DirentName | undefined): ValidatedPath {
  if ((typeof path === 'string' || isUint8Array(path)) &&
      name === undefined) {
    return path;
  }

  if (typeof path === 'string' && isUint8Array(name)) {
    const pathBuffer = Buffer.from(pathModule.join(path, pathModule.sep));
    return Buffer.concat([pathBuffer, name]);
  }

  if (typeof path === 'string' && typeof name === 'string') {
    return pathModule.join(path, name);
  }

  if (isUint8Array(path) && isUint8Array(name)) {
    return Buffer.concat([path, bufferSep, name]);
  }

  throw new ERR_INVALID_ARG_TYPE(
    'path', ['string', 'Buffer'], path);
}

/** What `readdir` with file types gives: the names, then their `UV_DIRENT_*` types. */
export type ReaddirResult = [DirentName[], number[]];
type DirentsCallback = (err: Error | null, dirents?: Dirent[]) => void;

function getDirents(path: ValidatedPath, result: ReaddirResult): Dirent[];
function getDirents(path: ValidatedPath, result: ReaddirResult, callback: DirentsCallback): void;
function getDirents(path: ValidatedPath, { 0: names, 1: types }: ReaddirResult,
                    callback?: DirentsCallback): Dirent[] | void {
  // Vela: Node turns `names` into its Dirents in place; here they go in an array of
  // their own, typed as what it holds.
  const dirents: Dirent[] = [];
  let i;
  if (typeof callback === 'function') {
    const len = names.length;
    let toFinish = 0;
    const done: DirentsCallback = once(callback);
    for (i = 0; i < len; i++) {
      const type = types[i];
      if (type === UV_DIRENT_UNKNOWN) {
        const name = names[i];
        const idx = i;
        toFinish++;
        let filepath;
        try {
          filepath = join(path, name);
        } catch (err) {
          done(err as Error);
          return;
        }
        lazyLoadFs().lstat(filepath, (err, stats) => {
          if (err || stats === undefined) {
            done(err);
            return;
          }
          dirents[idx] = new DirentFromStats(name, stats, path);
          if (--toFinish === 0) {
            done(null, dirents);
          }
        });
      } else {
        dirents[i] = new Dirent(names[i], types[i], path);
      }
    }
    if (toFinish === 0) {
      done(null, dirents);
    }
  } else {
    const len = names.length;
    for (i = 0; i < len; i++) {
      dirents[i] = getDirent(path, names[i], types[i]);
    }
    return dirents;
  }
}

function getDirent(path: ValidatedPath, name: DirentName, type: number): Dirent;
function getDirent(path: ValidatedPath, name: DirentName, type: number,
                   callback: (err: Error | null, dirent?: Dirent) => void): void;
function getDirent(path: ValidatedPath, name: DirentName, type: number,
                   callback?: (err: Error | null, dirent?: Dirent) => void): Dirent | void {
  if (typeof callback === 'function') {
    if (type === UV_DIRENT_UNKNOWN) {
      let filepath;
      try {
        filepath = join(path, name);
      } catch (err) {
        callback(err as Error);
        return;
      }
      lazyLoadFs().lstat(filepath, (err, stats) => {
        if (err || stats === undefined) {
          callback(err);
          return;
        }
        callback(null, new DirentFromStats(name, stats, path));
      });
    } else {
      callback(null, new Dirent(name, type, path));
    }
  } else if (type === UV_DIRENT_UNKNOWN) {
    const filepath = join(path, name);
    const stats = lazyLoadFs().lstatSync(filepath);
    return new DirentFromStats(name, stats, path);
  } else {
    return new Dirent(name, type, path);
  }
}

/** What a recursive readdir collects as it goes. */
export interface RecursiveReaddirContext {
  withFileTypes: boolean;
  /** How the names are given, unless as strings of UTF-8: the folders are read as those. */
  encoding: string | undefined;
  results: (DirentName | Dirent)[];
  dirs: ValidatedPath[];
  prefixes: string[];
}

function encodedName(name: string, encoding: string): DirentName {
  const bytes = Buffer.from(name);
  return encoding === 'buffer' ? bytes : bytes.toString(encoding);
}

/** A walk of `basePath` that gives names in `encoding`. */
function recursiveReaddirContext(basePath: ValidatedPath, withFileTypes: boolean, encoding: unknown): RecursiveReaddirContext {
  return {
    withFileTypes,
    encoding: encoding == null || encoding === 'utf8' || encoding === 'utf-8' ? undefined : encoding as string,
    results: [],
    dirs: [basePath],
    prefixes: [''],
  };
}

/**
 * Appends one directory's entries to `context.results` and the subdirectories
 * still to visit to `context.dirs`.
 * @param {string} dir
 * @param {string} prefix
 * @param {[string[], number[]]} result
 * @param {{ withFileTypes: boolean, results: (string | Dirent)[], dirs: string[], prefixes: string[] }} context
 */
function collectRecursiveReaddirResult(dir: ValidatedPath, prefix: string,
                                       { 0: names, 1: types }: ReaddirResult,
                                       context: RecursiveReaddirContext): void {
  const { length } = names;
  for (let i = 0; i < length; i++) {
    const name = names[i] as string;
    const relative = prefix === '' ? name : `${prefix}${pathModule.sep}${name}`;
    const { encoding } = context;
    let isDirectory;
    if (context.withFileTypes) {
      // The root keeps the path as given; below it a Buffer in either gives Buffers.
      const parent = prefix !== '' && (encoding === 'buffer' || typeof context.dirs[0] !== 'string') ?
        Buffer.from(`${dir}`) : dir;
      const dirent = getDirent(parent, encoding === undefined ? name : encodedName(name, encoding), types[i]);
      ArrayPrototypePush(context.results, dirent);
      // https://github.com/nodejs/node/issues/52663
      isDirectory = dirent.isDirectory() ||
        (dirent.isSymbolicLink() && binding.internalModuleStat(pathModule.join(`${dir}`, `${name}`)) === 1);
    } else {
      ArrayPrototypePush(context.results, encoding === undefined ? relative : encodedName(relative, encoding));
      const type = types[i];
      isDirectory = type === UV_DIRENT_DIR ||
        ((type === UV_DIRENT_LINK || type === UV_DIRENT_UNKNOWN) &&
         binding.internalModuleStat(pathModule.join(`${dir}`, `${name}`)) === 1);
    }
    if (isDirectory) {
      ArrayPrototypePush(context.dirs, pathModule.join(`${dir}`, `${name}`));
      ArrayPrototypePush(context.prefixes, `${relative}`);
    }
  }
}

/** A function given where an options object may be: a callback, so no options. */
type AnyFunction = (...args: never[]) => unknown;

function getOptions<T extends BaseOptions>(options: T | string | null | undefined | AnyFunction,
                                           defaultOptions: NoInfer<T>): T;
function getOptions<T extends BaseOptions>(options: T | string | null | undefined | AnyFunction): T;
function getOptions(options: BaseOptions | string | null | undefined | AnyFunction,
                    defaultOptions: BaseOptions = kEmptyObject): BaseOptions {
  if (options == null || typeof options === 'function') {
    return defaultOptions;
  }

  if (typeof options === 'string') {
    defaultOptions = { ...defaultOptions };
    defaultOptions.encoding = options;
    options = defaultOptions;
  } else if (typeof options !== 'object') {
    throw new ERR_INVALID_ARG_TYPE('options', ['string', 'Object'], options);
  }

  if (options.encoding !== 'buffer')
    assertEncoding(options.encoding);

  if (options.signal !== undefined) {
    validateAbortSignal(options.signal, 'options.signal');
  }

  return options;
}

/** What a binding's sync call fills in when it fails: libuv's error, or one made in C++. */
interface FSSyncContext extends VelaUVContext {
  error?: Error;
}

/**
 * @param {InternalFSBinding.FSSyncContext} ctx
 */
function handleErrorFromBinding(ctx: FSSyncContext): void {
  const { errno } = ctx;
  if (errno !== undefined) {  // libuv error numbers
    const err = new UVException({ ...ctx, errno, syscall: ctx.syscall ?? '' });
    ErrorCaptureStackTrace(err, handleErrorFromBinding);
    throw err;
  }
  if (ctx.error !== undefined) {  // Errors created in C++ land.
    // TODO(joyeecheung): currently, ctx.error are encoding errors
    // usually caused by memory problems. We need to figure out proper error
    // code(s) for this.
    ErrorCaptureStackTrace(ctx.error, handleErrorFromBinding);
    throw ctx.error;
  }
}

function preprocessSymlinkDestination(path: ValidatedPath, type: string | null | undefined,
                                      linkPath: ValidatedPath): ValidatedPath {
  if (!isWindows) {
    // No preprocessing is needed on Unix.
    return path;
  }
  path = '' + path;
  if (type === 'junction') {
    // Junctions paths need to be absolute and \\?\-prefixed.
    // A relative target is relative to the link's parent directory.
    path = pathModule.resolve(`${linkPath}`, '..', path);
    return pathModule.toNamespacedPath(path);
  }
  if (pathModule.isAbsolute(path)) {
    // If the path is absolute, use the \\?\-prefix to enable long filenames
    return pathModule.toNamespacedPath(path);
  }
  // Windows symlinks don't tolerate forward slashes.
  return RegExpPrototypeSymbolReplace(/\//g, path, '\\');
}

/** A failed system call as fs's callbacks and throws give it: Node's UVException. */
interface ErrnoException extends Error {
  errno?: number;
  code?: string;
  path?: string;
  dest?: string;
  syscall?: string;
}

/** The fields every Stats has: numbers, or BigInts for BigIntStats. */
interface StatsFields<T extends number | bigint> {
  dev: T;
  mode: T;
  nlink: T;
  uid: T;
  gid: T;
  rdev: T;
  blksize: T;
  ino: T;
  size: T;
  blocks: T;
  atimeMs: T;
  mtimeMs: T;
  ctimeMs: T;
  birthtimeMs: T;
  atime: Date;
  mtime: Date;
  ctime: Date;
  birthtime: Date;
  atimeInstant: TemporalInstant;
  mtimeInstant: TemporalInstant;
  ctimeInstant: TemporalInstant;
  birthtimeInstant: TemporalInstant;
}

/** StatsBase's prototype: the type tests, over `_checkModeProperty` of each kind. */
interface StatsBase<T extends number | bigint = number | bigint> extends StatsFields<T> {
  isDirectory(): boolean;
  isFile(): boolean;
  isBlockDevice(): boolean;
  isCharacterDevice(): boolean;
  isSymbolicLink(): boolean;
  isFIFO(): boolean;
  isSocket(): boolean;
  _checkModeProperty(property: number): boolean;
}

interface Stats extends StatsBase<number> {
  [kPartialAtimeNs]: number;
  [kPartialMtimeNs]: number;
  [kPartialCtimeNs]: number;
  [kPartialBirthtimeNs]: number;
}

interface BigIntStats extends StatsBase<bigint> {
  atimeNs: bigint;
  mtimeNs: bigint;
  ctimeNs: bigint;
  birthtimeNs: bigint;
}

/** A constructor written as a function: called on an object it fills in, or with `new`. */
interface FunctionConstructor<T, A extends unknown[]> {
  new (...args: A): T;
  (this: T, ...args: A): void;
  prototype: T;
}

type StatsBaseArgs<T> = [dev: T, mode: T, nlink: T, uid: T, gid: T, rdev: T, blksize: T,
                         ino: T, size: T, blocks: T];
type StatsArgs = [...StatsBaseArgs<number>, atimeS: number, atimeNs: number, mtimeS: number,
                  mtimeNs: number, ctimeS: number, ctimeNs: number, birthtimeS: number, birthtimeNs: number];
type BigIntStatsArgs = [...StatsBaseArgs<bigint>, atimeNs: bigint, mtimeNs: bigint, ctimeNs: bigint,
                        birthtimeNs: bigint];

// Constructor for file stats.
// Vela: Node's constructors are function declarations; here function expressions with
// the constructors' types, so that TypeScript knows they construct (as buffer.ts's Buffer).
const StatsBase = function(this: StatsBase, dev: number | bigint, mode: number | bigint,
                           nlink: number | bigint, uid: number | bigint, gid: number | bigint,
                           rdev: number | bigint, blksize: number | bigint,
                           ino: number | bigint, size: number | bigint, blocks: number | bigint): void {
  this.dev = dev;
  this.mode = mode;
  this.nlink = nlink;
  this.uid = uid;
  this.gid = gid;
  this.rdev = rdev;
  this.blksize = blksize;
  this.ino = ino;
  this.size = size;
  this.blocks = blocks;
} as FunctionConstructor<StatsBase, StatsBaseArgs<number | bigint>>;

StatsBase.prototype.isDirectory = function() {
  return this._checkModeProperty(S_IFDIR);
};

StatsBase.prototype.isFile = function() {
  return this._checkModeProperty(S_IFREG);
};

StatsBase.prototype.isBlockDevice = function() {
  return this._checkModeProperty(S_IFBLK);
};

StatsBase.prototype.isCharacterDevice = function() {
  return this._checkModeProperty(S_IFCHR);
};

StatsBase.prototype.isSymbolicLink = function() {
  return this._checkModeProperty(S_IFLNK);
};

StatsBase.prototype.isFIFO = function() {
  return this._checkModeProperty(S_IFIFO);
};

StatsBase.prototype.isSocket = function() {
  return this._checkModeProperty(S_IFSOCK);
};

const kNsPerMsBigInt = 1_000_000n;
const kNsPerSecBigInt = 1_000_000_000n;
const kMsPerSec = 1_000;
const kNsPerMs = 1_000_000;
function msFromTimeSpec(sec: number, nsec: number): number {
  return sec * kMsPerSec + nsec / kNsPerMs;
}

function nsFromTimeSpecBigInt(sec: bigint, nsec: bigint): bigint {
  return sec * kNsPerSecBigInt + nsec;
}

/** A `Temporal.Instant`, where the global has Temporal. */
interface TemporalInstant {
  readonly epochNanoseconds: bigint;
}
type TemporalInstantConstructor = new (epochNanoseconds: bigint) => TemporalInstant;
/** The part of the `Temporal` global these read. */
interface TemporalNamespace {
  Instant?: TemporalInstantConstructor;
}

// TODO(LiviaMedeiros): TemporalInstant primordial
let TemporalInstant: TemporalInstantConstructor | undefined;

// Vela: `globalThis.Temporal?.Instant`, read through Reflect, as Vela's global need not
// have `Temporal`.
function temporalInstant(): TemporalInstantConstructor | undefined {
  const temporal: TemporalNamespace | undefined = ReflectGet(globalThis, 'Temporal');
  return temporal?.Instant;
}

function instantFromNs(nsec: bigint): TemporalInstant {
  TemporalInstant ??= temporalInstant();
  if (TemporalInstant === undefined) {
    throw new ERR_NO_TEMPORAL();
  }
  return new TemporalInstant(nsec);
}

function instantFromTimeSpecMs(msec: number, nsec: number): TemporalInstant {
  TemporalInstant ??= temporalInstant();
  if (TemporalInstant === undefined) {
    throw new ERR_NO_TEMPORAL();
  }
  return new TemporalInstant(BigInt(MathFloor(msec / kMsPerSec)) * kNsPerSecBigInt + BigInt(nsec));
}

// The Date constructor performs Math.floor() on the absolute value
// of the timestamp: https://tc39.es/ecma262/#sec-timeclip
// Since there may be a precision loss when the timestamp is
// converted to a floating point number, we manually round
// the timestamp here before passing it to Date().
// Refs: https://github.com/nodejs/node/pull/12607
// Refs: https://github.com/nodejs/node/pull/43714
function dateFromMs(ms: number | bigint): Date {
  // Coercing to number, ms can be bigint
  return new Date(MathRound(Number(ms)));
}

// Vela: Node writes these maps as `{ __proto__: null, ... }`; TypeScript reads `__proto__` in a
// literal as a property, so each map's prototype is taken away after it is made.
const lazyDateFields: PropertyDescriptorMap = {
  atime: {
    __proto__: null,
    enumerable: true,
    configurable: true,
    get(this: StatsBase) {
      return setOwnProperty(this, 'atime', dateFromMs(this.atimeMs));
    },
    set(this: StatsBase, value: unknown) {
      setOwnProperty(this, 'atime', value);
    },
  },
  mtime: {
    __proto__: null,
    enumerable: true,
    configurable: true,
    get(this: StatsBase) {
      return setOwnProperty(this, 'mtime', dateFromMs(this.mtimeMs));
    },
    set(this: StatsBase, value: unknown) {
      setOwnProperty(this, 'mtime', value);
    },
  },
  ctime: {
    __proto__: null,
    enumerable: true,
    configurable: true,
    get(this: StatsBase) {
      return setOwnProperty(this, 'ctime', dateFromMs(this.ctimeMs));
    },
    set(this: StatsBase, value: unknown) {
      setOwnProperty(this, 'ctime', value);
    },
  },
  birthtime: {
    __proto__: null,
    enumerable: true,
    configurable: true,
    get(this: StatsBase) {
      return setOwnProperty(this, 'birthtime', dateFromMs(this.birthtimeMs));
    },
    set(this: StatsBase, value: unknown) {
      setOwnProperty(this, 'birthtime', value);
    },
  },
};
ObjectSetPrototypeOf(lazyDateFields, null);

const lazyTemporalFields: PropertyDescriptorMap = {
  atimeInstant: {
    __proto__: null,
    enumerable: true,
    configurable: true,
    get(this: Stats) {
      return setOwnProperty(this, 'atimeInstant',
                            instantFromTimeSpecMs(this.atimeMs, this[kPartialAtimeNs]));
    },
    set(this: Stats, value: unknown) {
      setOwnProperty(this, 'atimeInstant', value);
    },
  },
  mtimeInstant: {
    __proto__: null,
    enumerable: true,
    configurable: true,
    get(this: Stats) {
      return setOwnProperty(this, 'mtimeInstant',
                            instantFromTimeSpecMs(this.mtimeMs, this[kPartialMtimeNs]));
    },
    set(this: Stats, value: unknown) {
      setOwnProperty(this, 'mtimeInstant', value);
    },
  },
  ctimeInstant: {
    __proto__: null,
    enumerable: true,
    configurable: true,
    get(this: Stats) {
      return setOwnProperty(this, 'ctimeInstant',
                            instantFromTimeSpecMs(this.ctimeMs, this[kPartialCtimeNs]));
    },
    set(this: Stats, value: unknown) {
      setOwnProperty(this, 'ctimeInstant', value);
    },
  },
  birthtimeInstant: {
    __proto__: null,
    enumerable: true,
    configurable: true,
    get(this: Stats) {
      return setOwnProperty(this, 'birthtimeInstant',
                            instantFromTimeSpecMs(this.birthtimeMs, this[kPartialBirthtimeNs]));
    },
    set(this: Stats, value: unknown) {
      setOwnProperty(this, 'birthtimeInstant', value);
    },
  },
};
ObjectSetPrototypeOf(lazyTemporalFields, null);

const lazyTemporalBigIntFields: PropertyDescriptorMap = {
  atimeInstant: {
    __proto__: null,
    enumerable: true,
    configurable: true,
    get(this: BigIntStats) {
      return setOwnProperty(this, 'atimeInstant', instantFromNs(this.atimeNs));
    },
    set(this: BigIntStats, value: unknown) {
      setOwnProperty(this, 'atimeInstant', value);
    },
  },
  mtimeInstant: {
    __proto__: null,
    enumerable: true,
    configurable: true,
    get(this: BigIntStats) {
      return setOwnProperty(this, 'mtimeInstant', instantFromNs(this.mtimeNs));
    },
    set(this: BigIntStats, value: unknown) {
      setOwnProperty(this, 'mtimeInstant', value);
    },
  },
  ctimeInstant: {
    __proto__: null,
    enumerable: true,
    configurable: true,
    get(this: BigIntStats) {
      return setOwnProperty(this, 'ctimeInstant', instantFromNs(this.ctimeNs));
    },
    set(this: BigIntStats, value: unknown) {
      setOwnProperty(this, 'ctimeInstant', value);
    },
  },
  birthtimeInstant: {
    __proto__: null,
    enumerable: true,
    configurable: true,
    get(this: BigIntStats) {
      return setOwnProperty(this, 'birthtimeInstant', instantFromNs(this.birthtimeNs));
    },
    set(this: BigIntStats, value: unknown) {
      setOwnProperty(this, 'birthtimeInstant', value);
    },
  },
};
ObjectSetPrototypeOf(lazyTemporalBigIntFields, null);

const BigIntStats = function(this: BigIntStats, dev: bigint, mode: bigint, nlink: bigint, uid: bigint,
                             gid: bigint, rdev: bigint, blksize: bigint,
                             ino: bigint, size: bigint, blocks: bigint,
                             atimeNs: bigint, mtimeNs: bigint, ctimeNs: bigint, birthtimeNs: bigint): void {
  FunctionPrototypeCall(StatsBase, this, dev, mode, nlink, uid, gid, rdev, blksize, ino, size, blocks);

  this.atimeMs = atimeNs / kNsPerMsBigInt;
  this.mtimeMs = mtimeNs / kNsPerMsBigInt;
  this.ctimeMs = ctimeNs / kNsPerMsBigInt;
  this.birthtimeMs = birthtimeNs / kNsPerMsBigInt;
  this.atimeNs = atimeNs;
  this.mtimeNs = mtimeNs;
  this.ctimeNs = ctimeNs;
  this.birthtimeNs = birthtimeNs;
} as FunctionConstructor<BigIntStats, BigIntStatsArgs>;

ObjectSetPrototypeOf(BigIntStats.prototype, StatsBase.prototype);
ObjectSetPrototypeOf(BigIntStats, StatsBase);
ObjectDefineProperties(BigIntStats.prototype, lazyDateFields);
ObjectDefineProperties(BigIntStats.prototype, lazyTemporalBigIntFields);

BigIntStats.prototype._checkModeProperty = function(property) {
  if (isWindows && (property === S_IFIFO || property === S_IFBLK ||
    property === S_IFSOCK)) {
    return false;  // Some types are not available on Windows
  }
  return (this.mode & BigInt(S_IFMT)) === BigInt(property);
};

const Stats = function(this: Stats, dev: number, mode: number, nlink: number, uid: number, gid: number,
                       rdev: number, blksize: number,
                       ino: number, size: number, blocks: number,
                       atimeS: number, atimeNs: number, mtimeS: number, mtimeNs: number, ctimeS: number,
                       ctimeNs: number, birthtimeS: number, birthtimeNs: number): void {
  FunctionPrototypeCall(StatsBase, this, dev, mode, nlink, uid, gid, rdev,
                        blksize, ino, size, blocks);
  this.atimeMs = msFromTimeSpec(atimeS, atimeNs);
  this.mtimeMs = msFromTimeSpec(mtimeS, mtimeNs);
  this.ctimeMs = msFromTimeSpec(ctimeS, ctimeNs);
  this.birthtimeMs = msFromTimeSpec(birthtimeS, birthtimeNs);
  this[kPartialAtimeNs] = atimeNs;
  this[kPartialMtimeNs] = mtimeNs;
  this[kPartialCtimeNs] = ctimeNs;
  this[kPartialBirthtimeNs] = birthtimeNs;
} as FunctionConstructor<Stats, StatsArgs>;

ObjectSetPrototypeOf(Stats.prototype, StatsBase.prototype);
ObjectSetPrototypeOf(Stats, StatsBase);
ObjectDefineProperties(Stats.prototype, lazyDateFields);
ObjectDefineProperties(Stats.prototype, lazyTemporalFields);

Stats.prototype._checkModeProperty = function(property) {
  if (isWindows && (property === S_IFIFO || property === S_IFBLK ||
    property === S_IFSOCK)) {
    return false;  // Some types are not available on Windows
  }
  return (this.mode & S_IFMT) === property;
};

/**
 * @param {Float64Array | BigInt64Array} stats
 * @param {number} offset
 * @returns {BigIntStats | Stats}
 */
function getStatsFromBinding(stats: BigInt64Array, offset?: number): BigIntStats;
function getStatsFromBinding(stats: Float64Array, offset?: number): Stats;
function getStatsFromBinding(stats: Float64Array | BigInt64Array, offset?: number): Stats | BigIntStats;
function getStatsFromBinding(stats: Float64Array | BigInt64Array, offset = 0): Stats | BigIntStats {
  if (isBigInt64Array(stats)) {
    return new BigIntStats(
      stats[0 + offset], stats[1 + offset], stats[2 + offset],
      stats[3 + offset], stats[4 + offset], stats[5 + offset],
      stats[6 + offset], stats[7 + offset], stats[8 + offset],
      stats[9 + offset],
      nsFromTimeSpecBigInt(stats[10 + offset], stats[11 + offset]),
      nsFromTimeSpecBigInt(stats[12 + offset], stats[13 + offset]),
      nsFromTimeSpecBigInt(stats[14 + offset], stats[15 + offset]),
      nsFromTimeSpecBigInt(stats[16 + offset], stats[17 + offset]),
    );
  }
  return new Stats(
    stats[0 + offset], stats[1 + offset], stats[2 + offset],
    stats[3 + offset], stats[4 + offset], stats[5 + offset],
    stats[6 + offset], stats[7 + offset], stats[8 + offset],
    stats[9 + offset],
    stats[10 + offset], stats[11 + offset], // atime
    stats[12 + offset], stats[13 + offset], // mtime
    stats[14 + offset], stats[15 + offset], // ctime
    stats[16 + offset], stats[17 + offset], // birthtime
  );
}

class StatFs<T extends number | bigint = number | bigint> {
  type: T;
  bsize: T;
  frsize: T;
  blocks: T;
  bfree: T;
  bavail: T;
  files: T;
  ffree: T;

  constructor(type: T, bsize: T, frsize: T, blocks: T, bfree: T, bavail: T, files: T, ffree: T) {
    this.type = type;
    this.bsize = bsize;
    this.frsize = frsize;
    this.blocks = blocks;
    this.bfree = bfree;
    this.bavail = bavail;
    this.files = files;
    this.ffree = ffree;
  }
}

function getStatFsFromBinding(stats: Float64Array | BigInt64Array): StatFs {
  return new StatFs(
    stats[0], stats[1], stats[2], stats[3], stats[4], stats[5], stats[6], stats[7],
  );
}

/** A file's flags as `open` takes them: a string such as `'r+'`, or the O_* bits. */
export type OpenMode = string | number | null | undefined;

function stringToFlags(flags: unknown, name = 'flags'): number {
  if (typeof flags === 'number') {
    validateInt32(flags, name);
    // Coerce -0 to +0.
    return flags + 0;
  }

  if (flags == null) {
    return O_RDONLY;
  }

  switch (flags) {
    case 'r' : return O_RDONLY;
    case 'rs' : // Fall through.
    case 'sr' : return O_RDONLY | O_SYNC;
    case 'r+' : return O_RDWR;
    case 'rs+' : // Fall through.
    case 'sr+' : return O_RDWR | O_SYNC;

    case 'w' : return O_TRUNC | O_CREAT | O_WRONLY;
    case 'wx' : // Fall through.
    case 'xw' : return O_TRUNC | O_CREAT | O_WRONLY | O_EXCL;

    case 'w+' : return O_TRUNC | O_CREAT | O_RDWR;
    case 'wx+': // Fall through.
    case 'xw+': return O_TRUNC | O_CREAT | O_RDWR | O_EXCL;

    case 'a' : return O_APPEND | O_CREAT | O_WRONLY;
    case 'ax' : // Fall through.
    case 'xa' : return O_APPEND | O_CREAT | O_WRONLY | O_EXCL;
    case 'as' : // Fall through.
    case 'sa' : return O_APPEND | O_CREAT | O_WRONLY | O_SYNC;

    case 'a+' : return O_APPEND | O_CREAT | O_RDWR;
    case 'ax+': // Fall through.
    case 'xa+': return O_APPEND | O_CREAT | O_RDWR | O_EXCL;
    case 'as+': // Fall through.
    case 'sa+': return O_APPEND | O_CREAT | O_RDWR | O_SYNC;
  }

  throw new ERR_INVALID_ARG_VALUE('flags', flags);
}

const stringToSymlinkType = hideStackFrames((type: string | null | undefined): number | undefined => {
  switch (type) {
    case undefined:
    case null:
    case 'file':
      return 0;
    case 'dir':
      return UV_FS_SYMLINK_DIR;
    case 'junction':
      return UV_FS_SYMLINK_JUNCTION;
  }
});

/** A time as fs takes one: a Date, seconds since the epoch, or a numeric string of them. */
export type TimeLike = Date | number | string;

// converts Date or number to a fractional UNIX timestamp
function toUnixTimestamp(time: unknown, name = 'time'): number {
  // Vela: Node's `+time == time`, which converts the string again on the right, as a
  // comparison of the two numbers (TypeScript refuses a number == string).
  if (typeof time === 'string' && +time == +time) {
    return +time;
  }
  if (typeof time === 'number' && NumberIsFinite(time)) {
    if (time < 0) {
      return DateNow() / 1000;
    }
    return time;
  }
  if (isDate(time)) {
    // Convert to 123.456 UNIX timestamp
    return DatePrototypeGetTime(time) / 1000;
  }
  throw new ERR_INVALID_ARG_TYPE(name, ['Date', 'Time in seconds'], time);
}

const validateOffsetLengthRead = hideStackFrames(
  (offset: number, length: number, bufferLength: number): void => {
    if (offset < 0) {
      throw new ERR_OUT_OF_RANGE.HideStackFramesError('offset', '>= 0', offset);
    }
    if (length < 0) {
      throw new ERR_OUT_OF_RANGE.HideStackFramesError('length', '>= 0', length);
    }
    if (offset + length > bufferLength) {
      throw new ERR_OUT_OF_RANGE.HideStackFramesError('length',
                                                      `<= ${bufferLength - offset}`, length);
    }
  },
);

const validateOffsetLengthWrite = hideStackFrames(
  (offset: number, length: number, byteLength: number): void => {
    if (offset > byteLength) {
      throw new ERR_OUT_OF_RANGE.HideStackFramesError('offset', `<= ${byteLength}`, offset);
    }

    if (length > byteLength - offset) {
      throw new ERR_OUT_OF_RANGE.HideStackFramesError('length', `<= ${byteLength - offset}`, length);
    }

    if (length < 0) {
      throw new ERR_OUT_OF_RANGE.HideStackFramesError('length', '>= 0', length);
    }

    validateInt32.withoutStackTrace(length, 'length', 0);
  },
);

/** validatePath: throws Node's error unless `path` is a string or Uint8Array without NULs. */
interface PathValidator {
  (path: unknown, propName?: string): asserts path is ValidatedPath;
  withoutStackTrace(path: unknown, propName?: string): asserts path is ValidatedPath;
}

const validatePath: PathValidator = hideStackFrames((path: unknown, propName = 'path'): void => {
  if (typeof path !== 'string' && !isUint8Array(path)) {
    throw new ERR_INVALID_ARG_TYPE.HideStackFramesError(propName, ['string', 'Buffer', 'URL'], path);
  }

  const pathIsString = typeof path === 'string';
  const pathIsUint8Array = isUint8Array(path);

  // We can only perform meaningful checks on strings and Uint8Arrays.
  if ((!pathIsString && !pathIsUint8Array) ||
      (pathIsString && !StringPrototypeIncludes(path, '\u0000')) ||
      (pathIsUint8Array && !TypedArrayPrototypeIncludes(path, 0))) {
    return;
  }

  throw new ERR_INVALID_ARG_VALUE.HideStackFramesError(
    propName,
    path,
    'must be a string, Uint8Array, or URL without null bytes',
  );
});

const getValidatedPath = hideStackFrames((fileURLOrPath: unknown, propName = 'path'): ValidatedPath => {
  const path = toPathIfFileURL(fileURLOrPath);
  validatePath(path, propName);
  return path;
});

const getValidatedFd = hideStackFrames((fd: unknown, propName = 'fd'): number => {
  if (ObjectIs(fd, -0)) {
    return 0;
  }

  validateInt32(fd, propName, 0);

  return fd;
});

const validateBufferArray = hideStackFrames((buffers: unknown, propName = 'buffers'): ArrayBufferView[] => {
  if (!ArrayIsArray(buffers))
    throw new ERR_INVALID_ARG_TYPE.HideStackFramesError(propName, 'ArrayBufferView[]', buffers);

  // Vela: the array, typed as what the loop finds it to be.
  const views: ArrayBufferView[] = buffers;
  for (let i = 0; i < views.length; i++) {
    if (!isArrayBufferView(views[i]))
      throw new ERR_INVALID_ARG_TYPE.HideStackFramesError(propName, 'ArrayBufferView[]', buffers);
  }

  return views;
});

let nonPortableTemplateWarn = true;

function warnOnNonPortableTemplate(template: ValidatedPath): void {
  // Template strings passed to the mkdtemp() family of functions should not
  // end with 'X' because they are handled inconsistently across platforms.
  if (nonPortableTemplateWarn &&
    ((typeof template === 'string' && StringPrototypeEndsWith(template, 'X')) ||
    (typeof template !== 'string' && TypedArrayPrototypeAt(template, -1) === 0x58))) {
    process.emitWarning('mkdtemp() templates ending with X are not portable. ' +
                        'For details see: https://nodejs.org/api/fs.html');
    nonPortableTemplateWarn = false;
  }
}

const defaultCpOptions: CpOptions = {
  dereference: false,
  errorOnExist: false,
  filter: undefined,
  force: true,
  preserveTimestamps: false,
  recursive: false,
  verbatimSymlinks: false,
};

const defaultRmOptions: RmOptions = {
  recursive: false,
  force: false,
  retryDelay: 100,
  maxRetries: 0,
};

const validateCpOptions = hideStackFrames((options: Partial<CpOptions> | undefined): CpOptions => {
  if (options === undefined)
    return { ...defaultCpOptions };
  validateObject(options, 'options');
  const filled: CpOptions = { ...defaultCpOptions, ...options };
  validateBoolean(filled.dereference, 'options.dereference');
  validateBoolean(filled.errorOnExist, 'options.errorOnExist');
  validateBoolean(filled.force, 'options.force');
  validateBoolean(filled.preserveTimestamps, 'options.preserveTimestamps');
  validateBoolean(filled.recursive, 'options.recursive');
  validateBoolean(filled.verbatimSymlinks, 'options.verbatimSymlinks');
  filled.mode = getValidMode(filled.mode, 'copyFile');
  if (filled.dereference === true && filled.verbatimSymlinks === true) {
    throw new ERR_INCOMPATIBLE_OPTION_PAIR.HideStackFramesError('dereference', 'verbatimSymlinks');
  }
  if (filled.filter !== undefined) {
    validateFunction(filled.filter, 'options.filter');
  }
  return filled;
});

/** What `validateRmOptions` calls back with: an error (or `false`: not a directory), then the options. */
type RmOptionsCallback = (err: ErrnoException | false | null, options?: RmOptions) => void;

const validateRmOptions = hideStackFrames((path: ValidatedPath, options: Partial<RmOptions> | undefined,
                                           expectDir: boolean, cb: RmOptionsCallback): void => {
  // Vela: Node reassigns `options`; the filled-in options are `filled` here.
  const filled = validateRmdirOptions(options, defaultRmOptions);
  validateBoolean.withoutStackTrace(filled.force, 'options.force');
  validateBoolean.withoutStackTrace(filled.recursive, 'options.recursive');
  validateInt32.withoutStackTrace(filled.retryDelay, 'options.retryDelay', 0);
  validateUint32.withoutStackTrace(filled.maxRetries, 'options.maxRetries');

  lazyLoadFs().lstat(path, (err, stats) => {
    if (err) {
      if (filled.force && err.code === 'ENOENT') {
        return cb(null, filled);
      }
      return cb(err, filled);
    }

    if (expectDir && !stats?.isDirectory()) {
      return cb(false);
    }

    if (stats?.isDirectory() && !filled.recursive) {
      const err = new ERR_FS_EISDIR.HideStackFramesError({
        code: 'EISDIR',
        message: 'is a directory',
        path,
        syscall: 'rm',
        errno: EISDIR,
      });

      return cb(err);
    }
    return cb(null, filled);
  });
});

const validateRmOptionsSync = hideStackFrames((path: ValidatedPath, options: Partial<RmOptions> | undefined,
                                               expectDir: boolean): RmOptions | false => {
  const filled = validateRmdirOptions.withoutStackTrace(options, defaultRmOptions);
  validateBoolean.withoutStackTrace(filled.force, 'options.force');
  validateBoolean.withoutStackTrace(filled.recursive, 'options.recursive');
  validateInt32.withoutStackTrace(filled.retryDelay, 'options.retryDelay', 0);
  validateUint32.withoutStackTrace(filled.maxRetries, 'options.maxRetries');


  if (!filled.force || expectDir || !filled.recursive) {
    const isDirectory = lazyLoadFs()
      .lstatSync(path, { throwIfNoEntry: !filled.force })?.isDirectory();

    if (expectDir && !isDirectory) {
      return false;
    }

    if (isDirectory && !filled.recursive) {
      throw new ERR_FS_EISDIR.HideStackFramesError({
        code: 'EISDIR',
        message: 'is a directory',
        path,
        syscall: 'rm',
        errno: EISDIR,
      });
    }
  }

  return filled;
});

function validateRmdirOptionsImpl<T extends object>(options: Partial<T> | undefined, defaults: T): T;
function validateRmdirOptionsImpl(options: object | undefined): object;
function validateRmdirOptionsImpl(options: object | undefined, defaults: object = { __proto__: null }): object {
  if (options === undefined)
    return defaults;
  validateObject.withoutStackTrace(options, 'options');

  options = { ...defaults, ...options };

  return options;
}
// Vela: a function declaration, for its two signatures (with defaults, or without).
const validateRmdirOptions = hideStackFrames(validateRmdirOptionsImpl);

const getValidMode = hideStackFrames((mode: unknown, type: 'copyFile' | 'access'): number => {
  let min = kMinimumAccessMode;
  let max = kMaximumAccessMode;
  let def = F_OK;
  if (type === 'copyFile') {
    min = kMinimumCopyMode;
    max = kMaximumCopyMode;
    // Vela: Node's `mode || kDefaultCopyMode`; `def` is only given back for a nullish mode.
    def = kDefaultCopyMode;
  } else {
    assert(type === 'access');
  }
  if (mode == null) {
    return def;
  }
  validateInteger.withoutStackTrace(mode, 'mode', min, max);
  return mode;
});

/** Asserts that data neither a Buffer, TypedArray nor DataView is a string. */
type StringValidator = (buffer: unknown, name: string) => asserts buffer is string;

const validateStringAfterArrayBufferView: StringValidator = hideStackFrames((buffer: unknown, name: string): void => {
  if (typeof buffer !== 'string') {
    throw new ERR_INVALID_ARG_TYPE.HideStackFramesError(
      name,
      ['string', 'Buffer', 'TypedArray', 'DataView'],
      buffer,
    );
  }
});

const validateReadFileBufferOptions = hideStackFrames((options: ReadFileBufferOptions): void => {
  const { buffer } = options;

  if (buffer !== undefined && typeof buffer !== 'function' &&
      !isArrayBufferView(buffer)) {
    throw new ERR_INVALID_ARG_TYPE.HideStackFramesError(
      'options.buffer',
      ['Buffer', 'TypedArray', 'DataView', 'Function'],
      buffer,
    );
  }
});

function getReadFileBufferByteLengthName(options: ReadFileBufferOptions): string {
  return typeof options.buffer === 'function' ?
    'options.buffer().byteLength' :
    'options.buffer.byteLength';
}

const getReadFileBuffer = hideStackFrames((options: ReadFileBufferOptions, size: number): Buffer | undefined => {
  // Vela: the option and the buffer it gives are two bindings, each with its own type.
  const { buffer: option } = options;
  let buffer: ArrayBufferView | Buffer | undefined;

  if (typeof option === 'function') {
    buffer = FunctionPrototypeCall(option, options, size);
    validateBuffer.withoutStackTrace(buffer, 'options.buffer()');
  } else {
    buffer = option;
  }

  if (buffer === undefined) {
    return undefined;
  }

  // Vela: the Buffer in a binding of its own (TypeScript keeps the view's type on `buffer`).
  const result: Buffer = BufferIsBuffer(buffer) ? buffer :
    Buffer.from(buffer.buffer, buffer.byteOffset, buffer.byteLength);

  if (size > result.byteLength) {
    throw new ERR_INVALID_ARG_VALUE.HideStackFramesError(
      getReadFileBufferByteLengthName(options),
      result.byteLength,
      `is smaller than the file size of ${size} bytes`,
    );
  }

  return result;
});

const createReadFileBufferTooSmallError = hideStackFrames((name: string, byteLength: number): Error => {
  return new ERR_INVALID_ARG_VALUE.HideStackFramesError(
    name,
    byteLength,
    'is too small to contain the entire file',
  );
});

/** Asserts that a read's `position` is a number or bigint it can be. */
type PositionValidator = (position: unknown, name: string, length: number) => asserts position is number | bigint;

const validatePosition: PositionValidator = hideStackFrames((position: unknown, name: string, length: number): void => {
  if (typeof position === 'number') {
    validateInteger.withoutStackTrace(position, name, -1);
  } else if (typeof position === 'bigint') {
    const maxPosition = 2n ** 63n - 1n - BigInt(length);
    if (!(position >= -1n && position <= maxPosition)) {
      throw new ERR_OUT_OF_RANGE.HideStackFramesError(name,
                                                      `>= -1 && <= ${maxPosition}`,
                                                      position);
    }
  } else {
    throw new ERR_INVALID_ARG_TYPE.HideStackFramesError(name, ['integer', 'bigint'], position);
  }
});

const realpathCacheKey: unique symbol = Symbol('realpathCacheKey') as typeof realpathCacheKey;
const constants = {
  kIoMaxLength,
  kMaxUserId,
  kReadFileBufferLength,
  kReadFileUnknownBufferLength,
  kWriteFileMaxChunkSize,
};
const DeprecatedStats = deprecate(Stats, 'fs.Stats constructor is deprecated.', 'DEP0180');

const utils = {
  collectRecursiveReaddirResult,
  recursiveReaddirContext,
  constants,
  assertEncoding,
  BigIntStats,  // for testing
  copyObject,
  Dirent,
  DirentFromStats,
  getDirent,
  getDirents,
  getOptions,
  getValidatedFd,
  getValidatedPath,
  handleErrorFromBinding,
  preprocessSymlinkDestination,
  realpathCacheKey,
  getStatFsFromBinding,
  getStatsFromBinding,
  stringToFlags,
  stringToSymlinkType,
  Stats: DeprecatedStats,
  toUnixTimestamp,
  validateBufferArray,
  validateCpOptions,
  validateOffsetLengthRead,
  validateOffsetLengthWrite,
  validatePath,
  validatePosition,
  validateReadFileBufferOptions,
  getReadFileBuffer,
  getReadFileBufferByteLengthName,
  createReadFileBufferTooSmallError,
  validateRmOptions,
  validateRmOptionsSync,
  validateRmdirOptions,
  validateStringAfterArrayBufferView,
  warnOnNonPortableTemplate,
};

// Node's VFS hooks: set by internal/vfs/setup while anything is mounted.
const vfsState: { __proto__: null; handlers: VfsHandlers | null } = { __proto__: null, handlers: null };
function setVfsHandlers(handlers: VfsHandlers | null): void {
  vfsState.handlers = handlers;
}

export default utils;
export { utils as 'module.exports' };
export type {
  ErrnoException,
  Stats as StatsInstance,
  BigIntStats as BigIntStatsInstance,
  StatsBase,
  TemporalInstant,
};
export {
  setVfsHandlers,
  vfsState,
  collectRecursiveReaddirResult,
  recursiveReaddirContext,
  constants,
  assertEncoding,
  BigIntStats,
  copyObject,
  Dirent,
  DirentFromStats,
  getDirent,
  getDirents,
  getOptions,
  getValidatedFd,
  getValidatedPath,
  handleErrorFromBinding,
  preprocessSymlinkDestination,
  realpathCacheKey,
  getStatFsFromBinding,
  getStatsFromBinding,
  stringToFlags,
  stringToSymlinkType,
  DeprecatedStats as Stats,
  StatFs,
  toUnixTimestamp,
  validateBufferArray,
  validateCpOptions,
  validateOffsetLengthRead,
  validateOffsetLengthWrite,
  validatePath,
  validatePosition,
  validateReadFileBufferOptions,
  getReadFileBuffer,
  getReadFileBufferByteLengthName,
  createReadFileBufferTooSmallError,
  validateRmOptions,
  validateRmOptionsSync,
  validateRmdirOptions,
  validateStringAfterArrayBufferView,
  warnOnNonPortableTemplate,
};
