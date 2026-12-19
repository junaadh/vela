// Node's `node:tty` built-in (lib/tty.js).

import { isatty as hostIsatty, setRawMode as hostSetRawMode } from 'vela:node/process';
import { StdioWriteStream } from 'node:internal/process/stdio';
import { DescriptorReadStream } from 'node:internal/process/stdin';
import { codes } from 'node:internal/errors';
import { validateInteger } from 'node:internal/validators';

const {
  NumberIsInteger,
  ObjectDefineProperty,
} = primordials;

const { ERR_INVALID_FD } = codes;

export function isatty(fd: unknown): boolean {
  if (typeof fd !== 'number' || !NumberIsInteger(fd) || fd < 0 || fd > 2147483647) {
    return false;
  }
  return hostIsatty(fd);
}

export class ReadStream extends DescriptorReadStream {
  isRaw: boolean;
  isTTY: boolean;

  constructor(fd: number, options?: Record<string, unknown>) {
    validateInteger(fd, 'fd', 0);
    if (!isatty(fd)) {
      throw new ERR_INVALID_FD(fd);
    }
    super(fd, options);
    this.isRaw = false;
    this.isTTY = true;
  }

  setRawMode(flag: boolean): this {
    hostSetRawMode(this.fd, Boolean(flag));
    this.isRaw = Boolean(flag);
    return this;
  }
}

export class WriteStream extends StdioWriteStream {
  declare columns: number;
  declare rows: number;

  constructor(fd: number) {
    validateInteger(fd, 'fd', 0);
    if (!isatty(fd)) {
      throw new ERR_INVALID_FD(fd);
    }
    super(fd);
    ObjectDefineProperty(this, 'isTTY', {
      __proto__: null,
      value: true,
      writable: true,
      enumerable: true,
      configurable: true,
    });
    this.columns = 80;
    this.rows = 24;
  }

  getWindowSize(): [number, number] {
    return [this.columns, this.rows];
  }

  getColorDepth(env?: Record<string, string | undefined>): number {
    const e = env ?? process.env;
    if (e.NO_COLOR || e.NODE_DISABLE_COLORS) return 1;
    if (e.FORCE_COLOR === '0') return 1;
    if (e.FORCE_COLOR === '1') return 4;
    if (e.FORCE_COLOR === '2') return 8;
    if (e.FORCE_COLOR === '3') return 24;
    if (e.COLORTERM === 'truecolor' || e.COLORTERM === '24bit') return 24;
    if (e.TERM && e.TERM.includes('256')) return 8;
    return 4;
  }

  hasColors(count?: number | Record<string, string | undefined>, env?: Record<string, string | undefined>): boolean {
    if (typeof count === 'object' && count !== null) {
      env = count;
      count = 16;
    }
    const minCount = typeof count === 'number' ? count : 16;
    return (1 << this.getColorDepth(env)) >= minCount;
  }

  cursorTo(x: number, y?: number | (() => void), callback?: () => void): boolean {
    if (typeof y === 'function') {
      callback = y;
      y = undefined;
    }
    const seq = y !== undefined ? `\x1b[${y + 1};${x + 1}H` : `\x1b[${x + 1}G`;
    return this.write(seq, callback);
  }

  moveCursor(dx: number, dy: number, callback?: () => void): boolean {
    let seq = '';
    if (dx < 0) seq += `\x1b[${-dx}D`;
    else if (dx > 0) seq += `\x1b[${dx}C`;
    if (dy < 0) seq += `\x1b[${-dy}A`;
    else if (dy > 0) seq += `\x1b[${dy}B`;
    return this.write(seq, callback);
  }

  clearLine(dir: number, callback?: () => void): boolean {
    const code = dir < 0 ? '1K' : dir > 0 ? '0K' : '2K';
    return this.write(`\x1b[${code}`, callback);
  }

  clearScreenDown(callback?: () => void): boolean {
    return this.write('\x1b[0J', callback);
  }
}

const tty = {
  isatty,
  ReadStream,
  WriteStream,
};

export default tty;
export { tty as 'module.exports' };
