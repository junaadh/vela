// Ported from Node.js v26.12.1, lib/internal/vfs/streams.js (MIT: see crates/vela-node/LICENSE).

const {
  MathMin,
} = primordials;

import type { VfsOptions, VfsFunction } from 'node:internal/vfs/types';
import type { VirtualFileSystem } from 'node:internal/vfs/file_system';
import { Buffer } from 'node:buffer';
import { Readable, Writable } from 'node:stream';
import { createEBADF } from 'node:internal/vfs/errors';
import { getVirtualFd } from 'node:internal/vfs/fd';
import { kEmptyObject } from 'node:internal/util';
import { validateInteger } from 'node:internal/validators';
import { codes } from 'node:internal/errors';

const {
    ERR_OUT_OF_RANGE,
  } = codes;

/**
 * A readable stream for virtual files.
 */
class VirtualReadStream extends Readable {
  #vfs: VirtualFileSystem;
  #path: string;
  #fd: number | null = null;
  #end: number | undefined;
  #pos: number | undefined;
  #content: Buffer | null = null;
  #autoClose: boolean;

  /**
   * Number of bytes read so far.
   * @type {number}
   */
  bytesRead = 0;

  /**
   * True until the first read completes.
   * @type {boolean}
   */
  pending = true;

  /**
   * @param {VirtualFileSystem} vfs The VFS instance
   * @param {string} filePath The path to the file
   * @param {object} [options] Stream options
   */
  constructor(vfs: VirtualFileSystem, filePath: string, options: VfsOptions = kEmptyObject) {
    const {
      start,
      end,
      highWaterMark = 64 * 1024,
      encoding,
      fd,
      ...streamOptions
    } = options;

    // Validate start/end matching real ReadStream behavior
    if (start !== undefined) {
      validateInteger(start, 'start', 0);
    }
    if (end !== undefined && end !== Infinity) {
      validateInteger(end, 'end', 0);
    }
    if (start !== undefined && end !== undefined && end !== Infinity &&
        start > end) {
      throw new ERR_OUT_OF_RANGE(
        'start',
        `<= "end" (here: ${end})`,
        start,
      );
    }

    super({ ...streamOptions, highWaterMark, encoding });

    this.#vfs = vfs;
    this.#path = filePath;
    this.#end = end === undefined ? Infinity : end;
    this.#pos = start === undefined ? 0 : start;
    this.#autoClose = options.autoClose !== false;

    if (fd !== null && fd !== undefined) {
      this.#fd = fd;
    }
  }

  /**
   * Gets the file path.
   * @returns {string}
   */
  get path() {
    return this.#path;
  }

