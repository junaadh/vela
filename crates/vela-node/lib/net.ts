// Copyright Joyent, Inc. and other Node contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.

// Ported from Node.js v26.12.1, lib/net.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import { Buffer } from 'node:buffer';
import EventEmitter, { type EventEmitter as EventEmitterInstance } from 'node:events';
import type { AbortSignal } from 'node:internal/abort_controller';
import { addAbortListener } from 'node:internal/events/abort_listener';
import stream, { type DuplexInstance, type DuplexOptions } from 'node:stream';
import { debuglog, type DebugLoggerCallback } from 'node:internal/util/debuglog';
import {
  kReinitializeHandle,
  kSetNoDelay,
  kSetKeepAlive,
  kSetKeepAliveInitialDelay,
  kSetKeepAliveInterval,
  kSetKeepAliveCount,
  isIP,
  isIPv4,
  isIPv6,
  normalizedArgsSymbol,
  makeSyncWrite,
} from 'node:internal/net';
import assert from 'node:internal/assert';
import {
  UV_EADDRINUSE,
  UV_EBADF,
  UV_EINVAL,
  UV_ENOTCONN,
  UV_ECANCELED,
  UV_ETIMEDOUT,
} from 'node:internal/uv';
import {
  ShutdownWrap,
  type ConnectWrap,
  type LibuvStreamWrap,
  type SocketName,
  type StreamHandle,
  type WriteCallback,
} from 'vela:node/stream_wrap';
import { TCP, TCPConnectWrap, constants as TCPConstants } from 'vela:node/tcp_wrap';
import type { Refusal } from 'vela:node/refusal';
import { Pipe, PipeConnectWrap, constants as PipeConstants } from 'vela:node/pipe_wrap';
import { newAsyncId, defaultTriggerAsyncIdScope, symbols } from 'node:internal/async_hooks';
import {
  writevGeneric,
  writeGeneric,
  onStreamRead,
  kAfterAsyncWrite,
  kHandle,
  kUpdateTimer,
  setStreamTimeout,
  kBuffer,
  kBufferCb,
  kBufferGen,
  type HandleStream,
} from 'node:internal/stream_base_commons';
import {
  ErrnoException,
  ExceptionWithHostPort,
  NodeAggregateError,
  UVExceptionWithHostPort,
  codes,
  genericNodeError,
} from 'node:internal/errors';
import { isUint8Array } from 'node:internal/util/types';
import { kDeserialize, kTransfer } from 'node:internal/worker/js_transferable';
import { queueMicrotask } from 'node:internal/process/task_queues';
import {
  guessHandleType,
  isWindows,
  kEmptyObject,
  promisify,
} from 'node:internal/util';
import {
  validateAbortSignal,
  validateBoolean,
  validateFunction,
  validateInt32,
  validateNumber,
  validateObject,
  validatePort,
  validateString,
  validateStringWithoutNullBytes,
} from 'node:internal/validators';
import { getOptionValue } from 'node:internal/options';
import { clearTimeout, setTimeout } from 'node:timers';
import { kTimeout } from 'node:internal/timers';
import dc from 'node:diagnostics_channel';
import { hasObserver, startPerf, stopPerf, type PerfContext } from 'node:internal/perf/observe';
import { getDefaultHighWaterMark } from 'node:internal/streams/state';
import type { WritevChunks } from 'node:internal/streams/writable';
import type { BlockList as BlockListInstance } from 'node:internal/blocklist';
import type dnsModule from 'node:dns';

const {
  ArrayIsArray,
  ArrayPrototypeIncludes,
  ArrayPrototypeIndexOf,
  ArrayPrototypePush,
  Boolean,
  FunctionPrototypeBind,
  FunctionPrototypeCall,
  MathMax,
  Number,
  NumberIsNaN,
  NumberParseInt,
  ObjectDefineProperty,
  ObjectIs,
  ObjectSetPrototypeOf,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  Symbol,
} = primordials;
const SymbolAsyncDispose: typeof globalThis.Symbol.asyncDispose = primordials.SymbolAsyncDispose;
const SymbolDispose: typeof globalThis.Symbol.dispose = primordials.SymbolDispose;

const async_id_symbol: typeof symbols.async_id_symbol = symbols.async_id_symbol;
const owner_symbol: typeof symbols.owner_symbol = symbols.owner_symbol;

const {
  ERR_INVALID_ADDRESS_FAMILY,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_FD_TYPE,
  ERR_INVALID_HANDLE_TYPE,
  ERR_INVALID_IP_ADDRESS,
  ERR_IP_BLOCKED,
  ERR_MISSING_ARGS,
  ERR_SERVER_ALREADY_LISTEN,
  ERR_SERVER_NOT_RUNNING,
  ERR_SOCKET_CLOSED,
  ERR_SOCKET_CLOSED_BEFORE_CONNECTION,
  ERR_SOCKET_CONNECTION_TIMEOUT,
  ERR_SOCKET_HANDLE_ADOPTED,
  ERR_WORKER_HANDLE_NOT_TRANSFERABLE,
} = codes;

type DebugImpl = Parameters<DebugLoggerCallback>[0];

let debug: DebugImpl = debuglog('net', (fn) => {
  debug = fn;
});

const kLastWriteQueueSize: unique symbol = Symbol('lastWriteQueueSize') as typeof kLastWriteQueueSize;

// Lazy loaded to improve startup performance.
let cluster: typeof import('node:cluster').default | undefined;
let dns: typeof dnsModule | undefined;
let BlockList: typeof BlockListInstance | undefined;
let SocketAddress: typeof import('node:internal/socketaddress').SocketAddress | undefined;
let autoSelectFamilyDefault = getOptionValue('--network-family-autoselection') as boolean;
let autoSelectFamilyAttemptTimeoutDefault =
  getOptionValue('--network-family-autoselection-attempt-timeout') as number;

function lazyBlockList(): typeof BlockListInstance {
  BlockList ??= (require('node:internal/blocklist') as typeof import('node:internal/blocklist')).BlockList;
  return BlockList;
}

function lazyDns(): typeof dnsModule {
  dns ??= (require('node:dns') as { default: typeof dnsModule }).default;
  return dns;
}

const DEFAULT_IPV4_ADDR = '0.0.0.0';
const DEFAULT_IPV6_ADDR = '::';

const noop = (): void => {};

const kPerfHooksNetConnectContext: unique symbol =
  Symbol('kPerfHooksNetConnectContext') as typeof kPerfHooksNetConnectContext;

const netClientSocketChannel = dc.channel('net.client.socket');
const netServerSocketChannel = dc.channel('net.server.socket');
const netServerListen = dc.tracingChannel('net.server.listen');

/** Where a socket or a server is. */
interface AddressInfo {
  address: string;
  family: string;
  port: number;
}

interface OnReadOptions {
  buffer: Uint8Array | (() => Uint8Array);
  callback(bytesWritten: number, buffer: Uint8Array): boolean | void;
}

type Lookup = (
  hostname: string,
  options: LookupOptions,
  callback: (err: Error | null, address?: string | LookupAddress[] | null, family?: number) => void,
) => void;

interface LookupOptions {
  family?: number | 'IPv4' | 'IPv6';
  hints?: number;
  all?: boolean;
}

interface LookupAddress {
  address: string;
  family: number;
}

interface SocketOptions extends Omit<DuplexOptions, 'signal'> {
  fd?: number;
  /** The handle it uses: one of Node's, or a `BoundSocket`. */
  handle?: StreamHandle | BoundSocket | null;
  signal?: AbortSignal;
  onread?: OnReadOptions | null;
  noDelay?: boolean;
  keepAlive?: boolean;
  keepAliveInitialDelay?: number;
  typeOfService?: number;
  pauseOnCreate?: boolean;
  manualStart?: boolean;
  blockList?: BlockListInstance;
}

interface ConnectOptions extends SocketOptions {
  port?: number | string | null;
  host?: string;
  path?: string;
  localAddress?: string;
  localPort?: number;
  family?: number | 'IPv4' | 'IPv6';
  hints?: number;
  lookup?: Lookup;
  timeout?: number;
  autoSelectFamily?: boolean;
  autoSelectFamilyAttemptTimeout?: number;
}

interface ServerOptions {
  allowHalfOpen?: boolean;
  pauseOnConnect?: boolean;
  noDelay?: boolean;
  keepAlive?: boolean;
  keepAliveInitialDelay?: number;
  highWaterMark?: number;
  blockList?: BlockListInstance;
}

interface ListenOptions {
  port?: number | string | null;
  host?: string;
  path?: string;
  backlog?: number;
  exclusive?: boolean;
  readableAll?: boolean;
  writableAll?: boolean;
  ipv6Only?: boolean;
  reusePort?: boolean;
  signal?: AbortSignal;
  fd?: number;
  handle?: ListenOptions | BoundSocket | TCP;
  _handle?: ListenOptions | TCP;
}

interface BoundSocketOptions {
  host?: string | null;
  port?: number;
  path?: string;
  ipv6Only?: boolean;
  reusePort?: boolean;
}

interface KeepAliveOptions {
  enable?: boolean;
  initialDelay?: number;
  interval?: number;
  count?: number;
}

type NormalizedArgs<Options> = [options: Options, callback: (() => void) | null] & { [normalizedArgsSymbol]?: true };

interface Socket extends DuplexInstance {
  connecting: boolean;
  readonly _connecting: boolean;
  readonly pending: boolean;
  readonly readyState: 'opening' | 'open' | 'readOnly' | 'writeOnly' | 'closed';
  readonly bufferSize: number | undefined;
  readonly bytesRead: number;
  readonly bytesWritten: number | undefined;
  readonly _bytesDispatched: number;
  readonly remoteAddress: string | undefined;
  readonly remoteFamily: string | undefined;
  readonly remotePort: number | undefined;
  readonly localAddress: string | undefined;
  readonly localPort: number | undefined;
  readonly localFamily: string | undefined;
  timeout?: number;
  server: Server | null;
  _server: Server | null;
  _handle: StreamHandle | null;
  _hadError: boolean;
  _parent: Socket | null;
  _host: string | null;
  _closeAfterHandlingError: boolean;
  _pendingData: unknown;
  _pendingEncoding: string;
  _sockname?: SocketName | null;
  _peername?: SocketName | null;
  _aborted?: boolean;
  /** What an HTTP client is using this socket for. */
  _httpMessage?: object | null;
  resetAndClosing?: boolean;
  blockList?: BlockListInstance;
  autoSelectFamilyAttemptedAddresses?: string[];
  [async_id_symbol]: number;
  [kHandle]: StreamHandle | null;
  [kLastWriteQueueSize]: number;
  [kTimeout]: VelaTimeout | null;
  [kBuffer]?: Uint8Array | true | null;
  [kBufferGen]?: (() => unknown) | null;
  [kBufferCb]?: ((nread: number, buffer: Uint8Array) => unknown) | null;
  [kSetNoDelay]?: boolean;
  [kSetKeepAlive]?: boolean;
  [kSetKeepAliveInitialDelay]?: number;
  [kSetKeepAliveInterval]?: number;
  [kSetKeepAliveCount]?: number;
  [kSetTOS]?: number;
  [kBytesRead]: number;
  [kBytesWritten]: number;
  [kBoundSource]?: boolean;
  [kBoundPath]?: string;
  [kPerfHooksNetConnectContext]?: PerfContext;
  connect(...args: unknown[]): this;
  setTimeout(msecs: number, callback?: () => void): this;
  setNoDelay(enable?: boolean): this;
  setKeepAlive(
    enable?: boolean | KeepAliveOptions,
    initialDelayMsecs?: number,
    intervalMsecs?: number,
    count?: number,
  ): this;
  setTypeOfService(tos: number): this;
  getTypeOfService(): number;
  address(): SocketName;
  resetAndDestroy(): this;
  destroySoon(): void;
  ref(): this;
  unref(): this;
  _final(cb: WriteCallback): void;
  _writev: ((chunks: WritevChunks, cb: WriteCallback) => void) | null;
  _onTimeout(): void;
  _unrefTimer(): void;
  _reset(): this;
  _getpeername(): SocketName;
  _getsockname(): SocketName;
  _writeGeneric(writev: boolean, data: unknown, encoding: string, cb: WriteCallback): boolean | void;
  [kAfterAsyncWrite](): void;
  [kUpdateTimer](): void;
  [kReinitializeHandle](handle: StreamHandle): void;
}

interface SocketConstructor extends Omit<typeof stream.Duplex, 'prototype'> {
  new (options?: SocketOptions | number): Socket;
  (this: Socket | unknown, options?: SocketOptions | number): Socket | void;
  readonly prototype: Socket;
}

