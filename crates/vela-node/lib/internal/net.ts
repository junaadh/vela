// Ported from Node.js v26.12.1, lib/internal/net.js (MIT: see crates/vela-node/LICENSE).

import {
  kArrayBufferOffset,
  kReadBytesOrError,
  streamBaseState,
  type ShutdownWrap,
  type WriteWrap,
} from 'node:internal/stream_wrap';
import {
  accept,
  closeListener,
  closeSocket,
  connectTcp,
  listenTcp,
  listenUnix,
  readSocket,
  setNoDelay as hostSetNoDelay,
  hasPendingRead as hostHasPendingRead,
  shutdownSocket,
  writeSocketSync,
} from 'vela:node/net';

export {
  accept,
  closeListener,
  cancelSocketRead,
  closeSocket,
  connectTcp,
  connectUnix,
  hasListener,
  listenTcp,
  listenUnix,
  readSocket,
  setNoDelay,
  hasPendingRead,
  shutdownSocket,
  writeSocket,
  writeSocketSync,
  tryWriteSocket,
} from 'vela:node/net';

const {
  ArrayBuffer,
  Number,
  NumberIsInteger,
  NumberIsNaN,
  RegExpPrototypeExec,
  StringPrototypeEndsWith,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeStartsWith,
  StringPrototypeTrim,
  Uint8Array,
} = primordials;

const kSetNoDelay: unique symbol = Symbol('kSetNoDelay') as typeof kSetNoDelay;
const kSetKeepAlive: unique symbol = Symbol('kSetKeepAlive') as typeof kSetKeepAlive;
const kSetKeepAliveInitialDelay: unique symbol = Symbol('kSetKeepAliveInitialDelay') as typeof kSetKeepAliveInitialDelay;
const kSetKeepAliveInterval: unique symbol = Symbol('kSetKeepAliveInterval') as typeof kSetKeepAliveInterval;
const kSetKeepAliveCount: unique symbol = Symbol('kSetKeepAliveCount') as typeof kSetKeepAliveCount;
const kReinitializeHandle: unique symbol = Symbol('kReinitializeHandle') as typeof kReinitializeHandle;

/** Listener ids exposed as `handle.fd` sit above any OS fd, so `listen({ fd })` can tell them apart. */
const HANDLE_FD_BASE = 0x100000;
/** `uv_tcp_bind` on an already-bound handle: `UV_EINVAL`. */
const UV_EINVAL = -22;

const TCPConstants = {
  SOCKET: 0,
  SERVER: 1,
};

const PipeConstants = {
  SOCKET: 0,
  SERVER: 1,
  IPC: 2,
};

interface SockName {
  address?: string;
  port?: number;
  family?: string;
}

/** What `TCP.localAddress()` gives `Server.listen(handle)`. */
interface BoundAddress {
  address: string;
  family: string;
  port: number;
}

function idFromFd(fd: number): number {
  if (!NumberIsInteger(fd) || fd <= HANDLE_FD_BASE) return 0;
  return fd - HANDLE_FD_BASE;
}

/** Node's `TCPConnectWrap`. `oncomplete` is assigned after `connect` returns. */
class TCPConnectWrap {
  oncomplete:
    | ((status: number, client: TCP, req: TCPConnectWrap, readable: boolean, writable: boolean) => void)
    | undefined;
}

/** Node's `internalBinding('tcp_wrap').TCP`. `bind` listens; a second bind is `UV_EINVAL`. */
class TCP {
  fd = -1;
  writeQueueSize = 0;
  /** The `net.Socket` that owns this handle. `HTTPParser.consume` reads it. */
  owner: object | null = null;
  onconnection: ((status: number, client: TCP) => void) | undefined;
  onread: ((buffer: ArrayBuffer | null) => void) | undefined;
  #id = 0;
  #address = '0.0.0.0';
  #family = 'IPv4';
  #port = 0;
  #bound = false;
  /** `listener` is a bound server. `socket` is an accepted connection. */
  #role: 'none' | 'listener' | 'socket' = 'none';
  #accepting = false;
  #reading = false;
  /** Bumped by `close` so an in-flight connect or shutdown does not revive the handle. */
  #epoch = 0;

