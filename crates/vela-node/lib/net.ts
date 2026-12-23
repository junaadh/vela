// Ported from Node.js v26.12.1, lib/net.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { asyncIdSymbol, newAsyncId } from 'node:internal/async_hooks';
import { getAsyncContext, setAsyncContext } from 'vela:node/process';
import EventEmitter from 'node:events';
import { Duplex } from 'node:stream';
import { clearTimeout, setTimeout } from 'node:timers';
import type { AbortSignal } from 'node:internal/abort_controller';
import { told } from 'node:internal/channel';
import { AbortError, codes, uvErrmapGet } from 'node:internal/errors';
import { addAbortListener } from 'node:internal/events/abort_listener';
import { BlockList } from 'node:internal/blocklist';
import type { WriteCallback, WritevChunks } from 'node:internal/streams/writable';
import { KeepAlive } from 'vela:node/keepalive';
import {
  Pipe,
  TCP,
  hasListener as hostHasListener,
  idFromFd,
  isIP,
  isIPv4,
  isIPv6,
  isLegalPort,
  isPipeName,
  kNormalizedArgsSymbol,
  kSetKeepAlive,
  kSetKeepAliveCount,
  kSetKeepAliveInitialDelay,
  kSetKeepAliveInterval,
  kSetNoDelay,
} from 'node:internal/net';
import {
  validateAbortSignal,
  validateBoolean,
  validateFunction,
  validateInt32,
  validateNumber,
  validateObject,
  validatePort,
  validateString,
} from 'node:internal/validators';
import {
  accept as hostAccept,
  closeListener as hostCloseListener,
  cancelSocketRead as hostCancelSocketRead,
  closeSocket as hostCloseSocket,
  connectTcp as hostConnectTcp,
  connectUnix as hostConnectUnix,
  listenTcp as hostListenTcp,
  listenUnix as hostListenUnix,
  readSocket as hostReadSocket,
  hasPendingRead as hostHasPendingRead,
  shutdownSocket as hostShutdownSocket,
  writeSocket as hostWriteSocket,
  writeSocketSync as hostWriteSocketSync,
  tryWriteSocket as hostTryWriteSocket,
} from 'node:internal/net';

const {
  ArrayFrom,
  ArrayIsArray,
  Error,
  MathTrunc,
  ReflectConstruct,
  Number,
  SafeSet,
  SafeWeakMap,
  String,
  SymbolAsyncDispose,
  SymbolDispose,
} = primordials;

interface NetServerState {
  listenerId: number;
  address: AddressInfo | string | null;
  connections: Set<Socket>;
  closing: boolean;
  abortListener: { [Symbol.dispose](): void } | undefined;
  keep: KeepAlive;
}

const netServers = new SafeWeakMap<Server, NetServerState>();

function netServerState(self: Server): NetServerState {
  const state = netServers.get(self);
  if (state === undefined) {
    throw new TypeError('Cannot read private member from an object whose class did not declare it');
  }
  return state;
}

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_IP_ADDRESS,
  ERR_MISSING_ARGS,
  ERR_SERVER_ALREADY_LISTEN,
  ERR_SERVER_NOT_RUNNING,
  ERR_SOCKET_BAD_PORT,
} = codes;

let autoSelectFamilyDefault = true;
let autoSelectFamilyAttemptTimeoutDefault = 250;

function getDefaultAutoSelectFamily(): boolean {
  return autoSelectFamilyDefault;
}

function setDefaultAutoSelectFamily(val: boolean): void {
  validateBoolean(val, 'val');
  autoSelectFamilyDefault = val;
}

function getDefaultAutoSelectFamilyAttemptTimeout(): number {
  return autoSelectFamilyAttemptTimeoutDefault;
}

function setDefaultAutoSelectFamilyAttemptTimeout(val: number): void {
  validateInt32(val, 'val', 1);
  autoSelectFamilyAttemptTimeoutDefault = val < 10 ? 10 : val;
}

function makeNetError(
  errno: number,
  syscall: string,
  address?: string,
  port?: number,
): Error {
  const info = uvErrmapGet(errno);
  const code = info ? info[0] : 'UNKNOWN';
  const desc = info ? info[1] : 'unknown error';
  const target = address
    ? port !== undefined
      ? ` ${address}:${port}`
      : ` ${address}`
    : '';
  const err = new Error(`${syscall} ${code}${target}`) as Error & {
    errno?: number;
    code?: string;
    syscall?: string;
    address?: string;
    port?: number;
    description?: string;
  };
  err.errno = errno;
  err.code = code;
  err.syscall = syscall;
  if (address !== undefined) err.address = address;
  if (port !== undefined) err.port = port;
  err.description = desc;
  return err;
}

export interface AddressInfo {
  address: string;
  family: string;
  port: number;
}

function socketBuffer(chunk: unknown, encoding: string): Buffer {
  return Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk), encoding);
}

export interface SocketOptions {
  allowHalfOpen?: boolean;
  readable?: boolean;
  writable?: boolean;
  signal?: AbortSignal;
  highWaterMark?: number;
  readableHighWaterMark?: number;
  writableHighWaterMark?: number;
  noDelay?: boolean;
  keepAlive?: boolean;
  keepAliveInitialDelay?: number;
}