/** A server of another process, which `_setupWorker` has this one stand for too. */
interface SocketList extends EventEmitterInstance {
  getConnections(callback: (err: Error | null, count: number) => void): void;
  close(callback: () => void): void;
}

/** What a server listens on: a socket, or in a cluster's worker what stands for the primary's. */
interface ListenHandle {
  listen(backlog: number): number;
  close(callback?: () => void): void;
  ref(): void;
  unref(): void;
  getsockname?(out: SocketName): number;
  getAsyncId?(): number;
  onconnection?: ((this: LibuvStreamWrap, err: number, client?: LibuvStreamWrap) => void) | null;
  [owner_symbol]?: object | null;
}

interface Server extends EventEmitterInstance {
  readonly listening: boolean;
  maxConnections?: number | null;
  dropMaxConnection?: boolean;
  allowHalfOpen: boolean;
  pauseOnConnect: boolean;
  noDelay: boolean;
  keepAlive: boolean;
  keepAliveInitialDelay: number;
  highWaterMark: number;
  blockList?: BlockListInstance;
  _handle: ListenHandle | null;
  _connections: number;
  _usingWorkers: boolean;
  _workers: SocketList[];
  _unref: boolean;
  _listeningId: number;
  _pipeName?: string;
  _connectionKey?: string;
  [async_id_symbol]: number;
  listen(...args: unknown[]): this;
  address(): AddressInfo | string | null;
  getConnections(cb: (err: Error | null, count?: number) => void): this;
  close(cb?: (err?: Error) => void): this;
  ref(): this;
  unref(): this;
  _listen2(
    address: string | null,
    port: number | null,
    addressType: number | null,
    backlog: number | false,
    fd?: number,
    flags?: number,
  ): void;
  _emitCloseIfDrained(): void;
  _setupWorker(socketList: SocketList): void;
  [SymbolAsyncDispose](): Promise<void>;
}

type ConnectionListener = (socket: Socket) => void;

interface ServerConstructor {
  new (options?: ServerOptions | ConnectionListener | null, connectionListener?: ConnectionListener): Server;
  (
    this: Server | unknown,
    options?: ServerOptions | ConnectionListener | null,
    connectionListener?: ConnectionListener,
  ): Server | void;
  readonly prototype: Server;
}

function getFlags(options: ListenOptions): number {
  let flags = 0;
  if (options.ipv6Only === true) {
    flags |= TCPConstants.UV_TCP_IPV6ONLY;
  }
  if (options.reusePort === true) {
    flags |= TCPConstants.UV_TCP_REUSEPORT;
  }
  return flags;
}

function createHandle(fd: number, is_server: boolean): TCP | Pipe {
  validateInt32(fd, 'fd', 0);
  const type = guessHandleType(fd);
  if (type === 'PIPE') {
    return new Pipe(
      is_server ? PipeConstants.SERVER : PipeConstants.SOCKET,
    );
  }

  if (type === 'TCP') {
    return new TCP(
      is_server ? TCPConstants.SERVER : TCPConstants.SOCKET,
    );
  }

  throw new ERR_INVALID_FD_TYPE(type);
}


function getNewAsyncId(handle: Pick<StreamHandle, 'getAsyncId'> | null): number {
  return (!handle || typeof handle.getAsyncId !== 'function') ?
    newAsyncId() : handle.getAsyncId();
}


function isPipeName(s: unknown): s is string {
  return typeof s === 'string' && toNumber(s) === false;
}

/** Creates a new TCP or IPC server */
function createServer(
  options?: ServerOptions | ConnectionListener | null,
  connectionListener?: ConnectionListener,
): Server {
  return new Server(options, connectionListener);
}


// Target API:
//
// let s = net.connect({port: 80, host: 'google.com'}, function() {
//   ...
// });
//
// There are various forms:
//
// connect(options, [cb])
// connect(port, [host], [cb])
// connect(path, [cb]);
//
function connect(...args: unknown[]): Socket {
  const normalized = normalizeArgs<ConnectOptions>(args);
  const options = normalized[0];
  debug('createConnection', normalized);
  const socket = new Socket(options);

  if (options.timeout) {
    socket.setTimeout(options.timeout);
  }

  return socket.connect(normalized);
}

function getDefaultAutoSelectFamily(): boolean {
  return autoSelectFamilyDefault;
}

function setDefaultAutoSelectFamily(value: boolean): void {
  validateBoolean(value, 'value');
  autoSelectFamilyDefault = value;
}

function getDefaultAutoSelectFamilyAttemptTimeout(): number {
  return autoSelectFamilyAttemptTimeoutDefault;
}

function setDefaultAutoSelectFamilyAttemptTimeout(value: number): void {
  validateInt32(value, 'value', 1);

  if (value < 10) {
    value = 10;
  }

  autoSelectFamilyAttemptTimeoutDefault = value;
}

// Returns an array [options, cb], where options is an object,
// cb is either a function or null.
// Used to normalize arguments of Socket.prototype.connect() and
// Server.prototype.listen(). Possible combinations of parameters:
//   (options[...][, cb])
//   (path[...][, cb])
//   ([port][, host][...][, cb])
// For Socket.prototype.connect(), the [...] part is ignored
// For Server.prototype.listen(), the [...] part is [, backlog]
// but will not be handled here (handled in listen())
function normalizeArgs<Options extends { path?: string; port?: number | string | null; host?: string }>(
  args: unknown[],
): NormalizedArgs<Options> {
  let arr: NormalizedArgs<Options>;

  if (args.length === 0) {
    arr = [{} as Options, null];
    arr[normalizedArgsSymbol] = true;
    return arr;
  }

  const arg0 = args[0];
  let options = {} as Options;
  if (typeof arg0 === 'object' && arg0 !== null) {
    // (options[...][, cb])
    options = arg0 as Options;
  } else if (isPipeName(arg0)) {
    // (path[...][, cb])
    options.path = arg0;
  } else {
    // ([port][, host][...][, cb])
    options.port = arg0 as number;
    if (args.length > 1 && typeof args[1] === 'string') {
      options.host = args[1];
    }
  }

  const cb = args[args.length - 1];
  if (typeof cb !== 'function')
    arr = [options, null];
  else
    arr = [options, cb as () => void];

  arr[normalizedArgsSymbol] = true;
  return arr;
}


// Called when creating new Socket, or when re-using a closed Socket
function initSocketHandle(self: Socket): void {
  self._undestroy();
  self._sockname = null;

  // Handle creation may be deferred to bind() or connect() time.
  if (self._handle) {
    self._handle[owner_symbol] = self;
    self._handle.onread = onStreamRead;
    self[async_id_symbol] = getNewAsyncId(self._handle);

    let userBuf = self[kBuffer];
    if (userBuf) {
      const bufGen = self[kBufferGen];
      if (bufGen !== null) {
        const generated = bufGen!();
        if (!isUint8Array(generated))
          return;
        self[kBuffer] = userBuf = generated;
      }
      self._handle.useUserBuffer(userBuf as Uint8Array);
    }
  }
}

function closeSocketHandle(self: Socket, isException: boolean, isCleanupPending = false): void {
  if (self._handle) {
    self._handle.close(() => {
      debug('emit close');
      self.emit('close', isException);
      if (isCleanupPending) {
        self._handle!.onread = noop;
        self._handle = null;
        self._sockname = null;
      }
    });
  }
}

const kBytesRead: unique symbol = Symbol('kBytesRead') as typeof kBytesRead;
const kBytesWritten: unique symbol = Symbol('kBytesWritten') as typeof kBytesWritten;
const kSetTOS: unique symbol = Symbol('kSetTOS') as typeof kSetTOS;
// Marks a Socket whose handle is an adopted, already-bound BoundSocket.
const kBoundSource: unique symbol = Symbol('kBoundSource') as typeof kBoundSource;

// Passed to the BoundSocket constructor to create an empty shell for
// deserialization; the transferred handle is installed by [kDeserialize].
const kBoundSocketDeserialize: unique symbol = Symbol('kBoundSocketDeserialize') as typeof kBoundSocketDeserialize;

// Internal: adopt the underlying handle, transferring ownership to a
// Server/Socket.
const kBoundSocketConsume: unique symbol = Symbol('kBoundSocketConsume') as typeof kBoundSocketConsume;

// Internal: read a pipe BoundSocket's bound path before adoption (undefined for
// a TCP BoundSocket).
const kBoundSocketPath: unique symbol = Symbol('kBoundSocketPath') as typeof kBoundSocketPath;

// The source path of an adopted, bound client pipe, surfaced as localAddress.
const kBoundPath: unique symbol = Symbol('kBoundPath') as typeof kBoundPath;

const isLinux = process.platform === 'linux';

// A role-neutral wrapper over a synchronously bound libuv handle: bound to a
// local address (a numeric IP literal for TCP, or a filesystem/abstract path
// for a unix-domain socket via { path }) but neither listening nor connecting
// until adopted by exactly one Server (server.listen) or Socket
// (new net.Socket({ handle })). Adoption transfers ownership; an un-adopted
// handle must be closed by the caller. bind(2) is non-blocking, so binding
// happens inline and errors throw synchronously. No DNS is performed.
class BoundSocket {
  #handle: TCP | Pipe | null = null;
  #address: SocketName = {};
  #path: string | undefined;

  constructor(options: BoundSocketOptions | typeof kBoundSocketDeserialize = kEmptyObject) {
    // Vela: nothing moves to another thread yet, so `markTransferMode` and `kTransferList`
    // are left out here, and Node's transfer hooks in `Socket` and in `Server`.
    if (options === kBoundSocketDeserialize) {
      return;
    }

    validateObject(options, 'options');

    if (options.path !== undefined) {
      this.#bindPipe(options);
      return;
    }

    const port = validatePort(options.port ?? 0, 'options.port');

    const ipv6Only = options.ipv6Only ?? false;
    validateBoolean(ipv6Only, 'options.ipv6Only');

    const reusePort = options.reusePort ?? false;
    validateBoolean(reusePort, 'options.reusePort');

    let { host } = options;
    let addressType: number;
    if (host === undefined || host === null) {
      host = ipv6Only ? DEFAULT_IPV6_ADDR : DEFAULT_IPV4_ADDR;
      addressType = ipv6Only ? 6 : 4;
    } else {
      validateString(host, 'options.host');
      addressType = isIP(host);
      if (addressType === 0) {
        throw new ERR_INVALID_ARG_VALUE(
          'options.host', host,
          'must be a numeric IP address; net.BoundSocket does not perform DNS resolution');
      }
    }

    let flags = 0;
    if (ipv6Only) {
      flags |= TCPConstants.UV_TCP_IPV6ONLY;
    }
    if (reusePort) {
      flags |= TCPConstants.UV_TCP_REUSEPORT;
    }

    const handle = new TCP(TCPConstants.SOCKET);
    let err = addressType === 6 ?
      handle.bind6(host, port, flags) :
      handle.bind(host, port, flags);
    // EADDRINUSE is deferred by libuv's uv_tcp_bind(), which returns 0 and
    // surfaces it on the next getsockname/listen/connect. Force getsockname()
    // now so conflicts throw synchronously; the address is cached since the
    // handle is immutable.
    if (err === 0) {
      err = handle.getsockname(this.#address);
    }
    if (err) {
      handle.close();
      throw new ExceptionWithHostPort(err, 'bind', host, port);
    }

    this.#handle = handle;
  }

  // Bind a named unix-domain socket (or Windows named pipe). A leading '\0'
  // selects the Linux abstract namespace. path is mutually exclusive with the
  // TCP options; uv_pipe_bind is synchronous so conflicts throw here.
  #bindPipe(options: BoundSocketOptions): void {
    const { path, host, port, ipv6Only, reusePort } = options;
    if (host !== undefined || port !== undefined ||
        ipv6Only !== undefined || reusePort !== undefined) {
      throw new ERR_INVALID_ARG_VALUE(
        'options', options,
        'path is mutually exclusive with host, port, ipv6Only, and reusePort');
    }
    validateString(path, 'options.path');
    if (path![0] === '\0' && !isLinux) {
      throw new ERR_INVALID_ARG_VALUE(
        'options.path', path,
        'abstract socket paths are only supported on Linux');
    }

    const handle = new Pipe(PipeConstants.SOCKET);
    const err = handle.bind(path!);
    if (err) {
      handle.close();
      throw new ErrnoException(err, 'bind');
    }

    this.#handle = handle;
    this.#path = path;
  }

