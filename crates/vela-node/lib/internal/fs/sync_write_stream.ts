// Ported from Node.js v26.12.1, lib/internal/fs/sync_write_stream.js (MIT: see crates/vela-node/LICENSE).

import { Writable as WritableCtor } from 'node:stream';
import { closeSync, writeSync } from 'node:fs';
import { isIdle } from 'node:internal/streams/writable';
import { kEmptyObject } from 'node:internal/util';
import { writeString } from 'vela:node/process';

// Shorter strings than this stay under the high water mark in UTF-8, so `write` gives true.
const kDirectLength = 4096;

type WriteCallback = (error?: Error | null) => void;

interface SyncWriteStreamOptions {
  autoClose?: boolean;
}

class SyncWriteStream extends WritableCtor {
  declare fd: number | null;
  declare readable: boolean;
  declare autoClose: boolean;

  constructor(fd: number, options?: SyncWriteStreamOptions) {
    super({ autoDestroy: true });

    options ||= kEmptyObject as SyncWriteStreamOptions;

    this.fd = fd;
    this.readable = false;
    this.autoClose = options.autoClose === undefined ? true : options.autoClose;
  }

  // Vela: a plain string skips the stream's queue when that is empty and nothing is replaced.
  write(chunk: unknown, encoding?: string | null | WriteCallback, cb?: WriteCallback): boolean {
    if (typeof chunk === 'string' && encoding === undefined && cb === undefined &&
        chunk.length < kDirectLength && this._write === ownWrite && isIdle(this)) {
      try {
        writeString(this.fd as number, chunk);
      } catch (e) {
        this.destroy(e as Error);
        return false;
      }
      return true;
    }
    return super.write(chunk, encoding as string | null, cb);
  }

  _write(chunk: Uint8Array, _encoding: string | null, cb: (error?: Error | null) => void): void {
    try {
      writeSync(this.fd as number, chunk, 0, chunk.length);
    } catch (e) {
      cb(e as Error);
      return;
    }
    cb();
  }

  _destroy(err: Error | null, cb: (error?: Error | null) => void): void {
    if (this.fd === null) // already destroy()ed
      return cb(err);

    if (this.autoClose)
      closeSync(this.fd);

    this.fd = null;
    cb(err);
  }

  declare destroySoon: () => this;
}

const ownWrite = SyncWriteStream.prototype._write;

SyncWriteStream.prototype.destroySoon = SyncWriteStream.prototype.destroy;

export { SyncWriteStream as 'module.exports' };
export default SyncWriteStream;
