// Ported from Node.js v26.12.1, lib/dgram.js and lib/internal/dgram.js
// (MIT: see crates/vela-node/LICENSE). The socket and the UDP binding live here.
// `node:dgram` re-exports the public surface.

import EventEmitter from 'node:events';
import { Buffer } from 'node:buffer';
import type { AbortSignal } from 'node:internal/abort_controller';
import {
  AbortError,
  UVException,
  codes,
} from 'node:internal/errors';
import { addAbortListener } from 'node:internal/events/abort_listener';
import {
  validateAbortSignal,
  validateFunction,
  validateInt32,
  validateNumber,
  validateObject,
  validatePort,
  validateString,
  validateUint32,
} from 'node:internal/validators';
import { isIP } from 'node:internal/net';
import { isArrayBufferView } from 'node:internal/util/types';
import { KeepAlive } from 'node:internal/vela/keepalive';
import {
  addMembership as hostAddMembership,
  bind as hostBind,
  close as hostClose,
  connect as hostConnect,
  disconnect as hostDisconnect,
  dropMembership as hostDropMembership,
  recv as hostRecv,
  send as hostSend,
  setBroadcast as hostSetBroadcast,
  setMulticastLoopback as hostSetMulticastLoopback,
  setMulticastTTL as hostSetMulticastTTL,
  setTTL as hostSetTTL,
} from 'vela:node/dgram';

const kStateSymbol: unique symbol = Symbol('kStateSymbol') as typeof kStateSymbol;

/** Node's `internalBinding('udp_wrap').UDP`: the handle `_createSocketHandle` returns. */
class UDP {
  fd: number;

  constructor(fd: number) {
    this.fd = fd;
  }
}

interface DgramHandle {
  fd: number;
}

interface DgramState {
  handle: DgramHandle;
  receiving: boolean;
  bindState: number;
}

const {
  ArrayFrom,
  ArrayIsArray,
  ArrayPrototypePush,
  Promise,
  SymbolAsyncDispose,
} = primordials;

const {
  ERR_BUFFER_OUT_OF_BOUNDS,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_MISSING_ARGS,
  ERR_SOCKET_ALREADY_BOUND,
  ERR_SOCKET_BAD_BUFFER_SIZE,
  ERR_SOCKET_DGRAM_IS_CONNECTED,
  ERR_SOCKET_DGRAM_NOT_CONNECTED,
  ERR_SOCKET_DGRAM_NOT_RUNNING,
} = codes;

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

export interface SocketOptions {
  type: 'udp4' | 'udp6';
  reuseAddr?: boolean;
  reusePort?: boolean;
  ipv6Only?: boolean;
  recvBufferSize?: number;
  sendBufferSize?: number;
  signal?: AbortSignal;
}

export interface BindOptions {
  port?: number;
  address?: string;
  exclusive?: boolean;
  fd?: number;
}

function makeDgramError(errno: number, syscall: string, address?: string, port?: number): Error {
  return new UVException({
    errno,
    syscall,
    address,
    port,
  });
}

function toBuffer(msg: unknown): Buffer {
  if (Buffer.isBuffer(msg)) {
    return msg;
  }
  if (typeof msg === 'string') {
    return Buffer.from(msg);
  }
  if (isArrayBufferView(msg)) {
    return Buffer.from(msg.buffer, msg.byteOffset, msg.byteLength);
  }
  throw new ERR_INVALID_ARG_TYPE('buffer', ['Buffer', 'TypedArray', 'DataView', 'string'], msg);
}

class Socket extends EventEmitter {
  readonly [kStateSymbol]: DgramState;
  #family: 4 | 6;
  #handleId = 0;
  #bound = false;
  #connected = false;
  #closed = false;
  #address: AddressInfo | null = null;
  #remoteAddress: AddressInfo | null = null;
  #recvBufferSize = 65536;
  #sendBufferSize = 65536;
  #abortListener: { [Symbol.dispose](): void } | undefined;
  #keep = new KeepAlive();

