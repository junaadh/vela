// Ported from Node.js v26.12.1, lib/internal/fs/promises.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports, and
// Vela's `internalBinding('fs')` (vela/fs_binding.ts). Left out: Node 26's VFS
// hooks (`vfsState.handlers`, always null without `--experimental-vfs`) and worker
// transfer hooks (`internal/worker/js_transferable`). What FileHandle has with
// `--experimental-stream-iter` is in `internal/fs/iter`. Recursive readdir walks directory by directory, as in lib/fs.ts.

import type { VfsOptions } from 'node:internal/vfs/types';
import binding, { type FileHandle as FileHandleBinding } from 'vela:node/fs_binding';
import { Buffer } from 'node:buffer';
import EventEmitter from 'node:events';
import pathModule from 'node:path';
import { StringDecoder } from 'node:string_decoder';
import assert from 'node:internal/assert';
import type { AbortSignal } from 'node:internal/abort_controller';
import {
  AbortError,
  aggregateTwoErrors,
  codes,
} from 'node:internal/errors';
import {
  constants as fsUtilsConstants,
  collectRecursiveReaddirResult,
  recursiveReaddirContext,
  vfsState,
  copyObject,
  getDirents,
  getOptions,
  getReadFileBuffer,
  getReadFileBufferByteLengthName,
  getStatFsFromBinding,
  getStatsFromBinding,
  getValidatedPath,
  preprocessSymlinkDestination,
  stringToFlags,
  stringToSymlinkType,
  toUnixTimestamp,
  validateBufferArray,
  validateCpOptions,
  validateOffsetLengthRead,
  validateOffsetLengthWrite,
  validatePosition,
  validateReadFileBufferOptions,
  validateRmOptions,
  validateRmdirOptions,
  validateStringAfterArrayBufferView,
  warnOnNonPortableTemplate,
} from 'node:internal/fs/utils';
import type {
  BaseOptions,
  BigIntStatsInstance,
  CpOptions,
  Dirent,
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
import type { FileWriter, FileWriterOptions } from 'node:internal/fs/iter';
import { getOptionValue } from 'node:internal/options';
import permission from 'node:internal/process/permission';
import { DOMException } from 'node:internal/per_context/domexception';
import type { AsyncBatches, SyncBatches } from 'node:internal/streams/iter/types';
import { isIterable } from 'node:internal/streams/utils';
import {
  getLazy,
  isMacOS,
  isWindows,
  kEmptyObject,
  loadFor,
  promisify,
} from 'node:internal/util';
import { isArrayBufferView } from 'node:internal/util/types';
import {
  kDeserialize,
  kReceiver,
  kTransfer,
  kTransferList,
  type Transferred,
} from 'node:internal/worker/js_transferable';
import {
  kValidateObjectAllowNullable,
  parseFileMode,
  validateAbortSignal,
  validateBoolean,
  validateBuffer,
  validateEncoding,
  validateInteger,
  validateObject,
  validateOneOf,
} from 'node:internal/validators';

const {
  ArrayPrototypePush,
  Error,
  ErrorCaptureStackTrace,
  FunctionPrototypeBind,
  MathMax,
  MathMin,
  Number,
  Promise,
  PromisePrototypeThen,
  PromiseReject,
  PromiseResolve,
  PromiseWithResolvers,
  ReflectApply,
  SafePromisePrototypeFinally,
  SafePromiseRace,
  Symbol,
  Uint8Array,
} = primordials;
// Unique symbols keep their types only in bindings that declare them.
const SymbolAsyncDispose: typeof Symbol.asyncDispose = primordials.SymbolAsyncDispose;
const SymbolDispose: typeof Symbol.dispose = primordials.SymbolDispose;

const { constants } = binding;
const {
  F_OK,
  O_SYMLINK,
  O_WRONLY,
  S_IFMT,
  S_IFREG,
} = constants;

const {
  ERR_ACCESS_DENIED,
  ERR_FS_FILE_TOO_LARGE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_STATE,
  ERR_METHOD_NOT_IMPLEMENTED,
} = codes;

const {
  kIoMaxLength,
  kMaxUserId,
  kReadFileBufferLength,
  kReadFileUnknownBufferLength,
  kWriteFileMaxChunkSize,
} = fsUtilsConstants;

const kHandle: unique symbol = Symbol('kHandle') as typeof kHandle;
const kFd: unique symbol = Symbol('kFd') as typeof kFd;
const kRefs: unique symbol = Symbol('kRefs') as typeof kRefs;
const kClosePromise: unique symbol = Symbol('kClosePromise') as typeof kClosePromise;
const kCloseReason: unique symbol = Symbol('kCloseReason') as typeof kCloseReason;
const kCloseResolve: unique symbol = Symbol('kCloseResolve') as typeof kCloseResolve;
const kCloseReject: unique symbol = Symbol('kCloseReject') as typeof kCloseReject;
const kRef: unique symbol = Symbol('kRef') as typeof kRef;
const kUnref: unique symbol = Symbol('kUnref') as typeof kUnref;
const kLocked: unique symbol = Symbol('kLocked') as typeof kLocked;
const kCloseSync: unique symbol = Symbol('kCloseSync') as typeof kCloseSync;

const { kUsePromises } = binding;

// Promisified wrappers with explicit types over `internal/fs/utils`.
const getDirectoryEntriesPromise = promisify(getDirents) as (
  path: ValidatedPath,
  result: ReaddirResult,
) => Promise<Dirent[]>;
const validateRmOptionsPromise = promisify(validateRmOptions) as (
  path: ValidatedPath,
  options: Partial<RmOptions> | undefined,
  expectDir: boolean,
) => Promise<RmOptions>;

/** Unported lazy module shapes, loaded on first use just as Node requires them. */
interface LazyCpModule {
  cpFn(src: ValidatedPath, dest: ValidatedPath, options: CpOptions): Promise<void>;
}
interface LazyFsStreamsModule {
  ReadStream: new (path: PathLike | undefined, options?: object) => unknown;
  WriteStream: new (path: PathLike | undefined, options?: object) => unknown;
}
interface LazyReadlineInterfaceModule {
  Interface: new (options: { input: unknown; crlfDelay?: number }) => unknown;
}
interface LazyDirModule {
  opendir: (path: PathLike, options?: unknown, cb?: unknown) => void;
}
interface LazyWatchersModule {
  kFSWatchStart: symbol;
  watch(filename: PathLike, options?: object): AsyncIterable<unknown>;
}
interface LazyNonNativeWatcherModule {
  FSWatcher: new (options?: object) => AsyncIterable<unknown> & Record<symbol, (filename: PathLike) => void>;
}
interface LazyGlobModule {
  Glob: new (pattern: unknown, options?: unknown) => { glob(): AsyncIterable<unknown> };
}
interface LazyReadableStreamModule {
  ReadableStream: new (source: object) => unknown;
  readableStreamCancel(stream: unknown): void;
}

let cpPromises: LazyCpModule['cpFn'] | undefined;
const loadCp = loadFor(['cp'], () => require('node:internal/fs/cp/cp') as LazyCpModule);
function lazyLoadCpPromises(): LazyCpModule['cpFn'] {
  return cpPromises ??= loadCp().cpFn;
}

let fsStreams: LazyFsStreamsModule | undefined;
function lazyFsStreams(): LazyFsStreamsModule {
  return fsStreams ??= require('node:internal/fs/streams') as LazyFsStreamsModule;
}

const lazyRimRaf = getLazy(
  () => (require('node:internal/fs/rimraf') as typeof import('node:internal/fs/rimraf')).rimrafPromises,
);

const loadReadableStream = loadFor(['readableWebStream'], () => require('node:internal/webstreams/readablestream') as LazyReadableStreamModule);
const lazyReadableStream = getLazy(() => loadReadableStream().ReadableStream);

let readlineInterface: LazyReadlineInterfaceModule['Interface'] | undefined;
const loadReadline = loadFor(['readLines'], () => require('node:internal/readline/interface') as LazyReadlineInterfaceModule);
function lazyReadlineInterface(): LazyReadlineInterfaceModule['Interface'] {
  return readlineInterface ??= loadReadline().Interface;
}

let lazyOpendirFn: ((path: PathLike, options?: unknown) => Promise<unknown>) | undefined;
function opendir(path: PathLike, options?: unknown): Promise<unknown> {
  if (lazyOpendirFn === undefined) {
    const mod = require('node:internal/fs/dir') as LazyDirModule;
    lazyOpendirFn = promisify(mod.opendir) as (p: PathLike, opts?: unknown) => Promise<unknown>;
  }
  return lazyOpendirFn(path, options);
}

/** Options for `fh.read(options)` / `fh.read(buffer, options)`. */
interface FileHandleReadOptions {
  buffer?: ArrayBufferView;
  offset?: number | null;
  length?: number | null;
  position?: number | bigint | null;
}

/** Result of `fh.read(...)`. */
interface FileReadResult<T extends ArrayBufferView = ArrayBufferView> {
  __proto__?: null;
  bytesRead: number;
  buffer: T;
}

/** Result of `fh.readv(...)`. */
interface FileReadvResult<T extends ArrayBufferView[] = ArrayBufferView[]> {
  __proto__?: null;
  bytesRead: number;
  buffers: T;
}

/** Options for `fh.write(buffer, options)`. */
interface FileHandleWriteOptions {
  offset?: number | null;
  length?: number | null;
  position?: number | bigint | null;
}

/** Result of `fh.write(...)`. */
interface FileWriteResult<T> {
  __proto__?: null;
  bytesWritten: number;
  buffer: T;
}

/** Result of `fh.writev(...)`. */
interface FileWritevResult<T extends ArrayBufferView[] = ArrayBufferView[]> {
  __proto__?: null;
  bytesWritten: number;
  buffers: T;
}

/** Options for `stat` / `lstat` / `fstat` / `statfs`. */
interface StatOptions {
  __proto__?: null;
  bigint?: boolean;
  throwIfNoEntry?: boolean;
  signal?: AbortSignal;
}

/** Options for `mkdir`. */
interface MkdirOptions {
  recursive?: boolean;
  mode?: OpenMode;
}

/** Options for `readdir`. */
interface ReaddirOptions extends BaseOptions {
  withFileTypes?: boolean;
  recursive?: boolean;
}

/** Options for `readFile` / `writeFile` / `appendFile`. */
interface FileIOOptions extends ReadFileBufferOptions {
  encoding?: Encoding;
  mode?: OpenMode;
  flag?: string;
  flush?: boolean;
  signal?: AbortSignal;
}

/** Options for `watch`. */
interface WatchOptions {
  persistent?: boolean;
  recursive?: boolean;
  encoding?: Encoding;
  signal?: AbortSignal;
  maxQueue?: number;
  overflow?: 'ignore' | 'throw';
}

/** Result of `mkdtempDisposable`. */
interface DisposableTempDir {
  __proto__?: null;
  path: string | Buffer;
  remove(): Promise<void>;
  [SymbolAsyncDispose](): Promise<void>;
}

/** Options for `FileHandle.prototype.readableWebStream`. */
interface ReadableWebStreamOptions {
  type?: 'bytes';
  autoClose?: boolean;
}

/** Options for `FileHandle.prototype.createReadStream` / `createWriteStream`. */
interface HandleStreamOptions {
  encoding?: Encoding;
  autoClose?: boolean;
  emitClose?: boolean;
  start?: number;
  end?: number;
  highWaterMark?: number;
  flush?: boolean;
}

/**
 * Data accepted by `writeFile` / `appendFile`: string, view, or (async) iterable of those.
 */
type WriteFileData =
  | string
  | ArrayBufferView
  | Iterable<string | ArrayBufferView>
  | AsyncIterable<string | ArrayBufferView>;

function handleErrorFromBinding(error: unknown): Promise<never> {
  if (typeof error === 'object' && error !== null) {
    ErrorCaptureStackTrace(error, handleErrorFromBinding);
  }
  return PromiseReject(error);
}

class FileHandle extends EventEmitter {
  #brandCheck = undefined;
  declare [kHandle]: FileHandleBinding | undefined;
  declare [kFd]: number;
  declare [kRefs]: number;
  declare [kClosePromise]: Promise<void> | null | undefined;
  declare [kCloseReason]: string | undefined;
  declare [kCloseResolve]: (() => void) | undefined;
  declare [kCloseReject]: ((reason?: unknown) => void) | undefined;
  declare [kLocked]: boolean | undefined;
  // Only with `--experimental-stream-iter`.
  declare pull?: (...args: unknown[]) => AsyncBatches;
  declare pullSync?: (...args: unknown[]) => SyncBatches;
  declare writer?: (options?: FileWriterOptions) => FileWriter;

  static isFileHandle(value: unknown): value is FileHandle {
    return value != null && typeof value === 'object' && #brandCheck in value;
  }

  constructor(filehandle: FileHandleBinding | undefined) {
    super();
    this[kHandle] = filehandle;
    this[kFd] = filehandle ? filehandle.fd : -1;

    this[kRefs] = 1;
    this[kClosePromise] = null;
  }

  getAsyncId(): number {
    return this[kHandle]!.getAsyncId();
  }

  get fd(): number {
    return this[kFd];
  }

  appendFile(data: WriteFileData, options?: FileIOOptions | Encoding): Promise<void> {
    return fsCall(writeFile, this, data, options);
  }

  chmod(mode: OpenMode): Promise<void> {
    return fsCall(fchmod, this, mode);
  }

  chown(uid: number, gid: number): Promise<void> {
    return fsCall(fchown, this, uid, gid);
  }

  datasync(): Promise<void> {
    return fsCall(fdatasync, this);
  }

  sync(): Promise<void> {
    return fsCall(fsync, this);
  }

  read(
    buffer?: ArrayBufferView | FileHandleReadOptions | null,
    offset?: number | FileHandleReadOptions | null,
    length?: number | null,
    position?: number | bigint | null,
  ): Promise<FileReadResult> {
    return fsCall(read, this, buffer, offset, length, position);
  }

  readv(buffers: ArrayBufferView[], position?: number | null): Promise<FileReadvResult> {
    return fsCall(readv, this, buffers, position);
  }

  readFile(options?: FileIOOptions | Encoding): Promise<string | Buffer | ArrayBufferView> {
    return fsCall(readFile, this, options);
  }

  readLines(options?: HandleStreamOptions): unknown {
    const Interface = lazyReadlineInterface();
    return new Interface({
      input: this.createReadStream(options),
      crlfDelay: Infinity,
    });
  }

  stat(options?: StatOptions): Promise<StatsInstance | BigIntStatsInstance> {
    return fsCall(fstat, this, options);
  }

  truncate(len = 0): Promise<void> {
    return fsCall(ftruncate, this, len);
  }

  utimes(atime: TimeLike, mtime: TimeLike): Promise<void> {
    return fsCall(futimes, this, atime, mtime);
  }

  write(
    buffer: ArrayBufferView | string,
    offset?: number | FileHandleWriteOptions | null,
    length?: number | Encoding,
    position?: number | bigint | null,
  ): Promise<FileWriteResult<ArrayBufferView | string>> {
    return fsCall(write, this, buffer, offset, length, position);
  }

  writev(buffers: ArrayBufferView[], position?: number | null): Promise<FileWritevResult> {
    return fsCall(writev, this, buffers, position);
  }

  writeFile(data: WriteFileData, options?: FileIOOptions | Encoding): Promise<void> {
    return fsCall(writeFile, this, data, options);
  }

  close = (): Promise<void> => {
    if (this[kFd] === -1) {
      return PromiseResolve();
    }

    if (this[kClosePromise]) {
      return this[kClosePromise];
    }

    this[kRefs]--;
    if (this[kRefs] === 0) {
      this[kFd] = -1;
      this[kClosePromise] = SafePromisePrototypeFinally(
        this[kHandle]!.close(),
        () => { this[kClosePromise] = undefined; },
      );
    } else {
      this[kClosePromise] = SafePromisePrototypeFinally(
        new Promise<void>((resolve, reject) => {
          this[kCloseResolve] = resolve;
          this[kCloseReject] = reject;
        }), () => {
          this[kClosePromise] = undefined;
          this[kCloseReject] = undefined;
          this[kCloseResolve] = undefined;
        },
      );
    }

    this.emit('close');
    return this[kClosePromise];
  };

  [kCloseSync](): void {
    if (this[kFd] === -1) return;
    if (this[kClosePromise]) {
      throw new ERR_INVALID_STATE('The FileHandle is closing');
    }
    this[kFd] = -1;
    this[kHandle]!.closeSync();
    this.emit('close');
  }

  async [SymbolAsyncDispose](): Promise<void> {
    await this.close();
  }

  [kTransfer](): Transferred {
    if (this[kClosePromise] || this[kRefs] > 1) {
      throw new DOMException('Cannot transfer FileHandle while in use',
                             'DataCloneError');
    }

    const handle = this[kHandle];
    this[kFd] = -1;
    this[kCloseReason] = 'The FileHandle has been transferred';
    this[kHandle] = undefined;
    this[kRefs] = 0;

    return {
      data: { handle },
      deserializeInfo: 'internal/fs/promises:FileHandle',
    };
  }

  [kTransferList](): unknown[] {
    return [ this[kHandle] ];
  }

  [kDeserialize]({ handle }: { handle: FileHandleBinding }): void {
    this[kHandle] = handle;
    this[kFd] = handle.fd;
  }

  [kReceiver](): FileHandle | undefined {
    return #brandCheck in this ? new FileHandle(undefined) : undefined;
  }

  readableWebStream(options: ReadableWebStreamOptions = kEmptyObject): unknown {
    if (this[kFd] === -1)
      throw new ERR_INVALID_STATE('The FileHandle is closed');
    if (this[kClosePromise])
      throw new ERR_INVALID_STATE('The FileHandle is closing');
    if (this[kLocked])
      throw new ERR_INVALID_STATE('The FileHandle is locked');
    this[kLocked] = true;

    validateObject(options, 'options');
    const {
      type = 'bytes',
      autoClose = false,
    } = options;

    validateBoolean(autoClose, 'options.autoClose');

    if (type !== 'bytes') {
      process.emitWarning(
        'A non-"bytes" options.type has no effect. A byte-oriented steam is ' +
        'always created.',
        'ExperimentalWarning',
      );
    }

    const readFn = FunctionPrototypeBind(this.read, this);
    const ondone = async (): Promise<void> => {
      this[kUnref]();
      if (autoClose) await this.close();
    };

    const ReadableStream = lazyReadableStream();
    const readable = new ReadableStream({
      type: 'bytes',
      autoAllocateChunkSize: 16384,

      async pull(controller: {
        byobRequest: { view: ArrayBufferView; respond(n: number): void };
        close(): void;
      }) {
        const view = controller.byobRequest.view;
        const { bytesRead } = await readFn(view, 0, view.byteLength);

        if (bytesRead === 0) {
          controller.close();
          await ondone();
        }

        controller.byobRequest.respond(bytesRead);
      },

      async cancel() {
        await ondone();
      },
    });

    const { readableStreamCancel } = loadReadableStream();
    this[kRef]();
    this.once('close', () => {
      readableStreamCancel(readable);
    });

    return readable;
  }

  createReadStream(options?: HandleStreamOptions): unknown {
    const { ReadStream } = lazyFsStreams();
    return new ReadStream(undefined, { ...options, fd: this });
  }

  createWriteStream(options?: HandleStreamOptions): unknown {
    const { WriteStream } = lazyFsStreams();
    return new WriteStream(undefined, { ...options, fd: this });
  }

  [kRef](): void {
    this[kRefs]++;
  }

  [kUnref](): void {
    this[kRefs]--;
    if (this[kRefs] === 0) {
      this[kFd] = -1;
      PromisePrototypeThen(
        this[kHandle]!.close(),
        this[kCloseResolve],
        this[kCloseReject],
      );
    }
  }
}

/** What `internal/fs/iter` needs of this module. */
export interface HandleParts {
  readonly handleErrorFromBinding: (error: unknown) => Promise<never>;
  readonly kClosePromise: typeof kClosePromise;
  readonly kCloseSync: typeof kCloseSync;
  readonly kFd: typeof kFd;
  readonly kLocked: typeof kLocked;
  readonly kRef: typeof kRef;
  readonly kUnref: typeof kUnref;
}

if (getOptionValue('--experimental-stream-iter')) {
  const loadIter = loadFor(['--experimental-stream-iter'], () => require('node:internal/fs/iter') as typeof import('node:internal/fs/iter'));
  const { addIterableMethods } = loadIter();
  addIterableMethods(FileHandle, {
    handleErrorFromBinding, kClosePromise, kCloseSync, kFd, kLocked, kRef, kUnref,
  });
}

async function handleFdClose<T>(
  fileOpPromise: Promise<T>,
  closeFunc: () => Promise<void>,
): Promise<T> {
  return PromisePrototypeThen(
    fileOpPromise,
    (result) => PromisePrototypeThen(closeFunc(), () => result),
    (opError) =>
      PromisePrototypeThen(
        closeFunc(),
        () => PromiseReject(opError),
        (closeError) => PromiseReject(aggregateTwoErrors(closeError, opError)),
      ),
  );
}

async function handleFdSync<T>(
  fileOpPromise: Promise<T>,
  handle: FileHandle,
): Promise<T> {
  return PromisePrototypeThen(
    fileOpPromise,
    (result) => PromisePrototypeThen(
      handle.sync(),
      () => result,
      (syncError) => PromiseReject(syncError),
    ),
    (opError) => PromiseReject(opError),
  );
}

async function fsCall<A extends unknown[], R>(
  fn: (handle: FileHandle, ...args: A) => Promise<R>,
  handle: FileHandle,
  ...args: A
): Promise<R> {
  assert(handle[kRefs] !== undefined,
         'handle must be an instance of FileHandle');

  if (handle.fd === -1) {
    const err = new Error(handle[kCloseReason] ?? 'file closed') as ErrnoException;
    err.code = 'EBADF';
    err.syscall = fn.name;
    throw err;
  }

  try {
    handle[kRef]();
    return await ReflectApply(fn, undefined, [handle, ...args]);
  } finally {
    handle[kUnref]();
  }
}

function checkAborted(signal: AbortSignal | undefined): void {
  if (signal?.aborted)
    throw new AbortError(undefined, { cause: signal.reason });
}

function rejectWithReason(signal: AbortSignal, reject: (reason?: unknown) => void): () => void {
  return () => {
    reject(new AbortError(undefined, { cause: signal.reason }));
  };
}

async function raceWithSignal<T>(opPromise: Promise<T>, signal: AbortSignal | undefined): Promise<T> {
  if (!signal) return opPromise;
  const { promise: abortPromise, reject } = PromiseWithResolvers<never>();
  const disposable = EventEmitter.addAbortListener(signal, rejectWithReason(signal, reject));
  try {
    return await SafePromiseRace<T>([opPromise, abortPromise]);
  } finally {
    disposable[SymbolDispose]();
  }
}

function isCustomIterable(obj: unknown): obj is Iterable<string | ArrayBufferView> | AsyncIterable<string | ArrayBufferView> {
  return isIterable(obj) && !isArrayBufferView(obj) && typeof obj !== 'string';
}

async function writeFileHandle(
  filehandle: FileHandle,
  data: ArrayBufferView | Iterable<string | ArrayBufferView> | AsyncIterable<string | ArrayBufferView>,
  signal: AbortSignal | undefined,
  encoding: Encoding,
): Promise<void> {
  checkAborted(signal);
  if (isCustomIterable(data)) {
    for await (const buf of data) {
      checkAborted(signal);
      const toWrite: ArrayBufferView =
        isArrayBufferView(buf) ? buf : Buffer.from(buf, encoding || 'utf8');
      let remaining = toWrite.byteLength;
      while (remaining > 0) {
        const writeSize = MathMin(kWriteFileMaxChunkSize, remaining);
        const { bytesWritten } = await write(
          filehandle, toWrite, toWrite.byteLength - remaining, writeSize);
        remaining -= bytesWritten;
        checkAborted(signal);
      }
    }
    return;
  }
  let view = new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  let remaining = view.byteLength;
  if (remaining === 0) return;
  do {
    checkAborted(signal);
    const { bytesWritten } =
      await write(filehandle, view, 0,
                  MathMin(kWriteFileMaxChunkSize, view.byteLength));
    remaining -= bytesWritten;
    view = new Uint8Array(
      view.buffer,
      view.byteOffset + bytesWritten,
      view.byteLength - bytesWritten,
    );
  } while (remaining > 0);
}

async function readFileHandleWithUserBuffer(
  filehandle: FileHandle,
  options: FileIOOptions,
  size: number,
): Promise<string | ArrayBufferView> {
  const signal = options?.signal;
  const encoding = options?.encoding;
  const buffer = getReadFileBuffer(options, size)!;
  const byteLengthName = getReadFileBufferByteLengthName(options);
  let totalRead = 0;

  while (totalRead < buffer.byteLength) {
    checkAborted(signal);

    const length = size === 0 ?
      buffer.byteLength - totalRead :
      MathMin(size - totalRead, kReadFileBufferLength);

    const bytesRead = (await PromisePrototypeThen(
      binding.read(filehandle.fd, buffer, totalRead, length, -1, kUsePromises),
      undefined,
      handleErrorFromBinding,
    )) ?? 0;

    totalRead += bytesRead;

    if (bytesRead === 0 || totalRead === size) {
      const result = buffer.subarray(0, totalRead);
      return encoding ? result.toString(encoding) : result;
    }
  }

  if (size === 0) {
    checkAborted(signal);

    const extraBuffer = Buffer.allocUnsafeSlow(1);
    const bytesRead = (await PromisePrototypeThen(
      binding.read(filehandle.fd, extraBuffer, 0, 1, -1, kUsePromises),
      undefined,
      handleErrorFromBinding,
    )) ?? 0;

    if (bytesRead !== 0) {
      throw new ERR_INVALID_ARG_VALUE(
        byteLengthName,
        buffer.byteLength,
        'is too small to contain the entire file',
      );
    }
  }

  return encoding ? buffer.toString(encoding) : buffer.subarray(0, totalRead);
}

async function readFileHandle(
  filehandle: FileHandle,
  options: FileIOOptions,
  knownRegularFileSize?: number,
): Promise<string | Buffer | ArrayBufferView> {
  const signal = options?.signal;
  const encoding = options?.encoding;
  const decoder = encoding ? new StringDecoder(encoding) : undefined;

  checkAborted(signal);

  let size = 0;
  let length = 0;
  if (knownRegularFileSize !== undefined) {
    size = knownRegularFileSize;
    length = encoding ? MathMin(size, kReadFileBufferLength) : size;
  } else {
    const statFields = await PromisePrototypeThen(
      binding.fstat(filehandle.fd, false, kUsePromises),
      undefined,
      handleErrorFromBinding,
    );

    checkAborted(signal);

    if ((Number(statFields[1/* mode */]) & S_IFMT) === S_IFREG) {
      size = Number(statFields[8/* size */]);
      length = encoding ? MathMin(size, kReadFileBufferLength) : size;
    }
  }
  if (length === 0) {
    length = kReadFileUnknownBufferLength;
  }

  if (size > kIoMaxLength)
    throw new ERR_FS_FILE_TOO_LARGE(size);

  if (options.buffer !== undefined) {
    return readFileHandleWithUserBuffer(filehandle, options, size);
  }

  let totalRead = 0;
  const noSize = size === 0;
  let buffer = Buffer.allocUnsafeSlow(length);
  let result = '';
  let offset = 0;
  let buffers: Buffer[] | undefined;
  const chunkedRead = length > kReadFileBufferLength;

  while (true) {
    checkAborted(signal);

    if (chunkedRead) {
      length = MathMin(size - totalRead, kReadFileBufferLength);
    }

    const bytesRead = (await PromisePrototypeThen(
      binding.read(filehandle.fd, buffer, offset, length, -1, kUsePromises),
      undefined,
      handleErrorFromBinding,
    )) ?? 0;
    totalRead += bytesRead;

    if (bytesRead === 0 ||
        totalRead === size ||
        (bytesRead !== buffer.length && !chunkedRead && !noSize)) {
      const singleRead = bytesRead === totalRead;

      const bytesToCheck = chunkedRead ? totalRead : bytesRead;

      if (bytesToCheck !== buffer.length) {
        buffer = buffer.subarray(0, bytesToCheck);
      }

      if (!encoding) {
        if (noSize && !singleRead) {
          ArrayPrototypePush(buffers!, buffer);
          return Buffer.concat(buffers!, totalRead);
        }
        return buffer;
      }

      if (singleRead) {
        return buffer.toString(encoding);
      }
      result += decoder!.end(buffer);
      return result;
    }
    const readBuffer = bytesRead !== buffer.length ?
      buffer.subarray(0, bytesRead) :
      buffer;
    if (encoding) {
      result += decoder!.write(readBuffer);
    } else if (size !== 0) {
      offset = totalRead;
    } else {
      buffers ??= [];
      ArrayPrototypePush(buffers, readBuffer);
      buffer = Buffer.allocUnsafeSlow(kReadFileUnknownBufferLength);
    }
  }
}

// All of the functions are defined as async in order to ensure that errors
// thrown cause promise rejections rather than being thrown synchronously.
async function access(path: PathLike, mode = F_OK): Promise<void> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.access(path, mode);
    if (promise !== undefined) { await promise; return; }
  }
  return await PromisePrototypeThen(
    binding.access(getValidatedPath(path), mode, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function cp(src: PathLike, dest: PathLike, options?: Partial<CpOptions>): Promise<void> {
  const opts = validateCpOptions(options);
  const validatedSrc = getValidatedPath(src, 'src');
  const validatedDest = getValidatedPath(dest, 'dest');
  return lazyLoadCpPromises()(validatedSrc, validatedDest, opts);
}

async function copyFile(src: PathLike, dest: PathLike, mode = 0): Promise<void> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.copyFile(src, dest, mode);
    if (promise !== undefined) { await promise; return; }
  }
  return await PromisePrototypeThen(
    binding.copyFile(
      getValidatedPath(src, 'src'),
      getValidatedPath(dest, 'dest'),
      mode,
      kUsePromises,
    ),
    undefined,
    handleErrorFromBinding,
  );
}

