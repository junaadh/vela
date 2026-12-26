// Ported from Node.js v26.12.1, lib/dgram.js and lib/internal/dgram.js
// (MIT: see crates/vela-node/LICENSE). The socket and its handle's making live here.
// `node:dgram` re-exports the public surface.

import EventEmitter from 'node:events';
import { Buffer } from 'node:buffer';
import dc from 'node:diagnostics_channel';
import type dnsModule from 'node:dns';
import type { AbortSignal } from 'node:internal/abort_controller';
import { defaultTriggerAsyncIdScope, symbols } from 'node:internal/async_hooks';
import type { BlockList } from 'node:internal/blocklist';
import { ErrnoException, ExceptionWithHostPort, codes } from 'node:internal/errors';
import { addAbortListener } from 'node:internal/events/abort_listener';
import { isIP } from 'node:internal/net';
import { guessHandleType, kEmptyObject, promisify } from 'node:internal/util';
import { isArrayBufferView } from 'node:internal/util/types';
import {
  isInt32,
  validateAbortSignal,
  validateFunction,
  validateNumber,
  validateObject,
  validatePort,
  validateString,
  validateUint32,
} from 'node:internal/validators';
import { UV_EINVAL } from 'node:internal/uv';
import { UDP, SendWrap, constants as udpConstants } from 'vela:node/udp_wrap';
import type { Refusal } from 'vela:node/refusal';

const {
  ArrayIsArray,
  ArrayPrototypePush,
  FunctionPrototypeBind,
  FunctionPrototypeCall,
  ObjectDefineProperty,
  SymbolAsyncDispose,
  Symbol,
} = primordials;
const SymbolDispose: typeof Symbol.dispose = primordials.SymbolDispose;

const {
  ERR_BUFFER_OUT_OF_BOUNDS,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_FD_TYPE,
  ERR_IP_BLOCKED,
  ERR_MISSING_ARGS,
  ERR_SOCKET_ALREADY_BOUND,
  ERR_SOCKET_BAD_BUFFER_SIZE,
  ERR_SOCKET_BAD_TYPE,
  ERR_SOCKET_BUFFER_SIZE,
  ERR_SOCKET_DGRAM_IS_CONNECTED,
  ERR_SOCKET_DGRAM_NOT_CONNECTED,
  ERR_SOCKET_DGRAM_NOT_RUNNING,
} = codes;

const async_id_symbol: typeof symbols.async_id_symbol = symbols.async_id_symbol;
const owner_symbol: typeof symbols.owner_symbol = symbols.owner_symbol;

// `os.constants.UV_UDP_REUSEADDR`, which is libuv's.
const { UV_UDP_IPV6ONLY, UV_UDP_REUSEADDR, UV_UDP_REUSEPORT } = udpConstants;

const udpSocketChannel = dc.channel('udp.socket');

const BIND_STATE_UNBOUND = 0;
const BIND_STATE_BINDING = 1;
const BIND_STATE_BOUND = 2;

const CONNECT_STATE_DISCONNECTED = 0;
const CONNECT_STATE_CONNECTING = 1;
const CONNECT_STATE_CONNECTED = 2;

const RECV_BUFFER = true;
const SEND_BUFFER = false;

const kStateSymbol: unique symbol = Symbol('state symbol') as typeof kStateSymbol;

type Family = 4 | 6;
type LookupCallback = (error: Error | null, address?: string | null, family?: number) => void;
type Lookup = (address: string, family: Family, callback: LookupCallback) => void;
type Handle = UDP;
type SendCallback = (error: Error | null, bytes?: number) => void;
type Sendable = string | ArrayBufferView;

export interface SocketOptions {
  type: 'udp4' | 'udp6';
  lookup?: Lookup;
  reuseAddr?: boolean;
  reusePort?: boolean;
  ipv6Only?: boolean;
  recvBufferSize?: number;
  sendBufferSize?: number;
  signal?: AbortSignal;
  receiveBlockList?: BlockList;
  sendBlockList?: BlockList;
}

export interface RemoteInfo {
  address: string;
  family: 'IPv4' | 'IPv6';
  port: number;
  size: number;
}

export interface AddressInfo {
  address: string;
  family: string;
  port: number;
}

export interface BindOptions {
  port?: number;
  address?: string;
  exclusive?: boolean;
  fd?: number;
}

interface DgramState {
  handle: Handle | null;
  receiving: boolean;
  bindState: number;
  connectState: number;
  queue: Array<() => void> | undefined;
  reuseAddr: boolean | undefined;
  reusePort: boolean | undefined;
  ipv6Only: boolean | undefined;
  recvBufferSize: number | undefined;
  sendBufferSize: number | undefined;
  receiveBlockList: BlockList | undefined;
  sendBlockList: BlockList | undefined;
}