export interface ConnectOptions extends SocketOptions {
  port?: number;
  host?: string;
  path?: string;
  localAddress?: string;
  localPort?: number;
  family?: number;
  timeout?: number;
  autoSelectFamily?: boolean;
  autoSelectFamilyAttemptTimeout?: number;
}

type NormalizedArgs = [ConnectOptions, (() => void) | null] & { [kNormalizedArgsSymbol]?: true };

function _normalizeArgs(args: unknown[]): NormalizedArgs {
  let arr: NormalizedArgs;
  if (args.length === 0) {
    arr = [{}, null];
    arr[kNormalizedArgsSymbol] = true;
    return arr;
  }

  const arg0 = args[0];
  let options: ConnectOptions = {};
  if (typeof arg0 === 'object' && arg0 !== null) {
    options = arg0 as ConnectOptions;
  } else if (isPipeName(arg0)) {
    options.path = arg0;
  } else {
    options.port = arg0 as number;
    if (args.length > 1 && typeof args[1] === 'string') {
      options.host = args[1];
    }
  }

  const cb = args[args.length - 1];
  if (typeof cb !== 'function') {
    arr = [options, null];
  } else {
    arr = [options, cb as () => void];
  }
  arr[kNormalizedArgsSymbol] = true;
  return arr;
}

class Socket extends Duplex {
  connecting = false;
  pending = true;
  bytesRead = 0;
  #bytesDispatched = 0;
  get bytesWritten(): number | undefined {
    // Node's getter is read off the prototype (`Socket.prototype.bytesWritten`)
    // before any instance exists. A private field then throws; Node returns undefined.
    try {
      return this.#bytesDispatched + this.writableLength;
    } catch {
      return undefined;
    }
  }
  localAddress: string | undefined = undefined;
  localPort: number | undefined = undefined;
  localFamily: string | undefined = undefined;
  remoteAddress: string | undefined = undefined;
  remoteFamily: string | undefined = undefined;
  remotePort: number | undefined = undefined;
  timeout: number | undefined = undefined;
  server: Server | null = null;
  _server: Server | null = null;
  _handle: TCP | { reading?: boolean; hasPendingRead?: () => boolean; owner?: object } | null = null;
  // Set by the HTTP client while this socket carries a request.
  _httpMessage: object | null = null;
  allowHalfOpen: boolean;
  [kSetNoDelay]?: boolean;
  [kSetKeepAlive]?: boolean;
  [kSetKeepAliveInitialDelay]?: number;
  [kSetKeepAliveInterval]?: number;
  [kSetKeepAliveCount]?: number;
  [asyncIdSymbol]: number;
  // Promise reactions restore the context from when the read started. A reused
  // keep-alive socket must deliver later reads in the context of the new request.
  #asyncContext: unknown = undefined;

