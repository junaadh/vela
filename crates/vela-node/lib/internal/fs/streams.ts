// Ported from Node.js v26.12.1, lib/internal/fs/streams.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports, and
// omitting Windows `handleToFd` (Vela has no Windows handle binding; `windowsHandle`
// throws `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM` on non-Windows as in Node).

import { Buffer } from 'node:buffer';
import fs from 'node:fs';
import { codes } from 'node:internal/errors';
import { FileHandle, kRef, kUnref } from 'node:internal/fs/promises';
import {
  copyObject,
  getOptions,
  getValidatedFd,
  validatePath,
} from 'node:internal/fs/utils';
import type {
  Encoding,
  ErrnoException,
  OpenMode,
  PathLike,
} from 'node:internal/fs/utils';
import { errorOrDestroy } from 'node:internal/streams/destroy';
import type { Readable, ReadableOptions } from 'node:internal/streams/readable';
import type { Writable, WritableOptions } from 'node:internal/streams/writable';
import { toPathIfFileURL } from 'node:internal/url';
import {
  isWindows,
  kEmptyObject,
} from 'node:internal/util';
import {
  validateBoolean,
  validateFunction,
  validateInteger,
  validateThisInternalField,
} from 'node:internal/validators';
import { Readable as ReadableCtor, Writable as WritableCtor, finished } from 'node:stream';

const {
  Array,
  FunctionPrototypeBind,
  FunctionPrototypeCall,
  MathMin,
  ObjectDefineProperty,
  ObjectSetPrototypeOf,
  PromisePrototypeThen,
  ReflectApply,
  Symbol,
} = primordials;

const {
  ERR_FEATURE_UNAVAILABLE_ON_PLATFORM,
  ERR_INCOMPATIBLE_OPTION_PAIR,
  ERR_INVALID_ARG_TYPE,
  ERR_METHOD_NOT_IMPLEMENTED,
  ERR_MISSING_OPTION,
  ERR_OUT_OF_RANGE,
  ERR_STREAM_DESTROYED,
  ERR_SYSTEM_ERROR,
} = codes;

const kIoDone: unique symbol = Symbol('kIoDone') as typeof kIoDone;
const kIsPerformingIO: unique symbol = Symbol('kIsPerformingIO') as typeof kIsPerformingIO;
const kFs: unique symbol = Symbol('kFs') as typeof kFs;
const kHandle: unique symbol = Symbol('kHandle') as typeof kHandle;

/** Custom or default `fs` operations object accepted by ReadStream / WriteStream. */
interface FsOperations {
  open?: (
    path: string | Uint8Array,
    flags: OpenMode,
    mode: OpenMode,
    cb: (err: Error | null, fd?: number) => void,
  ) => void;
  close?: (fd: number, cb: (err?: Error | null) => void) => void;
  fsync?: (fd: number, cb: (err?: Error | null) => void) => void;
  read?: (
    fd: number,
    buf: ArrayBufferView,
    offset: number,
    length: number,
    pos: number | null | undefined,
    cb: (err: Error | null, bytesRead: number, buf: ArrayBufferView) => void,
  ) => void;
  write?: (
    fd: number,
    buf: ArrayBufferView,
    offset: number,
    length: number,
    pos: number | null | undefined,
    cb: (err: ErrnoException | null, bytesWritten: number, buf: ArrayBufferView) => void,
  ) => void;
  writev?: (
    fd: number,
    buffers: ArrayBufferView[],
    pos: number | null,
    cb: (err: ErrnoException | null, bytesWritten: number, buffers: ArrayBufferView[]) => void,
  ) => void;
}

/** Options accepted by `new ReadStream(path, options)`. */
export interface ReadStreamOptions extends ReadableOptions {
  flags?: OpenMode;
  encoding?: Encoding;
  fd?: number | FileHandle | null;
  windowsHandle?: bigint | null;
  mode?: OpenMode;
  autoClose?: boolean;
  start?: number;
  end?: number;
  fs?: FsOperations | null;
}

