// Ported from Node.js v26.12.1, lib/internal/js_stream_socket.js (MIT: see crates/vela-node/LICENSE).
// A `net.Socket` whose handle is a JS stream. TLS and HTTP use this when the byte
// source is not a real TCP handle. `require('internal/js_stream_socket')` is the class.

import { Buffer } from 'node:buffer';
import { NetSocketClass as Socket } from 'node:net';
import { type DuplexInstance as Duplex } from 'node:stream';
import { setImmediate } from 'node:timers';
import { codes, ErrnoException } from 'node:internal/errors';
import { JSStream } from 'node:internal/js_stream';
import { ShutdownWrap, WriteWrap } from 'node:internal/stream_wrap';
import { errorList } from 'vela:node/uv';

const { ERR_SOCKET_CLOSED, ERR_STREAM_WRAP } = codes;

let uvByName: Map<string, number> | undefined;

function uvConstant(name: string): number {
  if (uvByName === undefined) {
    const map = new Map<string, number>();
    const list = errorList();
    for (let i = 0; i < list.length; i++) {
      map.set(list[i][1], list[i][0]);
    }
    uvByName = map;
  }
  return uvByName.get(name) ?? 0;
}

function writeErrCode(err: Error): number {
  const code = (err as { code?: unknown }).code;
  if (typeof code === 'string') {
    const uv = uvConstant(code);
    if (uv !== 0) return uv;
  }
  return uvConstant('EPIPE');
}

function jsStreamFrom(handle: { reading?: boolean } | null): JSStream | null {
  if (handle instanceof JSStream) return handle;
  return null;
}

function bytesOf(chunk: unknown, encoding: string): Uint8Array {
  if (chunk instanceof Uint8Array) return chunk;
  return Buffer.from(String(chunk), encoding);
}

/**
 * Node's `JSStreamSocket`. The test suite also calls it `StreamWrap`
 * (`require('internal/js_stream_socket')` and `{ StreamWrap }`).
 */
class JSStreamSocket extends Socket {
  static get StreamWrap(): typeof JSStreamSocket {
    return JSStreamSocket;
  }

  stream: Duplex;
  #currentWrite: WriteWrap | null = null;
  #currentShutdown: ShutdownWrap | null = null;
  #pendingShutdown: ShutdownWrap | null = null;
  #pendingClose = false;

  constructor(stream: Duplex) {
    const handle = new JSStream();
    super();
    this._handle = handle;
    handle.owner = this;
    handle.close = (cb) => {
      this.#doClose(cb);
    };
    handle.onreadstart = () => this.readStart();
    handle.onreadstop = () => this.readStop();
    handle.onshutdown = (req) => this.doShutdown(req);
    handle.onwrite = (req, bufs) => this.doWrite(req, bufs);

    this.stream = stream;
    stream.pause();
    stream.on('error', (err: Error) => {
      this.emit('error', err);
    });
    const ondata = (chunk: unknown): void => {
      if (typeof chunk === 'string' || stream.readableObjectMode === true) {
        stream.pause();
        stream.removeListener('data', ondata);
        this.emit('error', new ERR_STREAM_WRAP());
        return;
      }
      const current = jsStreamFrom(this._handle);
      if (current !== null && chunk instanceof Uint8Array) current.readBuffer(chunk);
    };
    stream.on('data', ondata);
    stream.once('end', () => {
      const current = jsStreamFrom(this._handle);
      if (current !== null) current.emitEOF();
    });
    stream.once('close', () => {
      this.destroy();
    });

    this.readable = stream.readable;
    this.writable = stream.writable;
    this.read(0);
  }

  /** True once either side has closed. The handle calls this while shutting down. */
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
    if (this.#currentWrite !== null) {
      this.#pendingShutdown = req;
      return 0;
    }
    this.#currentShutdown = req;
    if (this.#pendingClose) return 0;
    const handle = jsStreamFrom(this._handle);
    if (handle === null) return 0;
    process.nextTick(() => {
      this.stream.end(() => {
        this.#finishShutdown(handle, 0);
      });
    });
    return 0;
  }

