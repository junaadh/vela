// Ported from Node.js v26.12.1, lib/net.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import EventEmitter from 'node:events';
import { Duplex } from 'node:stream';
import { clearTimeout, setTimeout } from 'node:timers';
import type { AbortSignal } from 'node:internal/abort_controller';
import { AbortError, codes, uvErrmapGet } from 'node:internal/errors';
import { addAbortListener } from 'node:internal/events/abort_listener';
import { BlockList } from 'node:internal/blocklist';
import {
  isIP,
  isIPv4,
  isIPv6,
  isLegalPort,
  isPipeName,
  kNormalizedArgsSymbol,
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
  closeSocket as hostCloseSocket,
  connectTcp as hostConnectTcp,
  connectUnix as hostConnectUnix,
  listenTcp as hostListenTcp,
  listenUnix as hostListenUnix,
  readSocket as hostReadSocket,
  setNoDelay as hostSetNoDelay,
  shutdownSocket as hostShutdownSocket,
  writeSocket as hostWriteSocket,
} from 'vela:node/net';

const {
  ArrayFrom,
  ArrayIsArray,
  Error,
  ReflectConstruct,
  Number,
  SafeSet,
  String,
  SymbolAsyncDispose,
  SymbolDispose,
} = primordials;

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

export interface SocketOptions {
  allowHalfOpen?: boolean;
  readable?: boolean;
  writable?: boolean;
  signal?: AbortSignal;
  highWaterMark?: number;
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
  get bytesWritten(): number {
    return this.#bytesDispatched + this.writableLength;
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
  _handle: { reading?: boolean } | null = null;
  allowHalfOpen: boolean;

  #handleId = 0;
  #reading = false;
  #eof = false;
  #closed = false;
  #hadError = false;
  #timeoutTimer: ReturnType<typeof setTimeout> | undefined;
  #timeoutMs = 0;
  #pendingWrites: Array<{
    data: number[];
    callback: (err?: Error | null) => void;
  }> = [];
  #pendingEnd: ((err?: Error | null) => void) | null = null;
  #abortListener: { [Symbol.dispose](): void } | undefined;

