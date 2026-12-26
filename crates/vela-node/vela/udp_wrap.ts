// Ported from Node.js v26.12.1, src/udp_wrap.cc and handle_wrap.cc (MIT: see crates/vela-node/LICENSE).
// `internalBinding('udp_wrap')`.

import { Buffer } from 'node:buffer';
import {
  destroyNativeResource,
  enterNativeScope,
  leaveNativeScope,
  newNativeResource,
  symbols,
  type NativeResource,
} from 'node:internal/async_hooks';
import { addHostClass } from 'node:internal/uncloneable';
import { KeepAlive } from 'vela:node/keepalive';
import { errorList } from 'vela:node/uv';
import {
  adopt,
  bind,
  bufferSize,
  close as closeSocket,
  connect,
  disconnect,
  fd as descriptor,
  membership,
  peername,
  recv,
  recvStart,
  recvStop,
  send,
  setBroadcast,
  setMulticastInterface,
  setMulticastLoopback,
  setMulticastTTL,
  setTTL,
  sockname,
  sourceMembership,
  tell,
  writable,
  open as openSocket,
} from 'vela:node/dgram';
import { refusal, type Refusal } from 'vela:node/refusal';

const {
  ArrayPrototypePush,
  ArrayPrototypeShift,
  Number,
  String,
  Uint8Array,
} = primordials;

const { owner_symbol } = symbols;

const constants = {
  UV_UDP_IPV6ONLY: 1,
  UV_UDP_REUSEADDR: 4,
  UV_UDP_REUSEPORT: 64,
};

/** What `recv` gives when `recvStop` or `close` ended it. */
const kStopped = 1;

interface AddressOut {
  address?: string;
  family?: string;
  port?: number;
}

interface MessageInfo extends AddressOut {
  size?: number;
}

/** libuv's number of the error `name`. */
function uvCode(name: string): number {
  const list = errorList();
  for (let i = 0; i < list.length; i++) {
    if (list[i][1] === name) return list[i][0];
  }
  return 0;
}

const UV_EAGAIN = uvCode('EAGAIN');
const UV_ECANCELED = uvCode('ECANCELED');

function fill(out: AddressOut, found: [number, string, string, number]): number {
  if (found[0] === 0) {
    out.address = found[1];
    out.family = found[2];
    out.port = found[3];
  }
  return found[0];
}

/** Node's `SendWrap`: a datagram being sent. */
class SendWrap {
  made: NativeResource;
  list: unknown = null;
  address: string | null | undefined = undefined;
  port: number | undefined = undefined;
  callback: ((err: Error | null, sent?: number) => void) | undefined = undefined;
  oncomplete: ((this: SendWrap, status: number, sent: number) => void) | null = null;

  constructor() {
    this.made = newNativeResource(this, 'UDPSENDWRAP');
  }
}

/** A datagram the kernel did not take yet. */
interface Waiting {
  req: SendWrap;
  bytes: Uint8Array;
  v6: boolean;
  host: string;
  port: number;
}

/** A port as udp_wrap.cc reads it, `Uint32Value`: 0 for the callback `socket.bind(callback)` leaves there. */
function portNumber(port: unknown): number {
  return Number(port) >>> 0;
}

/** One datagram of `list`: a single part may be any view, as `socket.send` takes them. */
function gathered(list: readonly ArrayBufferView[], count: number): Uint8Array {
  const parts: Uint8Array[] = [];
  for (let i = 0; i < count; i++) {
    const part = list[i];
    ArrayPrototypePush(parts, part instanceof Uint8Array ? part : Buffer.from(part.buffer, part.byteOffset, part.byteLength));
  }
  return count === 1 ? parts[0] : Buffer.concat(parts);
}

class UDP {
  [owner_symbol]: object | null = null;
  /** `internal/dgram`'s `newHandle` gives it the lookup of its socket's family. */
  declare lookup: (address: string, callback: (error: Error | null, address?: string | null, family?: number) => void) => void;
  declare onmessage?: (status: number, handle: UDP, buffer?: Buffer, rinfo?: MessageInfo) => void;
  declare onerror?: (status: number, handle: UDP, error: unknown) => void;

  #id = openSocket();
  #made: NativeResource;
  #closed = false;
  /** Which `recvStart` is at work, 0 for none. */
  #reading = 0;
  #queue: Waiting[] = [];
  #queuedBytes = 0;
  #keep = new KeepAlive();

  constructor() {
    this.#made = newNativeResource(this, 'UDPWRAP');
  }

  get fd(): number {
    return this.#closed ? -1 : descriptor(this.#id);
  }

  getAsyncId(): number {
    return this.#made.asyncId;
  }

  ref(): void {
    this.#keep.ref();
    this.#tell();
  }

  unref(): void {
    this.#keep.unref();
    this.#tell();
  }

  /** For a report (`process.report`), which the host makes. */
  #tell(): void {
    tell(this.#id, !this.#keep.hasRef(), this.#queuedBytes, this.#queue.length);
  }

  hasRef(): boolean {
    return this.#keep.hasRef();
  }