async function open(path: PathLike, flags?: OpenMode, mode?: OpenMode): Promise<FileHandle> {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.promisesOpen(path, flags as string | number, mode as number);
    if (result !== undefined) return result;
  }
  const validatedPath = getValidatedPath(path);
  const flagsNumber = stringToFlags(flags);
  const parsedMode = parseFileMode(mode, 'mode', 0o666);
  return new FileHandle(await PromisePrototypeThen(
    binding.openFileHandle(validatedPath, flagsNumber, parsedMode, kUsePromises),
    undefined,
    handleErrorFromBinding,
  ));
}

async function read(
  handle: FileHandle,
  bufferOrParams?: ArrayBufferView | FileHandleReadOptions | null,
  offset?: number | FileHandleReadOptions | null,
  length?: number | null,
  position?: number | bigint | null,
): Promise<FileReadResult> {
  let buffer: ArrayBufferView;
  if (!isArrayBufferView(bufferOrParams)) {
    if (bufferOrParams !== undefined) {
      validateObject(bufferOrParams, 'options', kValidateObjectAllowNullable);
    }
    const opts: FileHandleReadOptions = bufferOrParams ?? kEmptyObject;
    buffer = opts.buffer ?? Buffer.alloc(16384);
    offset = opts.offset ?? 0;
    length = opts.length ?? (buffer.byteLength - (typeof offset === 'number' ? offset : 0));
    position = opts.position ?? null;

    validateBuffer(buffer);
  } else {
    buffer = bufferOrParams;
  }

  let numOffset: number;
  if (offset !== null && typeof offset === 'object') {
    const opts = offset;
    const rawOffset = opts.offset ?? 0;
    numOffset = rawOffset;
    length = opts.length ?? (buffer.byteLength - rawOffset);
    position = opts.position ?? null;
  } else if (offset == null) {
    numOffset = 0;
  } else {
    validateInteger(offset, 'offset', 0);
    numOffset = offset;
  }

  // Re-validate in case opts.offset was not an integer.
  validateInteger(numOffset, 'offset', 0);

  let numLength = length ?? (buffer.byteLength - numOffset);
  numLength |= 0;

  let validatedPosition: number | bigint;
  if (position == null) {
    validatedPosition = -1;
  } else {
    validatePosition(position, 'position', numLength);
    validatedPosition = position;
  }

  if (numLength === 0)
    return { __proto__: null, bytesRead: numLength, buffer };

  if (buffer.byteLength === 0) {
    throw new ERR_INVALID_ARG_VALUE('buffer', buffer,
                                    'is empty and cannot be written');
  }

  validateOffsetLengthRead(numOffset, numLength, buffer.byteLength);

  const bytesRead = (await PromisePrototypeThen(
    binding.read(handle.fd, buffer, numOffset, numLength, validatedPosition, kUsePromises),
    undefined,
    handleErrorFromBinding,
  )) || 0;

  return { __proto__: null, bytesRead, buffer };
}

