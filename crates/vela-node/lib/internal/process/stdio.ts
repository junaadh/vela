// `process.stdout` and `process.stderr`. Vela's own code, not a port: Node makes them
// from `tty.WriteStream`, `net.Socket` or `fs.SyncWriteStream` by what the descriptor is,
// all of them stream.Writable. Until node:stream is ported, this is the part of them
// programs use: a writable that writes synchronously, whole, as Node's stdio does for
// files and terminals (and pipes, on POSIX), and calls back on the next tick.

const {
  ObjectDefineProperty,
} = primordials;

import EventEmitter from 'node:events';
import { codes } from 'node:internal/errors';
import { validateFunction } from 'node:internal/validators';
import { isatty, writeBytes, writeString } from 'vela:node/process';

const { ERR_INVALID_ARG_TYPE, ERR_STREAM_DESTROYED, ERR_STREAM_WRITE_AFTER_END } = codes;

/** What `write` and `end` call back with once the chunk is written. */
type WriteCallback = (error?: Error | null) => void;

class StdioWriteStream extends EventEmitter {
  readonly fd: number;
  /** Node's `stream._type`: `'tty'` or `'fs'` here. */
  _type: string;
  _isStdio: boolean;
  writable: boolean;
  destroyed: boolean;
  writableEnded: boolean;
  writableFinished: boolean;
  declare isTTY?: boolean;
  declare columns?: number;
  declare rows?: number;

  constructor(fd: number) {
    super();
    this.fd = fd;
    this._isStdio = true;
    this.writable = true;
    this.destroyed = false;
    this.writableEnded = false;
    this.writableFinished = false;
    if (isatty(fd)) {
      this._type = 'tty';
      // tty.WriteStream's own property.
      ObjectDefineProperty(this, 'isTTY', { __proto__: null, value: true, writable: true, enumerable: true, configurable: true });
    } else {
      this._type = 'fs';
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

export { StdioWriteStream };
export type { WriteCallback };
