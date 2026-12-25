// Ported from Node.js v26.12.1, lib/internal/stream_base_commons.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { FastBuffer } from 'node:internal/buffer';
import {
  kArrayBufferOffset,
  kBytesWritten,
  kLastWriteErr,
  kReadBytesOrError,
  streamBaseState,
  type StreamHandle,
  type WriteCallback,
  type WriteWrap,
} from 'vela:node/stream_wrap';
import { UV_EOF } from 'node:internal/uv';
import { ErrnoException } from 'node:internal/errors';
import { symbols } from 'node:internal/async_hooks';
import { getTimerDuration, kTimeout, reuseOrCreateUnrefTimeout } from 'node:internal/timers';
import { isUint8Array } from 'node:internal/util/types';
import { clearTimeout } from 'node:timers';
import { validateFunction } from 'node:internal/validators';
import type { DuplexInstance } from 'node:stream';
import type { WritevChunks } from 'node:internal/streams/writable';
import { debuglog, type DebugLoggerCallback } from 'node:internal/util/debuglog';

const {
  Array,
  Symbol,
} = primordials;

const { owner_symbol } = symbols;

const kMaybeDestroy: unique symbol = Symbol('kMaybeDestroy') as typeof kMaybeDestroy;
const kUpdateTimer: unique symbol = Symbol('kUpdateTimer') as typeof kUpdateTimer;
const kAfterAsyncWrite: unique symbol = Symbol('kAfterAsyncWrite') as typeof kAfterAsyncWrite;
const kHandle: unique symbol = Symbol('kHandle') as typeof kHandle;
const kBoundSession: unique symbol = Symbol('kBoundSession') as typeof kBoundSession;
const kSession: unique symbol = Symbol('kSession') as typeof kSession;

let debug: Parameters<DebugLoggerCallback>[0] = debuglog('stream', (fn) => {
  debug = fn;
});
const kBuffer: unique symbol = Symbol('kBuffer') as typeof kBuffer;
const kBufferGen: unique symbol = Symbol('kBufferGen') as typeof kBufferGen;
const kBufferCb: unique symbol = Symbol('kBufferCb') as typeof kBufferCb;

interface HasTimer {
  [kUpdateTimer](): void;
}

/** What these functions use of the stream that owns a handle: `net.Socket`, an HTTP/2 stream. */
interface HandleStream extends DuplexInstance, HasTimer {
  [kHandle]: StreamHandle | null;
  [kAfterAsyncWrite](req: WriteWrap): void;
  [kTimeout]: VelaTimeout | null;
  [kBuffer]?: Uint8Array | true | null;
  [kBufferGen]?: (() => unknown) | null;
  [kBufferCb]?: ((nread: number, buffer: Uint8Array) => unknown) | null;
  [kMaybeDestroy]?: () => void;
  [kSession]?: HasTimer;
  [kBoundSession]?: HasTimer;
  timeout?: number;
  _onTimeout(): void;
}

/** How a write went: `async` when it is still under way. */
interface WriteOutcome {
  async: boolean;
  bytes: number;
}

function onWriteComplete(this: WriteWrap, status: number): void {
  debug('onWriteComplete', status, this.error);

  const stream = this.handle?.[owner_symbol] as HandleStream;

  if (status < 0) {
    const error = new ErrnoException(status, 'write', this.error);
    if (typeof this.callback === 'function') {
      this.callback(error);
      return;
    }

    stream.destroy(error);
    return;
  }

  if (stream.destroyed) {
    if (typeof this.callback === 'function')
      this.callback(null);
    return;
  }

  stream[kUpdateTimer]();
  stream[kAfterAsyncWrite](this);

  if (typeof this.callback === 'function')
    this.callback(null);
}

function writevGeneric(self: HandleStream, data: WritevChunks, cb: WriteCallback): WriteOutcome {
  const handle = self[kHandle] as StreamHandle;
  const allBuffers = data.allBuffers;
  let chunks: unknown[];
  if (allBuffers) {
    chunks = data;
    for (let i = 0; i < data.length; i++)
      chunks[i] = data[i].chunk;
  } else {
    chunks = new Array(data.length << 1);
    for (let i = 0; i < data.length; i++) {
      const entry = data[i];
      chunks[i * 2] = entry.chunk;
      chunks[i * 2 + 1] = entry.encoding;
    }
  }
  const ret = handle.writev(null, chunks, allBuffers);

  return afterWriteDispatched(handle, ret, chunks, cb);
}

function writeGeneric(self: HandleStream, data: unknown, encoding: string, cb: WriteCallback): WriteOutcome {
  const handle = self[kHandle] as StreamHandle;
  let ret: number | WriteWrap;
  let buffer: Uint8Array | null = null;

  switch (encoding) {
    case 'buffer':
      buffer = data as Uint8Array;
      ret = handle.writeBuffer(null, buffer);
      break;
    case 'latin1':
    case 'binary':
      ret = handle.writeLatin1String(null, data as string);
      break;
    case 'utf8':
    case 'utf-8':
      ret = handle.writeUtf8String(null, data as string);
      break;
    case 'ascii':
      ret = handle.writeAsciiString(null, data as string);
      break;
    case 'ucs2':
    case 'ucs-2':
    case 'utf16le':
    case 'utf-16le':
      ret = handle.writeUcs2String(null, data as string);
      break;
    default:
      buffer = Buffer.from(data as string, encoding);
      ret = handle.writeBuffer(null, buffer);
      break;
  }

  return afterWriteDispatched(handle, ret, buffer, cb);
}