let dns: typeof dnsModule | undefined;

// Lazily loaded
let _blockList: typeof BlockList | undefined;
function lazyLoadBlockList(): typeof BlockList {
  return _blockList ??= (require('node:internal/blocklist') as typeof import('node:internal/blocklist')).BlockList;
}

function lookup4(lookup: Lookup, address: string, callback: LookupCallback): void {
  return lookup(address || '127.0.0.1', 4, callback);
}

function lookup6(lookup: Lookup, address: string, callback: LookupCallback): void {
  return lookup(address || '::1', 6, callback);
}

// A literal IP of the socket's family resolves to itself, so skip dns.lookup().
// Defer with nextTick to keep the callback async (e.g. bind()'s 'listening').
function defaultLookup(address: string, family: Family, callback: LookupCallback): void {
  if (isIP(address) === family) {
    process.nextTick(callback, null, address, family);
    return;
  }
  dns ??= (require('node:dns') as { default: typeof dnsModule }).default;
  (dns.lookup as Lookup)(address, family, callback);
}

function newHandle(type: string, lookup?: Lookup): Handle {
  if (lookup === undefined) {
    lookup = defaultLookup;
  } else {
    validateFunction(lookup, 'lookup');
  }

  if (type === 'udp4') {
    const handle = new UDP();

    handle.lookup = FunctionPrototypeBind(lookup4, handle, lookup);
    return handle;
  }

  if (type === 'udp6') {
    const handle = new UDP();

    handle.lookup = FunctionPrototypeBind(lookup6, handle, lookup);
    handle.bind = handle.bind6;
    handle.connect = handle.connect6;
    handle.send = handle.send6;
    return handle;
  }

  throw new ERR_SOCKET_BAD_TYPE();
}

function _createSocketHandle(
  address: string | null,
  port: number | null,
  addressType: string,
  fd?: number,
  flags?: number,
): Handle | number | Refusal {
  const handle = newHandle(addressType);
  let err: number | Refusal | undefined;

  if (isInt32(fd) && (fd as number) > 0) {
    const type = guessHandleType(fd as number);
    if (type !== 'UDP') {
      err = UV_EINVAL;
    } else {
      err = handle.open(fd as number);
    }
  } else if (port || address) {
    err = handle.bind(address as string, port || 0, flags);
  }

  if (err) {
    handle.close();
    return err;
  }

  return handle;
}

class Socket extends EventEmitter {
  declare [async_id_symbol]: number;
  declare [kStateSymbol]: DgramState;
  declare type: string;

  constructor(type: 'udp4' | 'udp6' | SocketOptions, listener?: (msg: Buffer, rinfo: RemoteInfo) => void) {
    super();
    let lookup: Lookup | undefined;
    let recvBufferSize: number | undefined;
    let sendBufferSize: number | undefined;
    let receiveBlockList: BlockList | undefined;
    let sendBlockList: BlockList | undefined;

    let options: SocketOptions | undefined;
    let kind = type as string;
    if (type !== null && typeof type === 'object') {
      options = type;
      kind = options.type;
      lookup = options.lookup;
      if (options.recvBufferSize) {
        validateUint32(options.recvBufferSize, 'options.recvBufferSize');
      }
      if (options.sendBufferSize) {
        validateUint32(options.sendBufferSize, 'options.sendBufferSize');
      }
      recvBufferSize = options.recvBufferSize;
      sendBufferSize = options.sendBufferSize;
      if (options.receiveBlockList) {
        if (!lazyLoadBlockList().isBlockList(options.receiveBlockList)) {
          throw new ERR_INVALID_ARG_TYPE('options.receiveBlockList', 'net.BlockList', options.receiveBlockList);
        }
        receiveBlockList = options.receiveBlockList;
      }
      if (options.sendBlockList) {
        if (!lazyLoadBlockList().isBlockList(options.sendBlockList)) {
          throw new ERR_INVALID_ARG_TYPE('options.sendBlockList', 'net.BlockList', options.sendBlockList);
        }
        sendBlockList = options.sendBlockList;
      }
    }

    const handle = newHandle(kind, lookup);
    handle[owner_symbol] = this;

    this[async_id_symbol] = handle.getAsyncId();
    this.type = kind;

    if (typeof listener === 'function')
      this.on('message', listener);

    this[kStateSymbol] = {
      handle,
      receiving: false,
      bindState: BIND_STATE_UNBOUND,
      connectState: CONNECT_STATE_DISCONNECTED,
      queue: undefined,
      reuseAddr: options?.reuseAddr, // Use UV_UDP_REUSEADDR if true.
      reusePort: options?.reusePort,
      ipv6Only: options?.ipv6Only,
      recvBufferSize,
      sendBufferSize,
      receiveBlockList,
      sendBlockList,
    };

    if (options?.signal !== undefined) {
      const { signal } = options;
      validateAbortSignal(signal, 'options.signal');
      const onAborted = (): void => {
        if (this[kStateSymbol].handle) this.close();
      };
      if (signal.aborted) {
        onAborted();
      } else {
        const disposable = addAbortListener(signal, onAborted);
        this.once('close', disposable[SymbolDispose]);
      }
    }
    if (udpSocketChannel.hasSubscribers) {
      udpSocketChannel.publish({
        socket: this,
      });
    }
  }

