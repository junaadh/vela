// Ported from Node.js v26.12.1, lib/internal/js_stream_socket.js (MIT: see crates/vela-node/LICENSE).

import { Socket } from 'node:net';
import type { DuplexInstance } from 'node:stream';
import { setImmediate } from 'node:timers';
import assert from 'node:internal/assert';
import { symbols } from 'node:internal/async_hooks';
import { codes, uvGetErrorMap } from 'node:internal/errors';
import { JSStream } from 'vela:node/js_stream';
import { kBoundSession, type HandleStream } from 'node:internal/stream_base_commons';
import type { ShutdownWrap, WriteWrap } from 'vela:node/stream_wrap';
import { UV_ECANCELED, UV_EPIPE } from 'node:internal/uv';
import { debuglog, type DebugLoggerCallback } from 'node:internal/util/debuglog';

const { Symbol } = primordials;

const { owner_symbol } = symbols;
const { ERR_STREAM_WRAP } = codes;

let debug: Parameters<DebugLoggerCallback>[0] = debuglog('stream_socket', (fn) => {
  debug = fn;
});

const kCurrentWriteRequest: unique symbol = Symbol('kCurrentWriteRequest') as typeof kCurrentWriteRequest;
const kCurrentShutdownRequest: unique symbol = Symbol('kCurrentShutdownRequest') as typeof kCurrentShutdownRequest;
const kPendingShutdownRequest: unique symbol = Symbol('kPendingShutdownRequest') as typeof kPendingShutdownRequest;
const kPendingClose: unique symbol = Symbol('kPendingClose') as typeof kPendingClose;

function owner(handle: JSStream): JSStreamSocket {
  return handle[owner_symbol] as JSStreamSocket;
}

function isClosing(this: JSStream): boolean { return owner(this).isClosing(); }

function onreadstart(this: JSStream): number { return owner(this).readStart(); }

function onreadstop(this: JSStream): number { return owner(this).readStop(); }

function onshutdown(this: JSStream, req: ShutdownWrap): number { return owner(this).doShutdown(req); }

function onwrite(this: JSStream, req: WriteWrap, bufs: Uint8Array[]): number { return owner(this).doWrite(req, bufs); }

/** `uv['UV_' + code]`. */
function errorNumber(err: Error & { code?: unknown }): number {
  for (const { 0: number, 1: entry } of uvGetErrorMap()) {
    if (entry[0] === err.code) return number;
  }
  return UV_EPIPE;
}

/* This class serves as a wrapper for when the C++ side of Node wants access
 * to a standard JS stream. For example, TLS or HTTP do not operate on network
 * resources conceptually, although that is the common case and what we are
 * optimizing for; in theory, they are completely composable and can work with
 * any stream resource they see.
 *
 * For the common case, i.e. a TLS socket wrapping around a net.Socket, we
 * can skip going through the JS layer and let TLS access the raw C++ handle
 * of a net.Socket. The flipside of this is that, to maintain composability,
 * we need a way to create "fake" net.Socket instances that call back into a
 * "real" JavaScript stream. JSStreamSocket is exactly this.
 */
class JSStreamSocket extends Socket {
  declare stream: DuplexInstance & { [kBoundSession]?: HandleStream[typeof kBoundSession] };
  declare [kCurrentWriteRequest]: WriteWrap | null;
  declare [kCurrentShutdownRequest]: ShutdownWrap | null;
  declare [kPendingShutdownRequest]: ShutdownWrap | null;
  declare [kPendingClose]: boolean;

  constructor(stream: DuplexInstance) {
    const handle = new JSStream();
    handle.close = (cb) => {
      debug('close');
      this.doClose(cb);
    };
    // Inside of the following functions, `this` refers to the handle
    // and `this[owner_symbol]` refers to this JSStreamSocket instance.
    handle.isClosing = isClosing;
    handle.onreadstart = onreadstart;
    handle.onreadstop = onreadstop;
    handle.onshutdown = onshutdown;
    handle.onwrite = onwrite;

    stream.pause();
    stream.on('error', (err: Error) => this.emit('error', err));
    const ondata = (chunk: string | Uint8Array): void => {
      if (typeof chunk === 'string' ||
          stream.readableObjectMode === true) {
        // Make sure that no further `data` events will happen.
        stream.pause();
        stream.removeListener('data', ondata);

        this.emit('error', new ERR_STREAM_WRAP());
        return;
      }

      debug('data', chunk.length);
      if (this._handle)
        (this._handle as JSStream).readBuffer(chunk);
    };
    stream.on('data', ondata);
    stream.once('end', () => {
      debug('end');
      if (this._handle)
        (this._handle as JSStream).emitEOF();
    });
    // Some `Stream` don't pass `hasError` parameters when closed.
    stream.once('close', () => {
      // Errors emitted from `stream` have also been emitted to this instance
      // so that we don't pass errors to `destroy()` again.
      this.destroy();
    });

    super({ handle, manualStart: true });
    this.stream = stream;
    this[kCurrentWriteRequest] = null;
    this[kCurrentShutdownRequest] = null;
    this[kPendingShutdownRequest] = null;
    this[kPendingClose] = false;
    this.readable = stream.readable;
    this.writable = stream.writable;

    // Start reading.
    this.read(0);
  }