  #handleId = 0;
  #reading = false;
  #eof = false;
  #closed = false;
  #closing = false;
  #destroyFinish: (() => void) | null = null;
  #hadError = false;
  #timeoutTimer: ReturnType<typeof setTimeout> | undefined;
  #timeoutMs = 0;
  #pendingWrites: Array<{
    data: Uint8Array;
    callback: (err?: Error | null) => void;
  }> = [];
  #pendingEnd: ((err?: Error | null) => void) | null = null;
  #abortListener: { [Symbol.dispose](): void } | undefined;
  #keep = new KeepAlive();

  constructor(options?: SocketOptions) {
    const opts = options ?? {};
    super({
      allowHalfOpen: Boolean(opts.allowHalfOpen),
      autoDestroy: true,
      // The socket emits `close` itself, with whether there was an error.
      emitClose: false,
      highWaterMark: opts.highWaterMark,
      readableHighWaterMark: opts.readableHighWaterMark,
      writableHighWaterMark: opts.writableHighWaterMark,
    });
    this.allowHalfOpen = Boolean(opts.allowHalfOpen);
    this[asyncIdSymbol] = -1;
    if (opts.noDelay !== undefined) {
      this[kSetNoDelay] = Boolean(opts.noDelay);
    }
    this[kSetKeepAlive] = Boolean(opts.keepAlive);
    let keepAliveDelay = opts.keepAliveInitialDelay ?? 0;
    if (keepAliveDelay < 0) keepAliveDelay = 0;
    this[kSetKeepAliveInitialDelay] = MathTrunc(keepAliveDelay / 1000);

    if (opts.signal !== undefined) {
      validateAbortSignal(opts.signal, 'options.signal');
      const sig = opts.signal;
      if (sig.aborted) {
        // After the subclass constructor finishes. Destroying here, inside `super()`,
        // runs a subclass `_destroy` before its private fields exist.
        process.nextTick(() => {
          this.destroy(new AbortError(undefined, { cause: sig.reason }));
        });
      } else {
        this.#abortListener = addAbortListener(sig, () => {
          this.destroy(new AbortError(undefined, { cause: sig.reason }));
        });
      }
    }

    this.on('end', () => {
      if (!this.allowHalfOpen && !this.writableEnded) {
        this.end();
      } else if (this.writableFinished && !this.destroyed) {
        process.nextTick(() => {
          if (!this.destroyed) this.destroy();
        });
      }
    });
    this.on('finish', () => {
      if (this.#eof && !this.destroyed) {
        process.nextTick(() => {
          if (!this.destroyed) this.destroy();
        });
      }
    });
  }

  get readyState(): 'opening' | 'open' | 'readOnly' | 'writeOnly' | 'closed' {
    if (this.connecting) return 'opening';
    if (this.readable && this.writable) return 'open';
    if (this.readable && !this.writable) return 'readOnly';
    if (!this.readable && this.writable) return 'writeOnly';
    return 'closed';
  }

  get bufferSize(): number {
    return this.writableLength;
  }

  _attachHandle(
    handleId: number,
    localAddress: string,
    localFamily: string,
    localPort: number,
    remoteAddress: string,
    remoteFamily: string,
    remotePort: number,
  ): void {
    this.#handleId = handleId;
    this._handle = {
      reading: false,
      owner: this,
      hasPendingRead: (): boolean => this.#handleId !== 0 && hostHasPendingRead(this.#handleId),
    };
    this.connecting = false;
    this.pending = false;
    this[asyncIdSymbol] = newAsyncId();
    this.#asyncContext = getAsyncContext();
    if (localAddress) {
      this.localAddress = localAddress;
      this.localFamily = localFamily;
      this.localPort = localPort;
    }
    if (remoteAddress) {
      this.remoteAddress = remoteAddress;
      this.remoteFamily = remoteFamily;
      this.remotePort = remotePort;
    }
    this.#flushPendingWrites();
  }

  _detachHandle(): number {
    const id = this.#handleId;
    this.#handleId = 0;
    this.#reading = false;
    this._handle = null;
    this.connecting = false;
    this[asyncIdSymbol] = -1;
    return id;
  }

  resetAsyncId(): void {
    this[asyncIdSymbol] = -1;
    this.#asyncContext = undefined;
  }

  assignAsyncId(): void {
    this[asyncIdSymbol] = newAsyncId();
    this.#asyncContext = getAsyncContext();
  }

  #inAsyncContext(fn: () => void): void {
    const prev = setAsyncContext(this.#asyncContext);
    try {
      fn();
    } finally {
      setAsyncContext(prev);
    }
  }

  #flushPendingWrites(): void {
    if (this.#handleId === 0) return;
    const writes = this.#pendingWrites;
    this.#pendingWrites = [];
    for (let i = 0; i < writes.length; i++) {
      const { data, callback } = writes[i];
      this.#doWrite(data, callback);
    }
    if (this.#pendingEnd !== null) {
      const cb = this.#pendingEnd;
      this.#pendingEnd = null;
      this.#doShutdown(cb);
    }
  }

  #doWrite(data: Uint8Array, callback: (err?: Error | null) => void): void {
    const id = this.#handleId;
    if (id === 0) {
      callback(makeNetError(-9, 'write'));
      return;
    }
    // As libuv, try the kernel first. When it takes everything, the write completes
    // now, so the next one goes out in this tick too and a `destroy()` right after
    // the writes does not drop them.
    const written = hostTryWriteSocket(id, data);
    if (written < 0) {
      callback(makeNetError(written, 'write'));
      return;
    }
    if (written === data.byteLength) {
      this.#bytesDispatched += written;
      this.#resetTimeout();
      callback(null);
      return;
    }
    const rest = written === 0 ? data : data.subarray(written);
    hostWriteSocket(id, rest).then(
      (errno) => {
        if (errno !== 0) {
          const err = makeNetError(errno, 'write');
          callback(err);
        } else {
          this.#bytesDispatched += data.byteLength;
          this.#resetTimeout();
          callback(null);
        }
      },
      (err: unknown) => callback(err as Error),
    );
  }

  #doShutdown(callback: (err?: Error | null) => void): void {
    const id = this.#handleId;
    if (id === 0) {
      callback(null);
      return;
    }
    hostShutdownSocket(id).then(
      () => {
        callback(null);
        if (this.#eof || !this.readable) {
          this.#closeHandle(false);
        }
      },
      () => callback(null),
    );
  }

  #resetTimeout(): void {
    if (this.#timeoutTimer !== undefined) {
      clearTimeout(this.#timeoutTimer);
      this.#timeoutTimer = undefined;
    }
    if (this.#timeoutMs > 0 && !this.#closed) {
      this.#timeoutTimer = setTimeout(() => {
        this.#timeoutTimer = undefined;
        this.emit('timeout');
      }, this.#timeoutMs);
      this.#timeoutTimer.unref();
    }
  }

  /** Put bytes in the kernel before returning. HTTP/2 uses this so a later
   * frame is not still queued when a timer destroys the peer. */
  writeSync(data: Uint8Array): void {
    const id = this.#handleId;
    if (id === 0 || this.#closed) return;
    const errno = hostWriteSocketSync(id, data);
    if (errno !== 0) {
      this.destroy(makeNetError(errno, 'write'));
      return;
    }
    this.#bytesDispatched += data.byteLength;
    this.#resetTimeout();
  }

  #closeHandle(hadError: boolean): void {
    if (this.#closed) return;
    this.#closed = true;
    this.#hadError = this.#hadError || hadError;
    if (this.#timeoutTimer !== undefined) {
      clearTimeout(this.#timeoutTimer);
      this.#timeoutTimer = undefined;
    }
    this.#abortListener?.[Symbol.dispose]();
    this.#abortListener = undefined;
    if (this.#handleId !== 0) {
      const id = this.#handleId;
      this.#handleId = 0;
      this._handle = null;
      hostCloseSocket(id);
    } else {
      this._handle = null;
    }
    if (this.server) {
      this.server._removeConnection(this);
    }
  }

  _read(): void {
    if (this.#reading || this.#eof || this.#closed || this.#handleId === 0) {
      return;
    }
    this.#reading = true;
    const id = this.#handleId;
    const pump = (): void => {
      if (this.#closed || this.#eof || this.#handleId !== id) {
        this.#reading = false;
        return;
      }
      this.#keep.track(hostReadSocket(id)).then(
        ([errno, bytes]) => {
          this.#inAsyncContext(() => {
            this.#reading = false;
            if (this.#closed) {
              this.#finishDestroy();
              return;
            }
            try {
              if (this.#closing) {
                // Destroy waited for this read. Deliver bytes that arrived first.
                if (errno === 0 && bytes.length > 0) {
                  this.bytesRead += bytes.byteLength;
                  this.push(Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength));
                }
                this.#finishDestroy();
                return;
              }
              if (errno !== 0) {
                this.#eof = true;
                this.destroy(makeNetError(errno, 'read'));
                return;
              }
              if (bytes.length === 0) {
                this.#eof = true;
                this.push(null);
                if (this.readableLength === 0) {
                  this.read(0);
                }
                return;
              }
              this.bytesRead += bytes.byteLength;
              this.#resetTimeout();
              if (this.push(Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength))) {
                this.#reading = true;
                pump();
              }
            } catch (err) {
              process.nextTick(() => {
                throw err;
              });
            }
          });
        },
        (err: unknown) => {
          this.#inAsyncContext(() => {
            this.#reading = false;
            if (this.#closing) {
              this.#finishDestroy();
              return;
            }
            this.#eof = true;
            try {
              this.destroy(err as Error);
            } catch (e) {
              process.nextTick(() => {
                throw e;
              });
            }
          });
        },
      );
    };
    pump();
  }

  _writev = (chunks: WritevChunks, callback: WriteCallback): void => {
    // Flush queued writes together so a peer can respond and close without
    // waiting for a host round trip per chunk.
    const buffers = chunks.map(({ chunk, encoding }) => socketBuffer(chunk, encoding));
    this._write(Buffer.concat(buffers), 'buffer', callback);
  };

  _write(chunk: unknown, encoding: string, callback: WriteCallback): void {
    const data = socketBuffer(chunk, encoding);
    if (this.connecting) {
      this.#pendingWrites.push({ data, callback });
      return;
    }
    this.#doWrite(data, callback);
  }

  _final(callback: (err?: Error | null) => void): void {
    if (this.connecting) {
      this.#pendingEnd = callback;
      return;
    }
    this.#doShutdown(callback);
  }

  _destroy(err: Error | null, callback: (err?: Error | null) => void): void {
    // A blocked read or connect must not keep the process alive after destroy.
    this.#keep.unref();
    const finish = (): void => {
      const hadHandle = this.#closed || this._handle != null;
      this.#closeHandle(err !== null);
      const writes = this.#pendingWrites;
      this.#pendingWrites = [];
      for (let i = 0; i < writes.length; i++) {
        writes[i].callback(err);
      }
      if (this.#pendingEnd) {
        const cb = this.#pendingEnd;
        this.#pendingEnd = null;
        cb(err);
      }
      callback(err);
      this._emitCloseSoon(hadHandle, err !== null);
    };
    // A read that already took bytes from the kernel must deliver them before
    // the handle closes, or the peer's last response disappears.
    if (this.#reading && this.#handleId !== 0 && !this.#closed) {
      this.#closing = true;
      this.#destroyFinish = finish;
      hostCancelSocketRead(this.#handleId);
      return;
    }
    finish();
  }

  /** Emits `close` after `error`, saying whether there was one if the socket had a handle. */
  _emitCloseSoon(hadHandle: boolean, hadError: boolean): void {
    process.nextTick(() => {
      if (hadHandle) this.emit('close', hadError);
      else this.emit('close');
    });
  }

  #finishDestroy(): void {
    const finish = this.#destroyFinish;
    this.#destroyFinish = null;
    if (finish !== null) finish();
  }

  connect(...args: unknown[]): this {
    let normalized: NormalizedArgs;
    if (ArrayIsArray(args[0]) && (args[0] as NormalizedArgs)[kNormalizedArgsSymbol]) {
      normalized = args[0] as NormalizedArgs;
    } else {
      normalized = _normalizeArgs(args);
    }
    const options = normalized[0];
    const cb = normalized[1];

    const optRecord = options as Record<string, unknown>;
    if (optRecord.objectMode !== undefined) {
      throw new ERR_INVALID_ARG_VALUE('options.objectMode', optRecord.objectMode, 'is not supported');
    }
    if (optRecord.readableObjectMode !== undefined) {
      throw new ERR_INVALID_ARG_VALUE('options.readableObjectMode', optRecord.readableObjectMode, 'is not supported');
    }
    if (optRecord.writableObjectMode !== undefined) {
      throw new ERR_INVALID_ARG_VALUE('options.writableObjectMode', optRecord.writableObjectMode, 'is not supported');
    }

    if (cb !== null) {
      this.once('connect', cb);
    }

    if (options.timeout !== undefined) {
      this.setTimeout(options.timeout);
    }

    const pipe = Boolean(options.path);
    if (!pipe && options.port === undefined) {
      throw new ERR_MISSING_ARGS(['options', 'port', 'path']);
    }

    if (!pipe) {
      const port = options.port;
      if (typeof port !== 'number' && typeof port !== 'string') {
        throw new ERR_INVALID_ARG_TYPE('options.port', ['number', 'string'], port);
      }
      if (!isLegalPort(port)) {
        throw new ERR_SOCKET_BAD_PORT('Port', port, false);
      }
      const portNum = Number(port);
      if (portNum === 0) {
        throw new ERR_SOCKET_BAD_PORT('Port', port, false);
      }
      const host = options.host ?? 'localhost';
      if (typeof host !== 'string') {
        throw new ERR_INVALID_ARG_TYPE('options.host', 'string', host);
      }
      if (host.includes('\0')) {
        throw new ERR_INVALID_ARG_VALUE('options.host', host, 'must be a string without null bytes');
      }
      this.connecting = true;
      if (!(this._handle instanceof TCP)) this._handle = new TCP(0);
      this._handle.owner = this;
      this.#keep.track(hostConnectTcp(host, portNum)).then(
        ([errno, id, la, lf, lp, pa, pf, pp]) => {
          if (this.#closed || this.destroyed) {
            if (id !== 0) hostCloseSocket(id);
            return;
          }
          if (errno !== 0) {
            this.connecting = false;
            this.destroy(makeNetError(errno, 'connect', host, portNum));
            return;
          }
          try {
            const tcp = this._handle instanceof TCP ? this._handle : new TCP(0);
            tcp.owner = this;
            this._attachHandle(id, la, lf, lp, pa, pf, pp);
            if (options.noDelay) this[kSetNoDelay] = true;
            tcp.attachConnected(id);
            this._handle = tcp;
            if (this[kSetNoDelay]) tcp.setNoDelay(true);
            if (this[kSetKeepAlive] && typeof tcp.setKeepAlive === 'function') {
              tcp.setKeepAlive(
                true,
                this[kSetKeepAliveInitialDelay] ?? 0,
                this[kSetKeepAliveInterval],
                this[kSetKeepAliveCount],
              );
            }
            this.emit('connect');
            this.emit('ready');
            this._read();
          } catch (err) {
            process.nextTick(() => {
              throw err;
            });
          }
        },
        (err: unknown) => {
          this.connecting = false;
          this.destroy(err as Error);
        },
      );
    } else {
      const path = options.path!;
      validateString(path, 'options.path');
      this.connecting = true;
      this.#keep.track(hostConnectUnix(path)).then(
        ([errno, id, la, lf, lp, pa, pf, pp]) => {
          if (this.#closed || this.destroyed) {
            if (id !== 0) hostCloseSocket(id);
            return;
          }
          if (errno !== 0) {
            this.connecting = false;
            this.destroy(makeNetError(errno, 'connect', path));
            return;
          }
          try {
            this._attachHandle(id, la, lf, lp, pa, pf, pp);
            this.emit('connect');
            this.emit('ready');
            this._read();
          } catch (err) {
            process.nextTick(() => {
              throw err;
            });
          }
        },
        (err: unknown) => {
          this.connecting = false;
          this.destroy(err as Error);
        },
      );
    }

    return this;
  }

  address(): AddressInfo | Record<string, never> {
    if (!this.localAddress) return {};
    return {
      address: this.localAddress,
      family: this.localFamily ?? 'IPv4',
      port: this.localPort ?? 0,
    };
  }

  setTimeout(msecs: number, callback?: () => void): this {
    validateNumber(msecs, 'msecs');
    if (msecs === 0) {
      this.#timeoutMs = 0;
      this.timeout = undefined;
      if (this.#timeoutTimer !== undefined) {
        clearTimeout(this.#timeoutTimer);
        this.#timeoutTimer = undefined;
      }
      if (callback) {
        this.removeListener('timeout', callback);
      }
    } else {
      this.#timeoutMs = msecs;
      this.timeout = msecs;
      if (callback) {
        this.once('timeout', callback);
      }
      this.#resetTimeout();
    }
    return this;
  }

  /** The connected id is a `TCP`, so `setNoDelay` and `setKeepAlive` go through that handle. */
  _bindTcp(id: number): void {
    const tcp = this._handle instanceof TCP ? this._handle : new TCP(0);
    tcp.owner = this;
    tcp.attachConnected(id);
    this._handle = tcp;
    if (this[kSetNoDelay]) tcp.setNoDelay(true);
    if (this[kSetKeepAlive] && typeof tcp.setKeepAlive === 'function') {
      tcp.setKeepAlive(
        true,
        this[kSetKeepAliveInitialDelay] ?? 0,
        this[kSetKeepAliveInterval],
        this[kSetKeepAliveCount],
      );
    }
  }

  setNoDelay(enable = true): this {
    const on = Boolean(enable);
    const handle = this._handle;
    if (!(handle instanceof TCP)) {
      this[kSetNoDelay] = on;
      return this;
    }
    if (on !== this[kSetNoDelay]) {
      this[kSetNoDelay] = on;
      handle.setNoDelay(on);
    }
    return this;
  }

  setKeepAlive(
    enable?: boolean | { enable?: boolean; initialDelay?: number; interval?: number; count?: number },
    initialDelayMsecs?: number,
    intervalMsecs?: number,
    count?: number,
  ): this {
    let on: boolean;
    let delayMs: number | undefined;
    let intervalMs: number | undefined;
    let probes: number | undefined;
    if (enable !== null && typeof enable === 'object') {
      on = Boolean(enable.enable);
      delayMs = enable.initialDelay;
      intervalMs = enable.interval;
      probes = enable.count;
    } else {
      on = Boolean(enable);
      delayMs = initialDelayMsecs;
      intervalMs = intervalMsecs;
      probes = count;
    }
    const initialDelay = delayMs === undefined ? 0 : MathTrunc(delayMs / 1000);
    const interval = intervalMs === undefined ? undefined : MathTrunc(intervalMs / 1000);
    const handle = this._handle;
    if (!(handle instanceof TCP) || typeof handle.setKeepAlive !== 'function') {
      this[kSetKeepAlive] = on;
      this[kSetKeepAliveInitialDelay] = initialDelay;
      this[kSetKeepAliveInterval] = interval;
      this[kSetKeepAliveCount] = probes;
      return this;
    }
    if (
      on !== this[kSetKeepAlive] ||
      (on && (
        this[kSetKeepAliveInitialDelay] !== initialDelay ||
        this[kSetKeepAliveInterval] !== interval ||
        this[kSetKeepAliveCount] !== probes
      ))
    ) {
      this[kSetKeepAlive] = on;
      this[kSetKeepAliveInitialDelay] = initialDelay;
      this[kSetKeepAliveInterval] = interval;
      this[kSetKeepAliveCount] = probes;
      handle.setKeepAlive(on, initialDelay, interval, probes);
    }
    return this;
  }

  ref(): this {
    this.#keep.ref();
    return this;
  }

  unref(): this {
    this.#keep.unref();
    return this;
  }

  resetAndDestroy(): this {
    return this.destroy();
  }

  destroySoon(): void {
    if (this.writable) {
      this.end();
    }
    if (this.writableFinished) {
      this.destroy();
    } else {
      this.once('finish', () => {
        this.destroy();
      });
    }
  }

  _unrefTimer(): void {
    this.#resetTimeout();
  }

  [SymbolDispose](): void {
    this.destroy();
  }
}