  bind(port_?: unknown, address_?: unknown, callback_?: unknown): this {
    let port = port_;

    healthCheck(this);
    const state = this[kStateSymbol];

    if (state.bindState !== BIND_STATE_UNBOUND)
      throw new ERR_SOCKET_ALREADY_BOUND();

    state.bindState = BIND_STATE_BINDING;

    const cb = arguments.length && arguments[arguments.length - 1];
    if (typeof cb === 'function') {
      const removeListeners = function removeListeners(this: Socket): void {
        this.removeListener(EventEmitter.errorMonitor, removeListeners);
        this.removeListener('listening', onListening);
      };
      const onListening = function onListening(this: Socket): void {
        FunctionPrototypeCall(removeListeners, this);
        FunctionPrototypeCall(cb, this);
      };

      this.on(EventEmitter.errorMonitor, removeListeners);
      this.on('listening', onListening);
    }

    if (port !== null &&
        typeof port === 'object' &&
        typeof (port as { recvStart?: unknown }).recvStart === 'function') {
      replaceHandle(this, port as Handle);
      startListening(this);
      return this;
    }

    // Open an existing fd instead of creating a new one.
    if (port !== null && typeof port === 'object' &&
        isInt32((port as BindOptions).fd) && ((port as BindOptions).fd as number) > 0) {
      const fd = (port as BindOptions).fd as number;

      const type = guessHandleType(fd);
      if (type !== 'UDP')
        throw new ERR_INVALID_FD_TYPE(type);
      const err = (state.handle as Handle).open(fd);

      if (err)
        throw new ErrnoException(err, 'open');

      startListening(this);
      return this;
    }

    // Vela: a worker of a cluster binds its own socket, the primary shares none.
    let address: string;
    if (port !== null && typeof port === 'object') {
      const options = port as BindOptions;
      address = options.address || '';
      port = options.port;
    } else {
      address = typeof address_ === 'function' ? '' : address_ as string;
    }

    // Defaulting address for bind to all interfaces
    if (!address) {
      if (this.type === 'udp4')
        address = '0.0.0.0';
      else
        address = '::';
    }

    // Resolve address first
    (state.handle as Handle).lookup(address, (err: Error | null, ip?: string | null) => {
      if (!state.handle)
        return; // Handle has been closed in the mean time

      if (err) {
        state.bindState = BIND_STATE_UNBOUND;
        this.emit('error', err);
        return;
      }

      const err_ = state.handle.bind(ip as string, (port as number) || 0, bindFlags(state));
      if (err_) {
        const ex = new ExceptionWithHostPort(err_, 'bind', ip, port as number);
        state.bindState = BIND_STATE_UNBOUND;
        this.emit('error', ex);
        // Todo: close?
        return;
      }

      startListening(this);
    });

    return this;
  }

  // Synchronous counterpart of bind(). bind(2) is a local, non-blocking system
  // call, so this binds inline and returns the resolved address (including the
  // OS-assigned ephemeral port when port is 0), throwing synchronously on bind
  // errors such as EADDRINUSE. The address must be a numeric IP literal:
  // asynchronous name resolution is the only genuinely blocking part of bind(),
  // so callers resolve names separately. Message delivery stays asynchronous
  // ('message' events flow as usual); the 'listening' event is emitted on the
  // next tick.
  bindSync(options: BindOptions = kEmptyObject as BindOptions): AddressInfo {
    healthCheck(this);
    validateObject(options, 'options');
    const state = this[kStateSymbol];

    if (state.bindState !== BIND_STATE_UNBOUND)
      throw new ERR_SOCKET_ALREADY_BOUND();

    // Validate arguments before mutating state so a bad argument leaves the
    // socket unbound and reusable.
    const port = validatePort(options.port ?? 0, 'options.port');
    let { address } = options;
    if (!address) {
      address = this.type === 'udp4' ? '0.0.0.0' : '::';
    } else {
      validateString(address, 'options.address');
      if (isIP(address) === 0) {
        throw new ERR_INVALID_ARG_VALUE(
          'options.address', address,
          'must be a numeric IP address; bindSync does not perform DNS resolution');
      }
    }

    state.bindState = BIND_STATE_BINDING;

    const err = (state.handle as Handle).bind(address, port, bindFlags(state));
    if (err) {
      state.bindState = BIND_STATE_UNBOUND;
      throw new ExceptionWithHostPort(err, 'bind', address, port);
    }

    startReceiving(this);
    process.nextTick(emitListeningNT, this);
    return this.address();
  }

