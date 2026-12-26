// `process.stdout` and `process.stderr`, made as Node's is_main_thread.js makes them, and
// the console's way past them. A file has Node's `SyncWriteStream`. For terminals and
// pipes Node makes a `tty.WriteStream` or a `net.Socket`; until those serve here, they
// have Vela's own writable, which writes synchronously and whole, as Node's stdio does for
// terminals (and pipes, on POSIX), and calls back on the next tick.

const {
  ObjectDefineProperty,
  ObjectGetOwnPropertyDescriptor,
  Uint8Array,
} = primordials;

import EventEmitter from 'node:events';
import type SyncWriteStreamClass from 'node:internal/fs/sync_write_stream';
import type { isIdle as isIdleType } from 'node:internal/streams/writable';
import { told } from 'node:internal/channel';
import { codes } from 'node:internal/errors';
import { guessHandleType } from 'node:internal/util';
import { validateFunction } from 'node:internal/validators';
import { isatty, writeBytes, writeString } from 'vela:node/process';

const { ERR_INVALID_ARG_TYPE, ERR_STREAM_DESTROYED, ERR_STREAM_WRITE_AFTER_END } = codes;

/** What `write` and `end` call back with once the chunk is written. */
type WriteCallback = (error?: Error | null) => void;

class StdioWriteStream extends EventEmitter {
  readonly fd: number;
  /** Node's `stream._type`: `'tty'` or `'pipe'` here. */
  _type: string;
  _isStdio: boolean;
  writable: boolean;
  destroyed: boolean;
  writableEnded: boolean;
  writableFinished: boolean;
  declare isTTY?: boolean;
  declare columns?: number;
  declare rows?: number;

  constructor(fd: number, terminal: boolean = isatty(fd)) {
    super();
    this.fd = fd;
    this._isStdio = true;
    this.writable = true;
    this.destroyed = false;
    this.writableEnded = false;
    this.writableFinished = false;
    if (terminal) {
      this._type = 'tty';
      // tty.WriteStream's own property.
      ObjectDefineProperty(this, 'isTTY', { __proto__: null, value: true, writable: true, enumerable: true, configurable: true });
    } else {
      this._type = 'pipe';
    }
  }

  write(chunk: unknown, encoding?: string | WriteCallback | null, callback?: WriteCallback): boolean {
    if (typeof encoding === 'function') {
      callback = encoding;
      encoding = null;
    }
    if (callback !== undefined) validateFunction(callback, 'cb');
    let error: Error | undefined;
    if (this.writableEnded) {
      error = new ERR_STREAM_WRITE_AFTER_END();
    } else if (this.destroyed) {
      error = new ERR_STREAM_DESTROYED('write');
    } else if (typeof chunk === 'string') {
      writeString(this.fd, chunk);
    } else if (chunk instanceof Uint8Array) {
      writeBytes(this.fd, chunk);
    } else {
      throw new ERR_INVALID_ARG_TYPE('chunk', ['string', 'Buffer', 'TypedArray', 'DataView'], chunk);
    }
    if (error !== undefined) {
      const failed = error;
      process.nextTick(() => {
        if (callback !== undefined) callback(failed);
        this.emit('error', failed);
      });
      return false;
    }
    if (callback !== undefined) {
      process.nextTick(callback, null);
    }
    return true;
  }

  // Node's stdio never close their descriptors; `end` only finishes the stream.
  end(chunk?: unknown, encoding?: string | WriteCallback | null, callback?: WriteCallback): this {
    if (typeof chunk === 'function') {
      callback = chunk as WriteCallback;
      chunk = undefined;
      encoding = null;
    } else if (typeof encoding === 'function') {
      callback = encoding;
      encoding = null;
    }
    if (chunk !== undefined && chunk !== null) this.write(chunk, encoding);
    if (!this.writableEnded) {
      this.writableEnded = true;
      this.writable = false;
      process.nextTick(() => {
        this.writableFinished = true;
        this.emit('finish');
        if (callback !== undefined) callback();
      });
    } else if (callback !== undefined) {
      process.nextTick(callback);
    }
    return this;
  }

