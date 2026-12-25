// Ported from Node.js v26.12.1, src/stream_base.cc, stream_wrap.cc, handle_wrap.cc and
// connection_wrap.cc (MIT: see crates/vela-node/LICENSE).
// `internalBinding('stream_wrap')`: what every stream handle has (`StreamBase`), and the handles of
// the sockets the event loop waits for (`LibuvStreamWrap`: `TCP` and `Pipe` are made of it).

import { Buffer } from 'node:buffer';
import {
  destroyNativeResource,
  enterNativeScope,
  getDefaultTriggerAsyncId,
  leaveNativeScope,
  newNativeResource,
  defaultTriggerAsyncIdScope,
  symbols,
  type NativeResource,
} from 'node:internal/async_hooks';
import { addHostClass } from 'node:internal/uncloneable';
import { UV_ECANCELED } from 'node:internal/uv';
import {
  adopt,
  close as closeStream,
  closed as streamClosed,
  consume,
  descriptor,
  hasPendingRead,
  nextEvent,
  open as openStream,
  queued,
  readInto,
  readStart,
  readStop,
  receive,
  setRef,
  shutdown,
  writeBuffer,
  writePassing,
  writeString,
  writev,
} from 'vela:node/net';

const {
  ArrayPrototypePop,
  ArrayPrototypePush,
  ArrayPrototypeShift,
  Int32Array,
  ObjectDefineProperty,
  ReflectApply,
} = primordials;

const { owner_symbol } = symbols;

// Node's `StreamBaseStateFields`: where `streamBaseState` has what.
const kReadBytesOrError = 0;
const kArrayBufferOffset = 1;
const kBytesWritten = 2;
const kLastWriteWasAsync = 3;
const kLastWriteErr = 4;

/** What the last read or write came to, as Node's aliased array tells it. */
const streamBaseState = new Int32Array(5);

/** Called with the bytes that came, `streamBaseState` saying how many or why there are none. */
type OnRead<Handle> = (this: Handle, arrayBuffer: ArrayBuffer | undefined) => Uint8Array | undefined | void;

/** Takes the bytes that came. Without them, they are where the event loop read them (`with_read`). */
type Consumer = (bytes: Uint8Array | undefined) => void;

/** What `getsockname` and `getpeername` fill in. */
interface SocketName {
  address?: string;
  family?: string;
  port?: number;
}

/** The operation of a handle that takes a while: Node's `ReqWrap`. */
class ReqWrap {
  #made: NativeResource | undefined;

  /** The operation begins, triggered by its handle. */
  begin(type: string): void {
    this.#made = newNativeResource(this, type);
  }