  connect(port: number, address?: string | (() => void), callback?: (error?: Error) => void): void {
    port = validatePort(port, 'Port', false);
    if (typeof address === 'function') {
      callback = address;
      address = '';
    } else if (address === undefined) {
      address = '';
    }

    validateString(address, 'address');

    const state = this[kStateSymbol];

    if (state.connectState !== CONNECT_STATE_DISCONNECTED)
      throw new ERR_SOCKET_DGRAM_IS_CONNECTED();

    state.connectState = CONNECT_STATE_CONNECTING;
    if (state.bindState === BIND_STATE_UNBOUND)
      this.bind({ port: 0, exclusive: true }, null);

    if (state.bindState !== BIND_STATE_BOUND) {
      enqueue(this, FunctionPrototypeBind(_connect, this,
                                          port, address, callback));
      return;
    }

    FunctionPrototypeCall(_connect, this, port, address, callback);
  }

  // Synchronous counterpart of connect(). connect(2) on a UDP socket only records
  // the default peer locally, so it runs inline and throws on errors raised by
  // the call itself; unreachable-peer errors stay asynchronous as for connect().
  // The address must be a numeric IP literal since DNS resolution is async.
  connectSync(port: number, address?: string): void {
    healthCheck(this);
    port = validatePort(port, 'Port', false);

    const state = this[kStateSymbol];

    if (state.connectState !== CONNECT_STATE_DISCONNECTED)
      throw new ERR_SOCKET_DGRAM_IS_CONNECTED();

    // Validate arguments before mutating state so a bad argument leaves the
    // socket reusable.
    if (address == null || address === '') {
      address = this.type === 'udp4' ? '127.0.0.1' : '::1';
    } else {
      validateString(address, 'address');
      if (isIP(address) === 0) {
        throw new ERR_INVALID_ARG_VALUE(
          'address', address,
          'must be a numeric IP address; connectSync does not perform DNS resolution');
      }
    }

    if (state.bindState === BIND_STATE_UNBOUND)
      this.bindSync();
    else if (state.bindState !== BIND_STATE_BOUND)
      throw new ERR_SOCKET_ALREADY_BOUND();

    state.connectState = CONNECT_STATE_CONNECTING;

    if (state.sendBlockList?.check(address, `ipv${isIP(address)}`)) {
      state.connectState = CONNECT_STATE_DISCONNECTED;
      throw new ERR_IP_BLOCKED(address);
    }

    const err = (state.handle as Handle).connect(address, port);
    if (err) {
      state.connectState = CONNECT_STATE_DISCONNECTED;
      throw new ExceptionWithHostPort(err, 'connect', address, port);
    }

    state.connectState = CONNECT_STATE_CONNECTED;
    process.nextTick(emitConnectNT, this);
  }

  disconnect(): void {
    const state = this[kStateSymbol];
    if (state.connectState !== CONNECT_STATE_CONNECTED)
      throw new ERR_SOCKET_DGRAM_NOT_CONNECTED();

    const err = (state.handle as Handle).disconnect();
    if (err)
      throw new ErrnoException(err, 'connect');
    else
      state.connectState = CONNECT_STATE_DISCONNECTED;
  }

  // Thin wrapper around `send`, here for compatibility with dgram_legacy.js
  sendto(buffer: unknown, offset: number, length: number, port: number, address: string, callback?: SendCallback): void {
    validateNumber(offset, 'offset');
    validateNumber(length, 'length');
    validateNumber(port, 'port');
    validateString(address, 'address');

    this.send(buffer, offset, length, port, address, callback);
  }