  _construct(callback: (error?: Error | null) => void) {
    try {
      if (this.#fd === null) {
        this.#fd = this.#vfs.openSync(this.#path);
      }
      callback();
      this.emit('open', this.#fd);
      this.emit('ready');
    } catch (err) {
      callback(err as Error);
    }
  }

  /**
   * Implements the readable _read method.
   * @param {number} size Number of bytes to read
   */
  _read(size: number) {
    if (this.destroyed || this.#fd === null) {
      this.destroy(createEBADF('read'));
      return;
    }

    // Load content on first read (lazy loading)
    if (this.#content === null) {
      try {
        const vfd = getVirtualFd(this.#fd);
        if (!vfd) {
          this.destroy(createEBADF('read'));
          return;
        }
        // Use the file handle's readFileSync to get content
        this.#content = vfd.entry.readFileSync() as Buffer;
        this.pending = false;
      } catch (err) {
        this.destroy(err as Error);
        return;
      }
    }

    // Calculate how much to read
    // Note: end is inclusive, so we use end + 1 for the upper bound
    const endPos = this.#end === Infinity ? this.#content!.length : this.#end! + 1;
    const remaining = MathMin(endPos, this.#content!.length) - this.#pos!;
    if (remaining <= 0) {
      this.push(null);
      return;
    }

    const bytesToRead = MathMin(size, remaining);
    const chunk = this.#content!.subarray(this.#pos!, this.#pos! + bytesToRead);
    this.#pos! += bytesToRead;
    this.bytesRead += bytesToRead;

    this.push(chunk);

    // Check if we've reached the end
    if (this.#pos! >= endPos || this.#pos! >= this.#content!.length) {
      this.push(null);
    }
  }

  /**
   * Closes the file descriptor.
   * Note: Does not emit 'close' - the base Readable class handles that.
   */
  #close() {
    if (this.#fd !== null) {
      try {
        this.#vfs.closeSync(this.#fd);
      } catch {
        // Ignore close errors
      }
      this.#fd = null;
    }
  }

  /**
   * Implements the readable _destroy method.
   * @param {Error|null} err The error
   * @param {Function} callback Callback
   */
  _destroy(err: Error | null, callback: (error?: Error | null) => void) {
    if (this.#autoClose) {
      this.#close();
    }
    callback(err as Error);
  }
}

/**
 * A writable stream for virtual files.
 */
class VirtualWriteStream extends Writable {
  #vfs: VirtualFileSystem;
  #path: string;
  #fd: number | null = null;
  #autoClose: boolean;
  #start: number | undefined;

  /**
   * Number of bytes written so far.
   * @type {number}
   */
  bytesWritten = 0;

  /**
   * True until the first write completes.
   * @type {boolean}
   */
  pending = true;

  /**
   * @param {VirtualFileSystem} vfs The VFS instance
   * @param {string} filePath The path to the file
   * @param {object} [options] Stream options
   */
  constructor(vfs: VirtualFileSystem, filePath: string, options: VfsOptions = kEmptyObject) {
    const {
      highWaterMark = 64 * 1024,
      ...streamOptions
    } = options;

    // Validate start matching real WriteStream behavior
    if (options.start !== undefined) {
      validateInteger(options.start, 'start', 0);
    }

    super({ ...streamOptions, highWaterMark });

    this.#vfs = vfs;
    this.#path = filePath;
    this.#autoClose = options.autoClose !== false;
    this.#start = options.start;

    const fd = options.fd;
    if (fd !== null && fd !== undefined) {
      // Use the already-open file descriptor
      this.#fd = fd;
      if (this.#start !== undefined) {
        this.#setPosition(this.#start);
      }
      process.nextTick(() => {
        this.emit('open', this.#fd);
        this.emit('ready');
      });
    } else {
      // Open file synchronously (VFS is in-memory) so writes can proceed
      // immediately. Emit events on next tick for listener attachment.
      const flags = options.flags || 'w';
      try {
        this.#fd = this.#vfs.openSync(this.#path, flags as string);
        if (this.#start !== undefined) {
          this.#setPosition(this.#start);
        }
      } catch (err) {
        process.nextTick(() => this.destroy(err));
        return;
      }
      process.nextTick(() => {
        this.emit('open', this.#fd);
        this.emit('ready');
      });
    }
  }

  /**
   * Sets the file handle position for the given fd.
   * @param {number} pos The position to set
   */
  #setPosition(pos: number) {
    const vfd = getVirtualFd(this.#fd!);
    if (vfd) {
      vfd.entry.position = pos;
    }
  }

  /**
   * Gets the file path.
   * @returns {string}
   */
  get path() {
    return this.#path;
  }

  /**
   * Implements the writable _write method.
   * @param {Buffer|string} chunk Data to write
   * @param {string} encoding Encoding
   * @param {Function} callback Callback
   */
  _write(chunk: Buffer | string, encoding: string, callback: (error?: Error | null) => void) {
    if (this.destroyed || this.#fd === null) {
      callback(createEBADF('write'));
      return;
    }

    try {
      const buffer = typeof chunk === 'string' ?
        Buffer.from(chunk, encoding) : chunk;
      this.#vfs.writeSync(this.#fd, buffer, 0, buffer.length, null);
      this.bytesWritten += buffer.length;
      this.pending = false;
      callback();
    } catch (err) {
      callback(err as Error);
    }
  }

  /**
   * Implements the writable _final method (flush before close).
   * @param {Function} callback Callback
   */
  _final(callback: (error?: Error | null) => void) {
    callback();
  }

  /**
   * Closes the file descriptor.
   */
  #close() {
    if (this.#fd !== null) {
      try {
        this.#vfs.closeSync(this.#fd);
      } catch {
        // Ignore close errors
      }
      this.#fd = null;
    }
  }

  /**
   * Implements the writable _destroy method.
   * @param {Error|null} err The error
   * @param {Function} callback Callback
   */
  _destroy(err: Error | null, callback: (error?: Error | null) => void) {
    if (this.#autoClose) {
      this.#close();
    }
    callback(err as Error);
  }
}

export {
  VirtualReadStream,
  VirtualWriteStream,
};