  enter(): void {
    enterNativeScope(this.#made, this);
  }

  leave(): void {
    leaveNativeScope(false);
    if (this.#made !== undefined) destroyNativeResource(this.#made);
  }
}

type WriteCallback = (error?: Error | null) => void;

/** Node's `WriteWrap`: a write that did not end within its call. */
class WriteWrap extends ReqWrap {
  oncomplete: ((this: WriteWrap, status: number, handle?: object, error?: unknown) => void) | null = null;
  callback: WriteCallback | null = null;
  handle: StreamHandle | null = null;
  async = false;
  bytes = 0;
  buffer: unknown = null;
  /** The outcome, when it is over before `oncomplete` is set. */
  writeStatus: number | null = null;
  declare error?: string;

  finish(status: number): void {
    const { oncomplete } = this;
    if (oncomplete === null) {
      this.writeStatus = status;
      return;
    }
    this.oncomplete = null;
    this.enter();
    ReflectApply(oncomplete, this, [status, this.handle ?? undefined, undefined]);
    this.leave();
  }
}

/** Node's `ShutdownWrap`. */
class ShutdownWrap extends ReqWrap {
  oncomplete: ((this: ShutdownWrap, status: number, handle?: object, error?: unknown) => void) | null = null;
  callback: WriteCallback | null = null;
  handle: StreamHandle | null = null;

  finish(status: number, handle: StreamHandle): void {
    const { oncomplete } = this;
    this.enter();
    if (oncomplete !== null) ReflectApply(oncomplete, this, [status, handle, undefined]);
    this.leave();
  }
}

/** A request for a connection: `TCPConnectWrap` and `PipeConnectWrap`. */
class ConnectWrap extends ReqWrap {
  declare oncomplete:
    | ((status: number, handle: StreamHandle, req: ConnectWrap, readable: boolean, writable: boolean) => void)
    | undefined;
  declare address?: string;
  declare port?: number;
  declare localAddress?: string;
  declare localPort?: number;
  declare addressType?: number;

  finish(status: number, handle: StreamHandle): void {
    this.enter();
    this.oncomplete?.(status, handle, this, status === 0, status === 0);
    this.leave();
  }
}

/**
 * What `net.Socket` calls on `_handle`, whatever is behind it. A write gives 0 when it ended within the
 * call, an error, or the request that ends it later.
 */
interface StreamHandle {
  [owner_symbol]: object | null;
  reading: boolean;
  onread: OnRead<StreamHandle> | undefined;
  readonly fd: number;
  readonly bytesRead: number;
  readonly bytesWritten: number;
  readonly writeQueueSize: number;
  readStart(): number;
  readStop(): number;
  useUserBuffer(buffer: Uint8Array): number;
  shutdown(req: ShutdownWrap): number;
  writeBuffer(req: WriteWrap | null, data: Uint8Array): number | WriteWrap;
  writev(req: WriteWrap | null, chunks: readonly unknown[], allBuffers?: boolean): number | WriteWrap;
  writeUtf8String(req: WriteWrap | null, data: string): number | WriteWrap;
  writeAsciiString(req: WriteWrap | null, data: string): number | WriteWrap;
  writeLatin1String(req: WriteWrap | null, data: string): number | WriteWrap;
  writeUcs2String(req: WriteWrap | null, data: string): number | WriteWrap;
  close(callback?: () => void): void;
  ref?(): void;
  unref?(): void;
  hasRef?(): boolean;
  getAsyncId?(): number;
  getProviderType?(): string;
  asyncReset?(resource?: object): void;
  readonly isStreamBase?: boolean;
  /** Whether an HTTP parser has been given it. */
  _consumed?: boolean;
  hasPendingRead?(): boolean;
  /** Has `parser` take what is read, not `onread`; that still gets the end and errors. */
  consume?(parser: Consumer | undefined): void;
  setNoDelay?(enable: boolean): number;
  setKeepAlive?(enable: boolean, initialDelay?: number, interval?: number, count?: number): number;
  setTypeOfService?(value: number): number;
  getTypeOfService?(): number;
  getsockname?(out: SocketName): number;
  getpeername?(out: SocketName): number;
}

/** Gives `streamBaseState` what a write came to. */
function setWriteResult(bytes: number, isAsync: boolean, err: number): void {
  streamBaseState[kBytesWritten] = bytes;
  streamBaseState[kLastWriteWasAsync] = isAsync ? 1 : 0;
  streamBaseState[kLastWriteErr] = err;
}

/**
 * Node's `StreamBase` for a handle whose bytes JavaScript moves: `JSStream` and TLS.
 * Its `doWrite` gives an error, or 0 and calls `req.finish` once the bytes are gone.
 */
abstract class StreamBase implements StreamHandle {
  reading = false;
  [owner_symbol]: object | null = null;
  #onread: OnRead<StreamHandle> | undefined = undefined;
  #consumer: Consumer | undefined = undefined;
  #bytesRead = 0;
  #bytesWritten = 0;
  #userBuffer: Uint8Array | null = null;

  abstract readStart(): number;
  abstract readStop(): number;
  abstract doShutdown(req: ShutdownWrap): number;
  abstract doWrite(req: WriteWrap, buffers: Uint8Array[]): number;
  abstract close(callback?: () => void): void;

  get onread(): OnRead<StreamHandle> | undefined {
    return this.#onread;
  }

  set onread(value: OnRead<StreamHandle> | undefined) {
    this.#onread = value;
  }

  get fd(): number {
    return -1;
  }

  get bytesRead(): number {
    return this.#bytesRead;
  }

  get bytesWritten(): number {
    return this.#bytesWritten;
  }

  get writeQueueSize(): number {
    return 0;
  }

  useUserBuffer(buffer: Uint8Array): number {
    this.#userBuffer = buffer;
    return 0;
  }

  /** `bytes` came. */
  emitRead(bytes: Uint8Array): void {
    let at = 0;
    this.#bytesRead += bytes.length;
    if (this.#consumer !== undefined) {
      this.#consumer(bytes);
      return;
    }
    while (at < bytes.length) {
      const into = this.#userBuffer;
      if (into === null) {
        streamBaseState[kReadBytesOrError] = bytes.length;
        streamBaseState[kArrayBufferOffset] = bytes.byteOffset;
        this.#onread?.(bytes.buffer as ArrayBuffer);
        return;
      }
      const part = bytes.subarray(at, at + into.length);
      into.set(part);
      at += part.length;
      streamBaseState[kReadBytesOrError] = part.length;
      const next = this.#onread?.(undefined);
      if (next) this.#userBuffer = next;
    }
  }

  consume(parser: Consumer | undefined): void {
    this.#consumer = parser;
  }

  /** The end came (`UV_EOF`), or an error. */
  emitEnd(status: number): void {
    streamBaseState[kReadBytesOrError] = status;
    streamBaseState[kArrayBufferOffset] = 0;
    this.#onread?.(undefined);
  }

  shutdown(req: ShutdownWrap): number {
    req.begin('SHUTDOWNWRAP');
    return this.doShutdown(req);
  }

  #write(given: WriteWrap | null, buffers: Uint8Array[]): number | WriteWrap {
    let bytes = 0;
    for (let i = 0; i < buffers.length; i++) bytes += buffers[i].length;
    this.#bytesWritten += bytes;
    const req = given ?? new WriteWrap();
    req.begin('WRITEWRAP');
    const err = this.doWrite(req, buffers);
    setWriteResult(bytes, err === 0, err);
    return err === 0 && given === null ? req : err;
  }

  writeBuffer(req: WriteWrap | null, data: Uint8Array): number | WriteWrap {
    return this.#write(req, [data]);
  }

  writev(req: WriteWrap | null, chunks: readonly unknown[], allBuffers?: boolean): number | WriteWrap {
    const buffers: Uint8Array[] = [];
    for (let i = 0; i < chunks.length; i += allBuffers ? 1 : 2) {
      const chunk = chunks[i];
      ArrayPrototypePush(buffers, typeof chunk === 'string' ? Buffer.from(chunk, String(chunks[i + 1])) : chunk as Uint8Array);
    }
    return this.#write(req, buffers);
  }

  writeUtf8String(req: WriteWrap | null, data: string): number | WriteWrap {
    return this.#write(req, [Buffer.from(data, 'utf8')]);
  }

  writeAsciiString(req: WriteWrap | null, data: string): number | WriteWrap {
    return this.#write(req, [Buffer.from(data, 'latin1')]);
  }

  writeLatin1String(req: WriteWrap | null, data: string): number | WriteWrap {
    return this.#write(req, [Buffer.from(data, 'latin1')]);
  }

  writeUcs2String(req: WriteWrap | null, data: string): number | WriteWrap {
    return this.#write(req, [Buffer.from(data, 'utf16le')]);
  }
}
addHostClass(StreamBase);

// What `nextEvent` tells of (`Told` in src/net.rs).
const kEventNone = 0;
const kEventRead = 1;
const kEventReadable = 2;
const kEventConnection = 3;
const kEventConnectionFailed = 4;
const kEventConnected = 5;
const kEventWrote = 6;
const kEventShutDown = 7;
const kEventEnded = 8;

// Where an event has its kind, the stream and the outcome.
const event = new Int32Array(4);

// How the host encodes strings.
const kLatin1 = 0;
const kUtf8 = 1;
const kUcs2 = 2;

function encodingNumber(encoding: unknown): number {
  switch (encoding) {
    case 'latin1':
    case 'binary':
    case 'ascii':
      return kLatin1;
    case 'ucs2':
    case 'ucs-2':
    case 'utf16le':
    case 'utf-16le':
      return kUcs2;
    default:
      return kUtf8;
  }
}

/** The host's streams by the slot in their id, which the low bits are. */
const wraps: (LibuvStreamWrap | undefined)[] = [];
const kSlots = 0xfffff;

// Those closed: the ones whose callbacks are being made, and the ones for the next time.
let finishing: LibuvStreamWrap[] = [];
let closing: LibuvStreamWrap[] = [];

// The stream a handle is made for, when the host has it already: an accepted connection.
let accepted = 0;

let hooked = false;

/** Told of children that ended (vela/process_wrap.ts). */
let onEnded: ((id: number, exitCode: number, signal: number) => void) | undefined;

// The kinds of streams the host makes.
const kTcp = 0;
const kPipe = 1;
const kIpcPipe = 2;

/** A handle of a socket: Node's `LibuvStreamWrap`, with `HandleWrap` and `AsyncWrap` under it. */
abstract class LibuvStreamWrap implements StreamHandle {
  declare reading: boolean;
  declare [owner_symbol]: object | null;
  /** The handle that came with the bytes `onread` is called with. */
  declare pendingHandle?: object | null;
  declare onconnection?: ((this: LibuvStreamWrap, status: number, client?: LibuvStreamWrap) => void) | null;

