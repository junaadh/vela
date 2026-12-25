// Ported from Node.js v26.12.1, lib/internal/fs/promises.js (MIT: see crates/vela-node/LICENSE): what
// it gives FileHandle with `--experimental-stream-iter`. The code is Node's; Vela's changes are types,
// and that it is a module of its own, which `internal/fs/promises` loads only with the flag. Vela's
// `fs` binding throws the error of a synchronous call instead of leaving it in a context.

import binding from 'vela:node/fs_binding';
import type { AbortSignal } from 'node:internal/abort_controller';
import { Buffer } from 'node:buffer';
import { codes } from 'node:internal/errors';
import type { FileHandle, HandleParts } from 'node:internal/fs/promises';
import type { AsyncBatches, Batch, SyncBatches, Transform, WriteOptions, WriterChunk } from 'node:internal/streams/iter/types';
import {
  validateAbortSignal,
  validateBoolean,
  validateInteger,
  validateObject,
} from 'node:internal/validators';

const {
  ArrayPrototypePush,
  ErrorCaptureStackTrace,
  MathMin,
  PromisePrototypeThen,
  PromiseReject,
  PromiseResolve,
  PromiseWithResolvers,
  SafeSet,
} = primordials;
// A unique symbol keeps its type only in a binding that declares it.
const SymbolAsyncDispose: typeof globalThis.Symbol.asyncDispose = primordials.SymbolAsyncDispose;
const SymbolAsyncIterator: typeof globalThis.Symbol.asyncIterator = primordials.SymbolAsyncIterator;
const SymbolDispose: typeof globalThis.Symbol.dispose = primordials.SymbolDispose;
const SymbolIterator: typeof globalThis.Symbol.iterator = primordials.SymbolIterator;

const {
  ERR_INVALID_STATE,
  ERR_OPERATION_FAILED,
  ERR_OUT_OF_RANGE,
} = codes;

const { kUsePromises } = binding;

/** Options of `FileHandle.prototype.writer`. */
export interface FileWriterOptions {
  __proto__?: null;
  autoClose?: boolean;
  chunkSize?: number;
  start?: number;
  limit?: number;
}

/** Options of `FileHandle.prototype.pull` and `pullSync`. */
export interface FilePullOptions extends FileWriterOptions {
  signal?: AbortSignal;
}

/** What `FileHandle.prototype.writer` gives. */
export interface FileWriter {
  __proto__?: null;
  write(chunk: WriterChunk, options?: WriteOptions): Promise<void>;
  writev(chunks: readonly WriterChunk[], options?: WriteOptions): Promise<void>;
  writeSync(chunk: WriterChunk): boolean;
  writevSync(chunks: readonly WriterChunk[]): boolean;
  end(options?: WriteOptions): Promise<number>;
  endSync(): number;
  fail(reason?: unknown): void;
  [Symbol.asyncDispose](): Promise<unknown>;
  [Symbol.dispose](): void;
}

// Lazy loaded to avoid circular dependency with new streams.
type PullModule = typeof import('node:internal/streams/iter/pull');
type UtilsModule = typeof import('node:internal/streams/iter/utils');
let newStreamsPull: PullModule['pull'];
let newStreamsPullSync: PullModule['pullSync'];
let newStreamsParsePullArgs: UtilsModule['parsePullArgs'];
let newStreamsToWriterUint8Array: UtilsModule['toWriterUint8Array'];
let newStreamsConvertChunks: UtilsModule['convertChunks'];
let newStreamsGetWriterSignal: UtilsModule['getWriterSignal'];
function lazyNewStreams(): void {
  if (newStreamsPull === undefined) {
    const pullModule = require('node:internal/streams/iter/pull') as PullModule;
    newStreamsPull = pullModule.pull;
    newStreamsPullSync = pullModule.pullSync;
    const utils = require('node:internal/streams/iter/utils') as UtilsModule;
    newStreamsParsePullArgs = utils.parsePullArgs;
    newStreamsToWriterUint8Array = utils.toWriterUint8Array;
    newStreamsConvertChunks = utils.convertChunks;
    newStreamsGetWriterSignal = utils.getWriterSignal;
  }
}

const kNullPrototo: FilePullOptions = { __proto__: null };
const kDefaultChunkSize = 131072;
const kNone = -1;