/** Options accepted by `new WriteStream(path, options)`. */
export interface WriteStreamOptions extends WritableOptions {
  flags?: OpenMode;
  encoding?: Encoding;
  fd?: number | FileHandle | null;
  windowsHandle?: bigint | null;
  mode?: OpenMode;
  autoClose?: boolean;
  start?: number;
  flush?: boolean;
  fs?: FsOperations | null;
}

/** Common fields on `ReadStream` and `WriteStream` used by shared helpers. */
interface FsStreamCommon {
  fd: number | null;
  path?: string | Uint8Array;
  flags?: OpenMode;
  mode?: OpenMode;
  flush?: boolean;
  open?: () => void;
  close(cb?: (err?: Error | null) => void): void;
  emit(event: string | symbol, ...args: unknown[]): boolean;
  [kFs]: FsOperations;
  [kHandle]?: FileHandle;
  [kIsPerformingIO]: boolean;
}

export interface ReadStream extends Omit<Readable, 'end'>, FsStreamCommon {
  path: string | Uint8Array;
  flags: OpenMode;
  mode: OpenMode;
  start: number | undefined;
  end: number;
  pos: number | undefined;
  bytesRead: number;
  autoClose: boolean;
  readonly pending: boolean;
  close(cb?: (err?: Error | null) => void): void;
}

export interface ReadStreamConstructor {
  new (path: PathLike | undefined, options?: ReadStreamOptions | Encoding): ReadStream;
  (path: PathLike | undefined, options?: ReadStreamOptions | Encoding): ReadStream;
  readonly prototype: ReadStream;
}

export interface WriteStream extends Writable, FsStreamCommon {
  path: string | Uint8Array;
  flags: OpenMode;
  mode: OpenMode;
  start: number | undefined;
  pos: number | undefined;
  bytesWritten: number;
  flush: boolean;
  autoClose: boolean;
  readonly pending: boolean;
  close(cb?: (err?: Error | null) => void): void;
  destroySoon: Writable['end'];
}

export interface WriteStreamConstructor {
  new (path: PathLike | undefined, options?: WriteStreamOptions | Encoding): WriteStream;
  (path: PathLike | undefined, options?: WriteStreamOptions | Encoding): WriteStream;
  readonly prototype: WriteStream;
}

function _construct(this: FsStreamCommon, callback: (err?: Error | null) => void): void {
  const stream = this;
  if (typeof stream.fd === 'number') {
    callback();
    return;
  }

  if (typeof stream.open === 'function') {
    // Backwards compat for monkey patching open().
    const orgEmit = stream.emit;
    stream.emit = function(this: FsStreamCommon, ...args: unknown[]): boolean {
      if (args[0] === 'open') {
        this.emit = orgEmit;
        callback();
        return ReflectApply(orgEmit, this, args);
      } else if (args[0] === 'error') {
        this.emit = orgEmit;
        callback(args[1] as Error);
        return false;
      }
      return ReflectApply(orgEmit, this, args);
    };
    stream.open();
  } else {
    stream[kFs].open!(stream.path!, stream.flags, stream.mode, (er, fd) => {
      if (er) {
        callback(er);
      } else {
        stream.fd = fd!;
        callback();
        stream.emit('open', stream.fd);
        stream.emit('ready');
      }
    });
  }
}

// This generates an fs operations structure for a FileHandle
const FileHandleOperations = (handle: FileHandle): FsOperations => {
  return {
    open: (_path, _flags, _mode, _cb) => {
      throw new ERR_METHOD_NOT_IMPLEMENTED('open()');
    },
    close: (_fd, cb) => {
      handle[kUnref]();
      PromisePrototypeThen(handle.close(),
                           () => cb(), (err: unknown) => cb(err as Error));
    },
    fsync: (_fd, cb) => {
      PromisePrototypeThen(handle.sync(), () => cb(), (err: unknown) => cb(err as Error));
    },
    read: (_fd, buf, offset, length, pos, cb) => {
      PromisePrototypeThen(handle.read(buf, offset, length, pos),
                           (r) => cb(null, r.bytesRead, r.buffer),
                           (err: unknown) => cb(err as Error, 0, buf));
    },
    write: (_fd, buf, offset, length, pos, cb) => {
      PromisePrototypeThen(handle.write(buf, offset, length, pos),
                           (r) => cb(null, r.bytesWritten, r.buffer as ArrayBufferView),
                           (err: unknown) => cb(err as ErrnoException, 0, buf));
    },
    writev: (_fd, buffers, pos, cb) => {
      PromisePrototypeThen(handle.writev(buffers, pos),
                           (r) => cb(null, r.bytesWritten, r.buffers),
                           (err: unknown) => cb(err as ErrnoException, 0, buffers));
    },
  };
};