export interface ServerOptions {
  allowHalfOpen?: boolean;
  pauseOnConnect?: boolean;
  noDelay?: boolean;
  keepAlive?: boolean;
  keepAliveInitialDelay?: number;
  highWaterMark?: number;
}

export interface ListenOptions {
  port?: number;
  host?: string;
  path?: string;
  backlog?: number;
  exclusive?: boolean;
  readableAll?: boolean;
  writableAll?: boolean;
  ipv6Only?: boolean;
  signal?: AbortSignal;
}

/** `listen(handle)`, `listen({ handle })`, `listen({ _handle })`, or `listen({ fd })`. */
interface ListenHandleRecord {
  handle?: unknown;
  _handle?: unknown;
  fd?: unknown;
  port?: unknown;
  path?: unknown;
  signal?: AbortSignal;
}

class Server extends EventEmitter {
  listening = false;
  maxConnections: number | undefined = undefined;
  allowHalfOpen = false;
  pauseOnConnect = false;
  noDelay = false;
  highWaterMark: number | undefined;

  constructor(options?: ServerOptions | ((socket: Socket) => void), connectionListener?: (socket: Socket) => void) {
    super();
    initNetServer(this, options, connectionListener);
  }

  listen(...args: unknown[]): this {
    if (this.listening) {
      throw new ERR_SERVER_ALREADY_LISTEN();
    }

    let options: ListenOptions = {};
    let cb: (() => void) | undefined;
    let adopted: TCP | Pipe | undefined;
    let adoptedFd: number | undefined;

    if (args.length > 0 && typeof args[args.length - 1] === 'function') {
      cb = args[args.length - 1] as () => void;
      args = args.slice(0, -1);
    }

    if (args.length === 0) {
      options = { port: 0 };
    } else if (args[0] instanceof TCP || args[0] instanceof Pipe) {
      adopted = args[0];
    } else if (typeof args[0] === 'object' && args[0] !== null) {
      const record = args[0] as ListenHandleRecord;
      const raw = record.handle !== undefined ? record.handle : record._handle;
      if (raw instanceof TCP || raw instanceof Pipe) {
        adopted = raw;
        if (record.signal !== undefined) options = { signal: record.signal };
      } else if (
        typeof record.fd === 'number' &&
        record.port === undefined &&
        record.path === undefined
      ) {
        adoptedFd = record.fd;
        if (record.signal !== undefined) options = { signal: record.signal };
      } else {
        options = args[0] as ListenOptions;
      }
    } else if (isPipeName(args[0])) {
      options = { path: args[0] };
    } else {
      options = { port: args[0] === undefined ? 0 : Number(args[0]) };
      if (typeof args[1] === 'string') {
        options.host = args[1];
      }
    }

    if (cb !== undefined) {
      this.once('listening', cb);
    }

    if (options.signal !== undefined) {
      validateAbortSignal(options.signal, 'options.signal');
      const sig = options.signal;
      if (sig.aborted) {
        process.nextTick(() => this.emit('error', new AbortError(undefined, { cause: sig.reason })));
        return this;
      }
      netServerState(this).abortListener = addAbortListener(sig, () => {
        this.close();
      });
    }

    netServerState(this).closing = false;

    if (adopted !== undefined) {
      const id = adopted.listenerId();
      if (id === 0) {
        process.nextTick(() => {
          this.emit('error', new Error('listen EINVAL: invalid argument'));
        });
        return this;
      }
      listenExistingNet(this, id, adopted.localAddress());
      return this;
    }
    if (adoptedFd !== undefined) {
      const id = idFromFd(adoptedFd);
      if (id === 0 || !hostHasListener(id)) {
        process.nextTick(() => {
          this.emit('error', new Error('listen EINVAL: invalid argument'));
        });
        return this;
      }
      listenExistingNet(this, id, null);
      return this;
    }

    if (options.path) {
      const path = options.path;
      const [errno, id] = hostListenUnix(path);
      if (errno !== 0) {
        process.nextTick(() => {
          this.emit('error', makeNetError(errno, 'listen', path));
        });
        return this;
      }
      const state = netServerState(this);
      state.listenerId = id;
      state.address = path;
      this.listening = true;
      process.nextTick(() => {
        if (this.listening) {
          this.emit('listening');
        }
      });
      acceptLoopNet(this, id);
    } else {
      const port = options.port ?? 0;
      validatePort(port, 'port', true);
      const host = options.host ?? '';
      const [errno, id, address, family, boundPort] = hostListenTcp(host, Number(port));
      if (errno !== 0) {
        process.nextTick(() => {
          this.emit('error', makeNetError(errno, 'listen', host || '0.0.0.0', Number(port)));
        });
        return this;
      }
      const state = netServerState(this);
      state.listenerId = id;
      state.address = { address, family, port: boundPort };
      this.listening = true;
      process.nextTick(() => {
        if (this.listening) {
          this.emit('listening');
          if (told.__VELA_CLUSTER_WORKER_ID && typeof process.send === 'function') {
            process.send({
              __vela_cluster_internal: 'listening',
              address: { address, family, port: boundPort, addressType: family === 'IPv6' ? 6 : 4 },
            });
          }
        }
      });
      acceptLoopNet(this, id);
    }

    return this;
  }