async function readv(
  handle: FileHandle,
  buffers: ArrayBufferView[],
  position?: number | null,
): Promise<FileReadvResult> {
  validateBufferArray(buffers);

  if (typeof position !== 'number')
    position = null;

  const bytesRead = (await PromisePrototypeThen(
    binding.readBuffers(handle.fd, buffers, position, kUsePromises),
    undefined,
    handleErrorFromBinding,
  )) || 0;
  return { __proto__: null, bytesRead, buffers };
}

async function write(
  handle: FileHandle,
  buffer: ArrayBufferView | string,
  offsetOrOptions?: number | FileHandleWriteOptions | null,
  length?: number | Encoding,
  position?: number | bigint | null,
): Promise<FileWriteResult<ArrayBufferView | string>> {
  if (isArrayBufferView(buffer) && buffer.byteLength === 0)
    return { __proto__: null, bytesWritten: 0, buffer };

  if (isArrayBufferView(buffer)) {
    let offset: number | null | undefined;
    let numLength: number | null | undefined = typeof length === 'number' ? length : undefined;
    if (typeof offsetOrOptions === 'object') {
      const opts: FileHandleWriteOptions = offsetOrOptions ?? kEmptyObject;
      offset = opts.offset ?? 0;
      numLength = opts.length ?? (buffer.byteLength - (offset ?? 0));
      position = opts.position ?? null;
    } else {
      offset = offsetOrOptions;
    }

    let numOffset: number;
    if (offset == null) {
      numOffset = 0;
    } else {
      validateInteger(offset, 'offset', 0);
      numOffset = offset;
    }
    if (typeof numLength !== 'number')
      numLength = buffer.byteLength - numOffset;
    if (typeof position !== 'number')
      position = null;
    validateOffsetLengthWrite(numOffset, numLength, buffer.byteLength);
    const bytesWritten =
      (await PromisePrototypeThen(
        binding.writeBuffer(handle.fd, buffer, numOffset,
                            numLength, position, kUsePromises),
        undefined,
        handleErrorFromBinding,
      )) || 0;
    return { __proto__: null, bytesWritten, buffer };
  }

  validateStringAfterArrayBufferView(buffer, 'buffer');
  const encoding: Encoding = typeof length === 'string' || length == null ? length : undefined;
  validateEncoding(buffer, encoding);
  const strPos: number | null | undefined = typeof offsetOrOptions === 'number' ? offsetOrOptions : null;
  const bytesWritten = (await PromisePrototypeThen(
    binding.writeString(handle.fd, buffer, strPos, encoding, kUsePromises),
    undefined,
    handleErrorFromBinding,
  )) || 0;
  return { __proto__: null, bytesWritten, buffer };
}