  // valid combinations
  // For connectionless sockets
  // send(buffer, offset, length, port, address, callback)
  // send(buffer, offset, length, port, address)
  // send(buffer, offset, length, port, callback)
  // send(buffer, offset, length, port)
  // send(bufferOrList, port, address, callback)
  // send(bufferOrList, port, address)
  // send(bufferOrList, port, callback)
  // send(bufferOrList, port)
  // For connected sockets
  // send(buffer, offset, length, callback)
  // send(buffer, offset, length)
  // send(bufferOrList, callback)
  // send(bufferOrList)
  send(buffer: unknown, offset?: unknown, length?: unknown, port?: unknown, address?: unknown, callback?: unknown): void {
    let list: ArrayBufferView[] | null;
    const state = this[kStateSymbol];
    const connected = state.connectState === CONNECT_STATE_CONNECTED;
    if (!connected) {
      if (address || (port && typeof port !== 'function')) {
        buffer = sliceBuffer(buffer, offset, length);
      } else {
        callback = port;
        port = offset;
        address = length;
      }
    } else {
      if (typeof length === 'number') {
        buffer = sliceBuffer(buffer, offset, length);
        if (typeof port === 'function') {
          callback = port;
          port = null;
        }
      } else {
        callback = offset;
      }

      if (port || address)
        throw new ERR_SOCKET_DGRAM_IS_CONNECTED();
    }

    if (!ArrayIsArray(buffer)) {
      if (typeof buffer === 'string') {
        list = [Buffer.from(buffer)];
      } else if (!isArrayBufferView(buffer)) {
        throw new ERR_INVALID_ARG_TYPE('buffer',
                                       ['Buffer',
                                        'TypedArray',
                                        'DataView',
                                        'string'],
                                       buffer);
      } else {
        list = [buffer];
      }
    } else if (!(list = fixBufferList(buffer))) {
      throw new ERR_INVALID_ARG_TYPE('buffer list arguments',
                                     ['Buffer',
                                      'TypedArray',
                                      'DataView',
                                      'string'],
                                     buffer);
    }

    if (!connected)
      port = validatePort(port, 'Port', false);

    // Normalize callback so it's either a function or undefined but not anything
    // else.
    if (typeof callback !== 'function')
      callback = undefined;

    if (typeof address === 'function') {
      callback = address;
      address = undefined;
    } else if (address != null) {
      validateString(address, 'address');
    }

    healthCheck(this);

    if (state.bindState === BIND_STATE_UNBOUND)
      this.bind({ port: 0, exclusive: true }, null);

    if (list.length === 0)
      ArrayPrototypePush(list, Buffer.alloc(0));

    // If the socket hasn't been bound yet, push the outbound packet onto the
    // send queue and send after binding is complete.
    if (state.bindState !== BIND_STATE_BOUND) {
      enqueue(this, FunctionPrototypeBind(this.send, this,
                                          list, port, address, callback));
      return;
    }

    const bytes = list as Uint8Array[];
    const to = address as string;
    const afterDns: LookupCallback = (ex, ip) => {
      defaultTriggerAsyncIdScope(
        this[async_id_symbol],
        doSend,
        ex, this, ip, bytes, to, port as number | null, callback as SendCallback | undefined,
      );
    };

    if (!connected) {
      (state.handle as Handle).lookup(to, afterDns);
    } else {
      afterDns(null, null);
    }
  }

  close(callback?: () => void): this {
    const state = this[kStateSymbol];
    const queue = state.queue;

    if (typeof callback === 'function')
      this.on('close', callback);

    if (queue !== undefined) {
      ArrayPrototypePush(queue, FunctionPrototypeBind(this.close, this));
      return this;
    }

    healthCheck(this);
    stopReceiving(this);
    (state.handle as Handle).close();
    state.handle = null;
    defaultTriggerAsyncIdScope(this[async_id_symbol],
                               process.nextTick,
                               socketCloseNT,
                               this);

    return this;
  }

  async [SymbolAsyncDispose](): Promise<void> {
    if (!this[kStateSymbol].handle) {
      return;
    }
    await FunctionPrototypeCall(promisify(this.close), this);
  }

  address(): AddressInfo {
    healthCheck(this);

    const out = {} as AddressInfo;
    const err = (this[kStateSymbol].handle as Handle).getsockname(out);
    if (err) {
      throw new ErrnoException(err, 'getsockname');
    }

    return out;
  }

  remoteAddress(): AddressInfo {
    healthCheck(this);

    const state = this[kStateSymbol];
    if (state.connectState !== CONNECT_STATE_CONNECTED)
      throw new ERR_SOCKET_DGRAM_NOT_CONNECTED();

    const out = {} as AddressInfo;
    const err = (state.handle as Handle).getpeername(out);
    if (err)
      throw new ErrnoException(err, 'getpeername');

    return out;
  }

  setBroadcast(arg: unknown): void {
    const err = handleOf(this).setBroadcast(arg ? 1 : 0);
    if (err) {
      throw new ErrnoException(err, 'setBroadcast');
    }
  }

  setTTL(ttl: number): number {
    validateNumber(ttl, 'ttl');

    const err = handleOf(this).setTTL(ttl);
    if (err) {
      throw new ErrnoException(err, 'setTTL');
    }

    return ttl;
  }