  #finishShutdown(handle: JSStream, errCode: number): void {
    if (this.#currentShutdown === null) return;
    const req = this.#currentShutdown;
    this.#currentShutdown = null;
    handle.finishShutdown(req, errCode);
  }

  doWrite(req: WriteWrap, bufs: Uint8Array[]): number {
    if (this.#pendingClose) {
      this.#currentWrite = req;
      return 0;
    }
    if (this._handle === null) return 0;
    const handle = jsStreamFrom(this._handle);
    if (handle === null) return 0;

    let pending = bufs.length;
    const done = (err?: Error | null): void => {
      if ((err === undefined || err === null) && --pending !== 0) return;
      pending = 0;
      const errCode = err ? writeErrCode(err) : 0;
      setImmediate(() => {
        this.#finishWrite(handle, errCode);
      });
    };

    try {
      this.stream.cork();
      for (let i = 0; i < bufs.length; i++) {
        this.stream.write(bufs[i], done);
      }
      this.stream.uncork();
    } catch (err) {
      const error = err instanceof Error ? err : new Error(String(err));
      process.nextTick(() => {
        throw error;
      });
      return uvConstant('EPROTO');
    }

    this.#currentWrite = req;
    return 0;
  }

  #finishWrite(handle: JSStream, errCode: number): void {
    if (this.#currentWrite === null) return;
    const req = this.#currentWrite;
    this.#currentWrite = null;
    handle.finishWrite(req, errCode);
    const pending = this.#pendingShutdown;
    if (pending !== null) {
      this.#pendingShutdown = null;
      this.doShutdown(pending);
    }
  }

  #doClose(cb: () => void): void {
    if (this.#pendingClose) {
      cb();
      return;
    }
    this.#pendingClose = true;
    const handle = jsStreamFrom(this._handle);
    this.stream.destroy();
    setImmediate(() => {
      if (handle !== null) {
        const canceled = uvConstant('ECANCELED');
        this.#finishWrite(handle, canceled);
        this.#finishShutdown(handle, canceled);
      }
      this.#pendingClose = false;
      cb();
    });
  }

  override _read(): void {
    const handle = jsStreamFrom(this._handle);
    if (handle === null || handle.reading) return;
    handle.reading = true;
    const err = handle.readStart();
    if (err !== 0) this.destroy(new ErrnoException(err, 'read'));
  }

  override _write(chunk: unknown, encoding: string, callback: (err?: Error | null) => void): void {
    const handle = jsStreamFrom(this._handle);
    if (handle === null) {
      callback(new ERR_SOCKET_CLOSED());
      return;
    }
    const req = new WriteWrap();
    req.handle = handle;
    const err = handle.writeBuffer(req, bytesOf(chunk, encoding));
    if (err !== 0) {
      callback(new ErrnoException(err, 'write'));
      return;
    }
    req.oncomplete = (status) => {
      if (status < 0) callback(new ErrnoException(status, 'write'));
      else callback();
    };
  }

  override _final(callback: (err?: Error | null) => void): void {
    const handle = jsStreamFrom(this._handle);
    if (handle === null) {
      callback();
      return;
    }
    const req = new ShutdownWrap();
    req.handle = handle;
    req.oncomplete = (status) => {
      if (status !== 0) callback(new ErrnoException(status, 'shutdown'));
      else callback();
    };
    const err = handle.shutdown(req);
    if (err !== 0) callback(new ErrnoException(err, 'shutdown'));
  }

  override _destroy(err: Error | null, callback: (err?: Error | null) => void): void {
    const handle = jsStreamFrom(this._handle);
    if (handle !== null && handle.close !== undefined) handle.close(() => {});
    super._destroy(err, callback);
  }
}

export { JSStreamSocket as 'module.exports' };
export default JSStreamSocket;
export { JSStreamSocket as StreamWrap };
