// Ported from Node.js v26.12.1, lib/internal/fs/read/context.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and Vela's `internalBinding('fs')` (fs_binding.ts).

const {
  ArrayPrototypePush,
  FunctionPrototypeCall,
  MathMin,
} = primordials;

import {
  constants,
  createReadFileBufferTooSmallError,
  getReadFileBuffer,
  getReadFileBufferByteLengthName,
} from 'node:internal/fs/utils';
import type { ErrnoException, ReadFileBufferOptions } from 'node:internal/fs/utils';

import { Buffer } from 'node:buffer';

import { FSReqCallback, close, read } from 'node:internal/vela/fs_binding';

import {
  AbortError,
  aggregateTwoErrors,
} from 'node:internal/errors';
import type { AbortSignal } from 'node:internal/abort_controller';

const {
  kReadFileBufferLength,
  kReadFileUnknownBufferLength,
} = constants;

/** fs.readFile's options, as the context reads them. */
interface ReadFileContextOptions extends ReadFileBufferOptions {
  encoding?: string | null;
}

/** fs.readFile's callback: the error, or the file's contents. */
// Its error may be any value a step threw (the user's `options.buffer` function, say).
type ReadFileCallback = (err: unknown, data?: string | Buffer) => void;

/** What a request's callback runs on: the request, or (for a user's fd) an object with the context. */
interface WithContext {
  context: ReadFileContext;
}

function readFileAfterRead(this: WithContext, err: ErrnoException | null, bytesRead?: number): void {
  const context = this.context;

  if (err)
    return context.close(err);

  if (context.checkOverflow) {
    context.checkOverflow = false;

    if (bytesRead !== 0) {
      return context.close(createReadFileBufferTooSmallError(
        context.bufferByteLengthName,
        context.buffer.byteLength,
      ));
    }

    return context.close();
  }

  context.pos += bytesRead ?? 0;

  if (context.userBuffer) {
    if (context.pos === context.size || bytesRead === 0) {
      context.close();
    } else {
      context.read();
    }
    return;
  }

  if (context.pos === context.size || bytesRead === 0) {
    context.close();
  } else {
    if (context.size === 0) {
      // Unknown size, just read until we don't get bytes.
      const buffer = bytesRead === kReadFileUnknownBufferLength ?
        context.buffer : context.buffer.slice(0, bytesRead);
      ArrayPrototypePush(context.buffers, buffer);
    }
    context.read();
  }
}

function readFileAfterClose(this: WithContext, err: ErrnoException | null): void {
  const context = this.context;
  const callback = context.callback;
  let buffer: Buffer | string | null = null;

  if (context.err || err)
    return callback(aggregateTwoErrors(err, context.err));

  try {
    if (context.userBuffer) {
      buffer = context.buffer.subarray(0, context.pos);
    } else if (context.size === 0) {
      buffer = Buffer.concat(context.buffers, context.pos);
    } else if (context.pos < context.size) {
      buffer = context.buffer.slice(0, context.pos);
    } else {
      buffer = context.buffer;
    }

    if (context.encoding)
      buffer = buffer.toString(context.encoding);
  } catch (err) {
    return callback(err);
  }

  callback(null, buffer);
}

class ReadFileContext {
  fd: number | undefined;
  isUserFd: boolean | undefined;
  size: number;
  callback: ReadFileCallback;
  // Vela: Node starts `buffers` and `buffer` as null; here the empty list and Buffer, so
  // that each has one type (`prepare` sets the one a read uses before any read).
  buffers: Buffer[];
  buffer: Buffer;
  pos: number;
  encoding: string | null | undefined;
  options: ReadFileContextOptions;
  err: unknown;
  signal: AbortSignal | undefined;
  userBuffer: boolean;
  bufferByteLengthName: string;
  overflowBuffer: Buffer | null;
  checkOverflow: boolean;

  constructor(callback: ReadFileCallback, options: ReadFileContextOptions) {
    this.fd = undefined;
    this.isUserFd = undefined;
    this.size = 0;
    this.callback = callback;
    this.buffers = [];
    this.buffer = kEmptyBuffer;
    this.pos = 0;
    this.encoding = options.encoding;
    this.options = options;
    this.err = null;
    this.signal = undefined;
    this.userBuffer = false;
    this.bufferByteLengthName = '';
    this.overflowBuffer = null;
    this.checkOverflow = false;
  }

  prepare(): void {
    const buffer = getReadFileBuffer(this.options, this.size);

    if (buffer !== undefined) {
      this.buffer = buffer;
      this.userBuffer = true;
      this.bufferByteLengthName = getReadFileBufferByteLengthName(this.options);
      return;
    }

    if (this.size === 0) {
      this.buffers = [];
    } else {
      this.buffer = Buffer.allocUnsafeSlow(this.size);
    }
  }

  read(): void {
    let buffer;
    let offset;
    let length;

    if (this.signal?.aborted) {
      return this.close(
        new AbortError(undefined, { cause: this.signal.reason }));
    }

    if (this.userBuffer) {
      if (this.size === 0) {
        buffer = this.buffer;
        offset = this.pos;
        length = this.buffer.byteLength - this.pos;

        if (length === 0) {
          buffer = this.overflowBuffer ??= Buffer.allocUnsafeSlow(1);
          offset = 0;
          length = 1;
          this.checkOverflow = true;
        }
      } else {
        buffer = this.buffer;
        offset = this.pos;
        length = MathMin(kReadFileBufferLength, this.size - this.pos);
      }
    } else if (this.size === 0) {
      buffer = Buffer.allocUnsafeSlow(kReadFileUnknownBufferLength);
      offset = 0;
      length = kReadFileUnknownBufferLength;
      this.buffer = buffer;
    } else {
      buffer = this.buffer;
      offset = this.pos;
      length = MathMin(kReadFileBufferLength, this.size - this.pos);
    }

    const req = new FSReqCallback<number, ReadFileContext>();
    req.oncomplete = readFileAfterRead;
    req.context = this;

    read(this.fd ?? -1, buffer, offset, length, -1, req);
  }

  close(err?: unknown): void {
    if (this.isUserFd) {
      process.nextTick(function tick(context: ReadFileContext) {
        FunctionPrototypeCall(readFileAfterClose, { context }, null);
      }, this);
      return;
    }

    const req = new FSReqCallback<void, ReadFileContext>();
    req.oncomplete = readFileAfterClose;
    req.context = this;
    this.err = err;

    close(this.fd ?? -1, req);
  }
}

const kEmptyBuffer = Buffer.alloc(0);

export default ReadFileContext;
export { ReadFileContext as 'module.exports', ReadFileContext };
export type { ReadFileCallback, ReadFileContextOptions };