  constructor(options?: SocketOptions) {
    const opts = options ?? {};
    super({
      allowHalfOpen: Boolean(opts.allowHalfOpen),
      autoDestroy: true,
      highWaterMark: opts.highWaterMark,
    });
    this.allowHalfOpen = Boolean(opts.allowHalfOpen);

    if (opts.signal !== undefined) {
      validateAbortSignal(opts.signal, 'options.signal');
      const sig = opts.signal;
      if (sig.aborted) {
        this.destroy(new AbortError(undefined, { cause: sig.reason }));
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
    this._handle = { reading: false };
    this.connecting = false;
    this.pending = false;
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
    return id;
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

  #doWrite(data: number[], callback: (err?: Error | null) => void): void {
    const id = this.#handleId;
    if (id === 0) {
      callback(makeNetError(-9, 'write'));
      return;
    }
    hostWriteSocket(id, data).then(
      (errno) => {
        if (errno !== 0) {
          const err = makeNetError(errno, 'write');
          callback(err);
        } else {
          this.#bytesDispatched += data.length;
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
      hostReadSocket(id).then(
        ([errno, bytes]) => {
          this.#reading = false;
          if (this.#closed) {
            return;
          }
          try {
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
            this.bytesRead += bytes.length;
            this.#resetTimeout();
            if (this.push(Buffer.from(bytes))) {
              this.#reading = true;
              pump();
            }
          } catch (err) {
            process.nextTick(() => {
              throw err;
            });
          }
        },
        (err: unknown) => {
          this.#reading = false;
          this.#eof = true;
          try {
            this.destroy(err as Error);
          } catch (e) {
            process.nextTick(() => {
              throw e;
            });
          }
        },
      );
    };
    pump();
  }

  _write(chunk: unknown, encoding: string, callback: (err?: Error | null) => void): void {
    const buf = Buffer.isBuffer(chunk)
      ? chunk
      : Buffer.from(String(chunk), encoding);
    const data = ArrayFrom(buf);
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
      hostConnectTcp(host, portNum).then(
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
            this._attachHandle(id, la, lf, lp, pa, pf, pp);
            if (options.noDelay) {
              hostSetNoDelay(id, true);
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
      hostConnectUnix(path).then(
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

  setNoDelay(enable = true): this {
    if (this.#handleId !== 0) {
      hostSetNoDelay(this.#handleId, Boolean(enable));
    }
    return this;
  }

  setKeepAlive(_enable = false, _initialDelay = 0): this {
    return this;
  }

  ref(): this {
    return this;
  }

  unref(): this {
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

class Server extends EventEmitter {
  listening = false;
  maxConnections: number | undefined = undefined;
  allowHalfOpen: boolean;
  pauseOnConnect: boolean;
  noDelay: boolean;
  highWaterMark: number | undefined;

  #listenerId = 0;
  #address: AddressInfo | string | null = null;
  #connections: Set<Socket> = new SafeSet();
  #closing = false;
  #abortListener: { [Symbol.dispose](): void } | undefined;

  constructor(options?: ServerOptions | ((socket: Socket) => void), connectionListener?: (socket: Socket) => void) {
    super();
    let opts: ServerOptions = {};
    let listener = connectionListener;
    if (typeof options === 'function') {
      listener = options;
    } else if (options != null && typeof options === 'object') {
      opts = options;
    }
    this.allowHalfOpen = Boolean(opts.allowHalfOpen);
    this.pauseOnConnect = Boolean(opts.pauseOnConnect);
    this.noDelay = Boolean(opts.noDelay);
    this.highWaterMark = opts.highWaterMark;

    if (typeof listener === 'function') {
      this.on('connection', listener);
    }
  }

  listen(...args: unknown[]): this {
    if (this.listening) {
      throw new ERR_SERVER_ALREADY_LISTEN();
    }

    let options: ListenOptions = {};
    let cb: (() => void) | undefined;

    if (args.length > 0 && typeof args[args.length - 1] === 'function') {
      cb = args[args.length - 1] as () => void;
      args = args.slice(0, -1);
    }

    if (args.length === 0) {
      options = { port: 0 };
    } else if (typeof args[0] === 'object' && args[0] !== null) {
      options = args[0] as ListenOptions;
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
      this.#abortListener = addAbortListener(sig, () => {
        this.close();
      });
    }

    this.#closing = false;

    if (options.path) {
      const path = options.path;
      const [errno, id] = hostListenUnix(path);
      if (errno !== 0) {
        process.nextTick(() => {
          this.emit('error', makeNetError(errno, 'listen', path));
        });
        return this;
      }
      this.#listenerId = id;
      this.#address = path;
      this.listening = true;
      process.nextTick(() => {
        if (this.listening) {
          this.emit('listening');
        }
      });
      this.#acceptLoop(id);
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
      this.#listenerId = id;
      this.#address = { address, family, port: boundPort };
      this.listening = true;
      process.nextTick(() => {
        if (this.listening) {
          this.emit('listening');
          if (process.env.__VELA_CLUSTER_WORKER_ID && typeof (process as Record<string, unknown>).send === 'function') {
            (process as unknown as { send: (msg: unknown) => void }).send({
              __vela_cluster_internal: 'listening',
              address: { address, family, port: boundPort, addressType: family === 'IPv6' ? 6 : 4 },
            });
          }
        }
      });
      this.#acceptLoop(id);
    }

    return this;
  }

  #acceptLoop(id: number): void {
    const next = (): void => {
      if (!this.listening || this.#closing || this.#listenerId !== id) {
        return;
      }
      hostAccept(id).then(
        ([errno, socketId, la, lf, lp, pa, pf, pp]) => {
          if (!this.listening || this.#closing || this.#listenerId !== id) {
            if (socketId !== 0) hostCloseSocket(socketId);
            return;
          }
          if (errno !== 0) {
            this.emit('error', makeNetError(errno, 'accept'));
            return;
          }
          if (socketId === 0) {
            return;
          }
          if (this.maxConnections !== undefined && this.#connections.size >= this.maxConnections) {
            hostCloseSocket(socketId);
            this.emit('drop', {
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
            allowHalfOpen: this.allowHalfOpen,
            highWaterMark: this.highWaterMark,
            noDelay: this.noDelay,
          });
          socket.server = this;
          socket._server = this;
          socket._attachHandle(socketId, la, lf, lp, pa, pf, pp);
          if (this.noDelay) {
            hostSetNoDelay(socketId, true);
          }
          try {
            this.#connections.add(socket);
            this.emit('connection', socket);
            if (!this.pauseOnConnect) {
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
          if (this.listening && !this.#closing) {
            this.emit('error', err);
          }
        },
      );
    };
    next();
  }

  _removeConnection(socket: Socket): void {
    this.#connections.delete(socket);
    this.#maybeEmitClose();
  }

  #maybeEmitClose(): void {
    if (this.#closing && !this.listening && this.#connections.size === 0) {
      this.#closing = false;
      this.#address = null;
      this.#abortListener?.[Symbol.dispose]();
      this.#abortListener = undefined;
      process.nextTick(() => {
        this.emit('close');
      });
    }
  }

  address(): AddressInfo | string | null {
    return this.#address;
  }

  getConnections(cb: (err: Error | null, count: number) => void): this {
    validateFunction(cb, 'cb');
    process.nextTick(() => {
      cb(null, this.#connections.size);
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
    this.#closing = true;
    const id = this.#listenerId;
    this.#listenerId = 0;
    if (id !== 0) {
      hostCloseListener(id);
    }
    this.#maybeEmitClose();
    return this;
  }

  ref(): this {
    return this;
  }

  unref(): this {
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

function CallableServer(
  this: unknown,
  options?: ServerOptions | ((socket: Socket) => void),
  connectionListener?: (socket: Socket) => void,
): Server {
  if (new.target) {
    return ReflectConstruct(Server, [options, connectionListener], new.target) as Server;
  }
  return new Server(options, connectionListener);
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
  _setSimultaneousAccepts: () => {},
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