  destroy(error?: Error): this {
    if (!this.destroyed) {
      this.destroyed = true;
      this.writable = false;
      process.nextTick(() => {
        if (error !== undefined) this.emit('error', error);
        this.emit('close');
      });
    }
    return this;
  }

  destroySoon(): this {
    return this.destroy();
  }

  cork(): void {}

  uncork(): void {}

  setDefaultEncoding(_encoding: string): this {
    return this;
  }

  // tty.WriteStream's: the colors a terminal has, by its environment.
  getColorDepth(env: Record<string, string | undefined> = process.env): number {
    if (!this.isTTY) return 1;
    if (env.FORCE_COLOR !== undefined) {
      switch (env.FORCE_COLOR) {
        case '':
        case '1':
        case 'true':
          return 4;
        case '2':
          return 8;
        case '3':
          return 24;
        default:
          return 1;
      }
    }
    if (env.NODE_DISABLE_COLORS !== undefined || env.NO_COLOR !== undefined || env.TERM === 'dumb') return 1;
    if (env.COLORTERM === 'truecolor' || env.COLORTERM === '24bit') return 24;
    if (env.TERM !== undefined && /-256(color)?$/i.test(env.TERM)) return 8;
    return 4;
  }

  hasColors(count?: number | Record<string, string | undefined>, env?: Record<string, string | undefined>): boolean {
    if (env === undefined && (count === undefined || (typeof count === 'object' && count !== null))) {
      env = count;
      count = 16;
    }
    return typeof count === 'number' && count <= 2 ** this.getColorDepth(env);
  }

  clearLine(dir: number, callback?: () => void): boolean {
    const seq = dir < 0 ? '\x1b[1K' : dir > 0 ? '\x1b[0K' : '\x1b[2K';
    writeString(this.fd, seq);
    if (typeof callback === 'function') process.nextTick(callback);
    return true;
  }

  clearScreenDown(callback?: () => void): boolean {
    writeString(this.fd, '\x1b[0J');
    if (typeof callback === 'function') process.nextTick(callback);
    return true;
  }

  cursorTo(x: number, y?: number | (() => void), callback?: () => void): boolean {
    let cb = callback;
    if (typeof y === 'function') {
      cb = y;
      y = undefined;
    }
    const seq = typeof y === 'number' ? `\x1b[${y + 1};${x + 1}H` : `\x1b[${x + 1}G`;
    writeString(this.fd, seq);
    if (typeof cb === 'function') process.nextTick(cb);
    return true;
  }

  moveCursor(dx: number, dy: number, callback?: () => void): boolean {
    let seq = '';
    if (dx < 0) seq += `\x1b[${-dx}D`;
    else if (dx > 0) seq += `\x1b[${dx}C`;
    if (dy < 0) seq += `\x1b[${-dy}A`;
    else if (dy > 0) seq += `\x1b[${dy}B`;
    if (seq) writeString(this.fd, seq);
    if (typeof callback === 'function') process.nextTick(callback);
    return true;
  }

  getWindowSize(): [number, number] {
    return [this.columns ?? 80, this.rows ?? 24];
  }
}

/** A `SyncWriteStream` that is one of the process's. */
interface FileStdio extends SyncWriteStreamClass {
  _type: string;
  _isStdio: boolean;
  isTTY?: boolean;
}

type StdioStream = StdioWriteStream | FileStdio;

// Node's is_main_thread.js: the streams are made the first time they are asked for.
let stdout: StdioStream | undefined;
let stderr: StdioStream | undefined;
/** The `write` each file's stream was made with; one a program has put there is not passed by. */
let stdoutWrite: SyncWriteStreamClass['write'] | undefined;
let stderrWrite: SyncWriteStreamClass['write'] | undefined;
/** Whether the descriptor is a file, once asked. */
let stdoutIsFile: boolean | undefined;
let stderrIsFile: boolean | undefined;
/** The console has written without a stream, so the program's later `process.stdout` is not its. */
let stdoutBound = false;
let stderrBound = false;
let idle: typeof isIdleType | undefined;
let fileWrite: SyncWriteStreamClass['_write'] | undefined;