  setMulticastTTL(ttl: number): number {
    validateNumber(ttl, 'ttl');

    const err = handleOf(this).setMulticastTTL(ttl);
    if (err) {
      throw new ErrnoException(err, 'setMulticastTTL');
    }

    return ttl;
  }

  setMulticastLoopback(arg: unknown): unknown {
    const err = handleOf(this).setMulticastLoopback(arg ? 1 : 0);
    if (err) {
      throw new ErrnoException(err, 'setMulticastLoopback');
    }

    return arg; // 0.4 compatibility
  }

  setMulticastInterface(interfaceAddress: string): void {
    healthCheck(this);
    validateString(interfaceAddress, 'interfaceAddress');

    const err = handleOf(this).setMulticastInterface(interfaceAddress);
    if (err) {
      throw new ErrnoException(err, 'setMulticastInterface');
    }
  }

  addMembership(multicastAddress: string, interfaceAddress?: string): void {
    healthCheck(this);

    if (!multicastAddress) {
      throw new ERR_MISSING_ARGS('multicastAddress');
    }

    const err = handleOf(this).addMembership(multicastAddress, interfaceAddress);
    if (err) {
      throw new ErrnoException(err, 'addMembership');
    }
  }

  dropMembership(multicastAddress: string, interfaceAddress?: string): void {
    healthCheck(this);

    if (!multicastAddress) {
      throw new ERR_MISSING_ARGS('multicastAddress');
    }

    const err = handleOf(this).dropMembership(multicastAddress, interfaceAddress);
    if (err) {
      throw new ErrnoException(err, 'dropMembership');
    }
  }

  addSourceSpecificMembership(sourceAddress: string, groupAddress: string, interfaceAddress?: string): void {
    healthCheck(this);

    validateString(sourceAddress, 'sourceAddress');
    validateString(groupAddress, 'groupAddress');

    const err = handleOf(this).addSourceSpecificMembership(sourceAddress, groupAddress, interfaceAddress);
    if (err) {
      throw new ErrnoException(err, 'addSourceSpecificMembership');
    }
  }

  dropSourceSpecificMembership(sourceAddress: string, groupAddress: string, interfaceAddress?: string): void {
    healthCheck(this);

    validateString(sourceAddress, 'sourceAddress');
    validateString(groupAddress, 'groupAddress');

    const err = handleOf(this).dropSourceSpecificMembership(sourceAddress, groupAddress, interfaceAddress);
    if (err) {
      throw new ErrnoException(err, 'dropSourceSpecificMembership');
    }
  }

  ref(): this {
    const handle = this[kStateSymbol].handle;

    if (handle)
      handle.ref();

    return this;
  }

  unref(): this {
    const handle = this[kStateSymbol].handle;

    if (handle)
      handle.unref();

    return this;
  }

  setRecvBufferSize(size: number): void {
    bufferSize(this, size, RECV_BUFFER);
  }

  setSendBufferSize(size: number): void {
    bufferSize(this, size, SEND_BUFFER);
  }

  getRecvBufferSize(): number {
    return bufferSize(this, 0, RECV_BUFFER);
  }

  getSendBufferSize(): number {
    return bufferSize(this, 0, SEND_BUFFER);
  }

  getSendQueueSize(): number {
    return handleOf(this).getSendQueueSize();
  }

  getSendQueueCount(): number {
    return handleOf(this).getSendQueueCount();
  }
}

/** Node reads `this[kStateSymbol].handle` and lets a closed socket's `null` throw its `TypeError`. */
function handleOf(socket: Socket): Handle {
  return socket[kStateSymbol].handle as Handle;
}

function createSocket(
  type: 'udp4' | 'udp6' | SocketOptions,
  listener?: (msg: Buffer, rinfo: RemoteInfo) => void,
): Socket {
  return new Socket(type, listener);
}

function bindFlags(state: DgramState): number {
  let flags = 0;
  if (state.reuseAddr)
    flags |= UV_UDP_REUSEADDR;
  if (state.ipv6Only)
    flags |= UV_UDP_IPV6ONLY;
  if (state.reusePort)
    flags |= UV_UDP_REUSEPORT;
  return flags;
}

function startReceiving(socket: Socket): void {
  const state = socket[kStateSymbol];
  const handle = state.handle as Handle;

  handle.onmessage = onMessage;
  handle.onerror = onError;
  handle.recvStart();
  state.receiving = true;
  state.bindState = BIND_STATE_BOUND;

  if (state.recvBufferSize)
    bufferSize(socket, state.recvBufferSize, RECV_BUFFER);

  if (state.sendBufferSize)
    bufferSize(socket, state.sendBufferSize, SEND_BUFFER);
}