  _removeConnection(socket: Socket): void {
    netServerState(this).connections.delete(socket);
    maybeEmitCloseNet(this);
  }

  address(): AddressInfo | string | null {
    return netServerState(this).address;
  }

  getConnections(cb: (err: Error | null, count: number) => void): this {
    validateFunction(cb, 'cb');
    process.nextTick(() => {
      cb(null, netServerState(this).connections.size);
    });
    return this;
  }

  close(cb?: (err?: Error) => void): this {
    if (typeof cb === 'function') {
      if (!this.listening) {
        const err = new ERR_SERVER_NOT_RUNNING();
        process.nextTick(() => cb(err));
        return this;
      }
      this.once('close', () => cb());
    }
    if (!this.listening) {
      return this;
    }
    this.listening = false;
    const state = netServerState(this);
    state.closing = true;
    const id = state.listenerId;
    state.listenerId = 0;
    if (id !== 0) {
      hostCloseListener(id);
    }
    maybeEmitCloseNet(this);
    return this;
  }

  ref(): this {
    netServerState(this).keep.ref();
    return this;
  }

  unref(): this {
    netServerState(this).keep.unref();
    return this;
  }

  [SymbolAsyncDispose](): Promise<void> {
    return new Promise<void>((resolve, reject) => {
      if (!this.listening) {
        resolve();
        return;
      }
      this.close((err) => {
        if (err) reject(err);
        else resolve();
      });
    });
  }
}