  constructor(type: 'udp4' | 'udp6' | SocketOptions, listener?: (msg: Buffer, rinfo: RemoteInfo) => void) {
    super();
    this[kStateSymbol] = { handle: { fd: -1 }, receiving: false, bindState: 0 };
    let opts: SocketOptions;
    if (type !== null && typeof type === 'object') {
      opts = type;
    } else {
      opts = { type };
    }
    if (opts.type !== 'udp4' && opts.type !== 'udp6') {
      throw new ERR_INVALID_ARG_VALUE('type', opts.type, 'must be either udp4 or udp6');
    }
    this.#family = opts.type === 'udp6' ? 6 : 4;

    if (opts.recvBufferSize !== undefined) {
      validateNumber(opts.recvBufferSize, 'options.recvBufferSize');
      this.#recvBufferSize = opts.recvBufferSize;
    }
    if (opts.sendBufferSize !== undefined) {
      validateNumber(opts.sendBufferSize, 'options.sendBufferSize');
      this.#sendBufferSize = opts.sendBufferSize;
    }
    if (opts.signal !== undefined) {
      validateAbortSignal(opts.signal, 'options.signal');
      const sig = opts.signal;
      if (sig.aborted) {
        process.nextTick(() => this.close());
      } else {
        this.#abortListener = addAbortListener(sig, () => {
          this.close();
        });
      }
    }
    if (typeof listener === 'function') {
      this.on('message', listener);
    }
  }

  #ensureBound(port = 0, address = ''): number {
    if (this.#bound) return 0;
    const [errno, id, la, lf, lp] = hostBind(this.#family, address, port);
    if (errno !== 0) {
      return errno;
    }
    this.#handleId = id;
    this.#bound = true;
    this[kStateSymbol].handle.fd = id;
    this[kStateSymbol].bindState = 2;
    this[kStateSymbol].receiving = true;
    this.#address = { address: la, family: lf, port: lp };
    this.#startRecvLoop();
    return 0;
  }

  #startRecvLoop(): void {
    const id = this.#handleId;
    const loop = (): void => {
      if (this.#closed || this.#handleId !== id) {
        return;
      }
      this.#keep.track(hostRecv(id)).then(
        ([errno, bytes, ra, rf, rp]) => {
          if (this.#closed || this.#handleId !== id) {
            return;
          }
          try {
            if (errno !== 0) {
              this.emit('error', makeDgramError(errno, 'recv'));
              return;
            }
            if (ra === '' && rp === 0 && bytes.length === 0) {
              return;
            }
            const buf = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
            const rinfo: RemoteInfo = {
              address: ra,
              family: rf === 'IPv6' ? 'IPv6' : 'IPv4',
              port: rp,
              size: buf.length,
            };
            this.emit('message', buf, rinfo);
          } catch (err) {
            process.nextTick(() => {
              throw err;
            });
          }
          loop();
        },
        (err: unknown) => {
          if (!this.#closed) {
            try {
              this.emit('error', err);
            } catch (e) {
              process.nextTick(() => {
                throw e;
              });
            }
          }
        },
      );
    };
    loop();
  }

  bind(
    port?: number | BindOptions | (() => void),
    address?: string | (() => void),
    callback?: () => void,
  ): this {
    if (this.#bound) {
      throw new ERR_SOCKET_ALREADY_BOUND();
    }
    let bindPort = 0;
    let bindAddr = '';
    let cb: (() => void) | undefined;

    if (typeof port === 'function') {
      cb = port;
    } else if (port !== null && typeof port === 'object') {
      const opts = port;
      if (opts.port !== undefined) {
        bindPort = validatePort(opts.port, 'options.port', true);
      }
      if (opts.address !== undefined) {
        validateString(opts.address, 'options.address');
        bindAddr = opts.address;
      }
      if (typeof address === 'function') {
        cb = address;
      }
    } else {
      if (port !== undefined && port !== null) {
        bindPort = validatePort(port, 'port', true);
      }
      if (typeof address === 'function') {
        cb = address;
      } else {
        if (address !== undefined && address !== null) {
          validateString(address, 'address');
          bindAddr = address;
        }
        if (typeof callback === 'function') {
          cb = callback;
        }
      }
    }

    if (cb !== undefined) {
      this.once('listening', cb);
    }

    const errno = this.#ensureBound(bindPort, bindAddr);
    if (errno !== 0) {
      const err = makeDgramError(errno, 'bind', bindAddr || undefined, bindPort);
      process.nextTick(() => {
        this.emit('error', err);
      });
      return this;
    }

    process.nextTick(() => {
      if (!this.#closed) {
        this.emit('listening');
      }
    });
    return this;
  }

  bindSync(port?: number | BindOptions, address?: string): AddressInfo {
    if (this.#bound) {
      throw new ERR_SOCKET_ALREADY_BOUND();
    }
    let bindPort = 0;
    let bindAddr = '';
    if (port !== null && typeof port === 'object') {
      if (port.port !== undefined) {
        bindPort = validatePort(port.port, 'port', true);
      }
      if (port.address !== undefined) {
        validateString(port.address, 'address');
        bindAddr = port.address;
      }
    } else {
      if (port !== undefined && port !== null) {
        bindPort = validatePort(port, 'port', true);
      }
      if (address !== undefined && address !== null) {
        validateString(address, 'address');
        bindAddr = address;
      }
    }
    const errno = this.#ensureBound(bindPort, bindAddr);
    if (errno !== 0) {
      throw makeDgramError(errno, 'bind', bindAddr || undefined, bindPort);
    }
    this.emit('listening');
    return this.address();
  }

  connectSync(port: number, address?: string): void {
    if (this.#connected) {
      throw new ERR_SOCKET_DGRAM_IS_CONNECTED();
    }
    const portNum = validatePort(port, 'port', false);
    if (portNum === 0) {
      throw new ERR_INVALID_ARG_VALUE('port', port, 'must be > 0 and < 65536');
    }
    let host = this.#family === 6 ? '::1' : '127.0.0.1';
    if (address !== undefined && address !== null) {
      validateString(address, 'address');
      host = address;
    }
    if (!this.#bound) {
      const bindErr = this.#ensureBound(0, '');
      if (bindErr !== 0) {
        throw makeDgramError(bindErr, 'bind');
      }
      this.emit('listening');
    }
    const [errno, rAddr, rFamily, rPort] = hostConnect(this.#handleId, host, portNum);
    if (errno !== 0) {
      throw makeDgramError(errno, 'connect', host, portNum);
    }
    this.#connected = true;
    this.#remoteAddress = { address: rAddr, family: rFamily, port: rPort };
    this.emit('connect');
  }

  connect(port: number, address?: string | (() => void), callback?: () => void): void {
    if (this.#connected) {
      throw new ERR_SOCKET_DGRAM_IS_CONNECTED();
    }
    const portNum = validatePort(port, 'port', false);
    if (portNum === 0) {
      throw new ERR_INVALID_ARG_VALUE('port', port, 'must be > 0 and < 65536');
    }
    let host = this.#family === 6 ? '::1' : '127.0.0.1';
    let cb: (() => void) | undefined;
    if (typeof address === 'function') {
      cb = address;
    } else {
      if (address !== undefined && address !== null) {
        validateString(address, 'address');
        host = address;
      }
      if (typeof callback === 'function') {
        cb = callback;
      }
    }
    if (!this.#bound) {
      const bindErr = this.#ensureBound(0, '');
      if (bindErr !== 0) {
        const err = makeDgramError(bindErr, 'bind');
        if (cb) {
          process.nextTick(() => (cb as (e?: Error) => void)(err));
        } else {
          process.nextTick(() => this.emit('error', err));
        }
        return;
      }
      process.nextTick(() => {
        if (!this.#closed) this.emit('listening');
      });
    }
    const [errno, ra, rf, rp] = hostConnect(this.#handleId, host, portNum);
    if (errno !== 0) {
      const err = makeDgramError(errno, 'connect', host, portNum);
      if (cb) {
        process.nextTick(() => (cb as (e?: Error) => void)(err));
      } else {
        process.nextTick(() => this.emit('error', err));
      }
      return;
    }
    this.#connected = true;
    this.#remoteAddress = { address: ra, family: rf, port: rp };
    process.nextTick(() => {
      if (cb) cb();
      this.emit('connect');
    });
  }

  disconnect(): void {
    if (!this.#connected) {
      throw new ERR_SOCKET_DGRAM_NOT_CONNECTED();
    }
    hostDisconnect(this.#handleId);
    this.#connected = false;
    this.#remoteAddress = null;
  }

  send(
    msg: unknown,
    offsetOrPort?: number | string | ((err: Error | null, bytes?: number) => void),
    lengthOrAddress?: number | string | ((err: Error | null, bytes?: number) => void),
    portOrCallback?: number | ((err: Error | null, bytes?: number) => void),
    addressOrCallback?: string | ((err: Error | null, bytes?: number) => void),
    callback?: (err: Error | null, bytes?: number) => void,
  ): void {
    let buf: Buffer;
    let port = 0;
    let host = '';
    let cb: ((err: Error | null, bytes?: number) => void) | undefined;

    if (ArrayIsArray(msg)) {
      const parts: Buffer[] = [];
      for (let i = 0; i < msg.length; i++) {
        ArrayPrototypePush(parts, toBuffer(msg[i]));
      }
      buf = Buffer.concat(parts);
      // send(list, [port, [address,]] [callback])
      if (this.#connected) {
        if (typeof offsetOrPort === 'function') {
          cb = offsetOrPort;
        } else if (offsetOrPort !== undefined) {
          throw new ERR_SOCKET_DGRAM_IS_CONNECTED();
        }
      } else {
        port = validatePort(offsetOrPort, 'port', false);
        if (typeof lengthOrAddress === 'function') {
          cb = lengthOrAddress;
        } else {
          if (typeof lengthOrAddress === 'string') {
            host = lengthOrAddress;
          }
          if (typeof portOrCallback === 'function') {
            cb = portOrCallback;
          }
        }
      }
    } else {
      const raw = toBuffer(msg);
      if (
        typeof offsetOrPort === 'number' &&
        typeof lengthOrAddress === 'number'
      ) {
        // send(buf, offset, length, [port, [address,]] [callback])
        const offset = offsetOrPort;
        const length = lengthOrAddress;
        validateUint32(offset, 'offset');
        validateUint32(length, 'length');
        if (offset >= raw.length && length > 0) {
          throw new ERR_BUFFER_OUT_OF_BOUNDS('offset');
        }
        if (offset + length > raw.length) {
          throw new ERR_BUFFER_OUT_OF_BOUNDS('length');
        }
        buf = raw.subarray(offset, offset + length);
        if (this.#connected) {
          if (typeof portOrCallback === 'function') {
            cb = portOrCallback;
          } else if (portOrCallback !== undefined) {
            throw new ERR_SOCKET_DGRAM_IS_CONNECTED();
          }
        } else {
          port = validatePort(portOrCallback, 'port', false);
          if (typeof addressOrCallback === 'function') {
            cb = addressOrCallback;
          } else {
            if (typeof addressOrCallback === 'string') {
              host = addressOrCallback;
            }
            if (typeof callback === 'function') {
              cb = callback;
            }
          }
        }
      } else {
        // send(buf, [port, [address,]] [callback])
        buf = raw;
        if (this.#connected) {
          if (typeof offsetOrPort === 'function') {
            cb = offsetOrPort;
          } else if (offsetOrPort !== undefined) {
            throw new ERR_SOCKET_DGRAM_IS_CONNECTED();
          }
        } else {
          port = validatePort(offsetOrPort, 'port', false);
          if (typeof lengthOrAddress === 'function') {
            cb = lengthOrAddress;
          } else {
            if (typeof lengthOrAddress === 'string') {
              host = lengthOrAddress;
            }
            if (typeof portOrCallback === 'function') {
              cb = portOrCallback;
            }
          }
        }
      }
    }

    if (!this.#connected) {
      if (port <= 0 || port >= 65536) {
        throw new ERR_INVALID_ARG_VALUE('port', port, 'must be > 0 and < 65536');
      }
      if (!host) {
        host = this.#family === 6 ? '::1' : '127.0.0.1';
      }
    }

    if (!this.#bound) {
      const bindErr = this.#ensureBound(0, '');
      if (bindErr !== 0) {
        const err = makeDgramError(bindErr, 'bind');
        if (cb) {
          process.nextTick(() => cb!(err));
        } else {
          process.nextTick(() => this.emit('error', err));
        }
        return;
      }
      process.nextTick(() => {
        if (!this.#closed) this.emit('listening');
      });
    }

    const sendHost = this.#connected ? '' : host;
    const sendPort = this.#connected ? 0 : port;
    hostSend(this.#handleId, buf, sendHost, sendPort).then(
      ([errno, sent]) => {
        try {
          if (errno !== 0) {
            const err = makeDgramError(errno, 'send', sendHost || undefined, sendPort || undefined);
            if (cb) cb(err);
            else this.emit('error', err);
          } else if (cb) {
            cb(null, sent);
          }
        } catch (err) {
          process.nextTick(() => {
            throw err;
          });
        }
      },
      (err: unknown) => {
        try {
          if (cb) cb(err as Error);
          else this.emit('error', err);
        } catch (e) {
          process.nextTick(() => {
            throw e;
          });
        }
      },
    );
  }

  close(callback?: () => void): this {
    if (typeof callback === 'function') {
      this.once('close', callback);
    }
    if (this.#closed) {
      throw new ERR_SOCKET_DGRAM_NOT_RUNNING();
    }
    this.#closed = true;
    this.#bound = false;
    this.#connected = false;
    this.#abortListener?.[Symbol.dispose]();
    this.#abortListener = undefined;
    const id = this.#handleId;
    this.#handleId = 0;
    if (id !== 0) {
      hostClose(id);
    }
    process.nextTick(() => {
      this.emit('close');
    });
    return this;
  }

  address(): AddressInfo {
    if (!this.#bound || !this.#address) {
      throw new Error('getsockname EBADF');
    }
    return {
      address: this.#address.address,
      family: this.#address.family,
      port: this.#address.port,
    };
  }

  remoteAddress(): AddressInfo {
    if (!this.#connected || !this.#remoteAddress) {
      throw new ERR_SOCKET_DGRAM_NOT_CONNECTED();
    }
    return {
      address: this.#remoteAddress.address,
      family: this.#remoteAddress.family,
      port: this.#remoteAddress.port,
    };
  }

  setBroadcast(flag: boolean): void {
    if (!this.#bound) throw new Error('setBroadcast EBADF');
    const errno = hostSetBroadcast(this.#handleId, Boolean(flag));
    if (errno !== 0) throw makeDgramError(errno, 'setBroadcast');
  }

  setTTL(ttl: number): number {
    if (typeof ttl !== 'number') {
      throw new ERR_INVALID_ARG_TYPE('ttl', 'number', ttl);
    }
    if (!this.#bound) throw new Error('setTTL EBADF');
    if (ttl < 1 || ttl > 255 || !Number.isInteger(ttl)) {
      throw new Error('setTTL EINVAL');
    }
    const errno = hostSetTTL(this.#handleId, ttl);
    if (errno !== 0) throw makeDgramError(errno, 'setTTL');
    return ttl;
  }

  setMulticastTTL(ttl: number): number {
    if (typeof ttl !== 'number') {
      throw new ERR_INVALID_ARG_TYPE('ttl', 'number', ttl);
    }
    if (!this.#bound) throw new Error('setMulticastTTL EBADF');
    if (ttl < 0 || ttl > 255 || !Number.isInteger(ttl)) {
      throw new Error('setMulticastTTL EINVAL');
    }
    const errno = hostSetMulticastTTL(this.#handleId, ttl);
    if (errno !== 0) throw makeDgramError(errno, 'setMulticastTTL');
    return ttl;
  }

  setMulticastLoopback(flag: boolean): boolean {
    if (!this.#bound) throw new Error('setMulticastLoopback EBADF');
    const b = Boolean(flag);
    const errno = hostSetMulticastLoopback(this.#handleId, b);
    if (errno !== 0) throw makeDgramError(errno, 'setMulticastLoopback');
    return b;
  }

  setMulticastInterface(_iface: string): void {
    if (!this.#bound) throw new ERR_SOCKET_DGRAM_NOT_RUNNING();
  }

  addMembership(multicastAddress: string, interfaceAddress?: string): void {
    if (!multicastAddress) {
      throw new ERR_MISSING_ARGS('multicastAddress');
    }
    if (!this.#bound) throw new Error('addMembership EINVAL');
    const errno = hostAddMembership(this.#handleId, multicastAddress, interfaceAddress ?? '');
    if (errno !== 0) throw makeDgramError(errno, 'addMembership');
  }

  dropMembership(multicastAddress: string, interfaceAddress?: string): void {
    if (!multicastAddress) {
      throw new ERR_MISSING_ARGS('multicastAddress');
    }
    if (!this.#bound) throw new Error('dropMembership EINVAL');
    const errno = hostDropMembership(this.#handleId, multicastAddress, interfaceAddress ?? '');
    if (errno !== 0) throw makeDgramError(errno, 'dropMembership');
  }

  getRecvBufferSize(): number {
    if (!this.#bound) throw new ERR_SOCKET_DGRAM_NOT_RUNNING();
    return this.#recvBufferSize;
  }

  getSendBufferSize(): number {
    if (!this.#bound) throw new ERR_SOCKET_DGRAM_NOT_RUNNING();
    return this.#sendBufferSize;
  }

  setRecvBufferSize(size: number): void {
    validateInt32(size, 'size', 1);
    if (!this.#bound) throw new ERR_SOCKET_DGRAM_NOT_RUNNING();
    this.#recvBufferSize = size;
  }

  setSendBufferSize(size: number): void {
    validateInt32(size, 'size', 1);
    if (!this.#bound) throw new ERR_SOCKET_DGRAM_NOT_RUNNING();
    this.#sendBufferSize = size;
  }

  getSendQueueSize(): number {
    return 0;
  }

  getSendQueueCount(): number {
    return 0;
  }

  ref(): this {
    this.#keep.ref();
    return this;
  }

  unref(): this {
    this.#keep.unref();
    return this;
  }

  [SymbolAsyncDispose](): Promise<void> {
    return new Promise<void>((resolve) => {
      if (this.#closed) {
        resolve();
        return;
      }
      this.close(() => resolve());
    });
  }
}

function _createSocketHandle(
  address: string | null,
  port: number | null,
  type: string,
): DgramHandle | number {
  if (type !== 'udp4' && type !== 'udp6') {
    return -22;
  }
  if (address == null || address === '') {
    return new UDP(-1);
  }
  // Node parses an IP here (`uv_ip4_addr` / `uv_ip6_addr`). A hostname is EINVAL,
  // not a DNS lookup.
  const family = type === 'udp6' ? 6 : 4;
  if (isIP(address) !== family) {
    return -22;
  }
  const [errno, id] = hostBind(family, address, port ?? 0);
  if (errno !== 0) {
    return errno < 0 ? errno : -errno;
  }
  return new UDP(id);
}

function createSocket(
  type: 'udp4' | 'udp6' | SocketOptions,
  listener?: (msg: Buffer, rinfo: RemoteInfo) => void,
): Socket {
  return new Socket(type, listener);
}

void AbortError;
void ERR_SOCKET_BAD_BUFFER_SIZE;
void validateObject;

const dgramExports = {
  Socket,
  createSocket,
};

const internalDgram = {
  Socket,
  createSocket,
  kStateSymbol,
  _createSocketHandle,
};

export {
  Socket,
  createSocket,
  kStateSymbol,
  _createSocketHandle,
  UDP,
  internalDgram as 'module.exports',
};

export default dgramExports;