  // The bound local endpoint: an { address, family, port } object for TCP, or
  // the path string for a pipe (matching net.Server.address()). Resolved at
  // construction; a TCP bind of port 0 reflects the OS-assigned port.
  address(): SocketName | string {
    if (this.#handle === null) {
      throw new ERR_SOCKET_HANDLE_ADOPTED();
    }
    return this.#path ?? this.#address;
  }

  get [kBoundSocketPath](): string | undefined {
    return this.#path;
  }

  // The underlying OS file descriptor, or -1 where sockets have none (Windows).
  // Ownership stays with the BoundSocket until it is adopted, so the caller must
  // not close it.
  fd(): number {
    if (this.#handle === null) {
      throw new ERR_SOCKET_HANDLE_ADOPTED();
    }
    return this.#handle.fd;
  }

  // Release the socket if it is never adopted, preventing an fd/handle leak.
  close(): void {
    if (this.#handle === null) {
      throw new ERR_SOCKET_HANDLE_ADOPTED();
    }
    this.#handle.close();
    this.#handle = null;
  }

  // Enables `using bound = new net.BoundSocket(...)`: closes an un-adopted
  // handle and is a no-op once the handle has been adopted or closed.
  [SymbolDispose](): void {
    if (this.#handle !== null) {
      this.#handle.close();
      this.#handle = null;
    }
  }

  [kBoundSocketConsume](): TCP | Pipe {
    if (this.#handle === null) {
      throw new ERR_SOCKET_HANDLE_ADOPTED();
    }
    const handle = this.#handle;
    this.#handle = null;
    return handle;
  }

  // Reports whether this is a pipe (unix-domain) bind rather than TCP. Its mere
  // presence on the prototype ('isPipe' in net.BoundSocket.prototype) is the
  // capability signal that this build honors { path } instead of a TCP port.
  get isPipe(): boolean {
    return this.#path !== undefined;
  }

  // A BoundSocket can be transferred only while it still owns its handle,
  // i.e. before it has been adopted, closed or already transferred. Only TCP
  // binds are transferable; pipe handles cannot move between event loops.
  [kTransfer](): { data: { handle: TCP }; deserializeInfo: string } {
    const handle = this.#handle;
    if (handle === null || !(handle instanceof TCP)) {
      throw new ERR_WORKER_HANDLE_NOT_TRANSFERABLE('net.BoundSocket');
    }
    // Detach the handle. Further use on the sending side throws
    // ERR_SOCKET_HANDLE_ADOPTED, as after adoption.
    this.#handle = null;
    return {
      data: { handle },
      deserializeInfo: 'net:_TransferredBoundSocket',
    };
  }