function listenExistingNet(self: Server, id: number, address: AddressInfo | string | null): void {
  const state = netServerState(self);
  state.listenerId = id;
  state.address = address;
  self.listening = true;
  process.nextTick(() => {
    if (self.listening) {
      self.emit('listening');
    }
  });
  acceptLoopNet(self, id);
}

function acceptLoopNet(self: Server, id: number): void {
  const next = (): void => {
    const state = netServerState(self);
    if (!self.listening || state.closing || state.listenerId !== id) {
      return;
    }
    state.keep.track(hostAccept(id)).then(
      ([errno, socketId, la, lf, lp, pa, pf, pp]) => {
        const current = netServerState(self);
        if (!self.listening || current.closing || current.listenerId !== id) {
          if (socketId !== 0) hostCloseSocket(socketId);
          return;
        }
        if (errno !== 0) {
          self.emit('error', makeNetError(errno, 'accept'));
          return;
        }
        if (socketId === 0) {
          return;
        }
        if (self.maxConnections !== undefined && current.connections.size >= self.maxConnections) {
          hostCloseSocket(socketId);
          self.emit('drop', {
            localAddress: la,
            localPort: lp,
            localFamily: lf,
            remoteAddress: pa,
            remotePort: pp,
            remoteFamily: pf,
          });
          next();
          return;
        }
        const socket = new Socket({
          allowHalfOpen: self.allowHalfOpen,
          highWaterMark: self.highWaterMark,
          noDelay: self.noDelay,
        });
        socket.server = self;
        socket._server = self;
        socket._attachHandle(socketId, la, lf, lp, pa, pf, pp);
        socket._bindTcp(socketId);
        try {
          current.connections.add(socket);
          self.emit('connection', socket);
          if (!self.pauseOnConnect) {
            socket._read();
          }
        } catch (err) {
          process.nextTick(() => {
            throw err;
          });
        }
        next();
      },
      (err: unknown) => {
        if (self.listening && !netServerState(self).closing) {
          self.emit('error', err);
        }
      },
    );
  };
  next();
}