  constructor(_type: number) {}

  bind(address: string, port: number): number {
    if (this.#bound) return UV_EINVAL;
    const [errno, id, addr, family, boundPort] = listenTcp(address, port);
    if (errno !== 0) return errno;
    this.#id = id;
    this.fd = id + HANDLE_FD_BASE;
    this.#address = addr;
    this.#family = family;
    this.#port = boundPort;
    this.#bound = true;
    this.#role = 'listener';
    return 0;
  }

  bind6(address: string, port: number): number {
    return this.bind(address, port);
  }

  /** `bind` already listened. This starts accepting. */
  listen(_backlog: number): number {
    if (this.#role !== 'listener' || this.#id === 0) return UV_EINVAL;
    if (this.#accepting) return 0;
    this.#accepting = true;
    this.#acceptLoop();
    return 0;
  }

  getsockname(out: SockName): void {
    out.address = this.#address;
    out.port = this.#port;
    out.family = this.#family;
  }

  listenerId(): number {
    return this.#role === 'listener' ? this.#id : 0;
  }

  localAddress(): BoundAddress {
    return { address: this.#address, family: this.#family, port: this.#port };
  }

  readStart(): number {
    if (this.#role !== 'socket' || this.#id === 0) return UV_EINVAL;
    if (this.#reading) return 0;
    this.#reading = true;
    this.#pumpRead();
    return 0;
  }

  writeBuffer(_req: WriteWrap, data: Uint8Array): number {
    if (this.#role !== 'socket' || this.#id === 0) return UV_EINVAL;
    const errno = writeSocketSync(this.#id, data);
    if (errno !== 0) return errno;
    this.writeQueueSize = 0;
    return 0;
  }

  /** Queues the connect. `req.oncomplete` runs later: `(status, handle, req, readable, writable)`. */
  connect(req: TCPConnectWrap, address: string, port: number): number {
    if (this.#role !== 'none' || this.#id !== 0) return UV_EINVAL;
    const epoch = this.#epoch;
    connectTcp(address, port).then(
      (opened) => {
        const errno = opened[0];
        const id = opened[1];
        if (this.#epoch !== epoch) {
          if (id !== 0) closeSocket(id);
          return;
        }
        if (errno !== 0 || id === 0) {
          if (id !== 0) closeSocket(id);
          req.oncomplete?.(errno !== 0 ? errno : UV_EINVAL, this, req, false, false);
          return;
        }
        this.#adoptSocket(id);
        this.#address = opened[2];
        this.#family = opened[3];
        this.#port = opened[4];
        req.oncomplete?.(0, this, req, true, true);
      },
      () => {
        if (this.#epoch !== epoch) return;
        req.oncomplete?.(UV_EINVAL, this, req, false, false);
      },
    );
    return 0;
  }

  /** Half-close the write side. `req.oncomplete` runs later: `(status, handle, error)`. */
  shutdown(req: ShutdownWrap): number {
    if (this.#role !== 'socket' || this.#id === 0) return UV_EINVAL;
    const epoch = this.#epoch;
    const id = this.#id;
    shutdownSocket(id).then(
      (errno) => {
        if (this.#epoch !== epoch) return;
        req.oncomplete?.(errno, this, undefined);
      },
      () => {
        if (this.#epoch !== epoch) return;
        req.oncomplete?.(UV_EINVAL, this, undefined);
      },
    );
    return 0;
  }

  close(): void {
    this.#epoch++;
    if (this.#id === 0) return;
    const id = this.#id;
    const role = this.#role;
    this.#id = 0;
    this.#role = 'none';
    this.fd = -1;
    this.#reading = false;
    this.#accepting = false;
    if (role === 'socket') closeSocket(id);
    else closeListener(id);
  }

  /** A socket `net.Socket` already connected. `setNoDelay` then reaches this id. */
  attachConnected(id: number): void {
    this.#adoptSocket(id);
  }

  /** Node's `TCP.prototype.setNoDelay`. Returns a libuv errno. */
  setNoDelay(enable: boolean): number {
    if (this.#role !== 'socket' || this.#id === 0) return 0;
    return hostSetNoDelay(this.#id, enable);
  }

  /** Node's `TCP.prototype.hasPendingRead`. True when the OS buffer has unread bytes. */
  hasPendingRead(): boolean {
    if (this.#role !== 'socket' || this.#id === 0) return false;
    return hostHasPendingRead(this.#id);
  }

  /**
   * Node's `TCP.prototype.setKeepAlive`. Delays are seconds.
   * The host call is not wired yet; the socket still forwards the arguments here.
   */
  setKeepAlive(
    _enable: boolean,
    _initialDelay?: number,
    _interval?: number,
    _count?: number,
  ): number {
    return 0;
  }

  #adoptSocket(id: number): void {
    this.#id = id;
    this.#role = 'socket';
    this.fd = id + HANDLE_FD_BASE;
    this.#bound = true;
    this.writeQueueSize = 0;
  }

  #acceptLoop(): void {
    const id = this.#id;
    const next = (): void => {
      if (this.#id !== id || this.#role !== 'listener') return;
      accept(id).then(
        (opened) => {
          const errno = opened[0];
          const socketId = opened[1];
          if (this.#id !== id || this.#role !== 'listener') {
            if (socketId !== 0) closeSocket(socketId);
            return;
          }
          if (errno !== 0 || socketId === 0) return;
          const client = new TCP(TCPConstants.SOCKET);
          client.#adoptSocket(socketId);
          this.onconnection?.(0, client);
          next();
        },
        () => {
          // The listener is gone.
        },
      );
    };
    next();
  }

  #pumpRead(): void {
    const id = this.#id;
    if (!this.#reading || id === 0) return;
    readSocket(id).then(
      ([errno, bytes]) => {
        if (this.#id !== id || !this.#reading) return;
        if (errno !== 0 || bytes.length === 0) {
          this.#reading = false;
          streamBaseState[kReadBytesOrError] = errno;
          this.onread?.(null);
          return;
        }
        streamBaseState[kReadBytesOrError] = bytes.byteLength;
        streamBaseState[kArrayBufferOffset] = bytes.byteOffset;
        this.onread?.(bytes.buffer as ArrayBuffer);
        if (this.#reading && this.#id === id) this.#pumpRead();
      },
      () => {
        if (this.#id !== id) return;
        this.#reading = false;
        this.onread?.(null);
      },
    );
  }
}

/** Node's `internalBinding('pipe_wrap').Pipe`. */
class Pipe {
  fd = -1;
  #id = 0;
  #path = '';
  #bound = false;

  constructor(_type: number) {}

  bind(path: string): number {
    if (this.#bound) return UV_EINVAL;
    const [errno, id] = listenUnix(path);
    if (errno !== 0) return errno;
    this.#id = id;
    this.fd = id + HANDLE_FD_BASE;
    this.#path = path;
    this.#bound = true;
    return 0;
  }

  getsockname(out: SockName): void {
    out.address = this.#path;
  }

  listenerId(): number {
    return this.#id;
  }

  localAddress(): string {
    return this.#path;
  }

  close(): void {
    if (this.#id !== 0) {
      closeListener(this.#id);
      this.#id = 0;
      this.fd = -1;
    }
  }
}

// IPv4 / IPv6 helpers matching Node's internal/net.js. The regexes call ToString,
// so an object with a `toString` is accepted the way Node accepts it.
const v4Seg = '(?:25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9][0-9]|[0-9])';
const v4Str = `(?:${v4Seg}\\.){3}${v4Seg}`;
const IPv4Reg = new RegExp(`^${v4Str}$`);
const v6Seg = '(?:[0-9a-fA-F]{1,4})';
const IPv6Reg = new RegExp('^(?:' +
  `(?:${v6Seg}:){7}(?:${v6Seg}|:)|` +
  `(?:${v6Seg}:){6}(?:${v4Str}|:${v6Seg}|:)|` +
  `(?:${v6Seg}:){5}(?::${v4Str}|(?::${v6Seg}){1,2}|:)|` +
  `(?:${v6Seg}:){4}(?:(?::${v6Seg}){0,1}:${v4Str}|(?::${v6Seg}){1,3}|:)|` +
  `(?:${v6Seg}:){3}(?:(?::${v6Seg}){0,2}:${v4Str}|(?::${v6Seg}){1,4}|:)|` +
  `(?:${v6Seg}:){2}(?:(?::${v6Seg}){0,3}:${v4Str}|(?::${v6Seg}){1,5}|:)|` +
  `(?:${v6Seg}:){1}(?:(?::${v6Seg}){0,4}:${v4Str}|(?::${v6Seg}){1,6}|:)|` +
  `(?::(?:(?::${v6Seg}){0,5}:${v4Str}|(?::${v6Seg}){1,7}|:))` +
')(?:%[0-9a-zA-Z-.:]{1,})?$');

function isIPv4(input: unknown): boolean {
  return IPv4Reg.test(input as string);
}

function isIPv6(input: unknown): boolean {
  if (typeof input === 'string') {
    if (input.length < 2 || input.indexOf(':') === -1) {
      return false;
    }
  }
  return IPv6Reg.test(input as string);
}

function isIP(input: unknown): 0 | 4 | 6 {
  if (isIPv4(input)) return 4;
  if (isIPv6(input)) return 6;
  return 0;
}

function isLegalPort(port: unknown): boolean {
  if ((typeof port !== 'symbol' &&
       typeof port !== 'bigint' &&
       typeof port !== 'object' &&
       typeof port !== 'boolean' &&
       typeof port !== 'undefined' &&
       typeof port !== 'function') &&
      (typeof port === 'number' ||
       (typeof port === 'string' && StringPrototypeTrim(port) !== ''))) {
    const num = Number(port);
    return !NumberIsNaN(num) && num >= 0 && num <= 0xFFFF && (num | 0) === num;
  }
  return false;
}

const kNormalizedArgsSymbol = Symbol('normalizedArgs');
const normalizedArgsSymbol = kNormalizedArgsSymbol;

function isLoopback(host: unknown): boolean {
  if (typeof host !== 'string') return false;
  let address = host;
  if (StringPrototypeStartsWith(address, '[') && StringPrototypeEndsWith(address, ']')) {
    address = StringPrototypeSlice(address, 1, -1);
  }
  if (address === 'localhost' || address === '::1' || address === '0:0:0:0:0:0:0:1') {
    return true;
  }
  const parts = StringPrototypeSplit(address, '.');
  if (parts.length !== 4 || parts[0] !== '127') return false;
  for (let i = 0; i < parts.length; i++) {
    if (RegExpPrototypeExec(/^\d+$/, parts[i]) === null) return false;
    const n = Number(parts[i]);
    if (n > 255) return false;
  }
  return true;
}

function isPipeName(s: unknown): s is string {
  return typeof s === 'string' && isNaN(Number(s)) && RegExpPrototypeExec(/^\s*$/, s) === null;
}

const internalNet = {
  isIP,
  isIPv4,
  isIPv6,
  isLegalPort,
  isPipeName,
  isLoopback,
  kNormalizedArgsSymbol,
  normalizedArgsSymbol,
  kSetNoDelay,
  kSetKeepAlive,
  kSetKeepAliveInitialDelay,
  kSetKeepAliveInterval,
  kSetKeepAliveCount,
  kReinitializeHandle,
};

export {
  isIP,
  isIPv4,
  isIPv6,
  isLegalPort,
  isPipeName,
  isLoopback,
  kNormalizedArgsSymbol,
  normalizedArgsSymbol,
  kSetNoDelay,
  kSetKeepAlive,
  kSetKeepAliveInitialDelay,
  kSetKeepAliveInterval,
  kSetKeepAliveCount,
  kReinitializeHandle,
  TCP,
  TCPConnectWrap,
  TCPConstants,
  Pipe,
  PipeConstants,
  idFromFd,
  internalNet as 'module.exports',
};