function close(stream: FsStreamCommon, err: Error | null | undefined, cb: (err?: Error | null) => void): void {
  if (stream.fd == null) {
    cb(err);
  } else if (stream.flush) {
    stream[kFs].fsync!(stream.fd, (flushErr) => {
      _close(stream, err || flushErr, cb);
    });
  } else {
    _close(stream, err, cb);
  }
}

function _close(stream: FsStreamCommon, err: Error | null | undefined, cb: (err?: Error | null) => void): void {
  const fd = stream.fd!;
  stream[kFs].close!(fd, (er) => {
    cb(er || err);
  });
  stream.fd = null;
}

function importFd(stream: FsStreamCommon, options: ReadStreamOptions | WriteStreamOptions): number {
  if (typeof options.fd === 'number') {
    stream[kFs] = options.fs || fs;
    return options.fd;
  } else if (typeof options.fd === 'object' &&
             options.fd instanceof FileHandle) {
    if (options.fs) {
      throw new ERR_METHOD_NOT_IMPLEMENTED('FileHandle with fs');
    }
    stream[kHandle] = options.fd;
    stream[kFs] = FileHandleOperations(stream[kHandle]);
    stream[kHandle][kRef]();
    options.fd.on('close', FunctionPrototypeBind(stream.close, stream));
    return options.fd.fd;
  }

  throw new ERR_INVALID_ARG_TYPE('options.fd',
                                 ['number', 'FileHandle'], options.fd);
}

function importWindowsHandle(stream: FsStreamCommon, options: ReadStreamOptions | WriteStreamOptions): number {
  if (options.windowsHandle == null) {
    throw new ERR_MISSING_OPTION('options.windowsHandle');
  }
  if (!isWindows) {
    throw new ERR_FEATURE_UNAVAILABLE_ON_PLATFORM('windowsHandle');
  }
  if (options.fs) {
    throw new ERR_METHOD_NOT_IMPLEMENTED('windowsHandle with fs');
  }
  if (typeof options.windowsHandle !== 'bigint') {
    throw new ERR_INVALID_ARG_TYPE('options.windowsHandle', 'bigint',
                                   options.windowsHandle);
  }
  void stream;
  throw new ERR_FEATURE_UNAVAILABLE_ON_PLATFORM('windowsHandle');
}