function maybeEmitCloseNet(self: Server): void {
  const state = netServerState(self);
  if (state.closing && !self.listening && state.connections.size === 0) {
    state.closing = false;
    state.address = null;
    state.abortListener?.[Symbol.dispose]();
    state.abortListener = undefined;
    process.nextTick(() => {
      self.emit('close');
    });
  }
}

function createServer(
  options?: ServerOptions | ((socket: Socket) => void),
  connectionListener?: (socket: Socket) => void,
): Server {
  return new Server(options, connectionListener);
}

function connect(...args: unknown[]): Socket {
  const normalized = _normalizeArgs(args);
  const options = normalized[0];
  const socket = new Socket(options);
  if (options.timeout) {
    socket.setTimeout(options.timeout);
  }
  return socket.connect(normalized);
}

class SocketAddress {
  address: string;
  family: 'ipv4' | 'ipv6';
  flowlabel: number;
  port: number;

  constructor(options?: { address?: string; family?: string; flowlabel?: number; port?: number }) {
    const opts = options ?? {};
    validateObject(opts, 'options');
    const family = (opts.family ?? 'ipv4').toLowerCase();
    if (family !== 'ipv4' && family !== 'ipv6') {
      throw new ERR_INVALID_ARG_VALUE('options.family', opts.family);
    }
    const address = opts.address ?? (family === 'ipv6' ? '::' : '127.0.0.1');
    validateString(address, 'options.address');
    const ipVer = isIP(address);
    if ((family === 'ipv4' && ipVer !== 4) || (family === 'ipv6' && ipVer !== 6)) {
      throw new ERR_INVALID_IP_ADDRESS(address);
    }
    const port = opts.port ?? 0;
    validatePort(port, 'options.port', true);
    const flowlabel = opts.flowlabel ?? 0;
    validateInt32(flowlabel, 'options.flowlabel', 0, 0xFFFFF);

    this.address = address;
    this.family = family;
    this.port = Number(port);
    this.flowlabel = flowlabel;
  }
}