function startListening(socket: Socket): void {
  startReceiving(socket);
  socket.emit('listening');
}

function emitListeningNT(socket: Socket): void {
  // Ensure the socket was not closed before the next tick.
  if (socket[kStateSymbol].handle)
    socket.emit('listening');
}

function emitConnectNT(socket: Socket): void {
  // Ensure the socket was not closed before the next tick.
  if (socket[kStateSymbol].handle)
    socket.emit('connect');
}

function replaceHandle(self: Socket, newHandle_: Handle): void {
  const state = self[kStateSymbol];
  const oldHandle = state.handle as Handle;
  // Sync the old handle state to new handle
  if (!oldHandle.hasRef() && typeof newHandle_.unref === 'function') {
    newHandle_.unref();
  }
  // Set up the handle that we got from primary.
  newHandle_.lookup = oldHandle.lookup;
  newHandle_.bind = oldHandle.bind;
  newHandle_.send = oldHandle.send;
  newHandle_[owner_symbol] = self;

  // Replace the existing handle by the handle we got from primary.
  oldHandle.close();
  state.handle = newHandle_;
}

function bufferSize(self: Socket, size: number, buffer: boolean): number {
  if (size >>> 0 !== size)
    throw new ERR_SOCKET_BAD_BUFFER_SIZE();

  const ctx = {};
  const ret = handleOf(self).bufferSize(size, buffer, ctx);
  if (ret === undefined) {
    throw new ERR_SOCKET_BUFFER_SIZE(ctx);
  }
  return ret;
}

function _connect(this: Socket, port: number, address: string, callback?: (error?: Error) => void): void {
  const state = this[kStateSymbol];
  if (callback)
    this.once('connect', callback);

  const afterDns: LookupCallback = (ex, ip) => {
    defaultTriggerAsyncIdScope(
      this[async_id_symbol],
      doConnect,
      ex, this, ip, address, port, callback,
    );
  };

  (state.handle as Handle).lookup(address, afterDns);
}

function doConnect(
  ex: Error | null | undefined,
  self: Socket,
  ip: string | null | undefined,
  address: string,
  port: number,
  callback?: (error?: Error) => void,
): void {
  const state = self[kStateSymbol];
  if (!state.handle)
    return;
  if (!ex && state.sendBlockList?.check(ip as string, `ipv${isIP(ip as string)}`)) {
    ex = new ERR_IP_BLOCKED(ip as string);
  }
  if (!ex) {
    const err = state.handle.connect(ip as string, port);
    if (err) {
      ex = new ExceptionWithHostPort(err, 'connect', address, port);
    }
  }

  if (ex) {
    state.connectState = CONNECT_STATE_DISCONNECTED;
    process.nextTick(() => {
      if (callback) {
        self.removeListener('connect', callback);
        callback(ex as Error);
      } else {
        self.emit('error', ex);
      }
    });
    return;
  }

  state.connectState = CONNECT_STATE_CONNECTED;
  process.nextTick(() => self.emit('connect'));
}

function sliceBuffer(buffer: unknown, offset: unknown, length: unknown): Buffer {
  let view: ArrayBufferView;
  if (typeof buffer === 'string') {
    view = Buffer.from(buffer);
  } else if (!isArrayBufferView(buffer)) {
    throw new ERR_INVALID_ARG_TYPE('buffer',
                                   ['Buffer',
                                    'TypedArray',
                                    'DataView',
                                    'string'],
                                   buffer);
  } else {
    view = buffer;
  }

  const from = (offset as number) >>> 0;
  const count = (length as number) >>> 0;
  if (from > view.byteLength) {
    throw new ERR_BUFFER_OUT_OF_BOUNDS('offset');
  }

  if (from + count > view.byteLength) {
    throw new ERR_BUFFER_OUT_OF_BOUNDS('length');
  }

  return Buffer.from(view.buffer, view.byteOffset + from, count);
}

function fixBufferList(list: readonly unknown[]): ArrayBufferView[] | null {
  const newlist: ArrayBufferView[] = [];

  for (let i = 0, l = list.length; i < l; i++) {
    const buf = list[i] as Sendable;
    if (typeof buf === 'string')
      newlist[i] = Buffer.from(buf);
    else if (Buffer.isBuffer(buf))
      newlist[i] = buf;
    else if (!isArrayBufferView(buf))
      return null;
    else
      newlist[i] = Buffer.from(buf.buffer, buf.byteOffset, buf.byteLength);
  }

  return newlist;
}