  // Allow legacy requires in the test suite to keep working:
  //   const { StreamWrap } = require('internal/js_stream_socket')
  static get StreamWrap(): typeof JSStreamSocket {
    return JSStreamSocket;
  }

  isClosing(): boolean {
    return !this.readable || !this.writable;
  }

  readStart(): number {
    this.stream.resume();
    return 0;
  }

  readStop(): number {
    this.stream.pause();
    return 0;
  }

  doShutdown(req: ShutdownWrap): number {
    // TODO(addaleax): It might be nice if we could get into a state where
    // DoShutdown() is not called on streams while a write is still pending.
    //
    // Currently, the only part of the code base where that happens is the
    // TLS implementation, which calls both DoWrite() and DoShutdown() on the
    // underlying network stream inside of its own DoShutdown() method.
    // Working around that on the native side is not quite trivial (yet?),
    // so for now that is supported here.

    if (this[kCurrentWriteRequest] !== null) {
      this[kPendingShutdownRequest] = req;
      return 0;
    }

    assert(this[kCurrentWriteRequest] === null);
    assert(this[kCurrentShutdownRequest] === null);
    this[kCurrentShutdownRequest] = req;

    if (this[kPendingClose]) {
      // If doClose is pending, the stream & this._handle are gone. We can't do
      // anything. doClose will call finishShutdown with ECANCELED for us shortly.
      return 0;
    }

    const handle = this._handle as JSStream;
    assert(handle !== null);

    process.nextTick(() => {
      // Ensure that write is dispatched asynchronously.
      this.stream.end(() => {
        this.finishShutdown(handle, 0);
      });
    });
    return 0;
  }

  // handle === this._handle except when called from doClose().
  finishShutdown(handle: JSStream, errCode: number): void {
    // The shutdown request might already have been cancelled.
    if (this[kCurrentShutdownRequest] === null)
      return;
    const req = this[kCurrentShutdownRequest];
    this[kCurrentShutdownRequest] = null;
    handle.finishShutdown(req, errCode);
  }

  doWrite(req: WriteWrap, bufs: Uint8Array[]): number {
    assert(this[kCurrentWriteRequest] === null);
    assert(this[kCurrentShutdownRequest] === null);

    if (this[kPendingClose]) {
      // If doClose is pending, the stream & this._handle are gone. We can't do
      // anything. doClose will call finishWrite with ECANCELED for us shortly.
      this[kCurrentWriteRequest] = req; // Store req, for doClose to cancel
      return 0;
    } else if (this._handle === null) {
      // If this._handle is already null, there is nothing left to do with a
      // pending write request, so we discard it.
      return 0;
    }

    const handle = this._handle as JSStream;

    let pending = bufs.length;

    const done = (err?: Error | null): void => {
      if (!err && --pending !== 0)
        return;

      // Ensure that this is called once in case of error
      pending = 0;

      let errCode = 0;
      if (err) {
        errCode = errorNumber(err);
      }

      // Ensure that write was dispatched
      setImmediate(() => {
        this.finishWrite(handle, errCode);
      });
    };

    this.stream.cork();
    for (let i = 0; i < bufs.length; ++i)
      this.stream.write(bufs[i], done);
    this.stream.uncork();

    // Only set the request here, because the `write()` calls could throw.
    this[kCurrentWriteRequest] = req;

    return 0;
  }

  // handle === this._handle except when called from doClose().
  finishWrite(handle: JSStream, errCode: number): void {
    // The write request might already have been cancelled.
    if (this[kCurrentWriteRequest] === null)
      return;
    const req = this[kCurrentWriteRequest];
    this[kCurrentWriteRequest] = null;

    handle.finishWrite(req, errCode);
    if (this[kPendingShutdownRequest]) {
      const req = this[kPendingShutdownRequest];
      this[kPendingShutdownRequest] = null;
      this.doShutdown(req);
    }
  }

  doClose(cb?: () => void): void {
    this[kPendingClose] = true;

    const handle = this._handle as JSStream;

    // When sockets of the "net" module destroyed, they will call
    // `this._handle.close()` which will also emit EOF if not emitted before.
    // This feature makes sockets on the other side emit "end" and "close"
    // even though we haven't called `end()`. As `stream` are likely to be
    // instances of `net.Socket`, calling `stream.destroy()` manually will
    // avoid issues that don't properly close wrapped connections.
    this.stream.destroy();

    setImmediate(() => {
      // Should be already set by net.js
      assert(this._handle === null);

      this.finishWrite(handle, UV_ECANCELED);
      this.finishShutdown(handle, UV_ECANCELED);

      this[kPendingClose] = false;

      cb?.();
    });
  }

  get [kBoundSession](): HandleStream[typeof kBoundSession] {
    return this.stream[kBoundSession];
  }

  set [kBoundSession](session: HandleStream[typeof kBoundSession]) {
    this.stream[kBoundSession] = session;
  }
}

export { JSStreamSocket as 'module.exports' };
export default JSStreamSocket;
export { JSStreamSocket as StreamWrap };