/** Gives `FileHandle` pull(), pullSync() and writer(). */
export function addIterableMethods(FileHandle: { readonly prototype: FileHandle }, parts: HandleParts): void {
  const { handleErrorFromBinding } = parts;
  const kClosePromise: HandleParts['kClosePromise'] = parts.kClosePromise;
  const kCloseSync: HandleParts['kCloseSync'] = parts.kCloseSync;
  const kFd: HandleParts['kFd'] = parts.kFd;
  const kLocked: HandleParts['kLocked'] = parts.kLocked;
  const kRef: HandleParts['kRef'] = parts.kRef;
  const kUnref: HandleParts['kUnref'] = parts.kUnref;

  // Called when iteration of a pull()/pullSync() iterable actually starts.
  function lockForIteration(handle: FileHandle, fd: number): void {
    if (handle[kFd] === kNone || handle[kFd] !== fd)
      throw new ERR_INVALID_STATE('The FileHandle is closed');
    if (handle[kClosePromise])
      throw new ERR_INVALID_STATE('The FileHandle is closing');
    if (handle[kLocked])
      throw new ERR_INVALID_STATE('The FileHandle is locked');
    handle[kLocked] = true;
  }

  /**
   * Return the file contents as an AsyncIterable<Uint8Array[]> using the
   * new streams pull model. Optional transforms and options (including
   * AbortSignal) may be provided as trailing arguments, mirroring the
   * Stream.pull() signature.
   * @param {...(Function|object)} args - Optional transforms and/or options
   * @returns {AsyncIterable<Uint8Array[]>}
   */
  FileHandle.prototype.pull = function pull(...args) {
    if (this[kFd] === kNone)
      throw new ERR_INVALID_STATE('The FileHandle is closed');
    if (this[kClosePromise])
      throw new ERR_INVALID_STATE('The FileHandle is closing');
    if (this[kLocked])
      throw new ERR_INVALID_STATE('The FileHandle is locked');

    lazyNewStreams();
    const { transforms, options = kNullPrototo } = newStreamsParsePullArgs(args) as {
      transforms: Transform[];
      options: FilePullOptions | undefined;
    };

    const {
      autoClose = false,
      chunkSize: readSize = kDefaultChunkSize,
      signal,
    } = options;
    let {
      start: pos = kNone,
      limit: remaining = kNone,
    } = options;

    const handle = this;
    const fd = this[kFd];

    validateBoolean(autoClose, 'options.autoClose');

    if (pos !== kNone) {
      validateInteger(pos, 'options.start', 0);
    }
    if (remaining !== kNone) {
      validateInteger(remaining, 'options.limit', 1);
    }
    if (readSize !== undefined) {
      validateInteger(readSize, 'options.chunkSize', 1);
    }
    if (signal !== undefined) {
      validateAbortSignal(signal, 'options.signal');
    }

    const source = {
      __proto__: null,
      async *[SymbolAsyncIterator]() {
        // The handle is locked only while the iterable is actually being
        // consumed. Locking eagerly in pull() would leave the handle locked
        // forever if the returned iterable were never iterated.
        lockForIteration(handle, fd);
        handle[kRef]();
        try {
          if (signal) {
            // Signal-aware path
            while (remaining !== 0) {
              if (signal.aborted) {
                throw signal.reason;
              }
              const toRead = remaining > 0 ?
                MathMin(readSize, remaining) : readSize;
              const buf = Buffer.allocUnsafe(toRead);
              let bytesRead;
              try {
                bytesRead =
                  (await binding.read(fd, buf, 0,
                                      toRead, pos, kUsePromises)) || 0;
              } catch (err) {
                ErrorCaptureStackTrace(err as Error, handleErrorFromBinding);
                throw err;
              }
              if (bytesRead === 0) break;
              if (pos >= 0) pos += bytesRead;
              if (remaining > 0) remaining -= bytesRead;
              yield [bytesRead < toRead ? buf.subarray(0, bytesRead) : buf];
            }
          } else {
            // Fast path - no signal check per iteration
            while (remaining !== 0) {
              const toRead = remaining > 0 ?
                MathMin(readSize, remaining) : readSize;
              const buf = Buffer.allocUnsafe(toRead);
              let bytesRead;
              try {
                bytesRead =
                  (await binding.read(fd, buf, 0,
                                      toRead, pos, kUsePromises)) || 0;
              } catch (err) {
                ErrorCaptureStackTrace(err as Error, handleErrorFromBinding);
                throw err;
              }
              if (bytesRead === 0) break;
              if (pos >= 0) pos += bytesRead;
              if (remaining > 0) remaining -= bytesRead;
              yield [bytesRead < toRead ? buf.subarray(0, bytesRead) : buf];
            }
          }
        } finally {
          handle[kLocked] = false;
          handle[kUnref]();
          if (autoClose) {
            await handle.close();
          }
        }
      },
    };

    // If transforms provided, wrap with pull pipeline
    if (transforms.length > 0) {
      const pullArgs = [...transforms];
      if (options) {
        ArrayPrototypePush(pullArgs, options);
      }
      return newStreamsPull(source, ...pullArgs);
    }
    return source;
  };

  /**
   * Return the file contents as an Iterable<Uint8Array[]> using synchronous
   * reads. Optional transforms and options may be provided as trailing
   * arguments, mirroring the Stream.pullSync() signature.
   * @param {...(Function|object)} args - Optional transforms and/or options
   * @returns {Iterable<Uint8Array[]>}
   */
  FileHandle.prototype.pullSync = function pullSync(...args) {
    if (this[kFd] === kNone)
      throw new ERR_INVALID_STATE('The FileHandle is closed');
    if (this[kClosePromise])
      throw new ERR_INVALID_STATE('The FileHandle is closing');
    if (this[kLocked])
      throw new ERR_INVALID_STATE('The FileHandle is locked');

    lazyNewStreams();
    const { transforms, options = kNullPrototo } = newStreamsParsePullArgs(args) as {
      transforms: Transform[];
      options: FilePullOptions | undefined;
    };

    const {
      autoClose = false,
      chunkSize: readSize = kDefaultChunkSize,
    } = options;
    let {
      start: pos = kNone,
      limit: remaining = kNone,
    } = options;

    const handle = this;
    const fd = this[kFd];

    validateBoolean(autoClose, 'options.autoClose');

    if (pos !== kNone) {
      validateInteger(pos, 'options.start', 0);
    }
    if (remaining !== kNone) {
      validateInteger(remaining, 'options.limit', 1);
    }
    if (readSize !== undefined) {
      validateInteger(readSize, 'options.chunkSize', 1);
    }

    function cleanup(): void {
      handle[kLocked] = false;
      handle[kUnref]();
      if (autoClose) {
        handle[kCloseSync]();
      }
    }

    const source = {
      __proto__: null,
      [SymbolIterator](): Iterator<Batch, undefined> & { __proto__?: null } {
        let started = false;
        let done = false;
        return {
          __proto__: null,
          next() {
            if (done) {
              return { done: true, value: undefined };
            }
            if (!started) {
              // Lock lazily, on the first read, so that an iterable that is
              // never consumed does not leave the handle locked forever.
              lockForIteration(handle, fd);
              handle[kRef]();
              started = true;
            }
            if (remaining === 0) {
              done = true;
              cleanup();
              return { done: true, value: undefined };
            }
            const toRead = remaining > 0 ?
              MathMin(readSize, remaining) : readSize;
            const buf = Buffer.allocUnsafe(toRead);
            let bytesRead;
            try {
              bytesRead = binding.read(fd, buf, 0, toRead, pos) || 0;
            } catch (err) {
              done = true;
              cleanup();
              throw err;
            }
            if (bytesRead === 0) {
              done = true;
              cleanup();
              return { done: true, value: undefined };
            }
            if (pos >= 0) pos += bytesRead;
            if (remaining > 0) remaining -= bytesRead;
            const chunk = bytesRead < toRead ?
              buf.subarray(0, bytesRead) : buf;
            return { done: false, value: [chunk] };
          },
          return() {
            if (!done) {
              done = true;
              if (started) cleanup();
            }
            return { done: true, value: undefined };
          },
        };
      },
    };

    if (transforms.length > 0) {
      return newStreamsPullSync(source, ...transforms);
    }
    return source;
  };

  /**
   * Return a new-streams Writer backed by this file handle.
   * The writer uses direct binding.writeBuffer / binding.writeBuffers
   * calls, bypassing the FileHandle.write() validation chain.
   *
   * Supports writev() for batch writes (single syscall per batch).
   * Handles EAGAIN with retry (up to 5 attempts), matching WriteStream.
   * @param {{
   *   autoClose?: boolean;
   *   start?: number;
   * }} [options]
   * @returns {{ write, writev, end, fail }}
   */
  FileHandle.prototype.writer = function writer(options: FileWriterOptions = kNullPrototo) {
    if (this[kFd] === kNone)
      throw new ERR_INVALID_STATE('The FileHandle is closed');
    if (this[kClosePromise])
      throw new ERR_INVALID_STATE('The FileHandle is closing');
    if (this[kLocked])
      throw new ERR_INVALID_STATE('The FileHandle is locked');

    lazyNewStreams();

    validateObject(options, 'options');
    const {
      autoClose = false,
      chunkSize: syncWriteThreshold = kDefaultChunkSize,
    } = options;
    let {
      start: pos = kNone,
      limit: bytesRemaining = kNone,
    } = options;

    const handle = this;
    const fd = this[kFd];
    let totalBytesWritten = 0;
    let closed = false;
    let closing = false;
    let pendingEnd: PromiseWithResolvers<number> | null = null;
    let endingCleanup = false;
    let errored = false;
    let error: unknown;
    let asyncPending = 0;
    let released = false;
    const pendingWrites = new SafeSet<{ reject(reason?: unknown): void }>();
    // Async writes are issued one at a time, in call order. Without this,
    // overlapping write() calls would race on the file position: when no
    // `start` is given every write targets the fd's current (shared)
    // position, and partial writes are completed in follow-up syscalls.
    let writeQueue: Promise<void> = PromiseResolve();

    validateBoolean(autoClose, 'options.autoClose');

    if (pos !== kNone) {
      validateInteger(pos, 'options.start', 0);
    }
    if (bytesRemaining !== kNone) {
      validateInteger(bytesRemaining, 'options.limit', 1);
    }
    if (syncWriteThreshold !== undefined) {
      validateInteger(syncWriteThreshold, 'options.chunkSize', 1);
    }

    this[kLocked] = true;
    handle[kRef]();

    // Write a single buffer with EAGAIN retry (up to 5 retries).
    async function writeAll(
      buf: Uint8Array, offset: number, length: number, position: number, signal: AbortSignal | undefined,
    ): Promise<void> {
      let retries = 0;
      while (length > 0) {
        const bytesWritten = (await PromisePrototypeThen(
          binding.writeBuffer(fd, buf, offset, length, position,
                              kUsePromises),
          undefined,
          handleErrorFromBinding,
        )) || 0;

        signal?.throwIfAborted();

        if (bytesWritten === 0) {
          if (++retries > 5) {
            throw new ERR_OPERATION_FAILED('write failed after retries');
          }
        } else {
          retries = 0;
        }

        totalBytesWritten += bytesWritten;
        offset += bytesWritten;
        length -= bytesWritten;
        if (position >= 0) position += bytesWritten;
      }
    }

    // Writev with EAGAIN retry. On partial write, concatenates remaining
    // buffers and falls back to writeAll (same approach as WriteStream).
    async function writevAll(buffers: Batch, position: number, signal: AbortSignal | undefined): Promise<void> {
      let totalSize = 0;
      for (let i = 0; i < buffers.length; i++) {
        totalSize += buffers[i].byteLength;
      }

      let retries = 0;
      while (totalSize > 0) {
        const bytesWritten = (await PromisePrototypeThen(
          binding.writeBuffers(fd, buffers, position, kUsePromises),
          undefined,
          handleErrorFromBinding,
        )) || 0;

        signal?.throwIfAborted();

        if (bytesWritten === 0) {
          if (++retries > 5) {
            throw new ERR_OPERATION_FAILED('writev failed after retries');
          }
        } else {
          retries = 0;
        }

        totalBytesWritten += bytesWritten;
        totalSize -= bytesWritten;
        if (position >= 0) position += bytesWritten;

        if (totalSize > 0) {
          // Partial write - concatenate remaining and use writeAll.
          const remaining = Buffer.concat(buffers);
          const wrote = bytesWritten;
          await writeAll(remaining, wrote, remaining.length - wrote,
                         position, signal);
          return;
        }
      }
    }

    function releaseAfterFailure(): void {
      if (!errored || asyncPending !== 0 || released) return;
      released = true;
      handle[kLocked] = false;
      handle[kUnref]();
      if (autoClose) {
        handle[kCloseSync]();
      }
    }

    function finishEnd(): void {
      if (!closing || errored || asyncPending !== 0 || endingCleanup) return;
      endingCleanup = true;
      PromisePrototypeThen(cleanup(), () => {
        endingCleanup = false;
        if (errored) return;
        closing = false;
        closed = true;
        pendingEnd!.resolve(totalBytesWritten);
        pendingEnd = null;
      }, (error) => {
        endingCleanup = false;
        if (errored) return;
        closing = false;
        closed = true;
        pendingEnd!.reject(error);
        pendingEnd = null;
      });
    }

    function ignoreWriteQueueResult(): void {}

    // Run `start` once every previously queued write has settled.
    function enqueueWrite(start: () => Promise<void>, signal: AbortSignal | undefined): Promise<void> {
      const operation = PromisePrototypeThen(writeQueue, () => {
        // A failed writer must not touch the file again, and a write whose
        // signal aborted while it was queued must not be started.
        if (errored) throw error;
        signal?.throwIfAborted();
        return start();
      });
      writeQueue = PromisePrototypeThen(operation, ignoreWriteQueueResult,
                                        ignoreWriteQueueResult);
      return operation;
    }

    function trackOperation(operation: Promise<void>): Promise<void> {
      const { promise, resolve, reject } = PromiseWithResolvers<void>();
      const pending = { __proto__: null, reject };
      pendingWrites.add(pending);
      asyncPending++;
      PromisePrototypeThen(operation, (value) => {
        const active = pendingWrites.delete(pending);
        asyncPending--;
        releaseAfterFailure();
        if (active) resolve(value);
        finishEnd();
      }, (error) => {
        const active = pendingWrites.delete(pending);
        asyncPending--;
        releaseAfterFailure();
        if (active) reject(error);
        finishEnd();
      });
      return promise;
    }

    // Synchronous write with EAGAIN retry. Throws on I/O error.
    // Used by writeSync for the full write, and by writevSync for
    // completing a partial writev.
    function writeSyncAll(buf: Uint8Array, offset: number, length: number, position: number): void {
      let retries = 0;
      while (length > 0) {
        const bytesWritten = binding.writeBuffer(fd, buf, offset, length, position) || 0;
        if (bytesWritten === 0) {
          if (++retries > 5) {
            throw new ERR_OPERATION_FAILED('write failed after retries');
          }
        } else {
          retries = 0;
        }
        totalBytesWritten += bytesWritten;
        offset += bytesWritten;
        length -= bytesWritten;
        if (position >= 0) position += bytesWritten;
      }
    }

    async function cleanup(): Promise<void> {
      if (released) return;
      released = true;
      handle[kLocked] = false;
      handle[kUnref]();
      if (autoClose) {
        await handle.close();
      }
    }

    return {
      __proto__: null,
      write(data, options: WriteOptions = kNullPrototo) {
        const chunk = newStreamsToWriterUint8Array(data);
        const signal = newStreamsGetWriterSignal(options);
        if (errored) {
          return PromiseReject(error);
        }
        if (closed) {
          return PromiseReject(
            new ERR_INVALID_STATE.TypeError('The writer is closed'));
        }
        if (closing) {
          return PromiseReject(
            new ERR_INVALID_STATE.TypeError('The writer is closing'));
        }
        if (signal?.aborted) {
          return PromiseReject(signal.reason);
        }
        if (bytesRemaining >= 0 && chunk.byteLength > bytesRemaining) {
          return PromiseReject(
            new ERR_OUT_OF_RANGE('write', `<= ${bytesRemaining} bytes`,
                                 chunk.byteLength));
        }
        if (bytesRemaining > 0) bytesRemaining -= chunk.byteLength;
        const position = pos;
        if (pos >= 0) pos += chunk.byteLength;
        return trackOperation(enqueueWrite(
          () => writeAll(chunk, 0, chunk.byteLength, position, signal),
          signal));
      },

      writev(data, options: WriteOptions = kNullPrototo) {
        const chunks = newStreamsConvertChunks(data);
        const signal = newStreamsGetWriterSignal(options);
        if (errored) {
          return PromiseReject(error);
        }
        if (closed) {
          return PromiseReject(
            new ERR_INVALID_STATE.TypeError('The writer is closed'));
        }
        if (closing) {
          return PromiseReject(
            new ERR_INVALID_STATE.TypeError('The writer is closing'));
        }
        if (signal?.aborted) {
          return PromiseReject(signal.reason);
        }
        let totalSize = 0;
        for (let i = 0; i < chunks.length; i++) {
          totalSize += chunks[i].byteLength;
        }
        if (bytesRemaining >= 0 && totalSize > bytesRemaining) {
          return PromiseReject(
            new ERR_OUT_OF_RANGE('writev', `<= ${bytesRemaining} bytes`,
                                 totalSize));
        }
        if (bytesRemaining > 0) bytesRemaining -= totalSize;
        const position = pos;
        if (pos >= 0) pos += totalSize;
        return trackOperation(enqueueWrite(
          () => writevAll(chunks, position, signal), signal));
      },

      writeSync(data) {
        const chunk = newStreamsToWriterUint8Array(data);
        if (errored || closed || closing || asyncPending) return false;
        const length = chunk.byteLength;
        if (length > syncWriteThreshold) return false;
        if (length === 0) return true;
        if (bytesRemaining >= 0 && length > bytesRemaining) return false;
        const position = pos;
        // First attempt - if this fails with zero bytes written,
        // return false so pipeTo can fall back to async write().
        let bytesWritten;
        try {
          bytesWritten = binding.writeBuffer(fd, chunk, 0, length, position) || 0;
        } catch {
          return false;
        }
        totalBytesWritten += bytesWritten;
        if (position >= 0) {
          pos = position + bytesWritten;
        }
        if (bytesWritten === length) {
          if (bytesRemaining > 0) bytesRemaining -= length;
          return true;
        }
        // Partial write - bytes are on disk. Must complete or throw.
        // Cannot return false here because pipeTo would re-send the
        // full chunk, causing duplicate data on disk.
        writeSyncAll(chunk, bytesWritten, length - bytesWritten,
                     position >= 0 ? position + bytesWritten : -1);
        if (bytesRemaining > 0) bytesRemaining -= length;
        return true;
      },

      writevSync(data) {
        const chunks = newStreamsConvertChunks(data);
        if (errored || closed || closing || asyncPending) return false;
        let totalSize = 0;
        for (let i = 0; i < chunks.length; i++) {
          totalSize += chunks[i].byteLength;
        }
        if (totalSize > syncWriteThreshold) return false;
        if (totalSize === 0) return true;
        if (bytesRemaining >= 0 && totalSize > bytesRemaining) return false;
        const position = pos;
        // writeBuffers throws on error (zero bytes written) - safe
        // to catch and return false for async fallback.
        let bytesWritten;
        try {
          bytesWritten = binding.writeBuffers(fd, chunks, position) || 0;
        } catch {
          return false;
        }
        totalBytesWritten += bytesWritten;
        if (position >= 0) {
          pos = position + bytesWritten;
        }
        if (bytesWritten === totalSize) {
          if (bytesRemaining > 0) bytesRemaining -= totalSize;
          return true;
        }
        // Partial writev - bytes are on disk. Must complete or throw.
        const rest = Buffer.concat(chunks);
        writeSyncAll(rest, bytesWritten,
                     rest.byteLength - bytesWritten,
                     position >= 0 ? position + bytesWritten : -1);
        if (bytesRemaining > 0) bytesRemaining -= totalSize;
        return true;
      },

      end(options: WriteOptions = kNullPrototo) {
        const signal = newStreamsGetWriterSignal(options);
        if (errored) {
          return PromiseReject(error);
        }
        if (closed) {
          return PromiseResolve(totalBytesWritten);
        }
        if (closing) {
          return pendingEnd!.promise;
        }
        if (signal?.aborted) {
          return PromiseReject(signal.reason);
        }
        closing = true;
        pendingEnd = PromiseWithResolvers<number>();
        finishEnd();
        return pendingEnd!.promise;
      },

      endSync() {
        if (errored) return -1;
        if (closed) return totalBytesWritten;
        if (closing) return -1;
        if (asyncPending) return -1;
        closed = true;
        released = true;
        handle[kLocked] = false;
        handle[kUnref]();
        if (autoClose) {
          handle[kCloseSync]();
        }
        return totalBytesWritten;
      },

      fail(reason) {
        if (closed || errored) return;
        errored = true;
        error = reason;
        closing = false;
        closed = true;
        pendingEnd?.reject(reason);
        pendingEnd = null;
        for (const pending of pendingWrites) {
          pending.reject(reason);
        }
        pendingWrites.clear();
        releaseAfterFailure();
      },

      [SymbolAsyncDispose]() {
        if (closing) {
          return pendingEnd?.promise ?? PromiseResolve();
        }
        if (!closed && !errored) {
          this.fail();
        }
        return PromiseResolve();
      },

      [SymbolDispose]() {
        this.fail();
      },
    };
  };
}