const ReadStream: ReadStreamConstructor = function(
  this: ReadStream,
  path: PathLike | undefined,
  options?: ReadStreamOptions | Encoding,
): ReadStream | void {
  if (!(this instanceof ReadStream))
    return new ReadStream(path, options);

  const opts: ReadStreamOptions = copyObject(getOptions<ReadStreamOptions>(options, kEmptyObject));
  if (opts.highWaterMark === undefined)
    opts.highWaterMark = 64 * 1024;

  if (opts.autoDestroy === undefined) {
    opts.autoDestroy = false;
  }

  if (opts.fd != null && opts.windowsHandle != null) {
    throw new ERR_INCOMPATIBLE_OPTION_PAIR('windowsHandle', 'fd');
  } else if (opts.windowsHandle != null) {
    this.fd = getValidatedFd(importWindowsHandle(this, opts));
  } else if (opts.fd == null) {
    this.fd = null;
    this[kFs] = opts.fs || fs;
    validateFunction(this[kFs].open, 'options.fs.open');

    const resolved = toPathIfFileURL(path) as string | Uint8Array;
    this.path = resolved;
    this.flags = opts.flags === undefined ? 'r' : opts.flags;
    this.mode = opts.mode === undefined ? 0o666 : opts.mode;

    validatePath(this.path);
  } else {
    this.fd = getValidatedFd(importFd(this, opts));
  }

  opts.autoDestroy = opts.autoClose === undefined ?
    true : opts.autoClose;

  validateFunction(this[kFs].read, 'options.fs.read');

  if (opts.autoDestroy) {
    validateFunction(this[kFs].close, 'options.fs.close');
  }

  this.start = opts.start;
  this.end = opts.end === undefined ? Infinity : opts.end;
  this.pos = undefined;
  this.bytesRead = 0;
  this[kIsPerformingIO] = false;

  if (this.start !== undefined) {
    validateInteger(this.start, 'start', 0);

    this.pos = this.start;
  }

  if (this.end !== Infinity) {
    validateInteger(this.end, 'end', 0);

    if (this.start !== undefined && this.start > this.end) {
      throw new ERR_OUT_OF_RANGE(
        'start',
        `<= "end" (here: ${this.end})`,
        this.start,
      );
    }
  }

  FunctionPrototypeCall(ReadableCtor, this, opts);
} as ReadStreamConstructor;
ObjectSetPrototypeOf(ReadStream.prototype, ReadableCtor.prototype);
ObjectSetPrototypeOf(ReadStream, ReadableCtor);

ObjectDefineProperty(ReadStream.prototype, 'autoClose', {
  __proto__: null,
  get(this: ReadStream): boolean {
    validateThisInternalField(this, kFs, 'ReadStream');
    return this._readableState.autoDestroy;
  },
  set(this: ReadStream, val: boolean): void {
    validateThisInternalField(this, kFs, 'ReadStream');
    this._readableState.autoDestroy = val;
  },
});

ReadStream.prototype._construct = _construct;

ReadStream.prototype._read = function(this: ReadStream, n: number): void {
  n = this.pos !== undefined ?
    MathMin(this.end - this.pos + 1, n) :
    MathMin(this.end - this.bytesRead + 1, n);

  if (n <= 0) {
    this.push(null);
    return;
  }

  const buf = Buffer.allocUnsafeSlow(n);

  this[kIsPerformingIO] = true;
  this[kFs]
    .read!(this.fd!, buf, 0, n, this.pos, (er, bytesRead, readBuf) => {
      this[kIsPerformingIO] = false;

      // Tell ._destroy() that it's safe to close the fd now.
      if (this.destroyed) {
        this.emit(kIoDone, er);
        return;
      }

      if (er) {
        errorOrDestroy(this, er);
      } else if (bytesRead > 0) {
        if (this.pos !== undefined) {
          this.pos += bytesRead;
        }

        this.bytesRead += bytesRead;

        let out = readBuf as Buffer;
        if (bytesRead !== out.length) {
          // Slow path. Shrink to fit.
          const dst = Buffer.allocUnsafeSlow(bytesRead);
          out.copy(dst, 0, 0, bytesRead);
          out = dst;
        }

        this.push(out);
      } else {
        this.push(null);
      }
    });
};

ReadStream.prototype._destroy = function(
  this: ReadStream,
  err: Error | null,
  cb: (err?: Error | null) => void,
): void {
  if (this[kIsPerformingIO]) {
    this.once(kIoDone, (er: unknown) => close(this, err || (er as Error | null), cb));
  } else {
    close(this, err, cb);
  }
};

ReadStream.prototype.close = function(this: ReadStream, cb?: (err?: Error | null) => void): void {
  if (typeof cb === 'function') finished(this, cb);
  this.destroy();
};

ObjectDefineProperty(ReadStream.prototype, 'pending', {
  __proto__: null,
  get(this: ReadStream): boolean { return this.fd === null; },
  configurable: true,
});