function initNetServer(
  self: Server,
  options?: ServerOptions | ((socket: Socket) => void),
  connectionListener?: (socket: Socket) => void,
): void {
  let opts: ServerOptions = {};
  let listener = connectionListener;
  if (typeof options === 'function') {
    listener = options;
  } else if (options != null && typeof options === 'object') {
    opts = options;
  }
  self.allowHalfOpen = Boolean(opts.allowHalfOpen);
  self.pauseOnConnect = Boolean(opts.pauseOnConnect);
  self.noDelay = Boolean(opts.noDelay);
  self.highWaterMark = opts.highWaterMark;
  self.listening = false;
  self.maxConnections = undefined;
  netServers.set(self, {
    listenerId: 0,
    address: null,
    connections: new SafeSet(),
    closing: false,
    abortListener: undefined,
    keep: new KeepAlive(),
  });
  if (typeof listener === 'function') {
    self.on('connection', listener);
  }
}

function CallableServer(
  this: unknown,
  options?: ServerOptions | ((socket: Socket) => void),
  connectionListener?: (socket: Socket) => void,
): Server {
  // Node: `if (!(this instanceof Server)) return new Server(...)`.
  if (!(this instanceof CallableServer)) {
    return new Server(options, connectionListener);
  }
  EventEmitter.init.call(this, undefined);
  initNetServer(this, options, connectionListener);
  return this;
}
CallableServer.prototype = Server.prototype;

function CallableSocket(this: unknown, options?: SocketOptions): Socket {
  if (new.target) {
    return ReflectConstruct(Socket, [options], new.target) as Socket;
  }
  return new Socket(options);
}
CallableSocket.prototype = Socket.prototype;

const net = {
  _createServerHandle: () => { throw new Error('not implemented'); },
  _normalizeArgs,
  BlockList,
  connect,
  createConnection: connect,
  createServer,
  isIP,
  isIPv4,
  isIPv6,
  Server: CallableServer,
  Socket: CallableSocket,
  SocketAddress,
  Stream: CallableSocket,
  getDefaultAutoSelectFamily,
  setDefaultAutoSelectFamily,
  getDefaultAutoSelectFamilyAttemptTimeout,
  setDefaultAutoSelectFamilyAttemptTimeout,
};

export default net;
export {
  net as 'module.exports',
  _normalizeArgs,
  BlockList,
  connect,
  connect as createConnection,
  createServer,
  isIP,
  isIPv4,
  isIPv6,
  CallableServer as Server,
  Server as NetServerClass,
  CallableSocket as Socket,
  Socket as NetSocketClass,
  SocketAddress,
  CallableSocket as Stream,
  getDefaultAutoSelectFamily,
  setDefaultAutoSelectFamily,
  getDefaultAutoSelectFamilyAttemptTimeout,
  setDefaultAutoSelectFamilyAttemptTimeout,
};