async function writev(
  handle: FileHandle,
  buffers: ArrayBufferView[],
  position?: number | null,
): Promise<FileWritevResult> {
  validateBufferArray(buffers);

  if (typeof position !== 'number')
    position = null;

  if (buffers.length === 0) {
    return { __proto__: null, bytesWritten: 0, buffers };
  }

  const bytesWritten = (await PromisePrototypeThen(
    binding.writeBuffers(handle.fd, buffers, position, kUsePromises),
    undefined,
    handleErrorFromBinding,
  )) || 0;
  return { __proto__: null, bytesWritten, buffers };
}

async function rename(oldPath: PathLike, newPath: PathLike): Promise<void> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.rename(oldPath, newPath);
    if (promise !== undefined) { await promise; return; }
  }
  const from = getValidatedPath(oldPath, 'oldPath');
  const to = getValidatedPath(newPath, 'newPath');
  return await PromisePrototypeThen(
    binding.rename(from, to, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function truncate(path: PathLike, len = 0): Promise<void> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.truncate(path, len);
    if (promise !== undefined) { await promise; return; }
  }
  const fd = await open(path, 'r+');
  return handleFdClose(ftruncate(fd, len), fd.close);
}

async function ftruncate(handle: FileHandle, len = 0): Promise<void> {
  validateInteger(len, 'len');
  len = MathMax(0, len);
  return await PromisePrototypeThen(
    binding.ftruncate(handle.fd, len, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function rm(path: PathLike, options?: Partial<RmOptions>): Promise<void> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.rm(path, options);
    if (promise !== undefined) { await promise; return; }
  }
  const validatedPath = getValidatedPath(path);
  const validatedOptions = await validateRmOptionsPromise(validatedPath, options, false);
  return lazyRimRaf()(validatedPath, validatedOptions);
}

async function rmdir(path: PathLike, options?: { recursive?: unknown; maxRetries?: number; retryDelay?: number }): Promise<void> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.rmdir(path);
    if (promise !== undefined) { await promise; return; }
  }
  const validatedPath = getValidatedPath(path);

  if (options?.recursive !== undefined) {
    throw new ERR_INVALID_ARG_VALUE(
      'options.recursive',
      options.recursive,
      'is no longer supported',
    );
  }

  validateRmdirOptions(options);

  return await PromisePrototypeThen(
    binding.rmdir(validatedPath, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function fdatasync(handle: FileHandle): Promise<void> {
  if (permission.isEnabled()) {
    throw new ERR_ACCESS_DENIED('fdatasync API is disabled when Permission Model is enabled.');
  }
  return await PromisePrototypeThen(
    binding.fdatasync(handle.fd, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function fsync(handle: FileHandle): Promise<void> {
  if (permission.isEnabled()) {
    throw new ERR_ACCESS_DENIED('fsync API is disabled when Permission Model is enabled.');
  }
  return await PromisePrototypeThen(
    binding.fsync(handle.fd, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function mkdir(path: PathLike, options?: MkdirOptions | OpenMode): Promise<string | undefined> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.mkdir(path, options as VfsOptions);
    if (promise !== undefined) return (await promise).result as string | undefined;
  }
  let opts: MkdirOptions;
  if (typeof options === 'number' || typeof options === 'string') {
    opts = { mode: options };
  } else {
    opts = options || kEmptyObject;
  }
  const {
    recursive = false,
    mode = 0o777,
  } = opts;
  const validatedPath = getValidatedPath(path);
  validateBoolean(recursive, 'options.recursive');

  return await PromisePrototypeThen(
    binding.mkdir(
      validatedPath,
      parseFileMode(mode, 'mode', 0o777),
      recursive,
      kUsePromises,
    ),
    undefined,
    handleErrorFromBinding,
  );
}

async function readdirRecursive(
  basePath: ValidatedPath,
  options: ReaddirOptions,
): Promise<(Dirent | string | Buffer)[]> {
  const context = recursiveReaddirContext(basePath, !!options.withFileTypes, options.encoding);
  for (let i = 0; i < context.dirs.length; i++) {
    const dir = context.dirs[i];
    const result = await PromisePrototypeThen(
      binding.readdir(dir, 'utf8', true, kUsePromises),
      undefined,
      handleErrorFromBinding,
    );
    collectRecursiveReaddirResult(dir, context.prefixes[i], result, context);
  }
  return context.results;
}

async function readdir(
  path: PathLike,
  options?: ReaddirOptions | Encoding,
): Promise<(Dirent | DirentName)[]> {
  const opts: ReaddirOptions = copyObject(getOptions<ReaddirOptions>(options));
  const validatedPath = getValidatedPath(path);
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.readdir(validatedPath, opts as VfsOptions);
    if (promise !== undefined) return await promise;
  }

  if (opts.recursive) {
    return readdirRecursive(validatedPath, opts);
  }
  if (opts.withFileTypes) {
    const result = await PromisePrototypeThen(
      binding.readdir(validatedPath, opts.encoding, true, kUsePromises),
      undefined,
      handleErrorFromBinding,
    );
    return getDirectoryEntriesPromise(validatedPath, result);
  }
  return await PromisePrototypeThen(
    binding.readdir(validatedPath, opts.encoding, false, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function readlink(path: PathLike, options?: BaseOptions | Encoding): Promise<string | Buffer> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.readlink(path, options as VfsOptions);
    if (promise !== undefined) return await promise;
  }
  const opts = getOptions(options);
  const validatedPath = getValidatedPath(path, 'oldPath');
  return await PromisePrototypeThen(
    binding.readlink(validatedPath, opts.encoding, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function symlink(target: PathLike, path: PathLike, type?: string | null): Promise<void> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.symlink(target, path, type as string);
    if (promise !== undefined) { await promise; return; }
  }
  validateOneOf(type, 'type', ['dir', 'file', 'junction', null, undefined]);
  if (isWindows && type == null) {
    try {
      const absoluteTarget = pathModule.resolve(`${path}`, '..', `${target}`);
      type = (await stat(absoluteTarget))!.isDirectory() ? 'dir' : 'file';
    } catch {
      type = 'file';
    }
  }

  // Due to the nature of Node.js runtime, symlinks has different edge cases that can bypass
  // the permission model security guarantees. Thus, this API is disabled unless fs.read
  // and fs.write permission has been given.
  if (permission.isEnabled() && !permission.has('fs') &&
      !permission.isAuditMode()) {
    throw new ERR_ACCESS_DENIED('fs.symlink API requires full fs.read and fs.write permissions.');
  }

  const validatedTarget = getValidatedPath(target, 'target');
  const validatedPath = getValidatedPath(path);
  return await PromisePrototypeThen(
    binding.symlink(
      preprocessSymlinkDestination(validatedTarget, type, validatedPath),
      validatedPath,
      stringToSymlinkType(type) ?? 0,
      kUsePromises,
    ),
    undefined,
    handleErrorFromBinding,
  );
}

async function fstat(
  handle: FileHandle,
  options: StatOptions = { __proto__: null, bigint: false },
): Promise<StatsInstance | BigIntStatsInstance> {
  validateObject(options, 'options');
  const { signal } = options;
  if (signal !== undefined) validateAbortSignal(signal, 'options.signal');
  checkAborted(signal);
  const result = await raceWithSignal(
    PromisePrototypeThen(
      binding.fstat(handle.fd, options.bigint, kUsePromises),
      undefined,
      handleErrorFromBinding,
    ),
    signal,
  );
  return getStatsFromBinding(result);
}

async function lstat(
  path: PathLike,
  options: StatOptions = { __proto__: null, bigint: false },
): Promise<StatsInstance | BigIntStatsInstance> {
  validateObject(options, 'options');
  const { signal } = options;
  if (signal !== undefined) validateAbortSignal(signal, 'options.signal');
  checkAborted(signal);
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.lstat(path, options);
    if (promise !== undefined) return await promise;
  }
  const validatedPath = getValidatedPath(path);
  if (permission.isEnabled() && !permission.has('fs.read', validatedPath) &&
      !permission.isAuditMode()) {
    const resource = pathModule.toNamespacedPath(
      typeof validatedPath === 'string' ? validatedPath : Buffer.from(validatedPath).toString());
    throw new ERR_ACCESS_DENIED('Access to this API has been restricted', 'FileSystemRead', resource);
  }
  const result = await raceWithSignal(
    PromisePrototypeThen(
      binding.lstat(validatedPath, options.bigint, kUsePromises),
      undefined,
      handleErrorFromBinding,
    ),
    signal,
  );
  return getStatsFromBinding(result);
}

async function stat(
  path: PathLike,
  options: StatOptions = { __proto__: null, bigint: false, throwIfNoEntry: true },
): Promise<StatsInstance | BigIntStatsInstance | undefined> {
  validateObject(options, 'options');
  const { signal } = options;
  if (signal !== undefined) validateAbortSignal(signal, 'options.signal');
  checkAborted(signal);
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.stat(path, options);
    if (promise !== undefined) return await promise;
  }
  const result = await raceWithSignal(
    PromisePrototypeThen(
      binding.stat(getValidatedPath(path), options.bigint, kUsePromises, options.throwIfNoEntry),
      undefined,
      handleErrorFromBinding,
    ),
    signal,
  );

  // Binding will resolve undefined if UV_ENOENT or UV_ENOTDIR and throwIfNoEntry is false
  if (!options.throwIfNoEntry && result === undefined) return undefined;

  return getStatsFromBinding(result!);
}

async function statfs(
  path: PathLike,
  options: StatOptions = { __proto__: null, bigint: false },
): Promise<StatFs<number | bigint>> {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.statfs(path, options);
    if (result !== undefined) return result as object as StatFs;
  }
  const result = await PromisePrototypeThen(
    binding.statfs(getValidatedPath(path), options.bigint, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
  return getStatFsFromBinding(result);
}

async function link(existingPath: PathLike, newPath: PathLike): Promise<void> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.link(existingPath, newPath);
    if (promise !== undefined) { await promise; return; }
  }
  const from = getValidatedPath(existingPath, 'existingPath');
  const to = getValidatedPath(newPath, 'newPath');
  return await PromisePrototypeThen(
    binding.link(from, to, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function unlink(path: PathLike): Promise<void> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.unlink(path);
    if (promise !== undefined) { await promise; return; }
  }
  return await PromisePrototypeThen(
    binding.unlink(getValidatedPath(path), kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function fchmod(handle: FileHandle, mode: OpenMode): Promise<void> {
  if (permission.isEnabled()) {
    throw new ERR_ACCESS_DENIED('fchmod API is disabled when Permission Model is enabled.');
  }
  const parsedMode = parseFileMode(mode, 'mode');
  return await PromisePrototypeThen(
    binding.fchmod(handle.fd, parsedMode, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function chmod(path: PathLike, mode: OpenMode): Promise<void> {
  const validatedPath = getValidatedPath(path);
  const parsedMode = parseFileMode(mode, 'mode');
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.chmod(validatedPath, parsedMode);
    if (promise !== undefined) { await promise; return; }
  }
  return await PromisePrototypeThen(
    binding.chmod(validatedPath, parsedMode, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function lchmod(path: PathLike, mode: OpenMode): Promise<void> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.lchmod(path, mode as number);
    if (promise !== undefined) { await promise; return; }
  }
  if (O_SYMLINK === undefined)
    throw new ERR_METHOD_NOT_IMPLEMENTED('lchmod()');

  const fd = await open(path, O_WRONLY | O_SYMLINK);
  return handleFdClose(fchmod(fd, mode), fd.close);
}

async function lchown(path: PathLike, uid: number, gid: number): Promise<void> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.lchown(path, uid, gid);
    if (promise !== undefined) { await promise; return; }
  }
  const validatedPath = getValidatedPath(path);
  validateInteger(uid, 'uid', -1, kMaxUserId);
  validateInteger(gid, 'gid', -1, kMaxUserId);
  return await PromisePrototypeThen(
    binding.lchown(validatedPath, uid, gid, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function fchown(handle: FileHandle, uid: number, gid: number): Promise<void> {
  validateInteger(uid, 'uid', -1, kMaxUserId);
  validateInteger(gid, 'gid', -1, kMaxUserId);
  if (permission.isEnabled()) {
    throw new ERR_ACCESS_DENIED('fchown API is disabled when Permission Model is enabled.');
  }
  return await PromisePrototypeThen(
    binding.fchown(handle.fd, uid, gid, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function chown(path: PathLike, uid: number, gid: number): Promise<void> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.chown(path, uid, gid);
    if (promise !== undefined) { await promise; return; }
  }
  const validatedPath = getValidatedPath(path);
  validateInteger(uid, 'uid', -1, kMaxUserId);
  validateInteger(gid, 'gid', -1, kMaxUserId);
  return await PromisePrototypeThen(
    binding.chown(validatedPath, uid, gid, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function utimes(path: PathLike, atime: TimeLike, mtime: TimeLike): Promise<void> {
  const validatedPath = getValidatedPath(path);
  const a = toUnixTimestamp(atime);
  const m = toUnixTimestamp(mtime);
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.utimes(validatedPath, a, m);
    if (promise !== undefined) { await promise; return; }
  }
  return await PromisePrototypeThen(
    binding.utimes(validatedPath, a, m, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function futimes(handle: FileHandle, atime: TimeLike, mtime: TimeLike): Promise<void> {
  if (permission.isEnabled()) {
    throw new ERR_ACCESS_DENIED('futimes API is disabled when Permission Model is enabled.');
  }
  const a = toUnixTimestamp(atime, 'atime');
  const m = toUnixTimestamp(mtime, 'mtime');
  return await PromisePrototypeThen(
    binding.futimes(handle.fd, a, m, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function lutimes(path: PathLike, atime: TimeLike, mtime: TimeLike): Promise<void> {
  const validatedPath = getValidatedPath(path);
  const a = toUnixTimestamp(atime);
  const m = toUnixTimestamp(mtime);
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.lutimes(validatedPath, a, m);
    if (promise !== undefined) { await promise; return; }
  }
  return await PromisePrototypeThen(
    binding.lutimes(validatedPath, a, m, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function realpath(path: PathLike, options?: BaseOptions | Encoding): Promise<string | Buffer> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.realpath(path, options as VfsOptions);
    if (promise !== undefined) return await promise;
  }
  const opts = getOptions(options);
  return await PromisePrototypeThen(
    binding.realpath(getValidatedPath(path), opts.encoding, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function mkdtemp(prefix: PathLike, options?: BaseOptions | Encoding): Promise<string | Buffer> {
  const h = vfsState.handlers;
  if (h !== null) {
    const promise = h.mkdtemp(prefix, options as VfsOptions);
    if (promise !== undefined) return await promise;
  }
  const opts = getOptions(options);
  const validatedPrefix = getValidatedPath(prefix, 'prefix');
  warnOnNonPortableTemplate(validatedPrefix);

  return await PromisePrototypeThen(
    binding.mkdtemp(validatedPrefix, opts.encoding, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
}

async function mkdtempDisposable(
  prefix: PathLike,
  options?: BaseOptions | Encoding,
): Promise<DisposableTempDir> {
  const opts = getOptions(options);
  const validatedPrefix = getValidatedPath(prefix, 'prefix');
  warnOnNonPortableTemplate(validatedPrefix);

  const cwd = process.cwd();
  const path = await PromisePrototypeThen(
    binding.mkdtemp(validatedPrefix, opts.encoding, kUsePromises),
    undefined,
    handleErrorFromBinding,
  );
  // Stash the full path in case of process.chdir()
  const fullPath = pathModule.resolve(cwd, typeof path === 'string' ? path : path.toString());

  const remove = async (): Promise<void> => {
    const rmrf = lazyRimRaf();
    await rmrf(fullPath, {
      force: false,
      maxRetries: 0,
      recursive: true,
      retryDelay: 0,
    });
  };
  return {
    __proto__: null,
    path,
    remove,
    async [SymbolAsyncDispose]() {
      await remove();
    },
  };
}

async function writeFile(
  path: PathLike | FileHandle,
  data: WriteFileData,
  options?: FileIOOptions | Encoding,
): Promise<void> {
  const opts: FileIOOptions = getOptions(options, {
    encoding: 'utf8',
    mode: 0o666,
    flag: 'w',
    flush: false,
  });
  const flush = opts.flush ?? false;
  validateBoolean(flush, 'options.flush');
  parseFileMode(opts.mode, 'mode', 0o666);

  const flag = opts.flag || 'w';
  const h = vfsState.handlers;
  if (h !== null) {
    checkAborted(opts.signal);
    const promise = h.writeFile(path as PathLike, data as string | Uint8Array, opts as VfsOptions);
    if (promise !== undefined) { await promise; return; }
  }

  let payload: ArrayBufferView | Iterable<string | ArrayBufferView> | AsyncIterable<string | ArrayBufferView>;
  if (!isArrayBufferView(data) && !isCustomIterable(data)) {
    validateStringAfterArrayBufferView(data, 'data');
    payload = Buffer.from(data, opts.encoding || 'utf8');
  } else {
    payload = data;
  }

  validateAbortSignal(opts.signal, 'options.signal');
  if (path instanceof FileHandle)
    return writeFileHandle(path, payload, opts.signal, opts.encoding);

  checkAborted(opts.signal);

  if (!flush && isArrayBufferView(payload) && payload.byteLength <= kWriteFileMaxChunkSize) {
    const validatedPath = getValidatedPath(path);
    await writeFileInOneRoundTrip(validatedPath, stringToFlags(flag, 'options.flag'),
                                  parseFileMode(opts.mode, 'mode', 0o666), payload);
    checkAborted(opts.signal); // An abort during the write still wins.
    return;
  }

  const fd = await open(path, flag, opts.mode);
  let writeOp = writeFileHandle(fd, payload, opts.signal, opts.encoding);

  if (flush) {
    writeOp = handleFdSync(writeOp, fd);
  }

  return handleFdClose(writeOp, fd.close);
}

function writeFileInOneRoundTrip(
  path: ValidatedPath,
  flagsNumber: number,
  mode: number,
  data: ArrayBufferView,
): Promise<void> {
  return new Promise((resolve, reject) => {
    const job = new binding.WriteFileJob(path, flagsNumber, mode, data);
    job.ondone = (err) => {
      if (err != null) {
        ErrorCaptureStackTrace(err, writeFileInOneRoundTrip);
        reject(err);
      } else {
        resolve();
      }
    };
    const accessError = job.run(path);
    if (accessError !== undefined) {
      ErrorCaptureStackTrace(accessError, writeFileInOneRoundTrip);
      reject(accessError);
    }
  });
}

async function appendFile(
  path: PathLike | FileHandle,
  data: WriteFileData,
  options?: FileIOOptions | Encoding,
): Promise<void> {
  let opts: FileIOOptions = getOptions(options, { encoding: 'utf8', mode: 0o666, flag: 'a' });
  parseFileMode(opts.mode, 'mode', 0o666);
  const h = vfsState.handlers;
  if (h !== null) {
    checkAborted(opts.signal);
    const promise = h.appendFile(path as PathLike, data as string | Uint8Array, opts as VfsOptions);
    if (promise !== undefined) { await promise; return; }
  }

  opts = copyObject(opts);
  opts.flag ||= 'a';
  return writeFile(path, data, opts);
}

async function readFile(
  path: PathLike | FileHandle,
  options?: FileIOOptions | Encoding,
): Promise<string | Buffer | ArrayBufferView> {
  const h = vfsState.handlers;
  if (h !== null) {
    checkAborted((options as FileIOOptions | undefined)?.signal);
    const result = h.readFile(path as PathLike, options as VfsOptions);
    if (result !== undefined) return result;
  }
  const opts: FileIOOptions = getOptions(options, { flag: 'r' });
  validateReadFileBufferOptions(opts);
  const flag = opts.flag || 'r';

  if (path instanceof FileHandle)
    return readFileHandle(path, opts);

  checkAborted(opts.signal);

  if (opts.buffer === undefined) {
    const validatedPath = getValidatedPath(path);
    const { 0: buffer, 1: fd, 2: size } = await readFileInOneRoundTrip(validatedPath, stringToFlags(flag));
    if (fd === -1) {
      checkAborted(opts.signal); // An abort during the read still wins.
      return opts.encoding ? buffer!.toString(opts.encoding) : buffer!;
    }
    const filehandle = new FileHandle(new binding.FileHandle(fd));
    return handleFdClose(readFileHandle(filehandle, opts, size), filehandle.close);
  }

  const fd = await open(path, flag, 0o666);
  return handleFdClose(readFileHandle(fd, opts), fd.close);
}

function readFileInOneRoundTrip(
  path: ValidatedPath,
  flagsNumber: number,
): Promise<[Buffer | undefined, number, number | undefined]> {
  return new Promise((resolve, reject) => {
    const job = new binding.ReadFileJob(path, flagsNumber, kReadFileBufferLength);
    job.ondone = (err, buffer, fd, size, closeErr) => {
      const error = err ?? closeErr;
      if (error != null) {
        ErrorCaptureStackTrace(error, readFileInOneRoundTrip);
        reject(error);
      } else {
        resolve([buffer, fd, size]);
      }
    };
    const accessError = job.run(path);
    if (accessError !== undefined) {
      ErrorCaptureStackTrace(accessError, readFileInOneRoundTrip);
      reject(accessError);
    }
  });
}

async function* _watch(filename: PathLike, options: WatchOptions = kEmptyObject): AsyncGenerator<unknown> {
  const h = vfsState.handlers;
  if (h !== null) {
    const result = h.promisesWatch(filename, options);
    if (result !== undefined) {
      yield* result;
      return;
    }
  }
  validateObject(options, 'options');

  if (options.recursive != null) {
    validateBoolean(options.recursive, 'options.recursive');

    if (options.recursive && !isMacOS && !isWindows) {
      const nonNativeWatcher = require('node:internal/fs/recursive_watch') as LazyNonNativeWatcherModule;
      const { kFSWatchStart } = require('node:internal/fs/watchers') as LazyWatchersModule;
      const watcher = new nonNativeWatcher.FSWatcher(options);
      watcher[kFSWatchStart](filename);
      yield* watcher;
      return;
    }
  }

  const { watch } = require('node:internal/fs/watchers') as LazyWatchersModule;
  yield* watch(filename, options);
}

const lazyGlob = getLazy(loadFor(['glob'], () => (require('node:internal/fs/glob') as LazyGlobModule).Glob));
async function* glob(pattern: unknown, options?: unknown): AsyncGenerator<unknown> {
  const Glob = lazyGlob();
  yield* new Glob(pattern, options).glob();
}

const promisesExports = {
  access,
  copyFile,
  cp,
  glob,
  open,
  opendir,
  rename,
  truncate,
  rm,
  rmdir,
  mkdir,
  readdir,
  readlink,
  symlink,
  lstat,
  stat,
  statfs,
  link,
  unlink,
  chmod,
  lchmod,
  lchown,
  chown,
  utimes,
  lutimes,
  realpath,
  mkdtemp,
  mkdtempDisposable,
  writeFile,
  appendFile,
  readFile,
  watch: _watch,
  constants,
};

const internalFsPromises = {
  exports: promisesExports,
  FileHandle,
  kHandle,
  kLocked,
  kRef,
  kUnref,
};

export default internalFsPromises;
export { internalFsPromises as 'module.exports' };
export {
  promisesExports as exports,
  FileHandle,
  kHandle,
  kLocked,
  kRef,
  kUnref,
};