// `ret` is either a numeric error code (when the write - or its failure -
// completed synchronously and no write request was created) or the WriteWrap
// object of a dispatched write.
function afterWriteDispatched(
  handle: StreamHandle,
  ret: number | WriteWrap,
  buffer: unknown,
  cb: WriteCallback,
): WriteOutcome {
  const bytes = streamBaseState[kBytesWritten];

  if (typeof ret === 'number') {
    // The write (or its failure) completed synchronously.
    if (ret !== 0)
      cb(new ErrnoException(ret, 'write'));
    else if (typeof cb === 'function')
      cb();
    return { async: false, bytes };
  }

  const req = ret;
  const err = streamBaseState[kLastWriteErr];
  if (err !== 0) {
    cb(new ErrnoException(err, 'write', req.error));
    return { async: false, bytes };
  }

  req.handle = handle;
  req.oncomplete = onWriteComplete;
  req.callback = cb;
  req.async = true;
  req.bytes = bytes;
  // Retain the data (or chunks) being written until the write completes.
  req.buffer = buffer;

  // If the write completed synchronously inside the write call, before
  // `oncomplete` could be attached, the completion status has been recorded;
  // deliver it now.
  const status = req.writeStatus;
  if (status !== null) {
    req.writeStatus = null;
    req.oncomplete(status);
  }

  return req;
}

function onStreamRead(this: StreamHandle, arrayBuffer: ArrayBuffer | undefined): Uint8Array | undefined {
  const nread = streamBaseState[kReadBytesOrError];

  const handle = this;
  const stream = this[owner_symbol] as HandleStream;

  stream[kUpdateTimer]();

  if (nread > 0 && !stream.destroyed) {
    let ret: Uint8Array | undefined;
    let result: boolean;
    const userBuf = stream[kBuffer];
    if (userBuf) {
      result = (stream[kBufferCb]!(nread, userBuf as Uint8Array) !== false);
      const bufGen = stream[kBufferGen];
      if (bufGen !== null && bufGen !== undefined) {
        const nextBuf = bufGen();
        if (isUint8Array(nextBuf))
          stream[kBuffer] = ret = nextBuf;
      }
    } else {
      const offset = streamBaseState[kArrayBufferOffset];
      const buf = new FastBuffer(arrayBuffer as ArrayBuffer, offset, nread);
      result = stream.push(buf);
    }
    if (!result) {
      handle.reading = false;
      if (!stream.destroyed) {
        const err = handle.readStop();
        if (err)
          stream.destroy(new ErrnoException(err, 'read'));
      }
    }

    return ret;
  }

  if (nread === 0) {
    return;
  }

  // After seeing EOF, most streams will be closed permanently,
  // and will not deliver any more read events after this point.
  // (equivalently, it should have called readStop on itself already).
  // Some streams may be reset and explicitly started again with a call
  // to readStart, such as TTY.

  if (nread !== UV_EOF) {
    // CallJSOnreadMethod expects the return value to be a buffer.
    // Ref: https://github.com/nodejs/node/pull/34375
    stream.destroy(new ErrnoException(nread, 'read'));
    return;
  }

  // Defer this until we actually emit end
  if (stream._readableState.endEmitted) {
    if (stream[kMaybeDestroy])
      stream[kMaybeDestroy]();
  } else {
    if (stream[kMaybeDestroy])
      stream.on('end', stream[kMaybeDestroy]);

    // Push a null to signal the end of data.
    // Do it before `maybeDestroy` for correct order of events:
    // `end` -> `close`
    stream.push(null);
    stream.read(0);
  }
}

function onStreamTimeout(stream: HandleStream): void {
  stream._onTimeout();
}

function setStreamTimeout<Self extends HandleStream>(this: Self, msecs: number, callback?: () => void): Self {
  if (this.destroyed)
    return this;

  this.timeout = msecs;

  // Type checking identical to timers.enroll()
  msecs = getTimerDuration(msecs, 'msecs');

  // Attempt to clear an existing timer in both cases -
  //  even if it will be rescheduled we don't want to leak an existing timer.
  // The cleared Timeout stays referenced in this[kTimeout] so that it can be
  // reused the next time a timeout is set, e.g. on keep-alive connections.
  clearTimeout(this[kTimeout]);

  if (msecs === 0) {
    if (callback !== undefined) {
      validateFunction(callback, 'callback');
      this.removeListener('timeout', callback);
    }
  } else {
    this[kTimeout] =
      reuseOrCreateUnrefTimeout<HandleStream>(this[kTimeout], onStreamTimeout, msecs, this);
    if (this[kSession]) this[kSession][kUpdateTimer]();
    if (this[kBoundSession]) this[kBoundSession][kUpdateTimer]();

    if (callback !== undefined) {
      validateFunction(callback, 'callback');
      this.once('timeout', callback);
    }
  }
  return this;
}

export {
  writevGeneric,
  writeGeneric,
  onStreamRead,
  kAfterAsyncWrite,
  kMaybeDestroy,
  kUpdateTimer,
  kHandle,
  kSession,
  kBoundSession,
  setStreamTimeout,
  kBuffer,
  kBufferCb,
  kBufferGen,
};
export type { HandleStream, WriteOutcome };