function dummyDestroy(this: FileStdio, err: Error | null, cb: (error?: Error | null) => void): void {
  cb(err);
  this._undestroy();

  // We need to emit 'close' anyway so that the closing
  // of the stream is observable. We just make sure we
  // are not going to do it twice.
  // The 'close' event is needed so that finished and
  // pipeline work correctly.
  if (!this._writableState.emitClose) {
    process.nextTick(() => {
      this.emit('close');
    });
  }
}

function createWritableStdioStream(fd: number): StdioStream {
  // A worker's goes to its parent, whatever the descriptor is (`internal/worker`).
  if (fd === 1 && told.__VELA_WORKER_THREAD_ID !== undefined) return new StdioWriteStream(fd, false);
  if (guessHandleType(fd) !== 'FILE') return new StdioWriteStream(fd);
  const SyncWriteStream = (require('node:internal/fs/sync_write_stream') as { default: typeof SyncWriteStreamClass }).default;
  const stream = new SyncWriteStream(fd, { autoClose: false }) as FileStdio;
  stream._type = 'fs';
  stream._isStdio = true;
  stream.destroySoon = stream.destroy;
  fileWrite = stream._write;
  idle = (require('node:internal/streams/writable') as { isIdle: typeof isIdleType }).isIdle;
  stream._destroy = dummyDestroy;
  return stream;
}

function getStdout(): StdioStream {
  if (stdout === undefined) {
    stdout = createWritableStdioStream(1);
    stdoutWrite = (stdout as FileStdio).write;
  }
  return stdout;
}

function getStderr(): StdioStream {
  if (stderr === undefined) {
    stderr = createWritableStdioStream(2);
    stderrWrite = (stderr as FileStdio).write;
  }
  return stderr;
}

/** A file's stream that would only write what it is given: nothing held back, nothing replaced. */
function isPlain(stream: StdioStream, write: SyncWriteStreamClass['write'] | undefined): boolean {
  if (stream._type !== 'fs') return false;
  const file = stream as FileStdio;
  return file.write === write && file._write === fileWrite && idle!(file);
}

/**
 * Where the global console's way to a file is decided. Writes `text` straight to the
 * descriptor and gives true when nothing could tell it from `stream.write`: the descriptor is
 * a file, and its stream is not made yet, or is as it was made with nothing queued or corked.
 * `bound` is the stream the console holds already. Terminals and pipes give false.
 */
function writeConsoleDirectly(useStdout: boolean, bound: object | undefined, text: string): boolean {
  const fd = useStdout ? 1 : 2;
  const stream = useStdout ? stdout : stderr;
  if (stream === undefined) {
    if (bound !== undefined) return false;
    if (!(useStdout ? stdoutBound : stderrBound)) {
      let isFile = useStdout ? stdoutIsFile : stderrIsFile;
      if (isFile === undefined) {
        isFile = guessHandleType(fd) === 'FILE';
        if (useStdout) stdoutIsFile = isFile;
        else stderrIsFile = isFile;
      }
      if (!isFile) return false;
      // A program may have put its own `process.stdout` there.
      const own = ObjectGetOwnPropertyDescriptor(process, useStdout ? 'stdout' : 'stderr');
      if (own?.get !== (useStdout ? getStdout : getStderr)) return false;
      if (useStdout) stdoutBound = true;
      else stderrBound = true;
    }
  } else if ((bound !== undefined && bound !== stream) || !isPlain(stream, useStdout ? stdoutWrite : stderrWrite)) {
    return false;
  }
  try {
    writeString(fd, text);
  } catch {
    // The console swallows what its stream fails with.
  }
  return true;
}

export { StdioWriteStream, getStdout, getStderr, writeConsoleDirectly };
export type { StdioStream, WriteCallback };