  open(fd: number): number {
    return adopt(this.#id, fd);
  }

  bind(address: string, port: unknown, flags?: number): number | Refusal {
    try {
      return bind(this.#id, false, address, portNumber(port), flags ?? 0);
    } catch (error) {
      return refusal(error);
    }
  }

  bind6(address: string, port: unknown, flags?: number): number | Refusal {
    try {
      return bind(this.#id, true, address, portNumber(port), flags ?? 0);
    } catch (error) {
      return refusal(error);
    }
  }

  connect(address: string, port: number): number {
    return connect(this.#id, false, address, port);
  }

  connect6(address: string, port: number): number {
    return connect(this.#id, true, address, port);
  }

  disconnect(): number {
    return disconnect(this.#id);
  }

  /** `(req, list, count, port, address, hasCallback)`, or without the two when connected. */
  send(req: SendWrap, list: Uint8Array[], count: number, port: number | boolean, address?: string, _hasCallback?: boolean): number {
    return this.#send(false, req, list, count, port, address);
  }

  send6(req: SendWrap, list: Uint8Array[], count: number, port: number | boolean, address?: string, _hasCallback?: boolean): number {
    return this.#send(true, req, list, count, port, address);
  }

  /** The length and one more when the datagram is gone, 0 when `req` will tell, or the error. */
  #send(v6: boolean, req: SendWrap, list: Uint8Array[], count: number, port: number | boolean, address?: string): number {
    const bytes = gathered(list, count);
    const host = typeof port === 'number' ? address ?? '' : '';
    const to = typeof port === 'number' ? port : 0;
    if (this.#queue.length === 0) {
      const sent = send(this.#id, v6, bytes, host, to);
      if (sent >= 0) return sent + 1;
      if (sent !== UV_EAGAIN) return sent;
    }
    ArrayPrototypePush(this.#queue, { req, bytes, v6, host, port: to });
    this.#queuedBytes += bytes.length;
    this.#tell();
    if (this.#queue.length === 1) this.#flush();
    return 0;
  }

  #flush(): void {
    this.#keep.track(writable(this.#id)).then(() => {
      while (this.#queue.length !== 0) {
        const { req, bytes, v6, host, port } = this.#queue[0];
        const sent = this.#closed ? UV_ECANCELED : send(this.#id, v6, bytes, host, port);
        if (sent === UV_EAGAIN) {
          this.#flush();
          return;
        }
        ArrayPrototypeShift(this.#queue);
        this.#queuedBytes -= bytes.length;
        this.#tell();
        this.#sent(req, sent);
      }
    });
  }

  #sent(req: SendWrap, sent: number): void {
    enterNativeScope(req.made, req);
    try {
      req.oncomplete?.(sent < 0 ? sent : 0, sent < 0 ? 0 : sent);
    } catch (error) {
      process.nextTick(() => {
        throw error;
      });
    } finally {
      leaveNativeScope(false);
      destroyNativeResource(req.made);
    }
  }

  recvStart(): number {
    const v6 = this.send === this.send6;
    const started = recvStart(this.#id, v6);
    if (started < 0) return started;
    this.#reading = started;
    this.#read(started);
    return 0;
  }

  recvStop(): number {
    this.#reading = 0;
    recvStop(this.#id);
    return 0;
  }

  #read(started: number): void {
    this.#keep.track(recv(this.#id, started)).then(([status, bytes, address, family, port]) => {
      if (this.#reading !== started || status === kStopped) return;
      enterNativeScope(this.#made, this);
      try {
        if (status < 0) {
          this.onmessage?.(status, this);
        } else {
          const buffer = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.length);
          this.onmessage?.(bytes.length, this, buffer, { address, family, port });
        }
      } catch (error) {
        process.nextTick(() => {
          throw error;
        });
      } finally {
        leaveNativeScope(false);
      }
      if (this.#reading === started) this.#read(started);
    });
  }

  close(callback?: () => void): void {
    if (this.#closed) return;
    this.#closed = true;
    this.#reading = 0;
    closeSocket(this.#id);
    destroyNativeResource(this.#made);
    if (callback !== undefined) setImmediate(callback);
  }

  getsockname(out: AddressOut): number {
    return fill(out, sockname(this.#id));
  }

  getpeername(out: AddressOut): number {
    return fill(out, peername(this.#id));
  }

  setBroadcast(on: number): number {
    return setBroadcast(this.#id, on !== 0);
  }

  setTTL(ttl: number): number {
    return setTTL(this.#id, ttl);
  }

  setMulticastTTL(ttl: number): number {
    return setMulticastTTL(this.#id, ttl);
  }

  setMulticastLoopback(on: number): number {
    return setMulticastLoopback(this.#id, on !== 0);
  }

  setMulticastInterface(address: string): number {
    return setMulticastInterface(this.#id, String(address));
  }

  addMembership(group: string, address?: string | null): number {
    return membership(this.#id, true, String(group), address == null ? undefined : String(address));
  }

  dropMembership(group: string, address?: string | null): number {
    return membership(this.#id, false, String(group), address == null ? undefined : String(address));
  }

  addSourceSpecificMembership(source: string, group: string, address?: string | null): number {
    return sourceMembership(this.#id, true, source, group, address == null ? undefined : String(address));
  }

  dropSourceSpecificMembership(source: string, group: string, address?: string | null): number {
    return sourceMembership(this.#id, false, source, group, address == null ? undefined : String(address));
  }

  /** The size, or `undefined` with `context` saying why. */
  bufferSize(size: number, receive: boolean, context: { errno?: number; code?: string; message?: string; syscall?: string }): number | undefined {
    const { 0: status, 1: read } = bufferSize(this.#id, size, receive);
    if (status === 0) return read;
    const list = errorList();
    for (let i = 0; i < list.length; i++) {
      if (list[i][0] !== status) continue;
      context.errno = status;
      context.code = list[i][1];
      context.message = list[i][2];
    }
    context.syscall = receive ? 'uv_recv_buffer_size' : 'uv_send_buffer_size';
    return undefined;
  }

  getSendQueueSize(): number {
    return this.#queuedBytes;
  }

  getSendQueueCount(): number {
    return this.#queue.length;
  }
}

addHostClass(UDP);

export { UDP, SendWrap, constants };
export default { UDP, SendWrap, constants };