const WriteStream: WriteStreamConstructor = function(
  this: WriteStream,
  path: PathLike | undefined,
  options?: WriteStreamOptions | Encoding,
): WriteStream | void {
  if (!(this instanceof WriteStream))
    return new WriteStream(path, options);

  const opts: WriteStreamOptions = copyObject(getOptions<WriteStreamOptions>(options, kEmptyObject));

  // Only buffers are supported.
  opts.decodeStrings = true;

  if (opts.fd != null && opts.windowsHandle != null) {
    throw new ERR_INCOMPATIBLE_OPTION_PAIR('windowsHandle', 'fd');
  } else if (opts.windowsHandle != null) {
    this.fd = getValidatedFd(importWindowsHandle(this, opts));
  } else if (opts.fd == null) {
    this.fd = null;
    this[kFs] = opts.fs || fs;
    validateFunction(this[kFs].open, 'options.fs.open');

    const resolved = toPathIfFileURL(path) as string | Uint8Array;
    this.path = resolved;
    this.flags = opts.flags === undefined ? 'w' : opts.flags;
    this.mode = opts.mode === undefined ? 0o666 : opts.mode;

    validatePath(this.path);
  } else {
    this.fd = getValidatedFd(importFd(this, opts));
  }

  opts.autoDestroy = opts.autoClose === undefined ?
    true : opts.autoClose;

  if (!this[kFs].write && !this[kFs].writev) {
    throw new ERR_INVALID_ARG_TYPE('options.fs.write', 'function',
                                   this[kFs].write);
  }

  if (this[kFs].write) {
    validateFunction(this[kFs].write, 'options.fs.write');
  }

  if (this[kFs].writev) {
    validateFunction(this[kFs].writev, 'options.fs.writev');
  }

  if (opts.autoDestroy) {
    validateFunction(this[kFs].close, 'options.fs.close');
  }

  if (opts.flush == null) {
    this.flush = false;
  } else {
    validateBoolean(opts.flush, 'options.flush');
    validateFunction(this[kFs].fsync, 'options.fs.fsync');
    this.flush = opts.flush;
  }

  // It's enough to override either, in which case only one will be used.
  if (!this[kFs].write) {
    (this as { _write: unknown })._write = null;
  }
  if (!this[kFs].writev) {
    (this as { _writev: unknown })._writev = null;
  }

  this.start = opts.start;
  this.pos = undefined;
  this.bytesWritten = 0;
  this[kIsPerformingIO] = false;

  if (this.start !== undefined) {
    validateInteger(this.start, 'start', 0);

    this.pos = this.start;
  }

  FunctionPrototypeCall(WritableCtor, this, opts);

  if (opts.encoding)
    this.setDefaultEncoding(opts.encoding);
} as WriteStreamConstructor;
ObjectSetPrototypeOf(WriteStream.prototype, WritableCtor.prototype);
ObjectSetPrototypeOf(WriteStream, WritableCtor);

ObjectDefineProperty(WriteStream.prototype, 'autoClose', {
  __proto__: null,
  get(this: WriteStream): boolean {
    validateThisInternalField(this, kFs, 'WriteStream');
    return this._writableState.autoDestroy;
  },
  set(this: WriteStream, val: boolean): void {
    validateThisInternalField(this, kFs, 'WriteStream');
    this._writableState.autoDestroy = val;
  },
});

WriteStream.prototype._construct = _construct;

function writeAll(
  this: WriteStream,
  data: Buffer,
  size: number,
  pos: number | undefined,
  cb: (err?: Error | null) => void,
  retries = 0,
): void {
  this[kFs].write!(this.fd!, data, 0, size, pos, (er, bytesWritten, buffer) => {
    // No data currently available and operation should be retried later.
    if (er?.code === 'EAGAIN') {
      er = null;
      bytesWritten = 0;
    }

    if (this.destroyed || er) {
      return cb(er || new ERR_STREAM_DESTROYED('write'));
    }

    this.bytesWritten += bytesWritten;

    retries = bytesWritten ? 0 : retries + 1;
    size -= bytesWritten;
    const nextPos = pos === undefined ? undefined : pos + bytesWritten;

    // Try writing non-zero number of bytes up to 5 times.
    if (retries > 5) {
      cb(new ERR_SYSTEM_ERROR('write failed'));
    } else if (size) {
      writeAll.call(this, (buffer as Buffer).slice(bytesWritten), size, nextPos, cb, retries);
    } else {
      cb();
    }
  });
}