  [kDeserialize](data: { handle?: object | null }): void {
    const handle = data?.handle;
    if (handle == null || !(handle instanceof TCP)) {
      throw new ERR_WORKER_HANDLE_NOT_TRANSFERABLE('net.BoundSocket');
    }
    // Re-derive the bound address from the transferred handle rather than
    // trusting serialized state.
    const err = handle.getsockname(this.#address);
    if (err) {
      handle.close();
      throw new ERR_WORKER_HANDLE_NOT_TRANSFERABLE('net.BoundSocket');
    }
    this.#handle = handle;
  }
}

// Deserialization target for a transferred BoundSocket: constructs an empty
// shell without binding a new socket. Internal, not part of the public API.
function _TransferredBoundSocket(): BoundSocket {
  return new BoundSocket(kBoundSocketDeserialize);
}
_TransferredBoundSocket.prototype = BoundSocket.prototype;

const Socket: SocketConstructor = function(this: Socket, options?: SocketOptions | number): Socket | void {
  if (!(this instanceof Socket)) return new Socket(options);
  // Vela: a number is the legacy interface for `{ fd }`, which is made of it below.
  const given = typeof options === 'number' ? undefined : options;
  if (given?.objectMode) {
    throw new ERR_INVALID_ARG_VALUE(
      'options.objectMode',
      given.objectMode,
      'is not supported',
    );
  } else if (given?.readableObjectMode || given?.writableObjectMode) {
    throw new ERR_INVALID_ARG_VALUE(
      `options.${
        given.readableObjectMode ? 'readableObjectMode' : 'writableObjectMode'
      }`,
      given.readableObjectMode || given.writableObjectMode,
      'is not supported',
    );
  }
  if (given?.keepAliveInitialDelay !== undefined) {
    validateNumber(
      given?.keepAliveInitialDelay, 'options.keepAliveInitialDelay',
    );

    if (given.keepAliveInitialDelay < 0) {
      given.keepAliveInitialDelay = 0;
    }
  }

  this.connecting = false;
  // Problem with this is that users can supply their own handle, that may not
  // have _handle.getAsyncId(). In this case an[async_id_symbol] should
  // probably be supplied by async_hooks.
  this[async_id_symbol] = -1;
  this._hadError = false;
  this[kHandle] = null;
  this._parent = null;
  this._host = null;
  this[kLastWriteQueueSize] = 0;
  this[kTimeout] = null;
  this[kBuffer] = null;
  this[kBufferCb] = null;
  this[kBufferGen] = null;
  this._closeAfterHandlingError = false;

  if (typeof options === 'number')
    options = { fd: options }; // Legacy interface.
  else
    options = { ...options };

  // Default to *not* allowing half open sockets.
  options.allowHalfOpen = Boolean(options.allowHalfOpen);
  // For backwards compat do not emit close on destroy.
  options.emitClose = false;
  options.autoDestroy = true;
  // Handle strings directly.
  options.decodeStrings = false;
  FunctionPrototypeCall(stream.Duplex, this, options);

  // An adopted BoundSocket is bound but not connected: defer the read flow
  // until connect() completes.
  let boundNotConnected = false;
  if (options.handle) {
    if (options.handle instanceof BoundSocket) {
      const boundPath = options.handle[kBoundSocketPath];
      this._handle = options.handle[kBoundSocketConsume]();
      this[kBoundSource] = true;
      boundNotConnected = true;
      // A bound client pipe owns a source path; surface it as localAddress.
      if (boundPath !== undefined) {
        this[kBoundPath] = boundPath;
        // uv_pipe_bind() only assigns the fd; it does not open the stream, so a
        // later connect() would leave the handle without its readable/writable
        // flags and unusable. Re-open the already-bound fd (idempotent, sets the
        // flags) so the adopted client pipe connects to a working stream.
        const adopted = this._handle as Pipe;
        if (adopted.fd >= 0) {
          const err = adopted.open(adopted.fd);
          if (err) {
            throw new ErrnoException(err, 'open');
          }
        }
      }
    } else {
      this._handle = options.handle; // private
    }
    this[async_id_symbol] = getNewAsyncId(this._handle);
  } else if (options.fd !== undefined) {
    const { fd } = options;
    let err: number;

    // createHandle will throw ERR_INVALID_FD_TYPE if `fd` is not
    // a valid `PIPE` or `TCP` descriptor
    const handle = createHandle(fd, false);
    this._handle = handle;

    err = handle.open(fd);

    // While difficult to fabricate, in some architectures
    // `open` may return an error code for valid file descriptors
    // which cannot be opened. This is difficult to test as most
    // un-openable fds will throw on `createHandle`
    if (err)
      throw new ErrnoException(err, 'open');

    this[async_id_symbol] = handle.getAsyncId();

    if ((fd === 1 || fd === 2) &&
        (handle instanceof Pipe) && isWindows) {
      // Make stdout and stderr blocking on Windows
      err = handle.setBlocking(true);
      if (err)
        throw new ErrnoException(err, 'setBlocking');

      this._writev = null;
      this._write = makeSyncWrite(fd);
      // makeSyncWrite adjusts this value like the original handle would, so
      // we need to let it do that by turning it into a writable, own
      // property.
      ObjectDefineProperty(this._handle, 'bytesWritten', {
        __proto__: null,
        value: 0, writable: true,
      });
    }
  }

  const onread = options.onread;
  if (onread !== null && typeof onread === 'object' &&
      (isUint8Array(onread.buffer) || typeof onread.buffer === 'function') &&
      typeof onread.callback === 'function') {
    if (typeof onread.buffer === 'function') {
      this[kBuffer] = true;
      this[kBufferGen] = onread.buffer;
    } else {
      this[kBuffer] = onread.buffer;
    }
    this[kBufferCb] = onread.callback;
  }

  this[kSetNoDelay] = Boolean(options.noDelay);
  this[kSetKeepAlive] = Boolean(options.keepAlive);
  this[kSetKeepAliveInitialDelay] = ~~(options.keepAliveInitialDelay! / 1000);
  if (options.typeOfService !== undefined) {
    validateInt32(options.typeOfService, 'options.typeOfService', 0, 255);
  }
  this[kSetTOS] = options.typeOfService;

  // Shut down the socket when we're finished with it.
  this.on('end', onReadableStreamEnd);

  initSocketHandle(this);

  this._pendingData = null;
  this._pendingEncoding = '';

  // If we have a handle, then start the flow of data into the
  // buffer.  if not, then this will happen when we connect
  if (this._handle && options.readable !== false && !boundNotConnected) {
    if (options.pauseOnCreate) {
      // Stop the handle from reading and pause the stream
      this._handle.reading = false;
      this._handle.readStop();
      this.readableFlowing = false;
    } else if (!options.manualStart) {
      this.read(0);
    }
  }

  if (options.signal) {
    addClientAbortSignalOption(this, options.signal);
  }

  // Reserve properties
  this.server = null;
  this._server = null;

  // Used after `.destroy()`
  this[kBytesRead] = 0;
  this[kBytesWritten] = 0;
  if (options.blockList) {
    if (!lazyBlockList().isBlockList(options.blockList)) {
      throw new ERR_INVALID_ARG_TYPE('options.blockList', 'net.BlockList', options.blockList);
    }
    this.blockList = options.blockList;
  }
} as SocketConstructor;
ObjectSetPrototypeOf(Socket.prototype, stream.Duplex.prototype);
ObjectSetPrototypeOf(Socket, stream.Duplex);

// Refresh existing timeouts.
Socket.prototype._unrefTimer = function _unrefTimer() {
  // `_parent` may be null; we use a loose `!= null` check in case external
  // code sets it to undefined.
  for (let s: Socket | null = this; s != null; s = s._parent) {
    if (s[kTimeout])
      s[kTimeout]!.refresh();
  }
};


// The user has called .end(), and all the bytes have been
// sent out to the other side.
Socket.prototype._final = function(cb) {
  // If still connecting - defer handling `_final` until 'connect' will happen
  if (this.connecting) {
    debug('_final: not yet connected');
    this.once('connect', () => this._final(cb));
    return;
  }

  if (!this._handle)
    return cb();

  debug('_final: not ended, call shutdown()');

  const req = new ShutdownWrap();
  req.oncomplete = afterShutdown;
  req.handle = this._handle;
  req.callback = cb;
  const err = this._handle.shutdown(req);

  if (err === 1 || err === UV_ENOTCONN)  // synchronous finish
    return cb();
  else if (err !== 0)
    return cb(new ErrnoException(err, 'shutdown'));
};

function afterShutdown(this: ShutdownWrap): void {
  const self = this.handle![owner_symbol] as Socket;

  debug('afterShutdown destroyed=%j', self.destroyed);

  this.callback!();
}

// Vela: a const, for the one of `write`'s signatures that is called.
const streamWrite: (this: DuplexInstance, chunk: unknown, encoding?: string | WriteCallback | null, cb?: WriteCallback) => boolean =
  stream.Duplex.prototype.write;

// Provide a better error message when we call end() as a result
// of the other side sending a FIN.  The standard 'write after end'
// is overly vague, and makes it seem like the user's code is to blame.
function writeAfterFIN(
  this: Socket,
  chunk: unknown,
  encoding?: string | WriteCallback | null,
  cb?: WriteCallback,
): boolean {
  if (!this.writableEnded) {
    return FunctionPrototypeCall(streamWrite, this, chunk, encoding, cb);
  }

  if (typeof encoding === 'function') {
    cb = encoding;
    encoding = null;
  }

  const er = genericNodeError(
    'This socket has been ended by the other party',
    { code: 'EPIPE' },
  );
  if (typeof cb === 'function') {
    defaultTriggerAsyncIdScope(this[async_id_symbol], process.nextTick, cb, er);
  }
  this.destroy(er);

  return false;
}

Socket.prototype.setTimeout = setStreamTimeout;


Socket.prototype._onTimeout = function() {
  const handle = this._handle;
  const lastWriteQueueSize = this[kLastWriteQueueSize];
  if (lastWriteQueueSize > 0 && handle) {
    // `lastWriteQueueSize !== writeQueueSize` means there is
    // an active write in progress, so we suppress the timeout.
    const { writeQueueSize } = handle;
    if (lastWriteQueueSize !== writeQueueSize) {
      this[kLastWriteQueueSize] = writeQueueSize;
      this._unrefTimer();
      return;
    }
  }
  debug('_onTimeout');
  this.emit('timeout');
};


Socket.prototype.setNoDelay = function(enable) {
  // Backwards compatibility: assume true when `enable` is omitted
  enable = Boolean(enable === undefined ? true : enable);

  if (!this._handle) {
    this[kSetNoDelay] = enable;
    return this;
  }

  if (this._handle.setNoDelay && enable !== this[kSetNoDelay]) {
    this[kSetNoDelay] = enable;
    this._handle.setNoDelay(enable);
  }

  return this;
};


Socket.prototype.setKeepAlive = function(enable, initialDelayMsecs, intervalMsecs, count) {
  if (enable !== null && typeof enable === 'object') {
    const options = enable;
    enable = options.enable;
    initialDelayMsecs = options.initialDelay;
    intervalMsecs = options.interval;
    count = options.count;
  }
  enable = Boolean(enable);
  const initialDelay = ~~(initialDelayMsecs! / 1000);
  const interval = intervalMsecs === undefined ?
    undefined : ~~(intervalMsecs / 1000);

  if (!this._handle) {
    this[kSetKeepAlive] = enable;
    this[kSetKeepAliveInitialDelay] = initialDelay;
    this[kSetKeepAliveInterval] = interval;
    this[kSetKeepAliveCount] = count;
    return this;
  }

  if (!this._handle.setKeepAlive) {
    return this;
  }

  if (enable !== this[kSetKeepAlive] ||
      (
        enable &&
        (this[kSetKeepAliveInitialDelay] !== initialDelay ||
         this[kSetKeepAliveInterval] !== interval ||
         this[kSetKeepAliveCount] !== count)
      )
  ) {
    this[kSetKeepAlive] = enable;
    this[kSetKeepAliveInitialDelay] = initialDelay;
    this[kSetKeepAliveInterval] = interval;
    this[kSetKeepAliveCount] = count;
    this._handle.setKeepAlive(enable, initialDelay, interval, count);
  }

  return this;
};


Socket.prototype.setTypeOfService = function(tos) {
  if (NumberIsNaN(tos)) {
    throw new ERR_INVALID_ARG_TYPE('tos', 'number', tos);
  }
  validateInt32(tos, 'tos', 0, 255);

  if (!this._handle) {
    this[kSetTOS] = tos;
    return this;
  }

  if (!this._handle.setTypeOfService) {
    this[kSetTOS] = tos;
    return this;
  }

  if (tos !== this[kSetTOS]) {
    this[kSetTOS] = tos;
    const err = this._handle.setTypeOfService(tos);
    // On Windows, setting TOS is often restricted or returns error codes even if partially applied.
    // We treat this as a "best effort" operation and do not throw on Windows.
    if (err && !isWindows) {
      throw new ErrnoException(err, 'setTypeOfService');
    }
  }

  return this;
};


Socket.prototype.getTypeOfService = function() {
  if (!this._handle) {
    // Return cached value if set, otherwise default to 0
    return this[kSetTOS] !== undefined ? this[kSetTOS] : 0;
  }

  if (!this._handle.getTypeOfService) {
    return this[kSetTOS] !== undefined ? this[kSetTOS] : 0;
  }

  const res = this._handle.getTypeOfService();
  if (typeof res === 'number' && res < 0) {
    // On Windows, getsockopt(IP_TOS) often fails. In that case, fall back
    // to the cached value we attempted to set, or 0.
    if (isWindows) {
      return this[kSetTOS] !== undefined ? this[kSetTOS] : 0;
    }
    throw new ErrnoException(res, 'getTypeOfService');
  }
  return res;
};


Socket.prototype.address = function() {
  return this._getsockname();
};


ObjectDefineProperty(Socket.prototype, '_connecting', {
  __proto__: null,
  get: function(this: Socket) {
    return this.connecting;
  },
});

ObjectDefineProperty(Socket.prototype, 'pending', {
  __proto__: null,
  get(this: Socket) {
    return !this._handle || this.connecting;
  },
  configurable: true,
});


ObjectDefineProperty(Socket.prototype, 'readyState', {
  __proto__: null,
  get: function(this: Socket) {
    if (this.connecting) {
      return 'opening';
    } else if (this.readable && this.writable) {
      return 'open';
    } else if (this.readable && !this.writable) {
      return 'readOnly';
    } else if (!this.readable && this.writable) {
      return 'writeOnly';
    }
    return 'closed';
  },
});


ObjectDefineProperty(Socket.prototype, 'bufferSize', {
  __proto__: null,
  get: function(this: Socket) {
    if (this._handle) {
      return this.writableLength;
    }
  },
});

ObjectDefineProperty(Socket.prototype, kUpdateTimer, {
  __proto__: null,
  get: function(this: Socket) {
    return this._unrefTimer;
  },
});


function tryReadStart(socket: Socket): void {
  // Not already reading, start the flow
  debug('Socket._handle.readStart');
  const handle = socket._handle!;
  handle.reading = true;
  const err = handle.readStart();
  if (err)
    socket.destroy(new ErrnoException(err, 'read'));
}

// Just call handle.readStart until we have enough in the buffer
Socket.prototype._read = function(n) {
  debug(
    '_read - n', n,
    'isConnecting?', !!this.connecting,
    'hasHandle?', !!this._handle,
  );

  if (this.connecting || !this._handle) {
    debug('_read wait for connection');
    this.once('connect', () => this._read(n));
  } else if (!this._handle.reading) {
    tryReadStart(this);
  }
};


const streamEnd: (this: DuplexInstance, chunk?: unknown, encoding?: string | WriteCallback | null, cb?: WriteCallback) => DuplexInstance =
  stream.Duplex.prototype.end;

Socket.prototype.end = function(
  this: Socket,
  data?: unknown,
  encoding?: string | WriteCallback | null,
  callback?: WriteCallback,
): Socket {
  FunctionPrototypeCall(streamEnd, this, data, encoding, callback);
  return this;
};

Socket.prototype.resetAndDestroy = function() {
  if (this._handle) {
    if (!(this._handle instanceof TCP))
      throw new ERR_INVALID_HANDLE_TYPE();
    if (this.connecting) {
      debug('reset wait for connection');
      this.once('connect', () => this._reset());
    } else {
      this._reset();
    }
  } else {
    this.destroy(new ERR_SOCKET_CLOSED());
  }
  return this;
};

Socket.prototype.pause = function() {
  if (this[kBuffer] && !this.connecting && this._handle?.reading) {
    this._handle.reading = false;
    if (!this.destroyed) {
      const err = this._handle.readStop();
      if (err)
        this.destroy(new ErrnoException(err, 'read'));
    }
  }
  FunctionPrototypeCall(stream.Duplex.prototype.pause, this);
  return this;
};


Socket.prototype.resume = function() {
  if (this[kBuffer] && !this.connecting && this._handle &&
      !this._handle.reading) {
    tryReadStart(this);
  }
  FunctionPrototypeCall(stream.Duplex.prototype.resume, this);
  return this;
};


Socket.prototype.read = function(n) {
  if (this[kBuffer] && !this.connecting && this._handle &&
      !this._handle.reading) {
    tryReadStart(this);
  }
  return FunctionPrototypeCall(stream.Duplex.prototype.read, this, n);
};


// Called when the 'end' event is emitted.
function onReadableStreamEnd(this: Socket): void {
  if (!this.allowHalfOpen) {
    this.write = writeAfterFIN;
  }
}


Socket.prototype.destroySoon = function() {
  if (this.writable)
    this.end();

  if (this.writableFinished)
    this.destroy();
  else
    this.once('finish', this.destroy);
};


Socket.prototype._destroy = function(exception, cb) {
  debug('destroy');

  this.connecting = false;

  // `_parent` may be null; we use a loose `!= null` check in case external
  // code sets it to undefined.
  for (let s: Socket | null = this; s != null; s = s._parent) {
    clearTimeout(s[kTimeout]);
  }

  debug('close');
  if (this._handle) {
    if (!ObjectIs(this, process.stderr))
      debug('close handle');
    const isException = exception ? true : false;
    // `bytesRead` and `kBytesWritten` should be accessible after `.destroy()`
    this[kBytesRead] = this._handle.bytesRead;
    this[kBytesWritten] = this._handle.bytesWritten;

    if (this.resetAndClosing) {
      this.resetAndClosing = false;
      const err = (this._handle as TCP).reset(() => {
        debug('emit close');
        this.emit('close', isException);
      });
      if (err)
        this.emit('error', new ErrnoException(err, 'reset'));
    } else if (this._closeAfterHandlingError) {
      // Enqueue closing the socket as a microtask, so that the socket can be
      // accessible when an `error` event is handled in the `next tick queue`.
      queueMicrotask(() => closeSocketHandle(this, isException, true));
    } else {
      closeSocketHandle(this, isException);
    }

    if (!this._closeAfterHandlingError) {
      this._handle.onread = noop;
      this._handle = null;
      this._sockname = null;
    }
    cb(exception);
  } else {
    cb(exception);
    process.nextTick(emitCloseNT, this);
  }

  if (this._server) {
    debug('has server');
    this._server._connections--;
    if (this._server._emitCloseIfDrained) {
      this._server._emitCloseIfDrained();
    }
  }
};

Socket.prototype._reset = function() {
  debug('reset connection');
  this.resetAndClosing = true;
  return this.destroy();
};

Socket.prototype._getpeername = function() {
  if (!this._handle || !this._handle.getpeername || this.connecting) {
    return this._peername || {};
  } else if (!this._peername) {
    const out: SocketName = {};
    const err = this._handle.getpeername(out);
    if (err) return out;
    this._peername = out;
  }
  return this._peername;
};

function protoGetter(name: string, callback: (this: Socket) => unknown): void {
  ObjectDefineProperty(Socket.prototype, name, {
    __proto__: null,
    configurable: false,
    enumerable: true,
    get: callback,
  });
}

protoGetter('bytesRead', function bytesRead() {
  return this._handle ? this._handle.bytesRead : this[kBytesRead];
});

protoGetter('remoteAddress', function remoteAddress() {
  return this._getpeername().address;
});

protoGetter('remoteFamily', function remoteFamily() {
  return this._getpeername().family;
});

protoGetter('remotePort', function remotePort() {
  return this._getpeername().port;
});


Socket.prototype._getsockname = function() {
  // An adopted bound client pipe has no handle getsockname; its source path was
  // captured at adoption and stays authoritative across the connect reset.
  if (this[kBoundPath] !== undefined) {
    return { address: this[kBoundPath] };
  }
  if (!this._handle || !this._handle.getsockname) {
    return {};
  } else if (!this._sockname) {
    this._sockname = {};
    // FIXME(bnoordhuis) Throw when the return value is not 0?
    this._handle.getsockname(this._sockname);
  }
  return this._sockname;
};


protoGetter('localAddress', function localAddress() {
  return this._getsockname().address;
});


protoGetter('localPort', function localPort() {
  return this._getsockname().port;
});

protoGetter('localFamily', function localFamily() {
  return this._getsockname().family;
});

Socket.prototype[kAfterAsyncWrite] = function() {
  this[kLastWriteQueueSize] = 0;
};

Socket.prototype._writeGeneric = function(writev, data, encoding, cb) {
  // If we are still connecting, then buffer this for later.
  // The Writable logic will buffer up any more writes while
  // waiting for this one to be done.
  if (this.connecting) {
    this._pendingData = data;
    this._pendingEncoding = encoding;
    this.once('connect', function connect(this: Socket) {
      this.off('close', onClose);
      this._writeGeneric(writev, data, encoding, cb);
    });
    const onClose = (): void => {
      cb(new ERR_SOCKET_CLOSED_BEFORE_CONNECTION());
    };
    this.once('close', onClose);
    return;
  }
  this._pendingData = null;
  this._pendingEncoding = '';

  if (!this._handle) {
    cb(new ERR_SOCKET_CLOSED());
    return false;
  }

  this._unrefTimer();

  let req;
  if (writev)
    req = writevGeneric(this, data as WritevChunks, cb);
  else
    req = writeGeneric(this, data, encoding, cb);
  if (req.async)
    this[kLastWriteQueueSize] = req.bytes;
};


Socket.prototype._writev = function(chunks, cb) {
  this._writeGeneric(true, chunks, '', cb);
};


Socket.prototype._write = function(data, encoding, cb) {
  this._writeGeneric(false, data, encoding, cb);
};


// Legacy alias. Having this is probably being overly cautious, but it doesn't
// really hurt anyone either. This can probably be removed safely if desired.
protoGetter('_bytesDispatched', function _bytesDispatched() {
  return this._handle ? this._handle.bytesWritten : this[kBytesWritten];
});

protoGetter('bytesWritten', function bytesWritten() {
  let bytes = this._bytesDispatched;
  const data = this._pendingData;
  const encoding = this._pendingEncoding;
  const writableBuffer = this.writableBuffer;

  if (!writableBuffer)
    return undefined;

  for (const el of writableBuffer) {
    bytes += el!.chunk instanceof Buffer ?
      el!.chunk.length :
      Buffer.byteLength(el!.chunk as string, el!.encoding);
  }

  if (ArrayIsArray(data)) {
    // Was a writev, iterate over chunks to get total length
    const { allBuffers } = data as WritevChunks;
    for (let i = 0; i < data.length; i++) {
      const chunk = data[i];

      if (allBuffers || chunk instanceof Buffer)
        bytes += chunk.length;
      else
        bytes += Buffer.byteLength(chunk.chunk, chunk.encoding);
    }
  } else if (data) {
    // Writes are either a string or a Buffer.
    if (typeof data !== 'string')
      bytes += (data as Uint8Array).length;
    else
      bytes += Buffer.byteLength(data, encoding);
  }

  return bytes;
});


function checkBindError(
  err: number,
  port: number | null | undefined,
  handle: Pick<StreamHandle, 'getsockname'>,
): number {
  // EADDRINUSE may not be reported until we call listen() or connect().
  // To complicate matters, a failed bind() followed by listen() or connect()
  // will implicitly bind to a random port. Ergo, check that the socket is
  // bound to the expected port before calling listen() or connect().
  //
  // FIXME(bnoordhuis) Doesn't work for pipe handles, they don't have a
  // getsockname() method. Non-issue for now, the cluster module doesn't
  // really support pipes anyway.
  if (err === 0 && port! > 0 && handle.getsockname) {
    const out: SocketName = {};
    err = handle.getsockname(out);
    if (err === 0 && port !== out.port) {
      debug(`checkBindError, bound to ${out.port} instead of ${port}`);
      err = UV_EADDRINUSE;
    }
  }
  return err;
}


function internalConnect(
  self: Socket,
  address: string,
  port?: number,
  addressType?: number,
  localAddress?: string,
  localPort?: number,
  flags?: number,
): void {
  // TODO return promise from Socket.prototype.connect which
  // wraps _connectReq.

  assert(self.connecting);

  // Vela: a TLS handle is not bound or connected here; what is, is one of these.
  const handle = self._handle as TCP;
  let err: number | Refusal;

  if (localAddress || localPort) {
    if (addressType === 4) {
      localAddress ||= DEFAULT_IPV4_ADDR;
      err = handle.bind(localAddress, localPort!);
    } else { // addressType === 6
      localAddress ||= DEFAULT_IPV6_ADDR;
      err = handle.bind6(localAddress, localPort!, flags);
    }
    debug('connect: binding to localAddress: %s and localPort: %d (addressType: %d)',
          localAddress, localPort, addressType);

    err = checkBindError(err, localPort, handle);
    if (err) {
      const ex = new ExceptionWithHostPort(err, 'bind', localAddress, localPort);
      self.destroy(ex);
      return;
    }
  }

  debug('connect: attempting to connect to %s:%d (addressType: %d)', address, port, addressType);
  self.emit('connectionAttempt', address, port, addressType);

  if (addressType === 6 || addressType === 4) {
    if (self.blockList?.check(address, `ipv${addressType}`)) {
      self.destroy(new ERR_IP_BLOCKED(address));
      return;
    }
    const req = new TCPConnectWrap();
    req.oncomplete = afterConnect;
    req.address = address;
    req.port = port;
    req.localAddress = localAddress;
    req.localPort = localPort;
    req.addressType = addressType;

    if (addressType === 4)
      err = handle.connect(req, address, port!);
    else
      err = handle.connect6(req, address, port!);
  } else {
    const req = new PipeConnectWrap();
    req.address = address;
    req.oncomplete = afterConnect;

    err = (self._handle as Pipe).connect(req, address);
  }

  if (err) {
    const sockname = self._getsockname();
    let details: string | undefined;

    if (sockname) {
      details = sockname.address + ':' + sockname.port;
    }

    const ex = new ExceptionWithHostPort(err, 'connect', address, port, details);
    self.destroy(ex);
  } else if ((addressType === 6 || addressType === 4) && hasObserver('net')) {
    startPerf(self, kPerfHooksNetConnectContext, { type: 'net', name: 'connect', detail: { host: address, port } });
  }
}


/** What tries the addresses of a name one after the other. */
interface ConnectContext {
  socket: Socket;
  addresses: LookupAddress[];
  current: number;
  port: number;
  localPort?: number;
  timeout: number;
  flags?: number;
  [kTimeout]: VelaTimeout | null;
  errors: Error[];
}

function internalConnectMultiple(context: ConnectContext, canceled?: boolean): void {
  clearTimeout(context[kTimeout]);
  const self = context.socket;

  // We were requested to abort. Stop all operations
  if (self._aborted) {
    return;
  }

  // All connections have been tried without success, destroy with error
  if (canceled || context.current === context.addresses.length) {
    if (context.errors.length === 0) {
      self.destroy(new ERR_SOCKET_CONNECTION_TIMEOUT());
      return;
    }

    self.destroy(new NodeAggregateError(context.errors));
    return;
  }

  assert(self.connecting);

  const current = context.current++;

  if (current > 0) {
    self[kReinitializeHandle](new TCP(TCPConstants.SOCKET));
  }

  const { localPort, port, flags } = context;
  const { address, family: addressType } = context.addresses[current];
  const handle = self._handle as TCP;
  let localAddress: string | undefined;
  let err: number | Refusal;

  if (localPort) {
    if (addressType === 4) {
      localAddress = DEFAULT_IPV4_ADDR;
      err = handle.bind(localAddress, localPort);
    } else { // addressType === 6
      localAddress = DEFAULT_IPV6_ADDR;
      err = handle.bind6(localAddress, localPort, flags);
    }

    debug('connect/multiple: binding to localAddress: %s and localPort: %d (addressType: %d)',
          localAddress, localPort, addressType);

    err = checkBindError(err, localPort, handle);
    if (err) {
      ArrayPrototypePush(context.errors, new ExceptionWithHostPort(err, 'bind', localAddress, localPort));
      internalConnectMultiple(context);
      return;
    }
  }

  if (self.blockList?.check(address, `ipv${addressType}`)) {
    const ex = new ERR_IP_BLOCKED(address);
    ArrayPrototypePush(context.errors, ex);
    self.emit('connectionAttemptFailed', address, port, addressType, ex);
    internalConnectMultiple(context);
    return;
  }

  debug('connect/multiple: attempting to connect to %s:%d (addressType: %d)', address, port, addressType);
  self.emit('connectionAttempt', address, port, addressType);

  const req = new TCPConnectWrap();
  req.oncomplete = FunctionPrototypeBind(afterConnectMultiple, undefined, context, current);
  req.address = address;
  req.port = port;
  req.localAddress = localAddress;
  req.localPort = localPort;
  req.addressType = addressType;

  ArrayPrototypePush(self.autoSelectFamilyAttemptedAddresses!, `${address}:${port}`);

  if (addressType === 4) {
    err = handle.connect(req, address, port);
  } else {
    err = handle.connect6(req, address, port);
  }

  if (err) {
    const sockname = self._getsockname();
    let details: string | undefined;

    if (sockname) {
      details = sockname.address + ':' + sockname.port;
    }

    const ex = new ExceptionWithHostPort(err, 'connect', address, port, details);
    ArrayPrototypePush(context.errors, ex);

    self.emit('connectionAttemptFailed', address, port, addressType, ex);
    internalConnectMultiple(context);
    return;
  }

  if (current < context.addresses.length - 1) {
    debug('connect/multiple: setting the attempt timeout to %d ms', context.timeout);

    // If the attempt has not returned an error, start the connection timer
    context[kTimeout] = setTimeout(internalConnectMultipleTimeout, context.timeout, context, req, handle);
  }
}

Socket.prototype.connect = function(...args) {
  let normalized: NormalizedArgs<ConnectOptions>;
  // If passed an array, it's treated as an array of arguments that have
  // already been normalized (so we don't normalize more than once). This has
  // been solved before in https://github.com/nodejs/node/pull/12342, but was
  // reverted as it had unintended side effects.
  if (ArrayIsArray(args[0]) && (args[0] as Partial<NormalizedArgs<ConnectOptions>>)[normalizedArgsSymbol]) {
    normalized = args[0] as NormalizedArgs<ConnectOptions>;
  } else {
    normalized = normalizeArgs(args);
  }
  const options = normalized[0];
  const cb = normalized[1];

  if (netClientSocketChannel.hasSubscribers) {
    netClientSocketChannel.publish({
      socket: this,
    });
  }

  if (cb !== null) {
    this.once('connect', cb);
  }

  // If the parent is already connecting, do not attempt to connect again
  if (this._parent?.connecting) {
    return this;
  }

  // options.port === null will be checked later.
  if (options.port === undefined && options.path == null)
    throw new ERR_MISSING_ARGS(['options', 'port', 'path']);

  if (this.write !== Socket.prototype.write)
    this.write = Socket.prototype.write;

  if (this.destroyed) {
    this._handle = null;
    this._peername = null;
    this._sockname = null;
  }

  const { path } = options;
  // An adopted BoundSocket handle already fixes the transport; trust its type
  // rather than inferring pipe-ness from a path option on the connect call.
  // Once destroyed the adopted handle is gone (its reservation released), so
  // fall back to the path option, as for other pre-existing handles (e.g. a
  // TLSWrap) that are not transport handles.
  const pipe = this[kBoundSource] && this._handle ?
    this._handle instanceof Pipe : !!path;
  debug('pipe', pipe, path);

  if (!this._handle) {
    this._handle = pipe ?
      new Pipe(PipeConstants.SOCKET) :
      new TCP(TCPConstants.SOCKET);
    initSocketHandle(this);
  }

  this._unrefTimer();

  this.connecting = true;

  if (pipe) {
    validateString(path, 'options.path');
    defaultTriggerAsyncIdScope(
      this[async_id_symbol], internalConnect, this, path!,
    );
  } else {
    lookupAndConnect(this, options);
  }
  return this;
};

Socket.prototype[kReinitializeHandle] = function reinitializeHandle(this: Socket, handle: StreamHandle): void {
  this._handle?.close();

  this._handle = handle;
  handle[owner_symbol] = this;

  initSocketHandle(this);
};

function socketToDnsFamily(family: LookupOptions['family']): LookupOptions['family'] {
  switch (family) {
    case 'IPv4':
      return 4;
    case 'IPv6':
      return 6;
  }

  return family;
}

function lookupAndConnect(self: Socket, options: ConnectOptions): void {
  const { localAddress, localPort } = options;
  const host = options.host || 'localhost';
  let { autoSelectFamilyAttemptTimeout, autoSelectFamily } = options;

  validateStringWithoutNullBytes(host, 'options.host');

  // An adopted BoundSocket already owns the local endpoint and address family.
  if (self[kBoundSource]) {
    if (localAddress !== undefined || localPort !== undefined) {
      throw new ERR_INVALID_ARG_VALUE(
        'options',
        options,
        'localAddress and localPort cannot be used with an adopted bound socket');
    }
    autoSelectFamily = false;
  }

  if (localAddress && !isIP(localAddress)) {
    throw new ERR_INVALID_IP_ADDRESS(localAddress);
  }

  if (localPort) {
    validateNumber(localPort, 'options.localPort');
  }

  if (options.port !== undefined) {
    if (typeof options.port !== 'number' && typeof options.port !== 'string') {
      throw new ERR_INVALID_ARG_TYPE('options.port',
                                     ['number', 'string'], options.port);
    }
    validatePort(options.port);
  }
  const port = Number(options.port) | 0;


  if (autoSelectFamily != null) {
    validateBoolean(autoSelectFamily, 'options.autoSelectFamily');
  } else {
    autoSelectFamily = autoSelectFamilyDefault;
  }

  if (autoSelectFamilyAttemptTimeout != null) {
    validateInt32(autoSelectFamilyAttemptTimeout, 'options.autoSelectFamilyAttemptTimeout', 1);

    if (autoSelectFamilyAttemptTimeout < 10) {
      autoSelectFamilyAttemptTimeout = 10;
    }
  } else {
    autoSelectFamilyAttemptTimeout = autoSelectFamilyAttemptTimeoutDefault;
  }

  // If host is an IP, skip performing a lookup
  const addressType = isIP(host);
  if (addressType) {
    // An adopted BoundSocket needs no lookup: issue connect(2) in-tick so the
    // kernel-resolved concrete source address is observable synchronously.
    // Connection failures are still reported via a deferred 'error' event.
    if (self[kBoundSource]) {
      defaultTriggerAsyncIdScope(
        self[async_id_symbol],
        internalConnect,
        self, host, port, addressType, localAddress, localPort,
      );
      return;
    }
    defaultTriggerAsyncIdScope(self[async_id_symbol], process.nextTick, () => {
      if (self.connecting)
        defaultTriggerAsyncIdScope(
          self[async_id_symbol],
          internalConnect,
          self, host, port, addressType, localAddress, localPort,
        );
    });
    return;
  }

  if (options.lookup != null)
    validateFunction(options.lookup, 'options.lookup');

  const dns = lazyDns();
  const dnsopts: LookupOptions = {
    family: socketToDnsFamily(options.family),
    hints: options.hints || 0,
  };

  if (!isWindows &&
      dnsopts.family !== 4 &&
      dnsopts.family !== 6 &&
      dnsopts.hints === 0) {
    dnsopts.hints = dns.ADDRCONFIG;
  }

  debug('connect: find host', host);
  debug('connect: dns options', dnsopts);
  self._host = host;
  const lookup: Lookup = options.lookup || dns.lookup;

  if (dnsopts.family !== 4 && dnsopts.family !== 6 && !localAddress && autoSelectFamily) {
    debug('connect: autodetecting');

    dnsopts.all = true;
    defaultTriggerAsyncIdScope(self[async_id_symbol], function() {
      lookupAndConnectMultiple(
        self,
        lookup,
        host,
        options,
        dnsopts,
        port,
        localAddress,
        localPort,
        autoSelectFamilyAttemptTimeout,
      );
    });

    return;
  }

  defaultTriggerAsyncIdScope(self[async_id_symbol], function() {
    lookup(host, dnsopts, function emitLookup(err, ip, addressType) {
      self.emit('lookup', err, ip, addressType, host);

      // It's possible we were destroyed while looking this up.
      // XXX it would be great if we could cancel the promise returned by
      // the look up.
      if (!self.connecting) return;

      if (err) {
        // net.createConnection() creates a net.Socket object and immediately
        // calls net.Socket.connect() on it (that's us). There are no event
        // listeners registered yet so defer the error event to the next tick.
        process.nextTick(connectErrorNT, self, err);
      } else if ((typeof ip !== 'string') || !isIP(ip)) {
        err = new ERR_INVALID_IP_ADDRESS(ip);
        process.nextTick(connectErrorNT, self, err);
      } else if (addressType !== 4 && addressType !== 6) {
        err = new ERR_INVALID_ADDRESS_FAMILY(addressType,
                                             options.host,
                                             options.port);
        process.nextTick(connectErrorNT, self, err);
      } else {
        self._unrefTimer();
        defaultTriggerAsyncIdScope(
          self[async_id_symbol],
          internalConnect,
          self, ip, port, addressType, localAddress, localPort,
        );
      }
    });
  });
}

function lookupAndConnectMultiple(
  self: Socket,
  lookup: Lookup,
  host: string,
  options: ConnectOptions,
  dnsopts: LookupOptions,
  port: number,
  localAddress: string | undefined,
  localPort: number | undefined,
  timeout: number,
): void {
  defaultTriggerAsyncIdScope(self[async_id_symbol], function emitLookup() {
    lookup(host, dnsopts, function emitLookup(err, found) {
      const addresses = found as LookupAddress[];
      // It's possible we were destroyed while looking this up.
      // XXX it would be great if we could cancel the promise returned by
      // the look up.
      if (!self.connecting) {
        return;
      } else if (err) {
        self.emit('lookup', err, undefined, undefined, host);

        // net.createConnection() creates a net.Socket object and immediately
        // calls net.Socket.connect() on it (that's us). There are no event
        // listeners registered yet so defer the error event to the next tick.
        process.nextTick(connectErrorNT, self, err);
        return;
      }

      // Filter addresses by only keeping the one which are either IPv4 or IPV6.
      // The first valid address determines which group has preference on the
      // alternate family sorting which happens later.
      const validAddresses: [LookupAddress[], LookupAddress[]] = [[], []];
      const validIps: [string[], string[]] = [[], []];
      let destinations: { 4: 0 | 1; 6: 0 | 1 } | undefined;
      for (let i = 0, l = addresses.length; i < l; i++) {
        const address = addresses[i];
        const { address: ip, family: addressType } = address;
        self.emit('lookup', err, ip, addressType, host);
        // It's possible we were destroyed while looking this up.
        if (!self.connecting) {
          return;
        }
        if (isIP(ip) && (addressType === 4 || addressType === 6)) {
          destinations ||= addressType === 6 ? { 6: 0, 4: 1 } : { 4: 0, 6: 1 };

          const destination = destinations[addressType];

          // Only try an address once
          if (!ArrayPrototypeIncludes(validIps[destination], ip)) {
            ArrayPrototypePush(validAddresses[destination], address);
            ArrayPrototypePush(validIps[destination], ip);
          }
        }
      }


      // When no AAAA or A records are available, fail on the first one
      if (!validAddresses[0].length && !validAddresses[1].length) {
        const { address: firstIp, family: firstAddressType } = addresses[0];

        if (!isIP(firstIp)) {
          err = new ERR_INVALID_IP_ADDRESS(firstIp);
          process.nextTick(connectErrorNT, self, err);
        } else if (firstAddressType !== 4 && firstAddressType !== 6) {
          err = new ERR_INVALID_ADDRESS_FAMILY(firstAddressType,
                                               options.host,
                                               options.port);
          process.nextTick(connectErrorNT, self, err);
        }

        return;
      }

      // Sort addresses alternating families
      const toAttempt: LookupAddress[] = [];
      for (let i = 0, l = MathMax(validAddresses[0].length, validAddresses[1].length); i < l; i++) {
        if (i in validAddresses[0]) {
          ArrayPrototypePush(toAttempt, validAddresses[0][i]);
        }
        if (i in validAddresses[1]) {
          ArrayPrototypePush(toAttempt, validAddresses[1][i]);
        }
      }

      if (toAttempt.length === 1) {
        debug('connect/multiple: only one address found, switching back to single connection');
        const { address: ip, family: addressType } = toAttempt[0];

        self._unrefTimer();
        defaultTriggerAsyncIdScope(
          self[async_id_symbol],
          internalConnect,
          self,
          ip,
          port,
          addressType,
          localAddress,
          localPort,
        );

        return;
      }

      self.autoSelectFamilyAttemptedAddresses = [];
      debug('connect/multiple: will try the following addresses', toAttempt);

      const context: ConnectContext = {
        socket: self,
        addresses: toAttempt,
        current: 0,
        port,
        localPort,
        timeout,
        [kTimeout]: null,
        errors: [],
      };

      self._unrefTimer();
      defaultTriggerAsyncIdScope(self[async_id_symbol], internalConnectMultiple, context);
    });
  });
}

function connectErrorNT(self: Socket, err: Error): void {
  self.destroy(err);
}


Socket.prototype.ref = function() {
  if (!this._handle) {
    this.once('connect', this.ref);
    return this;
  }

  if (typeof this._handle.ref === 'function') {
    this._handle.ref();
  }

  return this;
};


Socket.prototype.unref = function() {
  if (!this._handle) {
    this.once('connect', this.unref);
    return this;
  }

  if (typeof this._handle.unref === 'function') {
    this._handle.unref();
  }

  return this;
};


function afterConnect(
  status: number,
  handle: StreamHandle,
  req: ConnectWrap,
  readable: boolean,
  writable: boolean,
): void {
  const self = handle[owner_symbol] as Socket;

  // Callback may come after call to destroy
  if (self.destroyed) {
    return;
  }

  debug('afterConnect');

  assert(self.connecting);
  self.connecting = false;
  self._sockname = null;
  const connected = self._handle!;

  if (status === 0) {
    if (self.readable && !readable) {
      self.push(null);
      self.read();
    }
    if (self.writable && !writable) {
      self.end();
    }
    self._unrefTimer();

    if (self[kSetNoDelay] && connected.setNoDelay) {
      connected.setNoDelay(true);
    }

    if (self[kSetKeepAlive] && connected.setKeepAlive) {
      connected.setKeepAlive(true, self[kSetKeepAliveInitialDelay],
                             self[kSetKeepAliveInterval],
                             self[kSetKeepAliveCount]);
    }

    if (self[kSetTOS] !== undefined && connected.setTypeOfService) {
      const err = connected.setTypeOfService(self[kSetTOS]);
      // On Windows, setting TOS is best-effort. If it fails, we shouldn't destroy
      // the connection or emit an error, as the socket is otherwise healthy.
      if (err && err !== UV_EBADF && !isWindows) {
        self.emit('error', new ErrnoException(err, 'setTypeOfService'));
      }
    }

    self.emit('connect');
    self.emit('ready');

    // Start the first read, or get an immediate EOF.
    // this doesn't actually consume any bytes, because len=0.
    if (readable && !self.isPaused())
      self.read(0);
    if (self[kPerfHooksNetConnectContext] && hasObserver('net')) {
      stopPerf(self, kPerfHooksNetConnectContext);
    }
  } else {
    let details: string | undefined;
    if (req.localAddress && req.localPort) {
      details = req.localAddress + ':' + req.localPort;
    }
    const ex = new ExceptionWithHostPort(status,
                                         'connect',
                                         req.address,
                                         req.port,
                                         details);
    if (details) {
      ex.localAddress = req.localAddress;
      ex.localPort = req.localPort;
    }

    self.emit('connectionAttemptFailed', req.address, req.port, req.addressType, ex);
    self.destroy(ex);
  }
}

function addClientAbortSignalOption(self: Socket, signal: AbortSignal): void {
  validateAbortSignal(signal, 'options.signal');
  let disposable: Disposable | undefined;

  function onAbort(): void {
    disposable?.[SymbolDispose]();
    self._aborted = true;
  }

  if (signal.aborted) {
    process.nextTick(onAbort);
  } else {
    process.nextTick(() => {
      disposable = addAbortListener(signal, onAbort);
    });
  }
}

function createConnectionError(req: ConnectWrap, status: number): ExceptionWithHostPort {
  let details;

  if (req.localAddress && req.localPort) {
    details = req.localAddress + ':' + req.localPort;
  }

  const ex = new ExceptionWithHostPort(status,
                                       'connect',
                                       req.address,
                                       req.port,
                                       details);
  if (details) {
    ex.localAddress = req.localAddress;
    ex.localPort = req.localPort;
  }

  return ex;
}

function afterConnectMultiple(
  context: ConnectContext,
  current: number,
  status: number,
  handle: StreamHandle,
  req: ConnectWrap,
  readable: boolean,
  writable: boolean,
): void {
  debug('connect/multiple: connection attempt to %s:%s completed with status %s', req.address, req.port, status);

  // Make sure another connection is not spawned
  clearTimeout(context[kTimeout]);

  // One of the connection has completed and correctly dispatched but after timeout, ignore this one
  if (status === 0 && current !== context.current - 1) {
    debug('connect/multiple: ignoring successful but timedout connection to %s:%s', req.address, req.port);
    handle.close();
    return;
  }

  const self = context.socket;

  // Some error occurred, add to the list of exceptions
  if (status !== 0) {
    const ex = createConnectionError(req, status);
    ArrayPrototypePush(context.errors, ex);

    self.emit('connectionAttemptFailed', req.address, req.port, req.addressType, ex);

    // Try the next address, unless we were aborted
    if (context.socket.connecting) {
      internalConnectMultiple(context, status === UV_ECANCELED);
    }

    return;
  }

  if (hasObserver('net')) {
    startPerf(
      self,
      kPerfHooksNetConnectContext,
      { type: 'net', name: 'connect', detail: { host: req.address, port: req.port } },
    );
  }

  afterConnect(status, self._handle!, req, readable, writable);
}

function internalConnectMultipleTimeout(context: ConnectContext, req: ConnectWrap, handle: StreamHandle): void {
  debug('connect/multiple: connection to %s:%s timed out', req.address, req.port);
  context.socket.emit('connectionAttemptTimeout', req.address, req.port, req.addressType);

  req.oncomplete = undefined;
  ArrayPrototypePush(context.errors, createConnectionError(req, UV_ETIMEDOUT));
  handle.close();

  // Try the next address, unless we were aborted
  if (context.socket.connecting) {
    internalConnectMultiple(context);
  }
}

function addServerAbortSignalOption(self: Server, options: ListenOptions | undefined): void {
  if (options?.signal === undefined) {
    return;
  }
  validateAbortSignal(options.signal, 'options.signal');
  const { signal } = options;
  const onAborted = (): void => {
    self.close();
  };
  if (signal.aborted) {
    process.nextTick(onAborted);
  } else {
    const disposable = addAbortListener(signal, onAborted);
    self.once('close', disposable[SymbolDispose]);
  }
}

const Server: ServerConstructor = function(
  this: Server,
  options?: ServerOptions | ConnectionListener | null,
  connectionListener?: ConnectionListener,
): Server | void {
  if (!(this instanceof Server))
    return new Server(options, connectionListener);

  FunctionPrototypeCall(EventEmitter, this);

  if (typeof options === 'function') {
    connectionListener = options;
    options = kEmptyObject;
    this.on('connection', connectionListener);
  } else if (options == null || typeof options === 'object') {
    options = { ...options };

    if (typeof connectionListener === 'function') {
      this.on('connection', connectionListener);
    }
  } else {
    throw new ERR_INVALID_ARG_TYPE('options', 'Object', options);
  }
  if (options.keepAliveInitialDelay !== undefined) {
    validateNumber(
      options.keepAliveInitialDelay, 'options.keepAliveInitialDelay',
    );

    if (options.keepAliveInitialDelay < 0) {
      options.keepAliveInitialDelay = 0;
    }
  }
  if (options.highWaterMark !== undefined) {
    validateNumber(
      options.highWaterMark, 'options.highWaterMark',
    );

    if (options.highWaterMark < 0) {
      options.highWaterMark = getDefaultHighWaterMark();
    }
  }

  this._connections = 0;

  this[async_id_symbol] = -1;
  this._handle = null;
  this._usingWorkers = false;
  this._workers = [];
  this._unref = false;
  this._listeningId = 1;

  this.allowHalfOpen = options.allowHalfOpen || false;
  this.pauseOnConnect = !!options.pauseOnConnect;
  this.noDelay = Boolean(options.noDelay);
  this.keepAlive = Boolean(options.keepAlive);
  this.keepAliveInitialDelay = ~~(options.keepAliveInitialDelay! / 1000);
  this.highWaterMark = options.highWaterMark ?? getDefaultHighWaterMark();
  if (options.blockList) {
    if (!lazyBlockList().isBlockList(options.blockList)) {
      throw new ERR_INVALID_ARG_TYPE('options.blockList', 'net.BlockList', options.blockList);
    }
    this.blockList = options.blockList;
  }
} as ServerConstructor;
ObjectSetPrototypeOf(Server.prototype, EventEmitter.prototype);
ObjectSetPrototypeOf(Server, EventEmitter);


function toNumber(x: unknown): number | false {
  const number = Number(x);
  return number >= 0 ? number : false;
}

// Returns handle if it can be created, or error code if it can't
function createServerHandle(
  address: string | null,
  port: number | null,
  addressType?: number | null,
  fd?: number,
  flags?: number,
): TCP | Pipe | number {
  let err = 0;
  // Assign handle in listen, and clean up if bind or listen fails
  let handle: TCP | Pipe;

  let isTCP = false;
  if (typeof fd === 'number' && fd >= 0) {
    try {
      handle = createHandle(fd, true);
    } catch (e) {
      // Not a fd we can listen on.  This will trigger an error.
      debug('listen invalid fd=%d:', fd, (e as Error).message);
      return UV_EINVAL;
    }

    err = handle.open(fd);
    if (err)
      return err;

    assert(!address && !port);
  } else if (port === -1 && addressType === -1) {
    handle = new Pipe(PipeConstants.SERVER);
  } else {
    handle = new TCP(TCPConstants.SERVER);
    isTCP = true;
  }

  if (address || port || isTCP) {
    debug('bind to', address || 'any');
    if (!address) {
      // Try binding to ipv6 first
      err = (handle as TCP).bind6(DEFAULT_IPV6_ADDR, port!, flags);
      if (err) {
        handle.close();
        // Fallback to ipv4
        return createServerHandle(DEFAULT_IPV4_ADDR, port, undefined, undefined, flags);
      }
    } else if (addressType === 6) {
      err = (handle as TCP).bind6(address, port!, flags);
    } else {
      err = (handle as TCP).bind(address, port!, flags);
    }
  }

  if (err) {
    handle.close();
    return err;
  }

  return handle;
}

function setupListenHandle(
  this: Server,
  address: string | null,
  port: number | null,
  addressType: number | null,
  backlog: number | false,
  fd?: number,
  flags?: number,
): void {
  debug('setupListenHandle', address, port, addressType, backlog, fd);

  // If there is not yet a handle, we need to create one and bind.
  // In the case of a server sent via IPC, we don't need to do this.
  if (this._handle) {
    debug('setupListenHandle: have a handle already');
  } else {
    debug('setupListenHandle: create a handle');

    let rval: TCP | Pipe | number | null = null;

    // Try to bind to the unspecified IPv6 address, see if IPv6 is available
    if (!address && typeof fd !== 'number') {
      rval = createServerHandle(DEFAULT_IPV6_ADDR, port, 6, fd, flags);

      if (typeof rval === 'number') {
        rval = null;
        address = DEFAULT_IPV4_ADDR;
        addressType = 4;
      } else {
        address = DEFAULT_IPV6_ADDR;
        addressType = 6;
      }
    }

    if (rval === null)
      rval = createServerHandle(address, port, addressType, fd, flags);

    if (typeof rval === 'number') {
      const error = new UVExceptionWithHostPort(rval, 'listen', address, port);

      if (netServerListen.hasSubscribers) {
        netServerListen.error.publish({ server: this, error });
      }

      process.nextTick(emitErrorNT, this, error);
      return;
    }
    this._handle = rval;
  }

  const handle = this._handle!;
  this[async_id_symbol] = getNewAsyncId(handle);
  handle.onconnection = onconnection;
  handle[owner_symbol] = this;

  // Use a backlog of 512 entries. We pass 511 to the listen() call because
  // the kernel does: backlogsize = roundup_pow_of_two(backlogsize + 1);
  // which will thus give us a backlog of 512 entries.
  const err = handle.listen(backlog || 511);

  if (err) {
    const ex = new UVExceptionWithHostPort(err, 'listen', address, port);
    handle.close();
    this._handle = null;

    if (netServerListen.hasSubscribers) {
      netServerListen.error.publish({ server: this, error: ex });
    }

    defaultTriggerAsyncIdScope(this[async_id_symbol],
                               process.nextTick,
                               emitErrorNT,
                               this,
                               ex);
    return;
  }

  if (netServerListen.hasSubscribers) {
    netServerListen.asyncEnd.publish({ server: this });
  }

  // Generate connection key, this should be unique to the connection
  this._connectionKey = addressType + ':' + address + ':' + port;

  // Unref the handle if the server was unref'ed prior to listening
  if (this._unref)
    this.unref();

  defaultTriggerAsyncIdScope(this[async_id_symbol],
                             process.nextTick,
                             emitListeningNT,
                             this);
}

Server.prototype._listen2 = setupListenHandle;  // legacy alias

function emitErrorNT(self: Server, err: Error): void {
  self.emit('error', err);
}


function emitListeningNT(self: Server): void {
  // Ensure handle hasn't closed
  if (self._handle) {
    self.emit('listening');
  }
}


/** What a cluster's worker asks its primary to listen on. */
interface ClusterServerQuery {
  address: string | null;
  port: number | null;
  addressType: number | null;
  fd?: number;
  flags?: number;
  backlog: number | false;
  readableAll?: boolean;
  writableAll?: boolean;
}

function listenInCluster(
  server: Server,
  address: string | null,
  port: number | null,
  addressType: number | null,
  backlog: number | false,
  fd?: number,
  exclusive?: boolean,
  flags?: number,
  options?: Pick<ListenOptions, 'readableAll' | 'writableAll'>,
): void {
  exclusive = !!exclusive;

  cluster ??= (require('node:cluster') as typeof import('node:cluster')).default;

  if (cluster.isPrimary || exclusive) {
    // Will create a new handle
    // _listen2 sets up the listened handle, it is still named like this
    // to avoid breaking code that wraps this method
    server._listen2(address, port, addressType, backlog, fd, flags);
    return;
  }

  const serverQuery: ClusterServerQuery = {
    address: address,
    port: port,
    addressType: addressType,
    fd: fd,
    flags,
    backlog,
    ...options,
  };
  const listeningId = server._listeningId;
  // Get the primary's server handle, and listen on it
  cluster._getServer!(server, serverQuery, listenOnPrimaryHandle);
  function listenOnPrimaryHandle(err: number, handle: ListenHandle | null): void {
    if (listeningId !== server._listeningId) {
      handle!.close();
      return;
    }
    err = checkBindError(err, port, handle!);

    if (err) {
      const ex = new ExceptionWithHostPort(err, 'bind', address, port);
      server.emit('error', ex);
      return;
    }
    // If there was a handle, just close it to avoid fd leak
    // but it doesn't look like that's going to happen right now
    if (server._handle) {
      server._handle.close();
    }
    // Reuse primary's server handle
    server._handle = handle;
    // _listen2 sets up the listened handle, it is still named like this
    // to avoid breaking code that wraps this method
    server._listen2(address, port, addressType, backlog, fd, flags);
  }
}


Server.prototype.listen = function(...args) {
  const normalized = normalizeArgs<ListenOptions>(args);
  let options = normalized[0];
  const cb = normalized[1];

  if (this._handle) {
    throw new ERR_SERVER_ALREADY_LISTEN();
  }

  if (netServerListen.hasSubscribers) {
    netServerListen.asyncStart.publish({ server: this, options });
  }

  if (cb !== null) {
    this.once('listening', cb);
  }
  const backlogFromArgs =
    // (handle, backlog) or (path, backlog) or (port, backlog)
    toNumber(args.length > 1 && args[1]) ||
    toNumber(args.length > 2 && args[2]);  // (port, host, backlog)

  // (boundSocket[, ...]) or ({ handle: boundSocket }[, ...]): adopt the bound
  // handle, transferring ownership so the BoundSocket can no longer close it.
  let boundSocket: BoundSocket | null = null;
  if (options instanceof BoundSocket) {
    boundSocket = options;
  } else if (options.handle instanceof BoundSocket) {
    boundSocket = options.handle;
  }
  if (boundSocket !== null) {
    const boundPath = boundSocket[kBoundSocketPath];
    this._handle = boundSocket[kBoundSocketConsume]();
    // A pipe-backed handle reports its path via Server.address().
    if (boundPath !== undefined) {
      this._pipeName = boundPath;
    }
    this[async_id_symbol] = getNewAsyncId(this._handle);
    this._listeningId++;
    listenInCluster(this, null, -1, -1, backlogFromArgs, undefined, true);
    return this;
  }
  options = (options._handle || options.handle || options) as ListenOptions;
  const flags = getFlags(options);
  //  Refresh the id to make the previous call invalid
  this._listeningId++;
  // (handle[, backlog][, cb]) where handle is an object with a handle
  if (options instanceof TCP) {
    this._handle = options;
    this[async_id_symbol] = getNewAsyncId(this._handle);
    listenInCluster(this, null, -1, -1, backlogFromArgs, undefined, true);
    return this;
  }
  addServerAbortSignalOption(this, options);
  // (handle[, backlog][, cb]) where handle is an object with a fd
  if (typeof options.fd === 'number' && options.fd >= 0) {
    listenInCluster(this, null, null, null, backlogFromArgs, options.fd);
    return this;
  }

  // ([port][, host][, backlog][, cb]) where port is omitted,
  // that is, listen(), listen(null), listen(cb), or listen(null, cb)
  // or (options[, cb]) where options.port is explicitly set as undefined or
  // null, bind to an arbitrary unused port
  if (args.length === 0 || typeof args[0] === 'function' ||
      (options.port === undefined && 'port' in options) ||
      options.port === null) {
    options.port = 0;
  }
  // ([port][, host][, backlog][, cb]) where port is specified
  // or (options[, cb]) where options.port is specified
  // or if options.port is normalized as 0 before
  let backlog: number | false;
  if (typeof options.port === 'number' || typeof options.port === 'string') {
    validatePort(options.port, 'options.port');
    backlog = options.backlog || backlogFromArgs;
    if (options.reusePort === true) {
      options.exclusive = true;
    }
    // start TCP server listening on host:port
    if (options.host) {
      lookupAndListen(this, Number(options.port) | 0, options.host, backlog,
                      options.exclusive, flags);
    } else { // Undefined host, listens on unspecified address
      // Default addressType 4 will be used to search for primary server
      listenInCluster(this, null, Number(options.port) | 0, 4,
                      backlog, undefined, options.exclusive, flags);
    }
    return this;
  }

  // (path[, backlog][, cb]) or (options[, cb])
  // where path or options.path is a UNIX domain socket or Windows pipe
  if (options.path && isPipeName(options.path)) {
    // We can not call fchmod on abstract unix socket
    if (options.path[0] === '\0' &&
        (options.readableAll || options.writableAll)) {
      const msg = 'can not set readableAll or writableAllt to true when path is abstract unix socket';
      throw new ERR_INVALID_ARG_VALUE('options', options, msg);
    }
    const pipeName = this._pipeName = options.path;
    backlog = options.backlog || backlogFromArgs;
    listenInCluster(this,
                    pipeName,
                    -1,
                    -1,
                    backlog,
                    undefined,
                    options.exclusive,
                    undefined,
                    {
                      readableAll: options.readableAll,
                      writableAll: options.writableAll,
                    });

    if (!this._handle) {
      // Failed and an error shall be emitted in the next tick.
      // Therefore, we directly return.
      return this;
    }

    let mode = 0;
    if (options.readableAll === true)
      mode |= PipeConstants.UV_READABLE;
    if (options.writableAll === true)
      mode |= PipeConstants.UV_WRITABLE;
    if (mode !== 0) {
      const pipe: Pipe = this._handle as Pipe;
      const err = pipe.fchmod(mode);
      if (err) {
        pipe.close();
        this._handle = null;
        throw new ErrnoException(err, 'uv_pipe_chmod');
      }
    }
    return this;
  }

  if (!(('port' in options) || ('path' in options))) {
    throw new ERR_INVALID_ARG_VALUE('options', options,
                                    'must have the property "port" or "path"');
  }

  throw new ERR_INVALID_ARG_VALUE('options', options);
};

function isIpv6LinkLocal(ip: string): boolean {
  if (!isIPv6(ip)) { return false; }

  // Vela: of the address only its first 16 bits are read, which are 0 when it begins with `::`.
  const colon = StringPrototypeIndexOf(ip, ':');
  const first = colon === 0 ? 0 : NumberParseInt(StringPrototypeSlice(ip, 0, colon), 16);

  // The link-local prefix is `1111111010`, which in hexadecimal is `fe80`
  return (first & 0xffc0) === 0xfe80;
}

function filterOnlyValidAddress(addresses: LookupAddress[]): LookupAddress {
  // Return the first non IPV6 link-local address if present
  for (const address of addresses) {
    if (!isIpv6LinkLocal(address.address)) {
      return address;
    }
  }

  // Otherwise return the first address
  return addresses[0];
}

function lookupAndListen(
  self: Server,
  port: number,
  address: string,
  backlog: number | false,
  exclusive: boolean | undefined,
  flags: number,
): void {
  const lookup: Lookup = lazyDns().lookup;
  const listeningId = self._listeningId;

  lookup(address, { all: true }, (err, addresses) => {
    if (listeningId !== self._listeningId) {
      return;
    }
    if (err) {
      self.emit('error', err);
    } else {
      const validAddress = filterOnlyValidAddress(addresses as LookupAddress[]);
      const family = validAddress?.family || 4;

      listenInCluster(self, validAddress.address, port, family,
                      backlog, undefined, exclusive, flags);
    }
  });
}

ObjectDefineProperty(Server.prototype, 'listening', {
  __proto__: null,
  get: function(this: Server) {
    return !!this._handle;
  },
  configurable: true,
  enumerable: true,
});

Server.prototype.address = function() {
  if (this._handle?.getsockname) {
    const out: SocketName = {};
    const err = this._handle.getsockname(out);
    if (err) {
      throw new ErrnoException(err, 'address');
    }
    return out as AddressInfo;
  } else if (this._pipeName) {
    return this._pipeName;
  }
  return null;
};

/** The two ends of a connection, as `drop` tells them. */
interface DropData {
  __proto__: null;
  localAddress?: string;
  localPort?: number;
  localFamily?: string;
  remoteAddress?: string;
  remotePort?: number;
  remoteFamily?: string;
}

function onconnection(this: LibuvStreamWrap, err: number, client?: LibuvStreamWrap): void {
  const handle = this;
  const self = handle[owner_symbol] as Server;

  debug('onconnection');

  if (err) {
    self.emit('error', new ErrnoException(err, 'accept'));
    return;
  }
  const clientHandle: StreamHandle = client!;

  if (self.maxConnections != null && self._connections >= self.maxConnections) {
    if (clientHandle.getsockname || clientHandle.getpeername) {
      const data: DropData = { __proto__: null };
      if (clientHandle.getsockname) {
        const localInfo: SocketName & { __proto__: null } = { __proto__: null };
        clientHandle.getsockname(localInfo);
        data.localAddress = localInfo.address;
        data.localPort = localInfo.port;
        data.localFamily = localInfo.family;
      }
      if (clientHandle.getpeername) {
        const remoteInfo: SocketName & { __proto__: null } = { __proto__: null };
        clientHandle.getpeername(remoteInfo);
        data.remoteAddress = remoteInfo.address;
        data.remotePort = remoteInfo.port;
        data.remoteFamily = remoteInfo.family;
      }
      self.emit('drop', data);
    } else {
      self.emit('drop');
    }
    clientHandle.close();
    return;
  }
  if (self.blockList && typeof clientHandle.getpeername === 'function') {
    const remoteInfo: SocketName & { __proto__: null } = { __proto__: null };
    clientHandle.getpeername(remoteInfo);
    const addressType = isIP(remoteInfo.address);
    if (addressType && self.blockList.check(remoteInfo.address!, `ipv${addressType}`)) {
      clientHandle.close();
      return;
    }
  }
  const socket = new Socket({
    handle: clientHandle,
    allowHalfOpen: self.allowHalfOpen,
    pauseOnCreate: self.pauseOnConnect,
    readable: true,
    writable: true,
    readableHighWaterMark: self.highWaterMark,
    writableHighWaterMark: self.highWaterMark,
  });

  if (self.noDelay && clientHandle.setNoDelay) {
    socket[kSetNoDelay] = true;
    clientHandle.setNoDelay(true);
  }
  if (self.keepAlive && clientHandle.setKeepAlive) {
    socket[kSetKeepAlive] = true;
    socket[kSetKeepAliveInitialDelay] = self.keepAliveInitialDelay;
    clientHandle.setKeepAlive(true, self.keepAliveInitialDelay);
  }

  self._connections++;
  socket.server = self;
  socket._server = self;
  self.emit('connection', socket);
  if (netServerSocketChannel.hasSubscribers) {
    netServerSocketChannel.publish({
      socket,
    });
  }
}

/** Gets the number of concurrent connections on the server */
Server.prototype.getConnections = function(cb) {
  const self = this;

  function end(err: Error | null, connections?: number): void {
    defaultTriggerAsyncIdScope(self[async_id_symbol], () => process.nextTick(cb, err, connections));
  }

  if (!this._usingWorkers) {
    end(null, this._connections);
    return this;
  }

  // Poll workers
  let left = this._workers.length;
  let total = this._connections;

  function oncount(err: Error | null, count: number): void {
    if (err) {
      left = -1;
      return end(err);
    }

    total += count;
    if (--left === 0) return end(null, total);
  }

  for (let n = 0; n < this._workers.length; n++) {
    this._workers[n].getConnections(oncount);
  }

  return this;
};


Server.prototype.close = function(this: Server, cb?: (err?: Error) => void): Server {
  this._listeningId++;
  if (typeof cb === 'function') {
    if (!this._handle) {
      this.once('close', function close() {
        cb(new ERR_SERVER_NOT_RUNNING());
      });
    } else {
      this.once('close', cb);
    }
  }

  if (this._handle) {
    this._handle.close();
    this._handle = null;
  }

  if (this._usingWorkers) {
    let left = this._workers.length;
    const onWorkerClose = (): void => {
      if (--left !== 0) return;

      this._connections = 0;
      this._emitCloseIfDrained();
    };

    // Increment connections to be sure that, even if all sockets will be closed
    // during polling of workers, `close` event will be emitted only once.
    this._connections++;

    // Poll workers
    for (let n = 0; n < this._workers.length; n++)
      this._workers[n].close(onWorkerClose);
  } else {
    this._emitCloseIfDrained();
  }

  return this;
};

Server.prototype[SymbolAsyncDispose] = async function() {
  if (!this._handle) {
    return;
  }
  await FunctionPrototypeCall(promisify(this.close), this);
};

Server.prototype._emitCloseIfDrained = function() {
  debug('SERVER _emitCloseIfDrained');

  if (this._handle || this._connections) {
    debug('SERVER handle? %j   connections? %d',
          !!this._handle, this._connections);
    return;
  }

  defaultTriggerAsyncIdScope(this[async_id_symbol],
                             process.nextTick,
                             emitCloseNT,
                             this);
};


function emitCloseNT(self: Socket | Server): void {
  debug('SERVER: emit close');
  self.emit('close');
}


Server.prototype[EventEmitter.captureRejectionSymbol] = function(
  this: Server, err: unknown, event: string | symbol, ...args: unknown[]): void {

  switch (event) {
    case 'connection':
      (args[0] as Socket).destroy(err);
      break;
    default:
      this.emit('error', err);
  }
};


// Legacy alias on the C++ wrapper object. This is not public API, so we may
// want to runtime-deprecate it at some point. There's no hurry, though.
ObjectDefineProperty(TCP.prototype, 'owner', {
  __proto__: null,
  get(this: TCP): object | null { return this[owner_symbol]; },
  set(this: TCP, v: object | null) { this[owner_symbol] = v; },
});

ObjectDefineProperty(Socket.prototype, '_handle', {
  __proto__: null,
  get(this: Socket): StreamHandle | null { return this[kHandle]; },
  set(this: Socket, v: StreamHandle | null) { this[kHandle] = v; },
});

Server.prototype._setupWorker = function(socketList) {
  this._usingWorkers = true;
  this._workers.push(socketList);
  socketList.once('exit', (socketList: SocketList) => {
    const index = ArrayPrototypeIndexOf(this._workers, socketList);
    this._workers.splice(index, 1);
  });
};

Server.prototype.ref = function() {
  this._unref = false;

  if (this._handle)
    this._handle.ref();

  return this;
};

Server.prototype.unref = function() {
  this._unref = true;

  if (this._handle)
    this._handle.unref();

  return this;
};

const net = {
  _createServerHandle: createServerHandle,
  _normalizeArgs: normalizeArgs,
  _TransferredBoundSocket,
  get BlockList(): typeof BlockListInstance {
    return lazyBlockList();
  },
  get SocketAddress(): typeof import('node:internal/socketaddress').SocketAddress {
    SocketAddress ??=
      (require('node:internal/socketaddress') as typeof import('node:internal/socketaddress')).SocketAddress;
    return SocketAddress;
  },
  BoundSocket,
  connect,
  createConnection: connect,
  createServer,
  isIP: isIP,
  isIPv4: isIPv4,
  isIPv6: isIPv6,
  Server,
  Socket,
  Stream: Socket, // Legacy naming
  getDefaultAutoSelectFamily,
  setDefaultAutoSelectFamily,
  getDefaultAutoSelectFamilyAttemptTimeout,
  setDefaultAutoSelectFamilyAttemptTimeout,
};

export default net;
export { net as 'module.exports' };
export {
  _TransferredBoundSocket,
  normalizeArgs as _normalizeArgs,
  BoundSocket,
  connect,
  connect as createConnection,
  createServer,
  isIP,
  isIPv4,
  isIPv6,
  Server,
  Socket,
  Socket as Stream,
  getDefaultAutoSelectFamily,
  setDefaultAutoSelectFamily,
  getDefaultAutoSelectFamilyAttemptTimeout,
  setDefaultAutoSelectFamilyAttemptTimeout,
};
export type { AddressInfo, ClusterServerQuery, ConnectOptions, ListenHandle, ListenOptions, ServerOptions, SocketList, SocketOptions };