function enqueue(self: Socket, toEnqueue: () => void): void {
  const state = self[kStateSymbol];

  // If the send queue hasn't been initialized yet, do it, and install an
  // event handler that flushes the send queue after binding is done.
  if (state.queue === undefined) {
    state.queue = [];
    self.once(EventEmitter.errorMonitor, onListenError);
    self.once('listening', onListenSuccess);
  }
  ArrayPrototypePush(state.queue, toEnqueue);
}

function onListenSuccess(this: Socket): void {
  this.removeListener(EventEmitter.errorMonitor, onListenError);
  FunctionPrototypeCall(clearQueue, this);
}

function onListenError(this: Socket): void {
  this.removeListener('listening', onListenSuccess);
  this[kStateSymbol].queue = undefined;
}

function clearQueue(this: Socket): void {
  const state = this[kStateSymbol];
  const queue = state.queue as Array<() => void>;
  state.queue = undefined;

  // Flush the send queue.
  for (let i = 0; i < queue.length; i++)
    queue[i]();
}

function doSend(
  ex: Error | null | undefined,
  self: Socket,
  ip: string | null | undefined,
  list: Uint8Array[],
  address: string,
  port: number | null,
  callback: SendCallback | undefined,
): void {
  const state = self[kStateSymbol];

  if (ex) {
    if (typeof callback === 'function') {
      process.nextTick(callback, ex);
      return;
    }

    process.nextTick(() => self.emit('error', ex));
    return;
  } else if (!state.handle) {
    return;
  }

  if (ip && state.sendBlockList?.check(ip, `ipv${isIP(ip)}`)) {
    if (callback) {
      process.nextTick(callback, new ERR_IP_BLOCKED(ip));
    }
    return;
  }

  const req = new SendWrap();
  req.list = list;  // Keep reference alive.
  req.address = address;
  req.port = port as number;
  if (callback) {
    req.callback = callback;
    req.oncomplete = afterSend;
  }

  let err;
  if (port)
    err = state.handle.send(req, list, list.length, port, ip as string, !!callback);
  else
    err = state.handle.send(req, list, list.length, !!callback);

  if (err >= 1) {
    // Synchronous finish. The return code is msg_length + 1 so that we can
    // distinguish between synchronous success and asynchronous success.
    if (callback)
      process.nextTick(callback, null, err - 1);
    return;
  }

  if (err && callback) {
    // Don't emit as error, dgram_legacy.js compatibility
    const ex = new ExceptionWithHostPort(err, 'send', address, port as number);
    process.nextTick(callback, ex);
  }
}

function afterSend(this: SendWrap, status: number, sent: number): void {
  const err = status ? new ExceptionWithHostPort(status, 'send', this.address, this.port) : null;
  (this.callback as SendCallback)(err, sent);
}

function socketCloseNT(self: Socket): void {
  self.emit('close');
}

function healthCheck(socket: Socket): void {
  if (!socket[kStateSymbol].handle) {
    // Error message from dgram_legacy.js.
    throw new ERR_SOCKET_DGRAM_NOT_RUNNING();
  }
}

function stopReceiving(socket: Socket): void {
  const state = socket[kStateSymbol];

  if (!state.receiving)
    return;

  (state.handle as Handle).recvStop();
  state.receiving = false;
}

function onMessage(nread: number, handle: Handle, buf?: Buffer, rinfo?: { address?: string; family?: string; port?: number; size?: number }): void {
  const self = handle[owner_symbol] as Socket;
  if (nread < 0) {
    self.emit('error', new ErrnoException(nread, 'recvmsg'));
    return;
  }
  const info = rinfo as RemoteInfo;
  if (self[kStateSymbol]?.receiveBlockList?.check(info.address, info.family?.toLocaleLowerCase())) {
    return;
  }
  info.size = (buf as Buffer).length; // compatibility
  self.emit('message', buf, info);
}

function onError(nread: number, handle: Handle, error: unknown): void {
  const self = handle[owner_symbol] as Socket;
  self.emit('error', error);
}

// Legacy alias on the C++ wrapper object. This is not public API, so we may
// want to runtime-deprecate it at some point. There's no hurry, though.
ObjectDefineProperty(UDP.prototype, 'owner', {
  __proto__: null,
  get(this: UDP) { return this[owner_symbol]; },
  set(this: UDP, v: object | null) { this[owner_symbol] = v; },
});

const dgramExports = {
  createSocket,
  Socket,
};

const internalDgram = {
  createSocket,
  Socket,
  kStateSymbol,
  _createSocketHandle,
  newHandle,
};

export {
  Socket,
  createSocket,
  kStateSymbol,
  newHandle,
  _createSocketHandle,
  UDP,
  internalDgram as 'module.exports',
};

export default dgramExports;