  #id: number;
  #made: NativeResource;
  #type: string;
  #refed = true;
  #given = false;
  #receives: boolean;
  #onread: OnRead<StreamHandle> | undefined = undefined;
  #onclose: (() => void) | undefined = undefined;
  #consumer: Consumer | undefined = undefined;
  #bytesRead = 0;
  #bytesWritten = 0;
  #userBuffer: Uint8Array | null = null;
  #connect: ConnectWrap | null = null;
  #writes: WriteWrap[] | null = null;
  #shutdown: ShutdownWrap | null = null;

  /** `type` is its name among the async resources. */
  constructor(type: string, kind: number) {
    LibuvStreamWrap.serve();
    this.#receives = kind === kIpcPipe;
    const id = accepted !== 0 ? accepted : openStream(kind);
    accepted = 0;
    this.#id = id;
    this.#type = type;
    wraps[id & kSlots] = this;
    this.#made = newNativeResource(this, type);
  }

  /** The handle of a connection that came to this one. */
  abstract accept(): LibuvStreamWrap;

  /** A handle that came through this one: its type, and the host's stream. */
  protected received(_type: number, _id: number): object | undefined {
    return undefined;
  }

  /** Has the event loop tell of what happens, to children too with `ended`. */
  static serve(ended?: typeof onEnded): void {
    if (ended !== undefined) onEnded = ended;
    if (hooked) return;
    hooked = true;
    internalBinding('vela_loop').setStreamHooks(LibuvStreamWrap.#serve, LibuvStreamWrap.#finish);
  }

  /** What `make` makes, for the stream `id` the host has already. */
  static over<Wrap extends LibuvStreamWrap>(id: number, make: () => Wrap): Wrap {
    accepted = id;
    return make();
  }

  /** Takes the next thing that happened to a socket, and makes its callback: false when nothing did. */
  static #serve(this: void): boolean {
    const bytes = nextEvent(event);
    const kind = event[0];
    if (kind === kEventNone) return false;
    if (kind === kEventEnded) {
      onEnded?.(event[1] >>> 0, event[2], event[3]);
      return true;
    }
    const wrap = wraps[event[1] & kSlots];
    if (wrap === undefined) return true;
    const outcome = event[2];
    switch (kind) {
      case kEventRead:
        wrap.#read(outcome, bytes);
        break;
      case kEventReadable:
        wrap.#readable();
        break;
      case kEventConnection:
      case kEventConnectionFailed:
        wrap.#connection(kind === kEventConnection, outcome);
        break;
      case kEventConnected: {
        const req = wrap.#connect;
        wrap.#connect = null;
        req?.finish(outcome, wrap);
        break;
      }
      case kEventWrote:
        if (wrap.#writes !== null) ArrayPrototypeShift(wrap.#writes)?.finish(outcome);
        break;
      case kEventShutDown: {
        const req = wrap.#shutdown;
        wrap.#shutdown = null;
        req?.finish(outcome, wrap);
        break;
      }
    }
    return true;
  }

  /** Makes one callback for a closed handle: first what it still had to do ends, then `close`'s own. */
  static #finish(this: void): boolean {
    if (finishing.length === 0) {
      if (closing.length === 0) return false;
      finishing = closing;
      closing = [];
    }
    // libuv has the one closed last come first.
    const wrap = finishing[finishing.length - 1];
    const connect = wrap.#connect;
    if (connect !== null) {
      wrap.#connect = null;
      connect.finish(UV_ECANCELED, wrap);
      return true;
    }
    const writes = wrap.#writes;
    if (writes !== null && writes.length > 0) {
      ArrayPrototypeShift(writes)?.finish(UV_ECANCELED);
      return true;
    }
    const end = wrap.#shutdown;
    if (end !== null) {
      wrap.#shutdown = null;
      end.finish(UV_ECANCELED, wrap);
      return true;
    }
    ArrayPrototypePop(finishing);
    streamClosed();
    const onclose = wrap.#onclose;
    wrap.#onclose = undefined;
    if (onclose !== undefined) {
      enterNativeScope(wrap.#made, wrap);
      ReflectApply(onclose, wrap, []);
      leaveNativeScope(false);
    }
    destroyNativeResource(wrap.#made);
    return true;
  }

  #read(read: number, bytes: ArrayBuffer | undefined): void {
    if (read > 0) {
      this.#bytesRead += read;
      if (this.#consumer !== undefined) {
        this.#consumer(undefined);
        return;
      }
    }
    if (this.#receives) {
      const { 0: type, 1: id } = receive(this.#id);
      if (type !== -1) this.pendingHandle = this.received(type, id);
    }
    streamBaseState[kReadBytesOrError] = read;
    streamBaseState[kArrayBufferOffset] = 0;
    const onread = this.#onread;
    if (onread === undefined) return;
    enterNativeScope(this.#made, this);
    const next = ReflectApply(onread, this, [bytes]);
    leaveNativeScope(false);
    if (next && this.#userBuffer !== null) this.#userBuffer = next;
  }

  #readable(): void {
    const into = this.#userBuffer;
    if (into === null) return;
    const read = readInto(this.#id, into);
    if (read !== 0) this.#read(read, undefined);
  }

  #connection(came: boolean, outcome: number): void {
    enterNativeScope(this.#made, this);
    let client: LibuvStreamWrap | undefined;
    if (came) {
      client = defaultTriggerAsyncIdScope(
        this.#made.asyncId, () => LibuvStreamWrap.over(outcome >>> 0, () => this.accept()));
    }
    this.onconnection?.(came ? 0 : outcome, client);
    leaveNativeScope(false);
  }

  get onread(): OnRead<StreamHandle> | undefined {
    return this.#onread;
  }

  set onread(value: OnRead<StreamHandle> | undefined) {
    this.#onread = value;
  }

  get fd(): number {
    return descriptor(this.#id);
  }

  get bytesRead(): number {
    return this.#bytesRead;
  }

  get bytesWritten(): number {
    return this.#bytesWritten;
  }

  get writeQueueSize(): number {
    return this.#writes === null || this.#writes.length === 0 ? 0 : queued(this.#id);
  }

  /** The host's number for it, 0 once it is closed or given away. */
  static idOf(wrap: LibuvStreamWrap): number {
    return wrap.#id;
  }

  /** Its descriptor goes to someone else, who has the id: the handle is no more. */
  static giveAway(wrap: LibuvStreamWrap): number {
    const id = wrap.#id;
    if (id === 0) return 0;
    wraps[id & kSlots] = undefined;
    wrap.#id = 0;
    wrap.#given = true;
    return id;
  }

  /** `req` waits for a connection that `err` says began. */
  static connecting(wrap: LibuvStreamWrap, req: ConnectWrap, type: string, err: number): number {
    if (err === 0) {
      defaultTriggerAsyncIdScope(wrap.#made.asyncId, () => req.begin(type));
      wrap.#connect = req;
    }
    return err;
  }

  open(fd: number): number {
    return adopt(this.#id, fd);
  }

  readStart(): number {
    // Who has the descriptor reads.
    if (this.#given) return 0;
    return readStart(this.#id, this.#userBuffer !== null);
  }

  readStop(): number {
    if (this.#given) return 0;
    return readStop(this.#id);
  }

  useUserBuffer(buffer: Uint8Array): number {
    this.#userBuffer = buffer;
    return 0;
  }

  shutdown(req: ShutdownWrap): number {
    const err = shutdown(this.#id);
    if (err === 0) {
      defaultTriggerAsyncIdScope(this.#made.asyncId, () => req.begin('SHUTDOWNWRAP'));
      this.#shutdown = req;
    }
    return err;
  }

  /** `written` is an error, or twice the bytes, plus one when the kernel did not take them all. */
  #wrote(given: WriteWrap | null, written: number): number | WriteWrap {
    if (written < 0) {
      setWriteResult(0, false, written);
      return written;
    }
    const isAsync = (written & 1) !== 0;
    const bytes = (written - (isAsync ? 1 : 0)) / 2;
    this.#bytesWritten += bytes;
    streamBaseState[kBytesWritten] = bytes;
    streamBaseState[kLastWriteErr] = 0;
    if (!isAsync) {
      streamBaseState[kLastWriteWasAsync] = 0;
      return 0;
    }
    streamBaseState[kLastWriteWasAsync] = 1;
    const req = given ?? new WriteWrap();
    defaultTriggerAsyncIdScope(this.#made.asyncId, () => req.begin('WRITEWRAP'));
    if (this.#writes === null) this.#writes = [req];
    else ArrayPrototypePush(this.#writes, req);
    return given === null ? req : 0;
  }

  /** `passed` is a handle for who reads, when this is a pipe for them. */
  writeBuffer(req: WriteWrap | null, data: Uint8Array, passed?: { readonly fd: number } | null): number | WriteWrap {
    return this.#wrote(req, passed ? writePassing(this.#id, data, passed.fd) : writeBuffer(this.#id, data));
  }

  writev(req: WriteWrap | null, chunks: readonly unknown[], allBuffers?: boolean): number | WriteWrap {
    if (allBuffers) return this.#wrote(req, writev(this.#id, chunks, false));
    const encoded: unknown[] = [];
    for (let i = 0; i < chunks.length; i += 2) {
      const chunk = chunks[i];
      const encoding = chunks[i + 1];
      const number = encodingNumber(encoding);
      if (typeof chunk === 'string' && number === kUtf8 && encoding !== 'utf8' && encoding !== 'utf-8') {
        ArrayPrototypePush(encoded, Buffer.from(chunk, encoding as string), kUtf8);
      } else {
        ArrayPrototypePush(encoded, chunk, number);
      }
    }
    return this.#wrote(req, writev(this.#id, encoded, true));
  }

  writeUtf8String(req: WriteWrap | null, data: string, passed?: { readonly fd: number } | null): number | WriteWrap {
    if (passed) return this.writeBuffer(req, Buffer.from(data, 'utf8'), passed);
    return this.#wrote(req, writeString(this.#id, data, kUtf8));
  }

  writeAsciiString(req: WriteWrap | null, data: string): number | WriteWrap {
    return this.#wrote(req, writeString(this.#id, data, kLatin1));
  }

  writeLatin1String(req: WriteWrap | null, data: string): number | WriteWrap {
    return this.#wrote(req, writeString(this.#id, data, kLatin1));
  }

  writeUcs2String(req: WriteWrap | null, data: string): number | WriteWrap {
    return this.#wrote(req, writeString(this.#id, data, kUcs2));
  }

  /** Whether the kernel has bytes for it that were not read. */
  hasPendingRead(): boolean {
    return hasPendingRead(this.#id);
  }

  consume(parser: Consumer | undefined): void {
    this.#consumer = parser;
    consume(this.#id, parser !== undefined);
  }

  setBlocking(_enable: boolean): number {
    return 0;
  }

  close(callback?: () => void): void {
    this.endStream(callback, false);
  }

  /** Closes it, or gives an error and leaves it. */
  protected endStream(callback: (() => void) | undefined, reset: boolean): number {
    const id = this.#id;
    if (id === 0) {
      // Closed already, or its descriptor was given away: then only the callback is left.
      if (this.#given) {
        this.#given = false;
        if (callback !== undefined) setImmediate(callback);
      }
      return 0;
    }
    const err = closeStream(id, reset);
    if (err !== 0) return err;
    wraps[id & kSlots] = undefined;
    this.#id = 0;
    this.#onclose = callback;
    ArrayPrototypePush(closing, this);
    return 0;
  }

  ref(): void {
    if (this.#id === 0) return;
    this.#refed = true;
    setRef(this.#id, true);
  }

  unref(): void {
    if (this.#id === 0) return;
    this.#refed = false;
    setRef(this.#id, false);
  }

  hasRef(): boolean {
    return this.#id !== 0 && this.#refed;
  }

  getAsyncId(): number {
    return this.#made.asyncId;
  }

  getProviderType(): string {
    return this.#type;
  }

  /** It is used again for something else: Node's `AsyncWrap::AsyncReset`. */
  asyncReset(resource?: object): void {
    destroyNativeResource(this.#made);
    this.#made = newNativeResource(resource ?? this, this.#type);
  }
}

ObjectDefineProperty(LibuvStreamWrap.prototype, 'isStreamBase', { __proto__: null, value: true, writable: true });
ObjectDefineProperty(StreamBase.prototype, 'isStreamBase', { __proto__: null, value: true, writable: true });

const streamWrap = {
  LibuvStreamWrap,
  WriteWrap,
  ShutdownWrap,
  kReadBytesOrError,
  kArrayBufferOffset,
  kBytesWritten,
  kLastWriteWasAsync,
  kLastWriteErr,
  streamBaseState,
};

export {
  LibuvStreamWrap,
  StreamBase,
  ConnectWrap,
  WriteWrap,
  ShutdownWrap,
  kReadBytesOrError,
  kArrayBufferOffset,
  kBytesWritten,
  kLastWriteWasAsync,
  kLastWriteErr,
  streamBaseState,
  streamWrap,
  streamWrap as 'module.exports',
  kTcp,
  kPipe,
  kIpcPipe,
};
export type { SocketName, StreamHandle, OnRead, WriteCallback };