function writevAll(
  this: WriteStream,
  chunks: Buffer[],
  size: number,
  pos: number | undefined,
  cb: (err?: Error | null) => void,
  retries = 0,
): void {
  this[kFs].writev!(this.fd!, chunks, this.pos ?? null, (er, bytesWritten, buffers) => {
    // No data currently available and operation should be retried later.
    if (er?.code === 'EAGAIN') {
      er = null;
      bytesWritten = 0;
    }

    if (this.destroyed || er) {
      return cb(er || new ERR_STREAM_DESTROYED('writev'));
    }

    this.bytesWritten += bytesWritten;

    retries = bytesWritten ? 0 : retries + 1;
    size -= bytesWritten;
    const nextPos = pos === undefined ? undefined : pos + bytesWritten;

    // Try writing non-zero number of bytes up to 5 times.
    if (retries > 5) {
      cb(new ERR_SYSTEM_ERROR('writev failed'));
    } else if (size) {
      writevAll.call(this, [Buffer.concat(buffers as Buffer[]).slice(bytesWritten)], size, nextPos, cb, retries);
    } else {
      cb();
    }
  });
}

WriteStream.prototype._write = function(
  this: WriteStream,
  data: unknown,
  _encoding: string,
  cb: (err?: Error | null) => void,
): void {
  const buf = data as Buffer;
  this[kIsPerformingIO] = true;
  writeAll.call(this, buf, buf.length, this.pos, (er) => {
    this[kIsPerformingIO] = false;
    if (this.destroyed) {
      cb(er);
      this.emit(kIoDone, er);
      return;
    }

    cb(er);
  });

  if (this.pos !== undefined)
    this.pos += buf.length;
};

WriteStream.prototype._writev = function(
  this: WriteStream,
  data: Array<{ chunk: unknown; encoding: string }>,
  cb: (err?: Error | null) => void,
): void {
  const len = data.length;
  const chunks: Buffer[] = new Array(len);
  let size = 0;

  for (let i = 0; i < len; i++) {
    const chunk = data[i].chunk as Buffer;

    chunks[i] = chunk;
    size += chunk.length;
  }

  this[kIsPerformingIO] = true;
  writevAll.call(this, chunks, size, this.pos, (er) => {
    this[kIsPerformingIO] = false;
    if (this.destroyed) {
      cb(er);
      this.emit(kIoDone, er);
      return;
    }

    cb(er);
  });

  if (this.pos !== undefined)
    this.pos += size;
};

WriteStream.prototype._destroy = function(
  this: WriteStream,
  err: Error | null,
  cb: (err?: Error | null) => void,
): void {
  if (this[kIsPerformingIO]) {
    this.once(kIoDone, (er: unknown) => close(this, err || (er as Error | null), cb));
  } else {
    close(this, err, cb);
  }
};

WriteStream.prototype.close = function(this: WriteStream, cb?: (err?: Error | null) => void): void {
  if (cb) {
    if (this.closed) {
      process.nextTick(cb);
      return;
    }
    this.on('close', cb);
  }

  // If we are not autoClosing, we should call
  // destroy on 'finish'.
  if (!this.autoClose) {
    this.on('finish', this.destroy);
  }

  this.end();
};

// There is no shutdown() for files.
WriteStream.prototype.destroySoon = WriteStream.prototype.end;

ObjectDefineProperty(WriteStream.prototype, 'pending', {
  __proto__: null,
  get(this: WriteStream): boolean { return this.fd === null; },
  configurable: true,
});

const fsStreams = {
  ReadStream,
  WriteStream,
};

export default fsStreams;
export { fsStreams as 'module.exports', ReadStream, WriteStream };
